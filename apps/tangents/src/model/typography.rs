//! The typography trial's choices as `prefs.json` keeps them (inside the theme): the typeface,
//! the text size, the base weight, letter spacing and kerning. Every default is today's look:
//! the system font at 100 %, regular, no extra spacing, text shaped as before (see `ui::fonts`
//! for how they are applied, and what the text engine does not offer).

use serde::{Deserialize, Serialize};

/// The typeface: the system's, or one of the trial fonts (see `ui::fonts`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Face {
    #[default]
    System,
    Quicksand,
    /// Clash Display for names and headings, Quicksand for the rest.
    ClashQuicksand,
    /// Clash Display everywhere.
    Clash,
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
pub const SIZE_MIN: u16 = 80;
pub const SIZE_MAX: u16 = 140;
pub const SIZE_STEP: u16 = 5;
/// Letter spacing's range, in percent of the font size.
pub const SPACING_MIN: i8 = -5;
pub const SPACING_MAX: i8 = 15;

fn hundred() -> u16 {
    100
}

fn is_hundred(v: &u16) -> bool {
    *v == 100
}

fn is_zero(v: &i8) -> bool {
    *v == 0
}

fn is_false(b: &bool) -> bool {
    !*b
}

/// The typography as kept.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Typography {
    #[serde(default)]
    pub face: Face,
    /// The text size in percent of today's (80 … 140, in steps of 5).
    #[serde(default = "hundred", skip_serializing_if = "is_hundred")]
    pub size: u16,
    #[serde(default)]
    pub weight: Weight,
    /// Letter spacing in percent of the font size (-5 … 15). Kept, not applied: the text engine
    /// as iced uses it does not take it (see `ui::fonts`).
    #[serde(default, skip_serializing_if = "is_zero")]
    pub spacing: i8,
    /// The fonts' own kerning (full text shaping); off is today's (see `ui::fonts`).
    #[serde(default, skip_serializing_if = "is_false")]
    pub kerning: bool,
}

impl Default for Typography {
    fn default() -> Self {
        Typography { face: Face::System, size: 100, weight: Weight::Regular, spacing: 0, kerning: false }
    }
}

impl Typography {
    pub fn is_default(&self) -> bool {
        *self == Typography::default()
    }

    /// The same, every value inside its range (a hand-edited prefs file may hold anything).
    pub fn clamped(self) -> Typography {
        let size = self.size.clamp(SIZE_MIN, SIZE_MAX);
        let size = SIZE_MIN + (size - SIZE_MIN + SIZE_STEP / 2) / SIZE_STEP * SIZE_STEP;
        Typography { size: size.min(SIZE_MAX), spacing: self.spacing.clamp(SPACING_MIN, SPACING_MAX), ..self }
    }

    /// The text size one step up (`up`) or down, within its range.
    pub fn stepped(self, up: bool) -> Typography {
        let size = if up { self.size.saturating_add(SIZE_STEP) } else { self.size.saturating_sub(SIZE_STEP) };
        Typography { size, ..self }.clamped()
    }

    /// The text size as a factor (1.0 at 100 %).
    pub fn scale(&self) -> f32 {
        f32::from(self.clamped().size) / 100.0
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

    #[test]
    fn the_defaults_are_todays_and_are_not_written() {
        let t = Typography::default();
        assert_eq!(t.scale(), 1.0);
        assert_eq!(serde_json::to_string(&t).unwrap(), r#"{"face":"system","weight":"regular"}"#);
        let back: Typography = serde_json::from_str("{}").unwrap();
        assert_eq!(back, t);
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
        assert_eq!(Typography { size: 103, ..t }.clamped().size, 105);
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
