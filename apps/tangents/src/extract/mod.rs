//! Notes from audio: "extract melody to shape", "extract bass to canvas" and "extract drums" on an
//! audio track.
//!
//! The analysis ([`melody`], [`bass`], [`drums`], on [`pitch`]) works on the sounding part of a track's file
//! (a loop's window, a one-shot's whole file) in the file's own frames. [`Place`] puts what it
//! finds where the track plays it: each repetition of a loop, the one-shot at its start, in ticks,
//! inside the arrangement. Then the snapping the user chose ([`Snapping`]): starts and ends to the
//! grid (or left where they are), pitches to the scale (or to the nearest semitone). Before that
//! a line is retuned ([`retune`]): its common offset from the semitones taken out (a take sung a
//! little flat throughout), and moved by whole octaves as the popup's "octave" says (auto: a bass
//! line into c2-b2, a melody where it was sung).
//!
//! A melody becomes canvas shapes ([`shapes_of`]): a shape is one phrase, a stepped line through
//! its notes (along each note at its pitch, straight up or down to the next where it begins), so
//! the canvas renders it back into those notes. A rest, or the same pitch again, starts a new
//! shape: a line cannot hold a gap, and a level line is one held note (see `model::render`).
//!
//! Everything here is pure; the app runs the analysis on a thread of its own.

pub mod bass;
pub mod drums;
pub mod live;
pub mod melody;
pub mod pitch;
#[cfg(test)]
mod real;

use crate::model::grid::Steps;
use crate::model::notes::NoteKey;
use crate::model::render::ScaleMap;
use crate::model::shapes::{Anchor, Pt, Shape};
use soundcraft_time::TICKS_PER_QUARTER;

/// Where the analysed audio plays: its frames `0..frames` from each tick in `at`, `ticks_per_frame`
/// apart, inside an arrangement `total` ticks long, `semitones` higher than the file (a one-shot's
/// vari-speed).
#[derive(Clone, Debug, PartialEq)]
pub struct Place {
    pub at: Vec<i64>,
    pub frames: f64,
    pub ticks_per_frame: f64,
    pub total: i64,
    pub semitones: f64,
}

impl Place {
    /// Frames `s..e` played from `a`, in ticks inside the arrangement, if any of it is.
    fn span(&self, a: i64, s: f64, e: f64) -> Option<(i64, i64)> {
        let (s, e) = (s.clamp(0.0, self.frames), e.clamp(0.0, self.frames));
        let ts = a + (s * self.ticks_per_frame).round() as i64;
        let te = a + (e * self.ticks_per_frame).round() as i64;
        let (ts, te) = (ts.max(0), te.min(self.total));
        (te > ts).then_some((ts, te))
    }
}

/// A note placed in the arrangement (ticks), its pitch still fractional.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Placed {
    pub start: i64,
    pub end: i64,
    pub pitch: f64,
    pub velocity: u8,
}

/// The notes where the track plays them, by start.
pub fn place_notes(notes: &[melody::Note], p: &Place) -> Vec<Placed> {
    let mut out: Vec<Placed> =
        p.at.iter()
            .flat_map(|&a| {
                notes.iter().filter_map(move |n| {
                    p.span(a, n.start, n.end).map(|(start, end)| Placed { start, end, pitch: n.pitch + p.semitones, velocity: n.velocity })
                })
            })
            .collect();
    out.sort_by_key(|n| n.start);
    out
}

/// The hits where the track plays them: (tick, class, velocity), by tick.
pub fn place_hits(hits: &[drums::Hit], p: &Place) -> Vec<(i64, drums::Class, u8)> {
    let mut out: Vec<(i64, drums::Class, u8)> =
        p.at.iter()
            .flat_map(|&a| {
                hits.iter().filter_map(move |h| {
                    let t = a + (h.at * p.ticks_per_frame).round() as i64;
                    (h.at < p.frames && (0..p.total).contains(&t)).then_some((t, h.class, h.velocity))
                })
            })
            .collect();
    out.sort_by_key(|h| (h.0, h.1));
    out
}

/// What the results snap to.
#[derive(Clone, Debug)]
pub struct Snapping<'a> {
    /// The target track's grid.
    pub steps: Steps,
    /// Starts and ends on its lines (else where they were found).
    pub grid: bool,
    /// The target track's scale.
    pub scale: &'a ScaleMap,
    /// Pitches in it (else the nearest semitone).
    pub in_scale: bool,
    /// Every note kept: one snapped onto the start of the one before moves to the next grid line
    /// (else the longer of the two stays).
    pub keep_all: bool,
}

/// The common offset (semitones, within half of one) of `notes` from the semitones, by length:
/// 0 unless they agree on it (the mean's resultant at least a half) and it is 0.15 to 0.35.
pub fn tuning_of(notes: &[melody::Note]) -> f64 {
    let (mut c, mut s, mut w) = (0.0, 0.0, 0.0);
    for n in notes {
        let d = (n.end - n.start).max(0.0);
        let a = std::f64::consts::TAU * (n.pitch - n.pitch.round());
        (c, s, w) = (c + d * a.cos(), s + d * a.sin(), w + d);
    }
    if w <= 0.0 {
        return 0.0;
    }
    let off = s.atan2(c) / std::f64::consts::TAU;
    // Nearer half a semitone it could be either way: left as sung.
    if c.hypot(s) / w >= 0.5 && (0.15..=0.35).contains(&off.abs()) { off } else { 0.0 }
}

/// The middle pitch of `notes` by length.
fn middle(notes: &[melody::Note]) -> Option<f64> {
    let mut v: Vec<(f64, f64)> = notes.iter().map(|n| (n.pitch, (n.end - n.start).max(0.0))).collect();
    v.sort_by(|a, b| a.0.total_cmp(&b.0));
    let half = v.iter().map(|x| x.1).sum::<f64>() / 2.0;
    let mut run = 0.0;
    v.iter()
        .find(|x| {
            run += x.1;
            run >= half
        })
        .or(v.last())
        .map(|x| x.0)
}

/// The lowest pitch auto puts a bass line's middle at (c2), and an octave up the highest.
pub const BASS_FROM: f64 = 36.0;

/// The semitones `notes` move: `octave` octaves when given; else (auto) for a bass line the whole
/// octaves that bring its middle pitch into c2-b2, for a melody none.
pub fn octave_shift(notes: &[melody::Note], bass: bool, octave: Option<i8>) -> f64 {
    match octave {
        Some(o) => 12.0 * f64::from(o),
        None if bass => middle(notes).map_or(0.0, |m| -12.0 * ((m - BASS_FROM) / 12.0).floor()),
        None => 0.0,
    }
}

/// `notes` retuned (see [`tuning_of`]) and moved by octaves (see [`octave_shift`]).
pub fn retune(notes: &[melody::Note], bass: bool, octave: Option<i8>) -> Vec<melody::Note> {
    let by = octave_shift(notes, bass, octave) - tuning_of(notes);
    notes.iter().map(|n| melody::Note { pitch: n.pitch + by, ..*n }).collect()
}

/// The pitch of the scale nearest `m` (fractional MIDI pitch); the lower of two as near.
pub fn nearest_in_scale(scale: &ScaleMap, m: f64) -> u8 {
    let r = m.round() as i64;
    (r - 6..=r + 6)
        .filter_map(|p| u8::try_from(p).ok().filter(|p| *p <= 127 && scale.degree_of(*p).is_some()))
        .min_by(|a, b| (f64::from(*a) - m).abs().total_cmp(&(f64::from(*b) - m).abs()).then(a.cmp(b)))
        .unwrap_or_else(|| r.clamp(0, 127) as u8)
}

/// Notes snapped as `s` says, inside `0..total`: one at a time (a note that would overlap the
/// next ends where it begins; of two snapped to one start the longer stays). With velocities.
pub fn snap_notes(notes: &[Placed], s: &Snapping, total: i64) -> Vec<(NoteKey, u8)> {
    let mut out: Vec<(NoteKey, u8, i64, i64)> = notes
        .iter()
        .filter_map(|n| {
            let pitch = if s.in_scale { nearest_in_scale(s.scale, n.pitch) } else { n.pitch.round().clamp(0.0, 127.0) as u8 };
            let (mut a, mut b) = (n.start, n.end);
            if s.grid {
                a = s.steps.snap(a);
                b = s.steps.snap(b);
                if b <= a {
                    b = s.steps.at(s.steps.index(a) + 1);
                }
            }
            let b = b.min(total);
            (b > a && a >= 0).then_some((NoteKey { pitch, start: a, length: b - a }, n.velocity, n.end - n.start, n.start))
        })
        .collect();
    // By start, the longer first where two start together (keeping all: the earlier found first).
    out.sort_by_key(|x| (x.0.start, if s.keep_all { x.3 } else { -x.2 }));
    if s.keep_all {
        // A note on the one before's start moves to the next line (past the end: gone after all).
        for i in 1..out.len() {
            let prev = out[i - 1].0.start;
            let n = &mut out[i].0;
            if n.start <= prev {
                let end = n.start + n.length;
                n.start = if s.grid { s.steps.at(s.steps.index(prev) + 1) } else { prev + 1 };
                n.length = (end - n.start).max(if s.grid { s.steps.len(s.steps.index(n.start)) } else { 1 }).min(total - n.start);
            }
        }
        out.retain(|x| x.0.start < total && x.0.length > 0);
    }
    out.dedup_by_key(|x| x.0.start);
    for i in 1..out.len() {
        let next = out[i].0.start;
        let prev = &mut out[i - 1].0;
        if prev.start + prev.length > next {
            prev.length = next - prev.start;
        }
    }
    out.into_iter().filter(|x| x.0.length > 0).map(|x| (x.0, x.1)).collect()
}

/// Hits snapped to the grid's lines (when `grid`), each a grid step long, inside `0..total`: (row,
/// start, length, velocity), one per row and start (the loudest).
pub fn snap_hits(hits: &[(i64, drums::Class, u8)], steps: Steps, grid: bool, total: i64) -> Vec<(usize, i64, i64, u8)> {
    let mut out: Vec<(usize, i64, i64, u8)> = hits
        .iter()
        .filter_map(|&(t, class, v)| {
            let start = if grid { steps.snap(t) } else { t };
            let len = steps.len(steps.index(start)).max(1);
            (0..total).contains(&start).then_some((class.row(), start, len.min(total - start), v))
        })
        .collect();
    out.sort_by_key(|h| (h.0, h.1, std::cmp::Reverse(h.3)));
    out.dedup_by_key(|h| (h.0, h.1));
    out.sort_by_key(|h| (h.1, h.0));
    out
}

/// The canvas degree of `pitch` in `scale`: its line when it is in the scale, else the fraction of
/// the way from the scale note under it to the one over it.
pub fn degree_of(scale: &ScaleMap, pitch: u8) -> f64 {
    if let Some(d) = scale.degree_of(pitch) {
        return d as f64;
    }
    let below = (1..12).find_map(|k| pitch.checked_sub(k).and_then(|p| scale.degree_of(p).map(|d| (p, d))));
    let above = (1..12).find_map(|k| pitch.checked_add(k).and_then(|p| scale.degree_of(p).map(|d| (p, d))));
    match (below, above) {
        (Some((lo, d)), Some((hi, _))) => d as f64 + f64::from(pitch - lo) / f64::from(hi - lo),
        (Some((_, d)), None) => d as f64 + 0.5,
        (None, Some((_, d))) => d as f64 - 0.5,
        (None, None) => 0.0,
    }
}

/// Shapes for instrument `inst` that render `notes` (sorted, one at a time) in `scale`: a shape
/// per phrase. Notes less than `join` ticks apart are one phrase (the first held to the next);
/// a longer rest, or the same pitch again, begins another.
pub fn shapes_of(notes: &[NoteKey], scale: &ScaleMap, join: i64, inst: usize) -> Vec<Shape> {
    let beats = |t: i64| t as f64 / TICKS_PER_QUARTER as f64;
    let mut out = Vec::new();
    let mut phrase: Vec<(i64, i64, u8)> = Vec::new();
    let mut flush = |phrase: &mut Vec<(i64, i64, u8)>| {
        let mut anchors = Vec::new();
        for &(s, e, p) in phrase.iter() {
            let d = degree_of(scale, p);
            anchors.push(Anchor::corner(Pt::new(beats(s), d)));
            anchors.push(Anchor::corner(Pt::new(beats(e), d)));
        }
        if !anchors.is_empty() {
            out.push(Shape { nudge_ms: None, block: None, mod_curve: false, group: Vec::new(), tangents: Vec::new(), wave: None, env: None, velocity: None, tidy: None, ink: None, inst, anchors, ..Default::default() });
        }
        phrase.clear();
    };
    for n in notes {
        let end = n.start + n.length;
        if let Some(last) = phrase.last_mut() {
            let gap = n.start - last.1;
            if (0..=join).contains(&gap) && n.pitch != last.2 {
                last.1 = n.start;
            } else {
                flush(&mut phrase);
            }
        }
        phrase.push((n.start, end, n.pitch));
    }
    flush(&mut phrase);
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::grid::Grid;
    use crate::model::render::render;

    fn key(pitch: u8, start: i64, length: i64) -> NoteKey {
        NoteKey { pitch, start, length }
    }

    const S16: i64 = 240;

    /// Rendered notes in time order (the renderer sorts them by pitch first).
    fn by_start(r: Vec<crate::model::render::Rendered>) -> Vec<NoteKey> {
        let mut k: Vec<NoteKey> = r.into_iter().map(|r| r.key).collect();
        k.sort_by_key(|k| (k.start, k.pitch));
        k
    }

    #[test]
    fn a_loop_places_its_window_on_every_repetition() {
        // Two bars of file (96 000 frames) a bar's window from bar 1, looping over 3 bars.
        let p = Place { at: vec![0, 3840, 7680], frames: 48_000.0, ticks_per_frame: 3840.0 / 48_000.0, total: 3 * 3840, semitones: 0.0 };
        let notes = [
            melody::Note { start: 0.0, end: 12_000.0, pitch: 60.2, velocity: 100 },
            melody::Note { start: 46_000.0, end: 60_000.0, pitch: 62.0, velocity: 90 },
        ];
        let placed = place_notes(&notes, &p);
        assert_eq!(placed.len(), 6);
        assert_eq!((placed[0].start, placed[0].end), (0, 960));
        assert_eq!((placed[1].start, placed[1].end), (3680, 3840), "cut at the window's end");
        assert_eq!(placed[2].start, 3840);
        // A tile from before the start is cut at 0, one past the end at the end.
        let p = Place { at: vec![-1920, 1920], total: 3840, ..p };
        let placed = place_notes(&notes, &p);
        assert_eq!(placed.iter().map(|n| (n.start, n.end)).collect::<Vec<_>>(), vec![(1760, 1920), (1920, 2880)]);
        let hits =
            [drums::Hit { at: 0.0, class: drums::Class::Kick, velocity: 100 }, drums::Hit { at: 30_000.0, class: drums::Class::Snare, velocity: 80 }];
        let placed = place_hits(&hits, &Place { at: vec![0, 3840], total: 7680, ..p });
        assert_eq!(placed.iter().map(|h| h.0).collect::<Vec<_>>(), vec![0, 2400, 3840, 6240]);
    }

    #[test]
    fn snapping_to_grid_and_scale_are_independent() {
        let scale = ScaleMap::new(0, "minor");
        let steps = Grid::default().steps_in(3840);
        let notes = [
            Placed { start: 10, end: 470, pitch: 60.1, velocity: 100 },
            // E natural: not in C minor; between Eb and F, nearer Eb (63.6 rounds to 64, nearest in
            // the scale is 63).
            Placed { start: 500, end: 950, pitch: 63.6, velocity: 90 },
        ];
        let both = snap_notes(&notes, &Snapping { steps, grid: true, scale: &scale, in_scale: true, keep_all: false }, 3840);
        assert_eq!(both.iter().map(|n| n.0).collect::<Vec<_>>(), vec![key(60, 0, 480), key(63, 480, 480)]);
        let free = snap_notes(&notes, &Snapping { steps, grid: false, scale: &scale, in_scale: false, keep_all: false }, 3840);
        assert_eq!(free.iter().map(|n| n.0).collect::<Vec<_>>(), vec![key(60, 10, 460), key(64, 500, 450)]);
        let grid_only = snap_notes(&notes, &Snapping { steps, grid: true, scale: &scale, in_scale: false, keep_all: false }, 3840);
        assert_eq!(grid_only[1].0, key(64, 480, 480));
        let scale_only = snap_notes(&notes, &Snapping { steps, grid: false, scale: &scale, in_scale: true, keep_all: false }, 3840);
        assert_eq!(scale_only[1].0, key(63, 500, 450));
        // Two notes snapped to one start: the longer stays; overlaps end where the next begins.
        let crowd = [Placed { start: 0, end: 100, pitch: 60.0, velocity: 1 }, Placed { start: 100, end: 900, pitch: 62.0, velocity: 1 }];
        let s = snap_notes(&crowd, &Snapping { steps, grid: true, scale: &scale, in_scale: true, keep_all: false }, 3840);
        assert_eq!(s.iter().map(|n| n.0).collect::<Vec<_>>(), vec![key(62, 0, 960)]);
        assert_eq!(nearest_in_scale(&scale, 61.5), 62);
        assert_eq!(nearest_in_scale(&scale, 61.0), 60, "between two as near: the lower");
    }

    #[test]
    fn a_line_is_retuned_and_moved_by_octaves() {
        let n = |s: f64, p: f64| melody::Note { start: s, end: s + 1.0, pitch: p, velocity: 100 };
        // A quarter tone flat throughout: back on the semitones.
        let flat = [n(0.0, 39.75), n(1.0, 42.8), n(2.0, 44.7)];
        assert!((tuning_of(&flat) + 0.25).abs() < 0.05);
        let back = retune(&flat, false, None);
        assert!(back.iter().zip([40.0, 43.0, 45.0]).all(|(b, w)| (b.pitch - w).abs() < 0.1), "{back:?}");
        // In tune, scattered, or near half a semitone off: left alone.
        assert_eq!(tuning_of(&[n(0.0, 40.05), n(1.0, 43.0)]), 0.0);
        assert_eq!(tuning_of(&[n(0.0, 40.3), n(1.0, 43.7), n(2.0, 45.0)]), 0.0);
        assert_eq!(tuning_of(&[n(0.0, 40.55), n(1.0, 43.45)]), 0.0);
        // Octaves: auto puts a bass line's middle (by length) in c2-b2, leaves a melody.
        let high = [n(0.0, 57.0), n(1.0, 60.0), n(2.0, 64.0)];
        assert_eq!(octave_shift(&high, true, None), -24.0);
        assert_eq!(octave_shift(&[n(0.0, 30.0)], true, None), 12.0);
        assert_eq!(octave_shift(&[n(0.0, 40.0)], true, None), 0.0);
        assert_eq!(octave_shift(&high, false, None), 0.0);
        assert_eq!(octave_shift(&high, false, Some(-1)), -12.0);
        assert_eq!(retune(&high, true, Some(0))[0].pitch, 57.0);
    }

    #[test]
    fn keep_all_moves_a_crowded_note_to_the_next_line() {
        let scale = ScaleMap::new(0, "minor");
        let steps = Grid::default().steps_in(3840);
        let crowd = [Placed { start: 0, end: 100, pitch: 60.0, velocity: 1 }, Placed { start: 100, end: 900, pitch: 62.0, velocity: 1 }];
        let s = snap_notes(&crowd, &Snapping { steps, grid: true, scale: &scale, in_scale: true, keep_all: true }, 3840);
        assert_eq!(s.iter().map(|n| n.0).collect::<Vec<_>>(), vec![key(60, 0, 240), key(62, 240, 720)]);
    }

    #[test]
    fn hits_snap_to_the_grid_or_keep_their_time() {
        use drums::Class::{ClosedHat, Kick};
        let steps = Grid::default().steps_in(3840);
        let hits = [(5, Kick, 100), (230, ClosedHat, 80), (250, ClosedHat, 90), (3900, Kick, 100)];
        assert_eq!(snap_hits(&hits, steps, true, 3840), vec![(0, 0, 240, 100), (7, 240, 240, 90)], "one per cell, the loudest; past the end gone");
        assert_eq!(snap_hits(&hits, steps, false, 3840).iter().map(|h| h.1).collect::<Vec<_>>(), vec![5, 230, 250]);
    }

    /// Notes to shapes and back through the canvas' own rendering.
    #[test]
    fn shapes_render_back_into_the_notes() {
        let scale = ScaleMap::new(0, "minor");
        let steps = Grid::default().steps_in(3840);
        let total = 2 * 3840;
        // A phrase, a rest, the same pitch twice in a row, a long note, a single short one.
        let notes = vec![
            key(60, 0, 480),
            key(63, 480, 240),
            key(67, 720, 720),
            key(65, 1920, 240),
            key(65, 2160, 480),
            key(70, 2640, 1440),
            key(48, 4800, 240),
        ];
        let shapes = shapes_of(&notes, &scale, S16 / 2, 0);
        assert_eq!(shapes.len(), 4, "a phrase, then a new shape at the rest, the repeat, the last rest");
        let back = by_start(render(&shapes, &scale, steps, total));
        assert_eq!(back, notes, "on the grid and in the scale it is exact");
        // A note out of the scale sits between the lines and plays the nearer scale note (a
        // half goes up: E between Eb and F plays F).
        let shapes = shapes_of(&[key(64, 0, 480), key(66, 480, 480)], &scale, S16 / 2, 0);
        assert!((shapes[0].anchors[0].at.d - 9.5).abs() < 1e-9, "half way from Eb4 (degree 9) to F4");
        let back: Vec<u8> = by_start(render(&shapes, &scale, steps, total)).iter().map(|k| k.pitch).collect();
        assert_eq!(back, vec![65, 67]);
    }

    /// Audio to notes to a shape to the canvas' notes: a sung-like line (a saw with a quiet
    /// passage, a rest, a repeated note and a note out of the scale) at 120 bpm.
    #[test]
    fn audio_round_trips_through_a_shape() {
        let rate = 48_000;
        let scale = ScaleMap::new(0, "minor");
        let steps = Grid::default().steps_in(3840);
        let total = 2 * 3840;
        // (start s, length s, midi, amp): 1 s is 1920 ticks, a 16th is 0.125 s.
        let tune = [
            (0.0, 0.25, 60.0, 0.5),
            (0.25, 0.25, 63.0, 0.5),
            (0.5, 0.5, 67.0, 0.3),
            // The same pitch again after a 40 ms break (a consonant).
            (1.25, 0.21, 65.0, 0.5),
            (1.5, 0.375, 65.0, 0.6),
            // E sung a little flat: out of C minor, nearer Eb.
            (2.0, 0.5, 63.8, 0.5),
            (2.5, 1.0, 70.0, 0.5),
        ];
        let x = melody::tests::synth(&tune, 4.0, rate, true);
        let found = melody::melody(&x, rate);
        let place = Place { at: vec![0], frames: x.len() as f64, ticks_per_frame: 1920.0 / f64::from(rate), total, semitones: 0.0 };
        let placed = place_notes(&found, &place);
        assert_eq!(placed.len(), tune.len(), "{found:?}");
        let join = steps.nominal() / 2;
        // Snapped to grid and scale: the canvas plays exactly the snapped notes.
        let snapped: Vec<NoteKey> = snap_notes(&placed, &Snapping { steps, grid: true, scale: &scale, in_scale: true, keep_all: false }, total)
            .into_iter()
            .map(|n| n.0)
            .collect();
        let want: Vec<NoteKey> = tune
            .iter()
            .map(|t| key(if t.2 == 63.8 { 63 } else { t.2 as u8 }, (t.0 * 1920.0) as i64, ((t.1 * 8.0).round() / 8.0 * 1920.0) as i64))
            .collect();
        assert_eq!(snapped, want, "the detected notes, snapped");
        assert_eq!(by_start(render(&shapes_of(&snapped, &scale, join, 0), &scale, steps, total)), snapped, "and the shape plays them");
        // Free: the shape's anchors are where the notes were found, and the canvas plays each
        // note within a grid step of them, the out-of-scale one on the scale note above.
        let free: Vec<NoteKey> = snap_notes(&placed, &Snapping { steps, grid: false, scale: &scale, in_scale: false, keep_all: false }, total)
            .into_iter()
            .map(|n| n.0)
            .collect();
        let shapes = shapes_of(&free, &scale, join, 0);
        assert!((shapes[0].anchors[0].at.t * 960.0 - free[0].start as f64).abs() < 1.0, "unsnapped anchors");
        let back = by_start(render(&shapes, &scale, steps, total));
        assert_eq!(back.len(), free.len(), "{back:?} for {free:?}");
        for (b, n) in back.iter().zip(&free) {
            let p = if n.pitch == 64 { 65 } else { n.pitch };
            assert_eq!(b.pitch, p);
            assert!((b.start - n.start).abs() <= S16 && (b.start + b.length - n.start - n.length).abs() <= S16, "{b:?} for {n:?}");
        }
    }

    #[test]
    fn free_timing_renders_within_a_grid_step() {
        let scale = ScaleMap::new(0, "minor");
        let steps = Grid::default().steps_in(3840);
        let notes = vec![key(60, 30, 500), key(62, 530, 400), key(63, 1100, 700), key(60, 1800, 300)];
        let shapes = shapes_of(&notes, &scale, S16 / 2, 0);
        let back = by_start(render(&shapes, &scale, steps, 3840));
        assert_eq!(back.len(), notes.len(), "{back:?}");
        for (b, n) in back.iter().zip(&notes) {
            assert_eq!(b.pitch, n.pitch);
            assert!((b.start - n.start).abs() <= S16 && (b.start + b.length - n.start - n.length).abs() <= S16, "{b:?} for {n:?}");
        }
    }
}
