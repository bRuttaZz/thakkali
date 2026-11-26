# Architecture

Two binaries talk over one WebSocket on the LAN.

- **`companion`** is the client. It runs on the laptop (later Android): mic and speaker, echo cancellation, wake word, VAD, console UI, Lua plugins.
- **`companiond`** is the server. It runs on the Jetson: STT, LLM orchestration, tools, TTS, Lua plugins.

The LLM runs as a separate `llama-server` process (llama.cpp, OpenAI-compatible HTTP). That keeps CUDA and model swaps out of our build, and any OpenAI-compatible endpoint works.

```mermaid
flowchart LR
  subgraph Client["companion (laptop)"]
    MIC[mic] --> RS1[resample 16 kHz] --> AEC[WebRTC AEC3]
    AEC --> WW[openWakeWord<br/>tract]
    AEC --> VAD[earshot VAD]
    AEC --> UP[uplink PCM]
    DN[downlink PCM] --> PLAY[player<br/>ducking] --> SPK[speaker]
    PLAY -- played samples --> AEC
    CLUA[Lua plugins<br/>hooks + local tools]
  end
  subgraph Server["companiond (Jetson)"]
    STT[Parakeet TDT<br/>sherpa-onnx]
    ORCH[turn pipeline<br/>intents → LLM → tools]
    SLUA[Lua plugins<br/>tools]
    TTS[Piper VITS<br/>sherpa-onnx + espeak-ng]
  end
  LLM[(llama-server<br/>Qwen3-4B)]
  UP == WebSocket ==> STT --> ORCH
  ORCH <--> LLM
  ORCH <--> SLUA
  ORCH -- sentences --> TTS == WebSocket ==> DN
  ORCH -. tool_call .-> CLUA
```

## A voice turn

```mermaid
sequenceDiagram
  participant U as User
  participant C as companion
  participant S as companiond
  participant L as llama-server
  U->>C: "Hey <name>, what's the weather in Paris?"
  C->>C: wake word fires
  C->>S: turn_start {turn, text: null}
  C->>S: audio frames (16 kHz PCM)
  C->>C: VAD: 700 ms of silence
  C->>S: audio_end
  S->>S: STT
  S->>C: transcript
  alt an intent pattern matches
    S->>S: run tool, speak result directly
  else
    S->>L: chat (stream) + tool schemas
    L-->>S: tool_call get_weather
    S->>C: tool {name}
    S->>S: Lua get_weather → Open-Meteo
    S->>L: tool result
    L-->>S: text deltas
  end
  S->>C: reply deltas (text)
  S->>S: sentence splitter → TTS per sentence
  S->>C: audio_start {rate} + audio frames
  S->>C: turn_end
  C->>U: plays reply
```

The first sentence is synthesised while the LLM is still writing the rest, so time to first audio is STT + LLM time to first sentence + one sentence of TTS.

## Barge-in

The wake word keeps running while the reply plays. The echo canceller removes the client's own voice from the mic, using the samples the speaker actually played as its reference. When the VAD hears the user over the reply, playback is ducked (`audio.duck`). If the wake word fires:

1. The client sends `cancel`, clears its playback queue and starts a new turn.
2. The server stops LLM generation and TTS for the old turn.
3. Late audio from the old turn is dropped by its turn id.

```mermaid
stateDiagram-v2
  [*] --> Idle
  Idle --> Listening: wake word
  Listening --> Replying: VAD end of speech
  Listening --> Idle: no speech (start_timeout_ms)
  Replying --> Idle: turn_end and playback drained
  Replying --> Listening: wake word (cancel old turn)
```

## Threads

| Process | Thread | Job |
|---|---|---|
| client | cpal input / output callbacks | capture mono chunks; play from the queue and report played samples |
| client | main | resample, AEC, VAD, wake word, state machine, uplink |
| client, server | WebSocket I/O | one thread per connection: sends queued frames, reads with a 5 ms timeout |
| client | net reader | server frames → playback queue / events |
| client | plugins | Lua hooks and local tool calls, so slow scripts never stall audio |
| server | per connection | read frames, manage turns |
| server | per turn | STT → intents/LLM/tools |
| server | per turn voice | TTS per sentence → audio frames |

Everything is blocking std I/O with channels. There is no async runtime.

## Name independence

Nothing in the code knows the companion's name. It comes from:

- `name` in `config/server.toml`, sent to clients in `welcome` and substituted into the system prompt as `{{name}}`;
- the wake word model file in `config/client.toml` (`wake.model`).

## Measured (Intel Core Ultra 7 155H, CPU only, release build)

| Step | Cost |
|---|---|
| Client idle (wake word + AEC + VAD) | ~8% of one core, 34 MB RSS (the inference itself is ~2.3 ms per 80 ms) |
| AEC echo removal (speaker → mic, no talk-over) | 46 dB |
| STT, 4 s utterance (Parakeet int8) | ~0.3 s |
| TTS, 4 s of speech (Piper medium) | ~0.6 s |
| LLM Qwen3-4B Q4_K_M | ~11 tokens/s; prompt is cached after the first turn |
| Barge-in success, echo gain 0.3 / 0.6 | 5/5 / 4/5 |

On the Jetson, the GPU should make the LLM and STT much faster.
