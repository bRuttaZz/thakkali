-- SPDX-License-Identifier: GPL-3.0-or-later
-- Local date and time. Intents answer common phrasings without the LLM.
local function nozero(s) return (s:gsub("^0", ""):gsub(" 0", " ")) end

return {
  tools = {
    {
      name = "get_time",
      description = "Get the current local time.",
      intents = { "what time is it", "what's the time", "what is the time", "tell me the time" },
      run = function()
        return { speak = "It's " .. nozero(os.date("%I:%M %p")) .. "." }
      end,
    },
    {
      name = "get_date",
      description = "Get today's date and weekday.",
      intents = { "what day is it", "what's the date", "what is the date", "today's date" },
      run = function()
        return { speak = "Today is " .. nozero(os.date("%A, %B %d")) .. "." }
      end,
    },
  },
}
