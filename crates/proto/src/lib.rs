// SPDX-License-Identifier: GPL-3.0-or-later
//! Wire protocol: one WebSocket per client.
//! Text frames carry JSON `Msg`; binary frames carry PCM s16le mono audio.

mod link;

pub use link::{Link, accept, close_all, connect};
use serde::{Deserialize, Serialize};
use serde_json::Value;

pub const VERSION: u32 = 1;
pub const MIC_RATE: u32 = 16_000;
pub const DEFAULT_PORT: u16 = 7700;
pub const MAX_MESSAGE: usize = 1 << 20;
/// Environment variable holding the shared token; it overrides `token` in the configs.
pub const SECRET_ENV: &str = "THAKKALI_SECRET";

pub fn secret() -> Option<String> {
    std::env::var(SECRET_ENV).ok().filter(|s| !s.is_empty())
}

/// Token comparison that takes the same time wherever the first difference is.
pub fn token_matches(given: &str, expected: &str) -> bool {
    given.len() == expected.len() && given.bytes().zip(expected.bytes()).fold(0, |acc, (a, b)| acc | (a ^ b)) == 0
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub struct ToolSpec {
    pub name: String,
    pub description: String,
    pub parameters: Value,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Msg {
    Hello { version: u32, token: String, client: String, tools: Vec<ToolSpec> },
    Welcome { session: u64, name: String },
    TurnStart { turn: u32, text: Option<String>, speak: bool },
    AudioEnd { turn: u32 },
    Cancel { turn: u32 },
    Transcript { turn: u32, text: String },
    Reply { turn: u32, delta: String },
    Tool { turn: u32, name: String },
    AudioStart { turn: u32, rate: u32 },
    /// `follow_up`: the reply ended with a question, so listen for the answer.
    TurnEnd { turn: u32, #[serde(default)] follow_up: bool },
    ToolCall { id: String, name: String, args: Value },
    ToolResult { id: String, result: Value },
    Error { turn: Option<u32>, message: String },
    Thought { text: String },
}

#[derive(Debug, Clone, PartialEq)]
pub enum Frame {
    Msg(Msg),
    Audio(Vec<i16>),
}

pub fn to_pcm(samples: &[f32]) -> Vec<i16> {
    samples.iter().map(|s| (s.clamp(-1.0, 1.0) * i16::MAX as f32) as i16).collect()
}

pub fn from_pcm(pcm: &[i16]) -> Vec<f32> {
    pcm.iter().map(|&s| s as f32 / i16::MAX as f32).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::TcpListener;
    use std::time::Duration;

    #[test]
    fn tokens() {
        assert!(token_matches("s3cret", "s3cret"));
        assert!(!token_matches("s3cres", "s3cret"));
        assert!(!token_matches("s3c", "s3cret"));
    }

    #[test]
    fn json_shape() {
        let s = serde_json::to_string(&Msg::AudioEnd { turn: 1 }).unwrap();
        assert_eq!(s, r#"{"type":"audio_end","turn":1}"#);
        let old: Msg = serde_json::from_str(r#"{"type":"turn_end","turn":1}"#).unwrap();
        assert_eq!(old, Msg::TurnEnd { turn: 1, follow_up: false });
    }

    #[test]
    fn websocket_roundtrip() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let server = std::thread::spawn(move || {
            let link = accept(listener.accept().unwrap().0).unwrap();
            for _ in 0..2 {
                let f = link.rx.recv_timeout(Duration::from_secs(5)).unwrap();
                link.tx.send(f).unwrap();
            }
        });
        let link = connect(&format!("ws://{addr}")).unwrap();
        let msg = Frame::Msg(Msg::TurnStart { turn: 7, text: Some("hi".into()), speak: true });
        let audio = Frame::Audio(vec![1, -2, i16::MAX]);
        link.tx.send(msg.clone()).unwrap();
        link.tx.send(audio.clone()).unwrap();
        assert_eq!(link.rx.recv_timeout(Duration::from_secs(5)).unwrap(), msg);
        assert_eq!(link.rx.recv_timeout(Duration::from_secs(5)).unwrap(), audio);
        server.join().unwrap();
        assert!(link.rx.recv_timeout(Duration::from_secs(5)).is_err(), "closed after peer exits");
    }
}
