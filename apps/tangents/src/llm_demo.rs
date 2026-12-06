//! `tangents --llm-demo [--list] [intent]`: builds the usual session, switches to Surge XT when it
//! is installed (else keeps the built-in synth), reads that instrument's parameters and asks the
//! configured model for a macro-knob mapping, printed as a table. Nothing is applied.
//!
//! Configuration, from the environment: `TANGENTS_LLM_PROVIDER` (`anthropic`, `openai`,
//! `openrouter`, `local`), `TANGENTS_LLM_MODEL`, `TANGENTS_LLM_BASE_URL` (the local server, or a
//! proxy), and the provider's key in `ANTHROPIC_API_KEY`, `OPENAI_API_KEY` or
//! `OPENROUTER_API_KEY`. `--list` prints the parameters that would be sent and stops.

use crate::studio::Studio;
use serde_json::{Value, json};
use std::process::ExitCode;
use std::time::Instant;
use tangents_llm::tasks::macro_map::{MacroMapInput, MacroMapTask, ParamSpec};
use tangents_llm::{LlmConfig, Provider, key_from_env, run_detailed};

const KNOBS: u32 = 8;
const DEFAULT_INTENT: &str = "acid bass line: cutoff, resonance, env amount, decay up front";
/// At most this many parameters go to the model: enough choice, a bounded prompt.
const MAX_PARAMS: usize = 40;

const HELP: &str = "tangents --llm-demo needs a model. Set:
  TANGENTS_LLM_PROVIDER   anthropic | openai | openrouter | local
  TANGENTS_LLM_MODEL      the model id (default for anthropic and openrouter: claude haiku 5.5)
  TANGENTS_LLM_BASE_URL   for local: the server's OpenAI-compatible URL
                          (LM Studio http://localhost:1234/v1, Ollama http://localhost:11434/v1)
  and the key: ANTHROPIC_API_KEY, OPENAI_API_KEY or OPENROUTER_API_KEY (local needs none)";

fn env(name: &str) -> Option<String> {
    std::env::var(name).ok().map(|v| v.trim().to_string()).filter(|v| !v.is_empty())
}

pub fn run(args: &[String]) -> ExitCode {
    let list_only = args.iter().any(|a| a == "--list");
    let intent = args.iter().find(|a| !a.starts_with("--")).cloned().unwrap_or_else(|| DEFAULT_INTENT.to_string());

    let setup = if list_only {
        None
    } else {
        match config() {
            Ok(s) => Some(s),
            Err(msg) => {
                eprintln!("{msg}");
                return ExitCode::from(2);
            }
        }
    };

    let mut studio = match Studio::new() {
        Ok(s) => s,
        Err(e) => {
            eprintln!("tangents --llm-demo: building the session failed: {e}");
            return ExitCode::FAILURE;
        }
    };
    if let Some(surge) = studio.find_surge_vst3()
        && let Err(e) = studio.action("instrument", |s, k| s.set_synth_instrument(k, &surge))
    {
        eprintln!("tangents --llm-demo: switching to Surge XT failed ({e}); using the built-in synth");
    }
    let Some(plugin_id) = studio.instrument(studio.synth) else {
        eprintln!("tangents --llm-demo: the track has no instrument");
        return ExitCode::FAILURE;
    };
    let Some((plugin, all)) = instrument_params(&mut studio, &plugin_id) else {
        eprintln!("tangents --llm-demo: no parameter list for {plugin_id}");
        return ExitCode::FAILURE;
    };
    let total = all.len();
    let params = pick(all, &intent);
    println!("{plugin} ({plugin_id}): {total} parameters, {} sent after filtering and the cap of {MAX_PARAMS}", params.len());
    if list_only {
        for p in &params {
            println!("  {:>6}  {:<36} {:>10.3} .. {:<10.3} {}", p.id, p.name, p.min, p.max, p.unit.as_deref().unwrap_or(""));
        }
        return ExitCode::SUCCESS;
    }
    let Some((cfg, key)) = setup else { return ExitCode::FAILURE };
    let model = cfg.resolved_model().unwrap_or_default().to_string();
    println!("intent: {intent}");
    println!("asking {} / {model} …", cfg.provider.label());

    let task = MacroMapTask::new(MacroMapInput { plugin: plugin.clone(), params: params.clone(), knobs: KNOBS, intent });
    let started = Instant::now();
    let result = run_detailed(&cfg, key.as_ref(), &task);
    let secs = started.elapsed().as_secs_f64();
    match result {
        Ok(done) => {
            println!();
            println!("knob  label             parameter                              range");
            for k in &done.output.knobs {
                let name = params.iter().find(|p| p.id == k.param_id).map_or("?", |p| p.name.as_str());
                println!("{:>4}  {:<16}  {:<38} {} .. {}", k.knob, k.label, format!("{name} [{}]", k.param_id), trim(k.min), trim(k.max));
            }
            println!();
            println!("rationale: {}", done.output.rationale);
            let cost = done.usage.cost.map(|c| format!(", ${c:.5}")).unwrap_or_default();
            println!(
                "{} request(s){} in {secs:.1} s, served by {}; {} input + {} output tokens{cost}",
                done.requests,
                if done.repaired { " (one repair)" } else { "" },
                done.model,
                done.usage.input_tokens,
                done.usage.output_tokens
            );
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("tangents --llm-demo: {e} (after {secs:.1} s)");
            ExitCode::FAILURE
        }
    }
}

fn trim(v: f64) -> String {
    let s = format!("{v:.4}");
    s.trim_end_matches('0').trim_end_matches('.').to_string()
}

/// The provider setup from the environment, or the message saying what to set.
fn config() -> Result<(LlmConfig, Option<tangents_llm::Secret>), String> {
    let Some(name) = env("TANGENTS_LLM_PROVIDER") else { return Err(HELP.into()) };
    let base = env("TANGENTS_LLM_BASE_URL");
    let provider = Provider::parse(&name, base.as_deref()).ok_or_else(|| format!("unknown TANGENTS_LLM_PROVIDER `{name}`\n\n{HELP}"))?;
    let mut cfg = LlmConfig::new(provider);
    cfg.model = env("TANGENTS_LLM_MODEL");
    if !matches!(cfg.provider, Provider::Local { .. }) {
        cfg.base_url_override = base;
    }
    if cfg.resolved_model().is_none() {
        return Err(format!("set TANGENTS_LLM_MODEL: {} has no default model\n\n{HELP}", cfg.provider.label()));
    }
    let key = key_from_env(&cfg.provider);
    if cfg.provider.needs_key() && key.is_none() {
        return Err(format!("set {} for {}\n\n{HELP}", cfg.provider.key_env_var().unwrap_or(""), cfg.provider.label()));
    }
    Ok((cfg, key))
}

/// The instrument's display name and parameters: a hosted VST3 through the VST3 host's
/// description (it instantiates the plugin once to read them), a built-in through
/// `engine.plugins`.
fn instrument_params(studio: &mut Studio, id: &str) -> Option<(String, Vec<ParamSpec>)> {
    let (name, params): (String, Value) = if id.starts_with("vst3:") {
        let info = soundcraft_vst3_host::plugin_info(id)?;
        (info.name.to_string(), serde_json::to_value(info.params).ok()?)
    } else {
        let list = studio.engine.execute("engine.plugins", &json!({})).ok()?;
        let p = list.as_array()?.iter().find(|p| p["id"] == id)?.clone();
        (p["name"].as_str().unwrap_or(id).to_string(), p["params"].clone())
    };
    let specs = params
        .as_array()?
        .iter()
        .filter_map(|p| {
            // Toggles and choices are switches, not knobs.
            let unit = p["unit"].as_str().unwrap_or("None");
            if matches!(unit, "Toggle" | "Choice") {
                return None;
            }
            Some(ParamSpec {
                id: p["id"].as_str()?.to_string(),
                name: p["name"].as_str()?.trim().to_string(),
                min: p["min"].as_f64()?,
                max: p["max"].as_f64()?,
                default: p["default"].as_f64()?,
                unit: (unit != "None").then(|| unit.to_ascii_lowercase()),
            })
        })
        .collect();
    Some((name, specs))
}

/// Words of parameters that usually matter while playing; they rank after the intent's words.
const PLAYABLE: [&str; 22] = [
    "cutoff",
    "resonance",
    "env",
    "eg",
    "attack",
    "decay",
    "sustain",
    "release",
    "drive",
    "distortion",
    "amount",
    "volume",
    "level",
    "mix",
    "feedback",
    "pitch",
    "rate",
    "depth",
    "width",
    "glide",
    "portamento",
    "detune",
];
/// At most this many parameters whose names differ only in numbers (`Filter 1 Cutoff`,
/// `Filter 2 Cutoff`, `LFO 1..6 Decay`). Copies that differ only in a scene letter (`A Filter 1
/// Cutoff`, `B Filter 1 Cutoff`) are kept once.
const PER_FAMILY: usize = 2;

/// Drops parameters no knob should hold (unnamed, empty ranges, MIDI controller proxies), ranks
/// the rest (words shared with the intent first, then common playable words), keeps one of each
/// per-scene copy and at most [`PER_FAMILY`] numbered copies, and caps at [`MAX_PARAMS`].
fn pick(params: Vec<ParamSpec>, intent: &str) -> Vec<ParamSpec> {
    let words: Vec<String> = intent.split(|c: char| !c.is_alphanumeric()).filter(|w| w.len() >= 3).map(str::to_lowercase).collect();
    let mut ranked: Vec<(usize, ParamSpec)> = params
        .into_iter()
        .filter(|p| !p.name.is_empty() && p.min.is_finite() && p.max.is_finite() && p.min < p.max && !is_midi_proxy(&p.name))
        .map(|p| {
            let tokens: Vec<String> = p.name.split(|c: char| !c.is_alphanumeric()).map(str::to_lowercase).collect();
            let has = |w: &str| tokens.iter().any(|t| t == w || (w.len() >= 4 && t.starts_with(w)));
            let score = 3 * words.iter().filter(|w| has(w)).count() + PLAYABLE.iter().filter(|w| has(w)).count();
            (score, p)
        })
        .collect();
    ranked.sort_by_key(|r| std::cmp::Reverse(r.0));
    let mut scenes = std::collections::HashSet::new();
    let mut families: std::collections::HashMap<String, usize> = std::collections::HashMap::new();
    ranked
        .into_iter()
        .filter(|(_, p)| {
            // One of each per-scene copy, then at most PER_FAMILY numbered copies.
            if !scenes.insert(family(&p.name, true)) {
                return false;
            }
            let n = families.entry(family(&p.name, false)).or_insert(0);
            *n += 1;
            *n <= PER_FAMILY
        })
        .map(|(_, p)| p)
        .take(MAX_PARAMS)
        .collect()
}

/// A name without a leading one-letter scene/part prefix (`A `, `B `) and, unless
/// `keep_digits`, without its digits.
fn family(name: &str, keep_digits: bool) -> String {
    let lower = name.to_lowercase();
    let mut words: Vec<&str> = lower.split_whitespace().collect();
    if words.len() > 1 && words.first().is_some_and(|w| w.len() == 1) {
        words.remove(0);
    }
    words.join(" ").chars().filter(|c| keep_digits || !c.is_ascii_digit()).collect()
}

/// Hosts expose a parameter per MIDI controller (`MIDI CC 74`, `CC 1 [Mod Wheel]`, pitch bend,
/// aftertouch) so plugins can be automated through them; they are not the instrument's own.
pub(crate) fn is_midi_proxy(name: &str) -> bool {
    let n = family(name, true);
    n.starts_with("midi cc")
        || n.starts_with("cc ")
        || n.starts_with("ctrl ")
        || n.contains("midi cc")
        || n.starts_with("pitch bend")
        || n.starts_with("pitchbend")
        || n.contains("aftertouch")
        || n.starts_with("program change")
}
