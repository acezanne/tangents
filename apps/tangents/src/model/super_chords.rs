//! The super matrix's chords (the app side is `app::super_matrix`): twelve roots by fifths from
//! the key's tonic, under each a chord of every quality in [`QUALITIES`]. Pure, unit tested.
//!
//! A chord all of whose notes are in the key's scale is one of the key's and shifts along it, as
//! the chord panel's do. One from outside brings a scale of its own (see `chords::off`), by its
//! quality ([`Quality::mode`]).

use super::chords::{Abs, Implied, Kind, Scale};
use serde::{Deserialize, Serialize};

/// A chord quality: its row's label, its kind, its stack above the root, the mode it brings.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Quality {
    pub label: &'static str,
    pub kind: Kind,
    pub stack: &'static [u8],
    pub mode: &'static str,
}

const fn q(label: &'static str, kind: Kind, stack: &'static [u8], mode: &'static str) -> Quality {
    Quality { label, kind, stack, mode }
}

/// The rows, top to bottom.
pub const QUALITIES: [Quality; 23] = [
    q("major", Kind::Triad, &[0, 4, 7], "lydian"),
    q("minor", Kind::Triad, &[0, 3, 7], "dorian"),
    q("dim", Kind::Triad, &[0, 3, 6], "locrian"),
    q("aug", Kind::Triad, &[0, 4, 8], "lydian augmented"),
    q("sus2", Kind::Sus2, &[0, 2, 7], "mixolydian"),
    q("sus4", Kind::Sus4, &[0, 5, 7], "mixolydian"),
    q("5", Kind::Fifth, &[0, 7], "mixolydian"),
    q("6", Kind::Triad, &[0, 4, 7, 9], "lydian"),
    q("m6", Kind::Triad, &[0, 3, 7, 9], "dorian"),
    q("7", Kind::Seventh, &[0, 4, 7, 10], "mixolydian"),
    q("maj7", Kind::Seventh, &[0, 4, 7, 11], "lydian"),
    q("m7", Kind::Seventh, &[0, 3, 7, 10], "dorian"),
    q("m(maj7)", Kind::Seventh, &[0, 3, 7, 11], "melodic minor"),
    q("m7b5", Kind::Seventh, &[0, 3, 6, 10], "locrian"),
    q("dim7", Kind::Seventh, &[0, 3, 6, 9], "locrian bb7"),
    q("9", Kind::Ninth, &[0, 4, 7, 10, 2], "mixolydian"),
    q("maj9", Kind::Ninth, &[0, 4, 7, 11, 2], "lydian"),
    q("m9", Kind::Ninth, &[0, 3, 7, 10, 2], "dorian"),
    q("11", Kind::Eleventh, &[0, 4, 7, 10, 2, 5], "mixolydian"),
    q("13", Kind::Thirteenth, &[0, 4, 7, 10, 2, 5, 9], "mixolydian"),
    q("add9", Kind::Triad, &[0, 4, 7, 2], "lydian"),
    q("quartal", Kind::Quartal, &[0, 5, 10], "mixolydian"),
    q("cluster", Kind::Cluster, &[0, 2, 4], "mixolydian"),
];

/// The twelve roots from `tonic`, or from c (`absolute`): by fifths, or up by semitones
/// (`chromatic`).
pub fn columns(tonic: u8, chromatic: bool, absolute: bool) -> [u8; 12] {
    let step = if chromatic { 1 } else { 7 };
    let first = if absolute { 0 } else { usize::from(tonic % 12) };
    std::array::from_fn(|i| ((first + step * i) % 12) as u8)
}

/// The degree of `scale` a column on `root` is, and whether it is one of the scale's own: these
/// as the chord lane writes them ([`Scale::numeral`]), the roots between them by the degree they
/// alter ("bII", "#iv"; in scales of seven notes). None in a scale that repeats within the
/// octave (chromatic, whole tone, diminished …): its degrees are all alike.
pub fn degree(scale: &Scale, root: u8) -> Option<(String, bool)> {
    const ROMAN: [&str; 7] = ["I", "II", "III", "IV", "V", "VI", "VII"];
    let n = scale.len();
    let place = |pc: u8| (0..n).find(|d| scale.pc(*d as i64) == pc % 12);
    if (1..12).any(|t| (0..n).all(|d| place(scale.pc(d as i64) + t).is_some())) {
        return None;
    }
    if let Some(d) = place(root) {
        return Some((scale.numeral(d), true));
    }
    if n != ROMAN.len() {
        return None;
    }
    let flat = || place(root + 1).map(|d| format!("b{}", ROMAN[d]));
    let sharp = || place(root + 11).map(|d| format!("#{}", ROMAN[d].to_lowercase()));
    // By its distance over the tonic, the way it is usually written.
    let words = match (root + 12 - scale.root) % 12 {
        1 | 3 | 5 | 8 | 10 => flat().or_else(sharp),
        _ => sharp().or_else(flat),
    };
    words.map(|w| (w, false))
}

/// The weights a bright cell's names can have (offered are those the typeface has: see
/// `ui::theme::weights`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum NameWeight {
    Light,
    Regular,
    Medium,
    Semibold,
    Bold,
}

impl NameWeight {
    pub const ALL: [NameWeight; 5] = [NameWeight::Light, NameWeight::Regular, NameWeight::Medium, NameWeight::Semibold, NameWeight::Bold];

    pub fn label(self) -> &'static str {
        match self {
            NameWeight::Light => "light",
            NameWeight::Regular => "regular",
            NameWeight::Medium => "medium",
            NameWeight::Semibold => "semibold",
            NameWeight::Bold => "bold",
        }
    }
}

/// The chord sheet's display options (kept in the prefs): its side panel, its columns' order,
/// and what only its bright cells take (see `app::bright_block`). The shares are 0 … 1.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SheetLook {
    /// The side panel is open; its key's notes as tablature (else on a staff).
    pub panel: bool,
    pub tab: bool,
    /// The columns up by semitones, not by fifths.
    pub chromatic: bool,
    /// They begin at c, not at the key's root.
    pub absolute: bool,
    /// How strongly the chords from outside the scale are dimmed, and all of them.
    pub dim_by: f32,
    pub global_dim: f32,
    /// The names' size, a factor.
    pub font: f32,
    /// The root's name's weight, and the chord's (none: the app's labels').
    #[serde(skip_serializing_if = "Option::is_none")]
    pub root_weight: Option<NameWeight>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name_weight: Option<NameWeight>,
    /// The names in `ink` ("#rrggbb"), not in black or white by their ground.
    pub ink_fixed: bool,
    pub ink: String,
    /// How much a chord's complexity darkens its root's block, and its mixed colour.
    pub root_shade: f32,
    pub mix_shade: f32,
}

impl Default for SheetLook {
    fn default() -> SheetLook {
        SheetLook {
            panel: false,
            tab: false,
            chromatic: false,
            absolute: false,
            dim_by: 0.5,
            global_dim: 0.0,
            font: 1.0,
            root_weight: None,
            name_weight: None,
            ink_fixed: false,
            ink: "#ffffff".into(),
            root_shade: 0.2,
            mix_shade: 0.0,
        }
    }
}

/// The display options that are a slider.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Knob {
    DimBy,
    GlobalDim,
    Font,
    RootShade,
    MixShade,
}

impl Knob {
    pub const ALL: [Knob; 5] = [Knob::DimBy, Knob::GlobalDim, Knob::Font, Knob::RootShade, Knob::MixShade];

    pub fn range(self) -> (f32, f32) {
        if self == Knob::Font { (0.7, 2.0) } else { (0.0, 1.0) }
    }
}

impl SheetLook {
    pub fn is_default(&self) -> bool {
        *self == SheetLook::default()
    }

    pub fn get(&self, k: Knob) -> f32 {
        match k {
            Knob::DimBy => self.dim_by,
            Knob::GlobalDim => self.global_dim,
            Knob::Font => self.font,
            Knob::RootShade => self.root_shade,
            Knob::MixShade => self.mix_shade,
        }
    }

    /// Slider `k` at `v`, kept in its range.
    pub fn set(&mut self, k: Knob, v: f32) {
        let (lo, hi) = k.range();
        let v = if v.is_finite() { v.clamp(lo, hi) } else { SheetLook::default().get(k) };
        *match k {
            Knob::DimBy => &mut self.dim_by,
            Knob::GlobalDim => &mut self.global_dim,
            Knob::Font => &mut self.font,
            Knob::RootShade => &mut self.root_shade,
            Knob::MixShade => &mut self.mix_shade,
        } = v;
    }

    /// As read from the prefs: every slider in its range.
    pub fn checked(mut self) -> SheetLook {
        for k in Knob::ALL {
            self.set(k, self.get(k));
        }
        self
    }
}

/// How much of `a` is in the scale of pitch classes `lit`: the share of its notes, 0 … 1.
pub fn share(a: &Abs, lit: &[bool; 12]) -> f32 {
    let full = a.full();
    full.iter().filter(|pc| lit[usize::from(**pc % 12)]).count() as f32 / full.len().max(1) as f32
}

/// The chord of quality `k` on `root` in a key of pitch classes `lit` (see the module's words).
pub fn chord(root: u8, k: &Quality, lit: &[bool; 12]) -> Abs {
    let a = Abs { root: root % 12, kind: k.kind, stack: k.stack.to_vec(), implied: None };
    if share(&a, lit) >= 1.0 { a } else { Abs { implied: Some(Implied::of(root, k.mode)), ..a } }
}

#[cfg(test)]
mod tests {
    use super::super::scales::{pitch_classes, steps};
    use super::*;

    #[test]
    fn the_columns_go_round_the_fifths_from_the_tonic() {
        assert_eq!(columns(0, false, false), [0, 7, 2, 9, 4, 11, 6, 1, 8, 3, 10, 5]);
        assert_eq!(columns(9, false, false)[..4], [9, 4, 11, 6]);
        assert_eq!(columns(9, true, false), [9, 10, 11, 0, 1, 2, 3, 4, 5, 6, 7, 8]);
        assert_eq!(columns(9, false, true), columns(0, false, false));
        assert_eq!(columns(9, true, true), std::array::from_fn(|i| i as u8));
        for t in 0..12 {
            let mut c = columns(t, t % 2 == 0, t % 3 == 0);
            c.sort_unstable();
            assert_eq!(c, std::array::from_fn(|i| i as u8));
        }
    }

    #[test]
    fn the_columns_degrees_are_the_lanes_numerals_and_the_altered_ones_between() {
        let all = |root: u8, mode: &str| -> Vec<String> {
            let s = Scale::of(root, mode).unwrap();
            columns(root, true, false).into_iter().map(|r| degree(&s, r).map_or_else(|| "-".into(), |(w, own)| if own { w } else { format!("({w})") })).collect()
        };
        assert_eq!(all(7, "major"), ["I", "(bII)", "ii", "(bIII)", "iii", "IV", "(#iv)", "V", "(bVI)", "vi", "(bVII)", "vii°"]);
        assert_eq!(all(9, "minor"), ["i", "(bII)", "ii°", "III", "(#iii)", "iv", "(#iv)", "v", "VI", "(#vi)", "VII", "(#vii)"]);
        assert_eq!(all(0, "major pentatonic"), ["I", "-", "II", "-", "III", "-", "-", "IV", "-", "V", "-", "-"]);
        for mode in ["chromatic", "whole tone"] {
            assert!(all(0, mode).iter().all(|w| w == "-"), "{mode}");
        }
    }

    #[test]
    fn the_keys_chords_are_told_from_the_others() {
        let lit = pitch_classes(0, "major");
        let inside = |label: &str| -> Vec<u8> {
            let k = QUALITIES.iter().find(|k| k.label == label).unwrap();
            columns(0, false, false).into_iter().filter(|r| chord(*r, k, &lit).implied.is_none()).collect()
        };
        assert_eq!(inside("major"), [0, 7, 5]);
        assert_eq!(inside("minor"), [2, 9, 4]);
        assert_eq!(inside("dim"), [11]);
        assert_eq!(inside("7"), [7]);
        assert!(inside("aug").is_empty() && inside("dim7").is_empty());
        let e7 = chord(4, &QUALITIES[9], &lit);
        assert_eq!((share(&e7, &lit), e7.implied), (0.75, Some(Implied::of(4, "mixolydian"))));
    }

    #[test]
    fn every_quality_is_named_and_in_the_scale_it_brings() {
        for k in QUALITIES {
            let s = steps(k.mode).unwrap_or_else(|| panic!("{} is a scale", k.mode));
            assert!(k.stack.iter().all(|t| s.contains(t)), "{} in {}", k.label, k.mode);
            let a = Abs { root: 0, kind: k.kind, stack: k.stack.to_vec(), implied: None };
            assert_eq!(a.name().is_none(), matches!(k.kind, Kind::Quartal | Kind::Cluster), "{}", k.label);
        }
    }
}
