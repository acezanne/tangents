//! Note handles on steps: a flat line, or level runs joined by upright strokes (what playing
//! in the margin, the extractors and the "steps" switch make; see `model::fit_curve`). Each run
//! is a note, so its handle moves the run itself; nothing is pulled or fitted, the path stays
//! steps.
//!
//! - **Pitch**: the run goes up or down by whole lines; the others stay.
//! - **Time**: the run moves by whole grid steps, as long as it was. The runs before and after
//!   it are squeezed or pulled along in proportion, each staying on the grid and at least a step
//!   long, the shape's start and end staying (but where the run moved is the first or last);
//!   alone, only the two runs beside it give or take.
//! - **Length**: the run's end moves; the runs after it are squeezed or pulled along to the
//!   shape's end, which stays. The last run's end is the shape's: it moves. (A length for one
//!   note alone is kept on the note, see `shapes::NoteMark::len`, not in the path.)

use crate::model::shapes::{Anchor, NoteMark, Pt, Shape};

const EPS: f64 = 1e-6;

/// One level run of a path in steps: from when to when, on which degree, and what the note
/// that starts with it was given of its own.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Run {
    pub from: f64,
    pub to: f64,
    pub d: f64,
    pub mark: Option<NoteMark>,
}

/// The runs of `s`, if its path is steps: corners only, every stroke level (a run) or upright,
/// time never going back, the runs following on from one another.
pub fn runs(s: &Shape) -> Option<Vec<Run>> {
    if s.is_made() || s.anchors.len() < 2 || s.anchors.iter().any(Anchor::has_handles) {
        return None;
    }
    let mut out: Vec<Run> = Vec::new();
    for w in s.anchors.windows(2) {
        let (a, b) = (w[0], w[1]);
        let (dt, dd) = (b.at.t - a.at.t, b.at.d - a.at.d);
        if dt.abs() < EPS {
            continue;
        }
        if dt < 0.0 || dd.abs() > EPS || out.last().is_some_and(|r| (r.to - a.at.t).abs() > EPS) {
            return None;
        }
        out.push(Run { from: a.at.t, to: b.at.t, d: a.at.d, mark: a.note });
    }
    (!out.is_empty()).then_some(out)
}

/// The run the note read at `t` is: the one over that time (the later of two that meet there).
pub fn index(runs: &[Run], t: f64) -> Option<usize> {
    runs.iter().rposition(|r| r.from <= t + EPS && t < r.to - EPS).or_else(|| runs.iter().rposition(|r| (r.to - t).abs() < EPS))
}

/// `s` with its path made of `runs`.
fn built(s: &Shape, runs: &[Run]) -> Shape {
    let mut anchors = Vec::with_capacity(2 * runs.len());
    for r in runs {
        anchors.push(Anchor { note: r.mark, ..Anchor::corner(Pt::new(r.from, r.d)) });
        anchors.push(Anchor::corner(Pt::new(r.to, r.d)));
    }
    Shape { anchors, ..s.clone() }
}

fn on_grid(t: f64, step: f64) -> f64 {
    (t / step).round() * step
}

/// The places `b` (in order) spread in proportion from `first` to `last` (where its own first
/// and last go), on the grid, a step apart at least.
fn spread(b: &[f64], first: f64, last: f64, step: f64) -> Vec<f64> {
    let n = b.len();
    let span = (b[n - 1] - b[0]).max(EPS);
    let mut out: Vec<f64> = b.iter().map(|t| on_grid(first + (t - b[0]) / span * (last - first), step)).collect();
    (out[0], out[n - 1]) = (first, last);
    for j in 1..n - 1 {
        out[j] = out[j].max(out[j - 1] + step);
    }
    for j in (1..n - 1).rev() {
        out[j] = out[j].min(out[j + 1] - step);
    }
    out
}

/// Whole steps within `lo..=hi` (beats; either may be endless) nearest `moves`.
fn held(moves: i64, lo: f64, hi: f64, step: f64) -> i64 {
    let lo = if lo.is_finite() { (lo / step - EPS).ceil() as i64 } else { i64::MIN };
    let hi = if hi.is_finite() { (hi / step + EPS).floor() as i64 } else { i64::MAX };
    moves.clamp(lo.min(0), hi.max(0))
}

/// The runs before run `k` and after it spread again after it moved or its end did (`was`: as
/// it was before): those before between the shape's start and its new start, those after
/// between its new end and the shape's end.
fn respread(runs: &mut [Run], k: usize, was: Run, step: f64) {
    if k > 0 {
        let starts: Vec<f64> = runs[..k].iter().map(|r| r.from).chain([was.from]).collect();
        let new = spread(&starts, starts[0], runs[k].from, step);
        for j in 0..k {
            (runs[j].from, runs[j].to) = (new[j], new[j + 1]);
        }
    }
    if k + 1 < runs.len() {
        let ends: Vec<f64> = std::iter::once(was.to).chain(runs[k + 1..].iter().map(|r| r.to)).collect();
        let new = spread(&ends, runs[k].to, ends[ends.len() - 1], step);
        for (j, r) in runs[k + 1..].iter_mut().enumerate() {
            (r.from, r.to) = (new[j], new[j + 1]);
        }
    }
}

/// Steps `s` (its `runs`) with run `k` moved by `lines` pitch lines and `moves` grid steps of
/// `step` beats (`alone`: only the runs beside it give or take).
pub fn pulled(s: &Shape, runs: &[Run], k: usize, lines: i64, moves: i64, alone: bool, step: f64) -> Shape {
    let mut runs = runs.to_vec();
    let n = runs.len();
    let Some(r) = runs.get(k).copied() else { return s.clone() };
    runs[k].d += lines as f64;
    let (before, after) = (k, n - 1 - k);
    // Room: alone, the runs beside it keep a step (or what they have); else every run does.
    let keep = |r: &Run| step.min(r.to - r.from);
    let lo = match (before, alone) {
        (0, _) => f64::NEG_INFINITY,
        (_, true) => runs[k - 1].from + keep(&runs[k - 1]) - r.from,
        (_, false) => runs[0].from + before as f64 * step - r.from,
    };
    let hi = match (after, alone) {
        (0, _) => f64::INFINITY,
        (_, true) => runs[k + 1].to - keep(&runs[k + 1]) - r.to,
        (_, false) => runs[n - 1].to - after as f64 * step - r.to,
    };
    let dt = held(moves, lo, hi, step) as f64 * step;
    if dt != 0.0 {
        (runs[k].from, runs[k].to) = (r.from + dt, r.to + dt);
        if alone {
            if before > 0 {
                runs[k - 1].to = runs[k].from;
            }
            if after > 0 {
                runs[k + 1].from = runs[k].to;
            }
        } else {
            respread(&mut runs, k, r, step);
        }
    }
    built(s, &runs)
}

/// Steps `s` (its `runs`), its pulse unlocked, with the note begun at `from` taken to time `to`
/// and degree `d`, its level with it: from `to` on as far as the level it was on, or the one it
/// lands on, went, never into the next note's (`next`: where that begins). What it left is on
/// the level before it.
pub fn carried(s: &Shape, runs: &[Run], from: f64, to: f64, next: Option<f64>, d: f64) -> Shape {
    let mut runs = runs.to_vec();
    let mark = super::mark_at(s, from);
    let next = next.unwrap_or(f64::INFINITY);
    // (Room for its level, at the path's end.)
    let to = to.min(runs[runs.len() - 1].to - super::FREE_GAP).max(runs[0].from);
    if let Some(k) = runs.iter().position(|r| r.from + EPS < to && to < r.to - EPS) {
        let r = runs[k];
        runs[k].to = to;
        runs.insert(k + 1, Run { from: to, mark: None, ..r });
    }
    let level = |k: usize| {
        let on = runs[k..].iter().take_while(|r| (r.d - runs[k].d).abs() < EPS && r.from < next - EPS);
        on.last().map_or(runs[k].to, |r| r.to)
    };
    let at = |t: f64| runs.iter().position(|r| (r.from - t).abs() < EPS);
    let Some(land) = at(to) else { return s.clone() };
    let end = at(from).map_or(to, level).max(level(land));
    let before = at(from).and_then(|k| k.checked_sub(1)).map(|k| runs[k].d);
    for r in &mut runs {
        if (r.from - from).abs() < EPS {
            r.mark = None;
        }
        if r.from >= to - EPS && r.from < end - EPS {
            r.d = d;
        } else if r.from >= from - EPS && r.from < to - EPS {
            r.d = before.unwrap_or(r.d);
        }
    }
    runs[land].mark = mark;
    built(s, &runs)
}

/// Steps `s` (its `runs`) with run `k` ending at `end` (beats): the runs after it squeezed or
/// pulled along, the shape's end staying; the last run's end is the shape's and moves. On the
/// grid, a step long at least (`free`: where it is asked, an eighth of a step at least).
pub fn resized(s: &Shape, runs: &[Run], k: usize, end: f64, free: bool, step: f64) -> Shape {
    let mut runs = runs.to_vec();
    let n = runs.len();
    let Some(r) = runs.get(k).copied() else { return s.clone() };
    if k + 1 == n {
        runs[k].to = if free { end.max(r.from + step / 8.0) } else { on_grid(end, step).max(r.from + step) };
        return built(s, &runs);
    }
    let room = runs[n - 1].to - (n - 1 - k) as f64 * step;
    let to = on_grid(end, step).min(room).max(r.from + step);
    if to <= r.from + EPS || to > room + EPS {
        return s.clone();
    }
    runs[k].to = to;
    // Only the runs after it: those before stay.
    let ends: Vec<f64> = std::iter::once(r.to).chain(runs[k + 1..].iter().map(|x| x.to)).collect();
    let new = spread(&ends, to, ends[ends.len() - 1], step);
    for (j, x) in runs[k + 1..].iter_mut().enumerate() {
        (x.from, x.to) = (new[j], new[j + 1]);
    }
    built(s, &runs)
}
