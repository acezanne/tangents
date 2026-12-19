//! A physics tangent's path as bezier anchors, and the user's own version of it: pure and unit
//! tested (the app side is `app::bend`).
//!
//! **The fit.** A solved ball path (one value a point of its shape's frame, see
//! `model::physics`) is fitted with a chain of cubic beziers ([`fit`]): anchors where the path
//! joins naturally (its start and end, its turning points, and its kinks: a bounce off an edge
//! or a corner of the shape followed by a massless ball), each with handles along the path's
//! slope there: one slope through a smooth joint, one each side of a kink (a corner joint).
//! Every segment's two handle lengths are chosen to keep closest to the path; where it still
//! strays by more than [`FIT_SHARE`] of the path's range (at least [`FIT_FLOOR`] extents) the
//! segment is split at its worst point. A swing or a bounce of n arcs takes about n + 1 anchors.
//!
//! **The units.** A curve ([`Curve`]) is kept in its tangent's frame: time 0…1 the shape's span,
//! value in its extent (0…1 its bottom to top; a swing may go past either way), handles as
//! offsets in the same units. So it moves, stretches and scales with its shape, as the solved
//! path does.
//!
//! **A function of time.** Every handle is kept within its segment in time ([`kept_in_time`]),
//! so a segment never runs back in time: the curve has one value at each time ([`value_at`]).
//! Anchors stay in time order (an anchor cannot pass a neighbour, [`moved_anchor`]); the first
//! and the last stay at the shape's start and end in time.

use crate::model::shapes::{Anchor, Pt, Shape, Side};

/// A tangent's curve in its frame (see the module notes).
pub type Curve = Vec<Anchor>;

/// The most a fitted curve strays from the path, as a share of the path's range.
pub const FIT_SHARE: f64 = 0.005;
/// The smallest range the tolerance is a share of (extents): a nearly flat path is not fitted
/// to its noise.
pub const FIT_FLOOR: f64 = 0.05;
/// A change of slope (extents a beat) this large, standing out from its neighbours, is a kink.
const KINK_MIN: f64 = 0.5;
/// How far apart in time two anchors stay at least (in the frame: a share of the span).
pub const MIN_GAP: f64 = 1e-3;
/// Two handles this close to one line (radians, on the screen) make a smooth joint.
const SMOOTH_ANGLE: f64 = 0.035;
/// The handle lengths tried for each segment (a share of its time).
const LENGTHS: [f64; 9] = [0.2, 0.25, 0.3, 0.333_333_333_333_333_3, 0.36, 0.4, 0.45, 0.5, 0.6];

/// A joint of the fit: its sample and the slope into and out of it.
#[derive(Clone, Copy, Debug)]
struct Joint {
    k: usize,
    s_in: f64,
    s_out: f64,
}

/// The tolerance for a path: [`FIT_SHARE`] of its range (at least [`FIT_FLOOR`]).
pub fn tolerance(ys: &[f64]) -> f64 {
    let (lo, hi) = ys.iter().fold((f64::MAX, f64::MIN), |(lo, hi), y| (lo.min(*y), hi.max(*y)));
    FIT_SHARE * (hi - lo).max(FIT_FLOOR)
}

/// The slopes between samples (one fewer than the samples).
fn slopes(ts: &[f64], ys: &[f64]) -> Vec<f64> {
    ts.windows(2).zip(ys.windows(2)).map(|(t, y)| if t[1] - t[0] > 1e-12 { (y[1] - y[0]) / (t[1] - t[0]) } else { 0.0 }).collect()
}

/// The samples where the slope jumps (a bounce, a corner).
fn kinks(s: &[f64]) -> Vec<usize> {
    let d = |k: usize| s[k] - s[k - 1];
    (1..s.len())
        .filter(|&k| {
            let here = d(k).abs();
            let before = if k >= 2 { d(k - 1).abs() } else { 0.0 };
            let after = if k + 1 < s.len() { d(k + 1).abs() } else { 0.0 };
            here > KINK_MIN && here > 3.0 * before.max(after)
        })
        .collect()
}

/// The turning points, each a swing of more than `h` from the last (a zigzag).
fn extremes(ys: &[f64], h: f64) -> Vec<usize> {
    let mut out = Vec::new();
    let (mut hi, mut lo, mut dir) = (0usize, 0usize, 0i8);
    for k in 1..ys.len() {
        match dir {
            1 if ys[k] > ys[hi] => hi = k,
            1 if ys[hi] - ys[k] > h => {
                out.push(hi);
                (dir, lo) = (-1, k);
            }
            -1 if ys[k] < ys[lo] => lo = k,
            -1 if ys[k] - ys[lo] > h => {
                out.push(lo);
                (dir, hi) = (1, k);
            }
            0 => {
                if ys[k] > ys[hi] {
                    hi = k;
                }
                if ys[k] < ys[lo] {
                    lo = k;
                }
                if ys[k] - ys[lo] > h {
                    out.push(lo);
                    (dir, hi) = (1, k);
                } else if ys[hi] - ys[k] > h {
                    out.push(hi);
                    (dir, lo) = (-1, k);
                }
            }
            _ => {}
        }
    }
    out.retain(|&k| k > 0);
    out
}

/// The joint at sample `k`: a kink's slopes one each side, else one slope through it.
fn joint(s: &[f64], k: usize, kink: bool) -> Joint {
    let before = k.checked_sub(1).and_then(|j| s.get(j)).copied();
    let after = s.get(k).copied();
    match (before, after) {
        (Some(b), Some(a)) if kink => Joint { k, s_in: b, s_out: a },
        (Some(b), Some(a)) => Joint { k, s_in: (a + b) / 2.0, s_out: (a + b) / 2.0 },
        (Some(b), None) => Joint { k, s_in: b, s_out: b },
        (None, Some(a)) => Joint { k, s_in: a, s_out: a },
        (None, None) => Joint { k, s_in: 0.0, s_out: 0.0 },
    }
}

/// The segment from `a` to `b` with handle lengths `la`, `lb` (shares of its time): its four
/// control points.
fn controls(ts: &[f64], ys: &[f64], a: Joint, b: Joint, la: f64, lb: f64) -> [Pt; 4] {
    let (t0, t3) = (ts[a.k], ts[b.k]);
    let dt = t3 - t0;
    [
        Pt::new(t0, ys[a.k]),
        Pt::new(t0 + la * dt, ys[a.k] + a.s_out * la * dt),
        Pt::new(t3 - lb * dt, ys[b.k] - b.s_in * lb * dt),
        Pt::new(t3, ys[b.k]),
    ]
}

fn cubic(p: &[Pt; 4], u: f64) -> Pt {
    let v = 1.0 - u;
    let (a, b, c, d) = (v * v * v, 3.0 * v * v * u, 3.0 * v * u * u, u * u * u);
    Pt::new(a * p[0].t + b * p[1].t + c * p[2].t + d * p[3].t, a * p[0].d + b * p[1].d + c * p[2].d + d * p[3].d)
}

/// A segment's value at time `t` (its control points' times in order: it runs forward).
fn seg_value(p: &[Pt; 4], t: f64) -> f64 {
    if t <= p[0].t {
        return p[0].d;
    }
    if t >= p[3].t {
        return p[3].d;
    }
    let (mut lo, mut hi) = (0.0, 1.0);
    for _ in 0..40 {
        let mid = (lo + hi) / 2.0;
        if cubic(p, mid).t < t {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    cubic(p, (lo + hi) / 2.0).d
}

/// How far a segment strays from the samples between its ends: the most, and where.
fn stray(ts: &[f64], ys: &[f64], a: usize, b: usize, p: &[Pt; 4]) -> (f64, usize) {
    (a + 1..b).map(|k| ((seg_value(p, ts[k]) - ys[k]).abs(), k)).fold((0.0, a), |m, x| if x.0 > m.0 { x } else { m })
}

/// The segment from `a` to `b` fitted (its handle lengths, how far it strays and where), or
/// split where it strays most until it is within `tol`: the joints and lengths, in order.
fn fit_segment(ts: &[f64], ys: &[f64], s: &[f64], a: Joint, b: Joint, tol: f64, out: &mut Vec<(Joint, f64, f64)>) {
    let mut best = (f64::MAX, a.k, 1.0 / 3.0, 1.0 / 3.0);
    for la in LENGTHS {
        for lb in LENGTHS {
            let (e, at) = stray(ts, ys, a.k, b.k, &controls(ts, ys, a, b, la, lb));
            if e < best.0 {
                best = (e, at, la, lb);
            }
        }
    }
    let (e, at, la, lb) = best;
    if e > tol && at > a.k && at < b.k && b.k - a.k > 2 {
        let m = joint(s, at, false);
        fit_segment(ts, ys, s, a, m, tol, out);
        fit_segment(ts, ys, s, m, b, tol, out);
        return;
    }
    out.push((a, la, lb));
}

/// The joints of a path (sample indices, in order): its ends, kinks and turning points, at
/// least two samples apart.
fn joints(ys: &[f64], s: &[f64], tol: f64) -> Vec<Joint> {
    let n = ys.len();
    let ks = kinks(s);
    let mut at: Vec<(usize, bool)> = ks.iter().map(|&k| (k, true)).collect();
    at.extend(extremes(ys, 2.0 * tol).into_iter().filter(|k| !ks.contains(k)).map(|k| (k, false)));
    at.sort_unstable();
    let mut out = vec![joint(s, 0, true)];
    for (k, kink) in at {
        if k >= 2 && k + 2 < n && k >= out.last().map_or(0, |j| j.k) + 2 {
            out.push(joint(s, k, kink));
        }
    }
    out.push(joint(s, n - 1, true));
    out
}

/// The path `ys` at times `ts` (in order) as bezier anchors in the same units (see the module
/// notes); a single sample is one anchor.
pub fn fit(ts: &[f64], ys: &[f64]) -> Curve {
    let n = ts.len().min(ys.len());
    let (ts, ys) = (&ts[..n], &ys[..n]);
    match n {
        0 => return Vec::new(),
        1 => return vec![Anchor::corner(Pt::new(ts[0], ys[0]))],
        _ => {}
    }
    let s = slopes(ts, ys);
    let tol = tolerance(ys);
    let js = joints(ys, &s, tol);
    let mut segs = Vec::new();
    for w in js.windows(2) {
        fit_segment(ts, ys, &s, w[0], w[1], tol, &mut segs);
    }
    let mut out: Curve = Vec::with_capacity(segs.len() + 1);
    let last = js[js.len() - 1];
    for (k, &(a, la, lb)) in segs.iter().enumerate() {
        let b = segs.get(k + 1).map_or(last, |x| x.0);
        let p = controls(ts, ys, a, b, la, lb);
        match out.last_mut() {
            Some(prev) => prev.h_out = Some(p[1].sub(p[0])),
            None => out.push(Anchor { at: p[0], h_in: None, h_out: Some(p[1].sub(p[0])), note: None }),
        }
        out.push(Anchor { at: p[3], h_in: Some(p[2].sub(p[3])), h_out: None, note: None });
    }
    out
}

/// A segment's four control points (a missing handle on its anchor).
fn seg_controls(a: &Anchor, b: &Anchor) -> [Pt; 4] {
    [a.at, a.at.add(a.h_out.unwrap_or_default()), b.at.add(b.h_in.unwrap_or_default()), b.at]
}

/// The curve's value at time `t` (its ends held before and after it).
pub fn value_at(c: &[Anchor], t: f64) -> f64 {
    let (Some(first), Some(last)) = (c.first(), c.last()) else { return 0.5 };
    if t <= first.at.t {
        return first.at.d;
    }
    if t >= last.at.t {
        return last.at.d;
    }
    let j = c.partition_point(|a| a.at.t <= t).clamp(1, c.len() - 1);
    seg_value(&seg_controls(&c[j - 1], &c[j]), t)
}

/// An anchor with its point mapped by `at` and its handles by `h`.
fn map_anchor(a: &Anchor, at: impl Fn(Pt) -> Pt, h: impl Fn(Pt) -> Pt) -> Anchor {
    Anchor { at: at(a.at), h_in: a.h_in.map(&h), h_out: a.h_out.map(&h), note: a.note }
}

/// A frame's time and value: `(t0, span)` in beats, `(lo, extent)` in scale degrees.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Space {
    pub t0: f64,
    pub span: f64,
    pub lo: f64,
    pub extent: f64,
}

impl Space {
    /// A curve in frame units on the canvas (beats, degrees).
    pub fn on_canvas(&self, c: &[Anchor]) -> Curve {
        c.iter()
            .map(|a| {
                map_anchor(a, |p| Pt::new(self.t0 + p.t * self.span, self.lo + p.d * self.extent), |h| Pt::new(h.t * self.span, h.d * self.extent))
            })
            .collect()
    }

    /// A curve on the canvas in frame units.
    #[cfg(test)]
    pub fn in_frame(&self, c: &[Anchor]) -> Curve {
        let (kt, kd) = (1.0 / self.span.max(1e-12), 1.0 / self.extent.max(1e-12));
        c.iter().map(|a| map_anchor(a, |p| Pt::new((p.t - self.t0) * kt, (p.d - self.lo) * kd), |h| Pt::new(h.t * kt, h.d * kd))).collect()
    }
}

/// The curve as a polyline (in its own units, drawing order).
pub fn flatten(c: &[Anchor]) -> Vec<Pt> {
    Shape::new(0, c.to_vec()).flatten()
}

/// Every handle kept within its segment in time, its direction kept (shortened): the curve has
/// one value at each time. An end's outer handle goes.
pub fn kept_in_time(c: &mut [Anchor]) {
    let n = c.len();
    if let Some(a) = c.first_mut() {
        a.h_in = None;
    }
    if let Some(a) = c.last_mut() {
        a.h_out = None;
    }
    for j in 0..n.saturating_sub(1) {
        let dt = (c[j + 1].at.t - c[j].at.t).max(0.0);
        c[j].h_out = c[j].h_out.map(|h| within(h, dt));
        c[j + 1].h_in = c[j + 1].h_in.map(|h| within(h.neg(), dt).neg());
    }
}

/// A forward handle `h` no longer in time than `dt` (and not backwards): shortened along itself.
fn within(h: Pt, dt: f64) -> Pt {
    if h.t < 0.0 {
        return Pt::new(0.0, h.d);
    }
    if h.t > dt && h.t > 1e-12 { h.scale(dt / h.t) } else { h }
}

/// Anchor `i` moved to `to` (frame units): between its neighbours in time ([`MIN_GAP`] from
/// each), an end only in value; its handles move with it.
pub fn moved_anchor(c: &[Anchor], i: usize, to: Pt) -> Curve {
    let mut c = c.to_vec();
    let n = c.len();
    if i >= n {
        return c;
    }
    let t = if i == 0 || i + 1 == n {
        c[i].at.t
    } else {
        let (lo, hi) = (c[i - 1].at.t + MIN_GAP, c[i + 1].at.t - MIN_GAP);
        if lo <= hi { to.t.clamp(lo, hi) } else { c[i].at.t }
    };
    c[i].at = Pt::new(t, to.d);
    kept_in_time(&mut c);
    c
}

/// Whether anchor `a`'s handles are in one line on the screen (`sx`, `sy`: a unit's points).
pub fn is_smooth(a: &Anchor, sx: f64, sy: f64) -> bool {
    let (Some(i), Some(o)) = (a.h_in, a.h_out) else { return false };
    let (ai, ao) = ((-i.d * sy).atan2(-i.t * sx), (o.d * sy).atan2(o.t * sx));
    let diff = (ai - ao).abs();
    diff.min(std::f64::consts::TAU - diff) < SMOOTH_ANGLE
}

/// Handle `side` of anchor `i` pulled to `to` (frame units). A smooth joint stays smooth (the
/// other handle turns to stay in line, keeping its length on the screen) unless `corner`
/// (alt); a corner joint stays a corner. Kept within its segment in time.
pub fn bent(c: &[Anchor], i: usize, side: Side, to: Pt, corner: bool, sx: f64, sy: f64) -> Curve {
    let mut c = c.to_vec();
    let Some(a) = c.get_mut(i) else { return c };
    let smooth = !corner && is_smooth(a, sx, sy);
    let h = to.sub(a.at);
    let (this, other) = match side {
        Side::In => (&mut a.h_in, &mut a.h_out),
        Side::Out => (&mut a.h_out, &mut a.h_in),
    };
    if this.is_none() {
        return c;
    }
    *this = Some(h);
    let on_screen = |p: Pt| (p.t * sx).hypot(p.d * sy);
    let len_h = on_screen(h);
    if smooth
        && len_h > 1e-9
        && let Some(o) = *other
    {
        *other = Some(h.scale(-on_screen(o) / len_h));
    }
    kept_in_time(&mut c);
    c
}

/// A new anchor at parameter `u` of segment `seg`, the curve unchanged (a smooth joint).
pub fn inserted(c: &[Anchor], seg: usize, u: f64) -> Curve {
    let mut out = Shape::new(0, c.to_vec()).split(seg, u).anchors;
    // A straight segment split: its new anchor gets handles along it (smooth, draggable).
    if let Some(a) = out.get(seg + 1).copied()
        && !a.has_handles()
        && let (Some(p), Some(n)) = (out.get(seg), out.get(seg + 2))
    {
        let (l, r) = (a.at.sub(p.at).scale(1.0 / 3.0), n.at.sub(a.at).scale(1.0 / 3.0));
        out[seg + 1].h_in = Some(l.neg());
        out[seg + 1].h_out = Some(r);
    }
    kept_in_time(&mut out);
    out
}

/// The curve without anchor `i`; None for an end (or a curve of two).
pub fn removed(c: &[Anchor], i: usize) -> Option<Curve> {
    if i == 0 || i + 1 >= c.len() {
        return None;
    }
    let mut out = c.to_vec();
    out.remove(i);
    kept_in_time(&mut out);
    Some(out)
}

/// What of a curve (on the canvas) is under `p` (`to` takes it to the screen): a handle of
/// anchor `sel`, else an anchor; within `tol` points.
pub fn grip_under(c: &[Anchor], sel: Option<usize>, p: (f32, f32), tol: f32, to: impl Fn(Pt) -> (f32, f32) + Copy) -> Option<(usize, Option<Side>)> {
    let s = Shape::new(0, c.to_vec());
    if let Some(i) = sel.filter(|i| *i < c.len())
        && let Some(side) = crate::model::shapes::hit_handle(&s, i, p, tol, to)
    {
        return Some((i, Some(side)));
    }
    crate::model::shapes::hit_anchor(&s, p, tol, to).map(|i| (i, None))
}

#[cfg(test)]
mod tests;
