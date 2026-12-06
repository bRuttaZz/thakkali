// SPDX-License-Identifier: GPL-3.0-or-later
//! Lua plugin host shared by client and server.
//!
//! A plugin is a `*.lua` file returning a table with an optional `tools` list,
//! optional `on_<event>` hook functions and an optional `prompt` function. See docs/plugins.md.
//! `[plugin.<stem>] enabled = false` in the config skips a plugin.

mod api;

use anyhow::{Context, Result, anyhow};
use mlua::{Function, Lua, LuaSerdeExt, Table};
use proto::ToolSpec;
use serde_json::{Value, json};
use std::path::Path;

struct Tool {
    spec: ToolSpec,
    intents: Vec<String>,
    run: Function,
    config: Value,
}

pub struct Plugins {
    lua: Lua,
    tools: Vec<Tool>,
    /// Each plugin's table and the `ctx` its hooks receive.
    hooks: Vec<(Table, Table)>,
    /// Directory that relative paths in plugin settings resolve against.
    base: String,
}

impl Plugins {
    pub fn empty() -> Self {
        let lua = Lua::new();
        api::install(&lua).expect("lua api");
        Self { lua, tools: Vec::new(), hooks: Vec::new(), base: ".".into() }
    }

    /// Loads every `*.lua` in `dir`. `config` holds per-plugin tables keyed by file stem;
    /// `base` (the config file's directory) is given to plugins as `ctx.base`.
    pub fn load(dir: &Path, config: &Value, base: &Path) -> Result<Self> {
        let mut plugins = Self::empty();
        plugins.base = base.to_string_lossy().into();
        if !dir.is_dir() {
            return Ok(plugins);
        }
        let mut files: Vec<_> = std::fs::read_dir(dir)?
            .filter_map(|e| e.ok().map(|e| e.path()))
            .filter(|p| p.extension().is_some_and(|x| x == "lua"))
            .collect();
        files.sort();
        for path in files {
            let stem = path.file_stem().unwrap().to_string_lossy().to_string();
            let cfg = config.get(&stem).cloned().unwrap_or(json!({}));
            if cfg.get("enabled") == Some(&Value::Bool(false)) {
                continue;
            }
            plugins.add(&path, cfg).with_context(|| format!("plugin {}", path.display()))?;
        }
        Ok(plugins)
    }

    fn add(&mut self, path: &Path, config: Value) -> Result<()> {
        let code = std::fs::read_to_string(path)?;
        let name = path.file_name().unwrap().to_string_lossy();
        let plugin: Table = self.lua.load(code).set_name(format!("@{name}")).eval()?;
        if let Some(tools) = plugin.get::<Option<Table>>("tools")? {
            for tool in tools.sequence_values::<Table>() {
                let tool = tool?;
                let parameters = match tool.get::<Option<Table>>("parameters")? {
                    Some(t) => self.lua.from_value(mlua::Value::Table(t))?,
                    None => json!({ "type": "object", "properties": {} }),
                };
                let intents = match tool.get::<Option<Table>>("intents")? {
                    Some(t) => t.sequence_values::<String>().collect::<mlua::Result<_>>()?,
                    None => Vec::new(),
                };
                self.tools.push(Tool {
                    spec: ToolSpec {
                        name: tool.get("name")?,
                        description: tool.get("description")?,
                        parameters,
                    },
                    intents,
                    run: tool.get("run")?,
                    config: config.clone(),
                });
            }
        }
        let ctx = self.ctx(&config)?;
        self.hooks.push((plugin, ctx));
        Ok(())
    }

    pub fn specs(&self) -> Vec<ToolSpec> {
        self.tools.iter().map(|t| t.spec.clone()).collect()
    }

    pub fn has(&self, name: &str) -> bool {
        self.tools.iter().any(|t| t.spec.name == name)
    }

    /// Runs a tool. A string result is context for the LLM; a table with `speak` is said verbatim.
    pub fn call(&self, name: &str, args: &Value, text: Option<&str>) -> Result<Value> {
        let tool = self.tools.iter().find(|t| t.spec.name == name).ok_or_else(|| anyhow!("no tool {name}"))?;
        let ctx = self.ctx(&tool.config)?;
        ctx.set("text", text)?;
        let args = if args.is_object() { args.clone() } else { json!({}) };
        let out: mlua::Value = tool.run.call((self.lua.to_value(&args)?, ctx))?;
        Ok(self.lua.from_value(out)?)
    }

    fn ctx(&self, config: &Value) -> mlua::Result<Table> {
        let ctx = self.lua.create_table()?;
        ctx.set("config", self.lua.to_value(config)?)?;
        ctx.set("base", self.base.as_str())?;
        Ok(ctx)
    }

    /// What plugins add to the system prompt: each `prompt(ctx)` that returns text.
    pub fn prompts(&self) -> Vec<String> {
        let mut out = Vec::new();
        for (plugin, ctx) in &self.hooks {
            let Ok(Some(f)) = plugin.get::<Option<Function>>("prompt") else { continue };
            match f.call::<Option<String>>(ctx) {
                Ok(Some(s)) if !s.trim().is_empty() => out.push(s),
                Ok(_) => {}
                Err(e) => eprintln!("plugin prompt: {e}"),
            }
        }
        out
    }

    /// Tools with an intent pattern (a Lua pattern) that matches the lowercased text, in load order.
    pub fn intents(&self, text: &str) -> Vec<String> {
        let text = text.to_lowercase();
        let Ok(find) = self.lua.globals().get::<Table>("string").and_then(|s| s.get::<Function>("find")) else {
            return Vec::new();
        };
        let hit = |p: &String| find.call::<Option<usize>>((text.as_str(), p.as_str())).ok().flatten().is_some();
        self.tools.iter().filter(|t| t.intents.iter().any(hit)).map(|t| t.spec.name.clone()).collect()
    }

    /// Calls `on_<event>(payload, ctx)` on every plugin that defines it. Errors are logged, not raised.
    pub fn emit(&self, event: &str, payload: &Value) {
        let key = format!("on_{event}");
        for (hook, ctx) in &self.hooks {
            let Ok(Some(f)) = hook.get::<Option<Function>>(key.as_str()) else { continue };
            let res = self.lua.to_value(payload).and_then(|v| f.call::<()>((v, ctx)));
            if let Err(e) = res {
                eprintln!("plugin {key}: {e}");
            }
        }
    }
}

/// `{"speak": "..."}` from a tool means: say this, skip the LLM.
pub fn speak_of(result: &Value) -> Option<&str> {
    result.get("speak").and_then(Value::as_str)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn plugins(code: &str) -> Plugins {
        let dir = std::env::temp_dir().join(format!("plugins-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("t.lua"), code).unwrap();
        std::fs::write(dir.join("off.lua"), "return { tools = {{ name = 'off', description = '', run = print }} }").unwrap();
        let p = Plugins::load(&dir, &json!({ "t": { "greeting": "hello" }, "off": { "enabled": false } }), Path::new("/cfg")).unwrap();
        std::fs::remove_dir_all(&dir).unwrap();
        p
    }

    #[test]
    fn tools_intents_hooks() {
        let p = plugins(
            r#"
            seen = nil
            return {
              tools = {{
                name = "greet", description = "say hi",
                parameters = { type = "object", properties = { who = { type = "string" } } },
                intents = { "^say hi" },
                run = function(args, ctx) return { speak = ctx.config.greeting .. " " .. (args.who or ctx.text) } end,
              }},
              on_ping = function(p, ctx) seen = p.n .. ctx.config.greeting end,
              prompt = function(ctx) return "base " .. ctx.base end,
            }"#,
        );
        assert_eq!(p.specs()[0].parameters["properties"]["who"]["type"], "string");
        assert_eq!(p.intents("Say hi please"), ["greet"]);
        assert!(p.intents("hello").is_empty());
        let out = p.call("greet", &json!({ "who": "you" }), None).unwrap();
        assert_eq!(speak_of(&out), Some("hello you"));
        p.emit("ping", &json!({ "n": 3 }));
        assert_eq!(p.lua.globals().get::<String>("seen").unwrap(), "3hello");
        assert!(!p.has("off"), "disabled plugin is skipped");
        assert_eq!(p.prompts(), ["base /cfg"]);
    }

    #[test]
    fn host_api() {
        let p = Plugins::empty();
        let v: String = p
            .lua
            .load(
                r#"
                local t = json.decode('{"a":[1,2]}')
                local links = html.select('<p>x <a href="/u">link</a></p>', "a")
                return json.encode(t.a[2]) .. links[1].text .. links[1].href .. html.text("<b>hi</b><script>no</script> there")
                "#,
            )
            .eval()
            .unwrap();
        assert_eq!(v, "2link/uhi there");
        let refused: bool = p.lua.load("return pcall(http.post, 'http://127.0.0.1:1', '', { timeout = 0.5 })").eval().unwrap();
        assert!(!refused);
    }
}
