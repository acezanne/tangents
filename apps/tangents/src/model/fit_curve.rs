//! Shapes from notes as curves, and any shape as steps and back. Pure and unit tested.
//!
//! # Curves from staircases
//!
//! MIDI extract, audio extract and the margin strip build each phrase as a staircase: a
//! horizontal run per note joined by upright strokes. [`curve_of`] turns one into the smooth
//! curve with the fewest anchors that renders exactly the same notes (see `model::render`):
//!
//! - *Constraints.* The renderer only looks at the path where each played cell begins (its grid
//!   line, or the shape's start): there the curve must lie within [`MARGIN`] of the line the
//!   staircase plays. The curve spans the same times as the staircase and never turns back in
//!   time, so the same cells are played.
//! - *Curve.* A monotone cubic (Fritsch–Carlson tangents, Brodlie's weights) through a subset
//!   of candidate points: each note's first and last grid line on its line, the midpoints of the
//!   moves between notes, the shape's end. Between two anchors it never leaves their range, so
//!   handles never overshoot into another line's band; the handles' time length is a third of
//!   the segment, so the path is a function of time.
//! - *Search.* The start and end, then the notes that turn (peaks and troughs). While a
//!   constraint is broken, the nearby candidate that leaves the fewest broken is added; then any
//!   anchor that is not needed is taken out again. With every candidate in, the curve meets
//!   every constraint, so the search always ends.
//! - *Proof.* The result is rendered with the real renderer and must give exactly the
//!   staircase's notes, with no more anchors; else the staircase stays. Short notes and runs
//!   take far fewer anchors; a note held over several grid lines next to a leap needs one where
//!   it begins and one where it ends (flat between, so its grid lines stay on its line), as many
//!   as the staircase, smoothly joined.
//!
//! A single curve cannot rest or strike one pitch twice running (it would hold). The producers
//! already start a new shape at a rest and at a repeated pitch, so each phrase is one curve.
//!
//! # Steps and back
//!
//! Any note shape can be forced into steps ([`to_steps`]): its path becomes the staircase of the
//! notes it plays now, and the shape as it was is kept ([`Stairs`]), so turning steps off
//! ([`from_steps`]) brings it back exactly. A shape made as steps keeps nothing; turning it off
//! fits a curve.

use crate::model::grid::Steps;
use crate::model::margin_play;
use crate::model::notes::NoteKey;
use crate::model::render::{ScaleMap, cells_of, line_of, render};
use crate::model::shapes::{Anchor, Pt, Shape};
use serde::{Deserialize, Serialize};

/// How far from its line the curve may be where a cell is sampled (a line's band is ±0.5).
pub const MARGIN: f64 = 0.4;

/// A shape in steps: the shape as it was before (none: it was made as steps).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Stairs {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub was: Option<Shape>,
}

/// The number of cells of an arrangement `total` ticks long.
fn cells(steps: Steps, total: i64) -> i64 {
    if total > 0 { steps.index(total - 1) + 1 } else { 0 }
}

/// The notes one shape renders.
fn notes(shape: &Shape, scale: &ScaleMap, steps: Steps, total: i64) -> Vec<NoteKey> {
    render(std::slice::from_ref(shape), scale, steps, total).into_iter().map(|r| r.key).collect()
}

/// The shapes producers made from notes (staircases) as curves (`curve`) or kept as steps; a
/// staircase no curve plays exactly stays one. Either way a staircase of several notes is
/// marked as steps (see [`Stairs`]).
pub fn from_notes(shapes: Vec<Shape>, curve: bool, scale: &ScaleMap, steps: Steps, total: i64) -> Vec<Shape> {
    shapes
        .into_iter()
        .map(|s| match curve.then(|| curve_of(&s, scale, steps, total)).flatten() {
            Some(c) => c,
            None if s.anchors.len() > 2 => Shape { stairs: Some(Box::default()), ..s },
            None => s,
        })
        .collect()
}

/// The curve with the fewest anchors that renders exactly what `shape` does, if it has no more
/// anchors than the shape (see the module notes).
pub fn curve_of(shape: &Shape, scale: &ScaleMap, steps: Steps, total: i64) -> Option<Shape> {
    if shape.block.is_some() || shape.wave.is_some() || shape.env.is_some() || shape.mod_curve || !shape.xf.is_default() || !shape.tangents.is_empty()
    {
        return None;
    }
    let pts = shape.flatten();
    if pts.windows(2).any(|w| w[1].t < w[0].t) {
        return None;
    }
    let (t0, t1) = (pts.first()?.t, pts.last()?.t);
    let step = steps.beats();
    let targets: Vec<(f64, i64)> =
        cells_of(shape, step, cells(steps, total)).into_iter().map(|(k, d)| ((k as f64 * step).max(t0), line_of(d))).collect();
    if targets.len() < 2 || t1 <= t0 {
        return None;
    }
    let anchors = handles(&fit(&targets, t1)?);
    if anchors.len() > shape.anchors.len() {
        return None;
    }
    let out = Shape { anchors, stairs: None, tidy: None, ink: None, ..shape.clone() };
    (notes(&out, scale, steps, total) == notes(shape, scale, steps, total)).then_some(out)
}

/// A candidate anchor, and the run of notes it belongs to.
#[derive(Clone, Copy)]
struct Cand {
    at: Pt,
    run: usize,
    /// On the run's line (not a move's midpoint).
    note: bool,
}

/// The candidates for `targets` (time, line) and the end at `end`, in time order, and the runs'
/// lines.
fn candidates(targets: &[(f64, i64)], end: f64) -> (Vec<Cand>, Vec<i64>) {
    // Runs: (first time, last time, line).
    let mut runs: Vec<(f64, f64, i64)> = Vec::new();
    for &(t, l) in targets {
        match runs.last_mut() {
            Some(r) if r.2 == l => r.1 = t,
            _ => runs.push((t, t, l)),
        }
    }
    let mut out = Vec::new();
    for (j, &(a, b, l)) in runs.iter().enumerate() {
        out.push(Cand { at: Pt::new(a, l as f64), run: j, note: true });
        if b > a {
            out.push(Cand { at: Pt::new(b, l as f64), run: j, note: true });
        }
        if let Some(&(na, _, nl)) = runs.get(j + 1) {
            out.push(Cand { at: Pt::new((b + na) / 2.0, (l + nl) as f64 / 2.0), run: j, note: false });
        }
    }
    let last = runs.last().map_or(0.0, |r| r.2 as f64);
    if end > out.last().map_or(f64::NEG_INFINITY, |c| c.at.t) + 1e-9 {
        out.push(Cand { at: Pt::new(end, last), run: runs.len() - 1, note: true });
    }
    (out, runs.iter().map(|r| r.2).collect())
}

/// Whether run `j` of `lines` turns (a peak or a trough).
fn turns(lines: &[i64], j: usize) -> bool {
    j > 0 && j + 1 < lines.len() && (lines[j] - lines[j - 1]).signum() * (lines[j + 1] - lines[j]).signum() < 0
}

/// The fewest of the candidates through which the monotone curve meets every target.
fn fit(targets: &[(f64, i64)], end: f64) -> Option<Vec<Pt>> {
    let (cands, lines) = candidates(targets, end);
    let n = cands.len();
    if n < 2 {
        return None;
    }
    let mut on: Vec<bool> = cands.iter().enumerate().map(|(i, c)| i == 0 || i == n - 1 || (c.note && turns(&lines, c.run))).collect();
    let pick = |on: &[bool]| -> Vec<Pt> { cands.iter().zip(on).filter(|(_, k)| **k).map(|(c, _)| c.at).collect() };
    let broken = |on: &[bool]| broken(&pick(on), targets);
    loop {
        let bad = broken(&on);
        let Some(&first) = bad.first() else { break };
        let t = targets[first].0;
        // The unused candidates nearest the broken target, two on each side.
        let mut near: Vec<usize> = (0..n).filter(|i| !on[*i]).collect();
        near.sort_by(|a, b| (cands[*a].at.t - t).abs().total_cmp(&(cands[*b].at.t - t).abs()));
        near.truncate(4);
        let best = near.into_iter().min_by_key(|i| {
            let mut tried = on.clone();
            tried[*i] = true;
            broken(&tried).len()
        })?;
        on[best] = true;
    }
    prune(&mut on, |on| broken(on).is_empty());
    Some(pick(&on))
}

/// Takes out every inner anchor that `ok` does without, until none is.
fn prune(on: &mut [bool], ok: impl Fn(&[bool]) -> bool) {
    let n = on.len();
    let mut changed = true;
    while changed {
        changed = false;
        for i in 1..n.saturating_sub(1) {
            if on[i] {
                on[i] = false;
                if ok(on) {
                    changed = true;
                } else {
                    on[i] = true;
                }
            }
        }
    }
}

/// The monotone tangents (degrees per beat) at `pts`.
fn tangents(pts: &[Pt]) -> Vec<f64> {
    let n = pts.len();
    let h: Vec<f64> = pts.windows(2).map(|w| w[1].t - w[0].t).collect();
    let s: Vec<f64> = pts.windows(2).zip(&h).map(|(w, h)| (w[1].d - w[0].d) / h).collect();
    (0..n)
        .map(|i| {
            if i == 0 {
                return s[0];
            }
            if i == n - 1 {
                return s[n - 2];
            }
            let (a, b) = (s[i - 1], s[i]);
            if a * b <= 0.0 {
                return 0.0;
            }
            let (w1, w2) = (2.0 * h[i] + h[i - 1], h[i] + 2.0 * h[i - 1]);
            (w1 + w2) / (w1 / a + w2 / b)
        })
        .collect()
}

/// The curve's degree at `t` (inside the anchors' span).
fn value(pts: &[Pt], m: &[f64], t: f64) -> f64 {
    let i = pts.partition_point(|p| p.t <= t).clamp(1, pts.len() - 1) - 1;
    let (a, b) = (pts[i], pts[i + 1]);
    let h = b.t - a.t;
    let u = ((t - a.t) / h).clamp(0.0, 1.0);
    let (u2, u3) = (u * u, u * u * u);
    (2.0 * u3 - 3.0 * u2 + 1.0) * a.d + (u3 - 2.0 * u2 + u) * h * m[i] + (-2.0 * u3 + 3.0 * u2) * b.d + (u3 - u2) * h * m[i + 1]
}

/// The targets (indices) the curve through `pts` misses.
fn broken(pts: &[Pt], targets: &[(f64, i64)]) -> Vec<usize> {
    let m = tangents(pts);
    targets.iter().enumerate().filter(|(_, (t, l))| (value(pts, &m, *t) - *l as f64).abs() > MARGIN).map(|(i, _)| i).collect()
}

/// Anchors through `pts` with the monotone curve's handles (a third of each segment's time).
pub fn handles(pts: &[Pt]) -> Vec<Anchor> {
    let m = tangents(pts);
    let n = pts.len();
    (0..n)
        .map(|i| {
            let h_in = (i > 0).then(|| {
                let h = (pts[i].t - pts[i - 1].t) / 3.0;
                Pt::new(-h, -h * m[i])
            });
            let h_out = (i + 1 < n).then(|| {
                let h = (pts[i + 1].t - pts[i].t) / 3.0;
                Pt::new(h, h * m[i])
            });
            Anchor { at: pts[i], h_in, h_out, note: None }
        })
        .collect()
}

/// `shape` forced into steps: the staircase of the notes it plays now, the shape kept to go
/// back to. None for a block chord, a modulation curve, one already in steps, or one whose
/// notes a single staircase cannot play (a rest between them).
pub fn to_steps(shape: &Shape, scale: &ScaleMap, steps: Steps, total: i64) -> Option<Shape> {
    if shape.block.is_some() || shape.mod_curve || shape.stairs.is_some() {
        return None;
    }
    let k = crate::model::shape_xf::per_semitone(scale.len());
    let played = crate::model::physics::played(&crate::model::shape_xf::applied(shape, k)).into_owned();
    let mut keys = notes(&played, scale, steps, total);
    keys.sort_by_key(|k| k.start);
    let placed: Vec<margin_play::Placed> = keys.iter().map(|k| (k.pitch, k.start, k.start + k.length)).collect();
    let [stair] = <[Shape; 1]>::try_from(margin_play::shapes_of(&placed, shape.inst, scale)).ok()?;
    let out = Shape {
        inst: shape.inst,
        anchors: stair.anchors,
        velocity: shape.velocity,
        nudge_ms: shape.nudge_ms,
        group: shape.group.clone(),
        id: shape.id,
        link: shape.link,
        stairs: Some(Box::new(Stairs { was: Some(shape.clone()) })),
        ..Shape::default()
    };
    let mut again = notes(&out, scale, steps, total);
    again.sort_by_key(|k| k.start);
    (again == keys).then_some(out)
}

/// `shape` (in steps) back as it was, or for one made as steps the curve that plays its notes
/// (none if there is none). Its instrument, velocity, timing and group stay as they are now.
pub fn from_steps(shape: &Shape, scale: &ScaleMap, steps: Steps, total: i64) -> Option<Shape> {
    let stairs = shape.stairs.as_deref()?;
    let back = match &stairs.was {
        Some(w) => w.clone(),
        None => curve_of(&Shape { stairs: None, ..shape.clone() }, scale, steps, total)?,
    };
    Some(Shape {
        inst: shape.inst,
        velocity: shape.velocity,
        nudge_ms: shape.nudge_ms,
        group: shape.group.clone(),
        id: shape.id,
        link: shape.link,
        stairs: None,
        ..back
    })
}

#[cfg(test)]
mod tests;
