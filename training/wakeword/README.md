# Wake word training: "hey Thakkali"

This trains the client's [openWakeWord](https://github.com/dscripka/openWakeWord) model for **hey Thakkali** (തക്കാളി, /heː t̪ɐkːaːɭi/), with the Kerala retroflex ḷ. Everything runs on the CPU in Docker, one job at a time. Downloads, audio clips and features stay in `data/` and the model lands in `out/`; both directories are git-ignored.

```mermaid
flowchart LR
  subgraph clips["data/clips/positive|negative/source/"]
    E["piper_en<br/>904 English voices,<br/>Kerala-style IPA"]
    M["piper_ml<br/>Malayalam voices<br/>arjun, meera"]
    R["real<br/>make record"]
    X["external<br/>Gemini, ChatGPT…<br/>make import"]
  end
  clips --> A["augment<br/>noise · music · reverb · EQ · pitch"]
  A --> F["openWakeWord features<br/>16 × 96 per 2 s clip"]
  N[("ACAV100M features<br/>500 h of negatives")] --> T
  F --> T["auto_train<br/>DNN, 3 phases"]
  V[("11 h validation<br/>speech + noise")] --> T
  T --> O["out/hey_thakkali.onnx"]
```

## Quick start

```sh
cd training/wakeword
make all          # fetch → synth → prune → features → train → test   (about 2 h)
make install      # copies the model to ../../models/wakeword/
```

`config/client.toml` already points at it (`threshold = 0.7`, `patience = 2`). `thakkali detect some.wav` prints a recording's best score and how many 80 ms frames in a row stayed over the threshold.

`make help` lists every target. Variables such as `make synth-en EN_POS=30000` override the defaults at the top of the `Makefile`.

## Steps

| target | does | output |
|---|---|---|
| `make fetch` | voices, AudioSet noise (1 shard ≈ 500 clips), MIT room responses, 500 h slice of ACAV100M negative features (≈ 4.3 GB, `ACAV_HOURS`), validation features | `data/{models,vendor,background,rir,features}` |
| `make synth` | `synth-en`, `synth-ml`: positives and near-miss negatives; resumable, and each clip's phrase and settings go to `index.tsv` | `data/clips/*/piper_en,piper_ml` |
| `make record` / `record-negative` | records `N` (30) takes of `SECS` (3) s from the host mic (`MIC`, default `pulse`; see `arecord -L`); flags silent or clipped takes; imports nothing | `data/unchecked/*` |
| `make split FILE=long.wav` | cuts one long recording (Audacity, phone; any format, anywhere on disk) into takes in `data/unchecked/KIND/` for you to check; prints where it skipped a take. `KIND=negative` for near misses, `OWN=0` if it is not your voice (no `rec-` prefix) | `data/unchecked/*` |
| `make import` | cuts each file in `data/inbox/{positive,negative}/` into one clip per take, measured against the file's own noise floor; files already ≤ 1.9 s are kept whole, and each skip is explained | `data/clips/*/real` (files named `rec-*`), `data/clips/*/external` |
| `make prune` | moves silent or noise-only clips (quieter than −50 dB, or under 10 dB between loud and quiet frames) to `data/rejected/` | `data/rejected/` |
| `make stats` | counts clips per source | |
| `make features` | augments every clip once (recordings ×20, imports ×5) and computes features; 10% of clips are held out for testing | `data/work/*.npy` |
| `make train` | openWakeWord `auto_train`: a DNN with `LAYER` (128) units, trained for `STEPS` (50000) | `out/hey_thakkali.onnx` |
| `make test` | at `THRESHOLD` (0.7): recall and false accepts per source, false wakes per hour at patience 1–3, and the best score for every `data/test/*.wav` | |

## Where the voices come from

| source | voices | how it says "Thakkali" |
|---|---|---|
| `piper_en` | LibriTTS-R Piper model (piper-sample-generator), 904 speakers, randomly blended in pairs | IPA spellings fed straight to the model (`phrases/positive_en.txt`): dental t, short ɐ, long ɑː, first- or second-syllable stress, and clear, dark or r-coloured l, since English voices have no ɭ. A few plain spellings cover English-style "th" readers. |
| `piper_ml` | Piper `ml_IN` arjun and meera | Malayalam script through espeak `ml` (gives tɐkːˈaːɭi), plus IPA lines |
| `real` | you and your family | as you say it: the best data there is |
| `external` | Gemini, ChatGPT, anything else | see [prompts.md](prompts.md) |

Meta's MMS-TTS Malayalam voice was tried for the first model and dropped: it sounded noisy and mispronounced the word.

The single-speaker Malayalam voices are resampled ±12% per clip (a smaller or larger voice), and augmentation adds pitch shifts on top.

**Negatives matter as much.** *Thakkali* is an everyday kitchen word, so "thakkali" alone, "thakkali curry", "rendu kilo thakkali" and other Malayalam speech are all negatives, as are sound-alikes such as "hey Kaali", "hey Thaali", "hey thakkol", "hey Kelly", "hey Charlie" and "hey tequila". Add your own to `phrases/negative_*.txt` or record them.

## Results (first model, 2026-11-29)

Synthetic data only: 24.5k positives, 26k negatives (including 1.5k and 2k MMS clips, since removed), 500 h of ACAV negatives. The default model is the 128-unit DNN; `out/hey_thakkali_v1_l32.onnx` is the 32-unit one, kept for comparison.

| check | result |
|---|---|
| unseen voices (the server's kusal and hfc_female Piper voices), "hey Thakkali" ×6 | all wake: score 0.999, 5–7 frames over 0.8 |
| same voices: "Thakkali curry", "Hey Kali", "Hey Charlie…", "two kilos of tomatoes" | none wake: score ≤ 0.06 |
| full client loop: "Hey Thakkali, what time is it?" vs "The thakkali curry is ready. Hey Kali, hey Charlie, what time is it?" | wakes and answers / stays asleep |
| held-out clips with heavy noise and reverb, one 2 s window, threshold 0.7 | recall 46%, false accepts 1.5% |
| 11.3 h of continuous speech, music and noise, threshold 0.7 | false wakes per hour: 8.5 (patience 1), **1.5 (patience 2)**, 0.27 (patience 3) |

The noisy held-out recall is deliberately harsh (backgrounds down to −10 dB SNR). The validation hours are wall-to-wall talk and music, much denser than a quiet room. **No real voice has been tested yet**: record yourself (`make record`) and retrain, then try it live.

### Tuning in `config/client.toml`

| symptom | change |
|---|---|
| wakes on its own (TV, conversation) | `patience = 3`, or `threshold = 0.8` |
| misses you | `threshold = 0.5`; better, record yourself and retrain |

## Another wake word

`NAME` picks the wake word. `hey_thakkali` uses `phrases/` and `data/` directly; any other name has its own `phrases/NAME/`, `data/NAME/` (clips, features, recordings, test files) and `out/NAME.onnx`, and shares the downloads.

```sh
make NAME=hey_tomato synth prune features train test install
```

In IPA lines for the English voice, use only sounds it knows: it drops `ʈ` and a plain `o`. `thakkalid transcribe clip.wav` is a quick check.

Results for `hey_tomato` (2026-12-03; 20k + 3k synthetic positives, no real voices saying it yet), at threshold 0.7:

| check | result |
|---|---|
| unseen voices (kusal, hfc_female, ryan, bryce) through the client, patience 2 | 11 of 12 wake; 0 of 20 near misses do ("tomato", "hey potato", "hey Thakkali"…) |
| held-out noisy clips | recall 58.8%, false accepts 2.0% |
| 11.3 h of speech, music and noise | false wakes per hour: 5.3 (patience 1), **0.88 (patience 2)**, 0.18 (patience 3) |

## Retraining later

```sh
make record N=50              # takes land in data/unchecked/positive/
make record-negative          # near misses, in data/unchecked/negative/
# listen, delete the bad takes, move the good ones to data/inbox/positive/ (or negative/)
make import
make clean-features features train test install
```

- **Any recorder works**: Audacity, GNOME Sound Recorder, a phone. For one long session, leave about a second of silence between takes and run `make split FILE=~/session.wav`; the takes land in `data/unchecked/positive/` to check before moving them to `data/inbox/positive/`. Files can also go straight into `data/inbox/<kind>/` for `make import`. Start the name with `rec-` for your own voice (weighted ×20); anything else counts as external (×5).
- **If the recorder says SILENT**, the mic is muted (the mic-mute key) or wrong: list devices with `arecord -L` and pass one, e.g. `make record MIC=plughw:CARD=sofhdadsp,DEV=6`. The plain ALSA `default` device records silence on some laptops.
- **To change the phrase lists**, edit `phrases/*.txt`, then run `make clean-synth synth`.
- **If it misses you**, add recordings, or lower `wake.threshold` in the client (0.3–0.5).
- **If it fires on its own**, add the thing that triggered it as a negative (`make record-negative`, or a phrase line), raise the threshold, or train with more ACAV hours (`ACAV_HOURS=1000 make fetch`, then delete the old `acav_*h.npy`).
- **To test real-world clips**, put WAVs in `data/test/` (for example `thakkali listen` captures, or phone recordings converted with ffmpeg). `make test` prints each file's highest score.

## Resources

Each container is capped at `MEM` (6g) and runs single-process. Measured on a 22-thread laptop: fetch ≈ 25 min (network-bound), synth ≈ 75 min, features ≈ 20 min, training ≈ 8 min. Disk: about 6 GB in `data/`.

## Licences

The code here is GPL-3.0-or-later. The model you train is shaped by its training data:

| data | licence |
|---|---|
| LibriTTS-R Piper voice | CC BY 4.0 |
| Piper ml_IN voices | IndicTTS Malayalam corpus; see its terms |
| ACAV100M features, AudioSet | research datasets of YouTube audio |
| MIT impulse responses | CC BY 4.0 |

Treat the trained model as **personal and non-commercial**. For commercial use, replace the ACAV and AudioSet negatives with data whose licence allows it. The first model (2026-11-29) was also trained on MMS-TTS clips, which are CC BY-NC 4.0; retraining drops them.
