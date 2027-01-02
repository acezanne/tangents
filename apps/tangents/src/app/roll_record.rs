//! Recording MIDI into a piano roll instrument, as an audio track records (see `app::rec_lane`):
//! its rec button records at once (playback starting if it was stopped) and opens a helper
//! under its header: the input and add or replace, and under them the take's lane, a squeezed
//! piano roll of what is played against the beat. Replacing, the track's notes are muted while
//! it records; adding (an overdub), they keep playing. Space, the rec button again or a press in
//! the lane's marks stops it; a piece of it is picked (the whole bars played, to begin with) and
//! loops against the arrangement at once; ✓ keeps it, ✕ (or esc) throws it away.
//!
//! - Replacing, the piece becomes the track's part: as long as the piece, its start sounding
//!   where it was played, or at the top where it is longer than the arrangement (see
//!   `model::rec_take::replaced`; as long as the arrangement and on its start, plain notes).
//! - Adding, a piece longer than the track's part (or its notes, the arrangement long) makes the
//!   part that long, the part repeated into it; as long or shorter, it is merged in where it was
//!   played, repeated across the part or once (the lane's "repeat"; see
//!   `model::rec_take::overdub`).
//!
//! The notes keep the timing they were played with, or snap to the grid "quantize" says as the
//! piece is placed (the lane shows them as played, and another choice places it again). Snapping to the scale or
//! the chord, the track keeps the pitches heard. Its chord role is for playback only: following the
//! chords, it plays the take moved to them as it does any note. The events are the engine's record pass
//! (`MidiFeed::begin_pass` → `capture_midi` on the audio thread → `take_recorded`), stamped
//! with where the timeline was and marked where the loop went round, so the take runs straight
//! on while the arrangement loops under it. The track takes its MIDI input's devices and the
//! computer keyboard (see `crate::midi_rec::pick`); the sustain pedal lengthens the notes, and no
//! controller is kept. Or, chosen as its input, the notes heard in the audio input (see
//! `app::sing`): the lane, the picks and what is kept are the same.

use super::{Message, Tangents};
use crate::midi_rec;
use crate::model::autoauto::Region;
use crate::model::notes::NoteKey;
use crate::model::rec_take;
use crate::model::settings::{self, MidiRec};
use crate::ui::controls;
use crate::ui::theme;
use crate::ui::theme::Typeset as _;
use iced::widget::{column, container, row, text};
use iced::{Alignment, Element, Length};
use soundcraft_engine::io::MidiTakeEvent;
use soundcraft_engine::model::TrackId;
use soundcraft_playback::midi::RecordedMidi;
use std::path::PathBuf;
use std::time::{Duration, Instant};

/// How long a stopped take waits for the audio thread to say it has written everything down.
pub(super) const CAPTURE_WAIT: Duration = Duration::from_millis(300);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RollRecMsg {
    /// The rec button: records at once; recording, stops; stopped, keeps the piece picked.
    Toggle(u64),
    /// Add (true) or replace.
    Add(u64, bool),
    /// What the take snaps to (see `settings::Quant`), one on (true) or back.
    Quantize(u64, bool),
    /// A drum track's timing: hard on the grid (true) or as played (see `app::drum_record`).
    Grid(u64, bool),
}

/// A take recording.
pub struct RollTake {
    pub track: TrackId,
    /// The timeline's sample where it began, and the loop's length (samples): the events' count
    /// goes on by that much each time the loop goes round.
    pub(super) start: i64,
    pub(super) wrap: i64,
    /// The events of the pass so far.
    pub(super) events: Vec<RecordedMidi>,
    /// Events the audio thread could not hand over.
    pub(super) uncollected: u64,
    /// Stopped: the pass's number, and when the wait for the audio thread gives up.
    stopping: Option<(u64, Instant)>,
    /// What live keys played through, from which sample of the straight count on (see
    /// `chords::Tangents::live_snap`): the take keeps the pitches heard.
    heard: Vec<(i64, Option<[u8; 128]>)>,
    /// What it was planned against (the bar, the arrangement): a change calls it off.
    plan: (i64, i64),
}

impl RollTake {
    /// The pitch key `key`, struck at `at` (the straight count), was heard at.
    fn pitch_heard(&self, at: i64, key: u8) -> u8 {
        let map = self.heard.iter().rev().find(|h| h.0 <= at).or(self.heard.first()).and_then(|h| h.1.as_ref());
        map.map_or(key, |m| m[usize::from(key & 0x7F)])
    }
}

/// The recording side of the piano roll instruments.
#[derive(Default)]
pub struct RollRec {
    /// The track whose helper is open.
    pub open: Option<TrackId>,
    pub take: Option<RollTake>,
    /// A quiet word in the helper: why a take did not start.
    pub note: Option<String>,
    /// A take to start from another input once the last one's pass is written down, and when the
    /// wait for the audio thread gives up (see `app::sing`).
    pub(super) again: Option<(TrackId, Instant)>,
    /// Tests: the pass's events come from here, and the timeline's position (none: the
    /// player's).
    pub test_events: Option<Vec<RecordedMidi>>,
    pub test_position: Option<i64>,
    /// A drum track's side (see `app::drum_record`).
    pub drum: super::drum_record::DrumRec,
}

impl Tangents {
    /// Piano roll instrument `t`'s recording settings.
    pub(super) fn midi_rec_of(&self, t: TrackId) -> MidiRec {
        self.settings_of(t).midi_rec.unwrap_or_default()
    }

    /// Changes `t`'s recording settings (saved, not an undo step).
    pub(super) fn set_midi_rec(&mut self, t: TrackId, f: impl FnOnce(&mut MidiRec)) {
        let mut s = self.settings_of(t);
        let mut r = s.midi_rec.unwrap_or_default();
        f(&mut r);
        s.midi_rec = (r != MidiRec::default()).then_some(r);
        let mut all = self.projects.meta.tracks.clone();
        crate::model::settings::put(&mut all, t.0, s);
        self.projects.set_tracks(all);
    }

    pub(super) fn roll_record(&mut self, m: RollRecMsg) {
        match m {
            RollRecMsg::Toggle(t) => self.rec_button(TrackId(t), true),
            RollRecMsg::Add(t, add) if self.is_drum_track(TrackId(t)) => {
                self.set_midi_rec(TrackId(t), |r| r.drum_replace = !add);
                self.rec_lane_add(TrackId(t), add);
            }
            RollRecMsg::Add(t, add) => {
                self.set_midi_rec(TrackId(t), |r| r.add = add);
                self.rec_lane_add(TrackId(t), add);
            }
            RollRecMsg::Quantize(t, up) => {
                self.set_midi_rec(TrackId(t), |r| r.quantize = r.quantize.stepped(up).unwrap_or(r.quantize));
                self.rec_lane_again(TrackId(t));
            }
            RollRecMsg::Grid(t, grid) => {
                self.set_midi_rec(TrackId(t), |r| r.drum_grid = grid);
                self.drum_timing_changed(TrackId(t));
            }
        }
    }

    /// What a take is planned against: a change calls it off.
    fn roll_plan(&self) -> (i64, i64) {
        (self.studio.samples_at(self.studio.ticks_per_bar()), self.studio.total_ticks())
    }

    /// Where the timeline is now.
    pub(super) fn timeline_now(&self) -> i64 {
        self.roll_rec.test_position.unwrap_or_else(|| self.player.position())
    }

    /// Piano roll instrument `t`'s part as an overdub sees it: how long it goes round, where
    /// its window starts in the clip, and the song tick its start sounds on (no part: the
    /// arrangement, from its start).
    pub(super) fn roll_period(&self, t: TrackId) -> (i64, i64, i64) {
        match self.studio.parts.get(&t) {
            Some(p) => (p.window.max(1), p.from, p.anchor),
            None => (self.studio.total_ticks().max(1), 0, 0),
        }
    }

    /// A take on `t` starts now: the record pass begins, playback starting if stopped, the lane
    /// open (see `app::rec_lane`).
    pub(super) fn start_roll_take(&mut self, t: TrackId) -> Result<(), String> {
        if self.roll_rec.take.is_some() || self.rec.take.is_some() || self.rec.lane.is_some() {
            return Err("a take is on its way".into());
        }
        if self.audition.feed().pass_owed() {
            return Err("the last take is still being written down: try again".into());
        }
        let drums = self.is_drum_track(t);
        if drums {
            self.focus_drums(t);
        } else {
            self.edit_roll(t);
        }
        let sings = self.roll_sings(t);
        if sings {
            self.sing_take(t)?;
        }
        if !self.player.is_playing() && self.rec.fake_clock.is_none() {
            self.toggle_play();
        }
        // The pass runs from here.
        let feed = self.audition.feed();
        let mut stale = Vec::new();
        feed.take_recorded(&mut stale);
        feed.take_recorded_lost();
        feed.begin_pass();
        self.player.set_recording(true);
        let start = self.timeline_now();
        let (a, b) = if self.studio.looping { self.studio.lap_range() } else { self.studio.loop_range() };
        self.roll_rec.take = Some(RollTake { track: t, start, wrap: b - a, events: Vec::new(), uncollected: 0, stopping: None, heard: vec![(start, self.chords.maps.live_map(t))], plan: self.roll_plan() });
        self.roll_rec.note = None;
        let origin = self.studio.ticks_at(start) as f64 / soundcraft_time::TICKS_PER_QUARTER as f64;
        let add = if drums { !self.midi_rec_of(t).drum_replace } else { self.midi_rec_of(t).add };
        self.rec_lane_begin(t, true, origin, add);
        if sings {
            self.sing_take_at(0.0);
        }
        if drums {
            self.drum_take_began();
        }
        Ok(())
    }

    /// Recording stops: the audio thread is told, and the take goes to the lane once it has
    /// written everything down (or a moment later).
    pub(super) fn stop_roll_take(&mut self) {
        let Some(take) = &self.roll_rec.take else { return };
        if take.stopping.is_some() {
            return;
        }
        let pass = self.audition.feed().end_pass();
        self.player.end_recording(pass);
        let wait = if self.roll_rec.test_events.is_some() { Duration::ZERO } else { CAPTURE_WAIT };
        if let Some(take) = &mut self.roll_rec.take {
            take.stopping = Some((pass, Instant::now() + wait));
        }
        let end = self.rec_lane_beat();
        self.rec_lane_stopped(end);
    }

    /// The take called off: the pass ends, nothing is kept (the lane is the caller's).
    pub(super) fn cancel_roll_take(&mut self) {
        let Some(take) = self.roll_rec.take.take() else { return };
        self.sing_take_off();
        if take.stopping.is_none() {
            let pass = self.audition.feed().end_pass();
            self.player.end_recording(pass);
        }
    }

    /// The take's events (picked and sustained) as played notes on a straight count of samples,
    /// a key still down lasting until timeline sample `now` (on the same count).
    pub(super) fn take_played(&self, take: &RollTake, events: &[RecordedMidi], now: i64) -> (Vec<rec_take::Played>, usize) {
        let t = take.track;
        if self.roll_sings(t) {
            return (self.sing_played(take.start, now), 0);
        }
        let app = self.audition.port();
        let channel = self.studio.audition_channel(t).saturating_sub(1);
        let input = self.settings_of(t).midi_in;
        let ports = self.audition.feed().ports();
        let picked = midi_rec::pick(events, app, channel, |p| match input.as_deref() {
            None => true,
            Some("") => false,
            Some(d) => ports.name(p) == Some(d),
        });
        let gaps = picked.iter().filter(|e| e.status == MidiTakeEvent::LOST).count();
        (rec_take::played(&midi_rec::sustained(&picked), take.wrap, now), gaps)
    }

    /// Follows what live keys play through while the take runs. A chord came in at its beat or
    /// bar, a little before this tick saw it: from there.
    fn take_hears(&mut self) {
        let beat = self.rec_lane_beat();
        let spb = self.samples_per_beat().max(1.0);
        let ago = self.chord_came_in().map_or(0, |at| self.sec_free() - at);
        let Some(take) = &mut self.roll_rec.take else { return };
        let map = self.chords.maps.live_map(take.track);
        if take.heard.last().is_none_or(|l| l.1 != map) {
            let now = take.start + (beat * spb).round() as i64;
            let from = take.heard.last().map_or(take.start, |l| l.0);
            take.heard.push(((now - ago).max(from), map));
        }
    }

    /// Starts the take of `RollRec::again` when it may.
    pub(super) fn roll_take_again(&mut self) {
        let Some((t, until)) = self.roll_rec.again else { return };
        if self.roll_rec.open != Some(t) || self.roll_rec.take.is_some() {
            self.roll_rec.again = None;
            return;
        }
        let feed = self.audition.feed();
        if feed.pass_owed() {
            if Instant::now() < until {
                return;
            }
            // The audio thread never said (no device running).
            feed.forgive_passes();
        }
        self.roll_rec.again = None;
        self.roll_rec.note = self.start_roll_take(t).err();
    }

    /// Every tick: a take's events collected and shown in its lane, its stop and its handing over.
    pub(super) fn roll_rec_tick(&mut self) {
        self.roll_take_again();
        let Some(take) = &self.roll_rec.take else { return };
        if self.roll_plan() != take.plan {
            self.rec_lane_fail("the tempo or the arrangement changed: take cancelled");
            return;
        }
        let stopping = take.stopping;
        {
            let feed = std::sync::Arc::clone(self.audition.feed());
            if let Some(take) = &mut self.roll_rec.take {
                feed.take_recorded(&mut take.events);
                take.uncollected += u64::from(feed.take_recorded_lost());
            }
        }
        if let Some((pass, until)) = stopping {
            let feed = self.audition.feed();
            // (The audio input is later than the transport: its last notes waited for.)
            let in_now = feed.captured(pass) && !self.roll_rec.take.as_ref().is_some_and(|t| self.roll_sings(t.track));
            if in_now || Instant::now() >= until {
                let confirmed = feed.captured(pass);
                self.finish_roll_capture(confirmed);
            }
            return;
        }
        // The transport stopped some other way: the take ends there.
        if !self.player.is_playing() && self.rec.fake_clock.is_none() {
            self.stop_roll_take();
            return;
        }
        self.take_hears();
        let beat = self.rec_lane_beat();
        if self.roll_rec.take.as_ref().is_some_and(|t| self.roll_sings(t.track)) {
            self.sing_take_at(beat);
        }
        if self.roll_rec.take.as_ref().is_some_and(|t| self.is_drum_track(t.track)) {
            self.drum_capture_tick(beat);
            return;
        }
        let Some(take) = &self.roll_rec.take else { return };
        let spb = self.samples_per_beat().max(1.0);
        let now = take.start + (beat * spb).round() as i64;
        let (played, _) = self.take_played(take, &take.events, now);
        // Snapping, shown at the pitches heard.
        let notes = played.iter().map(|p| ((p.start - take.start) as f64 / spb, (p.end - take.start) as f64 / spb, take.pitch_heard(p.start, p.pitch))).collect();
        self.rec_lane_capture(beat, Some(notes));
    }

    /// The stopped take's notes to the lane.
    fn finish_roll_capture(&mut self, confirmed: bool) {
        let Some(mut take) = self.roll_rec.take.take() else { return };
        let feed = std::sync::Arc::clone(self.audition.feed());
        match self.roll_rec.test_events.take() {
            Some(events) => take.events = events,
            None => {
                feed.take_recorded(&mut take.events);
                take.uncollected += u64::from(feed.take_recorded_lost());
            }
        }
        if !confirmed {
            // The audio thread never said (no device running): the next pass need not wait.
            feed.forgive_passes();
        }
        if self.is_drum_track(take.track) {
            self.finish_drum_capture(&take, confirmed);
            return;
        }
        self.sing_take_ends();
        let spb = self.samples_per_beat().max(1.0);
        let end = self.rec.lane.as_ref().map_or(0.0, |l| l.cap.end());
        let (played, gaps) = self.take_played(&take, &take.events, take.start + (end * spb).round() as i64);
        self.sing_take_off();
        let ticks = |s: i64| self.studio.ticks_at(s);
        let mut notes: Vec<(NoteKey, u8)> =
            played.iter().map(|p| (NoteKey { pitch: take.pitch_heard(p.start, p.pitch), start: ticks(p.start), length: (ticks(p.end) - ticks(p.start)).max(1) }, p.velocity)).collect();
        // Snapping, the track keeps what was heard: keys that sounded as one pitch are one note.
        if take.heard.iter().any(|h| h.1.is_some()) {
            notes = super::roll_tracks::merged(notes);
        }
        let incomplete = gaps > 0 || take.uncollected > 0 || !confirmed;
        let tpq = soundcraft_time::TICKS_PER_QUARTER as f64;
        let origin = self.rec.lane.as_ref().map_or(0.0, |l| l.cap.origin);
        let shown = notes.iter().map(|(k, _)| (k.start as f64 / tpq - origin, k.end() as f64 / tpq - origin, k.pitch)).collect();
        self.rec_lane_roll(notes, shown, incomplete);
    }

    /// The piece `r` (capture beats) of the lane's take kept on its track (see the module
    /// notes): one undo step.
    pub(super) fn place_roll_selection(&mut self, r: Region) -> Result<Vec<PathBuf>, String> {
        let lane = self.rec.lane.as_ref().ok_or("no take")?;
        let t = lane.track;
        let tpq = soundcraft_time::TICKS_PER_QUARTER as f64;
        let s0 = ((lane.cap.origin + r.from) * tpq).round() as i64;
        let l = (r.beats() * tpq).round().max(1.0) as i64;
        let early = (rec_take::EARLY * self.studio.ticks_per_bar() as f64).round() as i64;
        let mut new = rec_take::in_selection(&lane.played, s0, l, early);
        // Heard in a loop region's later round: back where it sounded.
        let by = lane.folded_by(s0);
        new.iter_mut().for_each(|(n, _)| n.start += by);
        let s0 = s0 + by;
        let (add, repeat) = (lane.add, self.rec_repeat());
        let clip = self.studio.roll_tracks().into_iter().find(|i| i.track == t).ok_or("the piano roll instrument is gone")?.clip;
        let total = self.studio.total_ticks();
        let had = self.studio.parts.get(&t).copied();
        let (p, from, anchor) = self.roll_period(t);
        let all = self.studio.hand_notes_of(clip);
        // A warped track's are written where they sound as they were played: found where the clip
        // plays them (an overdub's in its part's window, else a part's or an arrangement of its own).
        let over = add && l <= p;
        let (base, window) = if over { (from + (s0 - anchor).rem_euclid(p), (from, from + p)) } else { (0, (0, l)) };
        self.unwarp(t, &mut new, (s0, l), (base, window));
        if let Some(g) = self.midi_rec_of(t).quantize.grid(self.grid_of(t)) {
            new = rec_take::quantized(&new, g.steps_in(self.studio.ticks_per_bar()));
        }
        let as_part = |s: &rec_take::Shaped| (s.len != total || s.anchor != 0).then_some(settings::Part { len: s.len, from: 0, window: s.len, anchor: s.anchor });
        // (The part, the notes going, the notes coming.)
        let (part, gone, notes) = if !add {
            let s = rec_take::replaced(&new, s0, l, total);
            (as_part(&s), all.iter().map(|n| n.0).collect::<Vec<_>>(), s.notes)
        } else {
            let window: Vec<(NoteKey, u8)> = all.iter().filter(|(n, _)| n.start >= from && n.start < from + p).copied().collect();
            let old: Vec<(NoteKey, u8)> = window.iter().map(|(n, v)| (NoteKey { start: n.start - from, ..*n }, *v)).collect();
            let s = rec_take::overdub(&old, p, anchor, &new, (s0, l), total, repeat);
            if l > p {
                (as_part(&s), all.iter().map(|n| n.0).collect(), s.notes)
            } else {
                let notes = s.notes.iter().map(|(n, v)| (NoteKey { start: n.start + from, ..*n }, *v)).collect();
                (had, window.iter().map(|n| n.0).collect(), notes)
            }
        };
        let key = self.studio.gesture("record");
        let res = (|| -> Result<(), String> {
            let (s, k) = (&mut self.studio, key.as_str());
            if part != had {
                s.hold_part(k, t, part)?;
            }
            s.delete_hand_notes(k, clip, &gone)?;
            s.add_hand_notes(k, clip, &notes)?;
            self.rerender(&key)?;
            // The part as the settings say (an undo step with the notes); a take kept the old
            // way goes (see `roll_take`).
            let mut all = self.projects.meta.tracks.clone();
            let mut st = settings::of(&all, t.0);
            if st.part == part && st.take.is_none() {
                return Ok(());
            }
            st.part = part;
            st.take = None;
            settings::put(&mut all, t.0, st);
            self.projects.set_tracks(all);
            let mark = self.new_mark();
            self.mark_settings(&key, mark)
        })();
        self.studio.end_gesture();
        res?;
        self.sync();
        Ok(Vec::new())
    }

    /// Notes `new` as played (song ticks, of the selection `l` long from `s0`) moved to where track
    /// `t`'s time warp puts them back: `base` is where the selection's start falls in the clip,
    /// within the `window` that plays. As they are without a warp.
    fn unwarp(&self, t: TrackId, new: &mut [(NoteKey, u8)], (s0, l): (i64, i64), (base, (a, b)): (i64, (i64, i64))) {
        let g = self.studio.groove(t);
        if g.warp.is_none() {
            return;
        }
        for (n, _) in new {
            let at = a + (base + (n.start - s0).rem_euclid(l) - a).rem_euclid(b - a);
            let end = at + n.length;
            let start = g.written(None, at).clamp(a, b - 1);
            let stop = if end < b { g.written(None, end) } else { end };
            n.start += start - at;
            n.length = (stop - start).max(1);
        }
    }

    /// Track `t`'s take so far, faintly in its lane where it lands in the arrangement's loop.
    pub(super) fn provisional_notes(&self, t: TrackId) -> Vec<NoteKey> {
        let Some(l) = self.rec.lane.as_ref().filter(|l| l.roll && l.track == t && l.capturing()) else { return Vec::new() };
        let tpq = soundcraft_time::TICKS_PER_QUARTER as f64;
        let total = self.studio.total_ticks().max(1);
        l.notes
            .iter()
            .map(|&(a, b, pitch)| {
                let start = ((l.cap.origin + a) * tpq).round() as i64;
                let start = start + l.folded_by(start);
                NoteKey { pitch, start: start.rem_euclid(total), length: (((b - a) * tpq).round() as i64).max(1) }
            })
            .collect()
    }
}

impl Tangents {
    /// The height of instrument track `t`'s recording helper: a row more while it hears the audio
    /// input.
    pub(super) fn roll_helper_h(&self, t: TrackId) -> f32 {
        use super::audio_view::{HELPER_GAP, HELPER_H, HELPER_ROW_H};
        HELPER_H + if self.roll_sings(t) { HELPER_ROW_H + HELPER_GAP } else { 0.0 }
    }

    /// The recording helper of piano roll instrument `t`, under its header: the input and add
    /// or replace with the take's words, then the take's lane.
    pub(super) fn roll_rec_helper(&self, t: TrackId) -> Element<'_, Message> {
        use super::audio_view::{HELPER_GAP, HELPER_PAD, HELPER_ROW_H, label};
        let id = t.0;
        let add = self.midi_rec_of(t).add;
        let m = |a: bool| Message::RollRec(RollRecMsg::Add(id, a));
        let mode = controls::group(vec![("replace".into(), !add, add.then(|| m(false))), ("add".into(), add, (!add).then(|| m(true)))]);
        let mode = crate::ui::audio_header::tip(mode, "replace mutes the track's notes while it records; add keeps them playing and merges the take in");
        let words = self.rec_words(t, self.roll_rec.note.as_deref());
        let q = self.midi_rec_of(t).quantize;
        let to = |up: bool| q.stepped(up).map(|_| Message::RollRec(RollRecMsg::Quantize(id, up)));
        let quantize = controls::stepper(q.label(), 40.0, to(false), to(true));
        let quantize = crate::ui::audio_header::tip(quantize, "what the take's notes snap to: nothing, the track's grid, or a grid of its own");
        let quantize = row![text("quantize").type_size(theme::CAPTION).color(theme::text_dim()), quantize].spacing(4).align_y(Alignment::Center);
        let first = row![label("input"), self.input_chooser(t, true), mode, quantize, words].spacing(12).align_y(Alignment::Center).height(HELPER_ROW_H);
        let sung = self.roll_sings(t).then(|| self.sing_row(t, theme::track_ink(self.roll_color(t))));
        let body = column![first].push(sung).push(self.rec_lane_view(t)).spacing(HELPER_GAP).padding([HELPER_PAD, 10.0]).width(Length::Fill);
        container(body).height(self.roll_helper_h(t)).width(Length::Fill).clip(true).style(theme::secondary_card).into()
    }
}

/// The rec button's message.
pub fn toggle(t: u64) -> Message {
    Message::RollRec(RollRecMsg::Toggle(t))
}

#[cfg(test)]
mod tests;
