// SPDX-License-Identifier: GPL-3.0-or-later
//! One client connection: reads frames, runs turns (STT → LLM/tools → TTS), writes replies.

use crate::config::Config;
use crate::llm::Llm;
use crate::speech::{Stt, Tts};
use crate::text::{Sentences, asks, one_line, speakable};
use anyhow::{Result, bail};
use proto::{Frame, Link, Msg, ToolSpec, from_pcm, to_pcm};
use script::{Plugins, speak_of};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::hash::{BuildHasher, RandomState};
use std::io::{Read, Write};
use std::net::TcpStream;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

const MAX_TOOL_ROUNDS: usize = 4;
const MAX_UTTERANCE: usize = proto::MIC_RATE as usize * 30;
const REMOTE_TOOL_TIMEOUT: Duration = Duration::from_secs(20);
const HELLO_TIMEOUT: Duration = Duration::from_secs(10);
const KEEP_THOUGHTS: usize = 5;
/// How much of a tool result the history keeps.
const HISTORY_RESULT: usize = 300;
const HEALTH: &[u8] = b"HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: 15\r\nConnection: close\r\n\r\n{\"status\":\"ok\"}";

pub struct Engines {
    pub cfg: Config,
    pub stt: Stt,
    pub tts: Tts,
    pub llm: Llm,
    /// The LLM with `[thoughts]` sampling, when idle thoughts are on.
    pub muse: Option<Llm>,
    pub plugins: Plugins,
}

struct Out(Sender<Frame>);

impl Out {
    fn msg(&self, m: &Msg) -> Result<()> {
        Ok(self.0.send(Frame::Msg(m.clone()))?)
    }
    fn audio(&self, pcm: &[i16]) -> Result<()> {
        Ok(self.0.send(Frame::Audio(pcm.to_vec()))?)
    }
}

struct Session {
    eng: Arc<Engines>,
    out: Out,
    remote_tools: Vec<ToolSpec>,
    /// Recent turns: what the user said, the tool calls with shortened results, and the reply.
    history: Mutex<Vec<Vec<Value>>>,
    pending: Mutex<HashMap<String, Sender<Value>>>,
    calls: AtomicU64,
    last_active: Mutex<Instant>,
    running: AtomicUsize,
    /// Set when a turn starts, to abandon a thought being generated.
    hush: AtomicBool,
    thoughts: Mutex<Vec<String>>,
}

struct Turn {
    id: u32,
    speak: bool,
    audio: Option<Vec<i16>>,
    cancel: Arc<AtomicBool>,
}

enum Input {
    Text(String),
    Audio(Vec<i16>),
}

/// Answers `GET /health` on the WebSocket port. Models load before the server listens, so up means ready.
fn health(mut stream: &TcpStream) -> std::io::Result<bool> {
    let mut head = [0; 1024];
    let n = stream.peek(&mut head)?;
    let asked = head[..n].starts_with(b"GET /health ");
    if asked {
        stream.read(&mut head)?; // closing with the request unread would reset the connection
        stream.write_all(HEALTH)?;
    }
    Ok(asked)
}

pub fn handle(stream: TcpStream, eng: Arc<Engines>, id: u64) -> Result<()> {
    if health(&stream)? {
        return Ok(());
    }
    let Link { tx, rx } = proto::accept(stream)?;
    let Ok(Frame::Msg(Msg::Hello { version, token, client, tools })) = rx.recv_timeout(HELLO_TIMEOUT) else {
        bail!("expected hello");
    };
    let out = Out(tx);
    if version != proto::VERSION || (!eng.cfg.token.is_empty() && !proto::token_matches(&token, &eng.cfg.token)) {
        out.msg(&Msg::Error { turn: None, message: "unsupported version or bad token".into() })?;
        bail!("rejected {client}");
    }
    eprintln!("session {id}: {client} connected ({} client tools)", tools.len());
    out.msg(&Msg::Welcome { session: id, name: eng.cfg.name.clone() })?;

    let s = Arc::new(Session {
        eng,
        out,
        remote_tools: tools,
        history: Mutex::new(Vec::new()),
        pending: Mutex::new(HashMap::new()),
        calls: AtomicU64::new(0),
        last_active: Mutex::new(Instant::now()),
        running: AtomicUsize::new(0),
        hush: AtomicBool::new(false),
        thoughts: Mutex::new(Vec::new()),
    });
    let (_stop_muse, stop) = mpsc::channel::<()>();
    if s.eng.muse.is_some() {
        let s = s.clone();
        thread::spawn(move || muse(&s, &stop));
    }
    let mut current: Option<Turn> = None;
    for frame in rx {
        *s.last_active.lock().unwrap() = Instant::now();
        match frame {
            Frame::Audio(pcm) => {
                if let Some(buf) = current.as_mut().and_then(|t| t.audio.as_mut())
                    && buf.len() < MAX_UTTERANCE
                {
                    buf.extend(pcm);
                }
            }
            Frame::Msg(Msg::TurnStart { turn, text, speak }) => {
                s.hush.store(true, Ordering::Relaxed);
                if let Some(t) = current.take() {
                    t.cancel.store(true, Ordering::Relaxed);
                }
                let t = Turn { id: turn, speak, audio: text.is_none().then(Vec::new), cancel: Arc::default() };
                if let Some(text) = text {
                    start(&s, &t, Input::Text(text));
                }
                current = Some(t);
            }
            Frame::Msg(Msg::AudioEnd { turn }) => {
                if let Some(t) = current.as_mut().filter(|t| t.id == turn)
                    && let Some(audio) = t.audio.take()
                {
                    start(&s, t, Input::Audio(audio));
                }
            }
            Frame::Msg(Msg::Cancel { turn }) => {
                if let Some(t) = current.as_ref().filter(|t| t.id == turn) {
                    t.cancel.store(true, Ordering::Relaxed);
                }
            }
            Frame::Msg(Msg::ToolResult { id, result }) => {
                if let Some(tx) = s.pending.lock().unwrap().remove(&id) {
                    let _ = tx.send(result);
                }
            }
            Frame::Msg(m) => eprintln!("session {id}: ignoring {m:?}"),
        }
    }
    if let Some(t) = current {
        t.cancel.store(true, Ordering::Relaxed);
    }
    eprintln!("session {id}: closed");
    Ok(())
}

fn start(s: &Arc<Session>, t: &Turn, input: Input) {
    let (s, id, speak, cancel) = (s.clone(), t.id, t.speak, t.cancel.clone());
    s.running.fetch_add(1, Ordering::Relaxed);
    thread::spawn(move || {
        let follow_up = run_turn(&s, id, input, speak, &cancel).unwrap_or_else(|e| {
            eprintln!("turn {id}: {e:#}");
            let _ = s.out.msg(&Msg::Error { turn: Some(id), message: format!("{e:#}") });
            false
        });
        let _ = s.out.msg(&Msg::TurnEnd { turn: id, follow_up });
        *s.last_active.lock().unwrap() = Instant::now();
        s.running.fetch_sub(1, Ordering::Relaxed);
    });
}

/// Returns whether the reply asks the user something.
fn run_turn(s: &Arc<Session>, turn: u32, input: Input, speak: bool, cancel: &Arc<AtomicBool>) -> Result<bool> {
    let text = match input {
        Input::Text(t) => t,
        Input::Audio(pcm) => s.eng.stt.transcribe(proto::MIC_RATE, &from_pcm(&pcm)),
    };
    s.out.msg(&Msg::Transcript { turn, text: text.clone() })?;
    if text.is_empty() || cancel.load(Ordering::Relaxed) {
        return Ok(false);
    }
    s.eng.plugins.emit("transcript", &json!({ "text": text }));

    let voice = Voice::start(s.clone(), turn, speak, cancel.clone());
    let reply = respond(s, turn, &text, &voice, cancel);
    voice.finish();
    let (reply, used) = reply?;
    if cancel.load(Ordering::Relaxed) {
        return Ok(false);
    }
    let follow_up = asks(&reply);
    s.eng.plugins.emit("reply", &json!({ "text": text, "reply": reply }));
    let mut entry = vec![json!({ "role": "user", "content": text })];
    entry.extend(used);
    entry.push(json!({ "role": "assistant", "content": reply }));
    let mut h = s.history.lock().unwrap();
    h.push(entry);
    let drop = h.len().saturating_sub(s.eng.cfg.history);
    h.drain(..drop);
    Ok(follow_up)
}

/// Answers one turn: the reply, and the tool calls it took with their (shortened) results for the history.
fn respond(s: &Session, turn: u32, text: &str, voice: &Voice, cancel: &AtomicBool) -> Result<(String, Vec<Value>)> {
    let say = |said: &str| -> Result<String> {
        s.out.msg(&Msg::Reply { turn, delta: said.to_string() })?;
        voice.say(said);
        Ok(said.to_string())
    };

    // intents: the first matching tool with something to say answers; one that passes leaves it to the next
    for name in s.eng.plugins.intents(text) {
        let out = s.eng.plugins.call(&name, &json!({}), Some(text))?;
        if let Some(said) = speak_of(&out) {
            s.out.msg(&Msg::Tool { turn, name: name.clone() })?;
            let args = out.get("args").cloned().unwrap_or(json!({}));
            let call = json!({ "id": "intent", "type": "function", "function": { "name": name, "arguments": args.to_string() } });
            let used = vec![
                json!({ "role": "assistant", "content": "", "tool_calls": [call] }),
                json!({ "role": "tool", "tool_call_id": "intent", "content": said }),
            ];
            return Ok((say(said)?, used));
        }
    }

    let mut messages = vec![json!({ "role": "system", "content": system_prompt(&s.eng.cfg, &s.eng.plugins)? })];
    messages.extend(s.history.lock().unwrap().iter().flatten().cloned());
    messages.push(json!({ "role": "user", "content": text }));
    let mut tools = s.eng.plugins.specs();
    tools.extend(s.remote_tools.iter().cloned());

    let mut reply = String::new();
    let mut used = Vec::new();
    for _ in 0..MAX_TOOL_ROUNDS {
        let mut sentences = Sentences::default();
        let c = s.eng.llm.chat(&messages, &tools, cancel, |d| {
            reply.push_str(d);
            let _ = s.out.msg(&Msg::Reply { turn, delta: d.to_string() });
            sentences.push(d).iter().for_each(|x| voice.say(x));
        })?;
        if let Some(rest) = sentences.flush() {
            voice.say(&rest);
        }
        if c.tool_calls.is_empty() || cancel.load(Ordering::Relaxed) {
            break;
        }
        let calls: Vec<Value> = c
            .tool_calls
            .iter()
            .map(|t| json!({ "id": t.id, "type": "function", "function": { "name": t.name, "arguments": t.args } }))
            .collect();
        used.push(json!({ "role": "assistant", "content": "", "tool_calls": calls.clone() }));
        messages.push(json!({ "role": "assistant", "content": c.text, "tool_calls": calls }));
        for call in c.tool_calls {
            s.out.msg(&Msg::Tool { turn, name: call.name.clone() })?;
            let args = serde_json::from_str(&call.args).unwrap_or(json!({}));
            let result = s.call_tool(&call.name, &args).unwrap_or_else(|e| json!({ "error": format!("{e:#}") }));
            if let Some(said) = speak_of(&result) {
                used.push(json!({ "role": "tool", "tool_call_id": call.id, "content": said }));
                return Ok((reply + &say(said)?, used));
            }
            let content = result.as_str().map(String::from).unwrap_or_else(|| result.to_string());
            used.push(json!({ "role": "tool", "tool_call_id": call.id, "content": brief(&content) }));
            messages.push(json!({ "role": "tool", "tool_call_id": call.id, "content": content }));
        }
    }
    Ok((reply, used))
}

/// A tool result as the history keeps it: one line of at most `HISTORY_RESULT` characters.
fn brief(s: &str) -> String {
    let s = s.split_whitespace().collect::<Vec<_>>().join(" ");
    match s.char_indices().nth(HISTORY_RESULT) {
        Some((i, _)) => format!("{}…", &s[..i]),
        None => s,
    }
}

/// The system prompt as the LLM gets it: `prompt`, `prompt_dir` files, then what plugins add.
pub fn system_prompt(cfg: &Config, plugins: &Plugins) -> Result<String> {
    let mut parts = vec![cfg.system_prompt()?];
    parts.extend(plugins.prompts().iter().map(|p| p.trim().to_string()));
    Ok(parts.join("\n\n"))
}

/// Sends a thought now and then while the session is quiet, until `stop` disconnects.
fn muse(s: &Session, stop: &Receiver<()>) {
    let (Some(llm), Some(cfg)) = (&s.eng.muse, &s.eng.cfg.thoughts) else { return };
    let [lo, hi] = cfg.every;
    loop {
        let wait = Duration::from_secs(lo + RandomState::new().hash_one(Instant::now()) % (hi.saturating_sub(lo) + 1));
        if stop.recv_timeout(wait) != Err(RecvTimeoutError::Timeout) {
            return;
        }
        if s.quiet() < wait {
            continue;
        }
        match s.think(llm) {
            Ok(Some(text)) if s.quiet() >= wait => {
                if s.out.msg(&Msg::Thought { text }).is_err() {
                    return;
                }
            }
            Ok(_) => {}
            Err(e) => eprintln!("thought: {e:#}"),
        }
    }
}

impl Session {
    /// How long nothing has happened: no frames from the client and no turn running.
    fn quiet(&self) -> Duration {
        if self.running.load(Ordering::Relaxed) > 0 {
            return Duration::ZERO;
        }
        self.last_active.lock().unwrap().elapsed()
    }

    fn think(&self, llm: &Llm) -> Result<Option<String>> {
        let Some(cfg) = &self.eng.cfg.thoughts else { return Ok(None) };
        let mut context = Vec::new();
        let history: Vec<String> = self.history.lock().unwrap().iter().rev().take(2).rev()
            .flat_map(|t| [t.first(), t.last()].into_iter().flatten())
            .map(|m| format!("{}: {}", if m["role"] == "user" { "them" } else { "you" }, m["content"].as_str().unwrap_or("")))
            .collect();
        if !history.is_empty() {
            context.push(format!("Recent conversation:\n{}", history.join("\n")));
        }
        let past = self.thoughts.lock().unwrap().join("\n");
        if !past.is_empty() {
            context.push(format!("Your earlier thoughts:\n{past}"));
        }
        context.push("Your next thought:".into());
        let messages = [
            json!({ "role": "system", "content": self.eng.cfg.render(&cfg.prompt)? }),
            json!({ "role": "user", "content": context.join("\n\n") }),
        ];
        self.hush.store(false, Ordering::Relaxed);
        let c = llm.chat(&messages, &[], &self.hush, |_| {})?;
        if self.hush.load(Ordering::Relaxed) {
            return Ok(None);
        }
        let Some(text) = one_line(&c.text) else { return Ok(None) };
        let mut past = self.thoughts.lock().unwrap();
        past.push(text.clone());
        if past.len() > KEEP_THOUGHTS {
            past.remove(0);
        }
        Ok(Some(text))
    }

    fn call_tool(&self, name: &str, args: &Value) -> Result<Value> {
        if self.eng.plugins.has(name) {
            return self.eng.plugins.call(name, args, None);
        }
        if !self.remote_tools.iter().any(|t| t.name == name) {
            bail!("unknown tool {name}");
        }
        let id = format!("c{}", self.calls.fetch_add(1, Ordering::Relaxed));
        let (tx, rx) = mpsc::channel();
        self.pending.lock().unwrap().insert(id.clone(), tx);
        self.out.msg(&Msg::ToolCall { id: id.clone(), name: name.into(), args: args.clone() })?;
        let res = rx.recv_timeout(REMOTE_TOOL_TIMEOUT);
        self.pending.lock().unwrap().remove(&id);
        Ok(res?)
    }
}

/// Speaks sentences on a worker thread so synthesis overlaps generation.
struct Voice {
    tx: Option<Sender<String>>,
    worker: Option<JoinHandle<()>>,
}

impl Voice {
    fn start(s: Arc<Session>, turn: u32, enabled: bool, cancel: Arc<AtomicBool>) -> Self {
        if !enabled {
            return Self { tx: None, worker: None };
        }
        let (tx, rx) = mpsc::channel::<String>();
        let worker = thread::spawn(move || {
            let rate = s.eng.tts.rate();
            let mut started = false;
            for sentence in rx {
                let text = speakable(&sentence);
                if text.is_empty() || cancel.load(Ordering::Relaxed) {
                    continue;
                }
                let pcm = to_pcm(&s.eng.tts.synth(&text));
                if !started {
                    started = s.out.msg(&Msg::AudioStart { turn, rate }).is_ok();
                }
                for chunk in pcm.chunks(rate as usize / 10) {
                    if cancel.load(Ordering::Relaxed) || s.out.audio(chunk).is_err() {
                        break;
                    }
                }
            }
        });
        Self { tx: Some(tx), worker: Some(worker) }
    }

    fn say(&self, sentence: &str) {
        if let Some(tx) = &self.tx {
            let _ = tx.send(sentence.to_string());
        }
    }

    fn finish(mut self) {
        self.tx.take();
        if let Some(w) = self.worker.take() {
            let _ = w.join();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::TcpListener;

    #[test]
    fn brief_results() {
        assert_eq!(brief(" a\n\n b  "), "a b");
        let long = "é".repeat(HISTORY_RESULT + 5);
        assert_eq!(brief(&long), "é".repeat(HISTORY_RESULT) + "…");
    }

    #[test]
    fn answers_health() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        for (request, ok) in [("GET /health HTTP/1.1\r\n\r\n", true), ("GET / HTTP/1.1\r\n\r\n", false)] {
            let mut client = TcpStream::connect(listener.local_addr().unwrap()).unwrap();
            client.write_all(request.as_bytes()).unwrap();
            let server = listener.accept().unwrap().0;
            assert_eq!(health(&server).unwrap(), ok);
            if ok {
                drop(server);
                let mut reply = String::new();
                client.read_to_string(&mut reply).unwrap();
                assert!(reply.starts_with("HTTP/1.1 200 OK") && reply.ends_with("{\"status\":\"ok\"}"), "{reply}");
            }
        }
    }
}
