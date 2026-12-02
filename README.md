# Thakkali (`\θˈækɑːliː\`)

[![GPLv3 License](https://img.shields.io/badge/License-GPL%20v3-yellow.svg)](https://opensource.org/licenses/)
![Workflow status](https://github.com/bruttazz/thakkali/actions/workflows/release.yml/badge.svg)
[![Release](https://img.shields.io/github/release/bruttazz/thakkali.svg?style=flat-square)](https://github.com/bruttazz/thakkali/releases/latest)

![thakkali-logo](./docs/logo-160.png)

Thakkali is a local voice companion. A small always-on client listens for its name and streams your speech to a server on your LAN (built for a Jetson Orin Nano). The server transcribes it, answers with a small LLM that can use tools (web search, weather, time, your own Lua scripts), and streams the spoken reply back. You can talk over a reply to interrupt it.

Everything runs locally and is open source, GPL-3.0-or-later. The companion's name is configuration, not code.

```mermaid
flowchart LR
  A["thakkali<br/>mic · AEC · wake word · VAD · speaker"] == "WebSocket: PCM + JSON" ==> B["thakkalid<br/>STT · tools · TTS"]
  B <--> C[("llama-server<br/>LLM")]
  B == "reply audio + text" ==> A
```

| | |
|---|---|
| Language | Rust (std threads, no async runtime), Lua 5.4 plugins |
| Transport | one WebSocket per client: JSON text frames + PCM binary frames |
| Wake word | openWakeWord models on [tract](https://github.com/sonos/tract) (pure Rust); "Hey Thakkali" and "Hey Tomato" built in ([switching](docs/building.md#your-own-name)) |
| Echo cancellation | WebRTC AEC3 |
| VAD | [earshot](https://crates.io/crates/earshot) |
| STT / TTS | [sherpa-onnx](https://github.com/k2-fsa/sherpa-onnx): Parakeet TDT 0.6B, Piper + espeak-ng |
| LLM | llama.cpp `llama-server`, Qwen3-4B-Instruct (any OpenAI-compatible endpoint works) |

## Download

Each `v*` tag publishes x86_64 and arm64 builds on the releases page: a `.tar.gz` with both binaries and the licence notices, and the standalone `thakkali-<version>-<arch>-linux` and `thakkalid-<version>-<arch>-linux` binaries. It also publishes `thakkalid` for CUDA (Jetson and x86_64); see [what those need](docs/building.md#cuda-jetson-orin-nano-and-x86_64). More in [Building](docs/building.md#releases). Unpack the archive (or `chmod +x` a standalone binary) and run `./thakkalid setup` or `./thakkali setup`.

## Quick start (CPU, everything in Docker)

```sh
scripts/dev cargo build --release
scripts/dev target/release/thakkalid setup  # pick STT, voice, LLM; review links; download
scripts/dev target/release/thakkali setup   # pick a wake word; set the server address
scripts/llm &                                # LLM on :8080
scripts/dev target/release/thakkalid &      # server on :7700
scripts/dev target/release/thakkali ask "what's the weather in Paris?"
target/release/thakkali listen              # voice loop on real devices (run on the host)
```

Run the end-to-end checks with `scripts/dev scripts/e2e.sh`. They cover wake word, intents, server and client tools, a full voice turn, and barge-in over echo.

## CLI

```
thakkali setup [--dir D] [--catalog F] [--yes]                    choose a wake word, write config and plugins
thakkali listen [--input in.wav --output out.wav --echo G] [-v]   always-on voice loop
thakkali ask <text> [--speak]                                     text turn
thakkali detect <wav>                                             wake word scores
thakkali devices                                                  audio devices
thakkali dirs                                                     configs in use and every file thakkali made
thakkali clean [--yes]                                            delete ~/.config/thakkali and ~/.local/share/thakkali

thakkalid setup [--dir D] [--catalog F] [--yes]                   choose and download models (interactive)
thakkalid [serve]                                                 run the server
thakkalid say <text>... [-o out.wav] [--gap S]                    TTS to a file
thakkalid transcribe <wav>                                        STT a file
thakkalid tool [name] [json-args] [--text utterance]              run or list plugin tools
thakkalid prompt                                                  print the system prompt the LLM gets
thakkalid dirs | clean [--yes]                                    same as for thakkali
```

Both take `--version` and `-c <config.toml>`. Without `-c` they use `~/.config/thakkali/client.toml` (`server.toml`) if it exists, else `config/client.toml` (`config/server.toml`) under the current directory.
Set `THAKKALI_SECRET` in the environment of the server, the clients and the avatar to require a shared token (see [Protocol](docs/protocol.md#compatibility-and-security)).

## Customising

- `prompts/system.md`: the base system prompt. `{{name}}`, `{{user}}`, `{{date}}`, `{{time}}` and any `[vars]` key are filled in.
- `prompts/system.d/*.md`: extra instructions appended in file name order (`prompt_dir` in `server.toml`). Rename `example.md.off` to try one.
- `prompts/thought.md`: the idle-thought prompt.
- `memory.md`: long-term memory, written by the `memory` plugin when you say "remember …". Its format is `[memoryN: heading]` followed by the text, and you can edit it by hand.

`thakkalid prompt` prints the result.

## Where files go

`setup` asks where to keep things. The default is the shared XDG places, used by both binaries:

| place | what |
|---|---|
| `~/.config/thakkali/` (`$XDG_CONFIG_HOME`) | `client.toml`, `server.toml`, `catalog.toml`, `plugins/client/`, `plugins/server/`, `prompts/` |
| `~/.local/share/thakkali/` (`$XDG_DATA_HOME`) | `models/{stt,tts,llm,wakeword}/` (a few GB with the default LLM), `memory.md` |

The other choice, or `setup --dir D`, puts everything in one working directory with this repo's layout: `D/config/`, `D/models/`, `D/plugins/`, `D/prompts/`, `D/memory.md`. Edit plugins and prompts where setup wrote them. `thakkali dirs` shows which configs are in use and lists every file with its size.

### Uninstall

`thakkali clean` (or `thakkalid clean`) lists, then deletes after you confirm, `~/.config/thakkali` and `~/.local/share/thakkali`: configs, plugins, prompts, models and memory. Anything else is yours to remove:

- working directories made with `setup --dir`, or by choosing "A working directory";
- `$XDG_RUNTIME_DIR/thakkali.state` (else `/tmp/thakkali.state`), written by the `state` plugin; it is gone after a reboot;
- the `thakkali` and `thakkalid` binaries;
- from a source checkout: `target/`, `.cache/`, `dist/`, and the `thakkali-build` Docker image (`docker rmi thakkali-build`).

## Layout

```
crates/proto    WebSocket transport + messages
crates/script   Lua plugin host (shared)
crates/setup    interactive setup, model download, dirs and clean (shared)
crates/server   thakkalid
crates/client   thakkali
plugins/        server/ and client/ Lua plugins
config/         client.toml, server.toml, catalog.toml (model registry: all download links)
prompts/        system prompt, system.d/ additions, idle-thought prompt
scripts/        dev (docker), llm, e2e.sh, licenses.sh, build-cuda.sh, package.sh (release archives)
training/       wakeword/: train the "hey Thakkali" and "hey Tomato" wake words (Makefile, Docker, CPU)
docs/           architecture, protocol, plugins, building (incl. CUDA and Jetson)
```

## Docs

- [Architecture](docs/architecture.md): data flow, threads, barge-in, measurements
- [Protocol](docs/protocol.md): WebSocket frames and every message
- [Plugins](docs/plugins.md): writing Lua tools and hooks
- [Building](docs/building.md): Docker, setup and models, CUDA builds (Jetson, x86_64) and what they need, your own wake word
- [Wake word training](training/wakeword/README.md): synthetic Kerala-accented data, recordings, training
- [Licences](docs/licenses.md): project terms, bundled code, model and service terms ([all crates](docs/third-party.md))

## Licence

Copyright (C) 2026 The Thakkali contributors. Licensed under the GNU General Public License v3.0 or later; see [LICENSE](LICENSE). It comes with no warranty. Models are downloaded separately under their own licences; some are non-commercial, see [docs/licenses.md](docs/licenses.md).
