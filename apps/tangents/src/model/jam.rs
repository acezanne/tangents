//! The mobile canvas' notes (see `remote::jam`), the arithmetic: what was played on a phone, as
//! written down against the song, goes to the quantisation's lines ([`quantised`]), and whole
//! bars of it loop across the arrangement as canvas shapes that render exactly those notes
//! ([`loop_shapes`]). A piano roll instrument takes them as a recorded take instead (see
//! `app::rec_lane`).
//!
//! As the play strip's rounds (`model::margin_play`), but several notes may sound at once:
//! they are dealt to voices, each a line of its own. A repeat's run of equal steps becomes one
//! shape with "note per grid step" on the repeat's grid. A shape has one velocity, so notes much
//! louder or softer than those before them begin another.

use crate::model::grid::{Grid, Steps};
use crate::model::margin_play::{self as mp, Placed};
use crate::model::render::ScaleMap;
use crate::model::shapes::{Anchor, Pt, Shape};
use soundcraft_time::TICKS_PER_QUARTER;

/// A note as played: its start and end on a straight count of ticks (no end: held), the song's
/// tick at its start, and the repeat that struck it (none: a finger).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Jotted {
    pub pitch: u8,
    pub vel: u8,
    pub from: f64,
    pub to: Option<f64>,
    pub song: f64,
    pub repeat: Option<Grid>,
}

/// A note on its lines (straight count of ticks).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Note {
    pub pitch: u8,
    pub vel: u8,
    pub from: i64,
    pub to: i64,
    pub repeat: Option<Grid>,
}

/// The notes on `grid`'s lines, in time order: each a step long at least, a held one lasting
/// until `now`. A repeat's start is on its own grid already and stays. Of two on one pitch the
/// later cuts the earlier short.
pub fn quantised(log: &[Jotted], grid: Grid, bar: i64, now: f64) -> Vec<Note> {
    let steps = grid.steps_in(bar);
    let mut out: Vec<Note> = log
        .iter()
        .map(|j| {
            // Lines are the song's; the straight count is a whole shift from it.
            let shift = j.from - j.song;
            let own = j.repeat.map_or(steps, |g| g.steps_in(bar));
            let s = own.snap(j.song.round() as i64);
            let to = j.to.unwrap_or(now).max(j.from) - shift;
            let least = own.at(own.index(s) + 1);
            // A repeat ends where the next one was struck, on its own line; else on the grid.
            let e = if j.repeat.is_some() && (to - least as f64).abs() < 1.5 { least } else { steps.snap(to.round() as i64).max(least) };
            let at = |t: i64| (t as f64 + shift).round() as i64;
            Note { pitch: j.pitch, vel: j.vel, from: at(s), to: at(e), repeat: j.repeat }
        })
        .collect();
    out.sort_by_key(|n| (n.from, n.pitch, std::cmp::Reverse(n.to)));
    out.dedup_by_key(|n| (n.from, n.pitch));
    for i in 0..out.len() {
        let next = out[i + 1..].iter().find(|m| m.pitch == out[i].pitch).map(|m| m.from);
        if let Some(n) = next {
            out[i].to = out[i].to.min(n);
        }
    }
    out
}

/// Where a loop goes: its instrument, its bars (from, length, ticks: from on the song), the
/// arrangement's length and bar, and the grids to draw on (the track's first).
pub struct Place<'a> {
    pub inst: usize,
    pub scale: &'a ScaleMap,
    pub from: i64,
    pub len: i64,
    pub total: i64,
    pub bar: i64,
    pub grids: [Grid; 2],
}

/// A time round the arrangement: its shapes, and the round it copies (shape for shape).
#[derive(Clone, Debug, PartialEq)]
pub struct Tile {
    pub shapes: Vec<Shape>,
    pub copy_of: Option<usize>,
}

/// The loop's `notes` (ticks from its start) as shapes, over and over across the arrangement,
/// sounding where it was played. `finish` makes a run's staircase what the canvas draws (on the
/// steps given). It is no longer than the arrangement.
pub fn loop_shapes(notes: &[Note], p: &Place<'_>, finish: impl Fn(Vec<Shape>, Steps) -> Vec<Shape>) -> Vec<Tile> {
    let (len, total) = (p.len.max(1), p.total.max(1));
    let notes: Vec<Note> =
        notes.iter().filter(|n| n.from >= 0 && n.from < len).map(|n| Note { to: n.to.min(len), ..*n }).filter(|n| n.to > n.from).collect();
    let made = |notes: Vec<Note>| runs(&notes, p, &finish);
    let start = p.from.rem_euclid(total);
    let mut out: Vec<Tile> = Vec::new();
    let mut whole: Option<(usize, i64)> = None;
    let mut at = start.rem_euclid(len);
    if at > 0 {
        at -= len;
    }
    while at < total {
        let fits = at >= 0 && at + len <= total;
        let tile = match whole.filter(|_| fits) {
            Some((i, from)) => {
                let dt = (at - from) as f64 / TICKS_PER_QUARTER as f64;
                Tile { shapes: out[i].shapes.iter().map(|s| s.shifted(dt, 0.0)).collect(), copy_of: Some(i) }
            }
            None => {
                let cut = notes.iter().map(|n| Note { from: n.from + at, to: (n.to + at).min(total), ..*n });
                Tile { shapes: made(cut.filter(|n| n.from >= 0 && n.from < total).collect()), copy_of: None }
            }
        };
        if fits && whole.is_none() {
            whole = Some((out.len(), at));
        }
        out.push(tile);
        at += len;
    }
    out
}

/// The notes dealt to voices, none with two at once: each goes on where a voice just ended (the
/// nearest pitch: a glide), else to one that is free.
fn voices(notes: &[Note]) -> Vec<Vec<Note>> {
    let mut out: Vec<Vec<Note>> = Vec::new();
    for n in notes {
        let free = out.iter_mut().filter_map(|v| {
            let last = v.last().copied()?;
            (last.to <= n.from).then_some((last.to != n.from, last.pitch.abs_diff(n.pitch), v))
        });
        match free.min_by_key(|f| (f.0, f.1)) {
            Some((_, _, v)) => v.push(*n),
            None => out.push(vec![*n]),
        }
    }
    out
}

/// The velocity a shape plays `n` at: in steps of 12 from the default (which needs no saying).
fn loudness(n: &Note) -> Option<u8> {
    let off = ((f32::from(n.vel) - f32::from(mp::VELOCITY)) / 12.0).round() as i16 * 12;
    (off != 0).then(|| (i16::from(mp::VELOCITY) + off).clamp(1, 127) as u8)
}

fn runs(notes: &[Note], p: &Place<'_>, finish: &impl Fn(Vec<Shape>, Steps) -> Vec<Shape>) -> Vec<Shape> {
    let mut out = Vec::new();
    for v in voices(notes) {
        let mut i = 0;
        while i < v.len() {
            let n = repeated(&v[i..], p.bar);
            if n > 1 {
                out.extend(repeat_shape(&v[i..i + n], p, finish).into_iter().map(|s| Shape { velocity: loudness(&v[i]), ..s }));
                i += n;
                continue;
            }
            // One at a time up to the next gap or repeat: on the grid that has all its lines.
            let mut j = i + 1;
            while j < v.len()
                && v[j].from == v[j - 1].to
                && v[j].pitch != v[j - 1].pitch
                && loudness(&v[j]) == loudness(&v[i])
                && repeated(&v[j..], p.bar) < 2
            {
                j += 1;
            }
            let run: Vec<Placed> = v[i..j].iter().map(|n| (n.pitch, n.from, n.to)).collect();
            let repeats = v[i..j].iter().filter_map(|n| n.repeat);
            // (1/48 has the lines of every choice.)
            let grids = p.grids.into_iter().chain(repeats).chain([Grid { den: 48, triplet: false }]);
            let on = |g: &Grid| run.iter().all(|n| [n.1, n.2].iter().all(|t| g.steps_in(p.bar).snap(*t) == *t));
            let grid = grids.into_iter().find(on).unwrap_or(p.grids[0]);
            let own = (grid != p.grids[0]).then(|| grid.label());
            let shapes = mp::shapes_of(&run, p.inst, p.scale).into_iter().map(|s| Shape { grid: own.clone(), ..s }).collect();
            out.extend(finish(shapes, grid.steps_in(p.bar)).into_iter().map(|s| Shape { velocity: loudness(&v[i]), ..s }));
            i = j;
        }
    }
    out
}

/// Strikes on their grids' lines (see `margin_play::repeats_joined`) as shapes with "note per
/// grid step", as they would be drawn: one for each run without a gap, a level one two corners.
/// Of several at once each is on a shape of its own.
pub fn repeat_shapes(strikes: &[mp::Strike], p: &Place<'_>, finish: impl Fn(Vec<Shape>, Steps) -> Vec<Shape>) -> Vec<Shape> {
    let mut notes: Vec<Note> = strikes
        .iter()
        .filter(|s| s.at >= 0 && s.at < p.total)
        .map(|s| {
            let steps = s.grid.steps_in(p.bar);
            Note { pitch: s.pitch, vel: mp::VELOCITY, from: s.at, to: steps.at(steps.index(s.at) + 1), repeat: Some(s.grid) }
        })
        .collect();
    notes.sort_by_key(|n| (n.from, n.pitch));
    notes.dedup_by_key(|n| (n.from, n.pitch));
    let finish = |s: Vec<Shape>, steps: Steps| if s.iter().all(|s| s.anchors.len() <= 2) { s } else { finish(s, steps) };
    let mut out = Vec::new();
    for v in voices(&notes) {
        let mut rest = v.as_slice();
        while !rest.is_empty() {
            let (run, more) = rest.split_at(repeated(rest, p.bar).clamp(1, rest.len()));
            out.extend(repeat_shape(run, p, &finish));
            rest = more;
        }
    }
    out
}

/// How many notes from the first are one repeat's, each a step of it, without a gap.
fn repeated(v: &[Note], bar: i64) -> usize {
    let Some(g) = v.iter().take(2).find_map(|n| n.repeat) else { return 0 };
    let steps = g.steps_in(bar);
    let step = |n: &Note| steps.snap(n.from) == n.from && n.to == steps.at(steps.index(n.from) + 1);
    let mut n = 0;
    while n < v.len() && step(&v[n]) && (n == 0 || (v[n].from == v[n - 1].to && v[n].repeat == Some(g) && loudness(&v[n]) == loudness(&v[0]))) {
        n += 1;
    }
    n
}

/// A repeat's run as one shape: a note per step of its grid.
fn repeat_shape(v: &[Note], p: &Place<'_>, finish: &impl Fn(Vec<Shape>, Steps) -> Vec<Shape>) -> Vec<Shape> {
    let Some(g) = v.iter().find_map(|n| n.repeat) else { return Vec::new() };
    let at = |t: i64, pitch: u8| Anchor::corner(Pt::new(t as f64 / TICKS_PER_QUARTER as f64, mp::degree_for(p.scale, pitch)));
    let mut anchors: Vec<Anchor> = Vec::new();
    let mut last = None;
    for n in v {
        if last == Some(n.pitch) {
            anchors.pop();
        } else {
            anchors.push(at(n.from, n.pitch));
        }
        anchors.push(at(n.to, n.pitch));
        last = Some(n.pitch);
    }
    let s = Shape { per_step: true, grid: (g != p.grids[0]).then(|| g.label()), ..Shape::new(p.inst, anchors) };
    finish(vec![s], g.steps_in(p.bar))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::fit_curve::from_notes;
    use crate::model::grid::CYCLE;
    use crate::model::notes::NoteKey;
    use crate::model::render::render;

    const Q: i64 = TICKS_PER_QUARTER;
    const S: i64 = Q / 4;
    const G16: Grid = Grid { den: 16, triplet: false };
    const G8: Grid = Grid { den: 8, triplet: false };
    const G8T: Grid = Grid { den: 8, triplet: true };

    fn jot(pitch: u8, from: f64, to: f64, song: f64) -> Jotted {
        Jotted { pitch, vel: mp::VELOCITY, from, to: Some(to), song, repeat: None }
    }

    fn note(pitch: u8, from: i64, to: i64) -> Note {
        Note { pitch, vel: mp::VELOCITY, from, to, repeat: None }
    }

    /// What the loop's shapes render, drawn as steps or as curves.
    fn heard(notes: &[Note], from: i64, len: i64, total: i64, quant: Grid) -> Vec<NoteKey> {
        let scale = ScaleMap::new(9, "minor");
        let p = Place { inst: 0, scale: &scale, from, len, total, bar: CYCLE, grids: [G16, quant] };
        let of = |curve: bool| {
            let tiles = loop_shapes(notes, &p, |s, steps| from_notes(s, curve, &scale, steps, total));
            let all: Vec<Shape> = tiles.into_iter().flat_map(|t| t.shapes).collect();
            let mut k: Vec<NoteKey> = render(&all, &scale, G16.steps_in(CYCLE), total).into_iter().map(|r| r.key).collect();
            k.sort();
            k
        };
        assert_eq!(of(true), of(false));
        of(true)
    }

    fn keys(notes: impl IntoIterator<Item = (u8, i64, i64)>) -> Vec<NoteKey> {
        let mut k: Vec<NoteKey> = notes.into_iter().map(|(pitch, a, b)| NoteKey { pitch, start: a, length: b - a }).collect();
        k.sort();
        k
    }

    #[test]
    fn fingers_go_to_the_songs_lines_and_repeats_stay_on_theirs() {
        // In a later round the song's count is not the straight one.
        let shift = 7.0 * Q as f64;
        let s = S as f64;
        let mut r = jot(62, shift + 320.0, shift + 640.0, 320.0);
        r.repeat = Some(G8T);
        let log = [jot(57, shift + s * 0.8, shift + s * 3.2, s * 0.8), r, jot(60, shift + s * 4.1, shift + s * 4.2, s * 4.1)];
        let q = quantised(&log, G16, CYCLE, 0.0);
        let k = shift as i64;
        assert_eq!(q[0], note(57, k + S, k + 3 * S));
        assert_eq!((q[1].from, q[1].to), (k + 320, k + 640), "a triplet stays one on a 1/16 grid");
        assert_eq!(q[2], note(60, k + 4 * S, k + 5 * S), "a step long at least");
        // Struck again before it was let go: cut there.
        let q = quantised(&[jot(57, 0.0, 900.0, 0.0), jot(57, 480.0, 1000.0, 480.0)], G16, CYCLE, 0.0);
        assert_eq!(q, [note(57, 0, 480), note(57, 480, 960)]);
    }

    #[test]
    fn a_chord_a_glide_and_a_restruck_note_loop_across_the_arrangement() {
        let notes = [note(57, 0, 2 * Q), note(60, 0, Q), note(64, Q, 2 * Q), note(64, 2 * Q, 3 * Q), note(69, 15 * S, 16 * S)];
        let total = 4 * CYCLE;
        let want = keys((0..4).flat_map(|b| notes.iter().map(move |n| (n.pitch, n.from + b * CYCLE, n.to + b * CYCLE))));
        assert_eq!(heard(&notes, 6 * CYCLE, CYCLE, total, G16), want);
    }

    #[test]
    fn a_loop_that_does_not_divide_the_arrangement_sounds_where_it_was_played() {
        let notes = [note(57, 0, Q), note(60, CYCLE, CYCLE + Q)];
        // Two bars from bar 2 of 5: at bars 2 and 4, its second bar at 1, 3, 5.
        let want = keys([(57, CYCLE), (57, 3 * CYCLE), (60, 0), (60, 2 * CYCLE), (60, 4 * CYCLE)].map(|(p, a)| (p, a, a + Q)));
        assert_eq!(heard(&notes, CYCLE, 2 * CYCLE, 5 * CYCLE, G16), want);
    }

    #[test]
    fn a_repeat_is_one_shape_and_plays_every_step() {
        for g in [G8, G8T] {
            let st = g.steps_in(CYCLE);
            let n = |k: i64, pitch: u8| Note { pitch, vel: mp::VELOCITY, from: st.at(k), to: st.at(k + 1), repeat: Some(g) };
            // Pressed on the line, repeated, then slid up.
            let notes = [Note { repeat: None, ..n(0, 57) }, n(1, 57), n(2, 57), n(3, 60), n(4, 60)];
            let want = keys(notes.iter().map(|n| (n.pitch, n.from, n.to)));
            assert_eq!(heard(&notes, 0, CYCLE, CYCLE, G16), want, "{g:?}");
            let scale = ScaleMap::new(9, "minor");
            let p = Place { inst: 0, scale: &scale, from: 0, len: CYCLE, total: CYCLE, bar: CYCLE, grids: [G16, G16] };
            assert_eq!(loop_shapes(&notes, &p, |s, _| s)[0].shapes.len(), 1);
        }
    }

    #[test]
    fn a_quantisation_off_the_tracks_grid_is_kept() {
        let st = G8T.steps_in(CYCLE);
        let notes = [note(57, st.at(1), st.at(2)), note(60, st.at(2), st.at(4))];
        assert_eq!(heard(&notes, 0, CYCLE, CYCLE, G8T), keys(notes.iter().map(|n| (n.pitch, n.from, n.to))));
    }
}
