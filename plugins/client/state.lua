-- SPDX-License-Identifier: GPL-3.0-or-later
-- Writes the companion's state (idle, listening, thinking, speaking) to a file,
-- for status bars or a face animation to watch.
local path

local function target(cfg)
  if cfg.file and cfg.file ~= "" then return cfg.file end
  return (os.getenv("XDG_RUNTIME_DIR") or "/tmp") .. "/companion.state"
end

return {
  on_state = function(e)
    path = path or target(config and config.state or {})
    local f = io.open(path, "w")
    if f then f:write(e.state, "\n"); f:close() end
  end,
}
