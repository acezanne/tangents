//! Note handles: the simplified top layer for editing a shape by its notes.
//!
//! A highlighted shape shows one handle per note it renders, on the path where the renderer
//! reads that note's pitch (its first cell's grid line, see `model::render`): the point that
//! decides the note. From it a thin line runs to where the note ends, with a small grip there.
//!
//! Dragging a **handle** moves its note, and the shape with it:
//!
//! - **Pitch** in whole pitch lines (the note lands on the line nearest the pointer), **time**
//!   in whole grid steps (on the step nearest the pointer).
//! - On a curve the note itself (its cells, from its first to its last) moves as it is, so it
//!   lands where the handle is dropped, and the curve round it is **pulled** along: within
//!   [`PULL_BEATS`] (at least two grid steps) by a bell of its distance in time (1 at the note,
//!   0 at the reach), so neighbouring notes may follow part way (rounded to their lines). In
//!   time, what lies either side is stretched or squeezed by a map that never folds back. The
//!   curve stays smooth through all of it (see [`pull`]).
//! - **Alt** moves only this note: the bell runs from the neighbours' own reading points, so
//!   every other note keeps its pitch and its start.
//! - The shape's two **end points** never move with the pull; only when they are part of the
//!   note dragged (a note read at the shape's start).
//! - On steps (a flat line, or level runs joined by uprights) the handle moves the run itself
//!   (see [`steps`]).
//!
//! Dragging the **end grip** changes the note's length, on the grid (`free`: off it):
//!
//! - In a connected shape the notes after it are squeezed or pulled along in proportion, the
//!   shape's start and end staying: the place where the next note begins moves, the note's
//!   turn into it kept as it is.
//! - **Alone** (alt), for a shape's last note on a curve, or off the grid, the note is given a
//!   length of its own (`shapes::NoteMark::len`): it sounds that long whatever the path holds
//!   it for, and nothing else changes. Back at the length the path gives it, that goes again.
//!
//! A double-click on the path between two handles begins a note there ([`insert_time`]): on
//! the nearest free grid step inside the note before, or, where that note is a single step,
//! half way to the next one (off the grid). Such a start, a note's manual timing offset and a
//! length of its own are kept on the anchor where the note starts (`shapes::NoteMark`); so is
//! its accidental (see [`accidental`]).
//!
//! A double-click on a handle **removes** its note ([`with_removed`]): it stops sounding and
//! its time is a rest until the next note (the note before is not held over it). The mark
//! keeps everything else the note had (accidental, timing, length, slides), without effect;
//! a faint hollow ring stays where it was read ([`removed`]), and a double-click there brings
//! it back as it was.

pub mod accidental;
pub mod pull;
pub mod slide;
pub mod steps;

use crate::model::grid::Steps;
use crate::model::render::{Open, ScaleMap, ShapeNote, degree_on, line_of, shape_notes};
use crate::model::shapes::{Anchor, CURVE_STEPS, NoteMark, Pt, Shape};

/// How far (beats) the pull reaches either side of the note dragged.
pub const PULL_BEATS: f64 = 1.0;
/// Times this close (beats) are the same.
pub(crate) const EPS: f64 = 1e-6;
const Q: f64 = soundcraft_time::TICKS_PER_QUARTER as f64;

/// The notes shape `s` renders (as it plays: in `scale`, on `steps`, `total` ticks long), in
/// the order they lie along it, with where each is read. A note taken into another's slide
/// (see `render::slid`) has none: the slide plays that stretch.
pub fn grips(s: &Shape, scale: &ScaleMap, steps: Steps, total: i64) -> Vec<ShapeNote> {
    let mut out = shape_notes(s, 0, scale, steps, total, &Open);
    out.retain(|n| !n.swallowed);
    out
}

/// Where note `n` is read on the shape: on its path.
pub fn spot(s: &Shape, n: &ShapeNote) -> Pt {
    Pt::new(n.from, degree_on(s, n.from).unwrap_or(n.line as f64))
}

/// A note's handle as it shows: its ring's place, the time its length line runs to at that
/// height, and when it sounds (ticks, from and to); its note's accidental (`acc` semitones off
/// its line, `off`: it sounds a pitch outside the scale) and its own manual timing offset (ms).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Handle {
    pub at: Pt,
    pub end: f64,
    pub on: (i64, i64),
    pub acc: i8,
    pub off: bool,
    pub nudge: Option<f32>,
    /// Its slides (see [`slide`]): their lengths (beats: into it, out of it) and where each
    /// stretch's far end is on the path (none: no slide that side).
    pub slide: [f64; 2],
    pub ends: [Option<Pt>; 2],
}

/// Note `n`'s handle (where its part of the shape shows, see `ShapeNote::turn`).
pub fn handle(s: &Shape, n: &ShapeNote) -> Handle {
    let p = spot(s, n);
    let end_of = |side: slide::SlideSide| {
        let (a, b) = slide::stretch(n, side)?;
        let t = if side == slide::SlideSide::In { a } else { b };
        degree_on(s, t).map(|d| Pt::new(t - n.turn, d))
    };
    Handle {
        at: Pt::new(p.t - n.turn, p.d),
        end: n.key.end() as f64 / Q,
        on: (n.key.start, n.key.end()),
        acc: n.acc,
        off: n.off,
        nudge: nudge_at(s, n.from),
        slide: n.slide,
        ends: [end_of(slide::SlideSide::In), end_of(slide::SlideSide::Out)],
    }
}

/// Whether shape `s` takes note handles: one whose own path plays its notes and is edited by
/// hand. Not a wave, a distorted shape or a block chord (their points are made: they show their
/// own handles), a modulation curve (it plays no notes), or a shape a physics ball plays. A wave
/// whose pulse is unlocked does (see `model::pulse`): its notes are begun by hand, on its path
/// as the generator makes it (its own handles show beside them).
pub fn takes(s: &Shape) -> bool {
    (!s.is_made() || (s.free && is_wave(s))) && takes_pulse(s)
}

/// A wave as its generator makes it (not distorted).
fn is_wave(s: &Shape) -> bool {
    s.wave.is_some() && s.env.is_none() && s.block.is_none()
}

/// Whether shape `s` has a pulse of its own (see `model::pulse`): one that takes note handles,
/// and a wave.
pub fn takes_pulse(s: &Shape) -> bool {
    (!s.is_made() || is_wave(s)) && !s.mod_curve && !s.anchors.is_empty() && crate::model::physics::notes_tangent(s).is_none()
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
/// grid steps of `step` beats, pulling the shape round it along (`alone`: only this note).
pub fn pulled(s: &Shape, notes: &[ShapeNote], i: usize, lines: i64, moves: i64, alone: bool, step: f64) -> Shape {
    let Some(g) = notes.get(i) else { return s.clone() };
    match steps::runs(s) {
        Some(runs) => match steps::index(&runs, g.from) {
            Some(k) => steps::pulled(s, &runs, k, lines, moves, alone, step),
            None => s.clone(),
        },
        None => pull::pulled(s, notes, i, lines, moves, alone, step),
    }
}

/// How a note's length is set (see the module notes).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct Sizing {
    /// Only this note: nothing else of the shape changes.
    pub alone: bool,
    /// Off the grid: as long as asked.
    pub free: bool,
}

/// Shape `s` with note `i` of `notes` (its [`grips`]) ending at `end` (beats, where it shows),
/// on a grid of `step` beats (see the module notes and [`Sizing`]); `render` gives a shape's
/// notes (its [`grips`]).
pub fn resized(s: &Shape, notes: &[ShapeNote], i: usize, end: f64, how: Sizing, step: f64, render: &dyn Fn(&Shape) -> Vec<ShapeNote>) -> Shape {
    let Some(g) = notes.get(i).copied() else { return s.clone() };
    // In the shape's own time: its start (the grid line its first cell begins on), the end
    // asked for, and the end the path gives it.
    let start = g.onset() as f64 / Q + g.turn;
    let least = if how.free { step / 8.0 } else { step };
    let want = if how.free { end + g.turn } else { ((end + g.turn) / step).round() * step }.max(start + least);
    let natural = start + g.natural as f64 / Q;
    // The path first, unless only this note is to change: the next note begins on the grid
    // line nearest the end asked for (the last run of steps ends where it is asked).
    let to = ((want / step).round() * step).max(start + step);
    let moved = match (how.alone, steps::runs(s)) {
        (true, _) => s.clone(),
        (false, Some(runs)) => match steps::index(&runs, g.from) {
            Some(k) if k + 1 == runs.len() => steps::resized(s, &runs, k, want, how.free, step),
            Some(k) => steps::resized(s, &runs, k, to, false, step),
            None => s.clone(),
        },
        (false, None) => match notes.get(i + 1).filter(|n| (n.onset() as f64 / Q + n.turn - natural).abs() < EPS) {
            Some(_) => pull::boundary_moved(s, &g, natural, to, step),
            None => s.clone(),
        },
    };
    // Then a length of its own, where the path does not give it the one asked for.
    let given = render(&moved).iter().find(|n| (n.from - g.from).abs() < EPS).map_or(g.natural, |n| n.natural) as f64 / Q;
    with_len(&moved, g.from, ((want - start - given).abs() > EPS).then_some(want - start))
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

/// The same shape with the note read at time `t` removed (`on`) or brought back.
pub fn with_removed(s: &Shape, t: f64, on: bool) -> Shape {
    marked(s, t, |m| m.removed = on)
}

/// Whether the note read at time `t` was removed by hand.
pub fn removed_at(s: &Shape, t: f64) -> bool {
    mark_at(s, t).is_some_and(|m| m.removed)
}

/// The notes shape `s` would render (as [`grips`]) that were removed by hand, in order.
pub fn removed(s: &Shape, scale: &ScaleMap, steps: Steps, total: i64) -> Vec<ShapeNote> {
    if !s.anchors.iter().any(|a| a.note.is_some_and(|m| m.removed)) {
        return Vec::new();
    }
    let mut out = shape_notes(s, 0, scale, steps, total, &Open);
    out.retain(|n| n.swallowed && removed_at(s, n.from));
    out
}

/// The manual offset of the note read at time `t`, if it has its own.
pub fn nudge_at(s: &Shape, t: f64) -> Option<f32> {
    mark_at(s, t).and_then(|m| m.nudge_ms)
}

/// The same shape with the note read at time `t` given length `len` (beats) of its own (none:
/// as long as the path holds it).
pub fn with_len(s: &Shape, t: f64, len: Option<f64>) -> Shape {
    marked(s, t, |m| m.len = len)
}

/// The length (beats) of its own the note read at time `t` has, if any.
pub fn len_at(s: &Shape, t: f64) -> Option<f64> {
    mark_at(s, t).and_then(|m| m.len)
}

fn mark_at(s: &Shape, t: f64) -> Option<NoteMark> {
    s.anchors.iter().rev().find(|a| (a.at.t - t).abs() < EPS).and_then(|a| a.note)
}

pub(crate) fn marked(s: &Shape, t: f64, f: impl FnOnce(&mut NoteMark)) -> Shape {
    let (mut s, at) = with_anchor_at(s, t);
    if let Some(a) = at.and_then(|i| s.anchors.get_mut(i)) {
        let mut m = a.note.unwrap_or_default();
        f(&mut m);
        a.note = (!m.is_empty()).then_some(m);
    }
    s
}

/// The least two notes of an unlocked shape lie apart (beats).
pub const FREE_GAP: f64 = 1.0 / 64.0;

/// Where the notes begun by hand on `s` are (beats, in order).
fn starts(s: &Shape) -> Vec<f64> {
    let mut v: Vec<f64> = s.anchors.iter().filter(|a| a.note.is_some_and(|m| m.start)).map(|a| a.at.t).collect();
    v.sort_by(f64::total_cmp);
    v
}

/// Where the note begun at `from` on an unlocked shape `s` may go in time: between the notes
/// either side of it, on the path (none: no room).
fn free_room(s: &Shape, from: f64) -> Option<(f64, f64)> {
    let (lo, hi) = s.flatten().iter().fold((f64::INFINITY, f64::NEG_INFINITY), |(a, b), p| (a.min(p.t), b.max(p.t)));
    let others = starts(s);
    let lo = others.iter().rev().find(|t| **t < from - EPS).map_or(lo, |t| t + FREE_GAP);
    let hi = others.iter().find(|t| **t > from + EPS).map_or(hi, |t| t - FREE_GAP);
    (lo <= hi).then_some((lo, hi))
}

/// On an unlocked shape `s` (see `model::pulse`), its note begun at `from` dragged by `dt` beats
/// and `dd` degrees: it lands there, on the pitch line nearest, between the notes either side of
/// it in time.
///
/// Where the path is on that line already the note slides along it, the curve as it is
/// ([`moved_free`]). Else the note takes its place on the curve with it, the curve round it
/// pulled along in pitch (`alone`: no other note's pitch changes); the other notes stay where
/// they are in time. On steps its level goes with it, the other notes' stay. A wave is a wave
/// while its notes only slide along it (less than half a line up or down); a note pulled off it
/// makes it a plain curve.
pub fn dragged_free(s: &Shape, from: f64, dt: f64, dd: f64, alone: bool) -> Shape {
    let (Some(d), Some((lo, hi))) = (degree_on(s, from), free_room(s, from)) else { return s.clone() };
    let to = (from + dt).clamp(lo, hi);
    let want = line_of(d + dd);
    if degree_on(s, to).map(line_of) == Some(want) || (s.is_made() && dd.abs() < 0.5) {
        return moved_free(s, from, to);
    }
    let s = if s.is_made() { s.plain() } else { s.clone() };
    let lines = (want - line_of(d)) as f64;
    let others: Vec<f64> = starts(&s).into_iter().filter(|t| (t - from).abs() > EPS).collect();
    match steps::runs(&s) {
        Some(runs) => steps::carried(&s, &runs, from, to, others.iter().copied().find(|t| *t > from), d + lines),
        None => pull::carried(&s, &others, from, to, lines, alone),
    }
}

/// On an unlocked shape `s` (see `model::pulse`), its note begun at `from` moved along the path
/// to time `to`, the curve as it is: anywhere between the notes either side of it (and the
/// path's ends), with all it has of its own.
pub fn moved_free(s: &Shape, from: f64, to: f64) -> Shape {
    let Some(m) = mark_at(s, from).filter(|m| m.start) else { return s.clone() };
    let Some((lo, hi)) = free_room(s, from) else { return s.clone() };
    let to = to.clamp(lo, hi);
    if (to - from).abs() < EPS {
        return s.clone();
    }
    let out = marked(&marked(s, from, |x| *x = NoteMark::default()), to, |x| *x = m);
    if mark_at(&out, to) == Some(m) { out } else { s.clone() }
}

/// On an unlocked shape `s`, a note begun at time `t` on the path (none: not on the path, or
/// too near another).
pub fn begun_free(s: &Shape, t: f64) -> Option<Shape> {
    if starts(s).iter().any(|x| (x - t).abs() < FREE_GAP) {
        return None;
    }
    let out = with_note_start(s, t);
    mark_at(&out, t).is_some_and(|m| m.start).then_some(out)
}

/// On an unlocked shape `s`, note `i` of `notes` (its [`grips`]) gone for good: a rest where it
/// was (a note held up to it keeps its length).
pub fn deleted_free(s: &Shape, notes: &[ShapeNote], i: usize) -> Shape {
    let Some(g) = notes.get(i) else { return s.clone() };
    let mut out = marked(s, g.from, |m| *m = NoteMark::default());
    if let Some(p) = notes[..i].iter().rev().find(|p| p.turn == g.turn).filter(|p| p.key.end() == g.key.start && len_at(s, p.from).is_none()) {
        out = with_len(&out, p.from, Some(p.key.length as f64 / Q));
    }
    out
}

/// The same shape with nothing of their own on its notes.
pub(crate) fn stripped(s: &Shape) -> Shape {
    Shape { anchors: s.anchors.iter().map(|a| Anchor { note: None, ..*a }).collect(), ..s.clone() }
}

/// The anchors `made` (from `base`, by smoothing or the like) with what `base`'s notes were
/// given of their own: each mark at its time again, on an anchor put there (the curve
/// unchanged); dropped where the new path does not reach that time.
pub fn carry_marks(base: &[Anchor], made: Vec<Anchor>) -> Vec<Anchor> {
    if !base.iter().any(|a| a.note.is_some()) {
        return made;
    }
    let mut s = stripped(&Shape::new(0, made));
    for a in base {
        if let Some(m) = a.note {
            s = marked(&s, a.at.t, |x| *x = m);
        }
    }
    s.anchors
}

#[cfg(test)]
mod tests;
