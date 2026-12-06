//! A small JSON Schema checker for the subset tasks use, so answers from servers that do not
//! enforce the schema (local models, some routed models) are still checked, with an error the
//! model can act on in its repair attempt.
//!
//! Supported keywords: `type` (a string or a list of them), `properties`, `required`,
//! `additionalProperties: false`, `items`, `enum`, `const`. Annotation keywords
//! (`description`, `title`, `default`) are ignored. Anything else is reported by
//! [`check_portable`], which also enforces what Anthropic's and OpenAI's strict modes require.

use serde_json::Value;

/// Keywords [`validate`] understands or may ignore.
const KNOWN: &[&str] = &["type", "properties", "required", "additionalProperties", "items", "enum", "const", "description", "title", "default"];

/// Checks `value` against `schema`; the error names the first offending path (`$.knobs[2].min`).
pub fn validate(schema: &Value, value: &Value) -> Result<(), String> {
    check(schema, value, "$")
}

fn check(schema: &Value, value: &Value, path: &str) -> Result<(), String> {
    if let Some(t) = schema.get("type") {
        let types: Vec<&str> = match t {
            Value::String(s) => vec![s.as_str()],
            Value::Array(a) => a.iter().filter_map(Value::as_str).collect(),
            _ => Vec::new(),
        };
        if !types.is_empty() && !types.iter().any(|t| is_type(value, t)) {
            return Err(format!("{path}: expected {}, found {}", types.join(" or "), type_name(value)));
        }
    }
    if let Some(allowed) = schema.get("enum").and_then(Value::as_array)
        && !allowed.iter().any(|a| same(a, value))
    {
        let list: Vec<String> = allowed.iter().take(12).map(Value::to_string).collect();
        let more = if allowed.len() > 12 { ", …" } else { "" };
        return Err(format!("{path}: {value} is not one of the allowed values ({}{more})", list.join(", ")));
    }
    if let Some(c) = schema.get("const")
        && !same(c, value)
    {
        return Err(format!("{path}: must be {c}"));
    }
    if let Value::Object(obj) = value {
        let props = schema.get("properties").and_then(Value::as_object);
        for r in schema.get("required").and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str) {
            if !obj.contains_key(r) {
                return Err(format!("{path}: missing required field `{r}`"));
            }
        }
        for (k, v) in obj {
            match props.and_then(|p| p.get(k)) {
                Some(s) => check(s, v, &format!("{path}.{k}"))?,
                None if schema.get("additionalProperties") == Some(&Value::Bool(false)) => {
                    return Err(format!("{path}: unexpected field `{k}`"));
                }
                None => {}
            }
        }
    }
    if let (Value::Array(items), Some(s)) = (value, schema.get("items")) {
        for (i, v) in items.iter().enumerate() {
            check(s, v, &format!("{path}[{i}]"))?;
        }
    }
    Ok(())
}

fn is_type(v: &Value, t: &str) -> bool {
    match t {
        "object" => v.is_object(),
        "array" => v.is_array(),
        "string" => v.is_string(),
        "boolean" => v.is_boolean(),
        "null" => v.is_null(),
        "number" => v.is_number(),
        "integer" => v.as_i64().is_some() || v.as_u64().is_some() || v.as_f64().is_some_and(|f| f.fract() == 0.0),
        _ => false,
    }
}

fn type_name(v: &Value) -> &'static str {
    match v {
        Value::Null => "null",
        Value::Bool(_) => "boolean",
        Value::Number(_) => "number",
        Value::String(_) => "string",
        Value::Array(_) => "array",
        Value::Object(_) => "object",
    }
}

/// Equality for `enum`/`const`, numbers compared by value (`1` equals `1.0`).
fn same(a: &Value, b: &Value) -> bool {
    match (a.as_f64(), b.as_f64()) {
        (Some(x), Some(y)) => x == y,
        _ => a == b,
    }
}

/// Whether a task's schema stays inside what every backend accepts: only the keywords above;
/// every object lists its `properties`, requires all of them and sets
/// `additionalProperties: false` (Anthropic and OpenAI strict mode both demand this); no numeric
/// or length bounds (Anthropic rejects them: check those in `Task::validate`). Meant for tests.
pub fn check_portable(schema: &Value) -> Result<(), String> {
    portable(schema, "$")
}

fn portable(schema: &Value, path: &str) -> Result<(), String> {
    let obj = schema.as_object().ok_or_else(|| format!("{path}: a schema must be an object"))?;
    if let Some(k) = obj.keys().find(|k| !KNOWN.contains(&k.as_str())) {
        return Err(format!("{path}: keyword `{k}` is outside the portable subset"));
    }
    if obj.get("type").and_then(Value::as_str) == Some("object") {
        let props = obj.get("properties").and_then(Value::as_object).ok_or_else(|| format!("{path}: an object needs `properties`"))?;
        if obj.get("additionalProperties") != Some(&Value::Bool(false)) {
            return Err(format!("{path}: an object needs `additionalProperties: false`"));
        }
        let required: Vec<&str> = obj.get("required").and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str).collect();
        if let Some(k) = props.keys().find(|k| !required.contains(&k.as_str())) {
            return Err(format!("{path}: property `{k}` is not in `required`"));
        }
        for (k, s) in props {
            portable(s, &format!("{path}.{k}"))?;
        }
    }
    if let Some(items) = obj.get("items") {
        portable(items, &format!("{path}[]"))?;
    }
    Ok(())
}
