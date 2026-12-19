//! Note handles: the simplified top layer for editing a curve by its notes.
//!
//! A highlighted curve shows one handle per note it renders, on the curve where the renderer
//! reads that note's pitch (its first cell's grid line, see `model::render`): the point that
//! decides the note. Dragging a handle moves its note, and the curve with it:
//!
//! - **Pitch** in whole pitch lines (the note lands on the line nearest the pointer), **time**
//!   in whole grid steps (on the step nearest the pointer).
//! - The note itself (its cells, from its first to its last) moves rigidly: anchors are put
//!   (exactly, the curve unchanged: a de Casteljau split) where its first and last cells are
//!   read, and everything between them moves by exactly the lines and steps asked for, so the
//!   note lands where the handle is dropped (no iterating needed: the renderer reads the moved
//!   anchors themselves).
//! - Around it the curve is **pulled** along: anchors within [`PULL_BEATS`] (at least two grid
//!   steps) move by a raised-cosine falloff of their distance in time (1 at the note, 0 at the
//!   reach), so neighbouring notes may follow part way (rounded to their lines). Time is pulled
//!   by a piecewise-linear warp that is 1:1 at the reach and translates the note, so time never
//!   folds back (the move is held short of that).
//! - **Alt** moves only this note: the falloff runs from the neighbours' own reading points
//!   (anchors put there too), so every other note keeps its pitch and its start.
//! - The curve's two **end points** never move with the pull; only when they are part of the
//!   note dragged (a note read at the curve's start).
//!
//! A double-click on the curve between two handles begins a note there ([`insert_time`]): on
//! the nearest free grid step inside the note before, or, where that note is a single step,
//! half way to the next one (off the grid). Such a start, and a note's manual timing offset,
//! are kept on the anchor where the note starts (`shapes::NoteMark`).

use crate::model::grid::Steps;
use crate::model::render::{Open, ScaleMap, ShapeNote, degree_on, shape_notes};
use crate::model::shapes::{CURVE_STEPS, NoteMark, Pt, Shape};

/// How far (beats) the pull reaches either side of the note dragged.
pub const PULL_BEATS: f64 = 1.0;
/// Times this close (beats) are the same.
const EPS: f64 = 1e-6;

/// The notes shape `s` renders (as it plays: in `scale`, on `steps`, `total` ticks long), in
/// time order, with where each is read.
pub fn grips(s: &Shape, scale: &ScaleMap, steps: Steps, total: i64) -> Vec<ShapeNote> {
    shape_notes(s, 0, scale, steps, total, &Open)
}

/// Where note `n`'s handle sits: on the curve, where its pitch is read.
pub fn spot(s: &Shape, n: &ShapeNote) -> Pt {
    Pt::new(n.from, degree_on(s, n.from).unwrap_or(n.line as f64))
}

/// Whether shape `s` takes note handles: a hand-edited curve that plays notes (not a wave, a
/// distorted shape, a block chord, a modulation curve, steps, or a straight two-point line,
/// whose two anchors are handles enough).
pub fn takes(s: &Shape) -> bool {
    let curved = s.anchors.len() > 2 || s.anchors.iter().any(|a| a.has_handles());
    !s.is_made() && !s.mod_curve && s.stairs.is_none() && curved && crate::model::physics::notes_tangent(s).is_none()
}

/// Rises smoothly from 0 at `x` = 0 to 1 at `x` = 1.
fn rise(x: f64) -> f64 {
    let x = x.clamp(0.0, 1.0);
    0.5 - 0.5 * (std::f64::consts::PI * x).cos()
}

/// Segment and parameter where the path is at time `t`, reached latest along it.
fn locate(s: &Shape, t: f64) -> Option<(usize, f64)> {
    for seg in (0..s.anchors.len().saturating_sub(1)).rev() {
        let n = if s.is_straight(seg) { 1 } else { CURVE_STEPS };
        let at = |u: f64| s.point_at(seg, u).map_or(f64::NAN, |p| p.t);
        for i in (0..n).rev() {
            let (u0, u1) = (i as f64 / n as f64, (i + 1) as f64 / n as f64);
            let (a, b) = (at(u0), at(u1));
            if !(a.min(b) <= t && t <= a.max(b)) || (a - b).abs() < 1e-12 {
                continue;
            }
            let (mut lo, mut hi, up) = (u0, u1, b > a);
            for _ in 0..60 {
                let m = (lo + hi) / 2.0;
                if (at(m) < t) == up {
                    lo = m;
                } else {
                    hi = m;
                }
            }
            let u = (lo + hi) / 2.0;
            return (u > 1e-9 && u < 1.0 - 1e-9).then_some((seg, u));
        }
    }
    None
}

/// The same shape with an anchor where the path is at time `t` (the curve unchanged), and its
/// index; none where the path does not reach `t`.
pub fn with_anchor_at(s: &Shape, t: f64) -> (Shape, Option<usize>) {
    if let Some(i) = s.anchors.iter().rposition(|a| (a.at.t - t).abs() < EPS) {
        return (s.clone(), Some(i));
    }
    let Some((seg, u)) = locate(s, t) else { return (s.clone(), None) };
    let mut anchors = s.split(seg, u).anchors;
    // Exactly at `t`, on the degree the renderer read there (the split's point is the curve's
    // own; the renderer reads a polyline of it).
    if let (Some(a), Some(d)) = (anchors.get_mut(seg + 1), degree_on(s, t)) {
        a.at = Pt::new(t, d);
    }
    (Shape { anchors, ..s.clone() }, Some(seg + 1))
}

/// Shape `s` with note `i` of `notes` (its [`grips`]) moved by `lines` pitch lines and `moves`
/// grid steps of `step` beats, pulling the curve round it along (`alone`: only this note).
pub fn pulled(s: &Shape, notes: &[ShapeNote], i: usize, lines: i64, moves: i64, alone: bool, step: f64) -> Shape {
    let Some(g) = notes.get(i).copied() else { return s.clone() };
    let prev = i.checked_sub(1).and_then(|j| notes.get(j)).copied();
    let next = notes.get(i + 1).copied();
    let mut s = s.clone();
    let reach = PULL_BEATS.max(2.0 * step);
    // Anchors where the note is read and where the pull ends (alone: at the neighbours' own
    // reading points), so the move is exact there and stays local.
    let mut keys = vec![g.from, g.last];
    if alone {
        keys.push(prev.map_or(g.from - step, |n| n.last));
        keys.push(next.map_or(g.last + step, |n| n.from));
    } else if lines != 0 {
        keys.extend([g.from - reach, g.last + reach]);
    }
    for t in keys {
        s = with_anchor_at(&s, t).0;
    }
    let inside = |t: f64| t >= g.from - EPS && t <= g.last + EPS;
    // Pitch: 1 on the note, falling off round it.
    let left = if alone { prev.map_or(g.from - step, |n| n.last) } else { g.from - reach };
    let right = if alone { next.map_or(g.last + step, |n| n.from) } else { g.last + reach };
    let weight = |t: f64| {
        if inside(t) {
            1.0
        } else if t < g.from {
            rise((t - left) / (g.from - left).max(EPS))
        } else {
            rise((right - t) / (right - g.last).max(EPS))
        }
    };
    let last = s.anchors.len().saturating_sub(1);
    let pinned = |k: usize, t: f64| (k == 0 || k == last) && !inside(t);
    let n = lines as f64;
    for (k, a) in s.anchors.iter_mut().enumerate() {
        if !pinned(k, a.at.t) {
            a.at.d += n * weight(a.at.t);
        }
    }
    if moves == 0 {
        return s;
    }
    // Time: a warp fixed at the knots, the note translated, the ends held.
    let (t0, t1) = (s.anchors.first().map_or(0.0, |a| a.at.t), s.anchors.last().map_or(0.0, |a| a.at.t));
    let pad = (moves.unsigned_abs() as f64 * step * 2.0).max(reach);
    let (lk, rk) = if alone {
        (prev.map_or(t0, |n| n.from), next.map_or(t1, |n| n.last))
    } else {
        (g.from - pad, g.last + pad)
    };
    let any_left = s.anchors.iter().any(|a| a.at.t < g.from - EPS);
    let any_right = s.anchors.iter().any(|a| a.at.t > g.last + EPS);
    let lk = lk.max(t0.min(g.from));
    let rk = rk.min(t1.max(g.last));
    let lo = if any_left { ((lk - g.from) / step).floor() as i64 + 1 } else { i64::MIN };
    let hi = if any_right { ((rk - g.last) / step).ceil() as i64 - 1 } else { i64::MAX };
    let moves = moves.clamp(lo.min(0), hi.max(0));
    let dt = moves as f64 * step;
    let slope_l = if g.from - lk > EPS { (g.from + dt - lk) / (g.from - lk) } else { 1.0 };
    let slope_r = if rk - g.last > EPS { (rk - g.last - dt) / (rk - g.last) } else { 1.0 };
    let warp = |t: f64| -> (f64, f64) {
        if inside(t) {
            (t + dt, 1.0)
        } else if t < g.from {
            if t <= lk { (t, 1.0) } else { (lk + (t - lk) * slope_l, slope_l) }
        } else if t >= rk {
            (t, 1.0)
        } else {
            (rk - (rk - t) * slope_r, slope_r)
        }
    };
    for a in &mut s.anchors {
        let (t, k) = warp(a.at.t);
        a.at.t = t;
        a.h_in = a.h_in.map(|h| Pt::new(h.t * k, h.d));
        a.h_out = a.h_out.map(|h| Pt::new(h.t * k, h.d));
    }
    s
}

/// Where a double-click at time `t` on the curve between two of its handles begins a note
/// (`notes` its [`grips`], `step` the grid in beats): the nearest grid step inside the note
/// before that is not a note's start already; where there is none (that note is a single
/// step), half way between its handle and the next (or its end): off the grid.
pub fn insert_time(notes: &[ShapeNote], t: f64, step: f64) -> Option<f64> {
    let q = soundcraft_time::TICKS_PER_QUARTER as f64;
    let prev = notes.iter().rev().find(|n| n.from <= t + EPS)?;
    let next = notes.iter().find(|n| n.from > prev.from + EPS);
    let end = (prev.key.end() as f64 / q).min(next.map_or(f64::INFINITY, |n| n.from));
    let k0 = (prev.from / step).floor() as i64 + 1;
    let k1 = (prev.last / step + EPS).floor() as i64;
    let free = (k0..=k1).map(|k| k as f64 * step).filter(|g| *g > prev.from + EPS && !notes.iter().any(|n| (n.from - g).abs() < EPS));
    free.min_by(|a, b| (a - t).abs().total_cmp(&(b - t).abs())).or_else(|| (end > prev.from + EPS && end.is_finite()).then(|| (prev.from + end) / 2.0))
}

/// The same shape with a note begun at time `t` (an anchor there marked; the curve unchanged).
pub fn with_note_start(s: &Shape, t: f64) -> Shape {
    marked(s, t, |m| m.start = true)
}

/// The same shape with the note read at time `t` given manual offset `ms` (none: the shape's).
pub fn with_nudge(s: &Shape, t: f64, ms: Option<f32>) -> Shape {
    marked(s, t, |m| m.nudge_ms = ms)
}

/// The manual offset of the note read at time `t`, if it has its own.
pub fn nudge_at(s: &Shape, t: f64) -> Option<f32> {
    s.anchors.iter().rev().find(|a| (a.at.t - t).abs() < EPS).and_then(|a| a.note).and_then(|m| m.nudge_ms)
}

fn marked(s: &Shape, t: f64, f: impl FnOnce(&mut NoteMark)) -> Shape {
    let (mut s, at) = with_anchor_at(s, t);
    if let Some(a) = at.and_then(|i| s.anchors.get_mut(i)) {
        let mut m = a.note.unwrap_or_default();
        f(&mut m);
        a.note = (!m.is_empty()).then_some(m);
    }
    s
}

#[cfg(test)]
mod tests;
