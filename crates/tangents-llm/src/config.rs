//! Which provider and model to call, and how. Everything here except [`Secret`] is serde, so an
//! app can store it; API keys are never part of it.

use serde::{Deserialize, Serialize};
use std::fmt;
use std::time::Duration;

/// LM Studio's server (`lms server start`).
pub const LM_STUDIO_URL: &str = "http://localhost:1234/v1";
/// Ollama's OpenAI-compatible endpoint.
pub const OLLAMA_URL: &str = "http://localhost:11434/v1";
/// The model used for Anthropic when none is named.
pub const ANTHROPIC_DEFAULT_MODEL: &str = "claude-haiku-5-5";
/// The model used for OpenRouter when none is named: the same one, under OpenRouter's id.
pub const OPENROUTER_DEFAULT_MODEL: &str = "anthropic/claude-haiku-5.5";

pub(crate) const ANTHROPIC_URL: &str = "https://api.anthropic.com/v1";
pub(crate) const OPENAI_URL: &str = "https://api.openai.com/v1";
pub(crate) const OPENROUTER_URL: &str = "https://openrouter.ai/api/v1";

/// Where requests go.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind")]
pub enum Provider {
    /// The Anthropic Messages API (native, not an OpenAI-compatible shim).
    #[serde(rename = "anthropic")]
    Anthropic,
    #[serde(rename = "openai")]
    OpenAi,
    #[serde(rename = "openrouter")]
    OpenRouter,
    /// Any OpenAI-compatible server: LM Studio ([`LM_STUDIO_URL`]), Ollama ([`OLLAMA_URL`]),
    /// llama.cpp's `llama-server`, … `base_url` ends before `/chat/completions`.
    #[serde(rename = "local")]
    Local { base_url: String },
}

impl Provider {
    /// `anthropic`, `openai`, `openrouter` or `local` (case-insensitive). `local` takes
    /// `base_url`, defaulting to LM Studio's.
    pub fn parse(name: &str, base_url: Option<&str>) -> Option<Provider> {
        match name.trim().to_ascii_lowercase().as_str() {
            "anthropic" => Some(Provider::Anthropic),
            "openai" => Some(Provider::OpenAi),
            "openrouter" => Some(Provider::OpenRouter),
            "local" => Some(Provider::Local { base_url: base_url.filter(|u| !u.trim().is_empty()).unwrap_or(LM_STUDIO_URL).trim().to_string() }),
            _ => None,
        }
    }

    /// The conventional environment variable holding this provider's key (`None` for local).
    pub fn key_env_var(&self) -> Option<&'static str> {
        match self {
            Provider::Anthropic => Some("ANTHROPIC_API_KEY"),
            Provider::OpenAi => Some("OPENAI_API_KEY"),
            Provider::OpenRouter => Some("OPENROUTER_API_KEY"),
            Provider::Local { .. } => None,
        }
    }

    /// Whether a request cannot go out without a key.
    pub fn needs_key(&self) -> bool {
        !matches!(self, Provider::Local { .. })
    }

    pub fn label(&self) -> &'static str {
        match self {
            Provider::Anthropic => "anthropic",
            Provider::OpenAi => "openai",
            Provider::OpenRouter => "openrouter",
            Provider::Local { .. } => "local",
        }
    }

    fn base_url(&self) -> &str {
        match self {
            Provider::Anthropic => ANTHROPIC_URL,
            Provider::OpenAi => OPENAI_URL,
            Provider::OpenRouter => OPENROUTER_URL,
            Provider::Local { base_url } => base_url,
        }
    }
}

/// How hard the model thinks. Anthropic: `output_config.effort`; OpenAI-compatible:
/// `reasoning_effort` (sent only when set, since non-reasoning models reject it).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Effort {
    Low,
    Medium,
    High,
    #[serde(rename = "xhigh")]
    XHigh,
    Max,
}

impl Effort {
    pub fn as_str(self) -> &'static str {
        match self {
            Effort::Low => "low",
            Effort::Medium => "medium",
            Effort::High => "high",
            Effort::XHigh => "xhigh",
            Effort::Max => "max",
        }
    }
}

/// The non-secret part of a model setup.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct LlmConfig {
    pub provider: Provider,
    /// The model id. Required except for Anthropic, which falls back to
    /// [`ANTHROPIC_DEFAULT_MODEL`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub effort: Option<Effort>,
    /// Upper bound on generated tokens (thinking included).
    pub max_output_tokens: u32,
    /// Whole-request timeout, in seconds.
    pub timeout_secs: u64,
    /// Anthropic only: let the API retry a refused request on the model Anthropic recommends
    /// for the refusal category (`fallbacks: "default"`, beta `server-side-fallback-2026-07-01`).
    #[serde(default)]
    pub refusal_fallback: bool,
    /// Replaces the provider's base URL (a proxy, or a test server). Not needed for `Local`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub base_url_override: Option<String>,
}

impl LlmConfig {
    /// The defaults for a provider: Anthropic gets effort `medium`; the others get no effort
    /// (the model's own default). 16 000 output tokens, 10 minutes. Refusal fallbacks are off:
    /// the default model (Claude Haiku 5.5) has no server-side fallback. Turn them on together
    /// with a model that supports them (Claude Opus 5.5, Claude Sonnet 5.5, Claude Fable).
    pub fn new(provider: Provider) -> LlmConfig {
        let anthropic = provider == Provider::Anthropic;
        LlmConfig {
            provider,
            model: None,
            effort: anthropic.then_some(Effort::Medium),
            max_output_tokens: 16_000,
            timeout_secs: 600,
            refusal_fallback: false,
            base_url_override: None,
        }
    }

    pub fn with_model(mut self, model: impl Into<String>) -> LlmConfig {
        self.model = Some(model.into());
        self
    }

    /// The model to call: the configured one, else the provider's default (Anthropic and
    /// OpenRouter have one), else `None`.
    pub fn resolved_model(&self) -> Option<&str> {
        match self.model.as_deref().map(str::trim).filter(|m| !m.is_empty()) {
            Some(m) => Some(m),
            None if self.provider == Provider::Anthropic => Some(ANTHROPIC_DEFAULT_MODEL),
            None if self.provider == Provider::OpenRouter => Some(OPENROUTER_DEFAULT_MODEL),
            None => None,
        }
    }

    pub(crate) fn base_url(&self) -> &str {
        self.base_url_override.as_deref().unwrap_or_else(|| self.provider.base_url()).trim_end_matches('/')
    }

    pub(crate) fn timeout(&self) -> Duration {
        Duration::from_secs(self.timeout_secs.max(1))
    }
}

/// An API key. Prints as `***`; only the request code reads it.
#[derive(Clone)]
pub struct Secret(String);

impl Secret {
    pub fn new(key: impl Into<String>) -> Secret {
        Secret(key.into())
    }

    pub(crate) fn expose(&self) -> &str {
        &self.0
    }

    /// Replaces every occurrence of the key in `text` with `***`.
    pub(crate) fn redact(&self, text: &str) -> String {
        let k = self.0.trim();
        if k.len() < 4 { text.to_string() } else { text.replace(k, "***") }
    }
}

impl fmt::Debug for Secret {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("***")
    }
}

impl fmt::Display for Secret {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("***")
    }
}

/// The provider's key from its conventional environment variable (`ANTHROPIC_API_KEY`,
/// `OPENAI_API_KEY`, `OPENROUTER_API_KEY`); `None` when unset or blank, and always for local.
pub fn key_from_env(provider: &Provider) -> Option<Secret> {
    let var = provider.key_env_var()?;
    std::env::var(var).ok().map(|k| k.trim().to_string()).filter(|k| !k.is_empty()).map(Secret)
}
