//! One blocking JSON POST, and reading a provider's error body.

use crate::config::Secret;
use crate::error::LlmError;
use serde_json::Value;
use std::time::Duration;

/// Longest provider error text kept in an [`LlmError::Http`].
const MAX_MESSAGE: usize = 600;

pub(crate) struct Reply {
    pub status: u16,
    pub body: String,
}

/// POSTs `body` as JSON. Any status comes back as a [`Reply`]; only transport failures are errors.
pub(crate) fn post_json(url: &str, headers: &[(&str, String)], body: &Value, timeout: Duration, key: Option<&Secret>) -> Result<Reply, LlmError> {
    let redact = |s: String| key.map_or_else(|| s.clone(), |k| k.redact(&s));
    let tls = ureq::tls::TlsConfig::builder().root_certs(ureq::tls::RootCerts::PlatformVerifier).build();
    let agent: ureq::Agent = ureq::Agent::config_builder().timeout_global(Some(timeout)).http_status_as_error(false).tls_config(tls).build().into();
    let mut req = agent.post(url).header("content-type", "application/json");
    for (name, value) in headers {
        req = req.header(*name, value.as_str());
    }
    let text = serde_json::to_string(body).map_err(|e| LlmError::BadTask(e.to_string()))?;
    let resp = req.send(text).map_err(|e| transport(e, &redact))?;
    let status = resp.status().as_u16();
    let body = resp.into_body().read_to_string().map_err(|e| transport(e, &redact))?;
    Ok(Reply { status, body })
}

fn transport(e: ureq::Error, redact: &dyn Fn(String) -> String) -> LlmError {
    match e {
        ureq::Error::Timeout(_) => LlmError::Timeout,
        ureq::Error::Io(io) if io.kind() == std::io::ErrorKind::TimedOut => LlmError::Timeout,
        other => LlmError::Network(redact(other.to_string())),
    }
}

/// The error status as an [`LlmError::Http`], with the provider's message: `error.message`
/// (Anthropic, OpenAI, OpenRouter, most local servers), plus OpenRouter's `error.metadata.raw`
/// (the upstream provider's text) when present; else the start of the raw body.
pub(crate) fn http_error(reply: &Reply, key: Option<&Secret>) -> LlmError {
    let v: Option<Value> = serde_json::from_str(&reply.body).ok();
    let err = v.as_ref().map(|v| v.get("error").unwrap_or(v));
    let mut message = match err {
        Some(Value::String(s)) => s.clone(),
        Some(e) => e.get("message").and_then(Value::as_str).map(str::to_string).unwrap_or_else(|| reply.body.trim().to_string()),
        None => reply.body.trim().to_string(),
    };
    if let Some(raw) = err.and_then(|e| e.pointer("/metadata/raw")) {
        let raw = raw.as_str().map_or_else(|| raw.to_string(), str::to_string);
        if !raw.is_empty() && !message.contains(&raw) {
            message = format!("{message} ({raw})");
        }
    }
    if message.is_empty() {
        message = "(no message)".into();
    }
    let message = key.map_or(message.clone(), |k| k.redact(&message));
    LlmError::Http { status: reply.status, message: clip(&message, MAX_MESSAGE) }
}

pub(crate) fn clip(s: &str, max: usize) -> String {
    if s.len() <= max {
        return s.to_string();
    }
    let mut end = max;
    while !s.is_char_boundary(end) {
        end -= 1;
    }
    format!("{}…", &s[..end])
}
