//! Anchors fitted to a dense path: the fewest that keep the curve within a tolerance of it.
//!
//! Smoothing (`model::tidy`) and the note handles' pull (`model::note_grips`) both work on a
//! path as a dense polyline (what the renderer reads) and then need bezier anchors again. Here:
//! a cubic Hermite curve through knots picked from the polyline's own points, its tangents read
//! off the polyline, so it is as smooth as the polyline is and passes through every knot
//! exactly. Knots that must be there are given; more are put where the curve strays most,
//! until it is within the tolerance everywhere. So the count follows the path's complexity,
//! never how often it was fitted.
//!
//! Distances are measured with a degree counting as a [`ASPECT`]th of a beat (so a steep flank
//! and a flat run are fitted alike).

use crate::model::shapes::{Anchor, Pt};

/// Degrees that count as long as a beat along a path.
pub const ASPECT: f64 = 4.0;

/// The distance between two points (beats; a degree an [`ASPECT`]th).
pub fn dist(a: Pt, b: Pt) -> f64 {
    (b.t - a.t).hypot((b.d - a.d) / ASPECT)
}

/// The length along `pts` up to each point.
pub fn lengths(pts: &[Pt]) -> Vec<f64> {
    let mut out = Vec::with_capacity(pts.len());
    let mut at = 0.0;
    for (i, p) in pts.iter().enumerate() {
        if i > 0 {
            at += dist(pts[i - 1], *p);
        }
        out.push(at);
    }
    out
}

/// `pts` sampled again every `spacing` along it (its ends kept).
pub fn resampled(pts: &[Pt], spacing: f64) -> Vec<Pt> {
    let u = lengths(pts);
    let total = u.last().copied().unwrap_or(0.0);
    if pts.len() < 2 || total <= 0.0 || spacing <= 0.0 {
        return pts.to_vec();
    }
    let n = ((total / spacing).ceil() as usize).max(1);
    let mut out = Vec::with_capacity(n + 1);
    let mut seg = 0;
    for k in 0..=n {
        let at = total * k as f64 / n as f64;
        while seg + 2 < pts.len() && u[seg + 1] < at {
            seg += 1;
        }
        let span = u[seg + 1] - u[seg];
        let f = if span > 0.0 { ((at - u[seg]) / span).clamp(0.0, 1.0) } else { 0.0 };
        out.push(pts[seg].lerp(pts[seg + 1], f));
    }
    out[0] = pts[0];
    out[n] = pts[pts.len() - 1];
    out
}

/// Which points of a path its fitted curve must pass through, and how.
#[derive(Clone, Debug, Default)]
pub struct Knots {
    /// Points that are anchors whatever the fit (the ends always are).
    pub keep: Vec<usize>,
    /// Kept points where the curve runs level (a peak or a trough: it stays one, as high).
    pub level: Vec<usize>,
    /// Kept points where the path may turn sharply (a corner stays a corner).
    pub corners: Vec<usize>,
}

/// The path's direction at point `i` (a point's worth of change per unit of length), read from
/// the side `after` it or before it (the same but at a corner, where they differ).
fn slope(pts: &[Pt], u: &[f64], i: usize, after: bool, corner: bool) -> Option<Pt> {
    let n = pts.len();
    let (a, b) = match (corner, after) {
        (true, true) => (i, (i + 1).min(n - 1)),
        (true, false) => (i.saturating_sub(1), i),
        _ => (i.saturating_sub(1), (i + 1).min(n - 1)),
    };
    let du = u[b] - u[a];
    (du > 1e-12).then(|| pts[b].sub(pts[a]).scale(1.0 / du))
}

fn cubic(p: [Pt; 4], s: f64) -> Pt {
    let (a, b, c) = (p[0].lerp(p[1], s), p[1].lerp(p[2], s), p[2].lerp(p[3], s));
    a.lerp(b, s).lerp(b.lerp(c, s), s)
}

struct Fit<'a> {
    pts: &'a [Pt],
    u: Vec<f64>,
    level: &'a [usize],
    corners: Vec<usize>,
}

impl Fit<'_> {
    fn tangent(&self, i: usize, after: bool) -> Option<Pt> {
        let ends = i == 0 || i + 1 == self.pts.len();
        let t = slope(self.pts, &self.u, i, after, ends || self.corners.contains(&i))?;
        Some(if self.level.contains(&i) { Pt::new(t.t, 0.0) } else { t })
    }

    /// The piece from knot `a` to knot `b`: its control points, none where it is straight.
    fn piece(&self, a: usize, b: usize) -> Option<[Pt; 4]> {
        let (pa, pb) = (self.pts[a], self.pts[b]);
        let straight = (a + 1..b).all(|j| off_line(self.pts[j], pa, pb) < 1e-9);
        let sharp = |i: usize| i == 0 || i + 1 == self.pts.len() || self.corners.contains(&i);
        if straight && sharp(a) && sharp(b) {
            return None;
        }
        let h = (self.u[b] - self.u[a]) / 3.0;
        let c1 = self.tangent(a, true).map_or(pa, |t| pa.add(t.scale(h)));
        let c2 = self.tangent(b, false).map_or(pb, |t| pb.sub(t.scale(h)));
        Some([pa, c1, c2, pb])
    }

    /// Where the piece from `a` to `b` strays most from the path, and by how much.
    fn worst(&self, a: usize, b: usize) -> Option<(usize, f64)> {
        let c = self.piece(a, b)?;
        let span = self.u[b] - self.u[a];
        (a + 1..b)
            .map(|j| (j, dist(cubic(c, (self.u[j] - self.u[a]) / span.max(1e-12)), self.pts[j])))
            .max_by(|x, y| x.1.total_cmp(&y.1))
    }
}

/// How far `p` is from the straight line from `a` to `b`.
fn off_line(p: Pt, a: Pt, b: Pt) -> f64 {
    let (dx, dy) = (b.t - a.t, (b.d - a.d) / ASPECT);
    let len = dx.hypot(dy);
    if len < 1e-12 {
        return dist(p, a);
    }
    ((p.t - a.t) * dy - (p.d - a.d) / ASPECT * dx).abs() / len
}

/// Anchors through `pts` (a dense path, in order): a curve within `tol` of every point of it,
/// through the points `knots` names (and both ends).
pub fn fit(pts: &[Pt], knots: &Knots, tol: f64) -> Vec<Anchor> {
    let n = pts.len();
    if n < 3 {
        return pts.iter().map(|p| Anchor::corner(*p)).collect();
    }
    let mut on: Vec<usize> = knots.keep.iter().chain(&knots.level).chain(&knots.corners).copied().filter(|i| *i < n).chain([0, n - 1]).collect();
    on.sort_unstable();
    on.dedup();
    let f = Fit { pts, u: lengths(pts), level: &knots.level, corners: knots.corners.clone() };
    // Where a piece strays, a knot goes in at its worst point, until none does.
    let mut k = 0;
    while k + 1 < on.len() {
        match f.worst(on[k], on[k + 1]) {
            Some((j, e)) if e > tol => on.insert(k + 1, j),
            _ => k += 1,
        }
    }
    let pieces: Vec<Option<[Pt; 4]>> = on.windows(2).map(|w| f.piece(w[0], w[1])).collect();
    on.iter()
        .enumerate()
        .map(|(k, i)| {
            let h_in = k.checked_sub(1).and_then(|j| pieces[j]).map(|c| c[2].sub(c[3]));
            let h_out = pieces.get(k).copied().flatten().map(|c| c[1].sub(c[0]));
            Anchor { at: pts[*i], h_in, h_out, note: None }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::shapes::Shape;

    fn sine(n: usize) -> Vec<Pt> {
        (0..=n).map(|i| Pt::new(4.0 * i as f64 / n as f64, 3.0 * (i as f64 / n as f64 * std::f64::consts::TAU).sin())).collect()
    }

    #[test]
    fn a_fitted_curve_stays_within_its_tolerance_with_few_anchors() {
        let pts = sine(400);
        let anchors = fit(&pts, &Knots::default(), 0.01);
        assert!(anchors.len() < 14, "{}", anchors.len());
        let flat = Shape::new(0, anchors).flatten();
        for p in &pts {
            let near = flat.iter().map(|q| dist(*p, *q)).fold(f64::MAX, f64::min);
            assert!(near < 0.05, "{p:?} is {near} off");
        }
        assert!(dist(flat[0], pts[0]) < 1e-9 && dist(*flat.last().unwrap(), pts[400]) < 1e-9, "the ends are the path's");
    }

    #[test]
    fn kept_points_are_anchors_a_level_one_is_a_peak_and_a_corner_stays_one() {
        let pts = sine(400);
        let a = fit(&pts, &Knots { keep: vec![37], level: vec![100], corners: vec![] }, 0.01);
        assert!(a.iter().any(|x| x.at == pts[37]), "the kept point is an anchor");
        let peak = a.iter().find(|x| x.at == pts[100]).expect("the peak is an anchor");
        assert!(peak.h_in.unwrap().d.abs() < 1e-12 && peak.h_out.unwrap().d.abs() < 1e-12, "level there");
        let top = Shape::new(0, a).flatten().iter().map(|p| p.d).fold(f64::MIN, f64::max);
        assert!((top - 3.0).abs() < 1e-9, "as high as the path: {top}");
        // A zigzag of straight lines: its corners kept, it comes back as corners.
        let zig: Vec<Pt> = (0..=40).map(|i| Pt::new(f64::from(i) * 0.1, if i <= 20 { f64::from(i) * 0.2 } else { 8.0 - f64::from(i) * 0.2 })).collect();
        let z = fit(&zig, &Knots { corners: vec![20], ..Knots::default() }, 0.01);
        assert_eq!(z.len(), 3, "{z:?}");
        assert!(z.iter().all(|x| !x.has_handles()), "straight pieces between corners have no handles");
    }

    #[test]
    fn resampling_keeps_the_ends_and_spaces_the_points_evenly() {
        let pts = vec![Pt::new(0.0, 0.0), Pt::new(1.0, 0.0), Pt::new(1.0, 8.0)];
        let r = resampled(&pts, 0.1);
        assert_eq!((r[0], *r.last().unwrap()), (pts[0], pts[2]));
        let u = lengths(&r);
        assert!(u.windows(2).all(|w| (w[1] - w[0] - 0.1).abs() < 1e-9), "{u:?}");
    }
}
