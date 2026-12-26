//! A shape's pulse: where its notes begin again.
//!
//! - **On note change** (the default): a held pitch is one held note; a new one begins where the
//!   pitch changes.
//! - **Fixed**: a note on every step of a grid (its track's, or one of its own).
//! - **Euclidean** ([`Euclid`]): `k` notes spread as evenly as can be over `n` steps of a bar
//!   (its bar line, wherever the shape starts, as every grid's cells): each note a step long, a
//!   rest on the steps between.
//!
//! It is a property of the shape (`Shape::per_step`, `Shape::grid`, `Shape::euclid`), read in one
//! place, `model::render`: what plays, shows its handles and bounces is the same.

use crate::model::grid::{Grid, Steps};
use crate::model::shapes::Shape;
use serde::{Deserialize, Serialize};

/// The most steps a bar of a euclidean pulse has.
pub const MOST: u8 = 32;

/// `k` notes over `n` steps of a bar.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Euclid {
    pub k: u8,
    pub n: u8,
}

/// The patterns the panel offers: the tresillo first, then ones that rub against a straight
/// four: the dense cinquillo, a septuplet's three, the bell's five in twelve, seven in sixteen, a
/// long bossa clave.
pub const PICKS: [Euclid; 6] =
    [Euclid { k: 3, n: 8 }, Euclid { k: 5, n: 8 }, Euclid { k: 3, n: 7 }, Euclid { k: 5, n: 12 }, Euclid { k: 7, n: 16 }, Euclid { k: 5, n: 16 }];

impl Euclid {
    /// Within its limits: 1 … [`MOST`] steps, 1 … as many notes.
    pub fn sane(self) -> Euclid {
        let n = self.n.clamp(1, MOST);
        Euclid { k: self.k.clamp(1, n), n }
    }

    /// `by` more (or fewer) notes, as many as there are steps at the most.
    pub fn notes(self, by: i8) -> Euclid {
        Euclid { k: self.k.saturating_add_signed(by), ..self }.sane()
    }

    /// `by` more (or fewer) steps; the notes never more than them.
    pub fn steps(self, by: i8) -> Euclid {
        Euclid { n: self.n.saturating_add_signed(by), ..self }.sane()
    }

    /// Its steps, a note on each that is on; the first always is.
    pub fn pattern(self) -> Vec<bool> {
        let e = self.sane();
        crate::pattern::engine::bjorklund(i64::from(e.k), i64::from(e.n))
    }

    /// Its steps in bars `bar` ticks long.
    pub fn steps_in(self, bar: i64) -> Steps {
        Steps { n: i64::from(self.sane().n), cycle: bar.max(1) }
    }

    /// "(3,8)".
    pub fn label(self) -> String {
        format!("({},{})", self.k, self.n)
    }
}

/// A shape's pulse (see the module notes).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Pulse {
    #[default]
    Change,
    /// Every step of a grid (none: its track's).
    Fixed(Option<Grid>),
    Euclid(Euclid),
}

impl Pulse {
    pub fn of(s: &Shape) -> Pulse {
        match (s.euclid, s.per_step) {
            (Some(e), _) => Pulse::Euclid(e.sane()),
            (None, true) => Pulse::Fixed(s.grid.as_deref().and_then(Grid::parse)),
            (None, false) => Pulse::Change,
        }
    }

    /// `s` with this pulse. On note change its notes are on its track's grid again.
    pub fn put(self, s: &mut Shape) {
        s.per_step = matches!(self, Pulse::Fixed(_));
        s.grid = if let Pulse::Fixed(g) = self { g.map(Grid::label) } else { None };
        s.euclid = if let Pulse::Euclid(e) = self { Some(e.sane()) } else { None };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn show(e: Euclid) -> String {
        e.pattern().iter().map(|b| if *b { 'x' } else { '.' }).collect()
    }

    #[test]
    fn the_patterns_are_euclids_and_start_on_the_bar_line() {
        assert_eq!(show(Euclid { k: 3, n: 8 }), "x..x..x.");
        assert_eq!(show(Euclid { k: 3, n: 7 }), "x.x.x..");
        assert_eq!(PICKS[0], Euclid { k: 3, n: 8 });
        for e in PICKS {
            let p = e.pattern();
            assert!(p[0] && p.len() == usize::from(e.n) && p.iter().filter(|b| **b).count() == usize::from(e.k), "{}", e.label());
        }
    }

    #[test]
    fn the_numbers_stay_within_their_limits() {
        let e = Euclid { k: 3, n: 4 };
        assert_eq!(e.notes(1).notes(1), Euclid { k: 4, n: 4 }, "no more notes than steps");
        assert_eq!(Euclid { k: 4, n: 4 }.steps(-1), Euclid { k: 3, n: 3 }, "the notes come down with them");
        assert_eq!(Euclid { k: 1, n: 1 }.notes(-1).steps(-1), Euclid { k: 1, n: 1 });
        assert_eq!(Euclid { k: 1, n: MOST }.steps(1).n, MOST);
        assert_eq!(Euclid { k: 0, n: 0 }.pattern(), vec![true], "a broken file's");
    }

    #[test]
    fn a_pulse_goes_onto_a_shape_and_an_old_shape_is_on_note_change() {
        let mut s: Shape = serde_json::from_str(r#"{"inst":0,"anchors":[]}"#).unwrap();
        assert_eq!(Pulse::of(&s), Pulse::Change);
        let plain = s.clone();
        let eighth = Grid { den: 8, triplet: false };
        for p in [Pulse::Fixed(None), Pulse::Fixed(Some(eighth)), Pulse::Euclid(PICKS[0]), Pulse::Change] {
            p.put(&mut s);
            assert_eq!(Pulse::of(&s), p);
            let back: Shape = serde_json::from_str(&serde_json::to_string(&s).unwrap()).unwrap();
            assert_eq!(Pulse::of(&back), p, "kept in the file");
            let mirrored = crate::model::transform::mirror_time(std::slice::from_ref(&s));
            assert!([&s.plain(), &s.reversed(), &mirrored[0]].iter().all(|m| Pulse::of(m) == p), "and when mirrored");
        }
        assert_eq!(s, plain);
        assert!(!serde_json::to_string(&s).unwrap().contains("euclid"));
    }
}
