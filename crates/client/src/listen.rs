// SPDX-License-Identifier: GPL-3.0-or-later
//! The always-on loop: AEC → wake word → stream speech until VAD end-of-speech → play the reply.

use crate::audio::AudioIo;
use crate::config::{self, Config};
use crate::dsp::{Aec, FRAME, Framer, RATE, Resampler};
use crate::session::Session;
use crate::wake::WakeWord;
use anyhow::Result;
use proto::{Msg, to_pcm};
use serde_json::json;
use std::sync::atomic::Ordering;
use std::sync::mpsc::RecvTimeoutError;
use std::time::{Duration, Instant};

const VAD_FRAME: usize = 256;
const VAD_MS: u32 = 16;
const UPLINK: usize = FRAME * 4;
const REFRACTORY_FRAMES: u32 = 150;
const DUCK_HOLD: Duration = Duration::from_millis(1000);
const NEAR_HOLD: Duration = Duration::from_secs(3);
/// Wait after playback before a follow-up records: the sound card is still playing its last buffer.
const SETTLE: Duration = Duration::from_millis(300);

#[derive(Default)]
struct Utterance {
    /// An answer to our question, started without the wake word.
    follow_up: bool,
    elapsed_ms: u32,
    speech_ms: u32,
    silence_ms: u32,
}

enum Verdict {
    Continue,
    Done,
    Abandon,
}

impl Utterance {
    fn update(&mut self, voiced: bool) {
        self.elapsed_ms += VAD_MS;
        if voiced {
            self.speech_ms += VAD_MS;
            self.silence_ms = 0;
        } else {
            self.silence_ms += VAD_MS;
        }
    }

    fn verdict(&self, c: &config::Listen) -> Verdict {
        let (start_timeout, end_silence) =
            if self.follow_up { (c.follow_up_ms, c.follow_up_silence_ms) } else { (c.start_timeout_ms, c.end_silence_ms) };
        let heard = self.speech_ms >= 160;
        if (heard && self.silence_ms >= end_silence) || self.elapsed_ms >= c.max_ms {
            Verdict::Done
        } else if !heard && self.elapsed_ms >= start_timeout {
            Verdict::Abandon
        } else {
            Verdict::Continue
        }
    }
}

enum State {
    Idle,
    Listening(Utterance),
    Replying,
}

pub fn run(cfg: &Config, io: AudioIo, verbose: bool) -> Result<()> {
    let mut s = Session::connect(cfg, io.player.clone(), io.play_rate)?;
    let mut aec = Aec::new(&cfg.audio)?;
    let mut wake = WakeWord::new(&cfg.wake.melspectrogram, &cfg.wake.embedding, &cfg.wake.model)?;
    let mut vad = earshot::Detector::default();
    let (mut cap_rs, mut ren_rs) = (Resampler::new(io.capture_rate, RATE), Resampler::new(io.play_rate, RATE));
    let (mut cap_fr, mut ren_fr, mut vad_fr) = (Framer::new(FRAME), Framer::new(FRAME), Framer::new(VAD_FRAME));
    let mut state = State::Idle;
    let mut uplink: Vec<i16> = Vec::with_capacity(UPLINK);
    let mut refractory = 0;
    let mut above = 0u32;
    let mut idle_since = Instant::now();
    let mut last_voice = Instant::now() - DUCK_HOLD;
    let mut last_near = Instant::now() - NEAR_HOLD;
    let mut last_played = Instant::now() - SETTLE;
    let (mut frames, mut was_playing) = (0u64, false);
    eprintln!("connected to {}; say the wake word", s.name);
    s.set_state("idle");

    loop {
        s.poll(Duration::ZERO)?;
        if matches!(state, State::Replying) && s.turn_done && io.player.is_empty() {
            if !s.follow_up || cfg.listen.follow_up_ms == 0 {
                state = State::Idle;
                idle_since = Instant::now();
                s.set_state("idle");
            } else if last_played.elapsed() >= SETTLE {
                eprintln!("● listening for your answer");
                s.begin(None, true)?;
                s.hooks.emit("follow_up", json!({}));
                s.set_state("listening");
                state = State::Listening(Utterance { follow_up: true, ..Default::default() });
                vad.reset();
            }
        }
        if io.ended.load(Ordering::Relaxed) && matches!(state, State::Idle) && idle_since.elapsed() > Duration::from_secs(2) {
            break;
        }
        let chunk = match io.capture.recv_timeout(Duration::from_millis(100)) {
            Ok(c) => c,
            Err(RecvTimeoutError::Timeout) => continue,
            Err(RecvTimeoutError::Disconnected) => break,
        };
        for r in io.rendered.try_iter() {
            for mut f in ren_fr.push(&ren_rs.process(&r)) {
                aec.render(&mut f);
            }
        }
        for mut f in cap_fr.push(&cap_rs.process(&chunk)) {
            aec.capture(&mut f);
            frames += 1;
            let t = frames as f32 / 100.0;
            let playing = !io.player.is_empty();
            if playing {
                last_played = Instant::now();
            }
            if playing != was_playing {
                if verbose {
                    eprintln!("  [{t:6.2}s] playback {}", if playing { "started" } else { "stopped" });
                }
                // a pause mid-reply (e.g. a tool call) shows as thinking
                if matches!(state, State::Replying) && !s.turn_done {
                    s.set_state(if playing { "speaking" } else { "thinking" });
                }
            }
            was_playing = playing;
            refractory = u32::saturating_sub(refractory, 1);
            for v in vad_fr.push(&f) {
                let voiced = vad.predict_f32(&v) >= cfg.listen.vad_threshold;
                if voiced {
                    last_voice = Instant::now();
                }
                if let State::Listening(u) = &mut state {
                    u.update(voiced);
                }
            }
            let talking_over = matches!(state, State::Replying) && last_voice.elapsed() < DUCK_HOLD;
            io.player.set_gain(if talking_over { cfg.audio.duck } else { 1.0 });

            let score = wake.push(&f)?;
            if verbose && let Some(sc) = score.filter(|sc| *sc > 0.1) {
                eprintln!("  [{t:6.2}s] wake {sc:.2}");
            }
            if let Some(sc) = score {
                above = if sc >= cfg.wake.threshold { above + 1 } else { 0 };
                let near = cfg.wake.near > 0.0 && sc >= cfg.wake.near;
                let settled = idle_since.elapsed() >= NEAR_HOLD && last_near.elapsed() >= NEAR_HOLD;
                if near && settled && matches!(state, State::Idle) {
                    last_near = Instant::now();
                    s.hooks.emit("near_wake", json!({ "score": sc }));
                }
            }
            let woken = matches!(&state, State::Listening(u) if !u.follow_up);
            if score.is_some() && above >= cfg.wake.patience && refractory == 0 && !woken && !aec.own_voice() {
                refractory = REFRACTORY_FRAMES;
                above = 0;
                uplink.clear();
                if matches!(state, State::Replying) {
                    s.cancel()?;
                    io.player.clear();
                }
                eprintln!("● listening");
                s.begin(None, true)?;
                s.hooks.emit("wake", json!({}));
                s.set_state("listening");
                state = State::Listening(Utterance::default());
                vad.reset();
                continue;
            }

            let State::Listening(u) = &mut state else { continue };
            uplink.extend(to_pcm(&f));
            if uplink.len() >= UPLINK {
                s.conn.audio(&uplink)?;
                uplink.clear();
            }
            match u.verdict(&cfg.listen) {
                Verdict::Continue => {}
                Verdict::Done => {
                    s.conn.audio(&uplink)?;
                    uplink.clear();
                    s.conn.send(&Msg::AudioEnd { turn: s.turn })?;
                    s.set_state("thinking");
                    state = State::Replying;
                }
                Verdict::Abandon => {
                    uplink.clear();
                    s.cancel()?;
                    eprintln!("(no speech, back to sleep)");
                    s.set_state("idle");
                    state = State::Idle;
                    idle_since = Instant::now();
                }
            }
        }
    }
    Ok(())
}
