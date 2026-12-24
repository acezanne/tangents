//! Handles on automation curves: a stroke's anchors, few enough to take hold of. Pure and unit
//! tested; the curve tools (`app::matrix_window`) press and drag them.
//!
//! **Drawn** ([`fit`]): the brush's path, as a function of time (drawn back over itself, what
//! came last stays), gets a handle at each end, at its peaks and dips and at its sharp corners,
//! then one more at a time where the curve is farthest off, until it is within the tolerance.
//! Between corners the curve is a monotone cubic (Fritsch and Butland's slopes): it never leaves
//! its handles' range, so a peak's handle is the peak.
//!
//! **Dragged** ([`dragged`]): the neighbours come along, less the farther they are in time (a
//! bell, as the canvas' note handles pull), or none do. Nothing passes anything else. Handles
//! that did not move, and the stretches between them, stay as they were to the bit; a corner
//! stays a corner. **Inserted** ([`inserted`]) the curve does not change; **removed**
//! ([`removed`]) its neighbours meet.
//!
//! Nothing is stored for them: a stroke of any age has its anchors as its handles.

use crate::model::shapes::{Anchor, Pt, Shape};

/// A turn sharper than this (radians), measured this far to either side (pixels), is a corner.
const TURN: f32 = 1.0;
const ARM: f32 = 9.0;
/// The neighbour next to a dragged handle always comes along: the bell reaches this much farther
/// than it is.
const PAST: f64 = 1.6;
/// Two times this near are the same.
const EPS: f64 = 1e-9;

/// The path as a function of x: where it goes back over itself, what was drawn last stays.
fn function_of(raw: &[(f32, f32)]) -> Vec<(f32, f32)> {
    let mut out: Vec<(f32, f32)> = Vec::with_capacity(raw.len());
    let mut at = 0;
    for &p in raw {
        let Some(&was) = out.get(at) else {
            out.push(p);
            continue;
        };
        if p == was {
            continue;
        }
        if p.0 >= was.0 {
            let to = (at + 1..out.len()).find(|&i| out[i].0 > p.0).unwrap_or(out.len());
            out.splice(at + 1..to, [p]);
            at += 1;
        } else {
            let from = (0..at).rev().find(|&i| out[i].0 < p.0).map_or(0, |i| i + 1);
            out.splice(from..at, [p]);
            at = from;
        }
    }
    out
}

/// The path's sharp corners (places in it).
fn corners(p: &[(f32, f32)]) -> Vec<usize> {
    let far = |a: (f32, f32), b: (f32, f32)| (a.0 - b.0).hypot(a.1 - b.1);
    // How sharply it turns at `i` (none: too near an end, or too few points to tell).
    let turn = |i: usize| {
        let a = (0..i).rev().find(|&j| far(p[i], p[j]) >= ARM)?;
        let b = (i + 1..p.len()).find(|&j| far(p[i], p[j]) >= ARM)?;
        if far(p[i], p[a]) > 2.0 * ARM && far(p[i], p[b]) > 2.0 * ARM {
            return None;
        }
        let angle = |a: (f32, f32), b: (f32, f32)| (b.1 - a.1).atan2(b.0 - a.0);
        let t = (angle(p[i], p[b]) - angle(p[a], p[i])).abs();
        Some(t.min(std::f32::consts::TAU - t))
    };
    let mut all: Vec<(usize, f32)> = (0..p.len()).filter_map(|i| Some((i, turn(i)?))).filter(|x| x.1 > TURN).collect();
    all.sort_by(|a, b| b.1.total_cmp(&a.1));
    let mut out: Vec<usize> = Vec::new();
    for (i, _) in all {
        if out.iter().all(|&j| far(p[i], p[j]) >= ARM) {
            out.push(i);
        }
    }
    out
}

/// The path's peaks and dips that stand out by `by` or more.
fn turns(p: &[(f32, f32)], by: f32) -> Vec<usize> {
    let mut out = Vec::new();
    let (mut hi, mut lo) = (0, 0);
    // The way it goes: up, down, not known yet.
    let mut up: Option<bool> = None;
    for i in 1..p.len() {
        let y = p[i].1;
        if y > p[hi].1 {
            hi = i;
        }
        if y < p[lo].1 {
            lo = i;
        }
        if up != Some(false) && p[hi].1 - y >= by {
            out.push(hi);
            (up, lo) = (Some(false), i);
        } else if up != Some(true) && y - p[lo].1 >= by {
            out.push(lo);
            (up, hi) = (Some(true), i);
        }
    }
    out
}

/// The slope at a point between two stretches (`h` long, `s` steep): none over a peak or a dip.
fn slope((h0, s0): (f64, f64), (h1, s1): (f64, f64)) -> f64 {
    if s0 * s1 <= 0.0 {
        return 0.0;
    }
    let (a, b) = (2.0 * h1 + h0, h1 + 2.0 * h0);
    (a + b) / (a / s0 + b / s1)
}

/// The slope at a piece's end: its first stretch, and the next one.
fn end_slope((h0, s0): (f64, f64), (h1, s1): (f64, f64)) -> f64 {
    let m = ((2.0 * h0 + h1) * s0 - h0 * s1) / (h0 + h1);
    if m * s0 <= 0.0 {
        0.0
    } else if s0 * s1 <= 0.0 && m.abs() > 3.0 * s0.abs() {
        3.0 * s0
    } else {
        m
    }
}

/// How long and how steep the way from `a` to `b` is.
fn chord(a: Pt, b: Pt) -> (f64, f64) {
    let h = b.t - a.t;
    (h, if h.abs() <= EPS { 0.0 } else { (b.d - a.d) / h })
}

/// Anchors through `pts` (in time order): smooth but at the `corner`s; between two corners next
/// to each other straight.
fn through(pts: &[Pt], corner: &[bool]) -> Vec<Anchor> {
    let mut out: Vec<Anchor> = pts.iter().map(|p| Anchor::corner(*p)).collect();
    let upright = |i: usize| pts[i + 1].t - pts[i].t <= EPS;
    let last = pts.len().saturating_sub(1);
    let breaks = |i: usize| i == 0 || i == last || corner[i] || upright(i - 1) || upright(i);
    let mut a = 0;
    while a < last {
        let b = (a + 1..=last).find(|&i| breaks(i)).unwrap_or(last);
        if b > a + 1 {
            let c: Vec<(f64, f64)> = (a..b).map(|i| chord(pts[i], pts[i + 1])).collect();
            let n = c.len();
            let m = |i: usize| match i {
                0 => end_slope(c[0], c[1]),
                i if i == n => end_slope(c[n - 1], c[n - 2]),
                i => slope(c[i - 1], c[i]),
            };
            for i in 0..=n {
                let k = m(i);
                if i > 0 {
                    let h = c[i - 1].0 / 3.0;
                    out[a + i].h_in = Some(Pt::new(-h, -h * k));
                }
                if i < n {
                    let h = c[i].0 / 3.0;
                    out[a + i].h_out = Some(Pt::new(h, h * k));
                }
            }
        }
        a = b;
    }
    out
}

/// How far the path is from the curve through `picked` of its points, and where it is farthest.
fn farthest(p: &[(f32, f32)], picked: &[usize], corner: &[bool]) -> (f64, usize) {
    let pts: Vec<Pt> = picked.iter().map(|&i| Pt::new(f64::from(p[i].0), f64::from(p[i].1))).collect();
    let sharp: Vec<bool> = picked.iter().map(|&i| corner[i]).collect();
    let a = through(&pts, &sharp);
    let mut worst = (0.0, 0);
    for (k, w) in picked.windows(2).enumerate() {
        let (h, s) = chord(a[k].at, a[k + 1].at);
        if h <= EPS {
            continue;
        }
        // (The handles are a third of the way in time: the curve is a cubic in time.)
        let of = |x: Option<Pt>| x.map_or(s, |x| x.d / x.t);
        let (m0, m1) = (of(a[k].h_out), of(a[k + 1].h_in));
        for i in w[0] + 1..w[1] {
            let (x, y) = (f64::from(p[i].0), f64::from(p[i].1));
            let u = (x - a[k].at.t) / h;
            let v = 1.0 - u;
            let on = a[k].at.d * v * v * (1.0 + 2.0 * u) + a[k + 1].at.d * u * u * (3.0 - 2.0 * u) + h * u * v * (m0 * v - m1 * u);
            // Off the path, not up and down: on a steep one a little late is not far off.
            let steep = f64::from((p[i + 1].1 - p[i - 1].1) / (p[i + 1].0 - p[i - 1].0).max(1e-3));
            let off = (on - y).abs() / 1.0_f64.hypot(steep);
            if off > worst.0 {
                worst = (off, i);
            }
        }
    }
    worst
}

/// The few handles of the path `raw` (pixels), as anchors in the same space, the curve through
/// them within `tol` of it (see the module notes).
pub fn fit(raw: &[(f32, f32)], tol: f32) -> Vec<Anchor> {
    let p = function_of(raw);
    if p.len() < 2 {
        return p.iter().map(|p| Anchor::corner(Pt::new(f64::from(p.0), f64::from(p.1)))).collect();
    }
    let mut corner = vec![false; p.len()];
    for i in corners(&p) {
        corner[i] = true;
    }
    let mut picked: Vec<usize> = vec![0, p.len() - 1];
    picked.extend(turns(&p, 2.0 * tol));
    picked.extend((0..p.len()).filter(|&i| corner[i]));
    picked.sort_unstable();
    picked.dedup();
    let must = picked.clone();
    loop {
        let (off, at) = farthest(&p, &picked, &corner);
        if off <= f64::from(tol) {
            break;
        }
        match picked.binary_search(&at) {
            Ok(_) => break,
            Err(k) => picked.insert(k, at),
        }
    }
    // Those a later one made needless go again.
    for i in picked.clone() {
        if must.contains(&i) {
            continue;
        }
        let less: Vec<usize> = picked.iter().copied().filter(|x| *x != i).collect();
        if farthest(&p, &less, &corner).0 <= f64::from(tol) {
            picked = less;
        }
    }
    let pts: Vec<Pt> = picked.iter().map(|&i| Pt::new(f64::from(p[i].0), f64::from(p[i].1))).collect();
    let sharp: Vec<bool> = picked.iter().map(|&i| corner[i]).collect();
    through(&pts, &sharp)
}

/// Whether the curve goes smoothly through `a`: handles on both sides, in line.
fn is_smooth(a: &Anchor) -> bool {
    let (Some(i), Some(o)) = (a.h_in, a.h_out) else { return false };
    if i.t >= -EPS || o.t <= EPS {
        return false;
    }
    let (m, n) = (i.d / i.t, o.d / o.t);
    (m - n).abs() <= 1e-6 + 1e-3 * m.abs().max(n.abs())
}

/// Handle `h` of an anchor whose stretch to its neighbour was `was` and is `now`: as long for
/// it as before, and as far off the straight way.
fn stretched(h: Pt, was: (f64, f64), now: (f64, f64)) -> Pt {
    if was.0.abs() <= EPS {
        return h;
    }
    let t = h.t * now.0 / was.0;
    Pt::new(t, t * now.1 + (h.d - h.t * was.1))
}

/// The slopes at the anchors that `moved`, and at those next to them, made anew; `was`: where
/// each anchor's neighbours were (before, after) when its handles were made.
fn settled(anchors: &mut [Anchor], moved: &[bool], was: &[(Option<Pt>, Pt, Option<Pt>)]) {
    let at: Vec<Pt> = anchors.iter().map(|a| a.at).collect();
    let n = at.len();
    for k in 0..n {
        if !(k.saturating_sub(1)..(k + 2).min(n)).any(|j| moved[j]) {
            continue;
        }
        let smooth = is_smooth(&anchors[k]);
        let before = k.checked_sub(1).map(|j| chord(at[j], at[k]));
        let after = at.get(k + 1).map(|b| chord(at[k], *b));
        let old = (was[k].0.map(|p| chord(p, was[k].1)), was[k].2.map(|p| chord(was[k].1, p)));
        let a = &mut anchors[k];
        a.h_in = a.h_in.zip(old.0).zip(before).map(|((h, o), n)| stretched(h, o, n));
        a.h_out = a.h_out.zip(old.1).zip(after).map(|((h, o), n)| stretched(h, o, n));
        if let (true, Some(b), Some(c)) = (smooth, before, after) {
            let m = if b.0 <= EPS || c.0 <= EPS { 0.0 } else { slope(b, c) };
            for h in [&mut a.h_in, &mut a.h_out].into_iter().flatten() {
                h.d = h.t * m;
            }
        }
    }
}

/// Each anchor's place and its neighbours'.
fn places(anchors: &[Anchor]) -> Vec<(Option<Pt>, Pt, Option<Pt>)> {
    let at = |k: usize| anchors.get(k).map(|a| a.at);
    anchors.iter().enumerate().map(|(k, a)| (k.checked_sub(1).and_then(at), a.at, at(k + 1))).collect()
}

/// Whether the anchors go forward in time (or stand still), back, or neither.
fn forward(s: &Shape) -> Option<bool> {
    let go = |f: fn(f64, f64) -> bool| s.anchors.windows(2).all(|w| f(w[0].at.t, w[1].at.t));
    if go(|a, b| a <= b) { Some(true) } else { go(|a, b| a >= b).then_some(false) }
}

/// A bell: 1 at 0, 0 from 1 on.
fn bell(x: f64) -> f64 {
    0.5 + 0.5 * (std::f64::consts::PI * x.abs().min(1.0)).cos()
}

/// Stroke `s` (curve space) with handle `k` dragged by `by`: its neighbours within `reach` (time)
/// come along, the next one on each side however far it is; `alone`: none do.
pub fn dragged(s: &Shape, k: usize, by: Pt, alone: bool, reach: f64) -> Shape {
    let Some(held) = s.anchors.get(k).map(|a| a.at) else { return s.clone() };
    let inside = |p: Pt| Pt::new(p.t.clamp(0.0, 1.0), p.d.clamp(0.0, 1.0));
    match forward(s) {
        Some(true) => {}
        Some(false) => return dragged(&s.reversed(), s.anchors.len() - 1 - k, by, alone, reach).reversed(),
        // It goes back and forth in time (a stroke of an older project): the handle alone.
        None => {
            let mut out = s.clone();
            out.anchors[k].at = inside(held.add(by));
            return out;
        }
    }
    let by = inside(held.add(by)).sub(held);
    if by.t == 0.0 && by.d == 0.0 {
        return s.clone();
    }
    let was = places(&s.anchors);
    let far = |j: Option<usize>| j.and_then(|j| s.anchors.get(j)).map_or(reach, |a| reach.max(PAST * (a.at.t - held.t).abs()));
    let (left, right) = (far(k.checked_sub(1)), far(Some(k + 1)));
    let mut at: Vec<Pt> = s.anchors.iter().map(|a| a.at).collect();
    if !alone {
        for (j, p) in at.iter_mut().enumerate().filter(|(j, _)| *j != k) {
            let r = if j < k { left } else { right };
            let w = bell((p.t - held.t) / r.max(EPS));
            // (No farther along than keeps those pulled in their order; the curve's own ends
            // stay at the ends.)
            let along = if p.t <= EPS || p.t >= 1.0 - EPS { 0.0 } else { w * by.t.clamp(-0.6 * r, 0.6 * r) };
            *p = inside(Pt::new(p.t + along, p.d + w * by.d));
        }
    }
    let (lo, hi) = (k.checked_sub(1).map_or(0.0, |j| at[j].t), at.get(k + 1).map_or(1.0, |p| p.t));
    at[k] = Pt::new((held.t + by.t).clamp(lo, hi.max(lo)), held.d + by.d);
    let mut out = s.clone();
    let moved: Vec<bool> = at.iter().zip(&s.anchors).map(|(p, a)| *p != a.at).collect();
    for (a, p) in out.anchors.iter_mut().zip(at) {
        a.at = p;
    }
    settled(&mut out.anchors, &moved, &was);
    out
}

/// A new handle on stroke `s` at `u` along its stretch `seg`, the curve as it was, and which
/// one it is. On a straight stretch too the curve goes smoothly through it.
pub fn inserted(s: &Shape, seg: usize, u: f64) -> (Shape, usize) {
    let straight = s.is_straight(seg);
    let mut out = s.split(seg, u);
    if straight && let Some([a, m, b]) = out.anchors.get(seg..seg + 3).and_then(|w| <[Anchor; 3]>::try_from(w).ok()) {
        out.anchors[seg + 1].h_in = Some(a.at.sub(m.at).scale(1.0 / 3.0));
        out.anchors[seg + 1].h_out = Some(b.at.sub(m.at).scale(1.0 / 3.0));
    }
    (out, seg + 1)
}

/// Stroke `s` without handle `k` (none: its last two stay).
pub fn removed(s: &Shape, k: usize) -> Option<Shape> {
    let mut out = s.without_anchor(k)?;
    if forward(s) != Some(true) {
        return Some(out);
    }
    let mut was = places(&s.anchors);
    was.remove(k);
    let moved: Vec<bool> = (0..out.anchors.len()).map(|j| j == k || j + 1 == k).collect();
    // (Those two only: `settled` does their neighbours too.)
    let kept = out.anchors.clone();
    settled(&mut out.anchors, &moved, &was);
    for (j, a) in kept.into_iter().enumerate().filter(|(j, _)| !moved[*j]) {
        out.anchors[j] = a;
    }
    Some(out)
}

#[cfg(test)]
mod tests;
