# Licences

> This page summarises licence terms so you can make informed choices. It is not legal advice. The licence texts themselves are authoritative.

## This project

Copyright (C) 2026 The Thakkali contributors.

The source code in this repository is licensed under the **GNU General Public License, version 3 or (at your option) any later version** (`GPL-3.0-or-later`). The full text is in [`LICENSE`](../LICENSE). Every source file carries an `SPDX-License-Identifier: GPL-3.0-or-later` line. The Lua plugins, prompt template, configs, scripts and docs are under the same licence.

```
This program is free software: you can redistribute it and/or modify it under the terms of the
GNU General Public License as published by the Free Software Foundation, either version 3 of the
License, or (at your option) any later version.

This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without
even the implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU
General Public License for more details.
```

### What GPL-3.0 means in practice

| You may | When you distribute copies or modified versions you must |
|---|---|
| use it for any purpose, privately or commercially | license the whole work under GPL-3.0 (or later) |
| study and change the source | provide the complete corresponding source, or a written offer for it, with any binaries |
| share copies, modified or not | keep copyright and licence notices intact, and say that you changed the files (and when) |
| charge for copies or support | give recipients the same rights; add no further restrictions (including DRM-style limits on installation, §6) |

The licence also includes an express patent licence from contributors (§11), terminates if you violate it (with a cure period, §8), and comes with **no warranty** (§15–16).

Running the software yourself, including on your own LAN, is not distribution, and it places no obligations on you. GPL-3.0 is not the AGPL, so offering it over a network does not by itself require releasing source.

### Why GPL

`thakkalid` links **espeak-ng** (through `piper-phonemize`) and embeds espeak-ng's data, both GPL-3.0-or-later. Any distributed server binary is therefore a GPL-3.0 work. Using the same licence for the whole project keeps that simple.

## Bundled native code

These are compiled or statically linked into the binaries; they are not Rust crates.

| component | in | licence | notes |
|---|---|---|---|
| espeak-ng (+ `espeak-ng-data`, ucd-tools) | `thakkalid` | GPL-3.0-or-later | via `piper-phonemize`; phonemizer for Piper voices |
| piper-phonemize | `thakkalid` | GPL-3.0-or-later | |
| sherpa-onnx | `thakkalid` | Apache-2.0 | STT/TTS runtime (prebuilt; static, shared in the CUDA archives) |
| ONNX Runtime | `thakkalid` | MIT | bundled in sherpa-onnx; the CUDA archives add its CUDA provider, which loads NVIDIA's own libraries from the system (not included) |
| kaldi-native-fbank, kaldi-decoder, kaldi-native-io, kaldifst/OpenFst, ssentencepiece | `thakkalid` | Apache-2.0 | bundled in sherpa-onnx |
| kissfft | `thakkalid` | BSD-3-Clause | bundled in sherpa-onnx |
| utf8proc | `thakkalid` | MIT | bundled in sherpa-onnx |
| WebRTC audio processing (PulseAudio's packaging) | `thakkali` | BSD-3-Clause | echo cancellation |
| Abseil | `thakkali` | Apache-2.0 | dependency of WebRTC APM |
| Lua 5.4 | both | MIT | vendored by `mlua` |
| bzip2 (pure-Rust port) | both | bzip2-1.0.6 (BSD-style) | unpacking model archives |

Apache-2.0 and BSD/MIT code can be combined with GPL-3.0 code. Their notices must be preserved when you distribute binaries, for example by shipping this file and [third-party.md](third-party.md).

## Rust crates

All 321 crates compiled into the binaries are listed with versions in [third-party.md](third-party.md). Regenerate the list with `scripts/dev scripts/licenses.sh`. All of these licences are GPL-3.0 compatible:

- **Permissive.** MIT, Apache-2.0, BSD-2/3-Clause, ISC, Zlib, 0BSD, Unlicense, CC0, BlueOak, Unicode-3.0 (ICU data), and CDLA-Permissive-2.0 (the `webpki-roots` CA list). These require keeping copyright and licence notices; Apache-2.0 additionally requires keeping NOTICE files and marking changes.
- **MPL-2.0** (`cssparser`, `selectors`, used by the HTML helper). This is a file-level copyleft: changes to those files stay MPL-2.0. MPL-2.0 is explicitly compatible with GPL-3.0.
- **GPL-3.0-or-later** (`piper-phonemize`).

## Models

**Models are not covered by this repository's licence.** `thakkalid setup` and `thakkali setup` download them from their publishers, using the links in `config/catalog.toml`, after showing each URL and licence, and only once you confirm. The exceptions are the two openWakeWord feature models, `hey_thakkali` and `hey_tomato`, which are kept in `models/wakeword`, built into the `thakkali` binary, and written out by `thakkali setup`. Your use of a model is governed by that model's terms.

| model | used for | licence | key obligations |
|---|---|---|---|
| Parakeet TDT 0.6B v2 / v3 (NVIDIA, sherpa-onnx export) | STT | CC-BY-4.0 | credit NVIDIA, link the licence, note changes |
| Zipformer small en (k2-fsa/icefall) | STT | Apache-2.0 | keep notices |
| Piper voice models (rhasspy/piper-voices) | TTS | MIT (model files) | keep notice |
| … their training datasets (shown per voice in setup) | TTS | varies, see below | follow the dataset terms |
| Qwen3-4B-Instruct-2507, Qwen3-1.7B, Qwen3-8B (Alibaba Qwen, GGUF by unsloth) | LLM | Apache-2.0 | keep licence and notices |
| openWakeWord `melspectrogram`, `embedding_model` (v0.5.1, built in) | wake word features | Apache-2.0 | keep notices |
| openWakeWord pretrained wake words (hey_jarvis, alexa, hey_mycroft, hey_rhasspy) | wake word | CC BY-NC-SA 4.0 | non-commercial only, credit, share-alike |
| hey_thakkali, hey_tomato (trained here, [training/wakeword](../training/wakeword/README.md); built in) | wake word | trained on research data (ACAV100M, AudioSet); the first hey_thakkali also on CC BY-NC MMS-TTS clips | personal, non-commercial |

Dataset licences of the Piper voices offered in setup:

| voice | dataset licence | commercial use |
|---|---|---|
| en_US-joe-medium | CC0 | yes |
| en_US-kristin-medium, en_US-ljspeech-high, en_GB-cori-high | public domain | yes |
| en_US-libritts_r-medium, en_GB-alba-medium | CC BY 4.0 | yes, with credit |
| en_GB-northern_english_male-medium | CC BY-SA | yes, with credit and share-alike |
| en_US-lessac-medium | Blizzard Challenge 2013 Lessac licence | check the licence; research use |
| en_US-kusal-medium | not stated (model card points to Mycroft's mimic2; fine-tuned from lessac) | unclear; treat as personal use |
| en_US-hfc_female/hfc_male-medium, en_US-ryan-medium | CC BY-NC-SA 4.0 | no |

**Choosing models.** For personal use, any of these is fine. To use the companion commercially, avoid the NC voices and the pretrained wake words: train your own wake word model, and pick a CC0, public-domain or CC BY voice.

## Online services used by plugins

The bundled plugins call these services at run time. Their terms apply to that data.

| plugin | service | terms |
|---|---|---|
| `weather.lua` | Open-Meteo forecast and geocoding API | free for non-commercial use; data CC BY 4.0 (credit "Weather data by Open-Meteo.com") |
| `web.lua` | DuckDuckGo HTML results, or your own SearXNG instance | DuckDuckGo's terms of service; SearXNG is AGPL-3.0 self-hosted software |
| `web.lua` `read_page` | whatever page the LLM opens | that site's terms and copyright |
