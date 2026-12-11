//! Parts: a recorded piano roll part longer than the arrangement, and an audio loop's file,
//! shown whole in the inspector with the window of it that plays.
//!
//! A piano roll take that runs past the arrangement's end (recorded playing through) is kept
//! whole in its track's clip, which stays as long as the part while the arrangement keeps its
//! length (`Studio::parts`; the setting `TrackSettings::part`). The engine plays a window of
//! the clip, cycling at the window's own length (`soundcraft_mix::FreeRun::set_part`): longer
//! than the arrangement it runs on the free clock and plays through the loop wraps, as a long
//! audio loop does; as long or shorter it repeats from the arrangement's start, as a loop's
//! window does. Moving the window rewrites no notes: the player reads it each block, and ends
//! what sounds where the window ends or moves.
//!
//! The inspector's "part" section (`ui::part_editor`) draws the whole part with its window: drag
//! an end to set the loop's start or end, the window to slide it (keeping its length). Drags snap
//! to the part's own grid (`PartSnap`, a quarter note unless set; alt-drag does not snap); a loop
//! is at least one snap step long (a sixteenth with snap off). Each drag is one undo step.
//!
//! "fit arrangement" makes the arrangement the loop's length, rounded up to whole bars: longer,
//! the other tracks play their old bars over and over into the new ones (the "×2" copy,
//! generalised; see `bars`); shorter, it cuts as "−1" does. The part's own track is not copied.

use super::audio_view::label;
use super::{Message, Tangents};
use crate::audio_tracks::window_in;
use crate::model::audio::Mode;
use crate::model::settings::{self, PartSnap};
use crate::ui::controls;
use crate::ui::menu::caption;
use crate::ui::part_editor::{Content, Grip, PartEditor, PartInput};
use crate::ui::theme;
use iced::widget::{canvas, column, row, text};
use iced::{Alignment, Element, Length};
use soundcraft_engine::model::TrackId;
use std::sync::Arc;

#[derive(Debug, Clone)]
pub enum PartMsg {
    Input(u64, PartInput),
    Snap(u64, PartSnap),
    /// The arrangement made the loop's length.
    Fit(u64),
}

/// A window being dragged: what was held, where, the window then, the gesture and its mark.
pub struct PartDrag {
    track: TrackId,
    grip: Grip,
    at: f32,
    window: (i64, i64),
    key: String,
    mark: u64,
}

/// What a track's part is: its length, its window (from, length), all in ticks; an audio loop's.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Shown {
    pub len: i64,
    pub window: (i64, i64),
    pub audio: bool,
}

/// The shortest loop at snap step `step` (a sixteenth with snap off).
pub fn shortest(step: Option<i64>) -> i64 {
    step.unwrap_or(soundcraft_time::TICKS_PER_QUARTER / 4).max(1)
}

/// The window after a drag of `grip` by `by` ticks from `window` (from, length) in a part `len`
/// long: an end moves (the other stays), the window slides (keeping its length); snapped to
/// multiples of `step` from the part's start unless `free`; at least [`shortest`] long, inside
/// the part.
pub fn dragged(grip: Grip, window: (i64, i64), len: i64, by: i64, step: Option<i64>, free: bool) -> (i64, i64) {
    let snap = |t: i64| match step.filter(|_| !free) {
        Some(s) => (t as f64 / s as f64).round() as i64 * s,
        None => t,
    };
    let least = shortest(step).min(len);
    let (from, w) = window;
    let end = from + w;
    match grip {
        Grip::Start => {
            let at = snap(from + by).clamp(0, (end - least).max(0));
            (at, end - at)
        }
        Grip::End => {
            let at = snap(end + by).clamp((from + least).min(len), len);
            (from, at - from)
        }
        Grip::Body => (snap(from + by).clamp(0, (len - w).max(0)), w),
    }
}

/// What the window plays, in words, counted from 1: bars where it is whole bars, else beats
/// ("plays bars 2–3 of 4", "plays 6.5 beats from beat 5 of 16").
pub fn window_words(from: i64, w: i64, len: i64, bar: i64) -> String {
    let bar = bar.max(1);
    if from % bar == 0 && w % bar == 0 && len % bar == 0 {
        let (a, b) = (from / bar + 1, (from + w) / bar);
        let span = if a == b { format!("bar {a}") } else { format!("bars {a}–{b}") };
        return format!("plays {span} of {}", len / bar);
    }
    let q = soundcraft_time::TICKS_PER_QUARTER as f64;
    let beat = |t: i64| {
        let b = t as f64 / q;
        if (b - b.round()).abs() < 1e-6 { format!("{}", b.round()) } else { format!("{b:.2}") }
    };
    format!("plays {} beats from beat {} of {}", beat(w), beat(from + soundcraft_time::TICKS_PER_QUARTER), beat(len))
}

/// Whole bars holding `ticks`, bars `bar` long (at least one).
pub fn bars_for(ticks: i64, bar: i64) -> i64 {
    ((ticks + bar.max(1) - 1) / bar.max(1)).max(1)
}

impl Tangents {
    pub(super) fn part(&mut self, m: PartMsg) {
        match m {
            PartMsg::Snap(t, snap) => {
                // A setting of the moment, not an undo step.
                let mut all = self.projects.meta.tracks.clone();
                let mut s = settings::of(&all, t);
                s.part_snap = (snap != PartSnap::default()).then_some(snap);
                settings::put(&mut all, t, s);
                self.projects.set_tracks(all);
            }
            PartMsg::Fit(t) => self.fit_arrangement(TrackId(t)),
            PartMsg::Input(t, i) => self.part_input(TrackId(t), i),
        }
    }

    fn part_input(&mut self, t: TrackId, i: PartInput) {
        match i {
            PartInput::Press { grip, at } => {
                let Some(shown) = self.shown_part(t) else { return };
                let key = self.studio.gesture("part-window");
                let mark = self.new_mark();
                self.part_drag = Some(PartDrag { track: t, grip, at, window: shown.window, key, mark });
            }
            PartInput::Drag { at, free } => {
                let Some(d) = &self.part_drag else { return };
                let Some(shown) = self.shown_part(d.track) else { return };
                let by = (f64::from(at - d.at) * shown.len as f64).round() as i64;
                let step = self.part_snap(d.track).ticks(self.studio.ticks_per_bar());
                let w = dragged(d.grip, d.window, shown.len, by, step, free);
                let (track, key, mark) = (d.track, d.key.clone(), d.mark);
                let r = self.set_window(&key, mark, track, w);
                self.report(r);
            }
            PartInput::Release => {
                if self.part_drag.take().is_some() {
                    self.studio.end_gesture();
                }
            }
        }
    }

    /// Within gesture `key`, under canvas mark `mark`: track `t`'s window (from, length) ticks.
    fn set_window(&mut self, key: &str, mark: u64, t: TrackId, (from, w): (i64, i64)) -> Result<(), String> {
        let Some(shown) = self.shown_part(t) else { return Ok(()) };
        if shown.window == (from, w) {
            return Ok(());
        }
        if shown.audio {
            let bar = self.studio.ticks_per_bar().max(1) as f64;
            let whole = (from, w) == (0, shown.len);
            let window = (!whole).then(|| settings::Window { from: from as f64 / bar, bars: w as f64 / bar });
            return self.set_audio_settings(key, mark, t, |s| s.window = window);
        }
        let mut all = self.projects.meta.tracks.clone();
        let mut s = settings::of(&all, t.0);
        let Some(p) = s.part.as_mut() else { return Ok(()) };
        (p.from, p.window) = (from, w);
        let part = *p;
        settings::put(&mut all, t.0, s);
        self.projects.set_tracks(all);
        self.mark_settings(key, mark)?;
        self.studio.parts.insert(t, part);
        // Heard at once.
        self.apply_free_run();
        Ok(())
    }

    /// "fit arrangement": the arrangement the loop's length in whole bars (see the module notes),
    /// one undo step.
    fn fit_arrangement(&mut self, t: TrackId) {
        let Some(shown) = self.shown_part(t) else { return };
        let bar = self.studio.ticks_per_bar();
        let now = self.studio.bars();
        let bars = bars_for(shown.window.1, bar).min(crate::model::bars::MAX_BARS);
        if bars == now {
            self.status = Some(("the arrangement is the loop's length already".into(), std::time::Instant::now()));
            return;
        }
        let key = self.studio.gesture("fit-arrangement");
        let r = if bars > now { self.grow_in(&key, bars) } else { self.cut_in(&key, bars, 2 * bars == now) };
        self.studio.end_gesture();
        self.report(r);
        super::keep_the_beat(&self.player, &self.studio);
    }

    /// The part editor's snap for track `t`.
    fn part_snap(&self, t: TrackId) -> PartSnap {
        self.settings_of(t).part_snap.unwrap_or_default()
    }

    /// Track `t`'s part as the editor shows it: a piano roll part, or an audio loop's file.
    pub(super) fn shown_part(&self, t: TrackId) -> Option<Shown> {
        if let Some(p) = self.studio.parts.get(&t) {
            return Some(Shown { len: p.len, window: (p.from, p.window), audio: false });
        }
        let a = self.audio_of(t).filter(|a| a.source.is_some() && a.layout.mode == Mode::Loop)?;
        let bar = self.studio.ticks_per_bar() as f64;
        let whole = a.layout.bars;
        let (from, bars) = window_in(a.layout.window, whole);
        let ticks = |b: f64| (b * bar).round() as i64;
        Some(Shown { len: ticks(whole).max(1), window: (ticks(from), ticks(bars).max(1)), audio: true })
    }

    /// The parts as the settings say, to the studio (for the piano roll tracks there are).
    pub(super) fn apply_parts(&mut self) {
        let have: Vec<TrackId> = self.studio.roll_tracks().into_iter().map(|i| i.track).collect();
        let parts = have.into_iter().filter_map(|t| self.settings_of(t).part.map(|p| (t, p))).collect();
        self.studio.set_parts(parts);
    }

    /// Where track `t`'s part is playing now (ticks into it), while playing.
    fn part_playhead(&self, t: TrackId, shown: Shown) -> Option<i64> {
        if !self.player.is_playing() {
            return None;
        }
        let (from, w) = shown.window;
        let total = self.studio.total_ticks();
        let pos = self.studio.ticks_at(self.player.position());
        let (clock, anchor) = if shown.audio {
            let a = self.audio_of(t)?;
            let first = self.studio.loop_parts(a).first().map_or(0, |p| p.0);
            if w > total {
                (
                    self.studio.ticks_at(self.player.free_position()),
                    self.studio.locked_loops().into_iter().find(|l| l.0 == t).map_or(first, |l| self.studio.ticks_at(l.1)),
                )
            } else {
                (pos, first)
            }
        } else {
            let anchor = self.studio.parts.get(&t).map_or(0, |p| p.anchor);
            (if w > total { self.studio.ticks_at(self.player.free_position()) } else { pos }, anchor)
        };
        Some(from + (clock - anchor).rem_euclid(w.max(1)))
    }

    /// The inspector's "part" section for track `t`, if it has a part (or is an audio loop).
    pub(super) fn part_section(&self, t: TrackId) -> Option<Element<'_, Message>> {
        let shown = self.shown_part(t)?;
        let id = t.0;
        let bar = self.studio.ticks_per_bar();
        let (content, color) = if shown.audio {
            let a = self.audio_of(t)?;
            (Content::Audio(a.source.and_then(|s| self.studio.engine.session().pool.get(s)).cloned()), self.audio_color(t))
        } else {
            let clip = self.studio.roll_tracks().into_iter().find(|i| i.track == t)?.clip;
            (Content::Notes(Arc::new(self.studio.part_notes(clip))), self.roll_color(t))
        };
        let editor = PartEditor {
            content,
            len: shown.len,
            bar,
            window: shown.window,
            playhead: self.part_playhead(t, shown),
            color,
            on: Box::new(move |i| Message::Part(PartMsg::Input(id, i))),
        };
        let strip: Element<'_, Message> = canvas(editor).width(Length::Fill).height(40).into();
        let snap = self.part_snap(t);
        let snaps = controls::group(
            PartSnap::ALL.into_iter().map(|s| (s.label().to_string(), s == snap, Some(Message::Part(PartMsg::Snap(id, s))))).collect(),
        );
        let (from, w) = shown.window;
        let words = window_words(from, w, shown.len, bar);
        let fit = bars_for(w, bar);
        let fit_button = crate::ui::audio_header::tip(
            controls::action("fit arrangement", (fit != self.studio.bars()).then_some(Message::Part(PartMsg::Fit(id)))),
            "make the arrangement the loop's length, rounded up to whole bars. growing, the other tracks repeat their bars into the new ones; shrinking cuts as −1 does",
        );
        let note = if shown.audio {
            "drag an end to set the loop, its middle to move it. alt-drag ignores the snap."
        } else if w > self.studio.total_ticks() {
            "longer than the arrangement: it plays through the loop at its own length. the roll shows its first bars; fit the arrangement to edit all of it. drag an end to set the loop, its middle to move it; alt ignores the snap."
        } else {
            "drag an end to set the loop, its middle to move it; alt ignores the snap. the roll shows the part from its start."
        };
        Some(
            column![
                caption("part"),
                strip,
                row![label("snap"), snaps].spacing(8).align_y(Alignment::Center),
                row![text(words).size(theme::CAPTION).color(theme::TEXT_DIM).width(Length::Fill), fit_button].spacing(8).align_y(Alignment::Center),
                text(note).size(theme::CAPTION).color(theme::TEXT_FAINT),
            ]
            .spacing(theme::ITEM_GAP)
            .width(Length::Fill)
            .into(),
        )
    }
}

impl Tangents {
    /// The look-only instance's part steps (see `look`): `part` (a piano roll part four bars
    /// long over a two-bar arrangement, the inspector on it), `part-audio` (a four-bar audio loop
    /// over two bars, the inspector on it), `part-window` (the inspected part's window dragged to
    /// bars 2 and 3).
    pub(super) fn look_part(&mut self, name: &str) -> bool {
        let r = match name {
            "part" => self.look_roll_part(),
            "part-audio" => self.look_audio_part(),
            "part-window" => {
                let bar = self.studio.ticks_per_bar();
                let t = match self.tab() {
                    crate::model::mix::Channel::Audio(t) => TrackId(t),
                    _ => self.studio.synth,
                };
                let key = self.studio.gesture("part-window");
                let mark = self.new_mark();
                let r = self.set_window(&key, mark, t, (bar, 2 * bar));
                self.studio.end_gesture();
                r
            }
            _ => return false,
        };
        self.report(r);
        self.sync();
        true
    }

    fn look_roll_part(&mut self) -> Result<(), String> {
        self.studio.action("bars", |s, k| s.set_bars(k, 2))?;
        self.sync();
        let _ = self.dispatch(Message::AddRollTrack);
        let inst = *self.studio.roll_tracks().first().ok_or("no piano roll track")?;
        let (t, bar) = (inst.track, self.studio.ticks_per_bar());
        let part = settings::Part::whole(4 * bar);
        let key = self.studio.gesture("part");
        self.studio.hold_part(&key, t, Some(part))?;
        // A made-up take: an arpeggio climbing through four chords, one per bar.
        let roots = [48u8, 53, 55, 51];
        let notes: Vec<(crate::model::notes::NoteKey, u8)> = (0..32)
            .map(|k: i64| {
                let root = roots[usize::try_from(k / 8).unwrap_or(0) % 4];
                let step = [0u8, 7, 12, 15, 19, 15, 12, 7][usize::try_from(k % 8).unwrap_or(0)];
                (crate::model::notes::NoteKey { pitch: root + step, start: k * bar / 8, length: bar / 10 }, 100)
            })
            .collect();
        self.studio.add_hand_notes(&key, inst.clip, &notes)?;
        let mut all = self.projects.meta.tracks.clone();
        let mut s = settings::of(&all, t.0);
        s.part = Some(part);
        settings::put(&mut all, t.0, s);
        self.projects.set_tracks(all);
        let mark = self.new_mark();
        let r = self.mark_settings(&key, mark);
        self.studio.end_gesture();
        self.sync();
        self.set_tab(crate::model::mix::Channel::Roll(t.0));
        r
    }

    fn look_audio_part(&mut self) -> Result<(), String> {
        use crate::audio_tracks::fixtures;
        self.studio.action("bars", |s, k| s.set_bars(k, 2))?;
        let dir = crate::tempdir::TempDir::new("tangents-look-part");
        std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        let rate = self.studio.engine.session().sample_rate.hz();
        let wav = dir.join("long loop.wav");
        let r = fixtures::write_wav(&wav, &fixtures::field(4.0 * self.studio.bar_seconds(), rate), rate).and_then(|()| {
            let t = self.studio.action("drop", |s, k| s.import_audio(k, &wav.to_string_lossy()))?;
            self.studio.action("loop", |s, k| {
                s.change_audio(k, t, |l| {
                    l.mode = Mode::Loop;
                    l.bars = 4.0;
                })
            })?;
            Ok(t)
        });
        let _ = std::fs::remove_dir_all(&dir);
        let t = r?;
        self.sync();
        self.set_tab(crate::model::mix::Channel::Audio(t.0));
        Ok(())
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::app::roll::tests_support::app;
    use crate::model::notes::NoteKey;
    use crate::model::settings::Part;
    use soundcraft_mix::PartWindow;

    const Q: i64 = soundcraft_time::TICKS_PER_QUARTER;

    /// A new piano roll instrument holding a part `bars` long (one undo step), a note at the
    /// start of each of its bars (pitch 60 + bar).
    pub(crate) fn give_part(a: &mut Tangents, bars: i64) -> TrackId {
        let before: Vec<TrackId> = a.studio.roll_tracks().into_iter().map(|i| i.track).collect();
        let _ = a.update(Message::AddRollTrack);
        let inst = a.studio.roll_tracks().into_iter().find(|i| !before.contains(&i.track)).unwrap();
        let (t, bar) = (inst.track, a.studio.ticks_per_bar());
        let part = Part::whole(bars * bar);
        let key = a.studio.gesture("part");
        a.studio.hold_part(&key, t, Some(part)).unwrap();
        let notes: Vec<(NoteKey, u8)> = (0..bars).map(|b| (NoteKey { pitch: 60 + b as u8, start: b * bar, length: Q }, 100)).collect();
        a.studio.add_hand_notes(&key, inst.clip, &notes).unwrap();
        let mut all = a.projects.meta.tracks.clone();
        let mut s = settings::of(&all, t.0);
        s.part = Some(part);
        settings::put(&mut all, t.0, s);
        a.projects.set_tracks(all);
        let mark = a.new_mark();
        a.mark_settings(&key, mark).unwrap();
        a.studio.end_gesture();
        a.sync();
        t
    }

    fn drag(a: &mut Tangents, t: TrackId, grip: Grip, from: f32, to: f32, free: bool) {
        for i in [
            PartInput::Press { grip, at: from },
            PartInput::Drag { at: (from + to) / 2.0, free },
            PartInput::Drag { at: to, free },
            PartInput::Release,
        ] {
            let _ = a.update(Message::Part(PartMsg::Input(t.0, i)));
        }
        assert!(a.status.is_none(), "{:?}", a.status);
    }

    fn window(a: &Tangents, t: TrackId) -> (i64, i64) {
        let p = a.settings_of(t).part.unwrap();
        (p.from, p.window)
    }

    #[test]
    fn the_handles_and_the_window_move_what_plays_each_drag_one_undo_step() {
        let mut a = app();
        let t = give_part(&mut a, 4);
        let bar = a.studio.ticks_per_bar();
        assert_eq!(a.studio.bars(), 1);
        assert_eq!(a.free_run.part(t), Some(PartWindow { from: 0, len: 4 * bar, anchor: 0, free: true }), "plays through");
        // The end to just past halfway: snapped to the quarter, two bars.
        drag(&mut a, t, Grip::End, 1.0, 0.51, false);
        assert_eq!(window(&a, t), (0, 2 * bar));
        assert_eq!(a.free_run.part(t), Some(PartWindow { from: 0, len: 2 * bar, anchor: 0, free: true }), "heard at once");
        // Slid on by 0.3 of the part (4.8 quarters): five quarters on, as long.
        drag(&mut a, t, Grip::Body, 0.25, 0.55, false);
        assert_eq!(window(&a, t), (5 * Q, 2 * bar));
        // Alt: not snapped.
        drag(&mut a, t, Grip::Body, 0.25, 0.30, true);
        assert_eq!(window(&a, t), (5 * Q + (0.05 * 16.0 * Q as f64).round() as i64, 2 * bar));
        // The start, as far as it goes: a quarter before the end, which stays.
        let end = window(&a, t).0 + 2 * bar;
        drag(&mut a, t, Grip::Start, 0.3, 1.0, false);
        let (from, w) = window(&a, t);
        assert_eq!((from + w, w), (end, Q));
        // Shorter than the arrangement: on the timeline's clock.
        assert!(!a.free_run.part(t).unwrap().free);
        for _ in 0..3 {
            let _ = a.update(Message::Undo);
        }
        assert_eq!(window(&a, t), (0, 2 * bar), "a drag an undo step");
        let _ = a.update(Message::Undo);
        assert_eq!(window(&a, t), (0, 4 * bar));
    }

    #[test]
    fn the_snap_is_a_quarter_until_set_and_fit_takes_the_loops_bars() {
        let mut a = app();
        let t = give_part(&mut a, 4);
        let bar = a.studio.ticks_per_bar();
        assert_eq!(a.part_snap(t), PartSnap::Quarter);
        let _ = a.update(Message::Part(PartMsg::Snap(t.0, PartSnap::Bar)));
        drag(&mut a, t, Grip::End, 1.0, 0.45, false);
        assert_eq!(window(&a, t), (0, 2 * bar), "to the bar");
        drag(&mut a, t, Grip::End, 0.5, 0.5 + 1.0 / 32.0, false);
        assert_eq!(window(&a, t), (0, 2 * bar));
        let _ = a.update(Message::Part(PartMsg::Snap(t.0, PartSnap::Off)));
        drag(&mut a, t, Grip::End, 0.5, 0.0, false);
        assert_eq!(window(&a, t), (0, Q / 4), "a sixteenth at least");
        let _ = a.update(Message::Undo);
        // Two bars: the arrangement grows to two; the part's own notes are not copied.
        let clip = a.studio.roll_tracks().into_iter().find(|i| i.track == t).unwrap().clip;
        let notes = a.studio.hand_notes_of(clip);
        let _ = a.update(Message::Part(PartMsg::Fit(t.0)));
        assert_eq!(a.studio.bars(), 2);
        assert_eq!(a.studio.hand_notes_of(clip), notes);
        assert!(!a.free_run.part(t).unwrap().free, "as long as the arrangement now");
        let _ = a.update(Message::Undo);
        assert_eq!(a.studio.bars(), 1, "one undo step");
        assert_eq!(a.studio.hand_notes_of(clip), notes, "the part whole still");
    }

    /// A part longer than the arrangement bounced over passes: its later bars are heard in later
    /// passes; a window of one bar is heard every bar.
    #[test]
    fn a_long_part_bounces_as_it_plays_through_and_its_window_as_it_loops() {
        let dir = crate::tempdir::TempDir::new("tangents-part-bounce");
        std::fs::create_dir_all(&dir).unwrap();
        let mut a = app();
        a.studio.action("bars", |s, k| s.set_bars(k, 2)).unwrap();
        let t = give_part(&mut a, 4);
        let bar = a.studio.ticks_per_bar();
        let clip = a.studio.roll_tracks().into_iter().find(|i| i.track == t).unwrap().clip;
        let wav = |a: &mut Tangents, name: &str| {
            let p = dir.join(name);
            let mut job = a.studio.export_job(&p, 2, 0.0, &[]).unwrap();
            while job.step(|| true).unwrap().is_none() {}
            crate::probe::read_wav_left(&p).unwrap()
        };
        // Only bar 3's note: what the part adds is what differs from the part silent.
        let gone: Vec<NoteKey> = a.studio.hand_notes_of(clip).into_iter().map(|n| n.0).filter(|n| n.start != 2 * bar).collect();
        a.studio.action("notes", |s, k| s.delete_hand_notes(k, clip, &gone)).unwrap();
        let with = wav(&mut a, "with.wav");
        let only: Vec<NoteKey> = a.studio.hand_notes_of(clip).into_iter().map(|n| n.0).collect();
        a.studio.action("notes", |s, k| s.delete_hand_notes(k, clip, &only)).unwrap();
        let without = wav(&mut a, "without.wav");
        let n = usize::try_from(a.studio.samples_at(bar)).unwrap();
        assert!(with.len() >= 4 * n && without.len() >= 4 * n);
        let level = |k: usize, x: &[f32], y: &[f32]| -> f32 {
            x[k * n..(k + 1) * n].iter().zip(&y[k * n..(k + 1) * n]).map(|(p, q)| (p - q).abs()).fold(0.0, f32::max)
        };
        let heard: Vec<bool> = (0..4).map(|k| level(k, &with, &without) > 1e-3).collect();
        assert_eq!(heard, [false, false, true, false], "bar 3 of the part, in the second pass");
        // A window of bar 3 alone, shorter than the arrangement: every bar.
        let _ = a.update(Message::Undo);
        let key = a.studio.gesture("w");
        let mark = a.new_mark();
        a.set_window(&key, mark, t, (2 * bar, bar)).unwrap();
        a.studio.end_gesture();
        let looped = wav(&mut a, "looped.wav");
        let heard: Vec<bool> = (0..4).map(|k| level(k, &looped, &without) > 1e-3).collect();
        assert_eq!(heard, [true, true, true, true], "its window, round and round");
    }

    #[test]
    fn ends_move_alone_the_window_slides_whole_and_the_snap_is_a_quarter_by_default() {
        let step = PartSnap::default().ticks(4 * Q);
        assert_eq!(step, Some(Q));
        let len = 16 * Q;
        // The end, a little over a beat later: snapped to the beat.
        assert_eq!(dragged(Grip::End, (0, 4 * Q), len, Q + Q / 3, step, false), (0, 5 * Q));
        // Alt: where the pointer is.
        assert_eq!(dragged(Grip::End, (0, 4 * Q), len, Q + Q / 3, step, true), (0, 5 * Q + Q / 3));
        // The start: the end stays.
        assert_eq!(dragged(Grip::Start, (4 * Q, 4 * Q), len, 2 * Q, step, false), (6 * Q, 2 * Q));
        // Sliding keeps the length, inside the part.
        assert_eq!(dragged(Grip::Body, (4 * Q, 4 * Q), len, 3 * Q, step, false), (7 * Q, 4 * Q));
        assert_eq!(dragged(Grip::Body, (4 * Q, 4 * Q), len, 100 * Q, step, false), (12 * Q, 4 * Q));
        assert_eq!(dragged(Grip::Body, (4 * Q, 4 * Q), len, -100 * Q, step, false), (0, 4 * Q));
    }

    #[test]
    fn a_loop_is_at_least_one_snap_step_long() {
        let len = 16 * Q;
        assert_eq!(dragged(Grip::End, (4 * Q, 4 * Q), len, -10 * Q, Some(Q), false), (4 * Q, Q));
        assert_eq!(dragged(Grip::Start, (4 * Q, 4 * Q), len, 10 * Q, Some(2 * Q), false), (6 * Q, 2 * Q));
        // Snap off: a sixteenth.
        assert_eq!(dragged(Grip::End, (4 * Q, 4 * Q), len, -10 * Q, None, false), (4 * Q, Q / 4));
        assert_eq!(bars_for(9 * Q, 4 * Q), 3);
        assert_eq!(bars_for(8 * Q, 4 * Q), 2);
        assert_eq!(window_words(4 * Q, 8 * Q, 16 * Q, 4 * Q), "plays bars 2–3 of 4");
        assert_eq!(window_words(4 * Q, 4 * Q, 16 * Q, 4 * Q), "plays bar 2 of 4");
        assert_eq!(window_words(4 * Q, 13 * Q / 2, 16 * Q, 4 * Q), "plays 6.50 beats from beat 5 of 16");
    }
}
