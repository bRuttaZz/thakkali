// SPDX-License-Identifier: GPL-3.0-or-later
//! `thakkalid setup`: choose and download open-weight models, then write the config, prompts and plugins.

use anyhow::{Context, Result};
use setup::{Catalog, Choice, Layout, Ui, find};
use std::path::PathBuf;

pub fn run(dir: Option<PathBuf>, catalog: Option<PathBuf>, yes: bool) -> Result<()> {
    let ui = Ui::new(yes)?;
    ui.heading("Server setup");
    let layout = Layout::choose(&ui, dir)?;
    let (dir, data, up) = (&layout.root, &layout.data, layout.up());
    let name = ui.input("Companion name (used in the system prompt)", "Thakkali")?;
    let user = ui.input("What should it call you?", "friend")?;
    let token = ui.input("Shared token clients must send (empty = none)", "")?;
    let provider = ui.choose(
        "Run speech recognition on (the voice runs on the CPU; change it in [tts])",
        vec![
            Choice { label: "cpu".into(), detail: "works everywhere".into(), value: "cpu" },
            Choice { label: "cuda".into(), detail: "Jetson / NVIDIA GPU (needs the CUDA build, see docs/building.md)".into(), value: "cuda" },
        ],
    )?;

    ui.heading("Models");
    let (cat, catalog_text) = Catalog::load(catalog.as_deref(), &dir.join(layout.config(setup::catalog::FILE)))?;
    let stt = ui.choose("Speech recognition", cat.stt.iter().map(|e| e.choice()).collect())?;
    let voice = ui.choose("Voice", cat.voice.iter().map(|e| e.choice()).collect())?;
    let mut llms: Vec<_> = cat.llm.iter().map(|e| e.choice()).map(|c| Choice { label: c.label, detail: c.detail, value: Some(c.value) }).collect();
    llms.push(Choice { label: "None".into(), detail: "I'll run my own OpenAI-compatible LLM".into(), value: None });
    let llm = ui.choose("Language model", llms)?;

    let (stt_dir, voice_dir) = (stt.dest("stt"), voice.dest("tts"));
    let mut assets = vec![stt.asset("stt"), voice.asset("tts")];
    assets.extend(llm.as_ref().map(|l| l.asset("llm")));
    if !ui.fetch(data, &assets)? {
        eprintln!("Nothing downloaded; setup stopped.");
        return Ok(());
    }

    let stt_path = data.join(&stt_dir);
    let pick = |what: &str| {
        find(&stt_path, |n| n.contains(what) && n.ends_with(".int8.onnx"))
            .or_else(|| find(&stt_path, |n| n.contains(what) && n.ends_with(".onnx")))
            .with_context(|| format!("no {what} model in {}", stt_path.display()))
    };
    let (enc, dec, join) = (pick("encoder")?, pick("decoder")?, pick("joiner")?);
    let stt_tokens = find(&stt_path, |n| n == "tokens.txt").context("no STT tokens.txt")?;
    let voice_path = data.join(&voice_dir);
    let voice_model = find(&voice_path, |n| n.ends_with(".onnx")).context("no voice .onnx")?;
    let voice_tokens = find(&voice_path, |n| n == "tokens.txt").context("no voice tokens.txt")?;
    let extra = if llm.as_ref().is_some_and(|l| l.thinking) {
        "extra = { chat_template_kwargs = { enable_thinking = false } }\n"
    } else {
        ""
    };

    let config = format!(
        r#"# Written by `thakkalid setup`. Relative paths resolve against this file's directory.
name = "{name}"
listen = "0.0.0.0:{port}"
token = "{token}"
prompt = "{up}prompts/system.md"
prompt_dir = "{up}prompts/system.d"   # every *.md here is appended to the system prompt
plugins = "{up}plugins/server"
history = 6

[vars]
user = "{user}"

[llm]
url = "http://127.0.0.1:8080/v1/chat/completions"
temperature = 0.6
max_tokens = 400
{extra}
[thoughts]   # idle musings sent to connected clients; enabled = false to turn off
enabled = true
prompt = "{up}prompts/thought.md"
every = [90, 300]   # seconds of quiet before a thought, picked at random in this range
temperature = 1.0
max_tokens = 40

[stt]
model_type = "{model_type}"
encoder = "{enc}"
decoder = "{dec}"
joiner = "{join}"
tokens = "{stt_tokens}"
provider = "{provider}"   # or "cuda" (CUDA build only)
threads = 4

[tts]
model = "{voice_model}"
tokens = "{voice_tokens}"
voice = ""   # espeak-ng voice; empty = read from the model's .onnx.json
speaker = 0  # for multi-speaker voices
provider = "cpu"   # or "cuda" (CUDA build only); some sentences may fail there and be skipped
threads = 2
speed = 1.0

# Per-plugin settings: [plugin.<file stem>]
[plugin.weather]
default_location = ""

[plugin.memory]   # long-term memory, shared by all clients
file = "{memory}"   # [memoryN: heading] blocks; editable by hand
in_prompt = true        # add every memory to the system prompt
"#,
        port = proto::DEFAULT_PORT,
        model_type = stt.model_type,
        enc = layout.rel(&enc),
        dec = layout.rel(&dec),
        join = layout.rel(&join),
        stt_tokens = layout.rel(&stt_tokens),
        voice_model = layout.rel(&voice_model),
        voice_tokens = layout.rel(&voice_tokens),
        memory = layout.rel(&data.join("memory.md")),
    );

    ui.heading("Files");
    ui.write(dir, &layout.config("server.toml"), &config)?;
    ui.write(dir, &layout.config(setup::catalog::FILE), &catalog_text)?;
    ui.write(dir, "prompts/system.md", include_str!("../../../prompts/system.md"))?;
    ui.write(dir, "prompts/thought.md", include_str!("../../../prompts/thought.md"))?;
    ui.write(dir, "prompts/system.d/example.md.off", include_str!("../../../prompts/system.d/example.md.off"))?;
    for (file, code) in [
        ("time.lua", include_str!("../../../plugins/server/time.lua")),
        ("weather.lua", include_str!("../../../plugins/server/weather.lua")),
        ("web.lua", include_str!("../../../plugins/server/web.lua")),
        ("memory.lua", include_str!("../../../plugins/server/memory.lua")),
    ] {
        ui.write(dir, &format!("plugins/server/{file}"), code)?;
    }

    layout.summary();
    ui.heading("Next");
    match &llm {
        Some(l) => eprintln!(
            "  1. start the LLM (llama.cpp):\n     llama-server -m {} --host 127.0.0.1 --port 8080 --jinja -c 8192   # add -ngl 99 on a GPU",
            data.join(l.dest("llm")).display()
        ),
        None => eprintln!("  1. point [llm] url in {} at your OpenAI-compatible endpoint", dir.join(layout.config("server.toml")).display()),
    }
    eprintln!("  2. start the server:\n     thakkalid{}", layout.flag("server.toml"));
    Ok(())
}
