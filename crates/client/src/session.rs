// SPDX-License-Identifier: GPL-3.0-or-later
//! Connection to the server: handshake, reader thread, turn bookkeeping, console output and plugin hooks.

use crate::audio::Player;
use crate::config::Config;
use crate::dsp::Resampler;
use anyhow::{Result, bail};
use proto::{Frame, Link, Msg, from_pcm};
use script::Plugins;
use serde_json::{Value, json};
use std::io::Write;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::Arc;
use std::time::Duration;

const HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(10);

pub struct Conn(Sender<Frame>);

impl Conn {
    pub fn send(&self, m: &Msg) -> Result<()> {
        Ok(self.0.send(Frame::Msg(m.clone()))?)
    }
    pub fn audio(&self, pcm: &[i16]) -> Result<()> {
        Ok(self.0.send(Frame::Audio(pcm.to_vec()))?)
    }
}

enum Job {
    Emit(String, Value),
    Call { id: String, name: String, args: Value },
}

/// Runs Lua plugins on their own thread so slow hooks never stall audio.
pub struct Hooks(Sender<Job>);

impl Hooks {
    fn start(plugins: Plugins, conn: Arc<Conn>) -> Self {
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || {
            for job in rx {
                match job {
                    Job::Emit(event, payload) => plugins.emit(&event, &payload),
                    Job::Call { id, name, args } => {
                        let result = plugins.call(&name, &args, None).unwrap_or_else(|e| json!({ "error": format!("{e:#}") }));
                        let _ = conn.send(&Msg::ToolResult { id, result });
                    }
                }
            }
        });
        Self(tx)
    }

    pub fn emit(&self, event: &str, payload: Value) {
        let _ = self.0.send(Job::Emit(event.into(), payload));
    }
}

pub struct Session {
    pub conn: Arc<Conn>,
    pub hooks: Hooks,
    pub name: String,
    pub turn: u32,
    /// Server finished sending everything for `turn`.
    pub turn_done: bool,
    /// The finished reply asked something.
    pub follow_up: bool,
    active: Arc<AtomicU32>,
    events: Receiver<Msg>,
    printing: bool,
    reply: String,
    /// Last state given to the `state` hook.
    state: &'static str,
}

impl Session {
    pub fn connect(cfg: &Config, player: Arc<Player>, play_rate: u32) -> Result<Self> {
        let plugins = Plugins::load(&cfg.plugins, &cfg.plugin, &cfg.base)?;
        let Link { tx: out, rx } = proto::connect(&cfg.server)
            .map_err(|e| anyhow::anyhow!("connecting to {}: {e}", cfg.server))?;
        let conn = Arc::new(Conn(out));
        conn.send(&Msg::Hello {
            version: proto::VERSION,
            token: cfg.token.clone(),
            client: hostname(),
            tools: plugins.specs(),
        })?;
        let name = match rx.recv_timeout(HANDSHAKE_TIMEOUT) {
            Ok(Frame::Msg(Msg::Welcome { name, .. })) => name,
            Ok(Frame::Msg(Msg::Error { message, .. })) => bail!("server refused: {message}"),
            other => bail!("unexpected handshake reply: {other:?}"),
        };

        let active = Arc::new(AtomicU32::new(0));
        let (tx, events) = mpsc::channel();
        let act = active.clone();
        std::thread::spawn(move || {
            let mut audio_turn = 0;
            let mut resampler = Resampler::new(play_rate, play_rate);
            for frame in rx {
                match frame {
                    Frame::Audio(pcm) => {
                        if audio_turn == act.load(Ordering::Relaxed) {
                            player.push(&resampler.process(&from_pcm(&pcm)));
                        }
                    }
                    Frame::Msg(m) => {
                        if let Msg::AudioStart { turn, rate } = m {
                            audio_turn = turn;
                            resampler = Resampler::new(rate, play_rate);
                        }
                        if tx.send(m).is_err() {
                            break;
                        }
                    }
                }
            }
        });
        let hooks = Hooks::start(plugins, conn.clone());
        Ok(Self { conn, hooks, name, turn: 0, turn_done: true, follow_up: false, active, events, printing: false, reply: String::new(), state: "" })
    }

    /// Emits `state` to the hooks when it changes.
    pub fn set_state(&mut self, state: &'static str) {
        if self.state != state {
            self.state = state;
            self.hooks.emit("state", json!({ "state": state }));
        }
    }

    /// Starts a new turn: text, or voice when `text` is None (audio frames follow).
    pub fn begin(&mut self, text: Option<String>, speak: bool) -> Result<()> {
        self.turn += 1;
        self.turn_done = false;
        self.follow_up = false;
        self.active.store(self.turn, Ordering::Relaxed);
        self.conn.send(&Msg::TurnStart { turn: self.turn, text, speak })
    }

    pub fn cancel(&mut self) -> Result<()> {
        self.end_reply();
        self.turn_done = true;
        self.active.store(0, Ordering::Relaxed);
        self.conn.send(&Msg::Cancel { turn: self.turn })
    }

    /// Handles pending server messages, waiting up to `wait` for the first one.
    pub fn poll(&mut self, wait: Duration) -> Result<()> {
        match self.events.recv_timeout(wait) {
            Ok(m) => self.handle(m),
            Err(RecvTimeoutError::Timeout) => return Ok(()),
            Err(RecvTimeoutError::Disconnected) => bail!("server closed the connection"),
        }
        while let Ok(m) = self.events.try_recv() {
            self.handle(m);
        }
        Ok(())
    }

    fn handle(&mut self, m: Msg) {
        let current = |t: u32| t == self.turn;
        match m {
            Msg::Transcript { turn, text } if current(turn) => {
                if text.is_empty() {
                    eprintln!("(didn't catch that)");
                } else {
                    println!("you> {text}");
                }
                self.hooks.emit("transcript", json!({ "text": text }));
            }
            Msg::Reply { turn, delta } if current(turn) => {
                if !self.printing {
                    print!("{}> ", self.name);
                    self.printing = true;
                }
                print!("{delta}");
                let _ = std::io::stdout().flush();
                self.reply.push_str(&delta);
                self.hooks.emit("delta", json!({ "text": delta }));
            }
            Msg::Tool { turn, name } if current(turn) => {
                eprintln!("  · {name}");
                self.hooks.emit("tool", json!({ "name": name }));
            }
            Msg::AudioStart { turn, .. } if current(turn) => self.set_state("speaking"),
            Msg::TurnEnd { turn, follow_up } if current(turn) => {
                self.end_reply();
                self.turn_done = true;
                self.follow_up = follow_up;
            }
            Msg::ToolCall { id, name, args } => {
                eprintln!("  · {name} (here)");
                let _ = self.hooks.0.send(Job::Call { id, name, args });
            }
            Msg::Thought { text } => {
                println!("{} thinks: {text}", self.name);
                self.hooks.emit("thought", json!({ "text": text }));
            }
            Msg::Error { message, .. } => eprintln!("error: {message}"),
            _ => {}
        }
    }

    fn end_reply(&mut self) {
        if self.printing {
            println!();
            self.printing = false;
            self.hooks.emit("reply", json!({ "text": std::mem::take(&mut self.reply) }));
        }
    }
}

fn hostname() -> String {
    std::fs::read_to_string("/etc/hostname").map(|s| s.trim().to_string()).unwrap_or_else(|_| "client".into())
}
