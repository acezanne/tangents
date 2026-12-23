//! The typography trial's choices as `prefs.json` keeps them (inside the theme): the typeface,
//! the text size, the base weight, letter spacing and kerning. The default: satoshi at 100 %,
//! regular, no extra spacing, unkerned (see `ui::fonts` for how they are applied, what stands in
//! where satoshi is not installed, and what the text engine does not offer).
//!
//! **The size's scale** ([`BASE`]). 100 % is what 105 % was before satoshi was the default. What
//! was kept then (no `rev`) is read once in those terms (see [`Kept`]): the default of then
//! becomes the present one, anything else keeps its typeface and its size, under its new number
//! (80 → 76, 100 → 95, 105 → 100, 120 → 114, 140 → 133).

use serde::{Deserialize, Serialize};

/// The typeface: the system's, or one of the trial fonts (see `ui::fonts`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Face {
    System,
    Quicksand,
    /// Clash Display for names and headings, Quicksand for the rest.
    ClashQuicksand,
    /// Clash Display everywhere.
    Clash,
    #[default]
    Satoshi,
    Karma,
    Roundo,
    Sora,
    Synonym,
}

impl Face {
    pub const ALL: [Face; 9] = [
        Face::System,
        Face::Quicksand,
        Face::ClashQuicksand,
        Face::Clash,
        Face::Satoshi,
        Face::Karma,
        Face::Roundo,
        Face::Sora,
        Face::Synonym,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Face::System => "system",
            Face::Quicksand => "quicksand",
            Face::ClashQuicksand => "clash + quicksand",
            Face::Clash => "clash display",
            Face::Satoshi => "satoshi",
            Face::Karma => "karma",
            Face::Roundo => "roundo",
            Face::Sora => "sora",
            Face::Synonym => "synonym",
        }
    }

    /// Its short name (look steps).
    pub fn parse(s: &str) -> Option<Face> {
        Some(match s {
            "system" => Face::System,
            "quicksand" => Face::Quicksand,
            "clash-quicksand" | "clash+quicksand" => Face::ClashQuicksand,
            "clash" | "clash-display" => Face::Clash,
            _ => return Face::ALL.into_iter().find(|f| f.label() == s),
        })
    }
}

/// The base weight: the labels' (values one step lighter, names two steps heavier).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Weight {
    Light,
    #[default]
    Regular,
    Medium,
    Semibold,
}

impl Weight {
    pub const ALL: [Weight; 4] = [Weight::Light, Weight::Regular, Weight::Medium, Weight::Semibold];

    pub fn label(self) -> &'static str {
        match self {
            Weight::Light => "light",
            Weight::Regular => "regular",
            Weight::Medium => "medium",
            Weight::Semibold => "semibold",
        }
    }

    pub fn parse(s: &str) -> Option<Weight> {
        Weight::ALL.into_iter().find(|w| w.label() == s)
    }
}

/// The text size's range and step, in percent.
pub const SIZE_MIN: u16 = 75;
pub const SIZE_MAX: u16 = 135;
pub const SIZE_STEP: u16 = 5;
/// How large 100 % is, a factor of the sizes the code asks for (`theme::TEXT_SM` and so on).
pub const BASE: f32 = 1.05;
/// Letter spacing's range, in percent of the font size.
pub const SPACING_MIN: i8 = -5;
pub const SPACING_MAX: i8 = 15;

/// The typography.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(from = "Kept", into = "Kept")]
pub struct Typography {
    pub face: Face,
    /// The text size in percent of [`BASE`] (75 … 135; the settings step it by 5).
    pub size: u16,
    pub weight: Weight,
    /// Letter spacing in percent of the font size (-5 … 15). Kept, not applied: the text engine
    /// as iced uses it does not take it (see `ui::fonts`).
    pub spacing: i8,
    /// The fonts' own kerning (full text shaping); off: unkerned (see `ui::fonts`).
    pub kerning: bool,
}

/// [`Kept::rev`] of what is written now.
const REV: u8 = 1;

/// The typography as `prefs.json` has it.
#[derive(Serialize, Deserialize)]
struct Kept {
    /// 0 (none): from when 100 % was smaller and the system's typeface the default.
    #[serde(default)]
    rev: u8,
    #[serde(default)]
    face: Option<Face>,
    #[serde(default)]
    size: Option<u16>,
    #[serde(default)]
    weight: Weight,
    #[serde(default)]
    spacing: i8,
    #[serde(default)]
    kerning: bool,
}

impl From<Kept> for Typography {
    fn from(k: Kept) -> Typography {
        let d = Typography::default();
        let t = Typography { face: k.face.unwrap_or(d.face), size: k.size.unwrap_or(d.size), weight: k.weight, spacing: k.spacing, kerning: k.kerning };
        if k.rev >= REV {
            return t.clamped();
        }
        let old = Typography { face: k.face.unwrap_or(Face::System), size: k.size.unwrap_or(100), ..t };
        if old == (Typography { face: Face::System, size: 100, ..d }) {
            return d;
        }
        // (Its range and steps of then: 80 … 140 by 5.)
        let size = (old.size.clamp(80, 140) + 2) / 5 * 5;
        Typography { size: (f32::from(size) / BASE).round() as u16, ..old }.clamped()
    }
}

impl From<Typography> for Kept {
    fn from(t: Typography) -> Kept {
        Kept { rev: REV, face: Some(t.face), size: Some(t.size), weight: t.weight, spacing: t.spacing, kerning: t.kerning }
    }
}

impl Default for Typography {
    fn default() -> Self {
        Typography { face: Face::Satoshi, size: 100, weight: Weight::Regular, spacing: 0, kerning: false }
    }
}

impl Typography {
    pub fn is_default(&self) -> bool {
        *self == Typography::default()
    }

    /// The same, every value inside its range (a hand-edited prefs file may hold anything).
    pub fn clamped(self) -> Typography {
        Typography { size: self.size.clamp(SIZE_MIN, SIZE_MAX), spacing: self.spacing.clamp(SPACING_MIN, SPACING_MAX), ..self }
    }

    /// The text size at the next step up (`up`) or down, within its range.
    pub fn stepped(self, up: bool) -> Typography {
        let size = if up { self.size / SIZE_STEP + 1 } else { self.size.div_ceil(SIZE_STEP).saturating_sub(1) } * SIZE_STEP;
        Typography { size, ..self }.clamped()
    }

    /// The text size as a factor ([`BASE`] at 100 %).
    pub fn scale(&self) -> f32 {
        BASE * f32::from(self.clamped().size) / 100.0
    }

    /// Applies one look step's `key=value` (see `look`): `font`, `size`, `weight`, `spacing`,
    /// `kerning`; false if it is not one.
    pub fn set(&mut self, key: &str, value: &str) -> bool {
        match key {
            "font" | "face" => match Face::parse(value) {
                Some(f) => self.face = f,
                None => return false,
            },
            "size" => match value.trim_end_matches('%').parse::<u16>() {
                Ok(v) => self.size = v,
                Err(_) => return false,
            },
            "weight" => match Weight::parse(value) {
                Some(w) => self.weight = w,
                None => return false,
            },
            "spacing" => match value.trim_end_matches('%').parse::<i8>() {
                Ok(v) => self.spacing = v,
                Err(_) => return false,
            },
            "kerning" => self.kerning = matches!(value, "on" | "true" | "1"),
            _ => return false,
        }
        *self = self.clamped();
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(s: &str) -> Typography {
        serde_json::from_str(s).unwrap()
    }

    #[test]
    fn what_was_kept_at_the_old_default_is_the_new_one() {
        let t = Typography::default();
        assert_eq!((t.face, t.size, t.weight, t.scale()), (Face::Satoshi, 100, Weight::Regular, 1.05));
        for old in ["{}", r#"{"face":"system","weight":"regular"}"#, r#"{"face":"system","size":100,"weight":"regular"}"#] {
            assert_eq!(read(old), t, "{old}");
        }
        assert_eq!(read(r#"{"face":"satoshi","size":105,"weight":"regular"}"#), t);
    }

    #[test]
    fn what_was_changed_keeps_its_face_and_its_size() {
        for old in (80..=140u16).step_by(5) {
            let t = read(&format!(r#"{{"face":"karma","size":{old},"weight":"regular"}}"#));
            assert_eq!(t.face, Face::Karma);
            assert!((t.scale() - f32::from(old) / 100.0).abs() < 0.006, "{old} %: {t:?}");
        }
        let sizes = [80, 95, 100, 105, 115, 120, 140].map(|s| read(&format!(r#"{{"face":"system","size":{s},"weight":"medium"}}"#)).size);
        assert_eq!(sizes, [76, 90, 95, 100, 110, 114, 133]);
        // A weight alone was a change too: the typeface and the size of then stay.
        assert_eq!(read(r#"{"face":"system","weight":"medium"}"#), Typography { face: Face::System, size: 95, weight: Weight::Medium, ..Typography::default() });
    }

    #[test]
    fn it_is_carried_over_once() {
        let system = Typography { face: Face::System, ..Typography::default() };
        let small = read(r#"{"face":"sora","size":100}"#);
        for t in [system, small, Typography::default()] {
            let once = read(&serde_json::to_string(&t).unwrap());
            assert_eq!(once, t);
            assert_eq!(read(&serde_json::to_string(&once).unwrap()), t);
        }
    }

    #[test]
    fn every_face_reads_back_by_its_name() {
        for face in Face::ALL {
            let t = Typography { face, ..Typography::default() };
            assert_eq!(serde_json::from_str::<Typography>(&serde_json::to_string(&t).unwrap()).unwrap(), t);
            assert_eq!(Face::parse(&face.label().replace(" + ", "+").replace(' ', "-")), Some(face));
        }
    }

    #[test]
    fn prefs_round_trip() {
        let t = Typography { face: Face::ClashQuicksand, size: 120, weight: Weight::Medium, spacing: 4, kerning: true };
        let s = serde_json::to_string(&t).unwrap();
        assert_eq!(serde_json::from_str::<Typography>(&s).unwrap(), t);
    }

    #[test]
    fn sizes_step_and_clamp() {
        let mut t = Typography::default();
        for _ in 0..20 {
            t = t.stepped(true);
        }
        assert_eq!(t.size, SIZE_MAX);
        for _ in 0..30 {
            t = t.stepped(false);
        }
        assert_eq!(t.size, SIZE_MIN);
        assert_eq!(Typography { size: 0, spacing: -100, ..t }.clamped().size, SIZE_MIN);
        assert_eq!(Typography { size: u16::MAX, ..t }.clamped().size, SIZE_MAX);
        // From between two steps (a size carried over): to the next one.
        assert_eq!([true, false].map(|up| Typography { size: 114, ..t }.stepped(up).size), [115, 110]);
        assert_eq!([true, false].map(|up| Typography { size: 100, ..t }.stepped(up).size), [105, 95]);
        assert_eq!(Typography { spacing: 100, ..t }.clamped().spacing, SPACING_MAX);
    }

    #[test]
    fn look_steps_set_each_value() {
        let mut t = Typography::default();
        for (k, v) in [("font", "quicksand"), ("size", "120"), ("weight", "medium"), ("spacing", "4"), ("kerning", "on")] {
            assert!(t.set(k, v), "{k}={v}");
        }
        assert_eq!(t, Typography { face: Face::Quicksand, size: 120, weight: Weight::Medium, spacing: 4, kerning: true });
        assert!(!t.set("font", "comic"));
        assert!(!t.set("colour", "red"));
    }
}
