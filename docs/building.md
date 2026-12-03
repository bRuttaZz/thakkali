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
2. a few settings (name, server address, token; on the server, CPU or CUDA for speech recognition);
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
| voice | 12 English Piper voices (US and British, female and male) | `en_US-ryan-medium` (non-commercial dataset) |
| LLM | Qwen3-4B-Instruct-2507 Q4_K_M or Q8_0; Qwen3-1.7B; Qwen3-8B; or bring your own endpoint | Qwen3-4B Q4_K_M |
| wake word | hey_thakkali or hey_tomato (both built in), hey_jarvis, alexa, hey_mycroft, hey_rhasspy, or your own `.onnx` | hey_thakkali |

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

## CUDA: Jetson Orin Nano and x86_64

Each release has a CUDA build of `thakkalid` for both. Unpack it and keep `lib/` next to the binary:

```sh
tar -xzf thakkalid-<tag>-aarch64-linux-jetson.tar.gz   # x86_64: …-x86_64-linux-cuda12.tar.gz
cd thakkalid-<tag>-aarch64-linux-jetson && ./thakkalid setup
```

**Requirements.** The archive holds sherpa-onnx and onnxruntime, not NVIDIA's libraries.

| | Jetson (arm64) | x86_64 |
|---|---|---|
| system | JetPack 6.1 or newer 6.x (JetPack 6.0 has cuDNN 8) | glibc 2.35+, NVIDIA driver |
| CUDA 12 | `libcublas.so.12` `libcublasLt.so.12` `libcudart.so.12` `libcufft.so.11` | `libcublas.so.12` `libcublasLt.so.12` `libcudart.so.12` `libcurand.so.10` |
| cuDNN 9 | `libcudnn.so.9` | `libcudnn.so.9` |
| bundled onnxruntime | 1.18.1 | 1.28.2 |

On the Jetson, `sudo apt install nvidia-jetpack` installs them. Check what the loader can see:

```sh
ldconfig -p | grep -E 'libcudart.so.12|libcublas.so.12|libcublasLt.so.12|libcudnn.so.9|libcufft.so.11|libcurand.so.10'
```

**`LD_LIBRARY_PATH`** is not needed for the bundled libraries. Set it only if CUDA's own libraries are installed but missing from that list, e.g. `LD_LIBRARY_PATH=/usr/local/cuda/lib64`. A systemd unit does not see your shell's value, so use `Environment=LD_LIBRARY_PATH=…` there.

**Turn it on** with `provider = "cuda"` in `[stt]` and/or `[tts]` of `config/server.toml`. If CUDA cannot be loaded, the log says `Failed to enable CUDA … Fallback to cpu` and it runs on the CPU. At start the server logs what it uses, e.g. `speech recognition on cuda; voice on cpu`; the LLM is a separate process and is not included.

Keep `[tts] provider = "cpu"` for now. On a Jetson Orin Nano the CUDA voice failed within minutes of use. A `Reshape` error is caught (3 tries, then the sentence is skipped), but one like `cudaErrorIllegalAddress` ends the server. Neither has been seen on the CPU.

> The x86_64 CUDA build has only been run without a GPU (CPU fallback). The Jetson archive has not been run yet.

**1. Build it yourself** (on the same arch, in Docker). `scripts/build-cuda.sh` downloads the GPU libraries, checks their SHA-256, and builds `target/cuda/release/thakkalid` with the libraries beside it, so it runs from there. `scripts/package.sh <version> cuda` makes the archive.

```sh
scripts/build-cuda.sh
```

**2. llama.cpp with CUDA.** Build it natively, since it needs JetPack's CUDA toolkit:

```sh
git clone https://github.com/ggml-org/llama.cpp && cd llama.cpp
cmake -B build -DGGML_CUDA=ON && cmake --build build -j6 --target llama-server
./build/bin/llama-server -m ../models/llm/Qwen3-4B-Instruct-2507-Q4_K_M.gguf \
  --host 127.0.0.1 --port 8080 --jinja -c 8192 -ngl 99 -fa on -ctk q8_0 -ctv q8_0
```

**3. Free memory for the models.** On a Jetson, run headless with `sudo systemctl set-default multi-user.target`. This frees about 1 GB of the shared 8 GB. `-ctk q8_0 -ctv q8_0` (with `-fa on`) halves llama-server's context cache, from 1152 to about 610 MB for Qwen3-4B at `-c 8192`, with no change we could hear in the answers. Keep `-c 8192`: a turn that searches the web and reads two pages, after a few long replies, needs about 6000 tokens, and a turn that does not fit fails.

**4. Point the client at the Jetson.** Set `server = "ws://<jetson-ip>:7700"` in `config/client.toml`, or answer the server-address question in `thakkali setup`. Set the same `THAKKALI_SECRET` environment variable for the server, each client and the avatar, or `token` in both configs. `scripts/dev` passes `THAKKALI_SECRET` into the container.

**5. Start at boot.** Two system units; replace `you` and the paths with yours. `thakkalid` waits for the network and llama-server, and `Type=idle` holds it until the rest of the boot has started, so its model loading does not slow the boot. It does not need llama-server to be ready: the LLM is first called on a turn.

```ini
# /etc/systemd/system/llama.service
[Unit]
Description=llama.cpp server for Thakkali
Wants=network-online.target
After=network-online.target

[Service]
User=you
ExecStart=/home/you/llama.cpp/build/bin/llama-server -m /home/you/thakkali/models/llm/Qwen3-4B-Instruct-2507-Q4_K_M.gguf --host 127.0.0.1 --port 8080 --jinja -c 8192 -ngl 99 -fa on -ctk q8_0 -ctv q8_0
Restart=on-failure
RestartSec=5

[Install]
WantedBy=multi-user.target
```

```ini
# /etc/systemd/system/thakkalid.service
[Unit]
Description=Thakkali voice companion server
Wants=network-online.target llama.service
After=network-online.target llama.service

[Service]
Type=idle
User=you
EnvironmentFile=-/etc/thakkali.env
ExecStart=/home/you/thakkali/thakkalid serve
Restart=on-failure
RestartSec=5

[Install]
WantedBy=multi-user.target
```

`User=` makes `thakkalid` find `~/.config/thakkali/server.toml`; add `--config <file>` to use another. Put `THAKKALI_SECRET=…` in `/etc/thakkali.env` (`chmod 600`). Then `sudo systemctl daemon-reload && sudo systemctl enable --now llama thakkalid`, and check with `curl http://127.0.0.1:7700/health` and `journalctl -u thakkalid -b`.

## Releases

Pushing a `v*` tag runs `.github/workflows/release.yml`, which does the following:

1. builds and tests both binaries in the build image, on GitHub's x86_64 and arm64 runners;
2. packages each with `scripts/package.sh`;
3. builds `thakkalid` with CUDA for both architectures and packages it as `thakkalid-<tag>-aarch64-linux-jetson.tar.gz` and `thakkalid-<tag>-x86_64-linux-cuda12.tar.gz`;
4. publishes a GitHub release with, per arch, `thakkali-<tag>-<arch>-linux.tar.gz` plus the standalone `thakkali-<tag>-<arch>-linux` and `thakkalid-<tag>-<arch>-linux`, and the CUDA archives, each with a `.sha256`.

A tag with a hyphen (`v0.2.0-rc1`) becomes a pre-release.

```sh
git tag v0.1.0 && git push origin v0.1.0
```

Each `thakkali-…` archive holds `thakkali`, `thakkalid`, the licence and the third-party notices. They are CPU builds, needing glibc 2.35+ (Ubuntu 22.04, JetPack 6, or newer). `thakkali` also needs ALSA's `libasound.so.2`, which desktops with PulseAudio or PipeWire already have. The CUDA archives hold only `thakkalid`; see [CUDA](#cuda-jetson-orin-nano-and-x86_64). Unpack the archive, or download a standalone binary and `chmod +x` it, then run `./thakkalid setup` or `./thakkali setup`.

The arm64 job uses the `ubuntu-24.04-arm` runner. GitHub offers it free for public repositories; if your plan has no arm64 runners, delete that matrix entry.

## Your own name

"Hey Thakkali" (the default), "Hey Tomato" and openWakeWord's two feature models are built into `thakkali`, and `thakkali setup` writes them all to `models/wakeword/`; the pretrained wake words are downloaded.

To switch between the two, change the file name in `[wake] model` of `client.toml` to `hey_thakkali.onnx` or `hey_tomato.onnx` and restart `thakkali listen`; both use `threshold = 0.7` and `patience = 2`. "Hey Tomato" is less reliable so far: it woke on 55 of 64 synthetic clips (four voices) where "Hey Thakkali" woke on all 64, and it has not been trained on real recordings yet. A lower `threshold` or [your own recordings](../training/wakeword/README.md#another-wake-word) should help. If an older setup has no `hey_tomato.onnx`, run `thakkali setup` again and keep your config: it adds the missing files. The wake word does not change the companion's name, which is `name` in `server.toml`.

1. Train an openWakeWord model for the name with [`training/wakeword`](../training/wakeword/README.md) (`make all install`; it is set up for "hey Thakkali", and `make NAME=hey_tomato` for "hey Tomato"). Then choose "My own model" in `thakkali setup`, or set `wake.model` in `config/client.toml` (`make install` there also replaces a built-in copy at the next build) and tune `wake.threshold` and `wake.patience` (consecutive 80 ms frames over the threshold needed to wake; default 1). `thakkali detect clip.wav` prints a recording's best score and its longest run of frames over the threshold.
2. Set `name` in `config/server.toml` (`thakkalid setup` asks for it). The system prompt in `prompts/system.md` uses `{{name}}`, `{{date}}` and any key from `[vars]`.

## Licence

GPL-3.0-or-later. See [licenses.md](licenses.md) for the project terms, bundled native code, every model's licence and the online services the plugins use. See [third-party.md](third-party.md) for all crates.
