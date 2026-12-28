//! Rendering canvas shapes into notes: the vector-to-bitmap step of the canvas. Shapes live in
//! (beats, scale degrees); the notes they play are worked out from them, the current scale and
//! the grid, every time any of those changes. Pure and unit tested.
//!
//! # The rule
//!
//! Time is cut into grid cells: cell `k` is `[k·step, (k+1)·step)`, and a note in it starts on the
//! grid line `k·step` (notes sit on the vertical grid lines). Each shape is rendered on its own and
//! is monophonic: **at most one note per shape at any time**.
//!
//! 1. *Is the cell played?* Yes if the path covers at least half of the cell's time (the union
//!    of the path's time spans inside it, so a curve that doubles back is not counted twice), or
//!    if the shape's earliest point lies in it (every shape plays at least once, a dot or a
//!    vertical stroke too). A stroke ending a hair past a grid line does not add a note.
//! 2. *Which pitch?* The path's degree at the first moment it is present in the cell: the cell's
//!    grid line, or where the path starts if that is later. Where the path has several degrees at
//!    that moment (a vertical stroke, a curve that doubles back), the point reached **latest
//!    along the path** wins: a stroke drawn upwards plays its top. The degree is rounded to the
//!    nearest pitch line (halves go up) and mapped to a MIDI pitch through the scale
//!    ([`ScaleMap`]); degrees off the MIDI range are rests.
//! 3. *Held notes.* Consecutive played cells on the same pitch are one held note; a pitch change
//!    (or an unplayed cell) ends it. So a horizontal line is one long note, a diagonal a run.
//!    Notes end at the arrangement's end; cells outside `0..total` are never played. A shape
//!    drawn with "note per grid step" (`Shape::per_step`) holds nothing: every played cell is a
//!    note of its own. A shape drawn on a grid of its own (`Shape::grid`) has that grid's cells.
//!    A shape on a euclidean pulse (`Shape::euclid`) has a bar's `n` steps as its cells: a note
//!    of its own on each the pattern has, counted from the bar line, a rest on the others.
//! 4. *Unlocked.* A shape whose pulse is unlocked (`Shape::free`, see `model::pulse`) has no
//!    cells: its notes are the ones begun by hand (`shapes::NoteMark::start`), each starting
//!    where its anchor is in time, on the pitch the path has there, held to the next one (or the
//!    path's end) unless it has a length of its own.
//!
//! Different shapes may overlap in time (on one instrument or several); exact duplicates are
//! dropped.
//!
//! # The groove seam
//!
//! [`render_with`] asks a [`Mask`] about every played cell of every shape before step 3: hold
//! (the default, [`Open`]), retrigger (start a fresh note even on the same pitch) or rest. Groove
//! masks per instrument or per shape plug in there.

use crate::model::grid::{Grid, Steps};
use crate::model::notes::NoteKey;
use crate::model::scales;
use crate::model::shapes::{Pt, Shape};

/// MIDI pitch of degree 0 for root C: c3. Other roots sit above it (degree 0 of G is g3).
pub const BASE_PITCH: i64 = 48;

/// How a scale's degrees map to pitches: the root and the scale's notes as semitones above it.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct ScaleMap {
    pub root: u8,
    /// Ascending, starting with 0; never empty.
    pub steps: Vec<u8>,
}

impl ScaleMap {
    pub fn new(root: u8, mode: &str) -> ScaleMap {
        let pcs = scales::pitch_classes(root, mode);
        let r = usize::from(root % 12);
        let steps: Vec<u8> = (0..12u8).filter(|i| pcs[(r + usize::from(*i)) % 12]).collect();
        ScaleMap { root: root % 12, steps: if steps.first() == Some(&0) { steps } else { (0..12).collect() } }
    }

    /// Degrees per octave.
    pub fn len(&self) -> i64 {
        self.steps.len() as i64
    }

    /// Semitones above the root (within the octave) of `degree`.
    pub fn interval(&self, degree: i64) -> u8 {
        self.steps.get(degree.rem_euclid(self.len()) as usize).copied().unwrap_or(0)
    }

    /// The MIDI pitch of a whole degree, if it is one.
    pub fn pitch(&self, degree: i64) -> Option<u8> {
        let p = BASE_PITCH + i64::from(self.root) + 12 * degree.div_euclid(self.len()) + i64::from(self.interval(degree));
        u8::try_from(p).ok().filter(|p| *p <= 127)
    }

    /// The degree that plays `pitch`, if it is in the scale.
    pub fn degree_of(&self, pitch: u8) -> Option<i64> {
        let rel = i64::from(pitch) - BASE_PITCH - i64::from(self.root);
        let idx = self.steps.iter().position(|s| i64::from(*s) == rel.rem_euclid(12))?;
        Some(rel.div_euclid(12) * self.len() + idx as i64)
    }

    /// Whether `degree` is a root, the fifth or the fourth: (root, fifth or fourth).
    pub fn rank(&self, degree: i64) -> (bool, bool) {
        let i = self.interval(degree);
        (i == 0, i == 7 || i == 5)
    }
}

/// The pitch line nearest to a degree (halves go up).
pub fn line_of(d: f64) -> i64 {
    (d + 0.5).floor() as i64
}

/// What a groove mask says about one played cell.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Gate {
    /// Play, holding on from the previous cell if the pitch is the same.
    Hold,
    /// Play a fresh note here even if the previous cell had the same pitch (a shape drawn with
    /// "note per grid step" plays every cell so).
    Retrigger,
    /// Silence this cell.
    Rest,
}

/// A rhythm mask over the rendered cells (see the module notes).
pub trait Mask {
    fn gate(&self, shape: usize, inst: usize, step: i64) -> Gate;
}

/// No mask: every played cell holds.
pub struct Open;

impl Mask for Open {
    fn gate(&self, _shape: usize, _inst: usize, _step: i64) -> Gate {
        Gate::Hold
    }
}

/// A note rendered from a shape.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Rendered {
    pub inst: usize,
    pub key: NoteKey,
}

/// The played cells of one shape and the degree it has in each (rules 1 and 2), for cells
/// `0..cells`; `step` is the cell width in beats.
pub fn cells_of(shape: &Shape, step: f64, cells: i64) -> Vec<(i64, f64)> {
    cells_at(&shape.flatten(), step, cells)
}

/// [`cells_of`] for a path given as its points (beats, degrees).
pub fn cells_at(path: &[Pt], step: f64, cells: i64) -> Vec<(i64, f64)> {
    let step = if step > 0.0 { step } else { 1.0 };
    // In cell units, with grid-line positions made exact (snapped points must not slip a cell).
    let pts: Vec<Pt> = path
        .iter()
        .map(|p| {
            let u = p.t / step;
            Pt::new(if (u - u.round()).abs() < 1e-6 { u.round() } else { u }, p.d)
        })
        .collect();
    let Some(first) = pts.first() else { return Vec::new() };
    let segs: Vec<(Pt, Pt)> = if pts.len() == 1 { vec![(*first, *first)] } else { pts.windows(2).map(|w| (w[0], w[1])).collect() };
    let (u_min, u_max) = pts.iter().fold((first.t, first.t), |(a, b), p| (a.min(p.t), b.max(p.t)));
    let k0 = (u_min.floor() as i64).max(0);
    let k1 = (u_max.floor() as i64).min(cells - 1);
    let mut out = Vec::new();
    for k in k0..=k1 {
        let (c0, c1) = (k as f64, k as f64 + 1.0);
        let present: Vec<&(Pt, Pt)> = segs.iter().filter(|(a, b)| a.t.min(b.t) < c1 && a.t.max(b.t) >= c0).collect();
        let earliest_here = (c0..c1).contains(&u_min);
        if present.is_empty() || (coverage(&present, c0, c1) < 0.5 - 1e-9 && !earliest_here) {
            continue;
        }
        let tau = present.iter().map(|(a, b)| a.t.min(b.t).max(c0)).fold(f64::INFINITY, f64::min);
        if let Some(d) = degree_at(&segs, tau) {
            out.push((k, d));
        }
    }
    out
}

/// The length of the union of the segments' time spans inside `[c0, c1)`.
fn coverage(segs: &[&(Pt, Pt)], c0: f64, c1: f64) -> f64 {
    let mut spans: Vec<(f64, f64)> = segs.iter().map(|(a, b)| (a.t.min(b.t).max(c0), a.t.max(b.t).min(c1))).filter(|(lo, hi)| hi > lo).collect();
    spans.sort_by(|x, y| x.0.total_cmp(&y.0));
    let mut total = 0.0;
    let mut cur: Option<(f64, f64)> = None;
    for (lo, hi) in spans {
        cur = match cur {
            Some((a, b)) if lo <= b => Some((a, b.max(hi))),
            Some((a, b)) => {
                total += b - a;
                Some((lo, hi))
            }
            None => Some((lo, hi)),
        };
    }
    total + cur.map_or(0.0, |(a, b)| b - a)
}

/// The degree at time `u` reached latest along the path (rule 2).
fn degree_at(segs: &[(Pt, Pt)], u: f64) -> Option<f64> {
    segs.iter().rev().find(|(a, b)| a.t.min(b.t) <= u && u <= a.t.max(b.t)).map(|(a, b)| {
        let dt = b.t - a.t;
        if dt.abs() < 1e-12 { b.d } else { a.d + (b.d - a.d) * (u - a.t) / dt }
    })
}

/// The notes of `shapes` in `scale` on a grid of `step_ticks`, for an arrangement `total_ticks`
/// long. See the module notes for the rule.
pub fn render(shapes: &[Shape], scale: &ScaleMap, steps: Steps, total_ticks: i64) -> Vec<Rendered> {
    render_with(shapes, scale, steps, total_ticks, &Open)
}

/// [`render`] with a groove mask.
pub fn render_with(shapes: &[Shape], scale: &ScaleMap, steps: Steps, total_ticks: i64, mask: &impl Mask) -> Vec<Rendered> {
    // Cells are the grid's steps: found in beats (an exact fraction of a cycle), placed in ticks
    // exactly (see `grid`), so an odd grid neither drifts nor gaps.
    let mut out = Vec::new();
    for (si, shape) in shapes.iter().enumerate() {
        out.extend(shape_notes(shape, si, scale, steps, total_ticks, mask).into_iter().filter(|n| !n.swallowed).map(|n| Rendered { inst: shape.inst, key: n.key }));
    }
    out.sort();
    out.dedup();
    out
}

/// One note a shape renders, and where on the shape it is read: `from` the time (beats) its
/// pitch is read at (its first cell's grid line, where the path starts if later, or the time a
/// note was begun by hand off the grid), `last` its last cell's, `line` the pitch line it is on.
///
/// `from` and `last` are places on the shape. A shape that goes round the arrangement's end
/// (`Shape::wrap`) plays what lies past the end from the start on: `turn` is how far (beats)
/// the note's part of the shape lies from where it sounds and shows (0, or a whole number of
/// arrangements), so it shows at `from - turn`. `natural` is its length (ticks) as the curve
/// holds it; `key.length` is that unless the note has a length of its own
/// (`shapes::NoteMark::len`).
///
/// `line` is the pitch line the curve gives the note; `key.pitch` is that line's pitch moved by
/// the note's accidental (`acc` semitones, see `shapes::NoteMark::accidental`); `off`: it
/// sounds a pitch that is not in the scale.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ShapeNote {
    pub key: NoteKey,
    pub from: f64,
    pub last: f64,
    pub line: i64,
    pub turn: f64,
    pub natural: i64,
    pub acc: i8,
    pub off: bool,
    /// Its slides (beats; see `model::note_grips::slide`): into it (`key.start` is that much
    /// earlier than where it is on pitch, [`ShapeNote::onset`]) and out of it (from its onset).
    pub slide: [f64; 2],
    /// It does not sound: taken into another note's slide, or removed by hand
    /// (`shapes::NoteMark::removed`). It has no handle.
    pub swallowed: bool,
}

impl ShapeNote {
    /// Where the note is on its own pitch (ticks): its start, but for a slide into it.
    pub fn onset(&self) -> i64 {
        self.key.start + (self.slide[0] * soundcraft_time::TICKS_PER_QUARTER as f64).round() as i64
    }
}

/// How many times round a shape may go.
const TURNS: usize = 4;

/// The notes of shape `si` (the rule in the module notes), in the order they lie along the
/// shape's time, with where each is read on the path. Anchors marked as a note's start (see
/// `shapes::NoteMark::start`) begin a fresh note there: on a grid line in that cell, between
/// grid lines part way into the cell (its pitch read there). A note with a length of its own
/// sounds that long (never over the shape's next note on its pitch, nor past the end).
pub fn shape_notes(shape: &Shape, si: usize, scale: &ScaleMap, steps: Steps, total_ticks: i64, mask: &impl Mask) -> Vec<ShapeNote> {
    let steps = shape_steps(shape, steps);
    let q = soundcraft_time::TICKS_PER_QUARTER as f64;
    let path = shape.flatten();
    let len = total_ticks as f64 / q;
    let mut out = Vec::new();
    for turn in turns_of(&path, shape.wrap, len) {
        let local: Vec<Pt> = if turn == 0.0 { path.clone() } else { path.iter().map(|p| Pt::new(p.t - turn, p.d)).collect() };
        if shape.free {
            out.extend(free_notes(shape, &local, turn, scale, steps, total_ticks));
        } else {
            out.extend(piece_notes(shape, &local, turn, si, scale, steps, total_ticks, mask));
        }
    }
    // Notes removed by hand: silent (as one taken into a slide), their time a rest.
    for a in shape.anchors.iter().filter(|a| a.note.is_some_and(|m| m.removed)) {
        for n in out.iter_mut().filter(|n| (n.from - a.at.t).abs() < 1e-6) {
            n.swallowed = true;
        }
    }
    // Accidentals: the note read at a marked anchor sounds that many semitones off its line.
    for a in &shape.anchors {
        let Some(acc) = a.note.and_then(|m| m.accidental).filter(|v| *v != 0) else { continue };
        for n in out.iter_mut().filter(|n| (n.from - a.at.t).abs() < 1e-6) {
            let Some(pitch) = u8::try_from(i64::from(n.key.pitch) + i64::from(acc)).ok().filter(|p| *p <= 127) else { continue };
            n.key.pitch = pitch;
            n.acc = acc;
            n.off = scale.degree_of(pitch).is_none();
        }
    }
    // Lengths of their own.
    for a in &shape.anchors {
        let Some(len) = a.note.and_then(|m| m.len) else { continue };
        let Some(i) = out.iter().rposition(|n| (n.from - a.at.t).abs() < 1e-6) else { continue };
        let (start, pitch) = (out[i].key.start, out[i].key.pitch);
        let next = out.iter().filter(|n| n.key.pitch == pitch && n.key.start > start).map(|n| n.key.start).min().unwrap_or(total_ticks);
        out[i].key.length = ((len * q).round() as i64).min(next.min(total_ticks) - start).max(1);
    }
    if shape.anchors.iter().any(|a| a.note.is_some_and(|m| m.slide_in.is_some() || m.slide_out.is_some())) {
        let t_min = path.iter().map(|p| p.t).fold(f64::INFINITY, f64::min);
        slid(shape, &mut out, t_min, total_ticks);
    }
    out
}

/// The steps `shape`'s notes are on: its own grid's (drawn with a tool that had one, see
/// `model::draw_aids`), in bars as long as `steps`' cycle; else `steps`.
pub fn shape_steps(shape: &Shape, steps: Steps) -> Steps {
    if let Some(e) = shape.euclid {
        return e.steps_in(steps.cycle);
    }
    shape.grid.as_deref().and_then(Grid::parse).map_or(steps, |g| g.steps_in(steps.cycle))
}

/// Slides (see `model::note_grips::slide`). A slide into a note starts it that much earlier
/// (not before the shape): a note before it ends where the slide begins, one wholly inside it
/// is taken into the slide (it keeps its handle, but does not sound: `swallowed`). A slide out
/// of a note holds it at least to the stretch's end: the notes starting inside the stretch are
/// taken into it, one that lasts past the stretch starts afresh at its end. Never past the
/// arrangement's end.
fn slid(shape: &Shape, out: &mut [ShapeNote], t_min: f64, total_ticks: i64) {
    let q = soundcraft_time::TICKS_PER_QUARTER as f64;
    for a in &shape.anchors {
        let Some(m) = a.note else { continue };
        let (si, so) = (m.slide_in.unwrap_or(0.0), m.slide_out.unwrap_or(0.0));
        if si <= 0.0 && so <= 0.0 {
            continue;
        }
        let Some(i) = out.iter().position(|n| (n.from - a.at.t).abs() < 1e-6 && !n.swallowed) else { continue };
        let n = out[i];
        let start = n.key.start;
        let shape_start = if t_min.is_finite() { ((t_min - n.turn) * q - 1e-6).ceil() as i64 } else { start };
        let take = ((si.max(0.0) * q).round() as i64).min(start - shape_start.max(0)).max(0);
        let stretch_end = (start + ((so.max(0.0) * q).round() as i64)).min(total_ticks.max(start));
        let from = start - take;
        for (k, p) in out.iter_mut().enumerate() {
            if k == i || p.swallowed {
                continue;
            }
            let (ps, pe) = (p.key.start, p.key.end());
            if ps < from && pe > from {
                // Before the slide in: it ends where the slide begins.
                p.key.length = from - ps;
            } else if ps >= from && ps < start {
                p.swallowed = true;
            } else if ps > start && ps < stretch_end {
                if pe <= stretch_end {
                    p.swallowed = true;
                } else {
                    // Past the slide out: it starts afresh at its end.
                    p.key = NoteKey { start: stretch_end, length: pe - stretch_end, ..p.key };
                }
            }
        }
        let n = &mut out[i];
        let end = n.key.end().max(stretch_end);
        n.key.start = from;
        n.key.length = (end - from).max(1);
        n.slide = [take as f64 / q, (stretch_end - start) as f64 / q];
    }
}

/// Where the parts of a path that goes round lie (beats; see [`ShapeNote::turn`]): only 0 for
/// one that does not.
pub fn turns_of(path: &[Pt], wrap: bool, len: f64) -> Vec<f64> {
    if !wrap || len <= 0.0 || path.is_empty() {
        return vec![0.0];
    }
    let (t0, t1) = path.iter().fold((f64::INFINITY, f64::NEG_INFINITY), |(a, b), p| (a.min(p.t), b.max(p.t)));
    let (k0, k1) = ((t0 / len + 1e-9).floor() as i64, ((t1 / len - 1e-9).floor() as i64).max((t0 / len + 1e-9).floor() as i64));
    (k0..=k1).take(TURNS).map(|k| k as f64 * len).collect()
}

/// The notes of the part of `shape` that lies `turn` beats on (`path`: its points moved back
/// by that).
#[allow(clippy::too_many_arguments)]
fn piece_notes(shape: &Shape, path: &[Pt], turn: f64, si: usize, scale: &ScaleMap, steps: Steps, total_ticks: i64, mask: &impl Mask) -> Vec<ShapeNote> {
    // Cells are the grid's steps: found in beats (an exact fraction of a cycle), placed in ticks
    // exactly (see `grid`), so an odd grid neither drifts nor gaps.
    let cells = if total_ticks > 0 { steps.index(total_ticks - 1) + 1 } else { 0 };
    let step = steps.beats();
    let step = if step > 0.0 { step } else { 1.0 };
    let starts: Vec<f64> = shape.anchors.iter().filter(|a| a.note.is_some_and(|m| m.start)).map(|a| a.at.t - turn).collect();
    let t_min = path.iter().map(|p| p.t).fold(f64::INFINITY, f64::min);
    let tau = |k: i64| (k as f64 * step).max(t_min);
    let on_grid = |t: f64, k: i64| (t - tau(k)).abs() < 1e-6;
    let mut out: Vec<ShapeNote> = Vec::new();
    // (pitch, line, first cell, cell after the last)
    let mut run: Option<(u8, i64, i64, i64)> = None;
    let mut flush = |run: &mut Option<(u8, i64, i64, i64)>| {
        if let Some((pitch, line, a, b)) = run.take() {
            let start = steps.at(a);
            let end = steps.at(b).min(total_ticks);
            if end > start {
                let key = NoteKey { pitch, start, length: end - start };
                out.push(ShapeNote { key, from: tau(a) + turn, last: tau(b - 1) + turn, line, turn, natural: key.length, acc: 0, off: false, slide: [0.0; 2], swallowed: false });
            }
        }
    };
    let euclid = shape.euclid.map(crate::model::pulse::Euclid::pattern);
    for (k, d) in cells_at(path, step, cells) {
        let gate = match mask.gate(si, shape.inst, k) {
            // (Counted from the bar line, as the cells are.)
            Gate::Hold if euclid.as_ref().is_some_and(|p| !p[k.rem_euclid(p.len() as i64) as usize]) => Gate::Rest,
            Gate::Hold if euclid.is_some() => Gate::Retrigger,
            Gate::Hold if shape.per_step => Gate::Retrigger,
            g => g,
        };
        let line = line_of(d);
        let Some(pitch) = scale.pitch(line).filter(|_| gate != Gate::Rest) else {
            flush(&mut run);
            continue;
        };
        let fresh = starts.iter().any(|t| on_grid(*t, k));
        match &mut run {
            Some((p, _, _, end)) if *p == pitch && *end == k && gate == Gate::Hold && !fresh => *end = k + 1,
            _ => {
                flush(&mut run);
                run = Some((pitch, line, k, k + 1));
            }
        }
    }
    flush(&mut run);
    // Notes begun by hand between grid lines: the note there is cut.
    let q = soundcraft_time::TICKS_PER_QUARTER as f64;
    for t in starts {
        let k = (t / step).floor() as i64;
        if on_grid(t, k) || on_grid(t, k + 1) {
            continue;
        }
        let at = (t * q).round() as i64;
        let Some(i) = out.iter().position(|n| n.key.start < at && at < n.key.end()) else { continue };
        let Some(line) = degree_on(shape, t + turn).map(line_of) else { continue };
        let Some(pitch) = scale.pitch(line) else { continue };
        let n = out[i];
        let head = NoteKey { length: at - n.key.start, ..n.key };
        let tail = NoteKey { pitch, start: at, length: n.key.end() - at };
        let before = ShapeNote { key: head, natural: head.length, last: (tau(k) + turn).max(n.from), ..n };
        let after = ShapeNote { key: tail, natural: tail.length, from: t + turn, last: n.last.max(t + turn), line, turn, acc: 0, off: false, slide: [0.0; 2], swallowed: false };
        out[i] = before;
        out.insert(i + 1, after);
    }
    out
}

/// The notes of the part of an unlocked `shape` that lies `turn` beats on (`path`: its points
/// moved back by that): rule 4 of the module notes. `steps` only says how far before its end a
/// note's stretch of the path is taken to end (`ShapeNote::last`).
fn free_notes(shape: &Shape, path: &[Pt], turn: f64, scale: &ScaleMap, steps: Steps, total_ticks: i64) -> Vec<ShapeNote> {
    let q = soundcraft_time::TICKS_PER_QUARTER as f64;
    let tick = |t: f64| (t * q).round() as i64;
    let t_max = path.iter().map(|p| p.t).fold(f64::NEG_INFINITY, f64::max);
    let begun = shape.anchors.iter().filter(|a| a.note.is_some_and(|m| m.start)).map(|a| a.at.t - turn);
    let mut starts: Vec<f64> = begun.filter(|t| (0..total_ticks).contains(&tick(*t))).collect();
    starts.sort_by(f64::total_cmp);
    starts.dedup_by(|a, b| tick(*a) == tick(*b));
    let step = steps.beats().max(0.0);
    let mut out = Vec::new();
    for (i, t) in starts.iter().enumerate() {
        let Some(line) = degree_on(shape, t + turn).map(line_of) else { continue };
        let Some(pitch) = scale.pitch(line) else { continue };
        let start = tick(*t);
        let end = starts.get(i + 1).map_or_else(|| tick(t_max), |n| tick(*n)).min(total_ticks).max(start + 1);
        let key = NoteKey { pitch, start, length: end - start };
        let (from, last) = (t + turn, (end as f64 / q - step).max(*t) + turn);
        out.push(ShapeNote { key, from, last, line, turn, natural: key.length, acc: 0, off: false, slide: [0.0; 2], swallowed: false });
    }
    out
}

/// The degree on the path at time `t` (beats), reached latest along it (as the renderer reads
/// it).
pub fn degree_on(shape: &Shape, t: f64) -> Option<f64> {
    let pts = shape.flatten();
    if let [only] = pts.as_slice() {
        return ((only.t - t).abs() < 1e-9).then_some(only.d);
    }
    pts.windows(2).rev().find(|w| w[0].t.min(w[1].t) <= t && t <= w[0].t.max(w[1].t)).map(|w| {
        let dt = w[1].t - w[0].t;
        if dt.abs() < 1e-12 { w[1].d } else { w[0].d + (w[1].d - w[0].d) * (t - w[0].t) / dt }
    })
}

#[cfg(test)]
mod tests {
    use super::{Gate, Mask, Rendered, ScaleMap, render, render_with};
    use crate::model::notes::NoteKey;
    use crate::model::shapes::{Anchor, Pt, Shape, smooth};

    const Q: i64 = 960;

    fn every(ticks: i64) -> crate::model::grid::Steps {
        crate::model::grid::Steps::per_cycle(crate::model::grid::CYCLE / ticks)
    }
    const S: i64 = Q / 4;
    const BAR: i64 = 4 * Q;

    fn poly(pts: &[(f64, f64)]) -> Shape {
        Shape {
            nudge_ms: None, block: None, mod_curve: false, group: Vec::new(),
            tangents: Vec::new(),
            wave: None,
            env: None,
            velocity: None,
            tidy: None,
            ink: None,
            inst: 0,
            anchors: pts.iter().map(|&(t, d)| Anchor::corner(Pt::new(t, d))).collect(),
            ..Default::default()
        }
    }

    fn c_major() -> ScaleMap {
        ScaleMap::new(0, "major")
    }

    fn keys(r: &[Rendered]) -> Vec<NoteKey> {
        r.iter().map(|n| n.key).collect()
    }

    fn n(pitch: u8, start: i64, length: i64) -> NoteKey {
        NoteKey { pitch, start, length }
    }

    /// No shape plays two notes at once.
    fn monophonic(r: &[Rendered]) -> bool {
        r.iter().all(|a| r.iter().filter(|b| b.key.start < a.key.end() && a.key.start < b.key.end()).count() == 1)
    }

    #[test]
    fn the_scale_maps_degrees_to_pitches() {
        let m = c_major();
        assert_eq!((m.pitch(0), m.pitch(1), m.pitch(4), m.pitch(7), m.pitch(-1)), (Some(48), Some(50), Some(55), Some(60), Some(47)));
        let g = ScaleMap::new(7, "minor pentatonic");
        assert_eq!(g.len(), 5);
        assert_eq!((g.pitch(0), g.pitch(1), g.pitch(5)), (Some(55), Some(58), Some(67)));
        assert_eq!(c_major().pitch(100), None, "off the top of MIDI");
        for d in [-9, -1, 0, 3, 11] {
            assert_eq!(g.degree_of(g.pitch(d).unwrap()), Some(d));
        }
        assert_eq!(c_major().degree_of(49), None, "c# is not in c major");
        assert_eq!(
            (c_major().rank(7), c_major().rank(4), c_major().rank(3), c_major().rank(2)),
            ((true, false), (false, true), (false, true), (false, false))
        );
    }

    #[test]
    fn a_horizontal_line_is_one_held_note() {
        let r = render(&[poly(&[(0.0, 2.0), (1.0, 2.0)])], &c_major(), every(S), BAR);
        assert_eq!(keys(&r), vec![n(52, 0, Q)]);
        // Ending a hair past a grid line adds nothing; starting mid-cell still plays that cell.
        let r = render(&[poly(&[(0.1, 2.0), (1.02, 2.0)])], &c_major(), every(S), BAR);
        assert_eq!(keys(&r), vec![n(52, 0, Q)]);
    }

    #[test]
    fn a_diagonal_is_a_run_one_note_per_pitch() {
        let r = render(&[poly(&[(0.0, 0.0), (1.0, 4.0)])], &c_major(), every(S), BAR);
        assert_eq!(keys(&r), vec![n(48, 0, S), n(50, S, S), n(52, 2 * S, S), n(53, 3 * S, S)]);
        // Drawn the other way round: the same notes.
        let back = render(&[poly(&[(1.0, 4.0), (0.0, 0.0)])], &c_major(), every(S), BAR);
        assert_eq!(back, r);
        // A gentle slope holds each pitch for a while.
        let slow = render(&[poly(&[(0.0, 0.0), (2.0, 1.0)])], &c_major(), every(S), BAR);
        assert_eq!(keys(&slow), vec![n(48, 0, 4 * S), n(50, 4 * S, 4 * S)]);
    }

    #[test]
    fn a_vertical_line_is_a_single_note_where_the_stroke_ended() {
        let up = render(&[poly(&[(1.0, 0.0), (1.0, 4.0)])], &c_major(), every(S), BAR);
        assert_eq!(keys(&up), vec![n(55, Q, S)], "one note, the top: reached last");
        let down = render(&[poly(&[(1.0, 4.0), (1.0, 0.0)])], &c_major(), every(S), BAR);
        assert_eq!(keys(&down), vec![n(48, Q, S)]);
        // A dot plays one step too.
        let dot = render(&[poly(&[(0.5, 1.0)])], &c_major(), every(S), BAR);
        assert_eq!(keys(&dot), vec![n(50, 2 * S, S)]);
    }

    #[test]
    fn a_curve_that_doubles_back_never_plays_two_notes_at_once() {
        // Out along degree 0, up, back along degree 4, up, out again along degree 7.
        let z = poly(&[(0.0, 0.0), (2.0, 0.0), (2.0, 4.0), (1.0, 4.0), (1.0, 7.0), (3.0, 7.0)]);
        let r = render(std::slice::from_ref(&z), &c_major(), every(S), BAR);
        assert!(monophonic(&r), "{r:?}");
        // The latest pass wins where the path overlaps itself: beat 1..3 plays degree 7.
        assert_eq!(keys(&r), vec![n(48, 0, Q), n(60, Q, 2 * Q)]);
        // A smooth loop too.
        let lp = Shape {
            nudge_ms: None, block: None, mod_curve: false, group: Vec::new(),
            tangents: Vec::new(),
            wave: None,
            env: None,
            velocity: None,
            tidy: None,
            ink: None,
            inst: 0,
            anchors: smooth(&[Pt::new(0.0, 0.0), Pt::new(2.0, 2.0), Pt::new(1.0, 5.0), Pt::new(0.5, 2.0), Pt::new(3.0, 1.0)]),
            ..Default::default()
        };
        assert!(monophonic(&render(&[lp], &c_major(), every(S), BAR)));
    }

    #[test]
    fn shapes_partly_outside_the_arrangement_are_clipped() {
        let r = render(&[poly(&[(-1.0, 0.0), (5.0, 0.0)])], &c_major(), every(S), BAR);
        assert_eq!(keys(&r), vec![n(48, 0, BAR)]);
        assert!(render(&[poly(&[(4.0, 0.0), (6.0, 0.0)])], &c_major(), every(S), BAR).is_empty(), "after the end");
        assert!(render(&[poly(&[(-2.0, 0.0), (-1.0, 0.0)])], &c_major(), every(S), BAR).is_empty(), "before the start");
        assert!(render(&[poly(&[(0.0, 60.0), (1.0, 60.0)])], &c_major(), every(S), BAR).is_empty(), "above MIDI");
    }

    #[test]
    fn unsnapped_shapes_are_quantised_to_grid_and_scale() {
        // Off the lines and off the grid: degree 1.3 plays degree 1; the first cell plays because
        // the stroke starts in it, the second is covered, the third only a little (0.11 of 0.25).
        let r = render(&[poly(&[(0.13, 1.3), (0.61, 1.45)])], &c_major(), every(S), BAR);
        assert_eq!(keys(&r), vec![n(50, 0, 2 * S)]);
        let r = render(&[poly(&[(0.13, 1.3), (0.63, 1.45)])], &c_major(), every(S), BAR);
        assert_eq!(keys(&r), vec![n(50, 0, 3 * S)], "half the third cell covered: it plays");
        let r = render(&[poly(&[(0.0, 1.6), (0.5, 1.6)])], &c_major(), every(S), BAR);
        assert_eq!(keys(&r), vec![n(52, 0, 2 * S)], "nearest line up");
    }

    #[test]
    fn the_grid_and_the_scale_change_the_notes_not_the_shape() {
        let diag = [poly(&[(0.0, 0.0), (1.0, 4.0)])];
        let eighths = render(&diag, &c_major(), every(2 * S), BAR);
        assert_eq!(keys(&eighths), vec![n(48, 0, 2 * S), n(52, 2 * S, 2 * S)]);
        let triplets = render(&diag, &c_major(), every(Q / 3), BAR);
        assert_eq!(triplets.len(), 3);
        let minor = render(&diag, &ScaleMap::new(0, "minor"), every(S), BAR);
        assert_eq!(keys(&minor).iter().map(|k| k.pitch).collect::<Vec<_>>(), vec![48, 50, 51, 53]);
        let d_root = render(&diag, &ScaleMap::new(2, "major"), every(S), BAR);
        assert_eq!(d_root[0].key.pitch, 50);
    }

    #[test]
    fn shapes_render_separately_per_instrument() {
        let a = poly(&[(0.0, 0.0), (1.0, 0.0)]);
        let b = Shape { inst: 1, ..poly(&[(0.0, 2.0), (1.0, 2.0)]) };
        let r = render(&[a.clone(), b, a], &c_major(), every(S), BAR);
        assert_eq!(r.len(), 2, "duplicates go, overlaps between shapes stay");
        assert_eq!((r[0].inst, r[1].inst), (0, 1));
    }

    struct EveryOther;
    impl Mask for EveryOther {
        fn gate(&self, _: usize, _: usize, step: i64) -> Gate {
            if step % 2 == 0 { Gate::Retrigger } else { Gate::Rest }
        }
    }

    #[test]
    fn a_mask_can_gate_and_retrigger() {
        let r = render_with(&[poly(&[(0.0, 0.0), (1.0, 0.0)])], &c_major(), every(S), BAR, &EveryOther);
        assert_eq!(keys(&r), vec![n(48, 0, S), n(48, 2 * S, S)]);
    }

    #[test]
    fn note_per_grid_step_repeats_a_held_pitch_and_a_grid_of_its_own_sets_the_step() {
        // A held line over a beat on 1/16: one note; per step: four.
        let held = poly(&[(0.0, 0.0), (1.0, 0.0)]);
        assert_eq!(keys(&render(std::slice::from_ref(&held), &c_major(), every(S), BAR)), vec![n(48, 0, 4 * S)]);
        let each = Shape { per_step: true, ..held.clone() };
        assert_eq!(keys(&render(&[each], &c_major(), every(S), BAR)), (0..4).map(|k| n(48, k * S, S)).collect::<Vec<_>>());
        // Its own grid 1/8 while the grid is 1/16: two notes of an eighth.
        let eighths = Shape { per_step: true, grid: Some("1/8".into()), ..held.clone() };
        assert_eq!(keys(&render(&[eighths], &c_major(), every(S), BAR)), vec![n(48, 0, 2 * S), n(48, 2 * S, 2 * S)]);
        // A run keeps its notes where the pitch changes, the same with or without.
        let run = poly(&[(0.0, 0.0), (1.0, 4.0)]);
        assert_eq!(render(std::slice::from_ref(&run), &c_major(), every(S), BAR), render(&[Shape { per_step: true, ..run }], &c_major(), every(S), BAR));
        // An old shape (neither set) reads and renders as before.
        let back: Shape = serde_json::from_str(&serde_json::to_string(&held).unwrap()).unwrap();
        assert!(!back.per_step && back.grid.is_none());
        assert!(!serde_json::to_string(&held).unwrap().contains("per_step"));
    }
}
