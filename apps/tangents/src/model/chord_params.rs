//! The chord field's settings as parameters the matrix can move (`model::matrix::What::ChordSet`):
//! each one's range, words, and where it lives in the field (see `app::chord_auto`).

use crate::model::depth::Depth;
use crate::model::chords::{Field, LEAD_CUSTOM, LeadIn, Rule, Timing, Voicing, lead_stepped, lead_words};
use serde::{Deserialize, Serialize};
use soundcraft_mix::ModRange;

/// A setting of the chord field.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ChordParam {
    /// The transposition depth, percent (see `model::depth`).
    Depth,
    /// Its velocity dimming.
    Dim,
    Rule,
    PinLowest,
    Timing,
    Lead,
    /// The custom lead-in's length (a place in [`LEAD_CUSTOM`]).
    LeadLength,
    Inversion,
    Voicing,
}

/// The highest inversion a curve reaches: the third (a chord of four notes has no more).
const TOP_INVERSION: usize = 3;
const RULES: [Rule; 3] = [Rule::Snap, Rule::Shift, Rule::ShiftSnap];
const TIMINGS: [Timing; 3] = [Timing::Now, Timing::Beat, Timing::Bar];
const LEADS: [LeadIn; 4] = [LeadIn::Off, LeadIn::Eighth, LeadIn::Quarter, LeadIn::Custom];
const VOICINGS: [Voicing; 2] = [Voicing::Shell, Voicing::Full];

fn place<T: PartialEq>(of: &[T], v: &T) -> f32 {
    of.iter().position(|x| x == v).unwrap_or(0) as f32
}

fn pick<T: Copy>(of: &[T], v: f32) -> Option<T> {
    of.get(v.round().max(0.0) as usize).copied()
}

impl ChordParam {
    pub const ALL: [ChordParam; 9] = [
        ChordParam::Depth,
        ChordParam::Dim,
        ChordParam::Rule,
        ChordParam::PinLowest,
        ChordParam::Timing,
        ChordParam::Lead,
        ChordParam::LeadLength,
        ChordParam::Inversion,
        ChordParam::Voicing,
    ];

    /// Its place in [`Self::ALL`].
    pub fn index(self) -> usize {
        self as usize
    }

    /// Whether the player reads it as each note starts (the others change in steps: the app
    /// tells the player, see `app::chord_auto`).
    pub fn per_note(self) -> bool {
        matches!(self, ChordParam::Depth | ChordParam::Dim)
    }

    pub fn label(self) -> &'static str {
        match self {
            ChordParam::Depth => "depth",
            ChordParam::Dim => "velocity dimming",
            ChordParam::Rule => "rule",
            ChordParam::PinLowest => "pin lowest to root",
            ChordParam::Timing => "timing",
            ChordParam::Lead => "lead-in",
            ChordParam::LeadLength => "lead-in length",
            ChordParam::Inversion => "inversion",
            ChordParam::Voicing => "voicing",
        }
    }

    pub fn range(self) -> ModRange {
        let top = match self {
            ChordParam::Depth => return ModRange::Linear { min: 0.0, max: crate::model::depth::FULL },
            ChordParam::Dim | ChordParam::PinLowest => 1,
            ChordParam::Rule => RULES.len() - 1,
            ChordParam::Timing => TIMINGS.len() - 1,
            ChordParam::Lead => LEADS.len() - 1,
            ChordParam::LeadLength => LEAD_CUSTOM.len() - 1,
            ChordParam::Inversion => TOP_INVERSION,
            ChordParam::Voicing => VOICINGS.len() - 1,
        };
        ModRange::Steps { min: 0.0, max: top as f32 }
    }

    /// Its value in `field`, in its range's units.
    pub fn of(self, field: &Field) -> f32 {
        let on = |b: bool| if b { 1.0 } else { 0.0 };
        match self {
            ChordParam::Depth => field.depth.percent(),
            ChordParam::Dim => on(field.depth.dim),
            ChordParam::Rule => place(&RULES, &field.rule),
            ChordParam::PinLowest => on(field.pin_lowest),
            ChordParam::Timing => place(&TIMINGS, &field.timing),
            ChordParam::Lead => place(&LEADS, &field.lead),
            ChordParam::LeadLength => {
                let at = lead_stepped(field.lead_custom, 0);
                LEAD_CUSTOM.iter().position(|l| (l - at).abs() < 1e-9).unwrap_or(0) as f32
            }
            ChordParam::Inversion => field.inversion as f32,
            ChordParam::Voicing => place(&VOICINGS, &field.voicing),
        }
    }

    /// `v` as words.
    pub fn word(self, v: f32) -> String {
        let of = |w: &[&str]| w.get(v.round().max(0.0) as usize).copied().unwrap_or("").to_string();
        match self {
            ChordParam::Depth => format!("{v:.0}%"),
            ChordParam::Dim | ChordParam::PinLowest => of(&["off", "on"]),
            ChordParam::Rule => of(&["snap", "shift", "shift + snap strong"]),
            ChordParam::Timing => of(&["now", "next beat", "next bar"]),
            ChordParam::Lead => of(&["off", "1/8", "1/4", "custom"]),
            ChordParam::LeadLength => pick(&LEAD_CUSTOM, v).map(lead_words).unwrap_or_default(),
            ChordParam::Inversion => of(&["root", "1st", "2nd", "3rd", "4th", "5th", "6th"]),
            ChordParam::Voicing => of(&["shell", "full"]),
        }
    }
}

/// The settings that change in steps, as they are now (see [`Over`]).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Set {
    pub inversion: usize,
    pub rule: Rule,
    pub voicing: Voicing,
    pub pin_lowest: bool,
    pub timing: Timing,
    pub lead: LeadIn,
    pub lead_custom: f64,
}

impl Set {
    pub fn of(f: &Field) -> Set {
        Set {
            inversion: f.inversion,
            rule: f.rule,
            voicing: f.voicing,
            pin_lowest: f.pin_lowest,
            timing: f.timing,
            lead: f.lead,
            lead_custom: f.lead_custom,
        }
    }

    /// `f` with these settings.
    pub fn onto(self, f: &Field) -> Field {
        Field {
            inversion: self.inversion,
            rule: self.rule,
            voicing: self.voicing,
            pin_lowest: self.pin_lowest,
            timing: self.timing,
            lead: self.lead,
            lead_custom: self.lead_custom,
            ..f.clone()
        }
    }

    /// The lead-in's length, beats (0: off).
    pub fn lead_beats(&self) -> f64 {
        match self.lead {
            LeadIn::Off => 0.0,
            LeadIn::Eighth => 0.5,
            LeadIn::Quarter => 1.0,
            LeadIn::Custom => lead_stepped(self.lead_custom, 0),
        }
    }
}

/// A chord's own transition, how it comes in where it stands in a part or a progression row: in
/// place of the project's settings (none: those), unless they hold everywhere
/// ([`Field::everywhere`]). Automation moves it as it moves them. When a chord comes in is where
/// it stands; its timing says when the part does that it is the first of.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Own {
    pub rule: Rule,
    pub pin_lowest: bool,
    pub timing: Timing,
    pub lead: LeadIn,
    pub lead_custom: f64,
    #[serde(flatten)]
    pub depth: Depth,
}

impl Default for Own {
    fn default() -> Own {
        Own::of(&Field::default())
    }
}

impl Own {
    pub fn of(f: &Field) -> Own {
        Own { rule: f.rule, pin_lowest: f.pin_lowest, timing: f.timing, lead: f.lead, lead_custom: f.lead_custom, depth: f.depth }
    }

    /// `f` with this transition.
    pub fn onto(self, f: &Field) -> Field {
        Field {
            rule: self.rule,
            pin_lowest: self.pin_lowest,
            timing: self.timing,
            lead: self.lead,
            lead_custom: self.lead_custom,
            depth: self.depth,
            ..f.clone()
        }
    }
}

/// What automation makes of the settings now: a value where something moves one (by
/// [`ChordParam::index`]; the per-note ones are never here).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Over(pub [Option<f32>; ChordParam::ALL.len()]);

impl Over {
    pub fn get(&self, p: ChordParam) -> Option<f32> {
        self.0[p.index()]
    }

    /// The field's settings `s` under it.
    pub fn on(&self, s: Set) -> Set {
        let v = |p| self.get(p);
        Set {
            inversion: v(ChordParam::Inversion).map_or(s.inversion, |x| x.round().max(0.0) as usize),
            rule: v(ChordParam::Rule).and_then(|x| pick(&RULES, x)).unwrap_or(s.rule),
            voicing: v(ChordParam::Voicing).and_then(|x| pick(&VOICINGS, x)).unwrap_or(s.voicing),
            pin_lowest: v(ChordParam::PinLowest).map_or(s.pin_lowest, |x| x >= 0.5),
            timing: v(ChordParam::Timing).and_then(|x| pick(&TIMINGS, x)).unwrap_or(s.timing),
            lead: v(ChordParam::Lead).and_then(|x| pick(&LEADS, x)).unwrap_or(s.lead),
            lead_custom: v(ChordParam::LeadLength).and_then(|x| pick(&LEAD_CUSTOM, x)).unwrap_or(s.lead_custom),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_setting_goes_out_as_a_value_and_comes_back() {
        let f = Field {
            inversion: 2,
            rule: Rule::ShiftSnap,
            voicing: Voicing::Full,
            pin_lowest: true,
            timing: Timing::Beat,
            lead: LeadIn::Custom,
            lead_custom: 1.5,
            ..Field::default()
        };
        let mut over = Over::default();
        for p in ChordParam::ALL.into_iter().filter(|p| !p.per_note()) {
            let r = p.range();
            over.0[p.index()] = Some(r.value(r.travel(p.of(&f))));
            assert!(!p.word(p.of(&f)).is_empty());
        }
        let set = over.on(Set::of(&Field::default()));
        assert_eq!(set, Set::of(&f));
        assert_eq!((set.onto(&f), set.lead_beats()), (f, 1.5));
        assert_eq!(Over::default().on(set), set, "nothing moves it: as set");
        assert!(ChordParam::ALL.iter().enumerate().all(|(i, p)| p.index() == i));
    }
}
