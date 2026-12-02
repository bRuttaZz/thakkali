# Building and running

Everything builds in Docker with this repo mounted; nothing is installed on the host. The build image is Ubuntu 22.04 (glibc 2.35, the same as JetPack 6), so the binaries also run directly on the Jetson and on current Linux desktops. The same image builds natively on x86_64 and arm64.

```sh
scripts/dev cargo build --release        # → target/release/{thakkali,thakkalid}
scripts/dev cargo test --workspace       # unit tests
```

`scripts/dev <cmd>` runs `<cmd>` in the `thakkali-build` image (built on first use).

- Caches live in `.cache/`.
- It uses host networking, so containers reach each other on `127.0.0.1`.
- `DEV_DOCKER_ARGS` passes extra `docker run` flags.

## Models and working directories: `setup`

Each binary has an interactive `setup` command. It asks:

1. where to keep the files: `~/.config/thakkali` plus `~/.local/share/thakkali` for models (the default), or one working directory;
2. a few settings (name, server address, token);
3. which model to use for each role.

It then prints a **download plan**: the exact URL, size, licence and destination of every file. Nothing is downloaded until you confirm. After downloading, it writes the config and the default prompt and plugins. Existing files are only overwritten if you say so.

```sh
thakkalid setup              # on the server: STT, voice, LLM
thakkali setup               # on each client: wake word
thakkalid setup --yes        # non-interactive: accept the defaults (XDG places)
thakkalid setup --dir ~/thakkali --yes   # … into a working directory instead
```

The shared XDG places are used by both binaries. A working directory has the same layout as this repo, so the repo itself is one:

```
~/.config/thakkali/{server,client,catalog}.toml   plugins/{server,client}/   prompts/
~/.local/share/thakkali/models/{stt,tts,llm,wakeword}/   memory.md
<dir>/config/{server,client,catalog}.toml   models/{stt,tts,llm,wakeword}/   plugins/{server,client}/   prompts/   memory.md
```

Without `-c` (or `THAKKALI_CONFIG` / `THAKKALI_SERVER_CONFIG`), each binary uses `~/.config/thakkali/<name>.toml` if it exists, else `config/<name>.toml` under the current directory. `thakkali dirs` shows both choices and every file; `thakkali clean` deletes the XDG places (see the README's [Uninstall](../README.md#uninstall)).

| role | choices in setup | default |
|---|---|---|
| STT | Parakeet TDT 0.6B v2 (English) or v3 (25 European languages); Zipformer small (light) | Parakeet v2 |
| voice | 12 English Piper voices (US and British, female and male) | `en_US-ryan-high` (non-commercial dataset) |
| LLM | Qwen3-4B-Instruct-2507 Q4_K_M or Q8_0; Qwen3-1.7B; Qwen3-8B; or bring your own endpoint | Qwen3-4B Q4_K_M |
| wake word | hey_thakkali (built in), hey_jarvis, alexa, hey_mycroft, hey_rhasspy, or your own `.onnx` | hey_thakkali |

All model links, sizes and licences live in the registry **`config/catalog.toml`**, not in the code. Setup reads, in order:

1. `--catalog <file>`;
2. the `catalog.toml` setup saved next to the config;
3. the copy built into the binary.

When an upstream moves, or you want to add a model, edit that file; no rebuild is needed. `scripts/dev cargo test -p setup -- --ignored` checks that every link still resolves.

Setup shows each model's licence as you choose. Some voices and all the pretrained wake words are **non-commercial**; see [licenses.md](licenses.md).

## Running on this machine (CPU)

```sh
scripts/llm                                   # llama-server in docker on 127.0.0.1:8080
scripts/dev target/release/thakkalid         # server on :7700
scripts/dev target/release/thakkali ask "what's the weather in Paris?"
scripts/e2e.sh                                # full end-to-end checks (run via scripts/dev)
```

These run headless, from WAV files: `thakkali listen --input in.wav --output out.wav --echo 0.4` plays the file as the mic in real time and leaks the speaker back into it.

With real devices, run the client binary directly on the host (`target/release/thakkali listen`). It needs only `libasound`, which PipeWire and PulseAudio provide. `thakkali devices` lists the devices.

## Jetson Orin Nano (GPU)

The Jetson needs JetPack 6 and Docker (or a native Rust toolchain).

**1. Build `thakkalid`** against sherpa-onnx's Jetson GPU libraries, which bundle onnxruntime-gpu 1.18:

```sh
V=2.0.3
curl -sSL https://github.com/k2-fsa/sherpa-onnx/releases/download/v$V/sherpa-onnx-v$V-linux-aarch64-shared-gpu-onnxruntime-1.18.1-lib.tar.bz2 \
  | tar -xj -C .cache
export DEV_DOCKER_ARGS="-e SHERPA_ONNX_LIB_DIR=/work/.cache/sherpa-onnx-v$V-linux-aarch64-shared-gpu-onnxruntime-1.18.1-lib/lib"
scripts/dev cargo build --release -p server --no-default-features --features shared
```

Run it with `LD_LIBRARY_PATH` pointing at that `lib` directory, and set `provider = "cuda"` in `[stt]` (and optionally in `[tts]`) of `config/server.toml`.

**2. llama.cpp with CUDA.** Build it natively, since it needs JetPack's CUDA toolkit:

```sh
git clone https://github.com/ggml-org/llama.cpp && cd llama.cpp
cmake -B build -DGGML_CUDA=ON && cmake --build build -j6 --target llama-server
./build/bin/llama-server -m ../models/llm/Qwen3-4B-Instruct-2507-Q4_K_M.gguf \
  --host 127.0.0.1 --port 8080 --jinja -c 8192 -ngl 99
```

**3. Free memory for the models.** Run headless with `sudo systemctl set-default multi-user.target`. This frees about 1 GB of the shared 8 GB.

**4. Point the client at the Jetson.** Set `server = "ws://<jetson-ip>:7700"` in `config/client.toml`, or answer the server-address question in `thakkali setup`. Set the same `THAKKALI_SECRET` environment variable for the server, each client and the avatar, or `token` in both configs. `scripts/dev` passes `THAKKALI_SECRET` into the container.

> The GPU steps above are written from the published artifacts but are **not yet tested on hardware**.

## Releases

Pushing a `v*` tag runs `.github/workflows/release.yml`, which does the following:

1. builds and tests both binaries in the build image, on GitHub's x86_64 and arm64 runners;
2. packages each with `scripts/package.sh`;
3. publishes a GitHub release with, per arch, `thakkali-<tag>-<arch>-linux.tar.gz` plus the standalone `thakkali-<tag>-<arch>-linux` and `thakkalid-<tag>-<arch>-linux`, each with a `.sha256`.

A tag with a hyphen (`v0.2.0-rc1`) becomes a pre-release.

```sh
git tag v0.1.0 && git push origin v0.1.0
```

Each archive holds `thakkali`, `thakkalid`, the licence and the third-party notices. They are CPU builds, needing glibc 2.35+ (Ubuntu 22.04, JetPack 6, or newer). `thakkali` also needs ALSA's `libasound.so.2`, which desktops with PulseAudio or PipeWire already have. The Jetson GPU server is still built on the device, as shown above. Unpack the archive, or download a standalone binary and `chmod +x` it, then run `./thakkalid setup` or `./thakkali setup`.

The arm64 job uses the `ubuntu-24.04-arm` runner. GitHub offers it free for public repositories; if your plan has no arm64 runners, delete that matrix entry.

## Your own name

"Hey Thakkali" and openWakeWord's two feature models are built into `thakkali`, and `thakkali setup` writes them to `models/wakeword/`; the other pretrained wake words are downloaded.

1. Train an openWakeWord model for the name with [`training/wakeword`](../training/wakeword/README.md) (`make all install`; it is set up for "hey Thakkali"). Then choose "My own model" in `thakkali setup`, or set `wake.model` in `config/client.toml` (`make install` there also replaces the built-in copy at the next build) and tune `wake.threshold` and `wake.patience` (consecutive 80 ms frames over the threshold needed to wake; default 1). `thakkali detect clip.wav` prints a recording's best score and its longest run of frames over the threshold.
2. Set `name` in `config/server.toml` (`thakkalid setup` asks for it). The system prompt in `prompts/system.md` uses `{{name}}`, `{{date}}` and any key from `[vars]`.

## Licence

GPL-3.0-or-later. See [licenses.md](licenses.md) for the project terms, bundled native code, every model's licence and the online services the plugins use. See [third-party.md](third-party.md) for all crates.
