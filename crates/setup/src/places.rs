// SPDX-License-Identifier: GPL-3.0-or-later
//! Where thakkali keeps its files, and the `dirs` and `clean` commands.
//!
//! Either a working directory with the repo's layout (`config/`, `models/`, `plugins/`, `prompts/`),
//! or the shared XDG places used by both binaries:
//! `~/.config/thakkali/` for `client.toml`, `server.toml`, `catalog.toml`, `plugins/`, `prompts/`,
//! and `~/.local/share/thakkali/` for `models/` and `memory.md`.

use crate::{Choice, Ui};
use anyhow::Result;
use std::fs;
use std::path::{Path, PathBuf};

/// `$XDG_CONFIG_HOME/thakkali`, else `~/.config/thakkali`: configs, plugins, prompts.
pub fn config_home() -> Option<PathBuf> {
    xdg("XDG_CONFIG_HOME", ".config")
}

/// `$XDG_DATA_HOME/thakkali`, else `~/.local/share/thakkali`: models and memory.
pub fn data_home() -> Option<PathBuf> {
    xdg("XDG_DATA_HOME", ".local/share")
}

fn xdg(var: &str, fallback: &str) -> Option<PathBuf> {
    let base = std::env::var_os(var).map(PathBuf::from).filter(|p| p.is_absolute())
        .or_else(|| std::env::var_os("HOME").map(|h| Path::new(&h).join(fallback)))?;
    Some(base.join("thakkali"))
}

/// The config file to use when none is given: `~/.config/thakkali/<name>` if it exists,
/// else `config/<name>` under the current directory.
pub fn default_config(name: &str) -> PathBuf {
    config_home().map(|h| h.join(name)).filter(|p| p.exists()).unwrap_or_else(|| Path::new("config").join(name))
}

/// Where setup writes: configs, plugins and prompts under `root`; models and memory under `data`.
pub struct Layout {
    pub root: PathBuf,
    pub data: PathBuf,
    /// The shared XDG places: config files at the top of `root` instead of in `config/`.
    shared: bool,
}

impl Layout {
    /// `--dir` if given, else asks: the shared XDG places (the default) or a working directory.
    pub fn choose(ui: &Ui, dir: Option<PathBuf>) -> Result<Self> {
        let working = |root: PathBuf| Self { data: root.clone(), root, shared: false };
        if let Some(root) = dir {
            return Ok(working(root));
        }
        let mut choices = Vec::new();
        if let (Some(root), Some(data)) = (config_home(), data_home()) {
            let detail = format!("config, plugins, prompts; models and memory in {}", show(&data));
            choices.push(Choice { label: show(&root), detail, value: Some(Self { root, data, shared: true }) });
        }
        choices.push(Choice { label: "A working directory".into(), detail: "config/, models/, plugins/, … in one folder".into(), value: None });
        Ok(match ui.choose("Where to keep the files", choices)? {
            Some(layout) => layout,
            None => working(ui.input("Working directory", ".")?.into()),
        })
    }

    /// Path of a config file (`client.toml`, `catalog.toml`, …) relative to the root.
    pub fn config(&self, name: &str) -> String {
        if self.shared { name.to_string() } else { format!("config/{name}") }
    }

    /// Prefix that turns a root-relative path into one relative to the config files.
    pub fn up(&self) -> &'static str {
        if self.shared { "" } else { "../" }
    }

    /// `p` as written into a config file: relative if it is under the root, else absolute.
    pub fn rel(&self, p: &Path) -> String {
        match p.strip_prefix(&self.root) {
            Ok(r) => format!("{}{}", self.up(), r.display()),
            Err(_) => p.display().to_string(),
        }
    }

    /// The command-line flag needed to find a config file, if the default lookup would not.
    pub fn flag(&self, name: &str) -> String {
        if self.shared { String::new() } else { format!(" -c {}", self.root.join(self.config(name)).display()) }
    }

    /// Prints where everything went.
    pub fn summary(&self) {
        eprintln!("  config, plugins, prompts: {}", show(&self.root));
        if self.data != self.root {
            eprintln!("  models, memory:           {}", show(&self.data));
        }
    }
}

/// `dirs`: the config each binary would load, and the files in every place thakkali uses.
pub fn list() -> Result<()> {
    for (bin, name, var) in [("thakkali", "client.toml", "THAKKALI_CONFIG"), ("thakkalid", "server.toml", "THAKKALI_SERVER_CONFIG")] {
        let (path, from) = match std::env::var_os(var) {
            Some(p) => (PathBuf::from(p), format!(" (from {var})")),
            None => (default_config(name), String::new()),
        };
        let state = if path.exists() { "" } else { "  [missing]" };
        println!("{bin:<10} loads {}{from}{state}", show(&path));
    }
    let places = [
        (config_home(), "config, plugins, prompts"),
        (data_home(), "models, memory"),
        (Some(PathBuf::from(".")).filter(|d| d.join("config").is_dir()), "working directory"),
    ];
    for (dir, what) in places {
        let Some(dir) = dir else { continue };
        if !dir.exists() {
            println!("\n{} ({what}): not created", show(&dir));
            continue;
        }
        // only what thakkali writes: a working directory may be a whole source checkout
        let ours: Vec<PathBuf> = ["client.toml", "server.toml", "catalog.toml", "config", "plugins", "prompts", "models", "memory.md"]
            .iter().map(|n| dir.join(n)).filter(|p| p.exists()).collect();
        println!("\n{} ({what}), {}", show(&dir), bytes(ours.iter().map(|p| size(p)).sum()));
        for p in &ours {
            tree(&dir, p);
        }
    }
    Ok(())
}

/// Prints files under `p`; each model (`models/<kind>/<name>`) is one line.
fn tree(root: &Path, p: &Path) {
    let Ok(meta) = fs::symlink_metadata(p) else { return };
    let rel = p.strip_prefix(root).unwrap_or(p);
    let is_model = rel.starts_with("models") && rel.components().count() == 3;
    if meta.is_dir() && !is_model {
        for e in sorted(p) {
            tree(root, &e);
        }
    } else {
        println!("  {:<64} {:>9}", rel.display(), bytes(size(p)));
    }
}

/// `clean`: deletes the shared XDG places, models and memory included.
pub fn clean(yes: bool) -> Result<()> {
    let ui = Ui::new(yes)?;
    let targets: Vec<PathBuf> = [config_home(), data_home()].into_iter().flatten().filter(|p| p.exists()).collect();
    if targets.is_empty() {
        eprintln!("Nothing to remove: no ~/.config/thakkali or ~/.local/share/thakkali.");
        return Ok(());
    }
    eprintln!("This deletes every config, plugin, prompt, model and memory in:");
    for t in &targets {
        eprintln!("  {}  ({})", show(t), bytes(size(t)));
    }
    eprintln!("Working directories made with `setup --dir`, and the binaries themselves, are left alone.");
    if !yes && !ui.confirm("Delete them?", false)? {
        eprintln!("Nothing removed.");
        return Ok(());
    }
    for t in targets {
        fs::remove_dir_all(&t)?;
        eprintln!("  removed {}", show(&t));
    }
    Ok(())
}

fn sorted(dir: &Path) -> Vec<PathBuf> {
    let mut v: Vec<_> = fs::read_dir(dir).into_iter().flatten().filter_map(|e| e.ok().map(|e| e.path())).collect();
    v.sort();
    v
}

/// Total size in bytes; symlinks are not followed.
fn size(p: &Path) -> u64 {
    match fs::symlink_metadata(p) {
        Ok(m) if m.is_dir() => sorted(p).iter().map(|e| size(e)).sum(),
        Ok(m) => m.len(),
        Err(_) => 0,
    }
}

fn bytes(n: u64) -> String {
    match n {
        n if n >= 1 << 30 => format!("{:.1} GB", n as f64 / (1u64 << 30) as f64),
        n if n >= 1 << 20 => format!("{:.1} MB", n as f64 / (1u64 << 20) as f64),
        n if n >= 1 << 10 => format!("{} KB", n >> 10),
        n => format!("{n} B"),
    }
}

/// `p` with the home directory shown as `~`.
fn show(p: &Path) -> String {
    match std::env::var_os("HOME").and_then(|h| p.strip_prefix(h).ok().map(Path::to_path_buf)) {
        Some(r) => format!("~/{}", r.display()),
        None => p.display().to_string(),
    }
}
