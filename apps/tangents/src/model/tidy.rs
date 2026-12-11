//! A canvas shape smoothed or simplified, without losing the drawing: the shape keeps the
//! anchors it had (`base`) and the two amounts, and its anchors are made from them, so either
//! amount back at 0 gives the drawing back.
//!
//! - smooth (0 to 1): rounds corners and evens out jitter, keeping the points: each one drawn
//!   towards its neighbours' midpoint, a few times over (more, the higher), the ends staying;
//!   then curves through them.
//! - simplify (0 to 1): fewer points: those the path can do without within a tolerance (a share
//!   of the drawing's size, the higher the larger) go (Ramer–Douglas–Peucker); the ends stay.
//!
//! Simplified first, then smoothed. Once its points are edited some other way (dragged, moved
//! with the select tool's box, distorted), the amounts start again from the shape as it is
//! ([`Tidy::of`]).

use crate::model::shapes::{Anchor, Pt, Shape, simplify, smooth};
use serde::{Deserialize, Serialize};

/// The smoothing a new brush stroke gets unless set otherwise (the brush's own slider).
pub const BRUSH_SMOOTH: f32 = 0.1;
/// Most smoothing passes (at smooth 1).
const PASSES: f32 = 12.0;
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
    if smooth_by > 0.0 {
        let passes = (smooth_by * PASSES).round().max(1.0) as usize;
        for _ in 0..passes {
            let was = pts.clone();
            for i in 1..pts.len().saturating_sub(1) {
                let mid = Pt::new((was[i - 1].t + was[i + 1].t) / 2.0, (was[i - 1].d + was[i + 1].d) / 2.0);
                pts[i] = Pt::new(was[i].t + (mid.t - was[i].t) * 0.5, was[i].d + (mid.d - was[i].d) * 0.5);
            }
        }
    }
    // Curved as drawn: through the points (a drawing of corners stays corners while not
    // smoothed).
    let curved = base.iter().any(|a| a.h_in.is_some() || a.h_out.is_some());
    if smooth_by > 0.0 || curved { smooth(&pts) } else { pts.into_iter().map(Anchor::corner).collect() }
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

    fn jagged() -> Shape {
        let pts: Vec<Anchor> = (0..20).map(|i| Anchor::corner(Pt::new(f64::from(i) * 0.25, if i % 2 == 0 { 1.0 } else { 1.4 }))).collect();
        Shape::new(0, pts)
    }

    #[test]
    fn smoothing_keeps_the_points_and_evens_them_out() {
        let s = jagged();
        let smoothed = tidy(&s, Some(1.0), None);
        assert_eq!(smoothed.anchors.len(), s.anchors.len(), "as many points");
        let swing = |s: &Shape| {
            s.anchors[5..15].iter().map(|a| a.at.d).fold(f64::MIN, f64::max) - s.anchors[5..15].iter().map(|a| a.at.d).fold(f64::MAX, f64::min)
        };
        assert!(swing(&smoothed) < 0.1 * swing(&s), "{} against {}", swing(&smoothed), swing(&s));
        assert_eq!((smoothed.anchors[0].at, smoothed.anchors[19].at), (s.anchors[0].at, s.anchors[19].at), "the ends stay");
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
