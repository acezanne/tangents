//! Wrap-around drawing (see `app::wrap_draw`): a shape drawn on past the arrangement's end is
//! wrapped round to its start, in the form "make this the 1" keeps a shape across the loop's
//! cut (`model::rotate::turned_shapes`).
//!
//! A shape drawn by hand (a curve, a stroke, a line, steps) stays **one shape that goes round**
//! (`Shape::wrap`): as drawn, standing out past the end; what lies past the end plays and
//! shows from the start on (see `render::turns_of`), so it is selected, moved and edited as
//! the one shape it is, its note handles on both parts ([`round`]).
//!
//! A made shape (a wave, a block chord, a distorted one), a modulation curve and a shape a
//! physics tangent plays keep the older form ([`wrapped`]): the shape as drawn and a copy one
//! arrangement earlier, each playing only its own side (a shape plays only inside the
//! arrangement), in a group of their own. Pure arithmetic, in beats.

use crate::model::shapes::Shape;

/// How far past the end a stroke may go: one more arrangement (beats, from the start).
pub fn limit(len: f64) -> f64 {
    2.0 * len
}

/// Whether `shape` can go round as the one shape it is (see the module notes).
pub fn goes_round(shape: &Shape) -> bool {
    !shape.is_made() && shape.block.is_none() && !shape.mod_curve && shape.tangents.is_empty()
}

/// `shape` (its time span `span`, as it plays) in an arrangement `len` beats long, as one shape
/// that goes round: moved by whole arrangements so that it starts inside, and marked as going
/// round where it then crosses the end (not otherwise: it lies inside).
pub fn round(shape: &Shape, span: (f64, f64), len: f64) -> Shape {
    const EPS: f64 = 1e-9;
    if len <= EPS {
        return shape.clone();
    }
    let (t0, t1) = span;
    // Ending on the end exactly: inside, not a turn on.
    let by = if t1 <= len + EPS && t0 >= -EPS { 0.0 } else { -((t0 + EPS) / len).floor() * len };
    let moved = if by == 0.0 { shape.clone() } else { shape.shifted(by, 0.0) };
    Shape { wrap: t1 + by > len + EPS, ..moved }
}

/// `shape` (its time span `span`, as it plays) drawn in an arrangement `len` beats long, wrapped:
/// itself where it lies inside; itself and a copy `len` earlier where it crosses the end; only
/// the copy where it lies wholly past the end.
pub fn wrapped(shape: &Shape, span: (f64, f64), len: f64) -> Vec<Shape> {
    const EPS: f64 = 1e-9;
    let (t0, t1) = span;
    if len <= EPS || t1 <= len + EPS {
        return vec![shape.clone()];
    }
    if t0 >= len - EPS {
        return vec![shape.shifted(-len, 0.0)];
    }
    vec![shape.clone(), shape.shifted(-len, 0.0)]
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::shapes::{Anchor, Pt};

    fn line(a: f64, b: f64) -> Shape {
        Shape::new(0, vec![Anchor::corner(Pt::new(a, 0.0)), Anchor::corner(Pt::new(b, 4.0))])
    }

    fn spans(v: &[Shape]) -> Vec<(f64, f64)> {
        v.iter().map(|s| s.bounds().map(|b| (b.0, b.1)).unwrap()).collect()
    }

    #[test]
    fn inside_stays_across_the_end_is_kept_and_copied_past_it_moves() {
        assert_eq!(spans(&wrapped(&line(1.0, 7.0), (1.0, 7.0), 8.0)), vec![(1.0, 7.0)]);
        assert_eq!(spans(&wrapped(&line(1.0, 8.0), (1.0, 8.0), 8.0)), vec![(1.0, 8.0)], "to the end: inside");
        assert_eq!(spans(&wrapped(&line(6.0, 10.0), (6.0, 10.0), 8.0)), vec![(6.0, 10.0), (-2.0, 2.0)]);
        assert_eq!(spans(&wrapped(&line(9.0, 12.0), (9.0, 12.0), 8.0)), vec![(1.0, 4.0)]);
        assert_eq!(limit(8.0), 16.0);
        // By hand: one shape that goes round, starting inside.
        let one = |a: f64, b: f64| {
            let s = round(&line(a, b), (a, b), 8.0);
            (s.bounds().map(|x| (x.0, x.1)).unwrap(), s.wrap)
        };
        assert_eq!(one(1.0, 7.0), ((1.0, 7.0), false));
        assert_eq!(one(1.0, 8.0), ((1.0, 8.0), false), "to the end: inside");
        assert_eq!(one(6.0, 10.0), ((6.0, 10.0), true));
        assert_eq!(one(9.0, 12.0), ((1.0, 4.0), false), "wholly past the end: at the start");
        assert_eq!(one(-2.0, 2.0), ((6.0, 10.0), true), "across the start: the same shape");
        assert_eq!(one(15.0, 18.0), ((7.0, 10.0), true));
        assert!(!goes_round(&Shape { mod_curve: true, ..line(0.0, 1.0) }));
    }
}
