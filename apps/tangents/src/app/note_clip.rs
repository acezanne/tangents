//! Copy, cut and paste of notes and hits (cmd c, cmd x, cmd v), across the piano roll, piano
//! roll instruments' lanes, drum tracks and the canvas, and the conversions between them that a
//! paste (or a drop, see `carry`) makes.
//!
//! **Copy** takes the selection of the editor that has the keyboard: a piano roll's notes (with
//! their velocities), a drum track's hits (with velocities and sound variations), or the
//! canvas' selected shapes as the notes they render to. Each keeps its place from the bar line
//! of the first bar it touches, so a selection over several bars keeps its layout. The
//! clipboard is the app's own, kept across projects for the run.
//!
//! **Paste** puts it in the bar the playhead is in (a click on the ruler, or on a piano roll's
//! empty grid while stopped, puts the playhead there first), each note at the same place in
//! its bar as it was in its own; a selection of several bars goes on into the following bars,
//! and what would start past the arrangement's end is dropped (a note running over the end is
//! cut there). It goes into the editor with the keyboard: the same kind as it is, another kind
//! converted:
//! - notes to a drum track: a pitch on the General MIDI drum map (35 to 82) takes that sound's
//!   row, as a MIDI file's import does; a pitch off the map folds onto the rows in their order
//!   (the lowest such pitch on bd, the next on sd...). Lengths are dropped (a hit is one grid
//!   step), velocities kept. Loss of accuracy is a feature.
//! - hits to notes: each row its General MIDI note (bd 36, sd 38...), one grid step long,
//!   velocities kept, sound variations dropped.
//! - hits to another drum track keep their variation where its kit has that many, else play
//!   the first.
//! - into the canvas: as drawn notes of the instrument the inspector shows (it becomes the
//!   active one), else of the active one; no shapes are made from notes. Shapes copied on the
//!   canvas go back onto it as the shapes they are (see `shape_clip`), not as their notes.
//!
//! Manual timing offsets (see `timing`) go with what is copied (a canvas shape's with the notes
//! it renders) and come back with a paste of the same kind (notes into notes, hits onto the
//! same rows); a conversion drops them.
//!
//! The pasted notes or hits become the selection. One undo step. A note or hit that is already
//! there exactly (pitch or row, start, and a note's length) is not pasted again.

use super::Tangents;
use crate::model::drums::ROWS;
use crate::model::notes::{self, NoteKey};
use crate::state::{Editor, Focus};
use soundcraft_engine::model::TrackId;
use std::time::Instant;

/// What a piece of the clipboard is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Note { pitch: u8, length: i64 },
    Hit { row: usize, length: i64, var: u8 },
}

/// A note or hit of the clipboard: where it starts after its first bar's line, its velocity.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Piece {
    pub at: i64,
    pub velocity: u8,
    pub kind: Kind,
    /// Its manual timing offset, in microseconds (whole, so the clipboard compares exactly).
    pub nudge_us: Option<i32>,
}

/// The clipboard: its pieces, the drum track the hits came from (their variations are its).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct NoteClip {
    pub pieces: Vec<Piece>,
    pub from_drums: Option<TrackId>,
}

/// The General MIDI note of each drum row (bd 36, sd 38...): see `midi_file::drum_row`.
pub const ROW_NOTES: [u8; 14] = [36, 38, 37, 39, 41, 47, 50, 42, 46, 51, 49, 54, 70, 56];
/// The pitches the General MIDI drum map names a sound for (the rest fold onto the rows).
pub const GM_DRUMS: std::ops::RangeInclusive<u8> = 35..=82;

/// A drum row's note in a piano roll.
pub fn pitch_of_row(row: usize) -> u8 {
    ROW_NOTES.get(row).copied().unwrap_or(36)
}

/// The rows `pitches` land on in a drum track (see the module notes): the drum map's where it
/// names one, the others folded onto the rows in order, lowest first.
pub fn rows_of_pitches(pitches: &[u8]) -> Vec<usize> {
    let mut off: Vec<u8> = pitches.iter().copied().filter(|p| !GM_DRUMS.contains(p)).collect();
    off.sort_unstable();
    off.dedup();
    pitches
        .iter()
        .map(|p| if GM_DRUMS.contains(p) { crate::midi_file::drum_row(*p) } else { off.iter().position(|x| x == p).unwrap_or(0) % ROWS.len() })
        .collect()
}

/// `(start, velocity, kind)`s as a clipboard: each from the bar line before the earliest.
pub fn clip_of(items: &[(i64, u8, Kind)], bar: i64, from_drums: Option<TrackId>) -> NoteClip {
    let first = items.iter().map(|i| i.0).min().unwrap_or(0);
    let base = first.div_euclid(bar.max(1)) * bar.max(1);
    let mut pieces: Vec<Piece> = items.iter().map(|&(s, v, kind)| Piece { at: s - base, velocity: v, kind, nudge_us: None }).collect();
    pieces.sort_by_key(|p| p.at);
    NoteClip { pieces, from_drums }
}

/// `clip` (made by [`clip_of`] from items starting at `first` at the earliest) with the manual
/// offsets `nudge(start, kind)` (ms) of its pieces.
pub fn with_nudges(mut clip: NoteClip, first: i64, bar: i64, nudge: impl Fn(i64, Kind) -> Option<f64>) -> NoteClip {
    let base = first.div_euclid(bar.max(1)) * bar.max(1);
    for p in &mut clip.pieces {
        p.nudge_us = nudge(base + p.at, p.kind).map(|ms| (ms * 1000.0).round() as i32);
    }
    clip
}

/// The bar line at or before tick `t`.
pub fn bar_line(t: i64, bar: i64) -> i64 {
    t.max(0).div_euclid(bar.max(1)) * bar.max(1)
}

/// The notes `clip` puts in a piano roll from `base`, inside `total` ticks; hits are one step
/// (`step_at(start)` long). Notes in `there` (and repeats within the clip) are left out.
pub fn as_notes(clip: &NoteClip, base: i64, total: i64, step_at: impl Fn(i64) -> i64, there: &[NoteKey]) -> Vec<(NoteKey, u8)> {
    let mut out: Vec<(NoteKey, u8)> = Vec::new();
    for p in &clip.pieces {
        let start = base + p.at;
        if start < 0 || start >= total {
            continue;
        }
        let (pitch, length) = match p.kind {
            Kind::Note { pitch, length } => (pitch, length),
            Kind::Hit { row, .. } => (pitch_of_row(row), step_at(start)),
        };
        let k = NoteKey { pitch, start, length: length.min(total - start).max(1) };
        if there.contains(&k) || out.iter().any(|o| o.0 == k) {
            continue;
        }
        out.push((k, p.velocity));
    }
    out
}

/// The hits `clip` puts on a drum grid from `base`, inside `total` ticks: notes by
/// [`rows_of_pitches`], one step long. `var(row, v)`: the variation a hit keeps. Hits at a
/// place in `there` (and repeats) are left out.
pub fn as_hits(
    clip: &NoteClip,
    base: i64,
    total: i64,
    step_at: impl Fn(i64) -> i64,
    var: impl Fn(usize, u8) -> u8,
    there: &[(usize, i64)],
) -> Vec<crate::studio::FullHit> {
    let pitches: Vec<u8> = clip.pieces.iter().filter_map(|p| if let Kind::Note { pitch, .. } = p.kind { Some(pitch) } else { None }).collect();
    let rows = rows_of_pitches(&pitches);
    let mut notes_seen = 0;
    let mut out: Vec<crate::studio::FullHit> = Vec::new();
    for p in &clip.pieces {
        let (row, length, v) = match p.kind {
            Kind::Note { .. } => {
                let r = rows[notes_seen];
                notes_seen += 1;
                (r, None, 0)
            }
            Kind::Hit { row, length, var: v } => (row, Some(length), var(row, v)),
        };
        let start = base + p.at;
        if start < 0 || start >= total {
            continue;
        }
        if there.contains(&(row, start)) || out.iter().any(|o| (o.0, o.1) == (row, start)) {
            continue;
        }
        let length = length.unwrap_or_else(|| step_at(start)).min(total - start).max(1);
        out.push((row, start, length, p.velocity, v));
    }
    out
}

/// Where a paste or a drop goes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PasteInto {
    /// The edited drum track.
    Drums(TrackId),
    /// The edited instrument's notes (a piano roll instrument's, or a canvas instrument's).
    Notes,
}

impl Tangents {
    /// The editor with the keyboard, as a paste's target (none: the automation lane).
    fn paste_target(&self) -> Option<PasteInto> {
        match self.view.focus {
            Focus::Drums => Some(PasteInto::Drums(self.studio.drums)),
            Focus::Notes | Focus::Roll => Some(PasteInto::Notes),
            Focus::Lane | Focus::Autos => None,
        }
    }

    /// The selection of the editor with the keyboard, as a clipboard (none: nothing selected).
    pub(super) fn selection_clip(&self) -> Option<NoteClip> {
        let bar = self.studio.ticks_per_bar();
        let (items, from): (Vec<(i64, u8, Kind)>, Option<TrackId>) = match self.view.focus {
            Focus::Lane | Focus::Autos => return None,
            Focus::Drums => {
                let t = self.studio.drums;
                let full = self.studio.drum_hits_full(t);
                let items = self
                    .view
                    .drum_sel
                    .iter()
                    .filter_map(|h| full.iter().find(|f| (f.0, f.1) == *h))
                    .map(|f| (f.1, f.3, Kind::Hit { row: f.0, length: f.2, var: f.4 }))
                    .collect();
                (items, Some(t))
            }
            Focus::Notes if self.view.editor == Editor::Canvas => {
                let mine: Vec<_> = self.view.shape_sel.iter().filter_map(|i| self.canvas.shapes.get(*i).cloned()).collect();
                let (grid, tracks) = (self.projects.grid(), &self.projects.meta.tracks);
                let notes = super::canvas::render_for(&self.studio, &mine, grid, tracks);
                let items: Vec<(i64, u8, Kind)> =
                    notes.iter().map(|r| (r.key.start, crate::studio::VELOCITY, Kind::Note { pitch: r.key.pitch, length: r.key.length })).collect();
                // A nudged shape's offset is its notes'.
                let mut offsets: Vec<(NoteKey, f64)> = Vec::new();
                for s in mine.iter().filter(|s| s.nudge_ms.is_some()) {
                    let ms = f64::from(s.nudge_ms.unwrap_or(0.0));
                    offsets.extend(super::canvas::render_for(&self.studio, std::slice::from_ref(s), grid, tracks).into_iter().map(|r| (r.key, ms)));
                }
                let first = items.iter().map(|i| i.0).min().unwrap_or(0);
                let clip = clip_of(&items, bar, None);
                return (!items.is_empty()).then(|| {
                    with_nudges(clip, first, bar, |start, kind| match kind {
                        Kind::Note { pitch, length } => offsets.iter().find(|o| o.0 == NoteKey { pitch, start, length }).map(|o| o.1),
                        Kind::Hit { .. } => None,
                    })
                });
            }
            Focus::Notes | Focus::Roll => {
                let sel = notes::resolve(&self.view.selection, &self.notes);
                let vel = self.studio.shown_hand_notes_of(self.studio.synth_clip);
                let items = sel
                    .iter()
                    .map(|n| {
                        let v = vel.iter().find(|x| x.0 == *n).map_or(crate::studio::VELOCITY, |x| x.1);
                        (n.start, v, Kind::Note { pitch: n.pitch, length: n.length })
                    })
                    .collect();
                (items, None)
            }
        };
        let first = items.iter().map(|i| i.0).min().unwrap_or(0);
        let clip = clip_of(&items, bar, from);
        let synth = self.studio.synth_clip;
        let nudge = |start: i64, kind: Kind| match (kind, from) {
            (Kind::Hit { row, .. }, Some(t)) => self.studio.hit_nudge(t, (row, start)),
            (Kind::Note { pitch, length }, None) => self.studio.note_nudge(synth, &NoteKey { pitch, start, length }),
            _ => None,
        };
        (!items.is_empty()).then(|| with_nudges(clip, first, bar, nudge))
    }

    /// Cmd c: the selection to the clipboard.
    pub(super) fn copy_notes(&mut self) -> bool {
        // The canvas' shapes go as shapes too (see `shape_clip`).
        if self.copy_shapes() {
            self.link_note_copy(true);
            self.autos_copied();
            return true;
        }
        let Some(clip) = self.selection_clip() else { return false };
        let n = clip.pieces.len();
        let what = if clip.from_drums.is_some() { "hit" } else { "note" };
        self.status = Some((format!("copied {n} {what}{}", if n == 1 { "" } else { "s" }), Instant::now()));
        self.note_clip = Some(clip);
        self.shape_clip = None;
        self.link_note_copy(false);
        self.autos_copied();
        true
    }

    /// Cmd x: copied, then deleted.
    pub(super) fn cut_notes(&mut self) {
        if self.copy_notes() {
            // Shapes were copied whole: they go whole (not just a selected anchor of one).
            if self.shape_clip.is_some() {
                self.view.anchor_sel = None;
            }
            let _ = self.dispatch(super::Message::DeleteSelection);
        }
    }

    /// Cmd v: the clipboard into the bar the playhead is in (see the module notes).
    pub(super) fn paste_notes(&mut self) {
        // Shapes copied on the canvas go back onto it as shapes (see `shape_clip`).
        if self.paste_shapes() {
            return;
        }
        let (Some(clip), Some(into)) = (self.note_clip.clone(), self.paste_target()) else { return };
        let at = self.studio.ticks_at(self.player.position());
        let base = bar_line(at, self.studio.ticks_per_bar());
        if self.put_clip(&clip, into, base, "paste") > 0 {
            self.autos_pasted(if let PasteInto::Drums(t) = into { t } else { self.studio.synth }, base);
            self.link_note_paste(into, base);
        }
    }

    /// Puts `clip` from tick `base` into `into` (converted), selected. One undo step named
    /// `label`. Returns how many went in.
    pub(super) fn put_clip(&mut self, clip: &NoteClip, into: PasteInto, base: i64, label: &str) -> usize {
        self.put_clip_in(clip, into, base, label, None)
    }

    /// [`Self::put_clip`] in gesture `key` (none: an undo step of its own).
    pub(super) fn put_clip_in(&mut self, clip: &NoteClip, into: PasteInto, base: i64, label: &str, key: Option<&str>) -> usize {
        let total = self.studio.total_ticks();
        let bar = self.studio.ticks_per_bar();
        let (n, skipped) = match into {
            PasteInto::Drums(t) => {
                let steps = self.grid_of(t).steps_in(bar);
                let same = clip.from_drums == Some(t);
                let hits = as_hits(
                    clip,
                    base,
                    total,
                    |s| steps.len(steps.index(s)),
                    |row, v| if same || usize::from(v) < self.variation_count(t, row) { v } else { 0 },
                    &self.studio.drum_hits_of(t),
                );
                let n = hits.len();
                // Offsets come back onto the same rows.
                let nudges: Vec<((usize, i64), f64)> = clip
                    .pieces
                    .iter()
                    .filter_map(|p| match (p.kind, p.nudge_us) {
                        (Kind::Hit { row, .. }, Some(us)) => Some(((row, base + p.at), f64::from(us) / 1000.0)),
                        _ => None,
                    })
                    .filter(|(h, _)| hits.iter().any(|x| (x.0, x.1) == *h))
                    .collect();
                if n > 0 {
                    let put = |s: &mut crate::studio::Studio, k: &str| -> crate::studio::Res<()> {
                        s.add_drum_hits(k, t, &hits)?;
                        nudges.iter().try_for_each(|(h, ms)| s.set_hit_nudges(k, t, &[*h], Some(*ms)))
                    };
                    let r = match key {
                        Some(k) => put(&mut self.studio, k),
                        None => self.studio.action(label, put),
                    };
                    if r.is_ok() {
                        self.view.drum_sel = hits.iter().map(|h| (h.0, h.1)).collect();
                        self.view.focus = Focus::Drums;
                    }
                    self.report(r);
                }
                (n, clip.pieces.len() - n)
            }
            PasteInto::Notes => {
                // On the canvas: the inspected instrument's, if it is a canvas instrument.
                if self.view.editor == Editor::Canvas
                    && let crate::model::mix::Channel::Inst(i) = self.view.tab
                    && i != self.studio.active
                    && i < self.studio.instruments().len()
                {
                    self.set_active(i);
                }
                let steps = self.steps();
                let there = self.studio.notes();
                let add = as_notes(clip, base, total, |s| steps.len(steps.index(s)), &there);
                let n = add.len();
                let nudges: Vec<(NoteKey, f64)> = clip
                    .pieces
                    .iter()
                    .filter_map(|p| match (p.kind, p.nudge_us) {
                        (Kind::Note { pitch, .. }, Some(us)) => {
                            add.iter().find(|a| a.0.pitch == pitch && a.0.start == base + p.at).map(|a| (a.0, f64::from(us) / 1000.0))
                        }
                        _ => None,
                    })
                    .collect();
                let synth = self.studio.synth_clip;
                if n > 0 {
                    let put = |s: &mut crate::studio::Studio, k: &str| -> crate::studio::Res<()> {
                        s.add_notes_with(k, &add)?;
                        nudges.iter().try_for_each(|(a, ms)| s.set_note_nudges(k, synth, &[*a], Some(*ms)))
                    };
                    let r = match key {
                        Some(k) => put(&mut self.studio, k),
                        None => self.studio.action(label, put),
                    };
                    if r.is_ok() {
                        self.notes = self.studio.notes();
                        self.view.selection = add.iter().map(|a| a.0).collect();
                    }
                    self.report(r);
                }
                (n, clip.pieces.len() - n)
            }
        };
        let bar_no = base / bar.max(1) + 1;
        let word = if matches!(into, PasteInto::Drums(_)) { "hit" } else { "note" };
        let done = if label == "paste" { "pasted" } else { "dropped" };
        let mut say = format!("{done} {n} {word}{} at bar {bar_no}", if n == 1 { "" } else { "s" });
        if skipped > 0 {
            say.push_str(&format!(" ({skipped} already there or past the end)"));
        }
        self.status = Some((say, Instant::now()));
        n
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::Message;
    use crate::state::Focus;

    const S: i64 = 240;

    fn app() -> Tangents {
        crate::app::roll::tests_support::app()
    }

    #[test]
    fn pitches_take_the_drum_map_or_fold_in_order() {
        // On the map: kick, snare, closed hat; off it: the lowest on bd, the next on sd.
        assert_eq!(rows_of_pitches(&[36, 38, 42]), vec![0, 1, 7]);
        assert_eq!(rows_of_pitches(&[96, 90, 90, 20]), vec![2, 1, 1, 0]);
        // And back: each row's note lands on its row.
        let back = rows_of_pitches(&ROW_NOTES);
        assert_eq!(back, (0..ROWS.len()).collect::<Vec<_>>());
    }

    #[test]
    fn a_clip_keeps_places_in_its_bars_and_goes_on_into_the_next() {
        let bar = 16 * S;
        let c =
            clip_of(&[(bar + 2 * S, 90, Kind::Note { pitch: 60, length: S }), (2 * bar + 5 * S, 80, Kind::Note { pitch: 62, length: S })], bar, None);
        assert_eq!(c.pieces.iter().map(|p| p.at).collect::<Vec<_>>(), vec![2 * S, bar + 5 * S]);
        let n = as_notes(&c, 3 * bar, 4 * bar, |_| S, &[]);
        assert_eq!(n.iter().map(|x| x.0.start).collect::<Vec<_>>(), vec![3 * bar + 2 * S], "past the end: dropped");
        assert_eq!(n[0].1, 90);
        // Hits become one-step notes on their rows' notes; notes become hits on the map.
        let h = clip_of(&[(S, 70, Kind::Hit { row: 1, length: S, var: 2 })], bar, None);
        assert_eq!(as_notes(&h, 0, bar, |_| S / 2, &[]), vec![(NoteKey { pitch: 38, start: S, length: S / 2 }, 70)]);
        assert_eq!(
            as_hits(&c, 0, 4 * bar, |_| S / 2, |_, v| v, &[]),
            vec![(6, 2 * S, S / 2, 90, 0), (5, bar + 5 * S, S / 2, 80, 0)],
            "c4 on ht, d4 on mt (the map's toms)"
        );
    }

    fn paste_at_bar(a: &mut Tangents, bar: i64) {
        a.player.locate(a.studio.samples_at(bar * a.studio.ticks_per_bar() + S));
        let _ = a.update(Message::Paste);
    }

    #[test]
    fn copy_and_paste_in_the_roll_keeps_places_in_the_bar_once_and_undoes() {
        let mut a = app();
        let bar = a.studio.ticks_per_bar();
        a.studio.action("bars", |s, k| s.set_bars(k, 4)).unwrap();
        let total = a.studio.total_ticks();
        assert!(total >= 4 * bar, "{total}");
        let two = [(NoteKey { pitch: 60, start: 3 * S, length: S }, 90), (NoteKey { pitch: 64, start: 7 * S, length: 2 * S }, 50)];
        a.studio.action("n", |s, k| s.add_notes_with(k, &two)).unwrap();
        a.notes = a.studio.notes();
        a.view.focus = Focus::Notes;
        a.view.selection = a.notes.clone();
        let _ = a.update(Message::Copy);
        let before = a.studio.notes().len();
        paste_at_bar(&mut a, 2);
        let got: Vec<NoteKey> = a.studio.notes().into_iter().filter(|n| n.start >= 2 * bar).collect();
        assert_eq!(got, vec![NoteKey { pitch: 60, start: 2 * bar + 3 * S, length: S }, NoteKey { pitch: 64, start: 2 * bar + 7 * S, length: 2 * S }]);
        assert_eq!(a.view.selection, got, "the pasted notes are selected");
        let vel = a.studio.shown_hand_notes_of(a.studio.synth_clip);
        assert!(vel.iter().any(|v| v.0 == got[1] && v.1 == 50), "velocities kept");
        // Again in the same place: nothing doubles.
        paste_at_bar(&mut a, 2);
        assert_eq!(a.studio.notes().len(), before + 2);
        // One undo step takes the paste away.
        let _ = a.update(Message::Undo);
        assert_eq!(a.studio.notes().len(), before);
        // Cut: copied and gone.
        a.view.selection = a.studio.notes();
        a.notes = a.studio.notes();
        let _ = a.update(Message::Cut);
        assert!(a.studio.notes().is_empty() && a.note_clip.as_ref().is_some_and(|c| c.pieces.len() == 2));
    }

    #[test]
    fn notes_paste_into_drums_as_hits_and_hits_into_the_roll_as_notes() {
        let mut a = app();
        a.studio.action("bars", |s, k| s.set_bars(k, 2)).unwrap();
        let bar = a.studio.ticks_per_bar();
        let t = a.studio.drums;
        a.studio.action("n", |s, k| s.add_notes_with(k, &[(NoteKey { pitch: 38, start: 4 * S, length: 3 * S }, 77)])).unwrap();
        a.notes = a.studio.notes();
        a.view.focus = Focus::Notes;
        a.view.selection = a.notes.clone();
        let _ = a.update(Message::Copy);
        a.view.focus = Focus::Drums;
        paste_at_bar(&mut a, 1);
        let hits = a.studio.drum_hits_full(t);
        let steps = a.grid_of(t).steps_in(bar);
        let step = steps.len(steps.index(bar + 4 * S));
        assert!(hits.contains(&(1, bar + 4 * S, step, 77, 0)), "a snare a step long: {hits:?}");
        assert_eq!(a.view.drum_sel, vec![(1, bar + 4 * S)]);
        // And back: the kick row's hits as c1 notes.
        a.view.drum_sel = a.studio.drum_hits_of(t).into_iter().filter(|h| h.0 == 0).collect();
        let kicks = a.view.drum_sel.len();
        assert!(kicks > 0);
        let _ = a.update(Message::Copy);
        a.view.focus = Focus::Notes;
        let n = a.studio.notes().len();
        paste_at_bar(&mut a, 1);
        let added: Vec<NoteKey> = a.studio.notes().into_iter().filter(|x| x.pitch == 36).collect();
        assert_eq!(added.len(), kicks.min(a.studio.notes().len() - n));
        assert!(added.iter().all(|x| x.start >= bar && x.length == a.steps().len(a.steps().index(x.start))));
    }

    #[test]
    fn a_click_on_the_empty_grid_puts_the_playhead_and_so_the_paste_in_its_bar() {
        use crate::ui::piano_roll::RollInput;
        let mut a = app();
        a.studio.action("bars", |s, k| s.set_bars(k, 4)).unwrap();
        let bar = a.studio.ticks_per_bar();
        let _ = a.update(Message::SetTool(crate::state::Tool::Select));
        let x = a.view.vp.x_of(2 * bar + 5 * S);
        let at = iced::Point::new(x, 300.0);
        let _ = a.update(Message::Roll(RollInput::Press { at, shift: false }));
        let _ = a.update(Message::Roll(RollInput::Release { at }));
        let t = a.studio.ticks_at(a.player.position());
        assert_eq!(bar_line(t, bar), 2 * bar, "the playhead in bar 3: {t}");
        a.note_clip = Some(clip_of(&[(S, 100, Kind::Note { pitch: 70, length: S })], bar, None));
        let _ = a.update(Message::Paste);
        assert!(a.studio.notes().contains(&NoteKey { pitch: 70, start: 2 * bar + S, length: S }));
    }

    #[test]
    fn on_the_canvas_a_paste_goes_to_the_inspected_instrument_and_shapes_copy_as_notes() {
        let mut a = app();
        a.set_editor(crate::state::Editor::Canvas);
        let _ = a.update(Message::AddInstrument);
        assert_eq!(a.studio.active, 1);
        a.view.focus = Focus::Notes;
        a.view.tab = crate::model::mix::Channel::Inst(0);
        let bar = a.studio.ticks_per_bar();
        a.note_clip = Some(clip_of(&[(2 * S, 100, Kind::Hit { row: 0, length: S, var: 0 })], bar, None));
        let _ = a.update(Message::Paste);
        assert_eq!(a.studio.active, 0, "the inspected instrument");
        assert!(a.studio.notes().iter().any(|n| n.pitch == 36 && n.start == 2 * S), "a kick as a drawn c1");
        // The canvas' selected shapes copy as the notes they play.
        if !a.canvas.shapes.is_empty() {
            a.view.shape_sel = (0..a.canvas.shapes.len()).collect();
            let c = a.selection_clip().unwrap();
            assert!(c.pieces.iter().all(|p| matches!(p.kind, Kind::Note { .. })));
        }
    }
}
