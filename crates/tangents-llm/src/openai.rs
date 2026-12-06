//! OpenAI-compatible Chat Completions: OpenAI, OpenRouter and local servers (LM Studio, Ollama,
//! llama.cpp). `POST {base}/chat/completions`, non-streaming.
//!
//! Structured output is `response_format: {type: "json_schema", json_schema: {name, strict:
//! true, schema}}`. Servers or routed models that reject it get the schema in the system text
//! instead, first with JSON mode (`{type: "json_object"}`), then with no `response_format` at all.
//! The answer is validated either way.

use crate::config::Provider;
use crate::error::LlmError;
use crate::http::{http_error, post_json};
use crate::{Answer, Request, Role, Usage};
use serde_json::{Value, json};

/// How the schema is conveyed. Steps down on a rejection and stays there for the repair.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Mode {
    /// `response_format: json_schema` (strict).
    Native,
    /// `response_format: json_object`, schema in the system text.
    JsonObject,
    /// No `response_format`, schema in the system text.
    Plain,
}

pub(crate) struct Compat {
    pub mode: Mode,
}

impl Compat {
    pub fn new() -> Compat {
        Compat { mode: Mode::Native }
    }

    /// One answer; `requests` counts every HTTP request, including format fallbacks.
    pub fn call(&mut self, req: &Request<'_>, requests: &mut u32) -> Result<Answer, LlmError> {
        let url = format!("{}/chat/completions", req.cfg.base_url());
        loop {
            *requests += 1;
            let reply = post_json(&url, &headers(req), &body(req, self.mode), req.cfg.timeout(), req.key)?;
            if (200..300).contains(&reply.status) {
                return parse(&reply.body, req.cfg.max_output_tokens).map_err(|e| match (e, req.key) {
                    (LlmError::Http { status, message }, Some(k)) => LlmError::Http { status, message: k.redact(&message) },
                    (e, _) => e,
                });
            }
            let err = http_error(&reply, req.key);
            match (self.mode, &err) {
                (Mode::Native, LlmError::Http { status, message }) if rejects_format(*status, message) => self.mode = Mode::JsonObject,
                (Mode::JsonObject, LlmError::Http { status, message }) if rejects_format(*status, message) => self.mode = Mode::Plain,
                _ => return Err(err),
            }
        }
    }
}

/// Whether an error status reads as "this server or model cannot do that response format".
/// OpenRouter answers `require_parameters` with no matching endpoint as a 404.
fn rejects_format(status: u16, message: &str) -> bool {
    let m = message.to_ascii_lowercase();
    matches!(status, 400 | 404 | 422)
        && (m.contains("response_format")
            || m.contains("json_schema")
            || m.contains("json_object")
            || m.contains("structured output")
            || m.contains("structured_output")
            || (m.contains("no endpoints") && m.contains("parameter")))
}

pub(crate) fn headers(req: &Request<'_>) -> Vec<(&'static str, String)> {
    req.key.map(|k| vec![("authorization", format!("Bearer {}", k.expose()))]).unwrap_or_default()
}

/// `[A-Za-z0-9_-]{1,64}`, as OpenAI requires of `json_schema.name`.
fn schema_name(name: &str) -> String {
    let s: String = name.chars().map(|c| if c.is_ascii_alphanumeric() || c == '_' || c == '-' { c } else { '_' }).take(64).collect();
    if s.is_empty() { "answer".into() } else { s }
}

pub(crate) fn body(req: &Request<'_>, mode: Mode) -> Value {
    let provider = &req.cfg.provider;
    // OpenAI calls the system role `developer` for current models; others expect `system`.
    let system_role = if *provider == Provider::OpenAi { "developer" } else { "system" };
    let system = match mode {
        Mode::Native => req.system.to_string(),
        Mode::JsonObject | Mode::Plain => format!(
            "{}\n\nReply with a single JSON object and nothing else (no Markdown, no commentary). It must match this JSON Schema exactly:\n{}",
            req.system,
            serde_json::to_string_pretty(req.schema).unwrap_or_default()
        ),
    };
    let mut messages = vec![json!({"role": system_role, "content": system})];
    for t in req.turns {
        let role = if t.role == Role::User { "user" } else { "assistant" };
        messages.push(json!({"role": role, "content": t.content}));
    }
    let mut body = json!({"model": req.model, "messages": messages, "stream": false});
    // OpenAI deprecated `max_tokens` for `max_completion_tokens` (and reasoning models reject
    // the old name); OpenRouter accepts both; Ollama and LM Studio document only `max_tokens`.
    let tokens_field = if *provider == Provider::OpenAi { "max_completion_tokens" } else { "max_tokens" };
    body[tokens_field] = json!(req.cfg.max_output_tokens);
    if let Some(e) = req.cfg.effort {
        body["reasoning_effort"] = json!(e.as_str());
    }
    match mode {
        Mode::Native => {
            body["response_format"] =
                json!({"type": "json_schema", "json_schema": {"name": schema_name(req.name), "strict": true, "schema": req.schema}});
            if *provider == Provider::OpenRouter {
                // Route only to endpoints that honour every parameter, `response_format` included.
                body["provider"] = json!({"require_parameters": true});
            }
        }
        Mode::JsonObject => body["response_format"] = json!({"type": "json_object"}),
        Mode::Plain => {}
    }
    body
}

/// Reads a 2xx Chat Completions response: a refusal (`message.refusal`, or
/// `finish_reason: content_filter`) and truncation (`finish_reason: length`) are errors.
pub(crate) fn parse(text: &str, max_output_tokens: u32) -> Result<Answer, LlmError> {
    let v: Value = serde_json::from_str(text).map_err(|e| LlmError::Protocol(format!("the response is not JSON: {e}")))?;
    // OpenRouter can report an upstream failure inside a 200.
    if let Some(e) = v.get("error").filter(|e| !e.is_null()) {
        let status = e["code"].as_u64().and_then(|c| u16::try_from(c).ok()).unwrap_or(502);
        let message = e["message"].as_str().unwrap_or("upstream error").to_string();
        return Err(LlmError::Http { status, message });
    }
    let choice = v.pointer("/choices/0").ok_or_else(|| LlmError::Protocol("the response has no choices".into()))?;
    let msg = &choice["message"];
    if let Some(r) = msg["refusal"].as_str().filter(|r| !r.trim().is_empty()) {
        return Err(LlmError::Refusal { category: None, explanation: Some(r.to_string()) });
    }
    match choice["finish_reason"].as_str() {
        Some("length") => return Err(LlmError::Truncated { max_output_tokens }),
        Some("content_filter") => return Err(LlmError::Refusal { category: Some("content_filter".into()), explanation: None }),
        _ => {}
    }
    let text = match &msg["content"] {
        Value::String(s) => s.clone(),
        // Some servers return content parts.
        Value::Array(parts) => parts.iter().filter_map(|p| p["text"].as_str()).collect(),
        _ => String::new(),
    };
    let u = &v["usage"];
    Ok(Answer {
        echo: Value::String(text.clone()),
        text,
        model: v["model"].as_str().unwrap_or_default().to_string(),
        usage: Usage {
            input_tokens: u["prompt_tokens"].as_u64().unwrap_or(0),
            output_tokens: u["completion_tokens"].as_u64().unwrap_or(0),
            cost: u["cost"].as_f64(),
        },
    })
}
