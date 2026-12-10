//! Envelope distortion: a shape mapped from its own box into any four-cornered figure, as
//! vector editors' free distort and envelope tools do (a sine tapered to a point is a fading
//! sine).
//!
//! The envelope keeps the shape as it was drawn (a hand-drawn shape's own anchors in `base`; a
//! wave's come from its generator) in its box `src`, and where the box's corners went (`quad`).
//! The shape's points are the drawing mapped bilinearly into the quad, made again at every edit
//! (`Shape::refill`), so everything that reads shapes reads the distorted points. Moving,
//! scaling, skewing or turning a distorted shape moves its quad's corners (an affine map of a
//! bilinear map is the bilinear map of the moved corners), so the drawing underneath never
//! changes; "reset shape" drops the envelope.
//!
//! Time stays a function of the drawing's own time: the quad's bottom and top edges both run
//! left to right ([`Envelope::keeps_time`]); a distortion that would fold the shape back in
//! time is held at the last figure that did not.

use crate::model::shapes::{Anchor, Pt};
use serde::{Deserialize, Serialize};

/// The narrowest a quad's edge may get, as a part of the box's width.
pub const MIN_WIDTH: f64 = 1.0 / 32.0;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Envelope {
    /// The undistorted box: from `t0` to `t1`, `d0` to `d1`.
    pub src: [f64; 4],
    /// Where its corners went: bottom left, bottom right, top right, top left.
    pub quad: [Pt; 4],
    /// A hand-drawn shape's own anchors (a wave's come from its generator: none here).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub base: Vec<Anchor>,
}

impl Envelope {
    /// No distortion yet, on box `src` (t0, t1, d0, d1).
    pub fn new(src: [f64; 4], base: Vec<Anchor>) -> Envelope {
        let [t0, t1, d0, d1] = src;
        Envelope { src, quad: [Pt::new(t0, d0), Pt::new(t1, d0), Pt::new(t1, d1), Pt::new(t0, d1)], base }
    }

    /// Where `p` of the drawing goes.
    pub fn map(&self, p: Pt) -> Pt {
        let [t0, t1, d0, d1] = self.src;
        let u = if (t1 - t0).abs() < 1e-12 { 0.5 } else { (p.t - t0) / (t1 - t0) };
        let v = if (d1 - d0).abs() < 1e-12 { 0.5 } else { (p.d - d0) / (d1 - d0) };
        bilinear(&self.quad, u, v)
    }

    /// Whether the quad is the box (no distortion).
    pub fn is_identity(&self) -> bool {
        let id = Envelope::new(self.src, Vec::new());
        self.quad.iter().zip(id.quad).all(|(a, b)| (a.t - b.t).abs() < 1e-9 && (a.d - b.d).abs() < 1e-9)
    }

    /// Whether `quad` keeps time running left to right across a box `width` wide: its bottom
    /// and top edges each at least [`MIN_WIDTH`] of it (then every level between does too, the
    /// map being linear in height).
    pub fn keeps_time(quad: &[Pt; 4], width: f64) -> bool {
        let min = width.abs().max(1e-9) * MIN_WIDTH;
        quad[1].t - quad[0].t >= min - 1e-12 && quad[2].t - quad[3].t >= min - 1e-12
    }

    /// The same envelope with its corners moved by `f` (an affine map of the shape).
    pub fn moved(&self, f: impl Fn(Pt) -> Pt) -> Envelope {
        Envelope { quad: self.quad.map(f), ..self.clone() }
    }

    /// The points of the drawing `src_pts` (a polyline) mapped: long pieces are cut finer so
    /// they bend with the quad; vertical pieces (jumps) stay single.
    pub fn map_polyline(&self, src_pts: &[Pt]) -> Vec<Anchor> {
        let [t0, t1, d0, d1] = self.src;
        let (w, h) = ((t1 - t0).abs().max(1e-12), (d1 - d0).abs().max(1e-12));
        let mut out: Vec<Anchor> = Vec::with_capacity(src_pts.len() * 2);
        for (i, p) in src_pts.iter().enumerate() {
            if i > 0 {
                let a = src_pts[i - 1];
                let span = ((p.t - a.t).abs() / w).max((p.d - a.d).abs() / h);
                let vertical = (p.t - a.t).abs() < 1e-12;
                let n = if vertical { 1 } else { ((span * 32.0).ceil() as usize).clamp(1, 32) };
                for k in 1..n {
                    out.push(Anchor::corner(self.map(a.lerp(*p, k as f64 / n as f64))));
                }
            }
            out.push(Anchor::corner(self.map(*p)));
        }
        out
    }
}

/// The point at (u, v) of the quad (u across, v up; corners bottom left, bottom right, top
/// right, top left).
pub fn bilinear(q: &[Pt; 4], u: f64, v: f64) -> Pt {
    let bottom = q[0].lerp(q[1], u);
    let top = q[3].lerp(q[2], u);
    bottom.lerp(top, v)
}

/// What a distort drag does to a corner of the quad.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Distort {
    /// The corner alone (cmd).
    Free,
    /// The corner and the other corner on its side, mirrored about the side's middle (cmd alt):
    /// the side narrows or widens: a taper.
    Taper,
}

/// Corner `c` (0 bottom left, 1 bottom right, 2 top right, 3 top left) of `quad` moved by
/// `by`, as `how` says; None when time would fold back (see [`Envelope::keeps_time`]).
pub fn distorted(quad: &[Pt; 4], width: f64, c: usize, by: Pt, how: Distort) -> Option<[Pt; 4]> {
    let mut q = *quad;
    q[c % 4] = q[c % 4].add(by);
    if how == Distort::Taper {
        // The other corner on the same side: 0↔3, 1↔2.
        let o = 3 - (c % 4);
        q[o] = quad[o].add(Pt::new(by.t, -by.d));
    }
    Envelope::keeps_time(&q, width).then_some(q)
}

/// The largest part (0 … 1) of the move `by` that keeps time running forward, found by halving:
/// a drag past the limit holds at it.
pub fn clamped(quad: &[Pt; 4], width: f64, c: usize, by: Pt, how: Distort) -> [Pt; 4] {
    if let Some(q) = distorted(quad, width, c, by, how) {
        return q;
    }
    // Only the time part can fold it back: keep the pitch part whole, shorten the time part.
    let (mut lo, mut hi) = (0.0, 1.0);
    for _ in 0..30 {
        let mid = (lo + hi) / 2.0;
        if distorted(quad, width, c, Pt::new(by.t * mid, by.d), how).is_some() {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    distorted(quad, width, c, Pt::new(by.t * lo, by.d), how).unwrap_or(*quad)
}

#[cfg(test)]
mod tests;
