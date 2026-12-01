-- SPDX-License-Identifier: GPL-3.0-or-later
-- Long-term memory in a Markdown file on the server, shared by every client:
--
--   [memory1: Favourite tea]
--   Masala chai, not too sweet.
--
-- Every memory is added to the system prompt; the tools let the LLM add, change and forget them.
-- The file can be edited by hand; text before the first memory is kept.

local HEADER = "^%[memory(%d+):%s*(.-)%]%s*$"

local function path(ctx)
  local f = ctx.config.file or "../memory.md"
  return f:sub(1, 1) == "/" and f or ctx.base .. "/" .. f
end

local function trim(s) return (s:gsub("^%s+", ""):gsub("%s+$", "")) end

local function load(ctx)
  local list, head, cur = {}, {}, nil
  local f = io.open(path(ctx))
  if f then
    for line in f:lines() do
      local id, heading = line:match(HEADER)
      if id then
        cur = { id = tonumber(id), heading = heading, lines = {} }
        table.insert(list, cur)
      else
        table.insert(cur and cur.lines or head, line)
      end
    end
    f:close()
  end
  for _, m in ipairs(list) do m.text = trim(table.concat(m.lines, "\n")) end
  return list, trim(table.concat(head, "\n"))
end

local function save(ctx, list, head)
  local p = path(ctx)
  local f = assert(io.open(p .. ".tmp", "w"))
  if head ~= "" then f:write(head, "\n\n") end
  for _, m in ipairs(list) do
    f:write(("[memory%d: %s]\n%s\n\n"):format(m.id, m.heading, m.text))
  end
  f:close()
  assert(os.rename(p .. ".tmp", p))
end

-- one line for a heading; no line in the text may look like a header
local function heading(s) return trim((s or ""):gsub("[%]\n]", " ")) end
local function body(s) return trim((s or ""):gsub("\n%[memory", "\n [memory")) end

local function find(list, id)
  for i, m in ipairs(list) do
    if m.id == tonumber(id) then return i, m end
  end
end

local function render(list)
  local out = {}
  for _, m in ipairs(list) do
    table.insert(out, ("[memory%d: %s] %s"):format(m.id, m.heading, (m.text:gsub("\n", " "))))
  end
  return table.concat(out, "\n")
end

local id_param = { type = "integer", description = "the memory number, e.g. 3 for [memory3]" }

return {
  prompt = function(ctx)
    if ctx.config.in_prompt == false then return nil end
    local list = load(ctx)
    if #list == 0 then
      return "You have no saved memories yet. When the user asks you to remember something, use the remember tool."
    end
    return "To save, change or delete a memory, call remember, update_memory or forget; "
      .. "never say you did it without calling the tool.\n\n"
      .. "Everything you remember about the user is listed below. Follow these memories. "
      .. "You know nothing else about the user: if asked about anything not listed, say you don't remember it.\n"
      .. render(list)
  end,

  tools = {
    {
      name = "remember",
      description = "Save something to long-term memory: a fact about the user, a preference, or an instruction for how to behave. Use when the user asks you to remember something.",
      parameters = {
        type = "object",
        properties = {
          heading = { type = "string", description = "a short title, e.g. Favourite tea" },
          text = { type = "string", description = "what to remember, in full" },
        },
        required = { "heading", "text" },
      },
      run = function(args, ctx)
        local list, head = load(ctx)
        local next_id = 1
        for _, m in ipairs(list) do next_id = math.max(next_id, m.id + 1) end
        table.insert(list, { id = next_id, heading = heading(args.heading), text = body(args.text) })
        save(ctx, list, head)
        return ("Saved as memory%d."):format(next_id)
      end,
    },
    {
      name = "recall",
      description = "List everything in long-term memory.",
      run = function(_, ctx)
        local list = load(ctx)
        return #list == 0 and "No memories saved." or render(list)
      end,
    },
    {
      name = "update_memory",
      description = "Change an existing memory: give its number and the new heading and/or text.",
      parameters = {
        type = "object",
        properties = { id = id_param, heading = { type = "string" }, text = { type = "string" } },
        required = { "id" },
      },
      run = function(args, ctx)
        local list, head = load(ctx)
        local _, m = find(list, args.id)
        if not m then return "There is no memory" .. tostring(args.id) .. "." end
        if args.heading and args.heading ~= "" then m.heading = heading(args.heading) end
        if args.text and args.text ~= "" then m.text = body(args.text) end
        save(ctx, list, head)
        return ("Updated memory%d."):format(m.id)
      end,
    },
    {
      name = "forget",
      description = "Delete a memory by its number.",
      parameters = { type = "object", properties = { id = id_param }, required = { "id" } },
      run = function(args, ctx)
        local list, head = load(ctx)
        local i, m = find(list, args.id)
        if not m then return "There is no memory" .. tostring(args.id) .. "." end
        table.remove(list, i)
        save(ctx, list, head)
        return ("Forgot memory%d (%s)."):format(m.id, m.heading)
      end,
    },
  },
}
