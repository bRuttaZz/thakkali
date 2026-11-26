-- SPDX-License-Identifier: GPL-3.0-or-later
-- Current weather from Open-Meteo (open data, no API key).
local codes = {
  [0] = "clear sky", [1] = "mostly clear", [2] = "partly cloudy", [3] = "overcast",
  [45] = "fog", [48] = "fog", [51] = "light drizzle", [53] = "drizzle", [55] = "heavy drizzle",
  [61] = "light rain", [63] = "rain", [65] = "heavy rain", [71] = "light snow", [73] = "snow",
  [75] = "heavy snow", [80] = "rain showers", [81] = "rain showers", [82] = "violent showers",
  [95] = "thunderstorm", [96] = "thunderstorm with hail", [99] = "thunderstorm with hail",
}

local function get_json(url, query)
  local r = http.get(url, { query = query })
  if r.status ~= 200 then error("HTTP " .. r.status .. " from " .. url) end
  return json.decode(r.body)
end

return {
  tools = {
    {
      name = "get_weather",
      description = "Get the current weather and today's forecast for a city.",
      parameters = {
        type = "object",
        properties = { location = { type = "string", description = "City name, e.g. Paris" } },
      },
      run = function(args, ctx)
        local place = args.location or ctx.config.default_location
        if not place or place == "" then return "Ask the user which city they mean." end
        local geo = get_json("https://geocoding-api.open-meteo.com/v1/search", { name = place, count = "1" })
        local loc = geo.results and geo.results[1]
        if not loc then return "No place called " .. place .. " was found." end
        local w = get_json("https://api.open-meteo.com/v1/forecast", {
          latitude = tostring(loc.latitude),
          longitude = tostring(loc.longitude),
          current = "temperature_2m,apparent_temperature,weather_code,wind_speed_10m",
          daily = "temperature_2m_max,temperature_2m_min,precipitation_probability_max",
          timezone = "auto",
          forecast_days = "1",
        })
        local c, d = w.current, w.daily
        return string.format(
          "%s, %s: %s, %.0f°C (feels like %.0f°C), wind %.0f km/h. Today: high %.0f°C, low %.0f°C, %d%% chance of rain.",
          loc.name, loc.country or "", codes[c.weather_code] or "unknown conditions",
          c.temperature_2m, c.apparent_temperature, c.wind_speed_10m,
          d.temperature_2m_max[1], d.temperature_2m_min[1], d.precipitation_probability_max[1] or 0)
      end,
    },
  },
}
