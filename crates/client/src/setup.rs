// SPDX-License-Identifier: GPL-3.0-or-later
//! `thakkali setup`: choose a wake word (built in, downloaded or your own), then write the config, models and plugins.

use anyhow::{Context, Result};
use setup::{Catalog, Choice, Entry, Layout, Ui};
use std::path::{Path, PathBuf};

const WAKE_DIR: &str = "models/wakeword";

// Shipped inside the binary and written out by setup: openWakeWord's feature models and our wake words.
type Model = (&'static str, &'static [u8]);
const MEL: Model = ("melspectrogram.onnx", include_bytes!("../../../models/wakeword/melspectrogram.onnx"));
const EMBEDDING: Model = ("embedding_model.onnx", include_bytes!("../../../models/wakeword/embedding_model.onnx"));
/// Label and model of each built-in wake word; the first is the default. All are written out, to switch between.
const WAKE_WORDS: [(&str, Model); 2] = [
    ("\"Hey Thakkali\"", ("hey_thakkali.onnx", include_bytes!("../../../models/wakeword/hey_thakkali.onnx"))),
    ("\"Hey Tomato\"", ("hey_tomato.onnx", include_bytes!("../../../models/wakeword/hey_tomato.onnx"))),
];

enum Wake {
    BuiltIn(&'static str),
    Pretrained(Entry),
    Custom,
}

/// Writes a built-in model unless a file is already there.
fn unpack(dir: &Path, (name, bytes): Model) -> Result<()> {
    let rel = Path::new(WAKE_DIR).join(name);
    let path = dir.join(&rel);
    if path.exists() {
        eprintln!("  already present: {}", rel.display());
        return Ok(());
    }
    std::fs::create_dir_all(path.parent().unwrap())?;
    std::fs::write(&path, bytes).with_context(|| format!("writing {}", path.display()))?;
    eprintln!("  wrote {} (built in)", rel.display());
    Ok(())
}

pub fn run(dir: Option<PathBuf>, catalog: Option<PathBuf>, yes: bool) -> Result<()> {
    let ui = Ui::new(yes)?;
    ui.heading("Client setup");
    let layout = Layout::choose(&ui, dir)?;
    let (dir, data, up) = (&layout.root, &layout.data, layout.up());
    let server = ui.input("Server address", &format!("ws://127.0.0.1:{}", proto::DEFAULT_PORT))?;
    let token = ui.input("Token (empty if the server has none)", "")?;

    ui.heading("Wake word");
    let (cat, catalog_text) = Catalog::load(catalog.as_deref(), &dir.join(layout.config(setup::catalog::FILE)))?;
    let mut choices: Vec<_> = WAKE_WORDS
        .iter()
        .map(|(label, model)| Choice { label: label.to_string(), detail: "built in · personal, non-commercial".into(), value: Wake::BuiltIn(model.0) })
        .collect();
    choices.extend(cat.wake.models.iter().map(|e| e.choice()).map(|c| Choice { label: c.label, detail: c.detail, value: Wake::Pretrained(c.value) }));
    choices.push(Choice { label: "My own model".into(), detail: "an openWakeWord .onnx trained for your companion's name".into(), value: Wake::Custom });
    let wake = ui.choose("Wake word", choices)?;
    let wake_file = match &wake {
        Wake::BuiltIn(file) => file.to_string(),
        Wake::Pretrained(e) if !ui.fetch(data, &[e.asset("wakeword")])? => {
            eprintln!("Nothing downloaded; setup stopped.");
            return Ok(());
        }
        Wake::Pretrained(e) => e.file_name().to_string(),
        Wake::Custom => {
            let src = PathBuf::from(ui.input("Path to your .onnx wake word model", "")?);
            let name = src.file_name().context("not a file path")?.to_string_lossy().to_string();
            let dest = data.join(WAKE_DIR).join(&name);
            std::fs::create_dir_all(dest.parent().unwrap())?;
            std::fs::copy(&src, &dest).with_context(|| format!("copying {}", src.display()))?;
            eprintln!("  copied {} → {}", src.display(), dest.display());
            name
        }
    };
    for model in [MEL, EMBEDDING].into_iter().chain(WAKE_WORDS.map(|(_, model)| model)) {
        unpack(data, model)?;
    }
    // hey_thakkali was tuned on real recordings, hey_tomato tested on synthetic ones; the others start from openWakeWord's defaults
    let (threshold, patience) = if matches!(wake, Wake::BuiltIn(_)) { (0.7, 2) } else { (0.5, 1) };
    let wake_path = |name: &str| layout.rel(&data.join(WAKE_DIR).join(name));

    let config = format!(
        r#"# Written by `thakkali setup`. Relative paths resolve against this file's directory.
server = "{server}"
token = "{token}"
plugins = "{up}plugins/client"

[wake]
melspectrogram = "{mel}"
embedding = "{emb}"
model = "{model}"   # built in: hey_thakkali.onnx or hey_tomato.onnx, both with threshold 0.7 and patience 2
threshold = {threshold}   # tune with `thakkali detect <recording.wav>`
patience = {patience}      # consecutive 80 ms frames over the threshold needed to wake
near = 0.4        # a score this high while idle emits near_wake (avatar peeks); 0 = off

[listen]
vad_threshold = 0.5
end_silence_ms = 700
start_timeout_ms = 5000
max_ms = 15000
follow_up_ms = 7000          # after a reply that asks something: wait this long for an answer, no wake word needed; 0 = off
follow_up_silence_ms = 1000  # end_silence_ms for that answer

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
        mel = wake_path(MEL.0),
        emb = wake_path(EMBEDDING.0),
        model = wake_path(&wake_file),
    );

    ui.heading("Files");
    ui.write(dir, &layout.config("client.toml"), &config)?;
    ui.write(dir, &layout.config(setup::catalog::FILE), &catalog_text)?;
    for (file, code) in [
        ("desktop.lua", include_str!("../../../plugins/client/desktop.lua")),
        ("state.lua", include_str!("../../../plugins/client/state.lua")),
        ("avatar.lua", include_str!("../../../plugins/client/avatar.lua")),
    ] {
        ui.write(dir, &format!("plugins/client/{file}"), code)?;
    }

    let flag = layout.flag("client.toml");
    layout.summary();
    ui.heading("Next");
    eprintln!("  thakkali{flag} devices      # check your mic and speaker");
    eprintln!("  thakkali{flag} listen       # start the voice loop");
    Ok(())
}
