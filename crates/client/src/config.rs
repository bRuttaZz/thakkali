// SPDX-License-Identifier: GPL-3.0-or-later
use anyhow::{Context, Result};
use serde::Deserialize;
use serde_json::Value;
use std::path::{Path, PathBuf};

#[derive(Deserialize)]
pub struct Config {
    pub server: String,
    #[serde(default)]
    pub token: String,
    pub plugins: PathBuf,
    #[serde(default)]
    pub plugin: Value,
    pub wake: Wake,
    #[serde(default)]
    pub listen: Listen,
    #[serde(default)]
    pub audio: Audio,
    /// Directory of the config file.
    #[serde(skip)]
    pub base: PathBuf,
}

#[derive(Deserialize)]
pub struct Wake {
    pub melspectrogram: PathBuf,
    pub embedding: PathBuf,
    pub model: PathBuf,
    #[serde(default = "defaults::half")]
    pub threshold: f32,
    /// Consecutive 80 ms scores at or above the threshold needed to wake.
    #[serde(default = "defaults::one")]
    pub patience: u32,
    /// A score at or above this, while idle, emits `near_wake` (0 = off).
    #[serde(default)]
    pub near: f32,
}

#[derive(Deserialize)]
#[serde(default)]
pub struct Listen {
    pub vad_threshold: f32,
    pub end_silence_ms: u32,
    pub start_timeout_ms: u32,
    pub max_ms: u32,
    /// After a reply that asks something: how long to wait for an answer without the wake word (0 = off).
    pub follow_up_ms: u32,
    /// `end_silence_ms` for such an answer.
    pub follow_up_silence_ms: u32,
}

impl Default for Listen {
    fn default() -> Self {
        Self { vad_threshold: 0.5, end_silence_ms: 700, start_timeout_ms: 5000, max_ms: 15000, follow_up_ms: 7000, follow_up_silence_ms: 1000 }
    }
}

#[derive(Deserialize)]
#[serde(default)]
pub struct Audio {
    pub input: String,
    pub output: String,
    pub echo_cancel: bool,
    pub noise_suppression: bool,
    pub gain_control: bool,
    /// Playback volume while the user talks over a reply (helps barge-in).
    pub duck: f32,
}

impl Default for Audio {
    fn default() -> Self {
        Self { input: String::new(), output: String::new(), echo_cancel: true, noise_suppression: false, gain_control: false, duck: 0.3 }
    }
}

mod defaults {
    pub fn half() -> f32 { 0.5 }
    pub fn one() -> u32 { 1 }
}

impl Config {
    pub fn load(path: &Path) -> Result<Self> {
        let text = std::fs::read_to_string(path)
            .with_context(|| format!("reading {} (run `thakkali setup` to create one)", path.display()))?;
        let mut c: Config = toml::from_str(&text).with_context(|| format!("parsing {}", path.display()))?;
        let base = path.parent().unwrap_or(Path::new("."));
        for p in [&mut c.plugins, &mut c.wake.melspectrogram, &mut c.wake.embedding, &mut c.wake.model] {
            *p = base.join(&*p);
        }
        c.base = base.to_path_buf();
        if let Some(secret) = proto::secret() {
            c.token = secret;
        }
        Ok(c)
    }
}
