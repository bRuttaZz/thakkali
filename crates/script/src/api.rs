// SPDX-License-Identifier: GPL-3.0-or-later
//! Host functions exposed to Lua: `http`, `json`, `html`, `log`.

use mlua::{Lua, LuaSerdeExt, Result, Table};
use scraper::{Html, Selector};
use std::time::Duration;

const USER_AGENT: &str = "Mozilla/5.0 (X11; Linux x86_64; rv:140.0) Gecko/20100101 Firefox/140.0";

pub fn install(lua: &Lua) -> Result<()> {
    let g = lua.globals();
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(15)))
        .http_status_as_error(false)
        .user_agent(USER_AGENT)
        .build()
        .into();

    let http = lua.create_table()?;
    let a = agent.clone();
    http.set(
        "get",
        lua.create_function(move |lua, (url, opts): (String, Option<Table>)| {
            let mut req = a.get(&url);
            if let Some(o) = &opts {
                if let Some(t) = timeout(o)? {
                    req = req.config().timeout_global(Some(t)).build();
                }
                for (k, v) in pairs(o, "headers")? {
                    req = req.header(k, v);
                }
                for (k, v) in pairs(o, "query")? {
                    req = req.query(k, v);
                }
            }
            response(lua, req.call())
        })?,
    )?;
    http.set(
        "post",
        lua.create_function(move |lua, (url, body, opts): (String, String, Option<Table>)| {
            let mut req = agent.post(&url);
            if let Some(o) = &opts {
                if let Some(t) = timeout(o)? {
                    req = req.config().timeout_global(Some(t)).build();
                }
                for (k, v) in pairs(o, "headers")? {
                    req = req.header(k, v);
                }
            }
            response(lua, req.send(body))
        })?,
    )?;
    g.set("http", http)?;

    let json = lua.create_table()?;
    json.set(
        "encode",
        lua.create_function(|lua, v: mlua::Value| {
            let v: serde_json::Value = lua.from_value(v)?;
            Ok(v.to_string())
        })?,
    )?;
    json.set(
        "decode",
        lua.create_function(|lua, s: String| {
            let v: serde_json::Value = serde_json::from_str(&s).map_err(mlua::Error::external)?;
            lua.to_value(&v)
        })?,
    )?;
    g.set("json", json)?;

    let html = lua.create_table()?;
    html.set("text", lua.create_function(|_, s: String| Ok(text(&Html::parse_document(&s))))?)?;
    html.set(
        "select",
        lua.create_function(|lua, (s, css): (String, String)| {
            let sel = Selector::parse(&css).map_err(|e| mlua::Error::external(e.to_string()))?;
            let doc = Html::parse_document(&s);
            let out = lua.create_table()?;
            for el in doc.select(&sel) {
                let item = lua.create_table()?;
                item.set("text", squash(&el.text().collect::<Vec<_>>().join(" ")))?;
                item.set("href", el.value().attr("href"))?;
                out.push(item)?;
            }
            Ok(out)
        })?,
    )?;
    g.set("html", html)?;

    g.set(
        "log",
        lua.create_function(|_, msg: mlua::Variadic<String>| {
            eprintln!("[lua] {}", msg.join(" "));
            Ok(())
        })?,
    )?;
    Ok(())
}

fn pairs(opts: &Table, key: &str) -> Result<Vec<(String, String)>> {
    match opts.get::<Option<Table>>(key)? {
        Some(t) => t.pairs::<String, String>().collect(),
        None => Ok(Vec::new()),
    }
}

/// `timeout` in seconds, overriding the default 15 s.
fn timeout(opts: &Table) -> Result<Option<Duration>> {
    Ok(opts.get::<Option<f64>>("timeout")?.map(Duration::from_secs_f64))
}

fn response(lua: &Lua, res: std::result::Result<ureq::http::Response<ureq::Body>, ureq::Error>) -> Result<Table> {
    let mut res = res.map_err(mlua::Error::external)?;
    let t = lua.create_table()?;
    t.set("status", res.status().as_u16())?;
    t.set("body", res.body_mut().read_to_string().map_err(mlua::Error::external)?)?;
    Ok(t)
}

/// Readable text of the main content: `<article>`, `<main>` or `<body>`, minus page chrome.
fn text(doc: &Html) -> String {
    let skip = ["script", "style", "noscript", "head", "template", "nav", "header", "footer", "aside", "form", "button", "svg"];
    let root = ["article", "main", "body"]
        .iter()
        .find_map(|t| doc.select(&Selector::parse(t).unwrap()).next())
        .unwrap_or_else(|| doc.root_element());
    let parts: Vec<&str> = root
        .descendants()
        .filter_map(|n| {
            let t = n.value().as_text()?;
            let hidden = n.ancestors().any(|a| a.value().as_element().is_some_and(|e| skip.contains(&e.name())));
            (!hidden).then_some(&**t)
        })
        .collect();
    squash(&parts.join(" "))
}

fn squash(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}
