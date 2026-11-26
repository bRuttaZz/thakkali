-- SPDX-License-Identifier: GPL-3.0-or-later
-- Tools the server's LLM can run on this machine.
local function sh_quote(s) return "'" .. s:gsub("'", "'\\''") .. "'" end

return {
  tools = {
    {
      name = "open_url",
      description = "Open a web page in the browser on the user's computer.",
      parameters = {
        type = "object",
        properties = { url = { type = "string" } },
        required = { "url" },
      },
      run = function(args)
        os.execute("xdg-open " .. sh_quote(args.url) .. " >/dev/null 2>&1 &")
        return { speak = "Opening it on your screen." }
      end,
    },
    {
      name = "notify",
      description = "Show a desktop notification on the user's computer, e.g. to keep a note visible.",
      parameters = {
        type = "object",
        properties = { text = { type = "string" } },
        required = { "text" },
      },
      run = function(args)
        os.execute("notify-send " .. sh_quote(args.text) .. " >/dev/null 2>&1")
        return "Notification shown."
      end,
    },
  },
}
