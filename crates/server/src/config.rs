// SPDX-License-Identifier: GPL-3.0-or-later
use anyhow::{Context, Result};
use serde::Deserialize;
use serde_json::Value;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

#[derive(Deserialize)]
pub struct Config {
    pub name: String,
    #[serde(default = "defaults::listen")]
    pub listen: String,
    #[serde(default)]
    pub token: String,
    pub prompt: PathBuf,
    #[serde(default)]
    pub vars: BTreeMap<String, String>,
    #[serde(default = "defaults::history")]
    pub history: usize,
    pub plugins: PathBuf,
    #[serde(default)]
    pub plugin: Value,
    pub llm: Llm,
    pub stt: Stt,
    pub tts: Tts,
}

#[derive(Deserialize, Clone)]
pub struct Llm {
    pub url: String,
    #[serde(default)]
    pub model: String,
    #[serde(default)]
    pub api_key: String,
    #[serde(default = "defaults::temperature")]
    pub temperature: f32,
    #[serde(default = "defaults::max_tokens")]
    pub max_tokens: u32,
    #[serde(default)]
    pub extra: Value,
}

#[derive(Deserialize)]
pub struct Stt {
    pub model_type: String,
    pub encoder: PathBuf,
    pub decoder: PathBuf,
    pub joiner: PathBuf,
    pub tokens: PathBuf,
    #[serde(default = "defaults::provider")]
    pub provider: String,
    #[serde(default = "defaults::threads")]
    pub threads: i32,
}

#[derive(Deserialize)]
pub struct Tts {
    pub model: PathBuf,
    pub tokens: PathBuf,
    #[serde(default = "defaults::voice")]
    pub voice: String,
    #[serde(default = "defaults::provider")]
    pub provider: String,
    #[serde(default = "defaults::threads")]
    pub threads: i32,
    #[serde(default = "defaults::speed")]
    pub speed: f32,
    #[serde(default)]
    pub speaker: i32,
}

mod defaults {
    pub fn listen() -> String { "0.0.0.0:7700".into() }
    pub fn history() -> usize { 6 }
    pub fn temperature() -> f32 { 0.6 }
    pub fn max_tokens() -> u32 { 400 }
    pub fn provider() -> String { "cpu".into() }
    pub fn threads() -> i32 { 4 }
    pub fn speed() -> f32 { 1.0 }
    pub fn voice() -> String { String::new() }
}

impl Config {
    /// Loads a TOML config; relative paths resolve against the config file's directory.
    pub fn load(path: &Path) -> Result<Self> {
        let text = std::fs::read_to_string(path)
            .with_context(|| format!("reading {} (run `companiond setup` to create one)", path.display()))?;
        let mut c: Config = toml::from_str(&text).with_context(|| format!("parsing {}", path.display()))?;
        let base = path.parent().unwrap_or(Path::new("."));
        for p in [
            &mut c.prompt, &mut c.plugins,
            &mut c.stt.encoder, &mut c.stt.decoder, &mut c.stt.joiner, &mut c.stt.tokens,
            &mut c.tts.model, &mut c.tts.tokens,
        ] {
            *p = base.join(&*p);
        }
        Ok(c)
    }

    /// The system prompt with `{{name}}`, `{{date}}` and every `[vars]` key substituted.
    pub fn system_prompt(&self) -> Result<String> {
        let mut s = std::fs::read_to_string(&self.prompt).with_context(|| format!("reading {}", self.prompt.display()))?;
        s = s.replace("{{name}}", &self.name);
        s = s.replace("{{date}}", &chrono::Local::now().format("%A, %-d %B %Y").to_string());
        for (k, v) in &self.vars {
            s = s.replace(&format!("{{{{{k}}}}}"), v);
        }
        Ok(s)
    }
}
