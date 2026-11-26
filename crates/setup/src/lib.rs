// SPDX-License-Identifier: GPL-3.0-or-later
//! Interactive setup helpers shared by `companion setup` and `companiond setup`:
//! prompts, a download plan the user confirms, and downloads (optionally unpacking .tar.bz2).
//!
//! A working directory always has the repo's layout: `config/`, `models/`, `plugins/`, `prompts/`.

pub mod catalog;

pub use catalog::{Catalog, Entry};
use anyhow::{Context, Result, bail};
use dialoguer::{Confirm, Input, Select};
use std::fs;
use std::io::{IsTerminal, Read};
use std::path::{Path, PathBuf};
use std::time::Duration;

/// One selectable option.
pub struct Choice<T> {
    pub label: String,
    pub detail: String,
    pub value: T,
}

/// A file to fetch. `dest` is relative to the working directory; with `unpack`,
/// it is the directory the archive's top-level folder becomes.
pub struct Asset {
    pub url: String,
    pub dest: PathBuf,
    pub size_mb: u32,
    pub license: String,
    pub unpack: bool,
}

/// Prompts are answered with defaults when `yes` is set (non-interactive mode).
pub struct Ui {
    pub yes: bool,
}

impl Ui {
    pub fn new(yes: bool) -> Result<Self> {
        if !yes && !std::io::stdin().is_terminal() {
            bail!("setup is interactive; run it in a terminal or pass --yes to accept the defaults");
        }
        Ok(Self { yes })
    }

    pub fn heading(&self, text: &str) {
        eprintln!("\n== {text}");
    }

    pub fn input(&self, prompt: &str, default: &str) -> Result<String> {
        if self.yes {
            eprintln!("{prompt}: {default}");
            return Ok(default.to_string());
        }
        Ok(Input::new().with_prompt(prompt).default(default.to_string()).allow_empty(true).interact_text()?)
    }

    pub fn confirm(&self, prompt: &str, default: bool) -> Result<bool> {
        if self.yes {
            eprintln!("{prompt} {}", if default { "yes" } else { "no" });
            return Ok(default);
        }
        Ok(Confirm::new().with_prompt(prompt).default(default).interact()?)
    }

    /// Picks one option; the first is the default.
    pub fn choose<T>(&self, prompt: &str, choices: Vec<Choice<T>>) -> Result<T> {
        let i = if self.yes {
            0
        } else {
            let items: Vec<String> = choices.iter().map(|c| format!("{:<44} {}", c.label, c.detail)).collect();
            Select::new().with_prompt(prompt).items(&items).default(0).report(false).interact()?
        };
        eprintln!("{prompt}: {}", choices[i].label);
        Ok(choices.into_iter().nth(i).unwrap().value)
    }

    /// Shows what will be downloaded (exact URLs, sizes, licences, destinations),
    /// asks once, then downloads. Already-present assets are skipped.
    pub fn fetch(&self, dir: &Path, assets: &[Asset]) -> Result<bool> {
        let todo: Vec<&Asset> = assets.iter().filter(|a| !dir.join(&a.dest).exists()).collect();
        for a in assets.iter().filter(|a| dir.join(&a.dest).exists()) {
            eprintln!("  already present: {}", a.dest.display());
        }
        if todo.is_empty() {
            return Ok(true);
        }
        let total: u32 = todo.iter().map(|a| a.size_mb).sum();
        self.heading(&format!("Download plan: {} file(s), about {} into {}", todo.len(), human(total), dir.display()));
        for a in &todo {
            eprintln!("  {}\n    → {}{}\n    {} · licence: {}", a.url, a.dest.display(), if a.unpack { "/ (unpacked)" } else { "" }, human(a.size_mb), a.license);
        }
        if !self.confirm("Download these files now?", true)? {
            return Ok(false);
        }
        for a in todo {
            download(dir, a).with_context(|| format!("downloading {}", a.url))?;
        }
        Ok(true)
    }

    /// Writes a file under `dir`, asking before overwriting (never overwrites with --yes).
    pub fn write(&self, dir: &Path, rel: &str, contents: &str) -> Result<()> {
        let path = dir.join(rel);
        if path.exists() && (self.yes || !self.confirm(&format!("{rel} exists; overwrite?"), false)?) {
            eprintln!("  kept {rel}");
            return Ok(());
        }
        fs::create_dir_all(path.parent().unwrap())?;
        fs::write(&path, contents)?;
        eprintln!("  wrote {rel}");
        Ok(())
    }
}

fn human(mb: u32) -> String {
    if mb >= 1000 { format!("{:.1} GB", mb as f32 / 1000.0) } else { format!("{mb} MB") }
}

/// Finds the first file under `dir` (recursively, sorted) whose name satisfies `pred`.
pub fn find(dir: &Path, pred: impl Fn(&str) -> bool + Copy) -> Option<PathBuf> {
    let mut entries: Vec<_> = fs::read_dir(dir).ok()?.filter_map(|e| e.ok().map(|e| e.path())).collect();
    entries.sort();
    entries.iter().find(|p| p.is_file() && p.file_name().is_some_and(|n| pred(&n.to_string_lossy()))).cloned()
        .or_else(|| entries.iter().filter(|p| p.is_dir()).find_map(|d| find(d, pred)))
}

struct Progress<R> {
    inner: R,
    name: String,
    done: u64,
    total: u64,
    shown: u64,
}

impl<R: Read> Read for Progress<R> {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        let n = self.inner.read(buf)?;
        self.done += n as u64;
        let pct = if self.total > 0 { self.done * 100 / self.total } else { 0 };
        if pct != self.shown || n == 0 {
            self.shown = pct;
            eprint!("\r  {} {pct:>3}% ({} / {} MB)", self.name, self.done >> 20, self.total >> 20);
        }
        Ok(n)
    }
}

fn download(dir: &Path, a: &Asset) -> Result<()> {
    let agent: ureq::Agent = ureq::Agent::config_builder().timeout_connect(Some(Duration::from_secs(20))).build().into();
    let res = agent.get(&a.url).call()?;
    let total = res.body().content_length().unwrap_or(a.size_mb as u64 * 1_000_000);
    let name = a.url.rsplit('/').next().unwrap_or("file").to_string();
    let mut body = Progress { inner: res.into_body().into_reader(), name, done: 0, total, shown: 101 };
    let dest = dir.join(&a.dest);
    let parent = dest.parent().unwrap();
    fs::create_dir_all(parent)?;
    let partial = parent.join(format!(".partial-{}", dest.file_name().unwrap().to_string_lossy()));
    let _ = fs::remove_dir_all(&partial);
    let _ = fs::remove_file(&partial);
    if a.unpack {
        tar::Archive::new(bzip2::read::BzDecoder::new(&mut body)).unpack(&partial)?;
        let top = fs::read_dir(&partial)?.next().context("empty archive")??.path();
        fs::rename(top, &dest)?;
        fs::remove_dir_all(&partial)?;
    } else {
        std::io::copy(&mut body, &mut fs::File::create(&partial)?)?;
        fs::rename(&partial, &dest)?;
    }
    eprintln!();
    Ok(())
}
