//! Canvas shapes: open vector strokes drawn on the canvas, stored in musical space so they survive
//! zoom, key and grid changes.
//!
//! A point is `(t, d)`: `t` in beats (quarter notes) from the arrangement's start, `d` a scale
//! degree as a real number (0 = the root in octave 3, 1 = the next note of the scale up, -1 the
//! one below; see [`crate::model::render::ScaleMap`]). Whole numbers are the canvas' pitch lines.
//!
//! A shape is a path of anchors. Each anchor may carry an incoming and an outgoing handle (offsets
//! from the anchor, in the same units); the segment between two anchors is a cubic bezier through
//! the first anchor's outgoing handle and the second's incoming one, a straight line when both are
//! missing. Brush strokes are simplified (Ramer–Douglas–Peucker) and smoothed into such anchors;
//! line and curve tools make them directly. Handles are not editable yet, but the model already
//! carries them, so handle editing and transforms can come without a format change.
//!
//! Everything here is pure: flattening into polylines, hit testing, moving, simplifying.

use serde::{Deserialize, Serialize};

/// A point in canvas space: beats and scale degrees.
#[derive(Clone, Copy, Debug, PartialEq, Default, Serialize, Deserialize)]
pub struct Pt {
    pub t: f64,
    pub d: f64,
}

impl Pt {
    pub fn new(t: f64, d: f64) -> Pt {
        Pt { t, d }
    }

    fn add(self, o: Pt) -> Pt {
        Pt::new(self.t + o.t, self.d + o.d)
    }

    fn lerp(self, o: Pt, u: f64) -> Pt {
        Pt::new(self.t + (o.t - self.t) * u, self.d + (o.d - self.d) * u)
    }
}

/// One anchor of a path and its optional handles (offsets from `at`).
#[derive(Clone, Copy, Debug, PartialEq, Default, Serialize, Deserialize)]
pub struct Anchor {
    pub at: Pt,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub h_in: Option<Pt>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub h_out: Option<Pt>,
}

impl Anchor {
    pub fn corner(at: Pt) -> Anchor {
        Anchor { at, h_in: None, h_out: None }
    }
}

/// An open stroke in one instrument's colour.
#[derive(Clone, Debug, PartialEq, Default, Serialize, Deserialize)]
pub struct Shape {
    /// The instrument (its place in the instrument list, see `Studio::instruments`).
    pub inst: usize,
    pub anchors: Vec<Anchor>,
}

/// Points per bezier segment when flattening (straight segments need only their ends).
pub const CURVE_STEPS: usize = 24;

fn cubic(p0: Pt, p1: Pt, p2: Pt, p3: Pt, u: f64) -> Pt {
    let a = p0.lerp(p1, u);
    let b = p1.lerp(p2, u);
    let c = p2.lerp(p3, u);
    a.lerp(b, u).lerp(b.lerp(c, u), u)
}

impl Shape {
    /// The path as a polyline in canvas space, in drawing order.
    pub fn flatten(&self) -> Vec<Pt> {
        let mut out = Vec::new();
        let Some(first) = self.anchors.first() else { return out };
        out.push(first.at);
        for w in self.anchors.windows(2) {
            let (a, b) = (w[0], w[1]);
            if a.h_out.is_none() && b.h_in.is_none() {
                out.push(b.at);
                continue;
            }
            let c1 = a.at.add(a.h_out.unwrap_or_default());
            let c2 = b.at.add(b.h_in.unwrap_or_default());
            for i in 1..=CURVE_STEPS {
                out.push(cubic(a.at, c1, c2, b.at, i as f64 / CURVE_STEPS as f64));
            }
        }
        out
    }

    /// Moved by `dt` beats and `dd` degrees (handles are relative and stay).
    pub fn shifted(&self, dt: f64, dd: f64) -> Shape {
        let anchors = self.anchors.iter().map(|a| Anchor { at: Pt::new(a.at.t + dt, a.at.d + dd), ..*a }).collect();
        Shape { inst: self.inst, anchors }
    }

    /// The earliest time and the lowest and highest degree the path reaches.
    pub fn bounds(&self) -> Option<(f64, f64, f64, f64)> {
        let pts = self.flatten();
        let first = pts.first()?;
        Some(pts.iter().fold((first.t, first.t, first.d, first.d), |(t0, t1, d0, d1), p| (t0.min(p.t), t1.max(p.t), d0.min(p.d), d1.max(p.d))))
    }
}

/// Distance from `p` to the segment `a`–`b`, in screen units.
pub fn dist_to_segment(p: (f32, f32), a: (f32, f32), b: (f32, f32)) -> f32 {
    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
    let len2 = dx * dx + dy * dy;
    let u = if len2 > 0.0 { (((p.0 - a.0) * dx + (p.1 - a.1) * dy) / len2).clamp(0.0, 1.0) } else { 0.0 };
    let (cx, cy) = (a.0 + u * dx, a.1 + u * dy);
    ((p.0 - cx).powi(2) + (p.1 - cy).powi(2)).sqrt()
}

/// Whether the shape passes within `tol` screen units of `p`; `to_screen` maps canvas space to
/// the screen.
pub fn hits(shape: &Shape, p: (f32, f32), tol: f32, to_screen: impl Fn(Pt) -> (f32, f32)) -> bool {
    let pts: Vec<(f32, f32)> = shape.flatten().into_iter().map(to_screen).collect();
    match pts.as_slice() {
        [] => false,
        [only] => dist_to_segment(p, *only, *only) <= tol,
        _ => pts.windows(2).any(|w| dist_to_segment(p, w[0], w[1]) <= tol),
    }
}

/// The topmost shape (last drawn) the point `p` is on, if any.
pub fn hit_test(shapes: &[Shape], p: (f32, f32), tol: f32, to_screen: impl Fn(Pt) -> (f32, f32) + Copy) -> Option<usize> {
    shapes.iter().enumerate().rev().find(|(_, s)| hits(s, p, tol, to_screen)).map(|(i, _)| i)
}

/// Ramer–Douglas–Peucker: the points of `pts` (screen units) that keep the polyline within `eps`
/// of the original; the ends always stay.
pub fn simplify(pts: &[(f32, f32)], eps: f32) -> Vec<(f32, f32)> {
    if pts.len() < 3 {
        return pts.to_vec();
    }
    let mut keep = vec![false; pts.len()];
    keep[0] = true;
    keep[pts.len() - 1] = true;
    let mut stack = vec![(0, pts.len() - 1)];
    while let Some((a, b)) = stack.pop() {
        if b <= a + 1 {
            continue;
        }
        let (mut far, mut at) = (0.0_f32, a);
        for i in a + 1..b {
            let d = dist_to_segment(pts[i], pts[a], pts[b]);
            if d > far {
                (far, at) = (d, i);
            }
        }
        if far > eps {
            keep[at] = true;
            stack.push((a, at));
            stack.push((at, b));
        }
    }
    pts.iter().zip(keep).filter(|(_, k)| *k).map(|(p, _)| *p).collect()
}

/// Anchors through `pts` (canvas space) with Catmull–Rom handles, so the path passes smoothly
/// through every point; the ends get no outer handle.
pub fn smooth(pts: &[Pt]) -> Vec<Anchor> {
    let n = pts.len();
    (0..n)
        .map(|i| {
            if n < 3 || i == 0 || i == n - 1 {
                return Anchor::corner(pts[i]);
            }
            let (prev, next) = (pts[i - 1], pts[i + 1]);
            let tan = Pt::new((next.t - prev.t) / 6.0, (next.d - prev.d) / 6.0);
            Anchor { at: pts[i], h_in: Some(Pt::new(-tan.t, -tan.d)), h_out: Some(tan) }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::{Anchor, Pt, Shape, hit_test, simplify, smooth};

    fn line(a: (f64, f64), b: (f64, f64)) -> Shape {
        Shape { inst: 0, anchors: vec![Anchor::corner(Pt::new(a.0, a.1)), Anchor::corner(Pt::new(b.0, b.1))] }
    }

    /// 100 px a beat, 10 px a degree (up is down on screen).
    fn screen(p: Pt) -> (f32, f32) {
        ((p.t * 100.0) as f32, (-p.d * 10.0) as f32)
    }

    #[test]
    fn straight_segments_flatten_to_their_ends_and_curves_pass_through_anchors() {
        assert_eq!(line((0.0, 0.0), (1.0, 2.0)).flatten(), vec![Pt::new(0.0, 0.0), Pt::new(1.0, 2.0)]);
        let pts = [Pt::new(0.0, 0.0), Pt::new(1.0, 3.0), Pt::new(2.0, 0.0)];
        let s = Shape { inst: 1, anchors: smooth(&pts) };
        let flat = s.flatten();
        assert!(flat.len() > 10);
        assert!(flat.contains(&pts[1]) && flat.last() == Some(&pts[2]));
        assert!(s.anchors[1].h_out.is_some() && s.anchors[0].h_in.is_none());
    }

    #[test]
    fn hit_testing_finds_the_topmost_shape_near_its_path() {
        let shapes = [line((0.0, 0.0), (2.0, 0.0)), line((0.0, 0.0), (2.0, 4.0))];
        assert_eq!(hit_test(&shapes, (100.0, 2.0), 5.0, screen), Some(0));
        assert_eq!(hit_test(&shapes, (100.0, -20.0), 5.0, screen), Some(1));
        assert_eq!(hit_test(&shapes, (0.0, 0.0), 5.0, screen), Some(1), "the later shape is on top");
        assert_eq!(hit_test(&shapes, (100.0, -60.0), 5.0, screen), None);
    }

    #[test]
    fn simplifying_keeps_corners_and_drops_the_rest() {
        let mut pts: Vec<(f32, f32)> = (0..=50).map(|i| (i as f32, 0.0)).collect();
        pts.extend((1..=50).map(|i| (50.0, i as f32)));
        let s = simplify(&pts, 1.0);
        assert_eq!(s, vec![(0.0, 0.0), (50.0, 0.0), (50.0, 50.0)]);
    }

    #[test]
    fn shifting_moves_anchors_and_keeps_handles() {
        let s = Shape { inst: 0, anchors: smooth(&[Pt::new(0.0, 0.0), Pt::new(1.0, 1.0), Pt::new(2.0, 0.0)]) };
        let m = s.shifted(0.5, -2.0);
        assert_eq!(m.anchors[1].at, Pt::new(1.5, -1.0));
        assert_eq!(m.anchors[1].h_out, s.anchors[1].h_out);
        assert_eq!(m.bounds().map(|b| b.0), Some(0.5));
    }

    #[test]
    fn shapes_round_trip_through_json() {
        let s = Shape { inst: 2, anchors: smooth(&[Pt::new(0.0, 0.0), Pt::new(1.0, 1.5), Pt::new(2.0, 0.0)]) };
        let text = serde_json::to_string(&s).unwrap();
        assert_eq!(serde_json::from_str::<Shape>(&text).unwrap(), s);
        assert!(!serde_json::to_string(&line((0.0, 0.0), (1.0, 1.0))).unwrap().contains("h_in"), "corners stay small");
    }
}
