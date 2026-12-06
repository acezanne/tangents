//! tangents-llm: narrow, schema-in / schema-out tasks run against a model provider the user
//! configures (Anthropic, OpenAI, OpenRouter, or a local OpenAI-compatible server).
//!
//! One task is one structured call: the task's instructions go in as the system text, its input
//! as a JSON user message, and the answer must be a JSON value matching the task's schema. Every
//! answer is checked: parsed, matched against the schema, deserialized into the task's output
//! type and passed to the task's own [`Task::validate`]. A rejected answer gets one repair
//! attempt (the reason is sent back), then the call fails with [`LlmError::InvalidOutput`].
//!
//! There is no chat state, no tool loop and no async runtime: [`run`] blocks, so call it from a
//! worker thread. Plain data in and out; nothing here knows about the engine or the UI.
//!
//! ```no_run
//! use tangents_llm::{LlmConfig, Provider, key_from_env, run};
//! use tangents_llm::tasks::macro_map::{MacroMapTask, MacroMapInput};
//! # fn demo(input: MacroMapInput) -> Result<(), tangents_llm::LlmError> {
//! let cfg = LlmConfig::new(Provider::Anthropic);
//! let key = key_from_env(&cfg.provider);
//! let map = run(&cfg, key.as_ref(), &MacroMapTask::new(input))?;
//! # let _ = map; Ok(()) }
//! ```
#![deny(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::unimplemented, clippy::todo, clippy::unreachable)]

mod anthropic;
mod config;
mod error;
mod http;
mod openai;
pub mod schema;
pub mod tasks;

pub use config::{ANTHROPIC_DEFAULT_MODEL, Effort, LM_STUDIO_URL, LlmConfig, OLLAMA_URL, OPENROUTER_DEFAULT_MODEL, Provider, Secret, key_from_env};
pub use error::LlmError;

use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::Value;

/// One narrow job for a model.
pub trait Task {
    type Input: Serialize;
    type Output: DeserializeOwned;

    /// A short identifier (`[A-Za-z0-9_-]`, at most 64 characters), sent as the schema's name.
    fn name(&self) -> &str;
    /// The system text: what the job is and what makes a good answer.
    fn instructions(&self) -> String;
    /// Sent to the model as the user message, serialized to JSON.
    fn input(&self) -> &Self::Input;
    /// The answer's JSON Schema. Keep to the subset every provider enforces (see
    /// [`schema::check_portable`]); put numeric bounds in [`Task::validate`] instead.
    fn schema(&self) -> Value;
    /// Checks that the schema cannot express (ids from the input, ranges, uniqueness). The
    /// message is sent back to the model for the repair attempt, so write it for the model.
    fn validate(&self, _output: &Self::Output) -> Result<(), String> {
        Ok(())
    }
}

/// Tokens the provider reported, summed over every request of one run.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Usage {
    pub input_tokens: u64,
    pub output_tokens: u64,
    /// In US dollars, when the provider reports it (OpenRouter does).
    pub cost: Option<f64>,
}

impl Usage {
    fn add(&mut self, other: &Usage) {
        self.input_tokens += other.input_tokens;
        self.output_tokens += other.output_tokens;
        self.cost = match (self.cost, other.cost) {
            (Some(a), Some(b)) => Some(a + b),
            (a, b) => a.or(b),
        };
    }
}

/// A validated answer and how it was obtained.
#[derive(Clone, Debug)]
pub struct Completed<O> {
    pub output: O,
    /// The model that produced the accepted answer, as the provider reports it (after an
    /// Anthropic refusal fallback, the fallback model).
    pub model: String,
    pub usage: Usage,
    /// HTTP requests sent, including any repair attempt and response-format fallbacks.
    pub requests: u32,
    /// Whether the first answer was rejected and the repair attempt was accepted.
    pub repaired: bool,
}

/// Runs `task` and returns its validated output. Blocks; see [`run_detailed`].
pub fn run<T: Task>(cfg: &LlmConfig, key: Option<&Secret>, task: &T) -> Result<T::Output, LlmError> {
    run_detailed(cfg, key, task).map(|c| c.output)
}

/// Runs `task`: one request, and at most one repair request when the answer is rejected.
pub fn run_detailed<T: Task>(cfg: &LlmConfig, key: Option<&Secret>, task: &T) -> Result<Completed<T::Output>, LlmError> {
    let provider = cfg.provider.label();
    let model = cfg.resolved_model().ok_or(LlmError::MissingModel { provider })?;
    let key = key.filter(|k| !k.expose().trim().is_empty());
    if cfg.provider.needs_key() && key.is_none() {
        return Err(LlmError::MissingKey { provider, env_var: cfg.provider.key_env_var().unwrap_or("") });
    }
    let schema = task.schema();
    let input = serde_json::to_string_pretty(task.input()).map_err(|e| LlmError::BadTask(format!("input: {e}")))?;
    let system = task.instructions();
    let mut turns = vec![Turn { role: Role::User, content: Value::String(input) }];
    let mut backend = match cfg.provider {
        config::Provider::Anthropic => Backend::Anthropic,
        _ => Backend::Compat(openai::Compat::new()),
    };
    let mut usage = Usage::default();
    let mut requests = 0;
    for attempt in 0..2 {
        let req = Request { cfg, model, key, system: &system, turns: &turns, schema: &schema, name: task.name() };
        let answer = match &mut backend {
            Backend::Anthropic => {
                requests += 1;
                anthropic::call(&req)
            }
            Backend::Compat(c) => c.call(&req, &mut requests),
        }?;
        usage.add(&answer.usage);
        match accept(task, &schema, &answer.text) {
            Ok(output) => return Ok(Completed { output, model: answer.model, usage, requests, repaired: attempt > 0 }),
            Err(reason) if attempt == 0 => {
                turns.push(Turn { role: Role::Assistant, content: answer.echo });
                turns.push(Turn { role: Role::User, content: Value::String(repair_message(&reason)) });
            }
            Err(reason) => return Err(LlmError::InvalidOutput { reason }),
        }
    }
    Err(LlmError::InvalidOutput { reason: "no answer".into() })
}

fn repair_message(reason: &str) -> String {
    format!(
        "Your answer was rejected: {reason}\n\nReply again with the complete, corrected JSON object only. The same input, schema and rules apply."
    )
}

/// Parses, schema-checks, deserializes and task-validates one answer.
fn accept<T: Task>(task: &T, schema: &Value, text: &str) -> Result<T::Output, String> {
    let value = extract_json(text)?;
    schema::validate(schema, &value).map_err(|e| format!("it does not match the schema: {e}"))?;
    let output: T::Output = serde_json::from_value(value).map_err(|e| format!("it does not match the expected structure: {e}"))?;
    task.validate(&output)?;
    Ok(output)
}

/// The JSON value in a model's text. Tolerates a Markdown code fence or prose around one
/// object, which local models without enforced schemas sometimes add.
fn extract_json(text: &str) -> Result<Value, String> {
    let t = text.trim();
    if t.is_empty() {
        return Err("the answer was empty; a JSON object was expected".into());
    }
    let first_err = match serde_json::from_str(t) {
        Ok(v) => return Ok(v),
        Err(e) => e,
    };
    if let (Some(a), Some(b)) = (t.find('{'), t.rfind('}'))
        && a < b
        && let Some(inner) = t.get(a..=b)
        && let Ok(v) = serde_json::from_str(inner)
    {
        return Ok(v);
    }
    Err(format!("it is not valid JSON ({first_err})"))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Role {
    User,
    Assistant,
}

/// One message. User content is a string; assistant content is what the provider returned, to
/// be echoed back unchanged (Anthropic's content blocks, thinking included; a string otherwise).
pub(crate) struct Turn {
    pub role: Role,
    pub content: Value,
}

pub(crate) struct Request<'a> {
    pub cfg: &'a LlmConfig,
    pub model: &'a str,
    pub key: Option<&'a Secret>,
    pub system: &'a str,
    pub turns: &'a [Turn],
    pub schema: &'a Value,
    pub name: &'a str,
}

/// One accepted HTTP exchange.
pub(crate) struct Answer {
    /// The model's text (the JSON, if all went well).
    pub text: String,
    /// The assistant message content to send back for a repair.
    pub echo: Value,
    pub model: String,
    pub usage: Usage,
}

enum Backend {
    Anthropic,
    Compat(openai::Compat),
}

#[cfg(test)]
mod tests;
