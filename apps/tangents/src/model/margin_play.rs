//! Playing the canvas' margin (see `app::margin_play`): the arithmetic. The notes played on the
//! strip in one pass of the arrangement (a *round*), as the playhead stamped them, become the
//! canvas shapes that render exactly those notes:
//!
//! - each note's start and end go to the nearest grid line of its instrument's grid (a note
//!   is at least a step long, ends at the arrangement's end at the latest, and a later note
//!   cuts an earlier one short where they would overlap). Shapes carry one timing offset each,
//!   not one per note, so the played feel is not kept: the notes sit on the grid;
//! - notes that follow on without a gap (a glide, or a key let go on the step the next one
//!   starts) are one step line: a horizontal run at each note's degree, joined by upright
//!   strokes where the pitch changes (the renderer takes the upper end of an upright stroke, so
//!   each cell plays the note that starts there; see `model::render`). A gap, or the same pitch
//!   struck again, starts another shape;
//! - a pitch off the scale (played with shift) sits between the lines, where the canvas draws
//!   it; the renderer rounds it to the nearest line (halves go up), so it is kept in the scale.

use crate::model::grid::{Grid, Steps};
use crate::model::render::{BASE_PITCH, ScaleMap, line_of};
use crate::model::shapes::{Anchor, NoteMark, Pt, Shape};
use soundcraft_time::TICKS_PER_QUARTER;

/// How many rounds with notes are kept.
pub const KEEP: usize = 8;
/// How hard a strip note is played.
pub const VELOCITY: u8 = 100;

/// A note played on the strip: its pitch, and its start and end (ticks; no end while held).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Played {
    pub pitch: u8,
    pub from: i64,
    pub to: Option<i64>,
}

/// One pass of the arrangement's notes, on instrument `inst`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Round {
    pub inst: usize,
    pub notes: Vec<Played>,
    pub strikes: Vec<Strike>,
    /// The notes heard in the audio input, one at a time: read again while they come in, and put
    /// in place then (see `app::sing`).
    pub sung: Vec<Played>,
    /// Which round it is, for them (0: none yet).
    pub id: u64,
}

/// A strike of a key held to repeat (see `app::note_repeat`): its pitch, its tick, the grid it
/// is on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Strike {
    pub pitch: u8,
    pub at: i64,
    pub grid: Grid,
}

impl Round {
    pub fn is_empty(&self) -> bool {
        self.notes.is_empty() && self.strikes.is_empty() && self.sung.is_empty()
    }

    pub fn clear(&mut self) {
        self.notes.clear();
        self.strikes.clear();
        self.sung.clear();
    }
}

/// A key pressed first and then held to repeat: its note, up to the first strike, is the
/// repeat's step before that when it is about one long, and nothing when it is less; the notes
/// that stay, and the strikes on their lines.
pub fn repeats_joined(notes: &[Played], strikes: &[Strike], bar: i64) -> (Vec<Played>, Vec<Strike>) {
    let mut out: Vec<Strike> = strikes.iter().map(|s| Strike { at: s.grid.steps_in(bar).snap(s.at), ..*s }).collect();
    let mut stay = Vec::new();
    for n in notes {
        let next = strikes.iter().find(|s| s.pitch == n.pitch && n.to.is_some_and(|t| (t - s.at).abs() <= 1));
        let Some(s) = next else {
            stay.push(*n);
            continue;
        };
        let steps = s.grid.steps_in(bar);
        match steps.index(steps.snap(s.at)) - steps.index(steps.snap(n.from)) {
            ..=0 => {}
            1 => out.push(Strike { at: steps.snap(n.from), ..*s }),
            _ => stay.push(*n),
        }
    }
    (stay, out)
}

/// A note as placed on the grid: pitch, start, end (ticks).
pub type Placed = (u8, i64, i64);

/// The pitch a degree would play were the scale's pitches unbounded.
fn raw_pitch(scale: &ScaleMap, d: i64) -> i64 {
    BASE_PITCH + i64::from(scale.root) + 12 * d.div_euclid(scale.len()) + i64::from(scale.interval(d))
}

/// The pitch the strip plays at degree `d` (fractional: between the lines): the nearest line's,
/// or (`free`, shift held) the nearest semitone. None off the MIDI range.
pub fn pitch_at(scale: &ScaleMap, d: f64, free: bool) -> Option<u8> {
    if !free {
        return scale.pitch(line_of(d));
    }
    let lo = d.floor() as i64;
    let (a, b) = (raw_pitch(scale, lo) as f64, raw_pitch(scale, lo + 1) as f64);
    let p = (a + (b - a) * (d - lo as f64)).round() as i64;
    u8::try_from(p).ok().filter(|p| *p <= 127)
}

/// The degree that plays `pitch` in `scale`: a line's, or between two lines for a pitch off the
/// scale (as far between as the semitones are).
pub fn degree_for(scale: &ScaleMap, pitch: u8) -> f64 {
    if let Some(d) = scale.degree_of(pitch) {
        return d as f64;
    }
    let p = i64::from(pitch);
    let start = (p - BASE_PITCH - i64::from(scale.root)).div_euclid(12) * scale.len() - 1;
    for k in start..start + scale.len() + 2 {
        let (a, b) = (raw_pitch(scale, k), raw_pitch(scale, k + 1));
        if a <= p && p < b {
            return k as f64 + (p - a) as f64 / (b - a) as f64;
        }
    }
    0.0
}

/// A round's notes dealt to lines, none with two at once (a chord's go to one each): each note
/// goes on the free line that ended nearest its pitch, else begins another. What the strip plays
/// is one line.
pub fn lines(notes: &[Played]) -> Vec<Vec<Played>> {
    let mut sorted = notes.to_vec();
    sorted.sort_by_key(|n| n.from);
    let mut out: Vec<Vec<Played>> = Vec::new();
    for n in sorted {
        let free = out.iter_mut().filter_map(|l| {
            let last = l.last().copied()?;
            (last.pitch == n.pitch || last.to.is_some_and(|t| t <= n.from)).then_some((last.pitch.abs_diff(n.pitch), l))
        });
        match free.min_by_key(|f| f.0) {
            Some((_, l)) => l.push(n),
            None => out.push(vec![n]),
        }
    }
    out
}

/// The notes of a line placed on the grid `steps` (see the module notes), in time order; a
/// note still held ends at `now` (as it is, not on the grid: the ghost grows with the playhead),
/// a step long at least.
pub fn placed(notes: &[Played], steps: Steps, total: i64, now: i64) -> Vec<Placed> {
    let mut sorted: Vec<&Played> = notes.iter().collect();
    sorted.sort_by_key(|n| n.from);
    let mut out: Vec<Placed> = Vec::new();
    for n in sorted {
        let s = steps.snap(n.from).max(0);
        if s >= total {
            continue;
        }
        let one = steps.at(steps.index(s) + 1);
        let e = match n.to {
            Some(t) => steps.snap(t).max(one),
            None => now.max(one),
        }
        .min(total);
        // A later note cuts an earlier one short (one starting on the same step replaces it).
        if let Some(prev) = out.last_mut()
            && prev.2 > s
        {
            prev.2 = s;
        }
        out.retain(|p| p.2 > p.1);
        out.push((n.pitch, s, e));
    }
    out
}

/// The shapes on instrument `inst` that render `notes` (placed, in time order) in `scale`: one
/// step line per run of notes that follow on without a gap at different pitches.
pub fn shapes_of(notes: &[Placed], inst: usize, scale: &ScaleMap) -> Vec<Shape> {
    let q = TICKS_PER_QUARTER as f64;
    let mut out: Vec<Vec<Anchor>> = Vec::new();
    let mut prev: Option<Placed> = None;
    for &(pitch, s, e) in notes {
        let d = degree_for(scale, pitch);
        let joined = prev.is_some_and(|p| p.2 == s && p.0 != pitch);
        let at = |t: i64| Anchor::corner(Pt::new(t as f64 / q, d));
        match out.last_mut() {
            Some(run) if joined => run.extend([at(s), at(e)]),
            _ => out.push(vec![at(s), at(e)]),
        }
        prev = Some((pitch, s, e));
    }
    out.into_iter().map(|a| Shape::new(inst, a)).collect()
}

/// The least a note off the grid lasts, and the longest rest a line of them goes over (ticks).
const LEAST: i64 = TICKS_PER_QUARTER / 32;
const JOIN: i64 = TICKS_PER_QUARTER / 8;
/// How much of a note's time a curve through notes off the grid stays on its pitch.
const LEVEL: f64 = 0.6;

/// The notes of a line as played, on no grid, one at a time and in time order; one still held
/// ends at `now`.
pub fn placed_free(notes: &[Played], total: i64, now: i64) -> Vec<Placed> {
    let mut sorted: Vec<&Played> = notes.iter().filter(|n| n.from < total).collect();
    sorted.sort_by_key(|n| n.from);
    let mut out: Vec<Placed> = Vec::new();
    for n in sorted {
        let s = n.from.max(0);
        let e = n.to.unwrap_or(now).max(s + LEAST).min(total);
        if let Some(prev) = out.last_mut() {
            prev.2 = prev.2.min(s);
        }
        out.retain(|p| p.2 > p.1);
        out.push((n.pitch, s, e));
    }
    out
}

/// The shapes that play `notes` (see [`placed_free`]) where and as long as they are: their pulse
/// unlocked (see `model::pulse`), a note begun on an anchor of each. One per run of notes at
/// different pitches with no more than a short rest ([`JOIN`]) between them, as a curve or in
/// steps.
pub fn free_shapes_of(notes: &[Placed], inst: usize, scale: &ScaleMap, curve: bool) -> Vec<Shape> {
    let beat = |t: i64| t as f64 / TICKS_PER_QUARTER as f64;
    let mut runs: Vec<Vec<Placed>> = Vec::new();
    for n in notes {
        match runs.last_mut() {
            Some(r) if r.last().is_some_and(|l| n.1 - l.2 <= JOIN && l.0 != n.0) => r.push(*n),
            _ => runs.push(vec![*n]),
        }
    }
    let shape = |run: Vec<Placed>| {
        // Each note's anchors: where it begins, and where its level stretch ends.
        let mut points = Vec::new();
        for (i, &(pitch, s, e)) in run.iter().enumerate() {
            let d = degree_for(scale, pitch);
            let (a, held) = (beat(s), run.get(i + 1).map_or(e, |n| n.1));
            let b = if curve && i + 1 < run.len() { a + (beat(held) - a) * LEVEL } else { beat(held) };
            points.extend([Pt::new(a, d), Pt::new(b, d)]);
        }
        let mut anchors = if curve { crate::model::fit_curve::handles(&points) } else { points.into_iter().map(Anchor::corner).collect() };
        for (i, &(_, s, e)) in run.iter().enumerate() {
            let rest = run.get(i + 1).is_some_and(|n| n.1 > e);
            anchors[2 * i].note = Some(NoteMark { start: true, len: rest.then(|| beat(e - s)), ..NoteMark::default() });
        }
        Shape { free: true, ..Shape::new(inst, anchors) }
    };
    runs.into_iter().map(shape).collect()
}

/// The rounds kept after `done` ended: it joins them if it has notes, the oldest going past
/// [`KEEP`].
pub fn keep(kept: &mut Vec<Round>, done: Round) {
    if done.is_empty() {
        return;
    }
    kept.push(done);
    if kept.len() > KEEP {
        kept.remove(0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::notes::NoteKey;
    use crate::model::render::render;

    const Q: i64 = TICKS_PER_QUARTER;
    /// Sixteenths in 4/4.
    fn steps() -> Steps {
        Steps::per_cycle(16)
    }
    fn minor() -> ScaleMap {
        ScaleMap::new(9, "minor")
    }

    fn note(pitch: u8, from: i64, to: i64) -> Played {
        Played { pitch, from, to: Some(to) }
    }

    fn rendered(shapes: &[Shape], total: i64) -> Vec<NoteKey> {
        render(shapes, &minor(), steps(), total).into_iter().map(|r| r.key).collect()
    }

    #[test]
    fn the_strip_plays_the_nearest_line_or_with_shift_the_nearest_semitone() {
        let s = minor();
        // a minor: degree 0 is a3 (57), 1 b3, 2 c4.
        assert_eq!(pitch_at(&s, 0.0, false), Some(57));
        assert_eq!(pitch_at(&s, 0.4, false), Some(57));
        assert_eq!(pitch_at(&s, 0.6, false), Some(59));
        // Between a3 and b3 lies a#3.
        assert_eq!(pitch_at(&s, 0.5, true), Some(58));
        assert_eq!(pitch_at(&s, 1.0, true), Some(59));
        assert_eq!(degree_for(&s, 58), 0.5);
        assert_eq!(degree_for(&s, 60), 2.0);
        assert_eq!(degree_for(&s, 45), -7.0);
        assert!(pitch_at(&s, 200.0, false).is_none(), "off the range");
    }

    #[test]
    fn played_notes_go_to_the_grid_a_step_long_at_least_cut_at_the_end_and_by_the_next() {
        let st = Q / 4;
        let total = 16 * Q;
        let notes = [note(57, 10, st * 3 + 20), note(60, st * 3 + 30, st * 3 + 40), note(62, 15 * Q + 5, 17 * Q)];
        let p = placed(&notes, steps(), total, 0);
        assert_eq!(p, vec![(57, 0, st * 3), (60, st * 3, st * 4), (62, 15 * Q, total)]);
        // A held note ends at the playhead.
        let held = [Played { pitch: 57, from: 0, to: None }];
        assert_eq!(placed(&held, steps(), total, Q + 7), vec![(57, 0, Q + 7)]);
        // Two on the same step: the later one.
        let twice = [note(57, 0, Q), note(59, 5, Q)];
        assert_eq!(placed(&twice, steps(), total, 0), vec![(59, 0, Q)]);
    }

    #[test]
    fn a_chord_goes_on_lines_of_its_own_and_what_follows_on_stays_on_one() {
        let run = [note(57, 0, 100), note(60, 100, 200), note(60, 230, 300)];
        assert_eq!(lines(&run), [run.to_vec()]);
        let chords = [note(57, 0, Q), note(64, 5, Q), note(65, 2 * Q, 3 * Q), Played { pitch: 55, from: 2 * Q + 3, to: None }];
        assert_eq!(lines(&chords), [vec![chords[0], chords[3]], vec![chords[1], chords[2]]], "each to the nearest");
    }

    #[test]
    fn the_shapes_render_exactly_the_notes_played() {
        let st = Q / 4;
        let total = 16 * Q;
        // A glide up and down, a gap, the same pitch twice, one more after a gap.
        let notes = vec![(57, 0, 2 * st), (60, 2 * st, 3 * st), (62, 3 * st, Q), (57, 2 * Q, 3 * Q), (57, 3 * Q, 4 * Q), (64, 5 * Q, 6 * Q)];
        let shapes = shapes_of(&notes, 0, &minor());
        assert_eq!(shapes.len(), 4, "the glide is one line: {shapes:?}");
        assert_eq!(shapes[0].anchors.len(), 6);
        let mut want: Vec<NoteKey> = notes.iter().map(|n| NoteKey { pitch: n.0, start: n.1, length: n.2 - n.1 }).collect();
        want.sort();
        assert_eq!(rendered(&shapes, total), want);
    }

    #[test]
    fn off_the_grid_the_shapes_play_the_notes_where_they_were() {
        let notes = [note(57, 13, 400), note(60, 433, 700), note(64, 700, 1111), note(64, 1130, 1500), note(62, 2000, 2003)];
        let placed = placed_free(&notes, 16 * Q, 0);
        for curve in [true, false] {
            let shapes = free_shapes_of(&placed, 0, &minor(), curve);
            assert_eq!(shapes.len(), 3, "a repeat and a rest begin another");
            let mut got: Vec<_> = rendered(&shapes, 16 * Q).iter().map(|k| (k.pitch, k.start, k.start + k.length)).collect();
            got.sort_by_key(|n| n.1);
            assert_eq!(got, placed, "curve: {curve}");
        }
    }

    #[test]
    fn a_note_held_before_it_repeats_is_the_step_before_or_stays() {
        let (st, grid) = (Q / 4, Grid::default());
        let strikes = [Strike { pitch: 57, at: 4 * st + 1, grid }, Strike { pitch: 57, at: 5 * st, grid }];
        let at = |s: &[Strike]| s.iter().map(|s| s.at).collect::<Vec<_>>();
        let of = |from: i64| repeats_joined(&[note(57, from, 4 * st), note(60, 0, 4 * st)], &strikes, 4 * Q);
        let other = note(60, 0, 4 * st);
        assert_eq!((of(3 * st + 10).0, at(&of(3 * st + 10).1)), (vec![other], vec![4 * st, 5 * st, 3 * st]));
        assert_eq!((of(4 * st - 20).0, at(&of(4 * st - 20).1)), (vec![other], vec![4 * st, 5 * st]));
        assert_eq!((of(10).0, of(10).1.len()), (vec![note(57, 10, 4 * st), other], 2), "held long: a note of its own");
    }

    #[test]
    fn at_most_eight_rounds_with_notes_are_kept() {
        let mut kept = Vec::new();
        keep(&mut kept, Round::default());
        assert!(kept.is_empty(), "an empty round is not kept");
        for i in 0..10 {
            keep(&mut kept, Round { inst: i, notes: vec![note(60, 0, Q)], ..Round::default() });
        }
        assert_eq!(kept.len(), KEEP);
        assert_eq!(kept[0].inst, 2, "the oldest went");
    }
}
