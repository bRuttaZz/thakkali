// SPDX-License-Identifier: GPL-3.0-or-later
//! Lua plugin host shared by client and server.
//!
//! A plugin is a `*.lua` file returning a table with an optional `tools` list
//! and optional `on_<event>` hook functions. See docs/plugins.md.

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
    hooks: Vec<Table>,
}

impl Plugins {
    pub fn empty() -> Self {
        let lua = Lua::new();
        api::install(&lua).expect("lua api");
        Self { lua, tools: Vec::new(), hooks: Vec::new() }
    }

    /// Loads every `*.lua` in `dir`. `config` holds per-plugin tables keyed by file stem.
    pub fn load(dir: &Path, config: &Value) -> Result<Self> {
        let mut plugins = Self::empty();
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
        self.hooks.push(plugin);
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
        let ctx = self.lua.create_table()?;
        ctx.set("config", self.lua.to_value(&tool.config)?)?;
        ctx.set("text", text)?;
        let args = if args.is_object() { args.clone() } else { json!({}) };
        let out: mlua::Value = tool.run.call((self.lua.to_value(&args)?, ctx))?;
        Ok(self.lua.from_value(out)?)
    }

    /// First tool whose intent pattern (a Lua pattern) matches the lowercased text.
    pub fn intent(&self, text: &str) -> Option<String> {
        let text = text.to_lowercase();
        let find: Function = self.lua.globals().get::<Table>("string").ok()?.get("find").ok()?;
        self.tools.iter().find_map(|t| {
            t.intents
                .iter()
                .any(|p| find.call::<Option<usize>>((text.as_str(), p.as_str())).ok().flatten().is_some())
                .then(|| t.spec.name.clone())
        })
    }

    /// Calls `on_<event>(payload)` on every plugin that defines it. Errors are logged, not raised.
    pub fn emit(&self, event: &str, payload: &Value) {
        let key = format!("on_{event}");
        for hook in &self.hooks {
            let Ok(Some(f)) = hook.get::<Option<Function>>(key.as_str()) else { continue };
            let res = self.lua.to_value(payload).and_then(|v| f.call::<()>(v));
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
        let p = Plugins::load(&dir, &json!({ "t": { "greeting": "hello" } })).unwrap();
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
              on_ping = function(p) seen = p.n end,
            }"#,
        );
        assert_eq!(p.specs()[0].parameters["properties"]["who"]["type"], "string");
        assert_eq!(p.intent("Say hi please").as_deref(), Some("greet"));
        assert_eq!(p.intent("hello"), None);
        let out = p.call("greet", &json!({ "who": "you" }), None).unwrap();
        assert_eq!(speak_of(&out), Some("hello you"));
        p.emit("ping", &json!({ "n": 3 }));
        assert_eq!(p.lua.globals().get::<i64>("seen").unwrap(), 3);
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
    }
}
