// SPDX-License-Identifier: GPL-3.0-or-later
//! Resampling, fixed-size framing and echo cancellation (WebRTC APM).

use crate::config;
use anyhow::Result;
use rubato::audioadapter_buffers::direct::InterleavedSlice;
use rubato::{Fft, FixedSync, Resampler as _};
use webrtc_audio_processing::Processor;
use webrtc_audio_processing::config::{Config, EchoCanceller, GainController, GainController2, NoiseSuppression};

pub const RATE: u32 = proto::MIC_RATE;
pub const FRAME: usize = RATE as usize / 100;

/// Streaming mono resampler accepting any input length.
pub struct Resampler {
    fft: Option<Fft<f32>>,
    pending: Vec<f32>,
}

impl Resampler {
    pub fn new(from: u32, to: u32) -> Self {
        let fft = (from != to)
            .then(|| Fft::new(from as usize, to as usize, from as usize / 100, 1, FixedSync::Input).expect("resampler"));
        Self { fft, pending: Vec::new() }
    }

    pub fn process(&mut self, input: &[f32]) -> Vec<f32> {
        let Some(fft) = &mut self.fft else { return input.to_vec() };
        self.pending.extend_from_slice(input);
        let mut out = Vec::new();
        let mut used = 0;
        while self.pending.len() - used >= fft.input_frames_next() {
            let n = fft.input_frames_next();
            let chunk = InterleavedSlice::new(&self.pending[used..used + n], 1, n).unwrap();
            out.extend(fft.process(&chunk, None).unwrap().take_data());
            used += n;
        }
        self.pending.drain(..used);
        out
    }
}

/// Re-chunks a stream into frames of exactly `size` samples.
pub struct Framer {
    size: usize,
    buf: Vec<f32>,
}

impl Framer {
    pub fn new(size: usize) -> Self {
        Self { size, buf: Vec::with_capacity(size * 2) }
    }

    pub fn push(&mut self, samples: &[f32]) -> Vec<Vec<f32>> {
        self.buf.extend_from_slice(samples);
        let n = self.buf.len() / self.size * self.size;
        let frames = self.buf[..n].chunks(self.size).map(<[f32]>::to_vec).collect();
        self.buf.drain(..n);
        frames
    }
}

/// Weight of a new 10 ms frame in the smoothed energies (about 0.3 s).
const SMOOTH: f32 = 0.03;
/// With less than this share of the energy left after echo cancellation, the microphone hears only our own voice.
const OWN_VOICE: f32 = 0.05;

/// Echo cancellation, noise suppression and gain control on 10 ms frames at 16 kHz.
pub struct Aec {
    apm: Processor,
    before: f32,
    after: f32,
}

/// Energy of the sample differences, so that DC and hum do not count.
fn energy(frame: &[f32]) -> f32 {
    frame.windows(2).map(|w| (w[1] - w[0]).powi(2)).sum()
}

impl Aec {
    pub fn new(c: &config::Audio) -> Result<Self> {
        let p = Processor::new(RATE)?;
        p.set_config(Config {
            echo_canceller: c.echo_cancel.then(EchoCanceller::default),
            noise_suppression: c.noise_suppression.then(NoiseSuppression::default),
            gain_controller: c.gain_control.then(|| {
                GainController::GainController2(GainController2 { adaptive_digital: Some(Default::default()), ..Default::default() })
            }),
            high_pass_filter: Some(Default::default()),
            ..Default::default()
        });
        Ok(Self { apm: p, before: 0.0, after: 0.0 })
    }

    /// Feed audio that was just played on the speaker.
    pub fn render(&self, frame: &mut [f32]) {
        let _ = self.apm.process_render_frame([frame]);
    }

    /// Clean a microphone frame in place.
    pub fn capture(&mut self, frame: &mut [f32]) {
        self.before += SMOOTH * (energy(frame) - self.before);
        let _ = self.apm.process_capture_frame([&mut *frame]);
        self.after += SMOOTH * (energy(frame) - self.after);
    }

    /// Whether the microphone hears only our own voice. Its remains can sound like the wake word.
    pub fn own_voice(&self) -> bool {
        self.after < OWN_VOICE * self.before
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resampler_keeps_duration() {
        let mut r = Resampler::new(22_050, 16_000);
        let out: usize = (0..100).map(|_| r.process(&[0.1; 441]).len()).sum();
        let expect = 44_100 * 16_000 / 22_050;
        assert!(out.abs_diff(expect) < 1_000, "{out} vs {expect}");
    }

    #[test]
    fn framer_rechunks() {
        let mut f = Framer::new(160);
        assert_eq!(f.push(&[0.0; 100]).len(), 0);
        assert_eq!(f.push(&[0.0; 250]).len(), 2);
    }

    /// Broadband speaker signal leaks into the mic with delay and gain; the AEC should remove most of it.
    #[test]
    fn cancels_echo() {
        let cfg = config::Audio { noise_suppression: false, gain_control: false, ..Default::default() };
        let mut aec = Aec::new(&cfg).unwrap();
        let mut seed = 1u32;
        let mut noise = || {
            seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12_345);
            (seed >> 16) as f32 / 32_768.0 - 1.0
        };
        let far: Vec<f32> = (0..RATE as usize * 8)
            .map(|i| {
                let t = i as f32 / RATE as f32;
                let env = 0.5 + 0.5 * (t * 3.0).sin();
                0.3 * env * noise()
            })
            .collect();
        let delay = 640;
        let (mut before, mut after) = (Vec::new(), Vec::new());
        for (i, chunk) in far.chunks(FRAME).enumerate() {
            let mut r = chunk.to_vec();
            aec.render(&mut r);
            let start = (i * FRAME).saturating_sub(delay);
            let mut mic: Vec<f32> = (0..FRAME).map(|k| if i * FRAME >= delay { 0.5 * far[start + k] } else { 0.0 }).collect();
            let raw = mic.clone();
            aec.capture(&mut mic);
            if i * FRAME > RATE as usize * 5 {
                before.extend(raw);
                after.extend(mic);
            }
        }
        let rms = |s: &[f32]| (s.iter().map(|x| x * x).sum::<f32>() / s.len() as f32).sqrt();
        let erle = 20.0 * (rms(&before) / rms(&after).max(1e-9)).log10();
        assert!(erle > 25.0, "echo return loss enhancement only {erle:.1} dB");
        assert!(aec.own_voice());
        for chunk in far[..RATE as usize / 2].chunks(FRAME) {
            aec.render(&mut chunk.to_vec());
            aec.capture(&mut (0..FRAME).map(|_| 0.3 * noise()).collect::<Vec<_>>());
        }
        assert!(!aec.own_voice(), "someone else is talking");
    }
}
