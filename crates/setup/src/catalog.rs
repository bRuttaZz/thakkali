// SPDX-License-Identifier: GPL-3.0-or-later
//! The model registry (`config/catalog.toml`): every downloadable model and its link.

use crate::{Asset, Choice};
use anyhow::{Context, Result};
use serde::Deserialize;
use std::path::{Path, PathBuf};

const DEFAULT: &str = include_str!("../../../config/catalog.toml");
pub const FILE: &str = "config/catalog.toml";

#[derive(Deserialize, Clone, Debug)]
pub struct Entry {
    pub label: String,
    #[serde(default)]
    pub detail: String,
    pub url: String,
    pub size_mb: u32,
    pub license: String,
    #[serde(default)]
    pub model_type: String,
    #[serde(default)]
    pub thinking: bool,
}

#[derive(Deserialize, Debug)]
pub struct Wake {
    pub melspectrogram: Entry,
    pub embedding: Entry,
    pub models: Vec<Entry>,
}

#[derive(Deserialize, Debug)]
pub struct Catalog {
    pub stt: Vec<Entry>,
    pub voice: Vec<Entry>,
    pub llm: Vec<Entry>,
    pub wake: Wake,
}

impl Entry {
    fn archive(&self) -> Option<&str> {
        self.file_name().strip_suffix(".tar.bz2")
    }

    pub fn file_name(&self) -> &str {
        self.url.rsplit('/').next().unwrap_or(&self.url)
    }

    /// Where it lands under the working directory: `models/<kind>/<archive name or file name>`.
    pub fn dest(&self, kind: &str) -> PathBuf {
        Path::new("models").join(kind).join(self.archive().unwrap_or(self.file_name()))
    }

    pub fn asset(&self, kind: &str) -> Asset {
        Asset {
            url: self.url.clone(),
            dest: self.dest(kind),
            size_mb: self.size_mb,
            license: self.license.clone(),
            unpack: self.archive().is_some(),
        }
    }

    pub fn choice(&self) -> Choice<Entry> {
        let size = if self.size_mb >= 1000 { format!("{:.1} GB", self.size_mb as f32 / 1000.0) } else { format!("{} MB", self.size_mb) };
        let detail = [self.detail.as_str(), &size, &self.license].iter().filter(|s| !s.is_empty()).copied().collect::<Vec<_>>().join(" · ");
        Choice { label: self.label.clone(), detail, value: self.clone() }
    }
}

impl Catalog {
    /// `explicit` file, else `<dir>/config/catalog.toml`, else the built-in default.
    /// Returns the catalog and its source text (to save into a new working directory).
    pub fn load(explicit: Option<&Path>, dir: &Path) -> Result<(Self, String)> {
        let local = dir.join(FILE);
        let (text, from) = match explicit {
            Some(p) => (std::fs::read_to_string(p).with_context(|| format!("reading {}", p.display()))?, p.display().to_string()),
            None if local.exists() => (std::fs::read_to_string(&local)?, local.display().to_string()),
            None => (DEFAULT.to_string(), "built-in catalog".into()),
        };
        let catalog = toml::from_str(&text).with_context(|| format!("parsing {from}"))?;
        eprintln!("model registry: {from}");
        Ok((catalog, text))
    }

    pub fn entries(&self) -> impl Iterator<Item = &Entry> {
        self.stt.iter().chain(&self.voice).chain(&self.llm).chain([&self.wake.melspectrogram, &self.wake.embedding]).chain(&self.wake.models)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn default() -> Catalog {
        toml::from_str(DEFAULT).unwrap()
    }

    #[test]
    fn default_catalog_is_valid() {
        let c = default();
        assert!(!c.stt.is_empty() && !c.voice.is_empty() && !c.llm.is_empty() && !c.wake.models.is_empty());
        for e in c.entries() {
            assert!(e.url.starts_with("https://"), "{}", e.url);
            assert!(e.size_mb > 0 && !e.license.is_empty(), "{}", e.label);
        }
        assert!(c.stt.iter().all(|e| !e.model_type.is_empty()));
        let a = c.stt[0].asset("stt");
        assert!(a.unpack && a.dest == Path::new("models/stt/sherpa-onnx-nemo-parakeet-tdt-0.6b-v2-int8"));
        assert!(!c.llm[0].asset("llm").unpack);
    }

    /// Network check that every registry link still resolves: `cargo test -p setup -- --ignored`.
    #[test]
    #[ignore]
    fn links_resolve() {
        let agent: ureq::Agent = ureq::Agent::config_builder().http_status_as_error(false).build().into();
        let broken: Vec<String> = default()
            .entries()
            .filter_map(|e| {
                let status = agent.head(&e.url).call().map(|r| r.status().as_u16()).unwrap_or(0);
                eprintln!("{status} {}", e.url);
                (status != 200).then(|| format!("{status} {}", e.url))
            })
            .collect();
        assert!(broken.is_empty(), "broken links:\n{}", broken.join("\n"));
    }
}
