// SPDX-License-Identifier: GPL-3.0-or-later
//! `thakkali setup`: choose and download the wake word models, then write a working directory.

use anyhow::{Context, Result};
use setup::{Catalog, Choice, Entry, Ui};
use std::path::PathBuf;

enum Wake {
    Pretrained(Entry),
    Custom,
}

pub fn run(dir: Option<PathBuf>, catalog: Option<PathBuf>, yes: bool) -> Result<()> {
    let ui = Ui::new(yes)?;
    ui.heading("Client setup");
    let dir = PathBuf::from(match dir {
        Some(d) => d.display().to_string(),
        None => ui.input("Working directory", ".")?,
    });
    let server = ui.input("Server address", &format!("ws://127.0.0.1:{}", proto::DEFAULT_PORT))?;
    let token = ui.input("Token (empty if the server has none)", "")?;

    ui.heading("Wake word");
    let (cat, catalog_text) = Catalog::load(catalog.as_deref(), &dir)?;
    let mut choices: Vec<_> = cat.wake.models.iter().map(|e| e.choice()).map(|c| Choice { label: c.label, detail: c.detail, value: Wake::Pretrained(c.value) }).collect();
    choices.push(Choice { label: "My own model".into(), detail: "an openWakeWord .onnx trained for your companion's name".into(), value: Wake::Custom });
    let wake = ui.choose("Wake word", choices)?;
    let wake_file = match &wake {
        Wake::Pretrained(e) => e.file_name().to_string(),
        Wake::Custom => {
            let src = PathBuf::from(ui.input("Path to your .onnx wake word model", "")?);
            let name = src.file_name().context("not a file path")?.to_string_lossy().to_string();
            let dest = dir.join("models/wakeword").join(&name);
            std::fs::create_dir_all(dest.parent().unwrap())?;
            std::fs::copy(&src, &dest).with_context(|| format!("copying {}", src.display()))?;
            eprintln!("  copied {} → {}", src.display(), dest.display());
            name
        }
    };

    let mut assets = vec![cat.wake.melspectrogram.asset("wakeword"), cat.wake.embedding.asset("wakeword")];
    if let Wake::Pretrained(e) = &wake {
        assets.push(e.asset("wakeword"));
    }
    if !ui.fetch(&dir, &assets)? {
        eprintln!("Nothing downloaded; setup stopped.");
        return Ok(());
    }

    let config = format!(
        r#"# Written by `thakkali setup`. Relative paths resolve against this file's directory.
server = "{server}"
token = "{token}"
plugins = "../plugins/client"

[wake]
melspectrogram = "../{mel}"
embedding = "../{emb}"
model = "../models/wakeword/{wake_file}"
threshold = 0.5   # tune with `thakkali detect <recording.wav>`
patience = 1      # consecutive 80 ms frames over the threshold needed to wake
near = 0.4        # a score this high while idle emits near_wake (avatar peeks); 0 = off

[listen]
vad_threshold = 0.5
end_silence_ms = 700
start_timeout_ms = 5000
max_ms = 15000

[audio]
input = ""    # substring of a device name (see `thakkali devices`); empty = system default
output = ""
echo_cancel = true
# Off by default: in tests both lowered wake word scores while talking over the reply.
noise_suppression = false
gain_control = false
duck = 0.3   # playback volume while you talk over a reply

# Per-plugin settings: [plugin.<file stem>]
[plugin.state]
file = ""   # empty = $XDG_RUNTIME_DIR/thakkali.state

[plugin.avatar]   # thakkali-avatar screen; failures are ignored
enabled = false
url = "http://127.0.0.1:5055"
timeout = 0.5   # seconds per request
retry = 30      # seconds to wait after the avatar could not be reached
"#,
        mel = cat.wake.melspectrogram.dest("wakeword").display(),
        emb = cat.wake.embedding.dest("wakeword").display(),
    );

    ui.heading("Files");
    ui.write(&dir, "config/client.toml", &config)?;
    ui.write(&dir, setup::catalog::FILE, &catalog_text)?;
    for (file, code) in [
        ("desktop.lua", include_str!("../../../plugins/client/desktop.lua")),
        ("state.lua", include_str!("../../../plugins/client/state.lua")),
        ("avatar.lua", include_str!("../../../plugins/client/avatar.lua")),
    ] {
        ui.write(&dir, &format!("plugins/client/{file}"), code)?;
    }

    let cfg = dir.join("config/client.toml");
    ui.heading("Next");
    eprintln!("  thakkali -c {} devices      # check your mic and speaker", cfg.display());
    eprintln!("  thakkali -c {} listen       # start the voice loop", cfg.display());
    Ok(())
}
