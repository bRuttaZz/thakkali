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
    /// Every `*.md` here is appended to the system prompt, in file name order.
    pub prompt_dir: Option<PathBuf>,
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
    pub thoughts: Option<Thoughts>,
    /// Directory of the config file.
    #[serde(skip)]
    pub base: PathBuf,
}

/// Idle thoughts: short musings generated while a client is connected and quiet.
#[derive(Deserialize)]
pub struct Thoughts {
    #[serde(default = "defaults::yes")]
    pub enabled: bool,
    pub prompt: PathBuf,
    /// Seconds of quiet before a thought, picked at random in this range.
    #[serde(default = "defaults::every")]
    pub every: [u64; 2],
    #[serde(default = "defaults::thought_temperature")]
    pub temperature: f32,
    #[serde(default = "defaults::thought_tokens")]
    pub max_tokens: u32,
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
    pub fn yes() -> bool { true }
    pub fn every() -> [u64; 2] { [90, 300] }
    pub fn thought_temperature() -> f32 { 1.0 }
    pub fn thought_tokens() -> u32 { 40 }
}

impl Config {
    /// Loads a TOML config; relative paths resolve against the config file's directory.
    pub fn load(path: &Path) -> Result<Self> {
        let text = std::fs::read_to_string(path)
            .with_context(|| format!("reading {} (run `thakkalid setup` to create one)", path.display()))?;
        let mut c: Config = toml::from_str(&text).with_context(|| format!("parsing {}", path.display()))?;
        let base = path.parent().unwrap_or(Path::new("."));
        for p in [
            &mut c.prompt, &mut c.plugins,
            &mut c.stt.encoder, &mut c.stt.decoder, &mut c.stt.joiner, &mut c.stt.tokens,
            &mut c.tts.model, &mut c.tts.tokens,
        ] {
            *p = base.join(&*p);
        }
        if let Some(d) = &mut c.prompt_dir {
            *d = base.join(&*d);
        }
        c.base = base.to_path_buf();
        if let Some(secret) = proto::secret() {
            c.token = secret;
        }
        c.thoughts = c.thoughts.filter(|t| t.enabled);
        if let Some(t) = &mut c.thoughts {
            t.prompt = base.join(&t.prompt);
        }
        Ok(c)
    }

    /// `prompt`, then each file in `prompt_dir` (plugins add theirs in `session::system_prompt`).
    pub fn system_prompt(&self) -> Result<String> {
        let mut parts = vec![self.render(&self.prompt)?];
        if let Some(dir) = self.prompt_dir.as_ref().filter(|d| d.is_dir()) {
            let mut files: Vec<_> = std::fs::read_dir(dir)?
                .filter_map(|e| e.ok().map(|e| e.path()))
                .filter(|p| p.extension().is_some_and(|x| x == "md"))
                .collect();
            files.sort();
            for f in files {
                parts.push(self.render(&f)?);
            }
        }
        Ok(parts.iter().map(|s| s.trim()).filter(|s| !s.is_empty()).collect::<Vec<_>>().join("\n\n"))
    }

    /// A prompt file with `{{name}}`, `{{date}}`, `{{time}}` and every `[vars]` key substituted.
    pub fn render(&self, path: &Path) -> Result<String> {
        let mut s = std::fs::read_to_string(path).with_context(|| format!("reading {}", path.display()))?;
        let now = chrono::Local::now();
        s = s.replace("{{name}}", &self.name);
        s = s.replace("{{date}}", &now.format("%A, %-d %B %Y").to_string());
        s = s.replace("{{time}}", &now.format("%-I:%M %p").to_string());
        for (k, v) in &self.vars {
            s = s.replace(&format!("{{{{{k}}}}}"), v);
        }
        Ok(s)
    }
}
