//! A MIDI file's melodic channel as canvas shapes, the way "extract melody to shape" puts a
//! melody on the canvas (see `app::midi_drop` for where they go).
//!
//! Extract snaps the notes it found to a grid and a scale and draws, per phrase, a shape that
//! renders exactly those notes ([`crate::extract::shapes_of`]): the shapes are the notes' only
//! source, so nothing plays twice. A file's notes are kept as the file has them:
//!
//! The track keeps the grid and scale its shapes are drawn in as its own, so that a change of
//! the project's grid or key leaves them as they are.
//!
//! - **Scale**: the project's key when every pitch is in it, else the first common mode on the
//!   same root that holds them all, chromatic at worst: the shapes draw the pitches exactly.
//! - **Grid**: the track's own when every start is within a quarter step of its lines (and no
//!   more than a sixty-fourth note, [`PUSH`]) and no two notes fall on one grid note there, else the coarsest of [`GRID_STEPS`] steps per bar that
//!   does that, else the finest. The shapes are drawn on it: starts and ends to the nearest
//!   line, at least a step long.
//! - **Timing and velocity**: what the grid moved comes back through the track's *detail*
//!   (`TrackSettings::detail`): each grid note a shape renders that the file has otherwise is
//!   played at the file's start and length, every note at the file's velocity. A note whose
//!   shape is changed so that it renders another note loses its detail and plays as rendered.
//! - **Polyphony**: a shape plays one note at a time, so a channel is split into voices (the
//!   notes by start, a chord from its top note down, each to the free voice whose last note is
//!   nearest in pitch): a skank's three-note chord is three lines, top, middle and bottom, each
//!   its own shapes, and a bass under it in the same channel keeps a line of its own.
//! - **Length**: a voice's phrase is cut where a [`SECTION_BARS`]-bar section begins, so a long
//!   file gives many short shapes, not one stroke across it.
//!
//! A track whose own scale and grid must stay as they are (it keeps shapes of its own) draws the
//! notes on them, pitches to the nearest in the scale as extract does; the detail still plays
//! them as the file has them.

use crate::extract::{nearest_in_scale, shapes_of};
use crate::midi_file::FileNote;
use crate::model::grid::{Grid, Steps};
use crate::model::notes::NoteKey;
use crate::model::render::ScaleMap;
use crate::model::scales;
use crate::model::settings::Detail;
use crate::model::shapes::Shape;

/// Steps per bar a track's grid may have, coarsest first.
pub const GRID_STEPS: [u32; 12] = [1, 2, 3, 4, 6, 8, 12, 16, 24, 32, 48, 64];
/// A start this far off a grid line (a sixty-fourth note) is a push or a drag, played as such,
/// drawn on the line.
pub const PUSH: i64 = soundcraft_time::TICKS_PER_QUARTER / 16;
/// A shape reaches over at most this many bars' section.
pub const SECTION_BARS: i64 = 4;

/// A channel on the canvas.
#[derive(Clone, Debug, Default)]
pub struct Shaped {
    /// The grid and scale the shapes are drawn in (the track's own from now on, so a change of
    /// the project's grid or key leaves them, and their detail, as they are).
    pub grid: Grid,
    pub scale: (u8, String),
    pub shapes: Vec<Shape>,
    /// Each grid note the shapes render, what it plays and how loud.
    pub notes: Vec<Detail>,
    /// Notes the file has twice (same pitch, start and length), played once.
    pub doubled: usize,
    /// Notes that fell on a grid note another took (on the finest grid even), not played.
    pub lost: usize,
    pub voices: usize,
}

/// What a channel's track plays with.
#[derive(Clone, Debug)]
pub struct Context<'a> {
    /// Ticks per bar, and the arrangement's length.
    pub bar: i64,
    pub total: i64,
    /// The track's grid and key now.
    pub grid: Grid,
    pub root: u8,
    pub mode: &'a str,
    /// The grid and scale may change to fit the notes.
    pub free: bool,
}

/// The grid of `n` steps per bar, named as the grid menu names it where it can.
pub fn grid_of(n: u32) -> Grid {
    match n {
        12 => Grid { den: 8, triplet: true },
        24 => Grid { den: 16, triplet: true },
        _ => Grid { den: n, triplet: false },
    }
}

/// `n` on `steps`, inside `0..total`: starts and ends to the nearest line, at least a step long.
fn on_grid(n: NoteKey, steps: Steps, total: i64) -> Option<NoteKey> {
    let a = steps.snap(n.start);
    let mut b = steps.snap(n.start + n.length);
    if b <= a {
        b = steps.at(steps.index(a) + 1);
    }
    let b = b.min(total);
    (a >= 0 && b > a).then_some(NoteKey { start: a, length: b - a, ..n })
}

/// How many of `notes` (distinct) fall on a grid note another already took.
fn collisions(notes: &[NoteKey], steps: Steps, total: i64) -> usize {
    let mut seen = std::collections::HashSet::new();
    notes.iter().filter(|n| on_grid(**n, steps, total).is_some_and(|g| !seen.insert(g))).count()
}

/// The grid `notes` are drawn on (see the module text): `current` if it does.
pub fn grid_for(notes: &[NoteKey], bar: i64, total: i64, current: Grid) -> Grid {
    let fits = |g: Grid| {
        let s = g.steps_in(bar);
        let near = (s.nominal() / 4).min(PUSH);
        notes.iter().all(|n| (s.snap(n.start) - n.start).abs() <= near) && collisions(notes, s, total) == 0
    };
    std::iter::once(current).chain(GRID_STEPS.iter().map(|&n| grid_of(n))).find(|&g| fits(g)).unwrap_or(grid_of(GRID_STEPS[GRID_STEPS.len() - 1]))
}

fn fits(notes: &[FileNote], root: u8, mode: &str) -> bool {
    let pcs = scales::pitch_classes(root, mode);
    notes.iter().all(|n| pcs[usize::from(n.pitch % 12)])
}

/// The scale `notes` lie in (see the module text): none if they lie in `root` `mode`.
pub fn scale_for(notes: &[FileNote], root: u8, mode: &str) -> Option<(u8, String)> {
    if fits(notes, root, mode) {
        return None;
    }
    let mode = scales::mode_names().into_iter().take(scales::COMMON_COUNT).find(|m| fits(notes, root, m)).unwrap_or("chromatic");
    Some((root % 12, mode.to_string()))
}

/// The major or minor key that holds most of `notes` (weighted by length), the one whose root
/// sounds longest of two as good, minor of two still as good.
pub fn key_of<'a>(notes: impl Iterator<Item = &'a FileNote>) -> (u8, &'static str) {
    let mut weight = [0i64; 12];
    for n in notes {
        weight[usize::from(n.pitch % 12)] += n.length.max(1);
    }
    let mut best = (0u8, "minor", i64::MIN, i64::MIN);
    for root in 0..12u8 {
        for mode in ["minor", "major"] {
            let pcs = scales::pitch_classes(root, mode);
            let inside: i64 = (0..12).filter(|&p| pcs[p]).map(|p| weight[p]).sum();
            let tonic = weight[usize::from(root)];
            if (inside, tonic) > (best.2, best.3) {
                best = (root, mode, inside, tonic);
            }
        }
    }
    (best.0, best.1)
}

/// `notes` split into voices that each play one note at a time (see the module text).
pub fn voices(notes: &[NoteKey]) -> Vec<Vec<NoteKey>> {
    let mut order: Vec<&NoteKey> = notes.iter().collect();
    order.sort_by_key(|k| (k.start, std::cmp::Reverse(k.pitch), k.length));
    let mut out: Vec<Vec<NoteKey>> = Vec::new();
    // Each voice's end and last pitch.
    let mut last: Vec<(i64, u8)> = Vec::new();
    for n in order {
        let free = last.iter().enumerate().filter(|(_, (e, _))| *e <= n.start).min_by_key(|(i, (_, p))| (p.abs_diff(n.pitch), *i)).map(|(i, _)| i);
        match free {
            Some(v) => {
                last[v] = (n.start + n.length, n.pitch);
                out[v].push(*n);
            }
            None => {
                last.push((n.start + n.length, n.pitch));
                out.push(vec![*n]);
            }
        }
    }
    out
}

/// Channel `notes` as shapes of instrument `inst` (see the module text).
pub fn shape_channel(notes: &[FileNote], inst: usize, cx: &Context) -> Shaped {
    // The file's notes, each once (the louder of two the same).
    let mut file: Vec<(NoteKey, u8)> =
        notes.iter().filter(|n| n.length > 0 && n.start >= 0 && n.start < cx.total).map(|n| (n.key(), n.velocity)).collect();
    file.sort_by_key(|(k, v)| (*k, std::cmp::Reverse(*v)));
    let before = file.len();
    file.dedup_by_key(|(k, _)| *k);
    let doubled = before - file.len();
    let scale = if cx.free { scale_for(notes, cx.root, cx.mode) } else { None };
    let (root, mode) = scale.unwrap_or((cx.root, cx.mode.to_string()));
    let map = ScaleMap::new(root, &mode);
    let drawn =
        |k: NoteKey| NoteKey { pitch: if map.degree_of(k.pitch).is_some() { k.pitch } else { nearest_in_scale(&map, f64::from(k.pitch)) }, ..k };
    let keys: Vec<NoteKey> = file.iter().map(|(k, _)| drawn(*k)).collect();
    let grid = if cx.free { grid_for(&keys, cx.bar, cx.total, cx.grid) } else { cx.grid };
    let steps = grid.steps_in(cx.bar);
    let mut taken = std::collections::HashSet::new();
    let mut details = Vec::new();
    let mut lost = 0;
    for ((k, v), d) in file.iter().zip(&keys) {
        match on_grid(*d, steps, cx.total) {
            Some(at) if taken.insert(at) => details.push(Detail::new(at, *k, *v)),
            _ => lost += 1,
        }
    }
    let at: Vec<NoteKey> = details.iter().map(Detail::at).collect();
    let voiced = voices(&at);
    let section = (SECTION_BARS * cx.bar).max(1);
    let mut shapes = Vec::new();
    for v in &voiced {
        let mut from = 0;
        while from < v.len() {
            let s = v[from].start.div_euclid(section);
            let to = from + v[from..].iter().take_while(|k| k.start.div_euclid(section) == s).count();
            shapes.extend(shapes_of(&v[from..to], &map, 0, inst));
            from = to;
        }
    }
    Shaped {
        grid,
        scale: (root, mode),
        shapes,
        notes: details,
        doubled,
        lost,
        voices: voiced.len(),
    }
}

#[cfg(test)]
mod tests;
