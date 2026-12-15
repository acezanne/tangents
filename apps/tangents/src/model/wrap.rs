//! Wrap-around drawing (see `app::wrap_draw`): a shape drawn on past the arrangement's end is
//! wrapped round to its start, in the form "make this the 1" keeps a shape across the loop's
//! cut (`model::rotate::turned_shapes`): the shape as drawn, standing out past the end, and a
//! copy one arrangement earlier, standing out before the start. Each plays only its own side
//! (a shape plays only inside the arrangement), so together they play what the stroke would
//! with the arrangement looping under it. Pure arithmetic, in beats.

use crate::model::shapes::Shape;

/// How far past the end a stroke may go: one more arrangement (beats, from the start).
pub fn limit(len: f64) -> f64 {
    2.0 * len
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
    }
}
