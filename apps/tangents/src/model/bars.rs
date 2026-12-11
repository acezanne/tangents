//! The arrangement's length controls, right of the canvas and the piano roll: "+1", "×2", "/2"
//! and "−1" under a small "bars" label, and the pure side of what they do to the shapes, the
//! matrix's curves and the rendered notes' details (the app does the rest, `app::bars`).
//!
//! - **+1** adds a bar that copies the last one.
//! - **×2** doubles the length and copies everything in the first half into the second, so the
//!   doubled arrangement plays as the old one twice. Disabled when it would pass [`MAX_BARS`].
//! - **/2** halves the length and keeps the first half; what starts in the second half is
//!   removed, as "−1" removes what starts in the bar it takes away. Disabled at one bar and at
//!   odd counts (half of an odd count is not a whole number of bars).
//! - **−1** takes the last bar away. Disabled at one bar.

use crate::model::matrix::{Strokes, value_at};
use crate::model::settings::Detail;
use crate::model::shapes::{Anchor, Pt, Shape};

/// The longest arrangement, in bars.
pub const MAX_BARS: i64 = 999;

/// One of the four length buttons.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum BarStep {
    Add,
    Double,
    Halve,
    Remove,
}

impl BarStep {
    /// Top to bottom.
    pub const ALL: [BarStep; 4] = [BarStep::Add, BarStep::Double, BarStep::Halve, BarStep::Remove];

    /// The button's text.
    pub fn glyph(self) -> &'static str {
        match self {
            BarStep::Add => "+1",
            BarStep::Double => "×2",
            BarStep::Halve => "/2",
            BarStep::Remove => "−1",
        }
    }

    /// What it does, in plain words (its tooltip).
    pub fn hint(self) -> &'static str {
        match self {
            BarStep::Add => "add a bar, a copy of the last",
            BarStep::Double => "double the length, everything copied",
            BarStep::Halve => "halve the length, keep the first half",
            BarStep::Remove => "remove the last bar",
        }
    }

    /// Why it cannot be done at `bars` bars, or none when it can.
    pub fn refusal(self, bars: i64) -> Option<&'static str> {
        match self {
            BarStep::Add if bars >= MAX_BARS => Some("999 bars is the most"),
            BarStep::Double if bars * 2 > MAX_BARS => Some("doubled it would pass 999 bars"),
            BarStep::Halve if bars <= 1 => Some("one bar is the least"),
            BarStep::Halve if bars % 2 != 0 => Some("an odd number of bars does not halve"),
            BarStep::Remove if bars <= 1 => Some("one bar is the least"),
            _ => None,
        }
    }

    /// The bar count after it (unchecked).
    pub fn bars_after(self, bars: i64) -> i64 {
        match self {
            BarStep::Add => bars + 1,
            BarStep::Double => bars * 2,
            BarStep::Halve => bars / 2,
            BarStep::Remove => bars - 1,
        }
    }
}

/// Where a shape starts (beats), none for an empty one.
fn start_of(s: &Shape) -> Option<f64> {
    s.bounds().map(|b| b.0)
}

/// The canvas shapes after "×2" on an arrangement `end` beats long: every shape that starts in
/// it is copied `end` later, whole, with everything it carries (its instrument, wave, envelope);
/// the copies come after the shapes, so the old ones keep their places. A shape that starts at or
/// past the end (none is shown there) moves `end` later, so it stays past the new end.
pub fn doubled_shapes(shapes: &[Shape], end: f64) -> Vec<Shape> {
    let inside = |s: &Shape| start_of(s).is_some_and(|t| t < end - 1e-9);
    let mut out: Vec<Shape> = shapes.iter().map(|s| if inside(s) || start_of(s).is_none() { s.clone() } else { s.shifted(end, 0.0) }).collect();
    out.extend(shapes.iter().filter(|s| inside(s)).map(|s| s.shifted(end, 0.0)));
    out
}

/// The canvas shapes after the arrangement is cut to `end` beats ("−1", "/2"): the shapes that
/// start at or past it go (an undo brings them back); a shape that starts before it stays whole.
pub fn cut_shapes(shapes: &[Shape], end: f64) -> Vec<Shape> {
    shapes.iter().filter(|s| start_of(s).is_none_or(|t| t < end - 1e-9)).cloned().collect()
}

/// Stroke `s` in curve space with its time scaled by `k` and moved by `off` (a plain stroke:
/// its points as they are, any generator gone; handles scale with the time).
fn retimed(s: &Shape, k: f64, off: f64) -> Shape {
    let t = |p: Pt| Pt::new(p.t * k, p.d);
    let anchors = s.anchors.iter().map(|a| Anchor { at: Pt::new(a.at.t * k + off, a.at.d), h_in: a.h_in.map(t), h_out: a.h_out.map(t) }).collect();
    Shape::new(s.inst, anchors)
}

/// A matrix curve's strokes after "×2". A curve spans one pass of the arrangement (`t` 0…1), so
/// the doubled pass holds it twice: squeezed into each half. Where the curve starts later than
/// the pass (it holds its first value until its first stroke), a flat stroke at that value fills
/// the second half's start, as the wrap did before. At any speed the row then plays as it did.
/// Strokes that start past the pass (never heard) go.
pub fn doubled_strokes(strokes: &[Shape]) -> Vec<Shape> {
    let kept: Vec<&Shape> = strokes.iter().filter(|s| start_of(s).is_some_and(|t| t < 1.0)).collect();
    if kept.is_empty() {
        return Vec::new();
    }
    let all: Vec<Shape> = kept.iter().map(|s| (*s).clone()).collect();
    let curve = Strokes::new(&all);
    let first = kept.iter().filter_map(|s| start_of(s)).fold(f64::INFINITY, f64::min);
    let (head, tail) = (value_at(&curve, 0.0), value_at(&curve, 1.0));
    let mut out: Vec<Shape> = kept.iter().map(|s| retimed(s, 0.5, 0.0)).collect();
    if let (Some(v), Some(end)) = (head, tail)
        && first > 1e-9
        && (v - end).abs() > 1e-9
    {
        let hold = [Anchor::corner(Pt::new(0.5, v)), Anchor::corner(Pt::new(0.5 + first / 2.0, v))];
        out.push(Shape::new(kept[0].inst, hold.to_vec()));
    }
    out.extend(kept.iter().map(|s| retimed(s, 0.5, 0.5)));
    out
}

/// A matrix curve's strokes after "/2": its first half spans the pass (stretched twice as
/// long); strokes that start in its second half go, as the arrangement's do.
pub fn halved_strokes(strokes: &[Shape]) -> Vec<Shape> {
    strokes.iter().filter(|s| start_of(s).is_some_and(|t| t < 0.5)).map(|s| retimed(s, 2.0, 0.0)).collect()
}

/// A track's rendered-note details after "×2" on an arrangement `end` ticks long: those on notes
/// that start in it are copied `end` later, onto the copied shapes' notes.
pub fn doubled_details(details: &[Detail], end: i64) -> Vec<Detail> {
    let mut out = details.to_vec();
    for d in details.iter().filter(|d| d.at().start < end) {
        let (mut at, mut key) = (d.at(), d.key());
        at.start += end;
        key.start += end;
        out.push(Detail::new(at, key, d.velocity()));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::matrix::curve_signal;
    use crate::model::notes::NoteKey;

    fn line(inst: usize, pts: &[(f64, f64)]) -> Shape {
        Shape::new(inst, pts.iter().map(|&(t, d)| Anchor::corner(Pt::new(t, d))).collect())
    }

    #[test]
    fn steps_refuse_at_their_limits() {
        assert_eq!(BarStep::Remove.refusal(1), Some("one bar is the least"));
        assert_eq!(BarStep::Halve.refusal(1), Some("one bar is the least"));
        assert!(BarStep::Halve.refusal(7).is_some(), "odd counts do not halve");
        assert_eq!(BarStep::Halve.refusal(8), None);
        assert_eq!(BarStep::Double.refusal(499), None);
        assert!(BarStep::Double.refusal(500).is_some());
        assert!(BarStep::Add.refusal(MAX_BARS).is_some());
        assert_eq!(BarStep::ALL.map(|s| s.bars_after(8)), [9, 16, 4, 7]);
        assert_eq!(BarStep::ALL.map(BarStep::glyph), ["+1", "×2", "/2", "−1"]);
    }

    #[test]
    fn shapes_double_cut_and_come_back() {
        let a = line(0, &[(0.0, 1.0), (3.0, 2.0)]);
        let b = line(1, &[(4.0, 0.0), (7.5, 3.0)]);
        let late = line(0, &[(9.0, 0.0), (10.0, 1.0)]);
        let d = doubled_shapes(&[a.clone(), b.clone(), late.clone()], 8.0);
        assert_eq!(d, vec![a.clone(), b.clone(), late.shifted(8.0, 0.0), a.shifted(8.0, 0.0), b.shifted(8.0, 0.0)]);
        assert_eq!(cut_shapes(&doubled_shapes(&[a.clone(), b.clone()], 8.0), 8.0), vec![a, b]);
    }

    #[test]
    fn a_doubled_curve_plays_twice_and_halves_back() {
        // Starts late (holds 0.2 first) and ends high: the wrap jumps back to 0.2.
        let c = vec![line(0, &[(0.25, 0.2), (0.75, 0.9)])];
        let d = doubled_strokes(&c);
        let (one, two) = (curve_signal(&c, 512), curve_signal(&d, 1024));
        for k in 0..1024 {
            assert!((two[k] - one[k % 512]).abs() < 0.01, "point {k}: {} vs {}", two[k], one[k % 512]);
        }
        assert_eq!(halved_strokes(&d), c, "×2 then /2 is the curve again");
        assert!(doubled_strokes(&[line(0, &[(1.2, 0.5), (1.4, 0.5)])]).is_empty(), "past the pass: never heard, gone");
    }

    #[test]
    fn details_follow_the_copies() {
        let at = NoteKey { pitch: 60, start: 0, length: 120 };
        let key = NoteKey { pitch: 60, start: 10, length: 100 };
        let d = doubled_details(&[Detail::new(at, key, 90)], 3840);
        assert_eq!(d.len(), 2);
        assert_eq!((d[1].at().start, d[1].key().start, d[1].velocity()), (3840, 3850, 90));
    }
}
