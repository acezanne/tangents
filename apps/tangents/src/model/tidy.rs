//! A canvas shape smoothed or simplified, without losing the drawing: the shape keeps the
//! anchors it had (`base`) and the two amounts, and its anchors are made from them, so either
//! amount back at 0 gives the drawing back.
//!
//! - smooth (0 to 1): irons out the kinks and jitter of a hand, keeping the curve: up to
//!   [`KEEP`] its peaks and troughs stay where they are and as high (so the notes it plays
//!   hardly change), only what lies between them is evened out, more the higher; past that the
//!   whole curve flattens, progressively, to its broad sweep at 1. The ends always stay. See
//!   [`smoothed`].
//! - simplify (0 to 1): fewer points: those the path can do without within a tolerance (a share
//!   of the drawing's size, the higher the larger) go (Ramer–Douglas–Peucker); the ends stay.
//!
//! Simplified first, then smoothed. Once its points are edited some other way (dragged, moved
//! with the select tool's box, distorted), the amounts start again from the shape as it is
//! ([`Tidy::of`]).

use crate::model::refit;
use crate::model::shapes::{Anchor, Pt, Shape, simplify, smooth};
use serde::{Deserialize, Serialize};

/// The smoothing a new brush stroke gets unless set otherwise (the brush's own slider).
pub const BRUSH_SMOOTH: f32 = 0.1;
/// Up to this much smoothing the curve's peaks and troughs keep their height and place.
pub const KEEP: f32 = 0.8;
/// How far along the path (beats; a degree counts as a [`refit::ASPECT`]th) the smoothing
/// reaches at [`KEEP`] (the width of the bell it averages under), and how much further at 1.
const REACH: f64 = 0.2;
const REACH_FLAT: f64 = 1.0;
/// A turn of the path smaller than this (degrees up or down, beats back or forth) is jitter,
/// not a peak: it is ironed out.
const TURN_D: f64 = 0.3;
const TURN_T: f64 = 0.05;
/// The path is smoothed as points this far apart (at most [`POINTS`] of them).
const SPACING: f64 = 0.02;
const POINTS: f64 = 1500.0;
/// How near the smoothed curve its anchors keep to it.
const FIT: f64 = 0.008;
/// The tolerance at simplify 1, as a share of the drawing's size (each axis on its own scale).
const TOLERANCE: f32 = 0.2;

#[derive(Clone, Debug, PartialEq, Default, Serialize, Deserialize)]
pub struct Tidy {
    pub smooth: f32,
    pub simplify: f32,
    pub base: Vec<Anchor>,
}

impl Tidy {
    /// The anchors it makes.
    pub fn anchors(&self) -> Vec<Anchor> {
        tidied(&self.base, self.smooth, self.simplify)
    }

    /// Its drawing moved by `f`.
    pub fn moved(&self, f: impl Fn(Pt) -> Pt) -> Tidy {
        let base = self.base.iter().map(|a| Anchor { at: f(a.at), ..*a }).collect();
        Tidy { base, ..self.clone() }
    }

    /// The tidying `shape` has now: its own while its anchors are what it makes, else none yet
    /// (its drawing is its anchors as they are).
    pub fn of(shape: &Shape) -> Tidy {
        match &shape.tidy {
            Some(t) if same(&t.anchors(), &shape.anchors) => (**t).clone(),
            _ => Tidy { smooth: 0.0, simplify: 0.0, base: shape.anchors.clone() },
        }
    }
}

/// Whether two drawings are the same but for rounding (a moved one is made a little
/// differently).
fn same(a: &[Anchor], b: &[Anchor]) -> bool {
    let near = |p: Pt, q: Pt| (p.t - q.t).abs() < 1e-7 && (p.d - q.d).abs() < 1e-7;
    let near_h = |p: Option<Pt>, q: Option<Pt>| match (p, q) {
        (Some(p), Some(q)) => near(p, q),
        (None, None) => true,
        _ => false,
    };
    a.len() == b.len() && a.iter().zip(b).all(|(x, y)| near(x.at, y.at) && near_h(x.h_in, y.h_in) && near_h(x.h_out, y.h_out))
}

/// `shape` with the amounts (none, as before) of smooth and simplify: anchors made from its
/// drawing. A wave's or a distorted shape's points are made otherwise: unchanged.
pub fn tidy(shape: &Shape, smooth: Option<f32>, simplify: Option<f32>) -> Shape {
    if shape.is_made() {
        return shape.clone();
    }
    let mut t = Tidy::of(shape);
    t.smooth = smooth.unwrap_or(t.smooth).clamp(0.0, 1.0);
    t.simplify = simplify.unwrap_or(t.simplify).clamp(0.0, 1.0);
    let anchors = t.anchors();
    let none = t.smooth <= 0.0 && t.simplify <= 0.0;
    Shape { anchors, tidy: (!none).then(|| Box::new(t)), ..shape.clone() }
}

/// The anchors `base` makes at amounts `smooth` and `simplify`.
pub fn tidied(base: &[Anchor], smooth_by: f32, simplify_by: f32) -> Vec<Anchor> {
    if (smooth_by <= 0.0 && simplify_by <= 0.0) || base.len() < 3 {
        return base.to_vec();
    }
    let mut pts: Vec<Pt> = base.iter().map(|a| a.at).collect();
    if simplify_by > 0.0 {
        pts = fewer(&pts, simplify_by * TOLERANCE);
    }
    // Curved as drawn: through the points (a drawing of corners stays corners while not
    // smoothed).
    let curved = base.iter().any(|a| a.h_in.is_some() || a.h_out.is_some());
    let simplified = simplify_by > 0.0;
    let drawn: Vec<Anchor> = match (simplified, curved) {
        (false, _) => base.to_vec(),
        (true, true) => smooth(&pts),
        (true, false) => pts.into_iter().map(Anchor::corner).collect(),
    };
    let made = if smooth_by > 0.0 { smoothed(&drawn, smooth_by) } else { drawn };
    // What its notes were given of their own stays with them (see `model::note_grips`).
    crate::model::note_grips::carry_marks(base, made)
}

/// The places (indices) where `v` turns by `least` or more: its peaks and troughs.
fn turns(v: &[f64], least: f64) -> Vec<usize> {
    let mut out = Vec::new();
    let (mut hi, mut lo, mut dir) = (0, 0, 0i8);
    for i in 1..v.len() {
        if v[i] > v[hi] {
            hi = i;
        }
        if v[i] < v[lo] {
            lo = i;
        }
        if dir >= 0 && v[i] <= v[hi] - least {
            if hi > 0 {
                out.push(hi);
            }
            (dir, lo) = (-1, i);
        } else if dir <= 0 && v[i] >= v[lo] + least {
            if lo > 0 {
                out.push(lo);
            }
            (dir, hi) = (1, i);
        }
    }
    out
}

/// `pts` averaged under a bell `sigma` points wide, mirrored through its ends (so they stay).
fn bell(pts: &[Pt], sigma: f64) -> Vec<Pt> {
    let n = pts.len() as i64;
    let r = (3.0 * sigma).ceil() as i64;
    if r < 1 || n < 2 {
        return pts.to_vec();
    }
    let w: Vec<f64> = (-r..=r).map(|k| (-0.5 * (k as f64 / sigma).powi(2)).exp()).collect();
    let sum: f64 = w.iter().sum();
    let at = |j: i64| -> Pt {
        if j < 0 {
            pts[0].scale(2.0).sub(pts[(-j).min(n - 1) as usize])
        } else if j >= n {
            pts[(n - 1) as usize].scale(2.0).sub(pts[(2 * (n - 1) - j).max(0) as usize])
        } else {
            pts[j as usize]
        }
    };
    (0..n).map(|i| w.iter().zip(-r..=r).fold(Pt::default(), |acc, (w, k)| acc.add(at(i + k).scale(*w))).scale(1.0 / sum)).collect()
}

/// The drawing `base` smoothed by `amount` (0 to 1; see the module notes).
///
/// The path is taken as evenly spaced points and averaged under a bell (wider, the higher the
/// amount): that takes out what is finer than the bell, and would also lower every peak. So
/// the peaks and troughs (where the path turns by more than jitter does, up or down or back in
/// time) are found first, and what the averaging took from each is given back, spread smoothly
/// to the turns either side: they stay exactly where they were and the curve between them
/// keeps its sweep. Past [`KEEP`] less and less is given back and the bell widens: the curve
/// flattens. Anchors are then fitted to the result (see `model::refit`), level at each peak
/// kept.
pub fn smoothed(base: &[Anchor], amount: f32) -> Vec<Anchor> {
    let amount = f64::from(amount.clamp(0.0, 1.0));
    let Some(origin) = base.first().map(|a| a.at) else { return Vec::new() };
    // From its start (so a moved drawing smooths to the same curve, moved).
    let path: Vec<Pt> = Shape::new(0, base.to_vec()).flatten().into_iter().map(|p| p.sub(origin)).collect();
    let total = refit::lengths(&path).last().copied().unwrap_or(0.0);
    if amount <= 0.0 || base.len() < 2 || total < 1e-9 {
        return base.to_vec();
    }
    let spacing = SPACING.max(total / POINTS).min(total / 16.0);
    let pts = refit::resampled(&path, spacing);
    let n = pts.len();
    let over = ((amount - f64::from(KEEP)) / (1.0 - f64::from(KEEP))).clamp(0.0, 1.0);
    let reach = REACH * (amount / f64::from(KEEP)).min(1.0) + REACH_FLAT * over;
    let soft = bell(&pts, reach / spacing);
    // The turns, and what the bell took from each.
    let mut pins: Vec<usize> = turns(&pts.iter().map(|p| p.d).collect::<Vec<_>>(), TURN_D);
    let peaks = pins.clone();
    pins.extend(turns(&pts.iter().map(|p| p.t).collect::<Vec<_>>(), TURN_T));
    pins.extend([0, n - 1]);
    pins.sort_unstable();
    pins.dedup();
    let mut out = soft.clone();
    for w in pins.windows(2) {
        let (a, b) = (w[0], w[1]);
        let (ea, eb) = (pts[a].sub(soft[a]), pts[b].sub(soft[b]));
        for j in a..=b {
            let x = (j - a) as f64 / (b - a).max(1) as f64;
            let f = x * x * (3.0 - 2.0 * x);
            // Given back whole up to `KEEP`, less and less past it (the ends lose nothing).
            out[j] = soft[j].add(ea.lerp(eb, f).scale(1.0 - over));
        }
    }
    out[0] = pts[0];
    out[n - 1] = pts[n - 1];
    let knots = if over > 0.0 { refit::Knots::default() } else { refit::Knots { level: peaks, keep: pins, ..refit::Knots::default() } };
    refit::fit(&out, &knots, FIT).into_iter().map(|a| Anchor { at: a.at.add(origin), ..a }).collect()
}

/// The points of `pts` the path keeps within `eps` of the drawing's size.
fn fewer(pts: &[Pt], eps: f32) -> Vec<Pt> {
    let (t0, t1) = pts.iter().fold((f64::MAX, f64::MIN), |(a, b), p| (a.min(p.t), b.max(p.t)));
    let (d0, d1) = pts.iter().fold((f64::MAX, f64::MIN), |(a, b), p| (a.min(p.d), b.max(p.d)));
    let (w, h) = ((t1 - t0).max(1e-9), (d1 - d0).max(1e-9));
    let norm: Vec<(f32, f32)> = pts.iter().map(|p| (((p.t - t0) / w) as f32, ((p.d - d0) / h) as f32)).collect();
    let kept = simplify(&norm, eps);
    // The kept points are copies: find each in order.
    let mut out = Vec::with_capacity(kept.len());
    let mut from = 0;
    for k in kept {
        if let Some(i) = norm[from..].iter().position(|n| *n == k) {
            out.push(pts[from + i]);
            from += i + 1;
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A hand's line: two peaks and a trough over eight beats, with a jitter of a few
    /// hundredths of a line on it.
    fn shaky() -> Shape {
        let d = |t: f64| 4.0 * (t * std::f64::consts::PI / 2.0).sin() + 0.5 * t + 0.07 * (t * 23.0).sin() + 0.05 * (t * 41.0).cos();
        let pts: Vec<Pt> = (0..=160).map(|i| f64::from(i) * 0.05).map(|t| Pt::new(t, d(t))).collect();
        Shape::new(0, smooth(&pts))
    }

    /// The peaks and troughs of a path: (time, degree) where it turns by a line or more.
    fn extremes(s: &Shape) -> Vec<Pt> {
        let pts = s.flatten();
        turns(&pts.iter().map(|p| p.d).collect::<Vec<_>>(), 1.0).into_iter().map(|i| pts[i]).collect()
    }

    /// How much the path wiggles: the sum of its turning (degrees of pitch per beat, changing).
    fn wiggle(s: &Shape) -> f64 {
        let pts = refit::resampled(&s.flatten(), 0.02);
        let slope: Vec<f64> = pts.windows(2).map(|w| (w[1].d - w[0].d) / (w[1].t - w[0].t).max(1e-9)).collect();
        slope.windows(2).map(|w| (w[1] - w[0]).abs()).sum()
    }

    #[test]
    fn smoothing_irons_out_jitter_and_keeps_the_peaks_up_to_eighty_percent() {
        let s = shaky();
        let before = extremes(&s);
        assert_eq!(before.len(), 4, "two peaks and two troughs: {before:?}");
        let mut last = wiggle(&s);
        for amount in [0.2, 0.5, 0.8] {
            let t = tidy(&s, Some(amount), None);
            let after = extremes(&t);
            assert_eq!(after.len(), before.len(), "{amount}: {after:?}");
            for (a, b) in after.iter().zip(&before) {
                assert!((a.d - b.d).abs() < 0.02, "{amount}: a peak {} high was {}", a.d, b.d);
                assert!((a.t - b.t).abs() < 0.06, "{amount}: a peak at {} was at {}", a.t, b.t);
            }
            // The jitter goes, more the higher.
            assert!(wiggle(&t) < last * if amount < 0.3 { 0.9 } else { 1.01 }, "{amount}: {} after {last}", wiggle(&t));
            last = wiggle(&t);
            assert_eq!((t.anchors[0].at, t.anchors.last().unwrap().at), (s.anchors[0].at, s.anchors[160].at), "the ends stay");
            assert!(t.anchors.len() < 100, "{amount}: {} anchors of {}", t.anchors.len(), s.anchors.len());
        }
        assert!(last < wiggle(&s) * 0.5, "ironed: {last} of {}", wiggle(&s));
        // Past that the curve flattens, progressively.
        let span = |s: &Shape| s.bounds().map(|b| b.3 - b.2).unwrap();
        let (ninety, full) = (tidy(&s, Some(0.9), None), tidy(&s, Some(1.0), None));
        assert!(span(&ninety) < span(&s) - 0.3 && span(&full) < span(&ninety) - 0.3, "{} {} {}", span(&s), span(&ninety), span(&full));
        assert!(span(&full) < 0.8 * span(&s));
        assert_eq!((full.anchors[0].at, full.anchors.last().unwrap().at), (s.anchors[0].at, s.anchors[160].at), "the ends still stay");
    }

    #[test]
    fn smoothing_up_to_eighty_percent_hardly_changes_the_notes() {
        use crate::model::grid::{CYCLE, Steps};
        use crate::model::render::{ScaleMap, render};
        let q = soundcraft_time::TICKS_PER_QUARTER;
        let (scale, steps) = (ScaleMap::new(0, "major"), Steps::per_cycle(CYCLE / (q / 4)));
        let s = shaky();
        let notes = |s: &Shape| render(std::slice::from_ref(s), &scale, steps, 8 * q);
        let before = notes(&s);
        for amount in [0.2, 0.5, 0.8] {
            let after = notes(&tidy(&s, Some(amount), None));
            // The same pitches in the same order, top and bottom notes included.
            let pitches = |v: &[crate::model::render::Rendered]| {
                let mut p: Vec<u8> = v.iter().map(|n| n.key.pitch).collect();
                p.dedup();
                p
            };
            assert_eq!(pitches(&after), pitches(&before), "{amount}");
            // And none begins more than a sixteenth from where it did.
            let moved = before.iter().filter(|b| !after.iter().any(|a| a.key.pitch == b.key.pitch && (a.key.start - b.key.start).abs() <= q / 4)).count();
            assert!(moved == 0, "{amount}: {moved} of {} notes moved", before.len());
        }
        assert_ne!(notes(&tidy(&s, Some(1.0), None)), before, "at 100 % it plays something else");
    }

    #[test]
    fn a_smoothed_drawing_moved_is_the_same_curve_moved() {
        let s = tidy(&shaky(), Some(0.5), None);
        let moved = s.shifted(3.0, -2.0);
        assert!((Tidy::of(&moved).smooth - 0.5).abs() < 1e-6, "it still reads 50 %");
        assert_eq!(tidy(&s, Some(0.0), None).anchors, shaky().anchors, "and 0 gives the drawing back");
    }

    /// A slope drawn by an unsteady hand.
    fn wobbly() -> Shape {
        let pts: Vec<Anchor> =
            (0..20).map(|i| Anchor::corner(Pt::new(f64::from(i) * 0.25, f64::from(i) * 0.1 + if i % 2 == 0 { 0.0 } else { 0.04 }))).collect();
        Shape::new(0, pts)
    }

    #[test]
    fn simplifying_drops_points_and_zero_gives_the_drawing_back() {
        let s = wobbly();
        let fewer = tidy(&s, None, Some(1.0));
        assert!(fewer.anchors.len() < s.anchors.len() / 2, "{}", fewer.anchors.len());
        let both = tidy(&fewer, Some(0.5), None);
        assert_eq!(both.tidy.as_ref().map(|t| (t.smooth, t.simplify)), Some((0.5, 1.0)), "the amounts stay together");
        let back = tidy(&tidy(&both, Some(0.0), None), None, Some(0.0));
        assert_eq!(back.anchors, s.anchors, "both at 0: the drawing");
        assert!(back.tidy.is_none());
        // Moved, it keeps its drawing (moved too); edited by hand, it starts again from there.
        let moved = both.shifted(2.0, 1.0);
        assert!(same(&tidy(&moved, Some(0.0), Some(0.0)).anchors, &s.shifted(2.0, 1.0).anchors));
        let mut edited = both.clone();
        edited.anchors[0].at.d += 1.0;
        assert_eq!(Tidy::of(&edited).base, edited.anchors);
    }
}
