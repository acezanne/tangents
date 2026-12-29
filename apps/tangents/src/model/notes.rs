//! Piano-roll geometry and the pure parts of note editing: hit testing, marquee, snapped move and
//! resize deltas, keyboard nudges, and re-finding the selection after an edit.
//!
//! The engine addresses notes by their index in a sorted list, which changes with every edit, so
//! tangents identifies a note by what it is: pitch, start and length ([`NoteKey`]). The selection
//! is a list of keys; after any change (an edit, undo, redo) it keeps only the keys still present.

use crate::model::grid::Steps;
use crate::model::viewport::Viewport;
use iced::{Point, Rectangle};

/// Lowest and highest pitch the piano roll shows: every MIDI note (a contraption's knocks use the
/// lowest and the highest, see `soundcraft_dsp::plugins::contraption::note_at`).
pub const PITCH_MIN: u8 = 0;
pub const PITCH_MAX: u8 = 127;
/// Height of the bar-number ruler at the top of the piano roll.
pub const RULER_H: f32 = 22.0;
/// The grab zone at a note's right end that resizes it.
pub const END_HANDLE_PX: f32 = 6.0;
/// Pointer travel before a press becomes a drag.
pub const DRAG_THRESHOLD: f32 = 3.0;

/// A note as tangents identifies it. Times in ticks from the clip start.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct NoteKey {
    pub pitch: u8,
    pub start: i64,
    pub length: i64,
}

impl NoteKey {
    pub fn end(&self) -> i64 {
        self.start.saturating_add(self.length)
    }
}

/// Where the piano roll is looking.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RollView {
    pub vp: Viewport,
    pub scroll_y: f32,
    pub row_h: f32,
    /// Where the rows begin: under the ruler ([`RULER_H`]) in the editor, at the top (0) in a
    /// piano roll instrument's lane.
    pub top: f32,
}

pub fn rows() -> f32 {
    f32::from(PITCH_MAX - PITCH_MIN + 1)
}

impl RollView {
    pub fn y_of(&self, pitch: u8) -> f32 {
        self.top + f32::from(PITCH_MAX.saturating_sub(pitch)) * self.row_h - self.scroll_y
    }

    /// The pitch row under `y`; may lie outside the shown range.
    pub fn pitch_at(&self, y: f32) -> i32 {
        i32::from(PITCH_MAX) - ((y - self.top + self.scroll_y) / self.row_h).floor() as i32
    }

    /// The largest vertical scroll for an editor `view_h` tall.
    pub fn max_scroll_y(&self, view_h: f32) -> f32 {
        (rows() * self.row_h - (view_h - self.top).max(0.0)).max(0.0)
    }

    /// The vertical scroll that centres pitches `lo..=hi`.
    pub fn centred_on(&self, lo: u8, hi: u8, view_h: f32) -> f32 {
        let centre = (f32::from(lo) + f32::from(hi)) / 2.0;
        let vis = (view_h - self.top).max(0.0);
        let y = (f32::from(PITCH_MAX) - centre) * self.row_h + self.row_h / 2.0 - vis / 2.0;
        y.clamp(0.0, self.max_scroll_y(view_h))
    }

    pub fn note_rect(&self, n: &NoteKey) -> Rectangle {
        Rectangle { x: self.vp.x_of(n.start), y: self.y_of(n.pitch), width: self.vp.width_of(n.length), height: self.row_h }
    }
}

/// The pitches a fresh view centres on: the notes' range, else C2..C5.
pub fn initial_range(notes: &[NoteKey]) -> (u8, u8) {
    let lo = notes.iter().map(|n| n.pitch).min();
    let hi = notes.iter().map(|n| n.pitch).max();
    match (lo, hi) {
        (Some(lo), Some(hi)) => (lo, hi),
        _ => (36, 72),
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Zone {
    Body,
    /// The right end: resizes.
    End,
}

/// The topmost note under `p` and whether the pointer is on its resize end.
pub fn hit_test(notes: &[NoteKey], p: Point, v: &RollView) -> Option<(NoteKey, Zone)> {
    let pitch = v.pitch_at(p.y);
    notes.iter().rev().filter(|n| i32::from(n.pitch) == pitch).find_map(|n| {
        let r = v.note_rect(n);
        let right = r.x + r.width;
        // The end can be grabbed a couple of pixels past the edge.
        if p.x < r.x || p.x > right + 2.0 {
            return None;
        }
        let handle = END_HANDLE_PX.min(r.width * 0.4);
        Some((*n, if p.x >= right - handle { Zone::End } else { Zone::Body }))
    })
}

/// The rectangle between two corners.
pub fn rect_from(a: Point, b: Point) -> Rectangle {
    Rectangle { x: a.x.min(b.x), y: a.y.min(b.y), width: (a.x - b.x).abs(), height: (a.y - b.y).abs() }
}

fn intersects(a: &Rectangle, b: &Rectangle) -> bool {
    a.x < b.x + b.width && b.x < a.x + a.width && a.y < b.y + b.height && b.y < a.y + a.height
}

/// The notes a marquee touches.
pub fn notes_in(notes: &[NoteKey], rect: &Rectangle, v: &RollView) -> Vec<NoteKey> {
    notes.iter().copied().filter(|n| intersects(&v.note_rect(n), rect)).collect()
}

/// The snapped move of `origs` dragged by `grabbed`: its start snaps to the grid (keeping where it
/// was grabbed), then the move is held so every note stays inside `0..total` and the pitch range.
pub fn move_delta(origs: &[NoteKey], grabbed: &NoteKey, raw_ticks: f64, raw_pitch: i32, steps: Steps, total: i64) -> (i64, i32) {
    let target = steps.snap(grabbed.start + raw_ticks.round() as i64);
    let mut dt = target - grabbed.start;
    let min_start = origs.iter().map(|n| n.start).min().unwrap_or(0);
    let max_end = origs.iter().map(NoteKey::end).max().unwrap_or(0);
    dt = dt.clamp(-min_start, (total - max_end).max(-min_start));
    let lo = origs.iter().map(|n| i32::from(n.pitch)).min().unwrap_or(0);
    let hi = origs.iter().map(|n| i32::from(n.pitch)).max().unwrap_or(0);
    let dp = raw_pitch.clamp(i32::from(PITCH_MIN) - lo, (i32::from(PITCH_MAX) - hi).max(i32::from(PITCH_MIN) - lo));
    (dt, dp)
}

/// The snapped resize of `origs` (the same for each) by the end of `grabbed`. Each note keeps at
/// least one step (or its own length if shorter) and ends by `total`.
pub fn resize_delta(origs: &[NoteKey], grabbed: &NoteKey, raw_ticks: f64, steps: Steps, total: i64) -> i64 {
    let end = grabbed.end();
    let d = steps.snap(end + raw_ticks.round() as i64) - end;
    let step = steps.nominal();
    let lo = origs.iter().map(|n| n.length.min(step) - n.length).max().unwrap_or(0);
    let hi = origs.iter().map(|n| total - n.end()).min().unwrap_or(0);
    d.clamp(lo, hi.max(lo))
}

/// Moves notes by a delta.
pub fn shifted(notes: &[NoteKey], dt: i64, dp: i32) -> Vec<NoteKey> {
    notes.iter().map(|n| NoteKey { start: n.start + dt, pitch: (i32::from(n.pitch) + dp).clamp(0, 127) as u8, ..*n }).collect()
}

/// Lengthens (or shortens) notes by `d`.
pub fn resized(notes: &[NoteKey], d: i64) -> Vec<NoteKey> {
    notes.iter().map(|n| NoteKey { length: (n.length + d).max(1), ..*n }).collect()
}

/// A keyboard nudge, or `None` when a note would leave `0..total` or the pitch range.
pub fn nudge(notes: &[NoteKey], dt: i64, dp: i32, total: i64) -> Option<Vec<NoteKey>> {
    let ok = notes.iter().all(|n| {
        let p = i32::from(n.pitch) + dp;
        n.start + dt >= 0 && n.end() + dt <= total && (i32::from(PITCH_MIN)..=i32::from(PITCH_MAX)).contains(&p)
    });
    ok.then(|| shifted(notes, dt, dp))
}

/// The selection still present in `notes` (each key as many times as it is there).
pub fn resolve(selection: &[NoteKey], notes: &[NoteKey]) -> Vec<NoteKey> {
    let mut pool: Vec<NoteKey> = notes.to_vec();
    let mut out = Vec::with_capacity(selection.len());
    for k in selection {
        if let Some(i) = pool.iter().position(|n| n == k) {
            out.push(pool.swap_remove(i));
        }
    }
    out
}

/// Whether a note of `pitch` starts at `start`.
pub fn has_note_at(notes: &[NoteKey], pitch: u8, start: i64) -> bool {
    notes.iter().any(|n| n.pitch == pitch && n.start == start)
}

#[cfg(test)]
mod tests {
    use super::{NoteKey, PITCH_MAX, RollView, Zone, hit_test, move_delta, notes_in, nudge, rect_from, resize_delta, resolve};
    use crate::model::viewport::Viewport;
    use iced::Point;

    const Q: i64 = 960;
    const S: i64 = 240;

    fn n(pitch: u8, start: i64, length: i64) -> NoteKey {
        NoteKey { pitch, start, length }
    }

    fn view() -> RollView {
        RollView { vp: Viewport { px_per_beat: 160.0, scroll_x: 0.0 }, scroll_y: 1000.0, row_h: 18.0, top: super::RULER_H }
    }

    #[test]
    fn pitch_rows_map_both_ways() {
        let v = view();
        for p in [12u8, 60, 61, PITCH_MAX] {
            assert_eq!(v.pitch_at(v.y_of(p) + 1.0), i32::from(p));
        }
        assert!(v.y_of(61) < v.y_of(60), "higher pitches are higher up");
    }

    #[test]
    fn hit_testing_finds_body_and_end() {
        let v = view();
        let notes = [n(60, 0, Q), n(62, Q, S)];
        let r = v.note_rect(&notes[0]);
        let mid = Point::new(r.x + r.width / 2.0, r.y + 4.0);
        assert_eq!(hit_test(&notes, mid, &v), Some((notes[0], Zone::Body)));
        let end = Point::new(r.x + r.width - 1.0, r.y + 4.0);
        assert_eq!(hit_test(&notes, end, &v), Some((notes[0], Zone::End)));
        assert_eq!(hit_test(&notes, Point::new(r.x + r.width + 20.0, r.y + 4.0), &v), None);
        assert_eq!(hit_test(&notes, Point::new(mid.x, mid.y - 18.0), &v), None, "the row above is empty");
    }

    #[test]
    fn marquee_picks_what_it_touches() {
        let v = view();
        let notes = [n(60, 0, S), n(64, Q * 2, S), n(48, 0, S)];
        let a = v.note_rect(&notes[0]);
        let b = v.note_rect(&notes[1]);
        let rect = rect_from(Point::new(a.x + 2.0, b.y + 2.0), Point::new(b.x + 2.0, a.y + 2.0));
        let hit = notes_in(&notes, &rect, &v);
        assert!(hit.contains(&notes[0]) && hit.contains(&notes[1]) && !hit.contains(&notes[2]));
    }

    #[test]
    fn moves_snap_and_stay_inside() {
        let origs = [n(60, S, S), n(72, Q, S)];
        let (dt, dp) = move_delta(&origs, &origs[0], 130.0, 2, crate::model::grid::Steps::per_cycle(16), Q * 4);
        assert_eq!((dt, dp), (S, 2), "snaps to the grid");
        let (dt, _) = move_delta(&origs, &origs[0], -10_000.0, 0, crate::model::grid::Steps::per_cycle(16), Q * 4);
        assert_eq!(dt, -S, "the earliest note stops at 0");
        let (dt, _) = move_delta(&origs, &origs[0], 1e6, 0, crate::model::grid::Steps::per_cycle(16), Q * 4);
        assert_eq!(origs[1].end() + dt, Q * 4, "the latest stops at the end");
        let (_, dp) = move_delta(&origs, &origs[0], 0.0, 100, crate::model::grid::Steps::per_cycle(16), Q * 4);
        assert_eq!(i32::from(origs[1].pitch) + dp, i32::from(PITCH_MAX));
    }

    #[test]
    fn resizes_keep_a_step_and_the_end() {
        let origs = [n(60, 0, Q)];
        assert_eq!(resize_delta(&origs, &origs[0], 250.0, crate::model::grid::Steps::per_cycle(16), Q * 4), S);
        assert_eq!(resize_delta(&origs, &origs[0], -1e6, crate::model::grid::Steps::per_cycle(16), Q * 4), S - Q, "one step is left");
        assert_eq!(resize_delta(&origs, &origs[0], 1e6, crate::model::grid::Steps::per_cycle(16), Q * 4), Q * 3);
    }

    #[test]
    fn nudges_refuse_to_leave_the_arrangement() {
        let notes = [n(60, 0, S)];
        assert!(nudge(&notes, -S, 0, Q * 4).is_none());
        assert_eq!(nudge(&notes, S, 12, Q * 4), Some(vec![n(72, S, S)]));
        assert!(nudge(&[n(PITCH_MAX, 0, S)], 0, 1, Q * 4).is_none());
    }

    #[test]
    fn selection_survives_only_where_the_notes_still_are() {
        let notes = [n(60, 0, S), n(60, 0, S), n(62, S, S)];
        let sel = [n(60, 0, S), n(60, 0, S), n(60, 0, S), n(70, 0, S)];
        assert_eq!(resolve(&sel, &notes), vec![n(60, 0, S), n(60, 0, S)], "each key as often as it is there");
        assert!(resolve(&[n(62, S, S)], &[]).is_empty());
    }
}
