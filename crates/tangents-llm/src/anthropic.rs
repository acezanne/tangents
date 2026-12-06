//! The Anthropic Messages API over raw HTTP (there is no official Rust SDK).
//!
//! `POST {base}/messages`, non-streaming, structured output through
//! `output_config.format = {type: "json_schema", schema}` and depth through
//! `output_config.effort`. No `thinking` field (thinking is always on for current models and
//! explicit settings are rejected on some), no sampling parameters (rejected under API version
//! 2026-10-21), no prefill, no forced tool. Refusals are opted into server-side fallback
//! (`fallbacks: "default"` + beta `server-side-fallback-2026-07-01`) when configured.

use crate::error::LlmError;
use crate::http::{http_error, post_json};
use crate::{Answer, Request, Role, Usage};
use serde_json::{Value, json};

pub(crate) const API_VERSION: &str = "2026-10-21";
pub(crate) const FALLBACK_BETA: &str = "server-side-fallback-2026-07-01";

pub(crate) fn call(req: &Request<'_>) -> Result<Answer, LlmError> {
    let url = format!("{}/messages", req.cfg.base_url());
    let reply = post_json(&url, &headers(req), &body(req), req.cfg.timeout(), req.key)?;
    if !(200..300).contains(&reply.status) {
        return Err(http_error(&reply, req.key));
    }
    parse(&reply.body, req.cfg.max_output_tokens)
}

pub(crate) fn headers(req: &Request<'_>) -> Vec<(&'static str, String)> {
    let mut h = vec![("anthropic-version", API_VERSION.to_string())];
    if let Some(k) = req.key {
        h.push(("x-api-key", k.expose().to_string()));
    }
    if req.cfg.refusal_fallback {
        h.push(("anthropic-beta", FALLBACK_BETA.to_string()));
    }
    h
}

pub(crate) fn body(req: &Request<'_>) -> Value {
    let messages: Vec<Value> =
        req.turns.iter().map(|t| json!({"role": if t.role == Role::User { "user" } else { "assistant" }, "content": t.content})).collect();
    let mut output_config = json!({"format": {"type": "json_schema", "schema": req.schema}});
    if let Some(e) = req.cfg.effort {
        output_config["effort"] = json!(e.as_str());
    }
    let mut body = json!({
        "model": req.model,
        "max_tokens": req.cfg.max_output_tokens,
        "system": req.system,
        "messages": messages,
        "output_config": output_config,
    });
    if req.cfg.refusal_fallback {
        body["fallbacks"] = json!("default");
    }
    body
}

/// Reads a 2xx Messages response. `stop_reason` is checked before `content`: `refusal` and
/// `max_tokens` are errors, whatever text came with them.
pub(crate) fn parse(text: &str, max_output_tokens: u32) -> Result<Answer, LlmError> {
    let v: Value = serde_json::from_str(text).map_err(|e| LlmError::Protocol(format!("the response is not JSON: {e}")))?;
    match v["stop_reason"].as_str() {
        Some("refusal") => {
            let d = &v["stop_details"];
            return Err(LlmError::Refusal {
                category: d["category"].as_str().map(str::to_string),
                explanation: d["explanation"].as_str().map(str::to_string),
            });
        }
        Some("max_tokens" | "model_context_window_exceeded") => return Err(LlmError::Truncated { max_output_tokens }),
        _ => {}
    }
    let content = v.get("content").and_then(Value::as_array).ok_or_else(|| LlmError::Protocol("the response has no `content`".into()))?;
    // Text blocks carry the answer; thinking and fallback blocks are skipped (but echoed).
    let text: String = content.iter().filter(|b| b["type"] == "text").filter_map(|b| b["text"].as_str()).collect();
    Ok(Answer { text, echo: Value::Array(content.clone()), model: v["model"].as_str().unwrap_or_default().to_string(), usage: usage(&v["usage"]) })
}

/// Top-level `usage` counts only the attempt that answered; after a refusal fallback,
/// `usage.iterations` lists every attempt, and each is billed, so those are summed instead.
fn usage(u: &Value) -> Usage {
    let tokens = |x: &Value| (x["input_tokens"].as_u64().unwrap_or(0), x["output_tokens"].as_u64().unwrap_or(0));
    let (input_tokens, output_tokens) = match u.get("iterations").and_then(Value::as_array) {
        Some(its) if !its.is_empty() => its.iter().map(tokens).fold((0, 0), |(a, b), (c, d)| (a + c, b + d)),
        _ => tokens(u),
    };
    Usage { input_tokens, output_tokens, cost: None }
}
