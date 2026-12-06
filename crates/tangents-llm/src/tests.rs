//! Request shapes and response handling for every backend, against an in-process HTTP server
//! that records each request and answers with canned responses. No network, no real keys.

use super::*;
use crate::tasks::macro_map::{MacroMapInput, MacroMapTask, ParamSpec};
use serde::Deserialize;
use serde_json::json;
use std::io::{Read, Write};
use std::net::TcpListener;
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// A fake key; tests assert it never shows up in errors or debug output.
const KEY: &str = "sk-test-DO-NOT-LEAK-0123456789";

#[derive(Debug)]
struct Recorded {
    path: String,
    headers: Vec<(String, String)>,
    body: Value,
}

impl Recorded {
    fn header(&self, name: &str) -> Option<&str> {
        self.headers.iter().find(|(n, _)| n == name).map(|(_, v)| v.as_str())
    }
}

/// Serves `responses` in order, one connection each, then stops accepting.
struct Mock {
    url: String,
    log: Arc<Mutex<Vec<Recorded>>>,
}

impl Mock {
    fn new(responses: Vec<(u16, String)>) -> Mock {
        Mock::with_delay(responses, Duration::ZERO)
    }

    fn with_delay(responses: Vec<(u16, String)>, delay: Duration) -> Mock {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let log = Arc::new(Mutex::new(Vec::new()));
        let sink = Arc::clone(&log);
        std::thread::spawn(move || {
            for (status, body) in responses {
                let Ok((mut stream, _)) = listener.accept() else { return };
                let Some(rec) = read_request(&mut stream) else { return };
                sink.lock().unwrap().push(rec);
                std::thread::sleep(delay);
                let head =
                    format!("HTTP/1.1 {status} X\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n", body.len());
                let _ = stream.write_all(head.as_bytes());
                let _ = stream.write_all(body.as_bytes());
            }
        });
        Mock { url, log }
    }

    fn requests(&self) -> std::sync::MutexGuard<'_, Vec<Recorded>> {
        self.log.lock().unwrap()
    }
}

fn read_request(stream: &mut std::net::TcpStream) -> Option<Recorded> {
    stream.set_read_timeout(Some(Duration::from_secs(5))).ok()?;
    let mut buf = Vec::new();
    let mut chunk = [0u8; 4096];
    let header_end = loop {
        let n = stream.read(&mut chunk).ok()?;
        if n == 0 {
            return None;
        }
        buf.extend_from_slice(&chunk[..n]);
        if let Some(i) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
            break i + 4;
        }
    };
    let head = String::from_utf8_lossy(&buf[..header_end]).to_string();
    let mut lines = head.lines();
    let path = lines.next()?.split_whitespace().nth(1)?.to_string();
    let headers: Vec<(String, String)> =
        lines.filter_map(|l| l.split_once(':')).map(|(n, v)| (n.trim().to_ascii_lowercase(), v.trim().to_string())).collect();
    let len: usize = headers.iter().find(|(n, _)| n == "content-length").and_then(|(_, v)| v.parse().ok()).unwrap_or(0);
    while buf.len() < header_end + len {
        let n = stream.read(&mut chunk).ok()?;
        if n == 0 {
            break;
        }
        buf.extend_from_slice(&chunk[..n]);
    }
    let body = serde_json::from_slice(&buf[header_end..]).unwrap_or(Value::Null);
    Some(Recorded { path, headers, body })
}

// A minimal task: a number at most 10.

struct Small {
    input: Value,
}

#[derive(Debug, Deserialize, PartialEq)]
struct SmallOut {
    answer: i64,
}

impl Task for Small {
    type Input = Value;
    type Output = SmallOut;
    fn name(&self) -> &str {
        "small task"
    }
    fn instructions(&self) -> String {
        "Answer with a number at most 10.".into()
    }
    fn input(&self) -> &Value {
        &self.input
    }
    fn schema(&self) -> Value {
        json!({"type": "object", "properties": {"answer": {"type": "integer"}}, "required": ["answer"], "additionalProperties": false})
    }
    fn validate(&self, o: &SmallOut) -> Result<(), String> {
        if o.answer <= 10 { Ok(()) } else { Err(format!("answer {} is above 10", o.answer)) }
    }
}

fn small() -> Small {
    Small { input: json!({"question": "pick"}) }
}

fn key() -> Secret {
    Secret::new(KEY)
}

fn cfg(provider: Provider, mock: &Mock) -> LlmConfig {
    let provider = match provider {
        Provider::Local { .. } => Provider::Local { base_url: format!("{}/v1", mock.url) },
        p => p,
    };
    let mut c = LlmConfig::new(provider);
    if c.provider != Provider::Anthropic {
        c.model = Some("test-model".into());
    }
    if !matches!(c.provider, Provider::Local { .. }) {
        c.base_url_override = Some(format!("{}/v1", mock.url));
    }
    c
}

/// Asserts the key appears nowhere in an error's Display or Debug.
fn no_key<T: std::fmt::Debug>(r: &Result<T, LlmError>) {
    if let Err(e) = r {
        assert!(!e.to_string().contains(KEY), "key in Display: {e}");
        assert!(!format!("{e:?}").contains(KEY), "key in Debug");
    }
}

// Anthropic canned responses.

fn anthropic_text(text: &str) -> String {
    json!({
        "id": "msg_1", "type": "message", "role": "assistant", "model": "claude-opus-5-5",
        "content": [{"type": "thinking", "thinking": "", "signature": "sig"}, {"type": "text", "text": text}],
        "stop_reason": "end_turn", "stop_details": null,
        "usage": {"input_tokens": 100, "output_tokens": 20}
    })
    .to_string()
}

fn anthropic_error(kind: &str, message: &str) -> String {
    json!({"type": "error", "error": {"type": kind, "message": message}}).to_string()
}

#[test]
fn anthropic_request_shape() {
    let mock = Mock::new(vec![(200, anthropic_text(r#"{"answer": 7}"#))]);
    let mut c = cfg(Provider::Anthropic, &mock);
    c.model = Some("claude-opus-5-5".into());
    c.refusal_fallback = true;
    let done = run_detailed(&c, Some(&key()), &small()).unwrap();
    assert_eq!(done.output, SmallOut { answer: 7 });
    assert_eq!(done.model, "claude-opus-5-5");
    assert_eq!((done.requests, done.repaired), (1, false));
    assert_eq!(done.usage.input_tokens, 100);

    let reqs = mock.requests();
    let r = &reqs[0];
    assert_eq!(r.path, "/v1/messages");
    assert_eq!(r.header("x-api-key"), Some(KEY));
    assert_eq!(r.header("anthropic-version"), Some("2026-10-21"));
    assert_eq!(r.header("anthropic-beta"), Some("server-side-fallback-2026-07-01"));
    assert_eq!(r.header("content-type"), Some("application/json"));
    assert_eq!(r.header("authorization"), None);
    let b = &r.body;
    assert_eq!(b["model"], "claude-opus-5-5");
    assert_eq!(b["max_tokens"], 16000);
    assert_eq!(b["system"], "Answer with a number at most 10.");
    assert_eq!(b["fallbacks"], "default");
    assert_eq!(b["output_config"]["effort"], "medium");
    assert_eq!(b["output_config"]["format"]["type"], "json_schema");
    assert_eq!(b["output_config"]["format"]["schema"], small().schema());
    assert_eq!(b["messages"].as_array().unwrap().len(), 1);
    assert_eq!(b["messages"][0]["role"], "user");
    let sent: Value = serde_json::from_str(b["messages"][0]["content"].as_str().unwrap()).unwrap();
    assert_eq!(sent, json!({"question": "pick"}));
    for forbidden in ["thinking", "temperature", "top_p", "top_k", "tool_choice", "tools", "output_format", "stream"] {
        assert!(b.get(forbidden).is_none(), "{forbidden} must not be sent");
    }
    assert!(!b.to_string().contains(KEY));
}

#[test]
fn anthropic_without_fallback_or_effort() {
    let mock = Mock::new(vec![(200, anthropic_text(r#"{"answer": 1}"#))]);
    let mut c = cfg(Provider::Anthropic, &mock);
    assert!(!c.refusal_fallback, "off by default: the default model has no server-side fallback");
    c.effort = None;
    c.model = Some("claude-sonnet-5-5".into());
    run(&c, Some(&key()), &small()).unwrap();
    let reqs = mock.requests();
    assert_eq!(reqs[0].header("anthropic-beta"), None);
    assert!(reqs[0].body.get("fallbacks").is_none());
    assert!(reqs[0].body["output_config"].get("effort").is_none());
    assert_eq!(reqs[0].body["model"], "claude-sonnet-5-5");
}

#[test]
fn anthropic_refusal() {
    let body = json!({
        "id": "m", "type": "message", "role": "assistant", "model": "claude-opus-5-5", "content": [],
        "stop_reason": "refusal",
        "stop_details": {"type": "refusal", "category": "cyber", "explanation": "declined"},
        "usage": {"input_tokens": 5, "output_tokens": 0}
    });
    let mock = Mock::new(vec![(200, body.to_string())]);
    let r = run(&cfg(Provider::Anthropic, &mock), Some(&key()), &small());
    assert_eq!(r, Err(LlmError::Refusal { category: Some("cyber".into()), explanation: Some("declined".into()) }));
    assert_eq!(mock.requests().len(), 1, "a refusal is not repaired");
}

#[test]
fn anthropic_truncated() {
    let body = json!({
        "id": "m", "type": "message", "role": "assistant", "model": "claude-opus-5-5",
        "content": [{"type": "text", "text": "{\"answ"}], "stop_reason": "max_tokens", "stop_details": null,
        "usage": {"input_tokens": 5, "output_tokens": 16000}
    });
    let mock = Mock::new(vec![(200, body.to_string())]);
    assert_eq!(run(&cfg(Provider::Anthropic, &mock), Some(&key()), &small()), Err(LlmError::Truncated { max_output_tokens: 16000 }));
}

#[test]
fn anthropic_fallback_response_reads_text_and_sums_iterations() {
    let body = json!({
        "id": "m", "type": "message", "role": "assistant", "model": "claude-opus-4-8",
        "content": [
            {"type": "fallback", "from": {"model": "claude-opus-5-5"}, "to": {"model": "claude-opus-4-8"}, "trigger": {"type": "refusal", "category": "cyber"}},
            {"type": "text", "text": "{\"answer\": 3}"}
        ],
        "stop_reason": "end_turn", "stop_details": null,
        "usage": {"input_tokens": 40, "output_tokens": 9, "iterations": [
            {"type": "message", "model": "claude-opus-5-5", "input_tokens": 50, "output_tokens": 0},
            {"type": "fallback_message", "model": "claude-opus-4-8", "input_tokens": 40, "output_tokens": 9}
        ]}
    });
    let mock = Mock::new(vec![(200, body.to_string())]);
    let done = run_detailed(&cfg(Provider::Anthropic, &mock), Some(&key()), &small()).unwrap();
    assert_eq!(done.output.answer, 3);
    assert_eq!(done.model, "claude-opus-4-8");
    assert_eq!((done.usage.input_tokens, done.usage.output_tokens), (90, 9));
}

#[test]
fn anthropic_http_errors_map_with_redacted_message() {
    for (status, kind) in [(401u16, "authentication_error"), (429, "rate_limit_error"), (500, "api_error"), (529, "overloaded_error")] {
        // The provider echoing the key back must not leak it.
        let mock = Mock::new(vec![(status, anthropic_error(kind, &format!("bad thing for key {KEY}")))]);
        let r = run(&cfg(Provider::Anthropic, &mock), Some(&key()), &small());
        no_key(&r);
        match r {
            Err(LlmError::Http { status: s, message }) => {
                assert_eq!(s, status);
                assert_eq!(message, "bad thing for key ***");
            }
            other => panic!("{status}: {other:?}"),
        }
    }
    let mock = Mock::new(vec![(401, anthropic_error("authentication_error", "invalid x-api-key"))]);
    let e = run(&cfg(Provider::Anthropic, &mock), Some(&key()), &small()).unwrap_err();
    assert!(e.is_auth());
    assert_eq!(e.to_string(), "authentication failed (HTTP 401): invalid x-api-key");
}

#[test]
fn malformed_json_is_repaired() {
    let mock = Mock::new(vec![(200, anthropic_text("sure! the answer is 4")), (200, anthropic_text(r#"{"answer": 4}"#))]);
    let done = run_detailed(&cfg(Provider::Anthropic, &mock), Some(&key()), &small()).unwrap();
    assert_eq!((done.output.answer, done.requests, done.repaired), (4, 2, true));
    let reqs = mock.requests();
    let msgs = reqs[1].body["messages"].as_array().unwrap();
    assert_eq!(msgs.len(), 3);
    // The assistant turn is echoed as received, thinking block included.
    assert_eq!(msgs[1]["role"], "assistant");
    assert_eq!(msgs[1]["content"][0]["type"], "thinking");
    assert_eq!(msgs[1]["content"][1]["text"], "sure! the answer is 4");
    assert_eq!(msgs[2]["role"], "user");
    assert!(msgs[2]["content"].as_str().unwrap().contains("not valid JSON"));
}

#[test]
fn schema_invalid_then_valid() {
    let mock = Mock::new(vec![(200, anthropic_text(r#"{"answer": "four"}"#)), (200, anthropic_text(r#"{"answer": 4}"#))]);
    let done = run_detailed(&cfg(Provider::Anthropic, &mock), Some(&key()), &small()).unwrap();
    assert!(done.repaired);
    let reqs = mock.requests();
    let repair = reqs[1].body["messages"][2]["content"].as_str().unwrap().to_string();
    assert!(repair.contains("$.answer: expected integer, found string"), "{repair}");
}

#[test]
fn semantic_invalid_twice_fails() {
    let mock = Mock::new(vec![(200, anthropic_text(r#"{"answer": 11}"#)), (200, anthropic_text(r#"{"answer": 12}"#))]);
    let r = run(&cfg(Provider::Anthropic, &mock), Some(&key()), &small());
    assert_eq!(r, Err(LlmError::InvalidOutput { reason: "answer 12 is above 10".into() }));
    assert_eq!(mock.requests().len(), 2, "exactly one repair attempt");
}

#[test]
fn extra_fields_and_fenced_json() {
    let mock = Mock::new(vec![(200, anthropic_text(r#"{"answer": 1, "extra": true}"#)), (200, anthropic_text("```json\n{\"answer\": 2}\n```"))]);
    let done = run_detailed(&cfg(Provider::Anthropic, &mock), Some(&key()), &small()).unwrap();
    assert_eq!(done.output.answer, 2);
    assert!(mock.requests()[1].body["messages"][2]["content"].as_str().unwrap().contains("unexpected field `extra`"));
}

#[test]
fn missing_key_and_model() {
    let c = LlmConfig::new(Provider::Anthropic);
    assert_eq!(run(&c, None, &small()), Err(LlmError::MissingKey { provider: "anthropic", env_var: "ANTHROPIC_API_KEY" }));
    assert_eq!(run(&c, Some(&Secret::new("  ")), &small()), Err(LlmError::MissingKey { provider: "anthropic", env_var: "ANTHROPIC_API_KEY" }));
    for p in [Provider::OpenAi, Provider::Local { base_url: LM_STUDIO_URL.into() }] {
        let label = p.label();
        assert_eq!(run(&LlmConfig::new(p), Some(&key()), &small()), Err(LlmError::MissingModel { provider: label }));
    }
    assert_eq!(LlmConfig::new(Provider::Anthropic).resolved_model(), Some("claude-haiku-5-5"));
    assert_eq!(LlmConfig::new(Provider::OpenRouter).resolved_model(), Some("anthropic/claude-haiku-5.5"));
}

#[test]
fn network_error_and_timeout() {
    // A port nobody listens on.
    let port = TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
    let mut c = LlmConfig::new(Provider::Anthropic);
    c.base_url_override = Some(format!("http://127.0.0.1:{port}/v1"));
    let r = run(&c, Some(&key()), &small());
    no_key(&r);
    assert!(matches!(r, Err(LlmError::Network(_))), "{r:?}");

    let mock = Mock::with_delay(vec![(200, anthropic_text(r#"{"answer": 1}"#))], Duration::from_millis(2500));
    let mut c = cfg(Provider::Anthropic, &mock);
    c.timeout_secs = 1;
    assert_eq!(run(&c, Some(&key()), &small()), Err(LlmError::Timeout));
}

#[test]
fn secrets_and_config_never_print_the_key() {
    let k = key();
    assert_eq!(format!("{k:?}"), "***");
    assert_eq!(format!("{k}"), "***");
    let c = LlmConfig::new(Provider::OpenRouter).with_model("m");
    let json = serde_json::to_string(&c).unwrap();
    assert!(!json.contains(KEY));
    let back: LlmConfig = serde_json::from_str(&json).unwrap();
    assert_eq!(back, c);
    assert_eq!(serde_json::to_value(Provider::Local { base_url: OLLAMA_URL.into() }).unwrap(), json!({"kind": "local", "base_url": OLLAMA_URL}));
    assert_eq!(Provider::parse("OpenRouter", None), Some(Provider::OpenRouter));
    assert_eq!(Provider::parse("local", None), Some(Provider::Local { base_url: LM_STUDIO_URL.into() }));
    assert_eq!(Provider::parse("local", Some(OLLAMA_URL)), Some(Provider::Local { base_url: OLLAMA_URL.into() }));
    assert_eq!(Provider::parse("gemini", None), None);
}

// OpenAI-compatible canned responses.

fn chat(content: &str, finish: &str) -> String {
    json!({
        "id": "c1", "object": "chat.completion", "model": "test-model",
        "choices": [{"index": 0, "message": {"role": "assistant", "content": content, "refusal": null}, "finish_reason": finish}],
        "usage": {"prompt_tokens": 30, "completion_tokens": 8, "total_tokens": 38}
    })
    .to_string()
}

fn openai_error(message: &str) -> String {
    json!({"error": {"message": message, "type": "invalid_request_error", "param": null, "code": null}}).to_string()
}

#[test]
fn openai_request_shape() {
    let mock = Mock::new(vec![(200, chat(r#"{"answer": 5}"#, "stop"))]);
    let mut c = cfg(Provider::OpenAi, &mock);
    c.effort = Some(Effort::Low);
    let done = run_detailed(&c, Some(&key()), &small()).unwrap();
    assert_eq!((done.output.answer, done.usage.input_tokens, done.usage.output_tokens), (5, 30, 8));
    let reqs = mock.requests();
    let r = &reqs[0];
    assert_eq!(r.path, "/v1/chat/completions");
    assert_eq!(r.header("authorization"), Some(format!("Bearer {KEY}").as_str()));
    assert_eq!(r.header("x-api-key"), None);
    let b = &r.body;
    assert_eq!(b["model"], "test-model");
    assert_eq!(b["max_completion_tokens"], 16000);
    assert!(b.get("max_tokens").is_none());
    assert_eq!(b["reasoning_effort"], "low");
    assert_eq!(b["stream"], false);
    assert_eq!(b["messages"][0]["role"], "developer");
    assert_eq!(b["messages"][1]["role"], "user");
    let rf = &b["response_format"];
    assert_eq!(rf["type"], "json_schema");
    assert_eq!(rf["json_schema"]["name"], "small_task");
    assert_eq!(rf["json_schema"]["strict"], true);
    assert_eq!(rf["json_schema"]["schema"], small().schema());
    assert!(b.get("provider").is_none());
    assert!(b.get("temperature").is_none());
}

#[test]
fn openrouter_request_shape_and_cost() {
    let mut resp: Value = serde_json::from_str(&chat(r#"{"answer": 2}"#, "stop")).unwrap();
    resp["usage"]["cost"] = json!(0.0012);
    let mock = Mock::new(vec![(200, resp.to_string())]);
    let done = run_detailed(&cfg(Provider::OpenRouter, &mock), Some(&key()), &small()).unwrap();
    assert_eq!(done.usage.cost, Some(0.0012));
    let reqs = mock.requests();
    let b = &reqs[0].body;
    assert_eq!(reqs[0].header("authorization"), Some(format!("Bearer {KEY}").as_str()));
    assert_eq!(b["max_tokens"], 16000);
    assert!(b.get("max_completion_tokens").is_none());
    assert!(b.get("reasoning_effort").is_none());
    assert_eq!(b["messages"][0]["role"], "system");
    assert_eq!(b["provider"], json!({"require_parameters": true}));
    assert_eq!(b["response_format"]["type"], "json_schema");
}

#[test]
fn local_without_key_sends_no_auth() {
    let mock = Mock::new(vec![(200, chat(r#"{"answer": 9}"#, "stop"))]);
    let c = cfg(Provider::Local { base_url: String::new() }, &mock);
    assert_eq!(run(&c, None, &small()).unwrap().answer, 9);
    let reqs = mock.requests();
    assert_eq!(reqs[0].path, "/v1/chat/completions");
    assert_eq!(reqs[0].header("authorization"), None);
    assert_eq!(reqs[0].body["max_tokens"], 16000);
}

#[test]
fn openai_refusal_truncation_and_filter() {
    let refusal = json!({
        "id": "c", "model": "m",
        "choices": [{"index": 0, "message": {"role": "assistant", "content": null, "refusal": "I can't help with that."}, "finish_reason": "stop"}]
    });
    let mock = Mock::new(vec![(200, refusal.to_string())]);
    assert_eq!(
        run(&cfg(Provider::OpenAi, &mock), Some(&key()), &small()),
        Err(LlmError::Refusal { category: None, explanation: Some("I can't help with that.".into()) })
    );
    let mock = Mock::new(vec![(200, chat(r#"{"ans"#, "length"))]);
    assert_eq!(run(&cfg(Provider::OpenAi, &mock), Some(&key()), &small()), Err(LlmError::Truncated { max_output_tokens: 16000 }));
    let mock = Mock::new(vec![(200, chat("", "content_filter"))]);
    assert!(matches!(run(&cfg(Provider::OpenRouter, &mock), Some(&key()), &small()), Err(LlmError::Refusal { .. })));
}

#[test]
fn openai_http_errors() {
    for status in [401u16, 429, 500] {
        let mock = Mock::new(vec![(status, openai_error(&format!("Incorrect API key provided: {KEY}")))]);
        let r = run(&cfg(Provider::OpenAi, &mock), Some(&key()), &small());
        no_key(&r);
        assert_eq!(r, Err(LlmError::Http { status, message: "Incorrect API key provided: ***".into() }));
        assert_eq!(mock.requests().len(), 1);
    }
    // OpenRouter's upstream detail is kept.
    let body =
        json!({"error": {"code": 400, "message": "Provider returned error", "metadata": {"raw": "model is overloaded", "provider_name": "X"}}});
    let mock = Mock::new(vec![(400, body.to_string())]);
    assert_eq!(
        run(&cfg(Provider::OpenRouter, &mock), Some(&key()), &small()),
        Err(LlmError::Http { status: 400, message: "Provider returned error (model is overloaded)".into() })
    );
    // An error inside a 200.
    let body = json!({"error": {"code": 502, "message": "upstream died"}});
    let mock = Mock::new(vec![(200, body.to_string())]);
    assert_eq!(run(&cfg(Provider::OpenRouter, &mock), Some(&key()), &small()), Err(LlmError::Http { status: 502, message: "upstream died".into() }));
    // A body that is not JSON.
    let mock = Mock::new(vec![(200, "<html>oops</html>".into())]);
    assert!(matches!(run(&cfg(Provider::OpenAi, &mock), Some(&key()), &small()), Err(LlmError::Protocol(_))));
}

#[test]
fn response_format_fallback_to_json_mode() {
    let mock =
        Mock::new(vec![(400, openai_error("'response_format.type' must be 'json_object' or 'text'")), (200, chat(r#"{"answer": 6}"#, "stop"))]);
    let c = cfg(Provider::Local { base_url: String::new() }, &mock);
    let done = run_detailed(&c, None, &small()).unwrap();
    assert_eq!((done.output.answer, done.requests), (6, 2));
    let reqs = mock.requests();
    assert_eq!(reqs[0].body["response_format"]["type"], "json_schema");
    assert_eq!(reqs[1].body["response_format"], json!({"type": "json_object"}));
    let system = reqs[1].body["messages"][0]["content"].as_str().unwrap();
    assert!(system.starts_with("Answer with a number at most 10."));
    assert!(system.contains("JSON Schema") && system.contains("\"additionalProperties\": false"), "{system}");
}

#[test]
fn response_format_fallback_to_plain_and_stays_there_for_repair() {
    let mock = Mock::new(vec![
        (400, openai_error("response_format json_schema is not supported by this model")),
        (400, openai_error("Unsupported response_format type json_object")),
        (200, chat("The answer is {\"answer\": 50}.", "stop")),
        (200, chat(r#"{"answer": 5}"#, "stop")),
    ]);
    let c = cfg(Provider::Local { base_url: String::new() }, &mock);
    let done = run_detailed(&c, None, &small()).unwrap();
    assert_eq!((done.output.answer, done.requests, done.repaired), (5, 4, true));
    let reqs = mock.requests();
    assert!(reqs[2].body.get("response_format").is_none());
    assert!(reqs[3].body.get("response_format").is_none(), "the repair keeps the working mode");
    assert_eq!(reqs[3].body["messages"][2]["role"], "assistant");
    assert_eq!(reqs[3].body["messages"][2]["content"], "The answer is {\"answer\": 50}.");
    assert!(reqs[3].body["messages"][3]["content"].as_str().unwrap().contains("answer 50 is above 10"));
}

#[test]
fn unrelated_400_is_not_a_format_fallback() {
    let mock = Mock::new(vec![(400, openai_error("The model `nope` does not exist"))]);
    let r = run(&cfg(Provider::OpenRouter, &mock), Some(&key()), &small());
    assert_eq!(r, Err(LlmError::Http { status: 400, message: "The model `nope` does not exist".into() }));
    assert_eq!(mock.requests().len(), 1);
}

#[test]
fn openrouter_no_endpoint_for_parameters_falls_back() {
    let mock =
        Mock::new(vec![(404, openai_error("No endpoints found that can handle the requested parameters.")), (200, chat(r#"{"answer": 1}"#, "stop"))]);
    let done = run_detailed(&cfg(Provider::OpenRouter, &mock), Some(&key()), &small()).unwrap();
    assert_eq!(done.requests, 2);
    let reqs = mock.requests();
    assert!(reqs[1].body.get("provider").is_none());
}

#[test]
fn macro_map_end_to_end_with_repair() {
    let input = MacroMapInput {
        plugin: "test synth".into(),
        params: vec![
            ParamSpec { id: "cutoff".into(), name: "Cutoff".into(), min: 20.0, max: 20000.0, default: 1000.0, unit: Some("Hz".into()) },
            ParamSpec { id: "res".into(), name: "Resonance".into(), min: 0.0, max: 1.0, default: 0.2, unit: None },
        ],
        knobs: 2,
        intent: "acid".into(),
    };
    let bad = r#"{"knobs": [{"knob": 1, "param_id": "cutoff", "label": "cutoff", "min": 0, "max": 8000}, {"knob": 2, "param_id": "res", "label": "res", "min": 0, "max": 0.9}], "rationale": "acid first."}"#;
    let good = r#"{"knobs": [{"knob": 1, "param_id": "cutoff", "label": "cutoff", "min": 100, "max": 8000}, {"knob": 2, "param_id": "res", "label": "res", "min": 0, "max": 0.9}], "rationale": "acid first."}"#;
    let mock = Mock::new(vec![(200, chat(bad, "stop")), (200, chat(good, "stop"))]);
    let c = cfg(Provider::Local { base_url: String::new() }, &mock);
    let done = run_detailed(&c, None, &MacroMapTask::new(input)).unwrap();
    assert!(done.repaired);
    assert_eq!(done.output.knobs[0].min, 100.0);
    let reqs = mock.requests();
    assert_eq!(reqs[0].body["response_format"]["json_schema"]["name"], "macro_map");
    let sent: Value = serde_json::from_str(reqs[0].body["messages"][1]["content"].as_str().unwrap()).unwrap();
    assert_eq!(sent["params"][0]["unit"], "Hz");
    assert!(sent["params"][1].get("unit").is_none());
    assert!(reqs[1].body["messages"][3]["content"].as_str().unwrap().contains("outside \"cutoff\"'s range"));
}

#[test]
fn schema_validator_basics() {
    let s = json!({"type": "object", "properties": {"a": {"type": ["string", "null"]}, "b": {"type": "array", "items": {"type": "number"}}}, "required": ["a", "b"], "additionalProperties": false});
    schema::validate(&s, &json!({"a": null, "b": [1, 2.5]})).unwrap();
    assert!(schema::validate(&s, &json!({"a": "x"})).unwrap_err().contains("missing required field `b`"));
    assert!(schema::validate(&s, &json!({"a": "x", "b": [1, "2"]})).unwrap_err().contains("$.b[1]"));
    assert!(
        schema::check_portable(
            &json!({"type": "object", "properties": {"n": {"type": "number", "minimum": 0}}, "required": ["n"], "additionalProperties": false})
        )
        .is_err()
    );
    assert!(
        schema::check_portable(&json!({"type": "object", "properties": {"n": {"type": "number"}}, "required": [], "additionalProperties": false}))
            .is_err()
    );
    assert!(schema::check_portable(&json!({"type": "object", "properties": {"n": {"type": "number"}}, "required": ["n"]})).is_err());
}
