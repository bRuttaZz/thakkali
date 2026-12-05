-- SPDX-License-Identifier: GPL-3.0-or-later
-- Web search (DuckDuckGo HTML, or a SearXNG instance if configured) and page reading.
local MAX_CHARS = 3000

local function decode_ddg(href)
  local target = href and href:match("uddg=([^&]+)")
  if not target then return href end
  return (target:gsub("%%(%x%x)", function(h) return string.char(tonumber(h, 16)) end))
end

local function form_encode(s)
  return (s:gsub("[^%w%-_%.~ ]", function(c) return string.format("%%%02X", c:byte()) end):gsub(" ", "+"))
end

local function ddg(query)
  local r = http.post("https://html.duckduckgo.com/html/", "q=" .. form_encode(query),
    { headers = { ["Content-Type"] = "application/x-www-form-urlencoded" } })
  if r.status ~= 200 then error("search failed: HTTP " .. r.status) end
  local titles = html.select(r.body, "a.result__a")
  local snippets = html.select(r.body, ".result__snippet")
  local out = {}
  for i = 1, math.min(5, #titles) do
    out[#out + 1] = { title = titles[i].text, url = decode_ddg(titles[i].href), snippet = snippets[i] and snippets[i].text or "" }
  end
  return out
end

local function searxng(base, query)
  local r = http.get(base .. "/search", { query = { q = query, format = "json" } })
  if r.status ~= 200 then error("search failed: HTTP " .. r.status) end
  local out = {}
  for i, res in ipairs(json.decode(r.body).results or {}) do
    if i > 5 then break end
    out[#out + 1] = { title = res.title, url = res.url, snippet = res.content or "" }
  end
  return out
end

return {
  tools = {
    {
      name = "web_search",
      description = "Search the internet (the web) and return titles, URLs and snippets. Use it whenever the user asks to search, look up, google or find something online or on the internet, and for anything current or that you do not know: news, prices, scores, people, places, events.",
      parameters = {
        type = "object",
        properties = { query = { type = "string", description = "What to search for, as you would type it into a search engine" } },
        required = { "query" },
      },
      run = function(args, ctx)
        local results = ctx.config.searxng and searxng(ctx.config.searxng, args.query) or ddg(args.query)
        if #results == 0 then return "No results." end
        return json.encode(results)
      end,
    },
    {
      name = "read_page",
      description = "Open a web page, e.g. a URL from web_search, and return its readable text (truncated), to answer from the page itself.",
      parameters = {
        type = "object",
        properties = { url = { type = "string" } },
        required = { "url" },
      },
      run = function(args)
        local r = http.get(args.url)
        if r.status ~= 200 then return "Could not open page: HTTP " .. r.status end
        return html.text(r.body):sub(1, MAX_CHARS)
      end,
    },
  },
}
