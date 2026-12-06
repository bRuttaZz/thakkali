# Lua plugins

Both binaries load every `*.lua` file in their `plugins` directory:

- the server from `plugins/server/`, for tools the LLM can call on the Jetson;
- the client from `plugins/client/`, for tools that run on your computer and hooks on client events.

Client tools are sent to the server in `hello`, so the LLM sees them alongside the server's tools.

A plugin returns a table. Every field is optional:

```lua
return {
  tools = {
    {
      name = "get_weather",                    -- unique across all plugins
      description = "Current weather for a city.",
      parameters = {                           -- JSON schema shown to the LLM (optional)
        type = "object",
        properties = { location = { type = "string" } },
      },
      intents = { "weather in (%a+)" },        -- optional Lua patterns, matched on the lowercased transcript
      run = function(args, ctx)
        -- ctx.config = this plugin's [plugin.<file stem>] table from the config
        -- ctx.text   = the transcript, when called through an intent
        return "context for the LLM"           -- or a table, or { speak = "said verbatim" }
      end,
    },
  },
  on_state = function(e, ctx) end,             -- hooks: on_<event>(payload, ctx); ctx.config as above
  prompt = function(ctx) return "…" end,       -- server: text appended to the system prompt every turn
}
```

## Settings

Each plugin reads its own table from the config as `ctx.config`, in tools, hooks and `prompt`. `ctx.base` is the config file's directory; resolve relative paths in your settings against it, as the rest of the config does:

```toml
[plugin.avatar]       # plugins/client/avatar.lua
enabled = true        # false skips the plugin entirely (works for any plugin)
url = "http://127.0.0.1:5055"
```

## Return values

| `run` returns | effect |
|---|---|
| a string or a table | given to the LLM as the tool result; the LLM phrases the answer |
| `{ speak = "…" }` | said as-is, without another LLM pass |
| `{ speak = "…", args = { … } }` | the same; through an intent, `args` are what the tool acted on (see below) |

**Intents** run a tool directly when one of its patterns matches the transcript, skipping the LLM entirely. Only `{ speak = … }` results are used on this path. When several tools match, they are tried in load order until one returns `speak`; a tool passes the turn on by returning anything else, and when every one passes it goes to the normal LLM flow.

**History.** The last `history` turns go to the LLM with their tool calls, and each result shortened to 300 characters, so the LLM sees that what was done came from a tool. An intent is recorded as a call with the `args` its tool returned (or `{}`): return them, so the LLM learns which arguments a phrasing needs.

## Host API

| function | returns |
|---|---|
| `http.get(url, { headers = {}, query = {}, timeout = 15 })` | `{ status, body }`; raises if unreachable |
| `http.post(url, body, { headers = {}, timeout = 15 })` | `{ status, body }`; raises if unreachable |
| `json.encode(value)` / `json.decode(string)` | string / value |
| `html.text(html)` | readable text of `<article>`, `<main>` or `<body>`, without page chrome |
| `html.select(html, css)` | list of `{ text, href }` |
| `log(...)` | prints to stderr |

The full Lua 5.4 standard library is available, including `os` and `io`. Plugins are your own trusted code.

## Hooks

Hooks are called as `on_<event>(payload, ctx)`.

| event | side | payload |
|---|---|---|
| `near_wake` | client | `{ score }`: idle, and the wake word score reached `wake.near` (at most every 3 s) |
| `wake` | client | `{}` |
| `follow_up` | client | `{}`: the reply asked something; listening for the answer without the wake word |
| `state` | client | `{ state = "idle" \| "listening" \| "thinking" \| "speaking" }`; only on change. A reply goes back to `thinking` while playback pauses, e.g. during a tool call |
| `transcript` | both | `{ text }` |
| `tool` | client | `{ name }` |
| `delta` | client | `{ text }`: a piece of the reply as it streams in |
| `reply` | client: `{ text }`; server: `{ text, reply }` | the finished reply |
| `thought` | client | `{ text }`: an idle thought from the server |

Client hooks run on their own thread, so a slow hook never blocks audio.

## Included

- `server/time.lua`: `get_time` and `get_date`, with intents.
- `server/weather.lua`: Open-Meteo, no API key.
- `server/web.lua`: `web_search` (DuckDuckGo HTML, or `[plugin.web] searxng = "http://…"`) and `read_page`.
- `server/memory.lua`: long-term memory in `memory.md` (`[plugin.memory] file`), shared by every client. Tools: `remember`, `recall`, `update_memory` and `forget`. Its `prompt` lists every memory in the system prompt (turn off with `in_prompt = false`), so standing instructions like "call me boss" apply to every reply. The file format is:

  ```
  [memory1: Favourite tea]
  Masala chai with ginger.
  ```
- `client/desktop.lua`: `open_url` and `notify` on your computer.
- `client/state.lua`: writes the current state to `$XDG_RUNTIME_DIR/thakkali.state`, e.g. to drive a face animation or a status bar.
- `client/avatar.lua`: drives [thakkali-avatar](https://github.com/bruttazz/thakkali-avatar) over HTTP. It peeks on `near_wake`, turns round to listen, thinks, talks, shows what you said and the reply, and shows idle thoughts. If the avatar can't be reached, the hook gives up after `timeout` seconds and stays quiet for `retry` seconds; the voice loop carries on as normal.

## Testing a plugin

```sh
thakkalid tool                                      # list tools
thakkalid tool get_weather '{"location":"Paris"}'   # run one
thakkalid tool --text "what time is it"             # test intents
```
