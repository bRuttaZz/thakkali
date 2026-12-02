-- SPDX-License-Identifier: GPL-3.0-or-later
-- Mirrors the conversation on thakkali-avatar (https://github.com/bruttazz/thakkali-avatar):
-- peeks on a near wake word, turns round to listen, thinks, talks, and shows what was said.
-- An unreachable avatar is ignored; it is retried after `retry` seconds.
-- Requests carry THAKKALI_SECRET (or `token`) as a Bearer token, which the avatar checks.
local KEEP_THOUGHTS = 5
local state, reply, down_until, thoughts = "idle", "", 0, {}
local answering = false   -- listening because we asked something, not because we were interrupted

local function post(ctx, path, body)
  local c = ctx.config
  if os.time() < down_until then return end
  local url = (c.url or "http://127.0.0.1:5055") .. path
  local headers = { ["content-type"] = "application/json" }
  local secret = os.getenv("THAKKALI_SECRET") or c.token or ""
  if secret ~= "" then headers.authorization = "Bearer " .. secret end
  local ok, res = pcall(http.post, url, json.encode(body), { headers = headers, timeout = c.timeout or 0.5 })
  if not ok or res.status == 401 then
    down_until = os.time() + (c.retry or 30)
    log(ok and "avatar refused the token (THAKKALI_SECRET)" or "avatar not reachable at " .. url)
  end
end

local function show(ctx, role, text) post(ctx, "/text", { role = role, text = text }) end
local function set(ctx, s) post(ctx, "/state", { state = s }) end

return {
  on_near_wake = function(_, ctx)
    if state == "idle" then set(ctx, "wakeword") end
  end,

  on_follow_up = function() answering = true end,

  on_state = function(e, ctx)
    local prev = state
    state = e.state
    if state == "listening" then
      reply = ""
      set(ctx, prev == "speaking" and not answering and "interrupted" or "listening")
      answering = false
    elseif state == "thinking" then
      set(ctx, "thinking")
    elseif state == "speaking" then
      set(ctx, "talking")
    elseif prev == "speaking" then
      post(ctx, "/command", { name = "happy" })   -- squints, then back to work
    else
      set(ctx, "idle")
    end
  end,

  on_transcript = function(e, ctx)
    reply = ""
    if e.text ~= "" then show(ctx, "user", e.text) end
  end,

  -- the reply streams in token by token; update the screen once per sentence
  on_delta = function(e, ctx)
    reply = reply .. e.text
    if e.text:find("[%.!?,;:]") then show(ctx, "assistant", reply) end
  end,

  on_reply = function(e, ctx)
    if e.text ~= "" then show(ctx, "assistant", e.text) end
    reply = ""
  end,

  -- show it now, and make the recent ones the avatar's own idle thoughts
  on_thought = function(e, ctx)
    table.insert(thoughts, e.text)
    if #thoughts > KEEP_THOUGHTS then table.remove(thoughts, 1) end
    post(ctx, "/thoughts", { thoughts = thoughts })
    if state == "idle" then show(ctx, "thought", e.text) end
  end,
}
