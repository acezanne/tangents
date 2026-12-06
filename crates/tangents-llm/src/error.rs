//! Why a call produced no result. No variant ever carries an API key: provider messages are
//! redacted before they are stored.

use std::fmt;

#[derive(Clone, Debug, PartialEq)]
pub enum LlmError {
    /// The provider needs a key and none was given; `env_var` is where [`crate::key_from_env`]
    /// looks for it.
    MissingKey { provider: &'static str, env_var: &'static str },
    /// The provider has no default model and none was configured.
    MissingModel { provider: &'static str },
    /// The task itself is unusable (its input would not serialize, say).
    BadTask(String),
    /// No response within the configured timeout.
    Timeout,
    /// Could not reach the server, or the connection broke.
    Network(String),
    /// The server answered with an error status. `message` is the provider's own text.
    Http { status: u16, message: String },
    /// The model declined. `category` is Anthropic's `stop_details.category` when there is one.
    Refusal { category: Option<String>, explanation: Option<String> },
    /// The answer hit the output-token limit before it was complete.
    Truncated { max_output_tokens: u32 },
    /// The answer was not usable, also after the one repair attempt.
    InvalidOutput { reason: String },
    /// The response did not have the shape the provider documents.
    Protocol(String),
}

impl LlmError {
    /// A 401 or 403: the key is wrong, revoked or lacks access.
    pub fn is_auth(&self) -> bool {
        matches!(self, LlmError::Http { status: 401 | 403, .. })
    }
}

impl fmt::Display for LlmError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            LlmError::MissingKey { provider, env_var } => write!(f, "no API key for {provider} (set {env_var})"),
            LlmError::MissingModel { provider } => write!(f, "no model configured for {provider}: name one"),
            LlmError::BadTask(m) => write!(f, "task error: {m}"),
            LlmError::Timeout => write!(f, "the request timed out"),
            LlmError::Network(m) => write!(f, "network error: {m}"),
            LlmError::Http { status: status @ (401 | 403), message } => write!(f, "authentication failed (HTTP {status}): {message}"),
            LlmError::Http { status: 429, message } => write!(f, "rate limited (HTTP 429): {message}"),
            LlmError::Http { status, message } => write!(f, "HTTP {status}: {message}"),
            LlmError::Refusal { category, explanation } => {
                write!(f, "the model declined")?;
                if let Some(c) = category {
                    write!(f, " ({c})")?;
                }
                if let Some(e) = explanation {
                    write!(f, ": {e}")?;
                }
                Ok(())
            }
            LlmError::Truncated { max_output_tokens } => write!(f, "the answer was cut off at the {max_output_tokens}-token output limit"),
            LlmError::InvalidOutput { reason } => write!(f, "the model's answer was invalid after one repair attempt: {reason}"),
            LlmError::Protocol(m) => write!(f, "unexpected response: {m}"),
        }
    }
}

impl std::error::Error for LlmError {}
