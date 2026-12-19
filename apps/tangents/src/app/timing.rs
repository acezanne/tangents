//! Micro-timing in the editors (see `model::timing`, `soundcraft_mix::timing`): alt + scroll
//! over an item nudges its manual offset (all of the selection's when the item is in it, to the
//! same value), alt + shift + scroll moves it by grid steps as the arrow keys do, alt + double
//! click clears it (back to the shuffle and autotouch). A burst of scrolling is one undo step;
//! a readout in the toast says the value.
//!
//! Also the marks' data: every note's timing as it plays, read again when the session or the
//! shuffle changes (not every frame).

use super::Tangents;
use crate::model::notes::NoteKey;
use crate::model::timing::{self as tm, BURST_S, DOUBLE_S, Wheel};
use crate::studio::NoteTiming;
use soundcraft_engine::model::{ClipId, TrackId};
use std::collections::HashMap;
use std::time::Instant;

/// An item a manual offset is given to.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Item {
    /// A drum track's hit (row, start).
    Hit(TrackId, (usize, i64)),
    /// A hand-drawn note of a clip (as the piano roll shows it).
    Note(ClipId, NoteKey),
    /// A canvas shape (its place in the list).
    Shape(usize),
    /// A note of a canvas curve, by its note handle: the shape, and the time its note is read
    /// at (beats, as it shows; see `note_handles`).
    CurveNote(usize, f64),
    /// An audio track's clips (a multitrack group's: every channel's).
    Audio(TrackId),
}

impl Item {
    fn noun(self, n: usize) -> &'static str {
        match (self, n > 1) {
            (Item::Hit(..), false) => "hit",
            (Item::Hit(..), true) => "hits",
            (Item::Note(..), false) => "note",
            (Item::Note(..), true) => "notes",
            (Item::Shape(..), false) => "shape",
            (Item::Shape(..), true) => "shapes",
            (Item::CurveNote(..), false) => "note",
            (Item::CurveNote(..), true) => "notes",
            (Item::Audio(..), false) => "audio track",
            (Item::Audio(..), true) => "audio tracks",
        }
    }
}

/// A burst of alt + scroll: its undo key, when it last moved, what it acts on, the value it
/// has set (ms) and, for shapes, the canvas mark it keeps.
#[derive(Debug, Clone)]
struct Burst {
    key: String,
    at: Instant,
    items: Vec<Item>,
    ms: f64,
    grid: bool,
    mark: Option<u64>,
}

/// The editors' micro-timing: the notes' timings as they play (by clip), what they were read
/// for, the burst under way and the last alt press (for a double-click).
#[derive(Debug, Default)]
pub struct TimingState {
    pub notes: HashMap<ClipId, Vec<NoteTiming>>,
    read_for: Option<(u64, Vec<(u64, u32)>)>,
    burst: Option<Burst>,
    wheel: Wheel,
    click: Option<(Instant, Item)>,
}

impl TimingState {
    /// Tests: the burst under way ends, as if the wheel had rested.
    #[cfg(test)]
    pub fn rest(&mut self) {
        if let Some(b) = &mut self.burst {
            b.at = Instant::now() - std::time::Duration::from_secs(5);
        }
        self.click = None;
    }
}

impl Tangents {
    /// The notes' timings read again when the session or a shuffle changed.
    pub(super) fn timing_follow(&mut self) {
        let mut swing: Vec<(u64, u32)> = self.studio.tracks_with_swing().iter().map(|t| (t.0, self.studio.track_swing_of(*t).to_bits())).collect();
        swing.push((u64::MAX, self.studio.swing().to_bits()));
        swing.sort_unstable();
        let key = (self.studio.engine.revision, swing);
        if self.timing.read_for.as_ref() == Some(&key) {
            return;
        }
        self.timing.read_for = Some(key);
        let mut notes = HashMap::new();
        let insts = self.studio.instruments().into_iter().chain(self.studio.roll_tracks()).map(|i| (i.track, i.clip));
        for (t, clip) in insts.chain(self.studio.drum_tracks().into_iter().map(|d| (d.track, d.clip))) {
            notes.insert(clip, self.studio.timings_of(t, clip));
        }
        self.timing.notes = notes;
    }

    /// The marks of drum track `t`'s hits: (row, start, ms, manual).
    pub(super) fn hit_marks(&self, t: TrackId) -> Vec<(usize, i64, f32, bool)> {
        let Ok(clip) = self.studio.drum_clip_of(t) else { return Vec::new() };
        let map = self.studio.drum_map_of(t);
        let Some(v) = self.timing.notes.get(&clip) else { return Vec::new() };
        v.iter()
            .filter(|n| n.channel == 0)
            .filter_map(|n| map.row_of(n.key.pitch).map(|row| (row, n.key.start, n.ms(), n.manual_ms.is_some())))
            .collect()
    }

    /// The marks of the piano roll's notes (clip `clip`, as the roll shows them): (note, ms,
    /// manual); `layer` the channel (0: hand-drawn, else the rendered notes').
    pub(super) fn note_marks(&self, clip: ClipId, channel: u8) -> Vec<(NoteKey, f32, bool)> {
        let Some(v) = self.timing.notes.get(&clip) else { return Vec::new() };
        let view = self.studio.views.get(&clip);
        v.iter()
            .filter(|n| n.channel == channel)
            .flat_map(|n| {
                let shown = view.map_or_else(|| vec![n.key], |pv| pv.show(n.key));
                shown.into_iter().map(move |k| (k, n.ms(), n.manual_ms.is_some()))
            })
            .collect()
    }

    /// The canvas' rendered notes moved automatically (not by a shape's manual offset), each
    /// as its capsule and its offset (ms).
    pub(super) fn capsule_marks(&self) -> Vec<(crate::ui::canvas::Sounding, f32)> {
        let mut out = Vec::new();
        for (i, inst) in self.studio.instruments().iter().enumerate() {
            let Some(v) = self.timing.notes.get(&inst.clip) else { continue };
            let scale = self.inst_scale(i);
            let maps = self.chord_map(inst.track);
            for n in v.iter().filter(|n| n.channel == crate::studio::RENDER_CHANNEL && n.manual_ms.is_none() && n.auto_ms != 0.0) {
                out.push((self.mark(i, &scale, maps, n.key.pitch, n.key.start, n.key.length), n.auto_ms));
            }
        }
        out
    }

    /// The canvas shape under `at` (one that can be edited), if any.
    pub(super) fn shape_under(&self, at: iced::Point) -> Option<usize> {
        let v = self.canvas_view();
        let usable = self.editable_mask();
        crate::model::shapes::hit_test_where(&self.shown_shapes(), (at.x, at.y), crate::model::canvas::HIT_TOL, move |q| v.to_screen(q), |s| usable(s))
    }

    /// What an alt gesture on `item` acts on: the selection when the item is in it, else the
    /// item alone.
    fn timing_targets(&self, item: Item) -> Vec<Item> {
        match item {
            Item::Hit(t, h) if t == self.studio.drums && self.view.drum_sel.contains(&h) => {
                self.view.drum_sel.iter().map(|h| Item::Hit(t, *h)).collect()
            }
            Item::Note(c, k) if c == self.studio.synth_clip && self.view.selection.contains(&k) => {
                self.view.selection.iter().map(|k| Item::Note(c, *k)).collect()
            }
            Item::Shape(i) if self.view.shape_sel.contains(&i) => self.view.shape_sel.iter().map(|i| Item::Shape(*i)).collect(),
            _ => vec![item],
        }
    }

    /// The manual offset `item` keeps (ms), if any.
    pub(super) fn item_nudge(&self, item: Item) -> Option<f64> {
        match item {
            Item::Hit(t, h) => self.studio.hit_nudge(t, h),
            Item::Note(c, k) => self.studio.note_nudge(c, &k),
            Item::Shape(i) => self.canvas.shapes.get(i).and_then(|s| s.nudge_ms).map(f64::from).and_then(soundcraft_mix::timing::kept_ms),
            Item::CurveNote(i, t) => self.curve_note_nudge(i, t).map(f64::from).and_then(soundcraft_mix::timing::kept_ms),
            Item::Audio(t) => self.studio.playing_tracks(t).first().and_then(|m| self.studio.track_nudge(*m)),
        }
    }

    /// Alt + scroll over `item` (`dx`, `dy` as the views scroll; `pixels`: a trackpad's);
    /// `grid` (shift too): a move by grid steps instead.
    pub(super) fn timing_wheel(&mut self, item: Item, dx: f32, dy: f32, pixels: bool, grid: bool) {
        let now = Instant::now();
        let items = self.timing_targets(item);
        let going = self
            .timing
            .burst
            .as_ref()
            .is_some_and(|b| now.duration_since(b.at).as_secs_f64() < BURST_S && b.grid == grid && (b.items == items || b.items.contains(&item)));
        if !going {
            if self.timing.burst.take().is_some() {
                self.studio.end_gesture();
            }
            self.timing.wheel.reset();
            let what = if grid { "move" } else { "timing" };
            let key = self.studio.gesture(what);
            let ms = self.item_nudge(item).unwrap_or(0.0);
            self.timing.burst = Some(Burst { key, at: now, items, ms, grid, mark: None });
        }
        let notches = self.timing.wheel.add(tm::later_by(dx, dy, self.look.prefs.timing.flipped), pixels);
        let Some(mut b) = self.timing.burst.take() else { return };
        b.at = now;
        if notches != 0 {
            if grid {
                b.items = self.timing_move(&b.key.clone(), &b.items, notches);
            } else {
                let ms = soundcraft_mix::timing::kept_ms(b.ms + notches as f64 * tm::MS_PER_NOTCH);
                b.ms = ms.unwrap_or(0.0);
                let r = self.set_timing(&b.key, &mut b.mark, &b.items, ms);
                self.report(r);
                let count = b.items.len();
                self.status = Some((tm::readout(ms, count, item.noun(count)), Instant::now()));
            }
        }
        self.timing.burst = Some(b);
    }

    /// Alt + shift + scroll: `items` moved by `notches` grid steps, as the arrow keys move a
    /// selection (it becomes the selection); the items where they are now.
    fn timing_move(&mut self, key: &str, items: &[Item], notches: i64) -> Vec<Item> {
        let n = super::keys::Nudge { steps: notches, beats: 0, semitones: 0 };
        match items.first() {
            Some(Item::Hit(t, _)) => {
                let t = *t;
                self.focus_drums(t);
                self.view.drum_sel = items.iter().filter_map(|i| if let Item::Hit(_, h) = i { Some(*h) } else { None }).collect();
                self.nudge_drum_selection(n);
                self.view.drum_sel.iter().map(|h| Item::Hit(t, *h)).collect()
            }
            Some(Item::Note(c, _)) if *c == self.studio.synth_clip => {
                let c = *c;
                self.view.selection = items.iter().filter_map(|i| if let Item::Note(_, k) = i { Some(*k) } else { None }).collect();
                self.nudge(n);
                self.view.selection.iter().map(|k| Item::Note(c, *k)).collect()
            }
            Some(Item::CurveNote(i, t)) => {
                let (i, t) = (*i, *t);
                vec![Item::CurveNote(i, self.move_curve_note(i, t, notches))]
            }
            Some(Item::Shape(_)) => {
                self.view.shape_sel = items.iter().filter_map(|i| if let Item::Shape(s) = i { Some(*s) } else { None }).collect();
                self.nudge_selection(n);
                self.view.shape_sel.iter().map(|i| Item::Shape(*i)).collect()
            }
            Some(Item::Audio(t)) => {
                // A one-shot by its track's grid steps (a loop stays where its window has it).
                let t = *t;
                if let Some(a) = self.audio_of(t).filter(|a| a.layout.mode == crate::model::audio::Mode::OneShot) {
                    let per_bar = self.studio.ticks_per_bar().max(1);
                    let total = self.studio.total_ticks();
                    let at = a.clips.first().map_or(0, |c| c.0);
                    let steps = self.grid_of(t).steps_in(per_bar);
                    let to = steps.at(steps.index(at) + notches).clamp(0, (total - 1).max(0));
                    let r = self.studio.change_audio(key, t, |l| l.start = to as f64 / per_bar as f64);
                    self.report(r);
                }
                items.to_vec()
            }
            _ => items.to_vec(),
        }
    }

    /// Gives `items` manual offset `ms` (none: automatic again) within gesture `key`.
    fn set_timing(&mut self, key: &str, mark: &mut Option<u64>, items: &[Item], ms: Option<f64>) -> Result<(), String> {
        let mut hits: HashMap<TrackId, Vec<(usize, i64)>> = HashMap::new();
        let mut notes: HashMap<ClipId, Vec<NoteKey>> = HashMap::new();
        let (mut shapes, mut clips, mut curve_notes) = (Vec::new(), Vec::new(), Vec::new());
        for i in items {
            match *i {
                Item::Hit(t, h) => hits.entry(t).or_default().push(h),
                Item::Note(c, k) => notes.entry(c).or_default().push(k),
                Item::Shape(s) => shapes.push(s),
                Item::CurveNote(s, t) => curve_notes.push((s, t)),
                Item::Audio(t) => clips.extend(self.studio.playing_tracks(t)),
            }
        }
        for (t, h) in hits {
            self.studio.set_hit_nudges(key, t, &h, ms)?;
        }
        for (c, k) in notes {
            self.studio.set_note_nudges(key, c, &k, ms)?;
        }
        if !clips.is_empty() {
            self.studio.set_track_nudges(key, &clips, ms)?;
        }
        if !shapes.is_empty() || !curve_notes.is_empty() {
            let mut all = self.canvas.shapes.clone();
            for s in shapes {
                if let Some(sh) = all.get_mut(s) {
                    sh.nudge_ms = ms.map(|v| v as f32);
                }
            }
            for (s, t) in curve_notes {
                if let Some(sh) = self.with_curve_note_nudge(&all, s, t, ms.map(|v| v as f32)) {
                    all[s] = sh;
                }
            }
            if all != self.canvas.shapes {
                let m = *mark.get_or_insert_with(|| self.new_mark());
                self.commit(key, m, all)?;
            }
        }
        Ok(())
    }

    /// Alt + double-click on `item`: its offset (the selection's, if it is in it) cleared.
    pub(super) fn timing_clear(&mut self, item: Item) {
        let items = self.timing_targets(item);
        if let Some(_b) = self.timing.burst.take() {
            self.studio.end_gesture();
        }
        let key = self.studio.gesture("timing-clear");
        let r = self.set_timing(&key, &mut None, &items, None);
        self.studio.end_gesture();
        self.report(r);
        self.status = Some((tm::readout(None, items.len(), item.noun(items.len())), Instant::now()));
    }

    /// The headless look's `nudge:<what>:<i>:<ms>` (see `look`): the `i`th drum hit (`hit`),
    /// synth note (`note`), canvas shape (`shape`) or audio track (`audio`) given manual offset
    /// `ms` (0: none), one undo step.
    pub(super) fn look_nudge(&mut self, spec: &str) -> bool {
        let mut it = spec.split(':');
        let (Some(what), Some(Ok(i)), Some(Ok(ms))) = (it.next(), it.next().map(str::parse::<usize>), it.next().map(str::parse::<f64>)) else {
            return false;
        };
        let item = match what {
            "hit" => {
                let mut h = self.studio.drum_hits();
                h.sort_by_key(|x| (x.1, x.0));
                h.get(i).map(|h| Item::Hit(self.studio.drums, *h))
            }
            "note" => {
                let mut n = self.studio.notes();
                n.sort_by_key(|k| (k.start, k.pitch));
                n.get(i).map(|k| Item::Note(self.studio.synth_clip, *k))
            }
            "shape" => (i < self.canvas.shapes.len()).then_some(Item::Shape(i)),
            "audio" => self.studio.audio_tracks().get(i).map(|a| Item::Audio(a.track)),
            _ => None,
        };
        let Some(item) = item else { return false };
        let key = self.studio.gesture("timing");
        let r = self.set_timing(&key, &mut None, &[item], soundcraft_mix::timing::kept_ms(ms));
        self.studio.end_gesture();
        r.is_ok()
    }

    /// The headless look's `timing-demo`: snare ghost hits on the off-beat 16ths (the shuffle
    /// moves them) and a few chords around a3 on the synth (tg-piano's autotouch rolls them).
    pub(super) fn look_timing_demo(&mut self) -> bool {
        let t = self.studio.drums;
        let hits: Vec<crate::studio::FullHit> = [1, 3, 7, 11, 13, 15, 19, 23, 27, 29].iter().map(|k| (1, k * 120, 120, 70, 0)).collect();
        let mut ok = self.studio.add_drum_hits("look", t, &hits).is_ok();
        for (start, pitches) in [(0, [57, 60, 64]), (960, [55, 59, 62]), (1920, [53, 57, 60]), (2880, [52, 55, 59])] {
            for p in pitches {
                ok &= self.studio.add_note("look", &NoteKey { pitch: p, start, length: 720 }).is_ok();
            }
        }
        ok
    }

    /// An alt press on `item`: a second one soon after is a double-click (the offset cleared).
    pub(super) fn timing_alt_press(&mut self, item: Item) {
        let now = Instant::now();
        match self.timing.click.take() {
            Some((at, was)) if was == item && now.duration_since(at).as_secs_f64() < DOUBLE_S => self.timing_clear(item),
            _ => self.timing.click = Some((now, item)),
        }
    }
}

#[cfg(test)]
mod tests;

#[cfg(test)]
mod window_tests;
