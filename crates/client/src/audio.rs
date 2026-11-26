// SPDX-License-Identifier: GPL-3.0-or-later
//! Audio I/O: real devices via cpal, or a WAV-file simulation for headless tests.
//!
//! Both deliver mono capture chunks, accept mono playback samples, and report the samples
//! actually played (`rendered`) so the echo canceller sees the true speaker signal.

use crate::config;
use crate::dsp::Resampler;
use anyhow::{Context, Result, anyhow};
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{FromSample, SizedSample};
use std::collections::VecDeque;
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

/// Playback queue with a volume that can be ducked while the user talks over it.
pub struct Player {
    queue: Mutex<VecDeque<f32>>,
    gain: AtomicU32,
}

impl Default for Player {
    fn default() -> Self {
        Self { queue: Mutex::default(), gain: AtomicU32::new(1.0f32.to_bits()) }
    }
}

impl Player {
    pub fn push(&self, s: &[f32]) {
        self.queue.lock().unwrap().extend(s);
    }
    pub fn clear(&self) {
        self.queue.lock().unwrap().clear();
    }
    pub fn is_empty(&self) -> bool {
        self.queue.lock().unwrap().is_empty()
    }
    pub fn set_gain(&self, g: f32) {
        self.gain.store(g.to_bits(), Ordering::Relaxed);
    }
    fn pull(&self, n: usize) -> Vec<f32> {
        let gain = f32::from_bits(self.gain.load(Ordering::Relaxed));
        let mut q = self.queue.lock().unwrap();
        let take = n.min(q.len());
        let mut out: Vec<f32> = q.drain(..take).map(|s| s * gain).collect();
        out.resize(n, 0.0);
        out
    }
}

pub struct AudioIo {
    pub capture: Receiver<Vec<f32>>,
    pub capture_rate: u32,
    pub rendered: Receiver<Vec<f32>>,
    pub play_rate: u32,
    pub player: Arc<Player>,
    /// Set when a file input has been fully read.
    pub ended: Arc<AtomicBool>,
    _streams: Vec<cpal::Stream>,
    sim: Option<(Arc<AtomicBool>, JoinHandle<Result<()>>)>,
}

impl Drop for AudioIo {
    fn drop(&mut self) {
        if let Some((stop, handle)) = self.sim.take() {
            stop.store(true, Ordering::Relaxed);
            if let Ok(Err(e)) = handle.join() {
                eprintln!("audio: {e:#}");
            }
        }
    }
}

fn find(devices: impl Iterator<Item = cpal::Device>, name: &str) -> Option<cpal::Device> {
    devices.into_iter().find(|d| d.description().is_ok_and(|n| n.to_string().contains(name)))
}

pub fn list() -> Result<()> {
    let host = cpal::default_host();
    for (kind, devices) in [("input", host.input_devices()?.collect::<Vec<_>>()), ("output", host.output_devices()?.collect())] {
        println!("{kind}:");
        for d in devices {
            println!("  {}", d.description().map(|n| n.to_string()).unwrap_or_default());
        }
    }
    Ok(())
}

/// Opens the configured devices. Without `capture` only the speaker is opened.
pub fn open(cfg: &config::Audio, capture: bool) -> Result<AudioIo> {
    let host = cpal::default_host();
    let player = Arc::new(Player::default());
    let (cap_tx, cap_rx) = mpsc::channel();
    let (ren_tx, ren_rx) = mpsc::channel();
    let mut streams = Vec::new();

    let out = if cfg.output.is_empty() { host.default_output_device() } else { find(host.output_devices()?, &cfg.output) }
        .ok_or_else(|| anyhow!("no output device"))?;
    let oc = out.default_output_config()?;
    let play_rate = oc.sample_rate();
    streams.push(match oc.sample_format() {
        cpal::SampleFormat::I16 => output::<i16>(&out, oc.config(), player.clone(), ren_tx)?,
        _ => output::<f32>(&out, oc.config(), player.clone(), ren_tx)?,
    });

    let mut capture_rate = play_rate;
    if capture {
        let inp = if cfg.input.is_empty() { host.default_input_device() } else { find(host.input_devices()?, &cfg.input) }
            .ok_or_else(|| anyhow!("no input device"))?;
        let ic = inp.default_input_config()?;
        capture_rate = ic.sample_rate();
        streams.push(match ic.sample_format() {
            cpal::SampleFormat::I16 => input::<i16>(&inp, ic.config(), cap_tx)?,
            _ => input::<f32>(&inp, ic.config(), cap_tx)?,
        });
    }
    for s in &streams {
        s.play()?;
    }
    Ok(AudioIo {
        capture: cap_rx,
        capture_rate,
        rendered: ren_rx,
        play_rate,
        player,
        ended: Arc::default(),
        _streams: streams,
        sim: None,
    })
}

fn input<T: SizedSample>(dev: &cpal::Device, cfg: cpal::StreamConfig, tx: Sender<Vec<f32>>) -> Result<cpal::Stream>
where
    f32: FromSample<T>,
{
    let ch = cfg.channels as usize;
    Ok(dev.build_input_stream(
        cfg,
        move |data: &[T], _| {
            let mono = data.chunks(ch).map(|f| f.iter().map(|s| s.to_sample::<f32>()).sum::<f32>() / ch as f32).collect();
            let _ = tx.send(mono);
        },
        |e| eprintln!("input stream: {e}"),
        None,
    )?)
}

fn output<T: SizedSample + FromSample<f32>>(
    dev: &cpal::Device,
    cfg: cpal::StreamConfig,
    player: Arc<Player>,
    rendered: Sender<Vec<f32>>,
) -> Result<cpal::Stream> {
    let ch = cfg.channels as usize;
    Ok(dev.build_output_stream(
        cfg,
        move |data: &mut [T], _| {
            let mono = player.pull(data.len() / ch);
            for (frame, s) in data.chunks_mut(ch).zip(&mono) {
                frame.fill(T::from_sample(*s));
            }
            let _ = rendered.send(mono);
        },
        |e| eprintln!("output stream: {e}"),
        None,
    )?)
}

/// Plays a WAV file as the microphone in real time and records the speaker to `out`.
/// `echo` mixes the speaker back into the mic (gain, 40 ms delay) to exercise the AEC.
pub fn simulate(input: &Path, out: Option<&Path>, echo: f32) -> Result<AudioIo> {
    const RATE: u32 = proto::MIC_RATE;
    const TICK: usize = RATE as usize / 100;
    const DELAY: usize = RATE as usize * 40 / 1000;

    let mut reader = hound::WavReader::open(input).with_context(|| format!("opening {}", input.display()))?;
    let spec = reader.spec();
    anyhow::ensure!(spec.channels == 1, "input WAV must be mono");
    let pcm: Vec<i16> = reader.samples::<i16>().collect::<Result<_, _>>()?;
    let mic = Resampler::new(spec.sample_rate, RATE).process(&proto::from_pcm(&pcm));
    let mut writer = match out {
        Some(p) => Some(hound::WavWriter::create(p, hound::WavSpec { channels: 1, sample_rate: RATE, bits_per_sample: 16, sample_format: hound::SampleFormat::Int })?),
        None => None,
    };

    let player = Arc::new(Player::default());
    let (cap_tx, cap_rx) = mpsc::channel();
    let (ren_tx, ren_rx) = mpsc::channel();
    let stop = Arc::new(AtomicBool::new(false));
    let ended = Arc::new(AtomicBool::new(false));
    let (p, s, e) = (player.clone(), stop.clone(), ended.clone());
    let handle = std::thread::spawn(move || -> Result<()> {
        let start = Instant::now();
        let mut delay_line: VecDeque<f32> = VecDeque::from(vec![0.0; DELAY]);
        let mut pos = 0;
        for tick in 0.. {
            if s.load(Ordering::Relaxed) {
                break;
            }
            let played = p.pull(TICK);
            if let Some(w) = writer.as_mut() {
                proto::to_pcm(&played).into_iter().try_for_each(|x| w.write_sample(x))?;
            }
            delay_line.extend(&played);
            let leaked: Vec<f32> = delay_line.drain(..TICK).collect();
            let chunk: Vec<f32> = (0..TICK).map(|k| mic.get(pos + k).copied().unwrap_or(0.0) + echo * leaked[k]).collect();
            pos += TICK;
            e.store(pos >= mic.len(), Ordering::Relaxed);
            let _ = ren_tx.send(played);
            if cap_tx.send(chunk).is_err() {
                break;
            }
            let next = start + Duration::from_millis(10 * (tick + 1));
            std::thread::sleep(next.saturating_duration_since(Instant::now()));
        }
        if let Some(w) = writer {
            w.finalize()?;
        }
        Ok(())
    });
    Ok(AudioIo {
        capture: cap_rx,
        capture_rate: RATE,
        rendered: ren_rx,
        play_rate: RATE,
        player,
        ended,
        _streams: Vec::new(),
        sim: Some((stop, handle)),
    })
}
