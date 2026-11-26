// SPDX-License-Identifier: GPL-3.0-or-later
//! Streaming client for an OpenAI-compatible `/chat/completions` endpoint (llama-server).

use crate::config;
use anyhow::{Result, bail};
use proto::ToolSpec;
use serde_json::{Value, json};
use std::io::{BufRead, BufReader};
use std::sync::atomic::{AtomicBool, Ordering};

#[derive(Default, Debug)]
pub struct ToolCall {
    pub id: String,
    pub name: String,
    pub args: String,
}

pub struct Completion {
    pub text: String,
    pub tool_calls: Vec<ToolCall>,
}

pub struct Llm {
    agent: ureq::Agent,
    cfg: config::Llm,
}

impl Llm {
    pub fn new(cfg: config::Llm) -> Self {
        let agent = ureq::Agent::config_builder().http_status_as_error(false).build().into();
        Self { agent, cfg }
    }

    /// Streams one completion, calling `on_text` per content delta. Stops early when `cancel` is set.
    pub fn chat(
        &self,
        messages: &[Value],
        tools: &[ToolSpec],
        cancel: &AtomicBool,
        mut on_text: impl FnMut(&str),
    ) -> Result<Completion> {
        let mut body = json!({
            "model": self.cfg.model,
            "messages": messages,
            "stream": true,
            "temperature": self.cfg.temperature,
            "max_tokens": self.cfg.max_tokens,
        });
        if !tools.is_empty() {
            body["tools"] = tools
                .iter()
                .map(|t| json!({ "type": "function", "function": t }))
                .collect();
        }
        if let Some(extra) = self.cfg.extra.as_object() {
            for (k, v) in extra {
                body[k] = v.clone();
            }
        }

        let mut req = self.agent.post(&self.cfg.url);
        if !self.cfg.api_key.is_empty() {
            req = req.header("Authorization", format!("Bearer {}", self.cfg.api_key));
        }
        let mut res = req.send_json(&body)?;
        if !res.status().is_success() {
            bail!("llm {}: {}", res.status(), res.body_mut().read_to_string().unwrap_or_default());
        }

        let mut out = Completion { text: String::new(), tool_calls: Vec::new() };
        for line in BufReader::new(res.into_body().into_reader()).lines() {
            if cancel.load(Ordering::Relaxed) {
                break;
            }
            let line = line?;
            let Some(data) = line.strip_prefix("data:").map(str::trim) else { continue };
            if data == "[DONE]" {
                break;
            }
            let v: Value = serde_json::from_str(data)?;
            let delta = &v["choices"][0]["delta"];
            if let Some(t) = delta["content"].as_str() {
                out.text.push_str(t);
                on_text(t);
            }
            for c in delta["tool_calls"].as_array().into_iter().flatten() {
                let i = c["index"].as_u64().unwrap_or(0) as usize;
                if out.tool_calls.len() <= i {
                    out.tool_calls.resize_with(i + 1, Default::default);
                }
                let tc = &mut out.tool_calls[i];
                if let Some(id) = c["id"].as_str() {
                    tc.id = id.into();
                }
                tc.name.push_str(c["function"]["name"].as_str().unwrap_or(""));
                tc.args.push_str(c["function"]["arguments"].as_str().unwrap_or(""));
            }
        }
        Ok(out)
    }
}
