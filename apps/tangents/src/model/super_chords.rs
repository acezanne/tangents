//! The super matrix's chords (the app side is `app::super_matrix`): twelve roots by fifths from
//! the key's tonic, under each a chord of every quality in [`QUALITIES`]. Pure, unit tested.
//!
//! A chord all of whose notes are in the key's scale is one of the key's and shifts along it, as
//! the chord panel's do. One from outside brings a scale of its own (see `chords::off`), by its
//! quality ([`Quality::mode`]).

use super::chords::{Abs, Implied, Kind};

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

/// The twelve roots by fifths from `tonic`.
pub fn columns(tonic: u8) -> [u8; 12] {
    std::array::from_fn(|i| ((usize::from(tonic % 12) + 7 * i) % 12) as u8)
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
        assert_eq!(columns(0), [0, 7, 2, 9, 4, 11, 6, 1, 8, 3, 10, 5]);
        assert_eq!(columns(9)[..4], [9, 4, 11, 6]);
        for t in 0..12 {
            let mut c = columns(t);
            c.sort_unstable();
            assert_eq!(c, std::array::from_fn(|i| i as u8));
        }
    }

    #[test]
    fn the_keys_chords_are_told_from_the_others() {
        let lit = pitch_classes(0, "major");
        let inside = |label: &str| -> Vec<u8> {
            let k = QUALITIES.iter().find(|k| k.label == label).unwrap();
            columns(0).into_iter().filter(|r| chord(*r, k, &lit).implied.is_none()).collect()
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
