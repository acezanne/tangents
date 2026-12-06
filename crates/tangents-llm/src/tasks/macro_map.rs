//! Plugin parameters → macro knobs: given an instrument's parameters, the number of knobs and
//! what the user wants, choose a parameter, a label and a sweep range for every knob.

use crate::Task;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::HashSet;

/// Longest knob label accepted.
pub const MAX_LABEL: usize = 16;

/// One parameter offered to the model.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ParamSpec {
    pub id: String,
    pub name: String,
    pub min: f64,
    pub max: f64,
    pub default: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unit: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct MacroMapInput {
    /// The instrument's name.
    pub plugin: String,
    pub params: Vec<ParamSpec>,
    /// How many macro knobs there are, numbered from 1.
    pub knobs: u32,
    /// What the knobs are for, in the user's words.
    pub intent: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct KnobAssignment {
    pub knob: u32,
    pub param_id: String,
    pub label: String,
    pub min: f64,
    pub max: f64,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct MacroMap {
    pub knobs: Vec<KnobAssignment>,
    pub rationale: String,
}

pub struct MacroMapTask {
    input: MacroMapInput,
}

impl MacroMapTask {
    pub fn new(input: MacroMapInput) -> MacroMapTask {
        MacroMapTask { input }
    }

    /// How many knobs a complete answer assigns: all of them, or one per parameter if there
    /// are fewer parameters than knobs.
    pub fn expected_assignments(&self) -> usize {
        (self.input.knobs as usize).min(self.input.params.len())
    }
}

impl Task for MacroMapTask {
    type Input = MacroMapInput;
    type Output = MacroMap;

    fn name(&self) -> &str {
        "macro_map"
    }

    fn input(&self) -> &MacroMapInput {
        &self.input
    }

    fn instructions(&self) -> String {
        let n = self.input.knobs;
        format!(
            "You map a software instrument's parameters onto a bank of hardware-style macro knobs in a music production app. \
The user turns these knobs while playing, so each knob should control one parameter that audibly matters for the sound \
they describe, over a range that stays musical. Your answer is applied to the knobs as it is.

The input is JSON with:
- plugin: the instrument's name
- params: its parameters, each with an id, a name, min, max and default value, and sometimes a unit
- knobs: how many macro knobs there are, numbered from 1
- intent: what the user wants the knobs for, in their own words

Return JSON with:
- knobs: one entry per knob: the knob number, the param_id, a short label for the knob's display, and the min and max \
the knob sweeps between
- rationale: one plain sentence explaining the overall choice

Rules:
- Use only ids that appear in params, copied exactly. Never invent or alter an id.
- Map each parameter at most once and use each knob number exactly once. Assign every knob from 1 to {n}; if there are \
fewer parameters than knobs, assign one knob per parameter.
- A knob's min and max must lie within its parameter's min and max, with min below max. They are in the parameter's own \
values, as listed.
- Labels are lowercase and at most {MAX_LABEL} characters, for example \"cutoff\", \"env amt\" or \"decay\".

What makes a good mapping:
- Follow the intent first: parameters it names go on the lowest-numbered knobs, in the order it names them. Match by \
meaning, not only by exact words (\"env amount\" may be called \"filter eg depth\" or similar).
- Fill the remaining knobs with parameters that shape that sound while playing (filter, envelopes, modulation depth, \
drive, effect mix), not set-and-forget settings (tuning, voice count, polyphony, routing, MIDI options, on/off switches).
- Narrow a range when the full range is mostly unusable for the intent (a cutoff that is silent near zero, a resonance \
that screams at the top); otherwise use the full range."
        )
    }

    fn schema(&self) -> Value {
        let mut param_id = json!({"type": "string", "description": "The id of one of the input params, copied exactly."});
        if !self.input.params.is_empty() {
            param_id["enum"] = json!(self.input.params.iter().map(|p| p.id.as_str()).collect::<Vec<_>>());
        }
        let mut knob = json!({"type": "integer", "description": "The knob number, from 1."});
        if self.input.knobs > 0 {
            knob["enum"] = json!((1..=self.input.knobs).collect::<Vec<_>>());
        }
        json!({
            "type": "object",
            "properties": {
                "knobs": {
                    "type": "array",
                    "items": {
                        "type": "object",
                        "properties": {
                            "knob": knob,
                            "param_id": param_id,
                            "label": {"type": "string", "description": "Short lowercase label for the knob's display."},
                            "min": {"type": "number", "description": "Value at the knob's lowest position, within the parameter's range."},
                            "max": {"type": "number", "description": "Value at the knob's highest position, within the parameter's range."}
                        },
                        "required": ["knob", "param_id", "label", "min", "max"],
                        "additionalProperties": false
                    }
                },
                "rationale": {"type": "string", "description": "One sentence explaining the overall choice."}
            },
            "required": ["knobs", "rationale"],
            "additionalProperties": false
        })
    }

    fn validate(&self, out: &MacroMap) -> Result<(), String> {
        let n = self.input.knobs;
        let mut problems = Vec::new();
        let mut knobs_seen = HashSet::new();
        let mut params_seen = HashSet::new();
        for a in &out.knobs {
            let k = a.knob;
            if !(1..=n).contains(&k) {
                problems.push(format!("knob {k} does not exist (knobs are numbered 1 to {n})"));
            } else if !knobs_seen.insert(k) {
                problems.push(format!("knob {k} is assigned more than once"));
            }
            match self.input.params.iter().find(|p| p.id == a.param_id) {
                None => problems.push(format!("knob {k}: param_id {:?} is not one of the input params", a.param_id)),
                Some(p) => {
                    if !params_seen.insert(p.id.as_str()) {
                        problems.push(format!("knob {k}: parameter {:?} is mapped more than once", p.id));
                    }
                    // Tolerance for decimal round-off in the model's numbers.
                    let eps = (p.max - p.min).abs() * 1e-6;
                    if !(a.min.is_finite() && a.max.is_finite()) || a.min >= a.max {
                        problems.push(format!("knob {k}: min ({}) must be below max ({})", a.min, a.max));
                    }
                    if a.min < p.min - eps || a.max > p.max + eps {
                        problems.push(format!("knob {k}: range {}..{} is outside {:?}'s range {}..{}", a.min, a.max, p.id, p.min, p.max));
                    }
                }
            }
            let label = a.label.trim();
            if label.is_empty() || label.chars().count() > MAX_LABEL || label != label.to_lowercase() {
                problems.push(format!("knob {k}: label {:?} must be lowercase, non-empty and at most {MAX_LABEL} characters", a.label));
            }
        }
        let expected = self.expected_assignments();
        if out.knobs.len() != expected {
            problems.push(format!("{} knobs were assigned; exactly {expected} are expected", out.knobs.len()));
        }
        if out.rationale.trim().is_empty() {
            problems.push("the rationale is empty".into());
        }
        if problems.is_empty() { Ok(()) } else { Err(problems.join("; ")) }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn param(id: &str, min: f64, max: f64) -> ParamSpec {
        ParamSpec { id: id.into(), name: id.replace('_', " "), min, max, default: min, unit: None }
    }

    fn task(knobs: u32) -> MacroMapTask {
        MacroMapTask::new(MacroMapInput {
            plugin: "test synth".into(),
            params: vec![param("cutoff", 20.0, 20000.0), param("resonance", 0.0, 1.0), param("decay", 0.001, 5.0), param("drive", 0.0, 1.0)],
            knobs,
            intent: "acid bass".into(),
        })
    }

    fn knob(k: u32, id: &str, min: f64, max: f64) -> KnobAssignment {
        KnobAssignment { knob: k, param_id: id.into(), label: id.into(), min, max }
    }

    fn map(knobs: Vec<KnobAssignment>) -> MacroMap {
        MacroMap { knobs, rationale: "acid controls first.".into() }
    }

    #[test]
    fn a_good_mapping_passes() {
        let t = task(2);
        assert_eq!(t.validate(&map(vec![knob(1, "cutoff", 200.0, 8000.0), knob(2, "resonance", 0.0, 0.9)])), Ok(()));
    }

    #[test]
    fn full_range_with_round_off_passes() {
        let t = task(1);
        assert_eq!(t.validate(&map(vec![knob(1, "decay", 0.001_000_000_1, 5.0)])), Ok(()));
    }

    #[test]
    fn unknown_param_is_rejected() {
        let e = task(1).validate(&map(vec![knob(1, "filter_cutoff", 0.0, 1.0)])).unwrap_err();
        assert!(e.contains("not one of the input params"), "{e}");
    }

    #[test]
    fn param_mapped_twice_is_rejected() {
        let e = task(2).validate(&map(vec![knob(1, "cutoff", 100.0, 200.0), knob(2, "cutoff", 300.0, 400.0)])).unwrap_err();
        assert!(e.contains("mapped more than once"), "{e}");
    }

    #[test]
    fn range_outside_param_is_rejected() {
        let e = task(1).validate(&map(vec![knob(1, "resonance", 0.0, 1.5)])).unwrap_err();
        assert!(e.contains("outside"), "{e}");
        let e = task(1).validate(&map(vec![knob(1, "cutoff", 10.0, 100.0)])).unwrap_err();
        assert!(e.contains("outside"), "{e}");
    }

    #[test]
    fn inverted_or_empty_range_is_rejected() {
        let e = task(1).validate(&map(vec![knob(1, "drive", 0.8, 0.2)])).unwrap_err();
        assert!(e.contains("must be below"), "{e}");
        let e = task(1).validate(&map(vec![knob(1, "drive", 0.5, 0.5)])).unwrap_err();
        assert!(e.contains("must be below"), "{e}");
    }

    #[test]
    fn knob_numbers_must_be_unique_and_in_range() {
        let e = task(2).validate(&map(vec![knob(1, "cutoff", 100.0, 200.0), knob(1, "drive", 0.0, 1.0)])).unwrap_err();
        assert!(e.contains("knob 1 is assigned more than once"), "{e}");
        let e = task(2).validate(&map(vec![knob(1, "cutoff", 100.0, 200.0), knob(3, "drive", 0.0, 1.0)])).unwrap_err();
        assert!(e.contains("knob 3 does not exist"), "{e}");
        let e = task(2).validate(&map(vec![knob(0, "cutoff", 100.0, 200.0), knob(2, "drive", 0.0, 1.0)])).unwrap_err();
        assert!(e.contains("knob 0 does not exist"), "{e}");
    }

    #[test]
    fn every_knob_must_be_assigned() {
        let e = task(3).validate(&map(vec![knob(1, "cutoff", 100.0, 200.0)])).unwrap_err();
        assert!(e.contains("exactly 3"), "{e}");
        // More knobs than parameters: one per parameter.
        let t = task(8);
        assert_eq!(t.expected_assignments(), 4);
        let all = vec![knob(1, "cutoff", 100.0, 200.0), knob(2, "resonance", 0.0, 1.0), knob(3, "decay", 0.01, 1.0), knob(4, "drive", 0.0, 1.0)];
        assert_eq!(t.validate(&map(all)), Ok(()));
    }

    #[test]
    fn labels_are_short_and_lowercase() {
        let mut k = knob(1, "cutoff", 100.0, 200.0);
        k.label = "Cutoff".into();
        assert!(task(1).validate(&map(vec![k.clone()])).unwrap_err().contains("lowercase"));
        k.label = "a very long label indeed".into();
        assert!(task(1).validate(&map(vec![k])).is_err());
    }

    #[test]
    fn schema_is_portable_and_constrains_ids() {
        let t = task(2);
        let s = t.schema();
        crate::schema::check_portable(&s).unwrap();
        assert_eq!(s.pointer("/properties/knobs/items/properties/param_id/enum").unwrap().as_array().unwrap().len(), 4);
        assert_eq!(s.pointer("/properties/knobs/items/properties/knob/enum").unwrap(), &json!([1, 2]));
        let good = json!({"knobs": [{"knob": 1, "param_id": "cutoff", "label": "cutoff", "min": 1, "max": 2}], "rationale": "x"});
        crate::schema::validate(&s, &good).unwrap();
        let bad = json!({"knobs": [{"knob": 1, "param_id": "nope", "label": "x", "min": 1, "max": 2}], "rationale": "x"});
        assert!(crate::schema::validate(&s, &bad).unwrap_err().contains("$.knobs[0].param_id"));
    }

    #[test]
    fn instructions_state_the_rules() {
        let i = task(8).instructions();
        assert!(i.contains("from 1 to 8"));
        assert!(i.contains("Use only ids that appear in params"));
    }
}
