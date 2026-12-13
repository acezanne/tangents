//! Recording MIDI into a piano roll instrument, like a take on an audio track: the rec button in
//! its header opens a helper (count-in bars, the loop window or play through, the take's bars,
//! add or replace, snap, the click, start). A take starts on a bar line after the count-in,
//! playback starting or going on as it is, and ends with space (escape calls it off) or, playing
//! through for a number of bars, by itself. What was played becomes the track's notes at once,
//! as one undo step.
//!
//! - In a loop (the default) the take goes round its window, the arrangement or the take's bars
//!   from where it began, for as long as it runs: every round adds to the one before (the
//!   transport loops the window meanwhile).
//! - Playing through, the transport runs on past the arrangement's end, and the arrangement
//!   grows to hold the take (in whole bars; the other tracks are silent past their old end).
//!
//! The events are the engine's record pass (`MidiFeed::begin_pass` → `capture_midi` on the
//! audio thread → `take_recorded`), stamped with where the timeline was; the engine reads them
//! into notes (`midi_take_notes`), split where the loop went round. The track takes its MIDI
//! input's devices and the computer keyboard (see `crate::midi_rec::pick`); the sustain pedal
//! lengthens the notes, and no controller is kept. Snap puts the starts on the track's grid;
//! off, they stay as played.

use super::{Message, Tangents};
use crate::midi_rec;
use crate::model::audio::bars_text;
use crate::model::notes::NoteKey;
use crate::model::settings::{self, MidiRec};
use crate::recording;
use crate::ui::controls;
use crate::ui::icons::{Icon, icon};
use crate::ui::theme;
use iced::widget::{button, column, container, row, text};
use iced::{Alignment, Element, Length};
use soundcraft_engine::io::{MidiPass, MidiTakeEvent, midi_take_notes};
use soundcraft_engine::model::TrackId;
use soundcraft_playback::midi::RecordedMidi;
use soundcraft_time::Range;
use std::time::{Duration, Instant};

/// How long a stopped take waits for the audio thread to say it has written everything down.
const CAPTURE_WAIT: Duration = Duration::from_millis(300);
/// The transport's end while playing through: far past any arrangement.
const THROUGH_END: i64 = i64::MAX / 4;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RollRecMsg {
    /// The rec button: the helper open or closed (closing it calls a take off).
    Toggle(u64),
    Wait(u64, bool),
    Bars(u64, bool),
    /// The take's bars set, or none (the arrangement, or until stopped).
    Length(u64),
    Through(u64),
    Replace(u64),
    Snap(u64),
    Click(u64),
    Start(u64),
}

/// A take on its way.
pub struct RollTake {
    pub track: TrackId,
    /// Where it begins, on the free clock (see `crate::recording`).
    pub start: i64,
    /// When start was pressed, on the free clock.
    armed: i64,
    /// A bar's samples.
    bar: i64,
    rec: MidiRec,
    /// Where on the timeline it began (a bar line), once it has.
    pub began: Option<i64>,
    /// The events of the pass so far.
    events: Vec<RecordedMidi>,
    /// Events the audio thread could not hand over.
    uncollected: u64,
    /// Stopped: the pass's number, and when the wait for the audio thread gives up.
    stopping: Option<(u64, Instant)>,
    /// What it was planned against (the bar, the arrangement): a change calls it off.
    plan: (i64, i64),
}

/// The recording side of the piano roll instruments.
#[derive(Default)]
pub struct RollRec {
    /// The track whose helper is open.
    pub open: Option<TrackId>,
    pub take: Option<RollTake>,
    /// A quiet word in the helper: what the last take kept.
    pub note: Option<String>,
    /// Tests: the pass's events come from here, and the timeline's position (none: the
    /// player's).
    pub test_events: Option<Vec<RecordedMidi>>,
    pub test_position: Option<i64>,
}

impl Tangents {
    /// Piano roll instrument `t`'s recording settings.
    pub(super) fn midi_rec_of(&self, t: TrackId) -> MidiRec {
        self.settings_of(t).midi_rec.unwrap_or_default()
    }

    /// Changes `t`'s recording settings (saved, not an undo step).
    fn set_midi_rec(&mut self, t: TrackId, f: impl FnOnce(&mut MidiRec)) {
        let mut s = self.settings_of(t);
        let mut r = s.midi_rec.unwrap_or_default();
        f(&mut r);
        s.midi_rec = (r != MidiRec::default()).then_some(r);
        let mut all = self.projects.meta.tracks.clone();
        crate::model::settings::put(&mut all, t.0, s);
        self.projects.set_tracks(all);
    }

    pub(super) fn roll_record(&mut self, m: RollRecMsg) {
        use RollRecMsg as R;
        match m {
            R::Toggle(t) => {
                let t = TrackId(t);
                if self.roll_rec.take.as_ref().is_some_and(|k| k.track == t) {
                    self.cancel_roll_take(Some("take cancelled".into()));
                }
                self.roll_rec.open = if self.roll_rec.open == Some(t) { None } else { Some(t) };
                self.roll_rec.note = None;
                if self.roll_rec.open.is_some() {
                    self.edit_roll(t);
                }
            }
            R::Wait(t, up) => self.set_midi_rec(TrackId(t), |r| r.wait = if up { (r.wait + 1).min(16) } else { r.wait.saturating_sub(1) }),
            R::Bars(t, up) => self.set_midi_rec(TrackId(t), |r| {
                let b = r.bars.unwrap_or(4);
                r.bars = Some(if up { (b + 1).min(64) } else { b.saturating_sub(1).max(1) });
            }),
            R::Length(t) => self.set_midi_rec(TrackId(t), |r| r.bars = if r.bars.is_some() { None } else { Some(4) }),
            R::Through(t) => self.set_midi_rec(TrackId(t), |r| r.through = !r.through),
            R::Replace(t) => self.set_midi_rec(TrackId(t), |r| r.replace = !r.replace),
            R::Snap(t) => self.set_midi_rec(TrackId(t), |r| r.snap = !r.snap),
            R::Click(t) => self.set_midi_rec(TrackId(t), |r| r.click = !r.click),
            R::Start(t) => {
                if let Err(e) = self.start_roll_take(TrackId(t)) {
                    self.roll_rec.note = Some(e);
                }
            }
        }
    }

    /// What a take is planned against: a change calls it off.
    fn roll_plan(&self) -> (i64, i64) {
        (self.studio.samples_at(self.studio.ticks_per_bar()), self.studio.total_ticks())
    }

    /// Where the timeline is now.
    fn timeline_now(&self) -> i64 {
        self.roll_rec.test_position.unwrap_or_else(|| self.player.position())
    }

    fn start_roll_take(&mut self, t: TrackId) -> Result<(), String> {
        if self.roll_rec.take.is_some() || self.rec.take.is_some() {
            return Err("a take is on its way".into());
        }
        if self.audition.feed().pass_owed() {
            return Err("the last take is still being written down: try again".into());
        }
        self.edit_roll(t);
        let rec = self.midi_rec_of(t);
        if !self.player.is_playing() && self.rec.fake_clock.is_none() {
            self.toggle_play();
        }
        let (now, _) = self.heard_now();
        let bar = self.studio.samples_at(self.studio.ticks_per_bar()).max(1);
        let origin = self.studio.samples_at(self.studio.loop_range().0);
        let start = recording::take_start(now, origin, bar, rec.wait);
        if rec.click {
            self.set_click(true);
        }
        // The pass runs from here: a key struck a hair before the take's first beat is in it.
        let feed = self.audition.feed();
        let mut stale = Vec::new();
        feed.take_recorded(&mut stale);
        feed.take_recorded_lost();
        feed.begin_pass();
        self.player.set_recording(true);
        self.roll_rec.take = Some(RollTake {
            track: t,
            start,
            armed: now,
            bar,
            rec,
            began: None,
            events: Vec::new(),
            uncollected: 0,
            stopping: None,
            plan: self.roll_plan(),
        });
        self.roll_rec.note = None;
        Ok(())
    }

    /// Space while a take is on its way: before it begins it is called off; recording, it ends
    /// (the arrangement plays on). Returns whether a take took the key.
    pub(super) fn roll_rec_space(&mut self) -> bool {
        let Some(take) = &self.roll_rec.take else { return false };
        if take.stopping.is_some() {
            return true;
        }
        if take.began.is_none() {
            self.cancel_roll_take(Some("take called off before it began".into()));
        } else {
            self.stop_roll_take();
        }
        true
    }

    /// Esc while a take is on its way: it is called off.
    pub(super) fn roll_rec_escape(&mut self) -> bool {
        if self.roll_rec.take.is_none() {
            return false;
        }
        self.cancel_roll_take(Some("take cancelled".into()));
        true
    }

    /// The transport loops `range` from now on (none: the arrangement again).
    fn hold_loop(&mut self, range: Option<(i64, i64)>) {
        self.studio.loop_hold = range;
        if self.player.is_playing() {
            let (a, b) = range.unwrap_or_else(|| self.studio.loop_range());
            self.player.set_loop(Some(Range::new(a, b)));
        }
    }

    pub(super) fn cancel_roll_take(&mut self, note: Option<String>) {
        let Some(take) = self.roll_rec.take.take() else { return };
        self.set_click(false);
        if take.stopping.is_none() {
            let pass = self.audition.feed().end_pass();
            self.player.end_recording(pass);
        }
        self.hold_loop(None);
        self.roll_rec.note = note;
    }

    /// The take begins: the record pass starts here, and the transport loops its window (or
    /// runs on, playing through).
    fn begin_roll_take(&mut self) {
        let at = self.timeline_now();
        let Some(take) = &mut self.roll_rec.take else { return };
        let began = midi_rec::bar_floor(at, take.bar);
        take.began = Some(began);
        let window = match (take.rec.through, take.rec.bars) {
            (true, _) => Some((0, THROUGH_END)),
            (false, Some(b)) => Some((began, began + i64::from(b) * take.bar)),
            (false, None) => None,
        };
        // Of the count-in, only what was struck just before the first beat (and after the loop
        // last went round) stays.
        let feed = std::sync::Arc::clone(self.audition.feed());
        feed.take_recorded(&mut take.events);
        let early = began - take.bar / 16;
        let from = take.events.iter().rposition(RecordedMidi::is_wrap).map_or(0, |i| i + 1);
        take.events = take.events.split_off(from.min(take.events.len()));
        take.events.retain(|e| e.at >= early);
        self.hold_loop(window);
    }

    /// Recording stops: the audio thread is told, and the take is kept once it has written
    /// everything down (or a moment later).
    fn stop_roll_take(&mut self) {
        self.set_click(false);
        let pass = self.audition.feed().end_pass();
        self.player.end_recording(pass);
        let wait = if self.roll_rec.test_events.is_some() { Duration::ZERO } else { CAPTURE_WAIT };
        if let Some(take) = &mut self.roll_rec.take {
            take.stopping = Some((pass, Instant::now() + wait));
        }
    }

    /// Every tick: a take's events collected, its start, its end and its keeping.
    pub(super) fn roll_rec_tick(&mut self) {
        let Some(take) = &self.roll_rec.take else { return };
        if self.roll_plan() != take.plan {
            self.cancel_roll_take(Some("the tempo or the arrangement changed: take cancelled".into()));
            return;
        }
        let (began, stopping, rec, start, bar) = (take.began, take.stopping, take.rec, take.start, take.bar);
        {
            let feed = std::sync::Arc::clone(self.audition.feed());
            if let Some(take) = &mut self.roll_rec.take {
                feed.take_recorded(&mut take.events);
                take.uncollected += u64::from(feed.take_recorded_lost());
            }
        }
        if let Some((pass, until)) = stopping {
            let feed = self.audition.feed();
            if feed.captured(pass) || Instant::now() >= until {
                let confirmed = feed.captured(pass);
                let r = self.finish_roll_take(pass, confirmed);
                if let Err(e) = r {
                    self.roll_rec.note = Some(e);
                }
            }
            return;
        }
        match began {
            None => {
                if self.heard_now().0 >= start {
                    self.begin_roll_take();
                }
            }
            // The transport stopped some other way: the take ends there.
            Some(_) if !self.player.is_playing() && self.rec.fake_clock.is_none() => self.stop_roll_take(),
            Some(b) => {
                // Playing through a number of bars: the take ends by itself.
                if let (true, Some(n)) = (rec.through, rec.bars)
                    && self.timeline_now() >= b + i64::from(n) * bar
                {
                    self.stop_roll_take();
                }
            }
        }
    }

    /// The take's notes into its track, one undo step.
    fn finish_roll_take(&mut self, pass: u64, confirmed: bool) -> Result<(), String> {
        let Some(mut take) = self.roll_rec.take.take() else { return Ok(()) };
        let feed = std::sync::Arc::clone(self.audition.feed());
        match self.roll_rec.test_events.take() {
            Some(events) => take.events = events,
            None => {
                feed.take_recorded(&mut take.events);
                take.uncollected += u64::from(feed.take_recorded_lost());
            }
        }
        let stopped = feed.stopped_at(pass).or(self.roll_rec.test_position);
        if !confirmed {
            // The audio thread never said (no device running): the next pass need not wait.
            feed.forgive_passes();
        }
        let held = self.studio.loop_hold;
        self.hold_loop(None);
        let t = take.track;
        let began = take.began.ok_or("the take never began")?;
        let (range, how) = match (take.rec.through, held) {
            (true, _) => (Range::new(began, stopped.unwrap_or_else(|| self.player.position()).max(began + 1)), MidiPass::Linear),
            (false, Some((a, b))) => (Range::new(a, b), MidiPass::Loop { stopped, marked: true }),
            (false, None) => {
                let (a, b) = self.studio.loop_range();
                (Range::new(a, b), MidiPass::Loop { stopped, marked: true })
            }
        };
        // What the track takes: its MIDI input's devices, and the computer keyboard.
        let ports = feed.ports();
        let app = self.audition.port();
        let channel = self.studio.audition_channel(t).saturating_sub(1);
        let input = self.settings_of(t).midi_in;
        let picked = midi_rec::pick(&take.events, app, channel, |p| match input.as_deref() {
            None => true,
            Some("") => false,
            Some(d) => ports.name(p) == Some(d),
        });
        let events: Vec<MidiTakeEvent> = midi_rec::sustained(&picked);
        let devices: Vec<String> =
            (0..soundcraft_mix::MAX_MIDI_PORTS).map(|i| u8::try_from(i).ok().and_then(|i| ports.name(i)).unwrap_or_default().to_string()).collect();
        let seq = midi_take_notes(self.studio.engine.session(), range, how, &events, &devices);
        let base = self.studio.ticks_at(range.start);
        let mut notes: Vec<(NoteKey, u8)> =
            seq.notes.iter().map(|n| (NoteKey { pitch: n.pitch, start: base + n.start, length: n.length.max(1) }, n.velocity.max(1))).collect();
        // Snapping to its scale, the track keeps what was heard: the corrected pitches.
        if let Some(m) = self.roll_snap(t) {
            notes = super::roll_tracks::snapped_pitches(notes, &m);
        }
        if take.rec.snap {
            notes = midi_rec::snapped(&notes, self.effective(t).grid.steps_in(self.studio.ticks_per_bar()));
        }
        let gaps = events.iter().filter(|e| e.status == MidiTakeEvent::LOST && e.at >= range.start && e.at < range.end).count();
        let incomplete = gaps > 0 || take.uncollected > 0 || !confirmed;
        if notes.is_empty() {
            self.roll_rec.note = Some("nothing played: no take".into());
            return Ok(());
        }
        let clip = self.studio.roll_tracks().into_iter().find(|i| i.track == t).ok_or("the piano roll instrument is gone")?.clip;
        let (from, to) = (base, self.studio.ticks_at(range.end.min(THROUGH_END - 1)));
        let end = notes.iter().map(|(k, _)| k.start + k.length).max().unwrap_or(0).max(to.min(i64::MAX / 8));
        // Playing through, the arrangement grows to hold the take; a loop window reaching past
        // its end grows it to hold the window.
        let grow = midi_rec::bars_holding(if take.rec.through { end } else { to }, self.studio.ticks_per_bar(), self.studio.bars());
        let replace = take.rec.replace;
        let n = notes.len();
        // Longer than the arrangement: the part is kept whole and plays through at its own
        // length, as a long audio loop does (see `parts`); the arrangement stays as it is.
        let before = self.studio.bars();
        let long = take.rec.through && grow > before;
        let had = self.studio.parts.get(&t).copied();
        let part = if long {
            let len = grow * self.studio.ticks_per_bar();
            Some(settings::Part::whole(len.max(had.map_or(0, |p| p.len))))
        } else {
            had
        };
        // Over a part the roll shows through its window, the take lands where it was heard: a
        // short window's repeats on the one bar under them, a long one's in the pass shown
        // (followed while playing: the pass playing when the take ends).
        let view = if long { None } else { self.studio.views.get(&clip).copied() };
        let notes: Vec<(NoteKey, u8)> = match view {
            Some(v) => {
                let mut out: Vec<(NoteKey, u8)> = Vec::new();
                for (n, vel) in notes {
                    if let Some(b) = v.back(n).filter(|b| !out.iter().any(|o| o.0 == *b)) {
                        out.push((b, vel));
                    }
                }
                out
            }
            None => notes,
        };
        let key = self.studio.gesture("record");
        let r = (|| -> Result<(), String> {
            let (s, k) = (&mut self.studio, key.as_str());
            if long || part.is_some() {
                s.hold_part(k, t, part)?;
            } else if grow != s.bars() {
                s.set_bars(k, grow)?;
            }
            if replace {
                // What shows in the recorded span (a part's through its view).
                let shows = |n: &NoteKey| match view {
                    Some(v) => v.shown(n.start).iter().any(|d| *d >= from && *d < to),
                    None => n.start >= from && n.start < to,
                };
                let gone: Vec<NoteKey> = s.hand_notes_of(clip).into_iter().map(|n| n.0).filter(|n| shows(n)).collect();
                s.delete_hand_notes(k, clip, &gone)?;
            }
            // Nothing reaches past the end, or the part's (a note held there ends with it).
            let total = part.map_or(0, |p| p.len).max(s.total_ticks());
            let notes: Vec<(NoteKey, u8)> = notes
                .iter()
                .filter(|(n, _)| n.start < total)
                .map(|(n, v)| (NoteKey { length: n.length.min(total - n.start).max(1), ..*n }, *v))
                .collect();
            s.add_hand_notes(k, clip, &notes)?;
            self.rerender(&key)
        })();
        let r = r.and_then(|()| {
            // A part as the settings say (an undo step with the notes); a take kept the old way
            // goes (see `roll_take`).
            let mut all = self.projects.meta.tracks.clone();
            let mut s = settings::of(&all, t.0);
            if s.part == part && s.take.is_none() {
                return Ok(());
            }
            s.part = part;
            s.take = None;
            settings::put(&mut all, t.0, s);
            self.projects.set_tracks(all);
            let mark = self.new_mark();
            self.mark_settings(&key, mark)
        });
        self.studio.end_gesture();
        r?;
        self.sync();
        let words = format!("kept {n} {}", if n == 1 { "note" } else { "notes" });
        let words = if long { format!("{words} · longer than the arrangement: it plays through; loop a part of it under part") } else { words };
        self.roll_rec.note = Some(if incomplete { format!("{words} (some input was lost: the take may lack notes)") } else { words });
        Ok(())
    }

    /// Track `t`'s take so far as notes, to show in its lane while it records: what has been
    /// played since the take began, a key still down lasting until now (at the pitch it
    /// sounds at, snapping to the scale). Where the loop went round, a note held across the
    /// wrap is shown to the window's end.
    pub(super) fn provisional_notes(&self, t: TrackId) -> Vec<NoteKey> {
        let Some(take) = self.roll_rec.take.as_ref().filter(|k| k.track == t && k.stopping.is_none()) else { return Vec::new() };
        if take.began.is_none() {
            return Vec::new();
        }
        let app = self.audition.port();
        let channel = self.studio.audition_channel(t).saturating_sub(1);
        let input = self.settings_of(t).midi_in;
        let ports = self.audition.feed().ports();
        let picked = midi_rec::pick(&take.events, app, channel, |p| match input.as_deref() {
            None => true,
            Some("") => false,
            Some(d) => ports.name(p) == Some(d),
        });
        let now = self.studio.ticks_at(self.timeline_now());
        let end = match self.studio.loop_hold {
            Some((_, b)) if b < THROUGH_END => self.studio.ticks_at(b),
            Some(_) => i64::MAX / 8,
            None => self.studio.total_ticks(),
        };
        // As live input sounds: through the track's snap and the chord it follows.
        let heard = self.roll_sound(t).map(|m| m.weak);
        provisional(&picked, |at| self.studio.ticks_at(at), (now, end), heard.as_ref())
    }

    /// The helper's words and how far the take is along (see `record::Progress`).
    pub(super) fn roll_take_status(&self) -> Option<(String, super::record::Progress)> {
        use super::record::Progress;
        let take = self.roll_rec.take.as_ref()?;
        if take.stopping.is_some() {
            return Some(("keeping the take".into(), Progress::Recording(None)));
        }
        let Some(began) = take.began else {
            let (now, _) = self.heard_now();
            let beat = self.studio.samples_at(self.studio.ticks_per_beat()).max(1);
            let left = ((take.start - now).max(0) + beat - 1) / beat;
            let waited = ((now - take.armed) as f32 / (take.start - take.armed).max(1) as f32).clamp(0.0, 1.0);
            return Some((format!("recording in {left} {}", if left == 1 { "beat" } else { "beats" }), Progress::Waiting(waited)));
        };
        let at = self.timeline_now();
        Some(match (take.rec.through, take.rec.bars) {
            (true, Some(n)) => {
                let done = ((at - began) / take.bar.max(1)).clamp(0, i64::from(n) - 1) + 1;
                let part = ((at - began) as f32 / (i64::from(n) * take.bar).max(1) as f32).clamp(0.0, 1.0);
                (format!("recording · bar {done} of {n} · space stops"), Progress::Recording(Some(part)))
            }
            (true, None) => (format!("recording · bar {} · space stops", (at - began) / take.bar.max(1) + 1), Progress::Recording(None)),
            (false, _) => ("recording in a loop · each round adds · space stops".into(), Progress::Recording(None)),
        })
    }
}

impl Tangents {
    /// The recording helper of piano roll instrument `t`, under its header, two rows: the
    /// count-in and the click, the loop window or play through with its bars; then add or
    /// replace, snap, start, and the take's words. Under them the count-in or the take's bar.
    pub(super) fn roll_rec_helper(&self, t: TrackId) -> Element<'_, Message> {
        use super::audio_view::{HELPER_GAP, HELPER_H, HELPER_PAD, HELPER_ROW_H, label, progress_bar};
        use RollRecMsg as R;
        let id = t.0;
        let rec = self.midi_rec_of(t);
        let busy = self.roll_rec.take.is_some();
        let m = Message::RollRec;
        let color = crate::ui::theme::track_ink(self.roll_color(t));
        let toggle = |words: &'static str, on: bool, r: R| controls::toggle_in(words, on, color, Some(m(r)));
        let wait = controls::stepper(bars_text(f64::from(rec.wait)), 46.0, Some(m(R::Wait(id, false))), Some(m(R::Wait(id, true))));
        let how = controls::group(vec![
            ("loop".into(), !rec.through, rec.through.then(|| m(R::Through(id)))),
            ("play through".into(), rec.through, (!rec.through).then(|| m(R::Through(id)))),
        ]);
        let whole = if rec.through { "until stopped" } else { "arrangement" };
        let fixed = rec.bars.is_some();
        let length = controls::group(vec![
            ("bars".into(), fixed, (!fixed).then(|| m(R::Length(id)))),
            (whole.into(), !fixed, fixed.then(|| m(R::Length(id)))),
        ]);
        let mut first = row![label("count in"), wait, toggle("click", rec.click, R::Click(id)), how, length].spacing(8).align_y(Alignment::Center);
        if let Some(b) = rec.bars {
            first = first.push(controls::stepper(bars_text(f64::from(b)), 46.0, Some(m(R::Bars(id, false))), Some(m(R::Bars(id, true)))));
        }
        let mode = controls::group(vec![
            ("add".into(), !rec.replace, rec.replace.then(|| m(R::Replace(id)))),
            ("replace".into(), rec.replace, (!rec.replace).then(|| m(R::Replace(id)))),
        ]);
        let start = button(
            row![icon(Icon::Record, 12.0, theme::rec()), text(if busy { "recording" } else { "start" }).size(theme::CAPTION)]
                .spacing(6)
                .align_y(Alignment::Center),
        )
        .padding([2, 10])
        .style(theme::pill_primary);
        let start = if busy { start } else { start.on_press(m(R::Start(id))) };
        let status = self.roll_take_status();
        let words = match &status {
            Some((w, _)) => text(w.clone()).size(theme::CAPTION).color(theme::text()),
            None => text(self.roll_rec.note.clone().unwrap_or_else(|| "space stops a take · esc cancels".into()))
                .size(theme::CAPTION)
                .color(theme::text_faint()),
        };
        let words = container(words.wrapping(text::Wrapping::None)).width(Length::Fill).clip(true);
        let second = row![label("notes"), mode, toggle("snap", rec.snap, R::Snap(id)), start, words]
            .spacing(12)
            .align_y(Alignment::Center)
            .height(HELPER_ROW_H);
        let body = column![first.height(HELPER_ROW_H), second, progress_bar(status.map(|s| s.1))]
            .spacing(HELPER_GAP)
            .padding([HELPER_PAD, 10.0])
            .width(Length::Fill);
        container(body).height(HELPER_H).width(Length::Fill).clip(true).style(theme::card).into()
    }
}

/// The rec button's message.
/// Notes from a take's events (see [`Tangents::provisional_notes`]): `ticks` places a moment,
/// `(now, end)` are where the timeline is and where the take's window ends.
pub fn provisional(events: &[MidiTakeEvent], ticks: impl Fn(i64) -> i64, (now, end): (i64, i64), snap: Option<&[u8; 128]>) -> Vec<NoteKey> {
    let mut out = Vec::new();
    let mut down: Vec<(u8, u8, i64)> = Vec::new();
    for e in events {
        let (kind, key) = (e.status & 0xF0, e.data1 & 0x7F);
        let id = e.device ^ (e.status & 0x0F) << 4;
        if kind == 0x90 && e.data2 > 0 {
            down.retain(|d| (d.0, d.1) != (id, key));
            down.push((id, key, ticks(e.at)));
        } else if matches!(kind, 0x80 | 0x90)
            && let Some(i) = down.iter().position(|d| (d.0, d.1) == (id, key))
        {
            let (_, _, start) = down.remove(i);
            let stop = ticks(e.at);
            out.push((key, start, if stop > start { stop } else { end }));
        }
    }
    for (_, key, start) in down {
        out.push((key, start, if now > start { now } else { end }));
    }
    out.into_iter()
        .map(|(key, start, stop)| NoteKey { pitch: snap.map_or(key, |m| m[usize::from(key)]), start: start.max(0), length: (stop - start).max(1) })
        .collect()
}

pub fn toggle(t: u64) -> Message {
    Message::RollRec(RollRecMsg::Toggle(t))
}

#[cfg(test)]
mod tests;
