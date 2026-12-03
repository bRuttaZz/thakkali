# Wire protocol (v1)

Each client opens one **WebSocket** to the server, by default `ws://<server>:7700/`. Any path is accepted.

A plain `GET /health` on the same port answers `200 {"status":"ok"}` without a token, for monitoring: `curl http://<server>:7700/health`. The models load before the server listens, so an answer means it is ready.

| WebSocket frame | carries |
|---|---|
| text | one JSON message (below) |
| binary | audio: PCM, signed 16-bit little-endian, mono |

**Audio**

- Client → server audio is always 16 kHz.
- Server → client audio uses the rate given in the preceding `audio_start`. Piper medium voices are 22.05 kHz.
- Binary frames carry no turn id. They belong to the current turn: on the uplink, from `turn_start` to `audio_end`; on the downlink, the turn named in the last `audio_start`.

Messages are at most 1 MiB. Ping/pong and close are standard WebSocket control frames. Either side ends a connection with the WebSocket closing handshake: on exit, on Ctrl+C, and when the server shuts down. A peer that vanishes without one is treated as an ordinary disconnect. Any WebSocket client works, including a browser.

`crates/proto` implements the transport: `proto::connect(url)` / `proto::accept(stream)` return a pair of channels, driven by one I/O thread per connection.

## Messages

Every JSON message has a `"type"` field.

| type | direction | fields | meaning |
|---|---|---|---|
| `hello` | C→S | `version`, `token`, `client`, `tools[]` | first message; `tools` are the client's Lua tools |
| `welcome` | S→C | `session`, `name` | handshake accepted; `name` is the companion's name |
| `turn_start` | C→S | `turn`, `text?`, `speak` | new turn: text, or voice (`text: null`, then audio) |
| `audio_end` | C→S | `turn` | end of the user's speech |
| `cancel` | C→S | `turn` | stop the turn (barge-in, or no speech) |
| `transcript` | S→C | `turn`, `text` | what the server heard (empty means nothing understood) |
| `tool` | S→C | `turn`, `name` | the server is running a tool |
| `reply` | S→C | `turn`, `delta` | a piece of reply text |
| `audio_start` | S→C | `turn`, `rate` | reply audio follows at `rate` Hz |
| `turn_end` | S→C | `turn`, `follow_up` | all text and audio for the turn has been sent; `follow_up` (default false): the reply ended with a question, so the client may start a voice turn without the wake word |
| `tool_call` | S→C | `id`, `name`, `args` | run a client tool |
| `tool_result` | C→S | `id`, `result` | its result (same conventions as Lua tools) |
| `error` | S→C | `turn?`, `message` | something failed; a `turn_end` still follows |
| `thought` | S→C | `text` | an idle thought, sent between turns (see `[thoughts]` in `server.toml`) |

`turn` ids are chosen by the client and increase over time. Messages for any turn other than the current one are ignored.

```mermaid
sequenceDiagram
  participant C as client
  participant S as server
  C->>S: WebSocket upgrade (GET /)
  C->>S: hello
  S->>C: welcome
  loop each turn
    C->>S: turn_start
    opt voice
      C->>S: binary audio … audio_end
    end
    S->>C: transcript
    S-->>C: tool / tool_call ⇄ tool_result
    S->>C: reply … audio_start, binary audio …
    S->>C: turn_end
  end
```

Example handshake:

```json
{"type":"hello","version":1,"token":"","client":"laptop","tools":[{"name":"open_url","description":"…","parameters":{…}}]}
{"type":"welcome","session":0,"name":"Thakkali"}
```

## Compatibility and security

- **Versioning.** Bump `proto::VERSION` on any breaking change. The server rejects other versions.
- **Auth.** The `token` in `hello` must match the server's `token` when one is set. `THAKKALI_SECRET` in the environment overrides `token` on both sides, so the secret can stay out of config files. The server warns at start when no token is set. The client's `avatar.lua` sends the same secret to thakkali-avatar as `Authorization: Bearer …`. The token travels in clear text, so it keeps out other devices on a trusted LAN but is no protection on an untrusted network.
- **No encryption.** The connection is plain `ws://`, meant for a trusted LAN. For other networks, use WireGuard, or a TLS-terminating reverse proxy in front of the server (`wss://`).
- **Codec.** Audio is raw PCM: 256 kbit/s up and about 350 kbit/s down, which is fine on a LAN. A compressed codec (e.g. Opus) could be added later, negotiated in `hello`.
