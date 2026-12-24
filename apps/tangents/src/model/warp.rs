//! Time warp, the pure side: a drawn curve as the offsets the mix plays by (see
//! `soundcraft_mix::Warps`, which holds the mapping itself), the shuffle's shape, and how an
//! offset reads.
//!
//! The curve's middle is on the grid, up is late, down is early; its top and bottom are half a
//! step of the track's grid either way.

use crate::model::matrix::{Standard, Strokes, value_at};
use crate::model::shapes::{Anchor, Pt, Shape};
use soundcraft_mix::WarpCurve;
use soundcraft_time::TICKS_PER_QUARTER;

/// The shuffle's percentages: where in its 8th the second 16th sounds.
pub const STRAIGHT: f32 = 50.0;
pub const FULL: f32 = 75.0;
/// The curve is read this often (ticks), and on every grid line.
const EVERY: i64 = 20;
/// Offsets under this (ticks) are none.
const NONE: f64 = 0.01;

/// A curve as drawn, and all it takes to play it.
#[derive(Clone, Debug, PartialEq)]
pub struct Drawn {
    pub strokes: Vec<Shape>,
    /// How long a pass of it is and where one starts (ticks).
    pub unit: f64,
    pub start: f64,
    /// Its row's own mapping and range.
    pub map: (Standard, f32, f32),
    /// Half a grid step (ticks): the offset at the top.
    pub half: f64,
    pub steps: crate::model::grid::Steps,
}

impl Drawn {
    /// The offsets over an arrangement `total` ticks long. A jump in the curve belongs to what
    /// comes after it: a note on a grid line where it steps up is up.
    pub fn curve(&self, total: i64) -> WarpCurve {
        let mut at: Vec<i64> = (0..=total / EVERY).map(|k| k * EVERY).collect();
        at.extend((0..).map(|k| self.steps.at(k)).take_while(|t| *t < total));
        at.push(total);
        at.sort_unstable();
        at.dedup();
        let s = Strokes::new(&self.strokes);
        let (unit, eps) = (self.unit.max(1.0), NONE / self.unit.max(1.0));
        let (st, lo, hi) = self.map;
        let read = |p: f64| value_at(&s, p).map_or(0.5, |v| v.clamp(0.0, 1.0));
        WarpCurve::new(at.into_iter().map(|t| {
            let x = (t as f64 - self.start) / unit;
            // (The very end is the end of the last pass, not the start of another.)
            let p = if t == total && x > 0.0 && x.fract() == 0.0 { 1.0 } else { x.rem_euclid(1.0) };
            let (v, after) = (read(p), read((p + eps).min(1.0)));
            let v = if (after - v).abs() > 1e-3 { after } else { v };
            let v = f64::from(lo + st.apply(v as f32) * (hi - lo));
            let off = (v - 0.5) * 2.0 * self.half;
            (t, if off.abs() < NONE { 0.0 } else { off as f32 })
        }))
    }
}

/// The classic shuffle at `percent` ([`STRAIGHT`] … [`FULL`]) over an arrangement `total` ticks
/// long: the second 16th of every 8th late, the 8ths where they are, straight between them; a
/// stroke a bar of `bar` ticks. `half`: the offset at the top; what does not fit under it stays
/// at the top.
pub fn shuffle(percent: f32, half: f64, (bar, total): (i64, i64)) -> Vec<Shape> {
    let (eighth, total) = (TICKS_PER_QUARTER / 2, total.max(1));
    let late = f64::from(percent.clamp(STRAIGHT, FULL) - STRAIGHT) / 100.0 * eighth as f64;
    let up = 0.5 + (late / (2.0 * half.max(1.0))).min(0.5);
    let point = |t: i64| Anchor::corner(Pt::new(t as f64 / total as f64, if t % eighth == 0 { 0.5 } else { up }));
    let step = eighth / 2;
    let ends = (0..).map(|k| k * bar.max(eighth)).take_while(|t| *t < total);
    ends.map(|a| {
        let b = (a + bar.max(eighth)).min(total);
        Shape::new(0, (0..=(b - a) / step).map(|k| point(a + k * step)).collect())
    })
    .collect()
}

/// The most the shuffle can be under `half` (percent).
pub fn most(half: f64) -> f32 {
    (STRAIGHT + (half / (TICKS_PER_QUARTER / 2) as f64 * 100.0) as f32).min(FULL)
}

/// Offset `ms` in words: "on the grid", "+12.5 ms late".
pub fn words(ms: f64) -> String {
    let ms = (ms * 10.0).round() / 10.0;
    if ms == 0.0 { "on the grid".into() } else { crate::model::timing::words(Some(ms)) }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::auto_tabs::flat;
    use crate::model::grid::Grid;

    const BAR: i64 = 4 * TICKS_PER_QUARTER;

    fn drawn(strokes: Vec<Shape>, den: u32) -> Drawn {
        let steps = Grid { den, triplet: false }.steps_in(BAR);
        let total = (4 * BAR) as f64;
        Drawn { strokes, unit: total, start: 0.0, map: (Standard::default(), 0.0, 1.0), half: BAR as f64 / f64::from(den) / 2.0, steps }
    }

    #[test]
    fn a_flat_curve_in_the_middle_is_no_warp_and_its_ends_are_half_a_step() {
        assert!(drawn(flat(0.5), 16).curve(4 * BAR).is_flat());
        assert!(drawn(Vec::new(), 16).curve(4 * BAR).is_flat(), "nothing drawn");
        assert_eq!(drawn(flat(1.0), 16).curve(4 * BAR).at(500.0), 120.0, "up is late");
        assert_eq!(drawn(flat(0.0), 8).curve(4 * BAR).at(500.0), -240.0);
    }

    #[test]
    fn the_shuffle_delays_every_second_sixteenth_whatever_the_grid() {
        for (percent, late) in [(50.0, 0.0), (66.0, 76.8), (75.0, 120.0)] {
            for den in [8, 16] {
                let c = drawn(shuffle(percent, BAR as f64 / f64::from(den) / 2.0, (BAR, 4 * BAR)), den).curve(4 * BAR);
                for k in 0..64 {
                    let want = if k % 2 == 1 { late } else { 0.0 };
                    let got = c.at((k * 240) as f64);
                    assert!((got - want).abs() < 0.02, "{percent} % on 1/{den}, sixteenth {k}: {got}");
                }
            }
        }
        assert_eq!((most(120.0), most(60.0)), (FULL, 62.5), "a 1/32 grid's half step holds 62.5 %");
    }

    #[test]
    fn a_jump_on_a_grid_line_is_the_lines() {
        let at = |t: i64, d: f64| Anchor::corner(Pt::new(t as f64 / (4 * BAR) as f64, d));
        let step = Shape::new(0, vec![at(0, 0.0), at(480, 0.0), at(480, 1.0), at(4 * BAR, 1.0)]);
        let c = drawn(vec![step], 16).curve(4 * BAR);
        assert_eq!((c.at(240.0), c.at(480.0), c.at(720.0)), (-120.0, 120.0, 120.0));
    }

    #[test]
    fn offsets_read_as_late_early_or_on_the_grid() {
        assert_eq!([words(0.0), words(12.5), words(-4.0)], ["on the grid", "+12.5 ms late", "\u{2212}4 ms early"]);
    }
}
