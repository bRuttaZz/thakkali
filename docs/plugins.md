# Lua plugins

Both binaries load every `*.lua` file in their `plugins` directory:

- the server from `plugins/server/`, for tools the LLM can call on the Jetson;
- the client from `plugins/client/`, for tools that run on your computer and hooks on client events.

Client tools are sent to the server in `hello`, so the LLM sees them alongside the server's tools.

A plugin returns a table:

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
  on_state = function(e) end,                  -- hooks: on_<event>(payload)
}
```

## Return values

| `run` returns | effect |
|---|---|
| a string or a table | given to the LLM as the tool result; the LLM phrases the answer |
| `{ speak = "…" }` | said as-is, without another LLM pass |

**Intents** run a tool directly when one of its patterns matches the transcript, skipping the LLM entirely. Only `{ speak = … }` results are used on this path. Any other result falls back to the normal LLM flow.

## Host API

| function | returns |
|---|---|
| `http.get(url, { headers = {}, query = {} })` | `{ status, body }` |
| `http.post(url, body, { headers = {} })` | `{ status, body }` |
| `json.encode(value)` / `json.decode(string)` | string / value |
| `html.text(html)` | readable text of `<article>`, `<main>` or `<body>`, without page chrome |
| `html.select(html, css)` | list of `{ text, href }` |
| `log(...)` | prints to stderr |

The full Lua 5.4 standard library is available, including `os` and `io`. Plugins are your own trusted code.

## Hooks

Hooks are called as `on_<event>(payload)`.

| event | side | payload |
|---|---|---|
| `wake` | client | `{}` |
| `state` | client | `{ state = "idle" \| "listening" \| "thinking" \| "speaking" }` |
| `transcript` | both | `{ text }` |
| `tool` | client | `{ name }` |
| `reply` | client: `{ text }`; server: `{ text, reply }` | the finished reply |

Client hooks run on their own thread, so a slow hook never blocks audio.

## Included

- `server/time.lua`: `get_time` and `get_date`, with intents.
- `server/weather.lua`: Open-Meteo, no API key.
- `server/web.lua`: `web_search` (DuckDuckGo HTML, or `[plugin.web] searxng = "http://…"`) and `read_page`.
- `client/desktop.lua`: `open_url` and `notify` on your computer.
- `client/state.lua`: writes the current state to `$XDG_RUNTIME_DIR/companion.state`, e.g. to drive a face animation or a status bar.

## Testing a plugin

```sh
companiond tool                                      # list tools
companiond tool get_weather '{"location":"Paris"}'   # run one
companiond tool --text "what time is it"             # test intents
```
