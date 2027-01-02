//! A take's lane, the auto-automate way (see `app::autoauto`): an audio track's or a piano
//! roll instrument's take records into a little oscilloscope lane in the track's recording
//! helper, under its input row, as wide as the track's lane. The arithmetic is
//! `model::rec_take` (and `model::autoauto` for the raster and the picks), the drawing
//! `ui::scope_lane`; recording itself is `app::record` (audio) and `app::roll_record` (MIDI).
//!
//! **Recording.** The rec button starts a take at once (playback starts if it was stopped). The
//! track's own content is muted meanwhile (stopped, see `track_stops`: not an undo step), except
//! for a piano roll overdub ("add"), which keeps playing. The take runs straight on while the
//! arrangement loops under it; the lane draws it as it comes in (the audio's peaks, or the notes
//! as thin bars, their pitches fitted to what was played), beats along its top edge, bars along
//! its bottom, the whole take always across the lane (it compresses leftwards as time passes).
//!
//! **Stopping.** Space, the rec button, or a press in the lane (which then picks at once). The
//! take is then the lane's: a pick is made (the last complete cycle of the arrangement, where it
//! is longer than a bar and one was recorded, see `model::rec_take::last_cycle`; else, and on a
//! drum track, whose passes add up, the whole bars played, see `default_pick`) and sounds at once, looping against the arrangement; a
//! press or drag in the upper half picks beats, in the lower half bars; the handles resize it
//! (alt: freely), its body moves it; each change is heard when the pointer lets go. A piano roll
//! overdub shorter than the track's part shows "repeat" beside ✓ and ✕: across the part (the
//! default where the pick divides it, remembered app-wide) or once, where it was played.
//!
//! The cycle is marked while the take still records: enter stops it there and keeps that cycle at
//! once. Thin accent lines show where the arrangement went round.
//!
//! **The preview is the edit.** What sounds is the take placed on the track as ✓ would keep it,
//! one undo step, taken back (and the next one placed) whenever the pick changes. ✓ (enter, or
//! the rec button) keeps it as it is; ✕ (esc) takes it back: the track plays as before. Any other
//! edit meanwhile keeps it and closes the lane; an undo of it throws it away.

use crate::ui::theme::Typeset as _;
use super::{Message, Tangents};
use crate::model::autoauto::{self as aa, Capture, Region, Unwrap};
use crate::model::notes::NoteKey;
use crate::model::rec_take;
use crate::ui::icons::{Icon, icon};
use crate::ui::scope_lane::{self, Body, Lane, LaneInput};
use crate::ui::theme;
use iced::widget::{button, container, row, text, tooltip};
use iced::{Alignment, Element, Length};
use soundcraft_engine::model::TrackId;
use std::path::PathBuf;
use std::time::{Duration, Instant};

/// The lane's height.
pub const LANE_H: f32 = 72.0;
/// The ease of the time axis' rescaling (seconds), and the lane's fade in.
const EASE: f64 = 0.12;
pub(super) const OPEN: Duration = Duration::from_millis(180);
/// The repeat switch's width, when it shows.
const REPEAT_W: f32 = 62.0;

#[derive(Debug, Clone)]
pub enum RecLaneMsg {
    Lane(LaneInput),
    Keep,
    Discard,
    Repeat,
}

/// Where a take is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stage {
    Capturing,
    /// Stopped, its last input on its way.
    Stopping,
    /// Its piece picked (or being picked) and previewed.
    Picking,
}

/// An audio take as it came in.
pub struct Captured {
    /// Its channels at `rate`.
    pub channels: Vec<Vec<f32>>,
    pub rate: u32,
    /// The free-clock sample of its first frame, and of the take's start (capture beat 0).
    pub first: i64,
    pub start: i64,
    pub gain: f32,
    /// A multitrack take's input channels (a file each).
    pub multi: Option<Vec<usize>>,
    /// Where its files go.
    pub dir: PathBuf,
    /// Trouble the recorder had.
    pub problem: Option<String>,
}

/// A take's lane (see the module notes).
pub struct RecLane {
    pub track: TrackId,
    /// A piano roll's take (else an audio track's), and whether it is added to the notes.
    pub roll: bool,
    pub add: bool,
    /// A drum track's take (a MIDI take, `roll` too; see `app::drum_record`): its notes are
    /// hits on rows, its pick folds onto the grid, and adding or replacing it never mutes the
    /// track (a preview session plays the take's earlier passes instead).
    pub drums: bool,
    /// The raster, the picks' room and where the take is (its end), as auto-automate's.
    pub cap: Capture,
    pub stage: Stage,
    pub region: Option<Region>,
    /// The region is the cycle offered, not one picked by hand; the round it is a cycle of (none:
    /// the loop is off).
    pub offered: bool,
    pub lap: Option<rec_take::Lap>,
    /// Kept as soon as its last input is in (enter while it recorded).
    keep_when_in: bool,
    /// What is drawn: an audio take's peaks (beat, 0…1), a piano roll take's notes (start, end,
    /// pitch), capture beats.
    pub wave: Vec<(f64, f32)>,
    pub notes: Vec<(f64, f64, u8)>,
    /// A piano roll take's notes, on the song's ticks counted straight on.
    pub played: Vec<(NoteKey, u8)>,
    pub audio: Option<Captured>,
    /// Repeat chosen in this lane (none: the default, see [`Tangents::rec_repeat`]).
    pub repeat: Option<bool>,
    /// The track's part's length when the take began (ticks): what an overdub is added to.
    pub period: i64,
    /// Session samples a beat.
    pub spb: f64,
    /// The track was stopped for the take (its content muted).
    pub muted: bool,
    /// The previewed pick's undo step (its serial) and its files.
    applied: Option<u64>,
    files: Vec<PathBuf>,
    /// The pick changed since it was placed.
    pub(super) dirty: bool,
    /// What ✓ says it kept, and a word about the take (input lost, the recorder's trouble).
    kept: Option<String>,
    pub warning: Option<String>,
    /// Driven from the phone (see `app::phone::rec`): stopped there, it is kept as soon as it is
    /// in; kept or thrown away, the helper stays open for the next take.
    pub phone: bool,
    /// A loop played on the mobile canvas, tried (see `app::phone::mobile_canvas`): the lane is the
    /// phone's, no helper shows it here; it is only ever picked.
    pub phone_loop: Option<super::phone::mobile_canvas::Loop>,
    pub span: (f64, f64),
    eased: Instant,
    pub(super) opened: Instant,
    pub head: Option<f64>,
    song: Unwrap,
    /// The loop region the transport went round as it was recorded (song beats, see
    /// `app::loop_region`): what came in after its first round belongs back in it.
    fold: Option<(f64, f64)>,
    drag_from: Option<Region>,
}

impl RecLane {
    /// What to add to `tick` (song ticks counted straight on) for where it was heard: 0, but in
    /// a loop region's later rounds.
    pub fn folded_by(&self, tick: i64) -> i64 {
        let Some((a, b)) = self.fold else { return 0 };
        let tpq = soundcraft_time::TICKS_PER_QUARTER as f64;
        (crate::model::region::fold(tick as f64, (a * tpq, b * tpq)) - tick as f64).round() as i64
    }

    pub fn capturing(&self) -> bool {
        self.stage == Stage::Capturing
    }

    /// The last complete cycle recorded, for a take that offers it.
    fn cycle(&self) -> Option<Region> {
        // (A drum track's passes are layers, a phone keeps all it recorded.)
        let lap = self.lap.filter(|_| !self.drums && !self.phone)?;
        let notes: Vec<(f64, f64)> = self.notes.iter().map(|n| (n.0, n.1)).collect();
        rec_take::last_cycle(&self.cap, lap, self.roll.then_some(notes.as_slice()))
    }

    /// "ROLLING"'s reel angle while the take records (see `ui::rolling`); none after.
    pub fn rolling(&self, now: Instant) -> Option<f32> {
        self.capturing().then(|| crate::ui::rolling::angle(now.saturating_duration_since(self.opened)))
    }
}

/// A piece's length as words: "2 bars", "6 beats".
fn length_words(r: Region, bar: f64) -> String {
    let bars = r.beats() / bar;
    if (bars - bars.round()).abs() < 1e-9 && bars >= 1.0 {
        let n = bars.round() as i64;
        if n == 1 { "1 bar".into() } else { format!("{n} bars") }
    } else {
        aa::beats_text(r.beats())
    }
}

impl Tangents {
    /// The recording lane's pick, kept at a press (see `quick_tool`).
    pub(super) fn rec_lane_pick(&self) -> Option<super::quick_tool::Pick> {
        self.rec.lane.as_ref().map(|l| (l.region, l.drag_from, l.dirty, None))
    }

    /// The recording lane's pick as kept (see `quick_tool`).
    pub(super) fn rec_lane_pick_back(&mut self, p: Option<super::quick_tool::Pick>) {
        if let (Some(l), Some((region, drag_from, dirty, _))) = (self.rec.lane.as_mut(), p) {
            (l.region, l.drag_from, l.dirty) = (region, drag_from, dirty);
        }
    }

    fn top_serial(&self) -> Option<u64> {
        self.studio.engine.stack_serials().0.last().copied()
    }

    /// The song's beat now on the timeline (within its loop).
    fn timeline_beat(&self) -> f64 {
        self.studio.ticks_at(self.timeline_now()) as f64 / soundcraft_time::TICKS_PER_QUARTER as f64
    }

    /// The rec button of track `t` (a piano roll's: `roll`): no take, one starts; this track's
    /// recording, it stops; stopped, its pick is kept. Another track's take: kept first if
    /// picked, else the button waits.
    pub(super) fn rec_button(&mut self, t: TrackId, roll: bool) {
        if let Some(l) = &self.rec.lane {
            let (mine, stage) = (l.track == t, l.stage);
            match (mine, stage) {
                (true, Stage::Capturing) => {
                    self.rec_lane_stop();
                    return;
                }
                (true, _) => {
                    self.rec_lane_keep();
                    return;
                }
                (false, Stage::Picking) => self.rec_lane_keep(),
                (false, _) => {
                    self.status = Some(("a take is recording on another track".into(), Instant::now()));
                    return;
                }
            }
            if self.rec.lane.is_some() {
                return;
            }
        }
        // A helper open without a take (it could not start): the button closes it.
        let open = if roll { self.roll_rec.open } else { self.rec.open };
        if open == Some(t) {
            self.rec_lane_close(None);
            return;
        }
        if roll {
            self.roll_rec.open = Some(t);
            self.roll_rec.note = None;
            if let Err(e) = self.start_roll_take(t) {
                self.roll_rec.note = Some(e);
            }
        } else {
            if let Some(o) = self.rec.open.take() {
                self.helper_closed(o);
            }
            self.helper_opens(t);
            self.rec.open = Some(t);
            self.rec.note = None;
            if let Err(e) = self.start_take(t) {
                self.rec.note = Some(e);
            }
            if self.rec_of(t).monitor {
                self.route_monitor(t);
            }
        }
    }

    /// A take on `t` began, its capture beat 0 on song beat `origin` (counted straight on).
    pub(super) fn rec_lane_begin(&mut self, t: TrackId, roll: bool, origin: f64, add: bool) {
        let now = Instant::now();
        let tpq = soundcraft_time::TICKS_PER_QUARTER as f64;
        let (bar, beat) = (self.studio.ticks_per_bar() as f64 / tpq, self.studio.ticks_per_beat() as f64 / tpq);
        let fold = self.studio.looped_region().map(|_| self.studio.lap_ticks()).map(|(a, b)| (a as f64 / tpq, b as f64 / tpq));
        // An audio take counts on the free clock: from the pass it began in.
        let origin = if fold.is_some() { origin.rem_euclid(self.arrangement_beats().max(1e-9)) } else { origin };
        let mut cap = Capture::new(1, [0.0; 2], origin, true, self.arrangement_beats(), bar, beat);
        cap.push(0.0, [0.0; 2]);
        let mut song = Unwrap::new(self.lap_beats());
        let _ = song.beats(self.timeline_beat());
        let span = cap.span();
        let drums = roll && self.is_drum_track(t);
        let (from, to) = fold.unwrap_or((0.0, self.arrangement_beats()));
        let lap = self.studio.looping.then_some(rec_take::Lap { from, len: to - from });
        let period = if drums { self.studio.total_ticks().max(1) } else if roll { self.roll_period(t).0 } else { 0 };
        self.rec.lane = Some(RecLane {
            track: t,
            roll,
            add: roll && add,
            drums,
            cap,
            stage: Stage::Capturing,
            region: None,
            offered: false,
            lap,
            keep_when_in: false,
            wave: Vec::new(),
            notes: Vec::new(),
            played: Vec::new(),
            audio: None,
            repeat: None,
            period,
            spb: self.samples_per_beat().max(1.0),
            muted: false,
            applied: None,
            files: Vec::new(),
            dirty: false,
            kept: None,
            fold,
            warning: None,
            phone: false,
            phone_loop: None,
            span,
            eased: now,
            opened: now,
            head: Some(0.0),
            song,
            drag_from: None,
        });
        if !(roll && add) && !drums {
            self.rec_lane_mute(true);
        }
    }

    /// The mobile canvas' loop `taken` tried on `t`: `len` ticks from song tick `from`, placed (in
    /// place of the one tried before) and heard.
    pub(super) fn rec_lane_try(&mut self, t: TrackId, taken: super::phone::mobile_canvas::Loop, from: i64, len: i64) {
        let tpq = soundcraft_time::TICKS_PER_QUARTER as f64;
        let origin = from as f64 / tpq;
        let played: Vec<(NoteKey, u8)> = taken
            .notes
            .iter()
            .map(|n| (NoteKey { pitch: n.pitch, start: from + n.from, length: (n.to - n.from).max(1) }, n.vel))
            .collect();
        if self.rec.lane.is_none() {
            self.rec_lane_begin(t, true, origin, true);
        }
        let Some(l) = &mut self.rec.lane else { return };
        let beats = len as f64 / tpq;
        l.cap = Capture::new(1, [0.0; 2], origin, true, l.cap.song, l.cap.bar, l.cap.beat);
        l.cap.push(0.0, [0.0; 2]);
        l.cap.push(beats, [0.0; 2]);
        l.stage = Stage::Picking;
        l.region = Some(Region { from: 0.0, to: beats, unit: l.cap.bar });
        l.notes = played.iter().map(|(n, _)| (n.start as f64 / tpq - origin, n.end() as f64 / tpq - origin, n.pitch)).collect();
        (l.played, l.repeat, l.fold) = (played, Some(true), None);
        l.phone_loop = Some(taken);
        l.dirty = true;
        self.rec_lane_apply();
    }

    /// Whether the lane's pick is on its track.
    pub(super) fn rec_lane_tried(&self) -> bool {
        self.rec.lane.as_ref().is_some_and(|l| l.applied.is_some())
    }

    /// The take's track muted (stopped) for the take, or back.
    pub(super) fn rec_lane_mute(&mut self, on: bool) {
        let playing = self.player.is_playing();
        let Some(l) = &self.rec.lane else { return };
        let t = l.track;
        if on && !l.muted && !self.studio.stopped(t) {
            self.studio.set_stopped(t, true, playing);
        } else if !on && l.muted {
            self.studio.play_now(t);
        } else {
            return;
        }
        if let Some(l) = &mut self.rec.lane {
            l.muted = on;
        }
    }

    /// Add or replace changed on `t`: a take on it follows (heard or muted; picked, placed again).
    pub(super) fn rec_lane_add(&mut self, t: TrackId, add: bool) {
        let Some(l) = self.rec.lane.as_mut().filter(|l| l.track == t && l.roll) else { return };
        if l.add == add {
            return;
        }
        l.add = add;
        match l.stage {
            Stage::Capturing if l.drums => self.drum_preview_due(),
            Stage::Capturing => self.rec_lane_mute(!add),
            Stage::Stopping => {}
            Stage::Picking => {
                l.dirty = true;
                self.rec_lane_apply();
            }
        }
    }

    /// Track `t`'s pick placed again, its settings changed.
    pub(super) fn rec_lane_again(&mut self, t: TrackId) {
        let Some(l) = self.rec.lane.as_mut().filter(|l| l.track == t && l.roll && l.stage == Stage::Picking) else { return };
        l.dirty = true;
        self.rec_lane_apply();
    }

    /// The capture's beat now (a piano roll's: the timeline's, counted on through its wraps).
    pub(super) fn rec_lane_beat(&mut self) -> f64 {
        let pos = self.timeline_beat();
        let Some(l) = &mut self.rec.lane else { return 0.0 };
        if !l.capturing() {
            return l.cap.end();
        }
        l.song.beats(pos) - l.cap.origin
    }

    /// The take is at `beat`; a piano roll's notes so far.
    pub(super) fn rec_lane_capture(&mut self, beat: f64, notes: Option<Vec<(f64, f64, u8)>>) {
        let Some(l) = self.rec.lane.as_mut().filter(|l| l.capturing()) else { return };
        if l.cap.push(beat, [0.0; 2]) {
            l.head = Some(beat);
        }
        if let Some(n) = notes {
            l.notes = n;
        }
        // The last cycle complete is offered while the take runs on.
        l.region = l.cycle();
        l.offered = l.region.is_some();
        if l.cap.full {
            self.rec_lane_stop();
        }
    }

    /// An audio take's peak `level` (0…1) at `beat`.
    pub(super) fn rec_lane_peak(&mut self, beat: f64, level: f32) {
        if let Some(l) = self.rec.lane.as_mut().filter(|l| l.capturing()) {
            l.wave.push((beat, level.clamp(0.0, 1.0)));
        }
        self.rec_lane_capture(beat, None);
    }

    /// Recording stops (space, the rec button, a press in the lane).
    fn rec_lane_stop(&mut self) {
        let roll = self.rec.lane.as_ref().is_some_and(|l| l.roll);
        if roll {
            self.stop_roll_take();
        } else {
            self.stop_take();
        }
    }

    /// Space: a take recording stops. Whether it took the key.
    pub(super) fn rec_lane_space(&mut self) -> bool {
        if !self.rec.lane.as_ref().is_some_and(RecLane::capturing) {
            return false;
        }
        self.rec_lane_stop();
        true
    }

    /// The take stopped at `end` (capture beats): it waits for its last input.
    pub(super) fn rec_lane_stopped(&mut self, end: f64) {
        let Some(l) = self.rec.lane.as_mut().filter(|l| l.capturing()) else { return };
        l.cap.push(end.max(l.cap.end()), [0.0; 2]);
        l.stage = Stage::Stopping;
        l.head = None;
    }

    /// The audio take is in.
    pub(super) fn rec_lane_audio(&mut self, c: Captured) {
        let session_rate = self.studio.engine.session().sample_rate.hz();
        let Some(l) = &mut self.rec.lane else { return };
        let per_beat = l.spb * f64::from(c.rate) / f64::from(session_rate.max(1));
        l.wave = rec_take::envelope(&c.channels, (c.first - c.start) as f64 / l.spb, per_beat, 32);
        l.warning = c.problem.clone();
        l.audio = Some(c);
        self.rec_lane_ready();
    }

    /// The piano roll take is in: its notes (song ticks) and as drawn.
    pub(super) fn rec_lane_roll(&mut self, played: Vec<(NoteKey, u8)>, shown: Vec<(f64, f64, u8)>, incomplete: bool) {
        let Some(l) = &mut self.rec.lane else { return };
        l.played = played;
        l.notes = shown;
        if incomplete {
            l.warning = Some("some input was lost: the take may lack notes".into());
        }
        self.rec_lane_ready();
    }

    /// The take is the lane's: its pick (the default unless one was made) placed and heard.
    fn rec_lane_ready(&mut self) {
        let Some(l) = &mut self.rec.lane else { return };
        l.stage = Stage::Picking;
        // (Offered again: all it recorded is in now.)
        if l.region.is_none() || l.offered {
            l.region = l.cycle();
            l.offered = l.region.is_some();
        }
        // Nothing played on a piano roll: nothing picked (a piece picked by hand still replaces).
        if l.region.is_none() && !(l.roll && l.notes.is_empty()) {
            let notes: Vec<(f64, f64)> = l.notes.iter().map(|n| (n.0, n.1)).collect();
            l.region = rec_take::default_pick(&l.cap, l.roll.then_some(notes.as_slice()));
        }
        l.dirty = l.region.is_some();
        let keep = l.phone || l.keep_when_in;
        self.rec_lane_apply();
        self.rec_lane_mute(false);
        if keep {
            self.rec_lane_keep();
        }
    }

    /// Whether a piano roll overdub's pick repeats across the part (see the module notes).
    pub(super) fn rec_repeat(&self) -> bool {
        let Some(l) = &self.rec.lane else { return false };
        let Some(r) = l.region else { return false };
        let len = (r.beats() * soundcraft_time::TICKS_PER_QUARTER as f64).round() as i64;
        l.repeat.unwrap_or(rec_take::repeats_by_default(len, l.period) && !self.look.prefs.overdub_once)
    }

    /// Whether the repeat switch applies: a piano roll overdub's pick shorter than the part.
    pub(super) fn repeat_shows(&self, l: &RecLane) -> bool {
        let Some(r) = l.region.filter(|_| l.roll && l.add && l.stage == Stage::Picking) else { return false };
        rec_take::repeat_applies((r.beats() * soundcraft_time::TICKS_PER_QUARTER as f64).round() as i64, l.period)
    }

    /// The pick placed on the track (the one placed before taken back): one undo step.
    pub(super) fn rec_lane_apply(&mut self) {
        let Some(l) = &self.rec.lane else { return };
        let (Some(r), Stage::Picking) = (l.region, l.stage) else { return };
        let (roll, drums, track) = (l.roll, l.drums, l.track);
        self.rec_lane_unapply();
        let before = self.top_serial();
        let taken = self.rec.lane.as_mut().and_then(|l| l.phone_loop.take_if(|p| p.canvas));
        let res = if let Some(p) = taken {
            let tpq = soundcraft_time::TICKS_PER_QUARTER as f64;
            let (from, len) = self.rec.lane.as_ref().map_or((0, 1), |l| ((l.cap.origin * tpq).round() as i64, (r.beats() * tpq).round() as i64));
            let res = self.place_phone_loop(track, &p, from, len);
            self.sync();
            if let Some(l) = &mut self.rec.lane {
                l.phone_loop = Some(p);
            }
            res.map(|()| Vec::new())
        } else if drums {
            self.place_drum_selection(r)
        } else if roll {
            self.place_roll_selection(r)
        } else {
            self.place_audio_selection(r)
        };
        let after = self.top_serial();
        let words = self.kept_words(r);
        let Some(l) = &mut self.rec.lane else { return };
        l.dirty = false;
        match res {
            Ok(files) => {
                l.applied = after.filter(|a| Some(*a) != before);
                l.files = files;
                l.kept = Some(words);
            }
            Err(e) => self.report(Err(e)),
        }
    }

    /// "kept 2 bars", "kept 5 notes".
    fn kept_words(&self, r: Region) -> String {
        let Some(l) = &self.rec.lane else { return String::new() };
        let words = if l.roll {
            let tpq = soundcraft_time::TICKS_PER_QUARTER as f64;
            let s0 = ((l.cap.origin + r.from) * tpq).round() as i64;
            let len = (r.beats() * tpq).round() as i64;
            let early = (rec_take::EARLY * self.studio.ticks_per_bar() as f64).round() as i64;
            let n = rec_take::in_selection(&l.played, s0, len, early).len();
            let (one, many) = if l.drums { ("hit", "hits") } else { ("note", "notes") };
            format!("kept {n} {}", if n == 1 { one } else { many })
        } else {
            format!("kept {}", length_words(r, l.cap.bar))
        };
        match &l.warning {
            Some(w) => format!("{words} ({w})"),
            None => words,
        }
    }

    /// The placed pick taken back, if it is still the last step (its files go).
    fn rec_lane_unapply(&mut self) {
        let Some(l) = &mut self.rec.lane else { return };
        let Some(serial) = l.applied.take() else { return };
        let files = std::mem::take(&mut l.files);
        if self.top_serial() != Some(serial) {
            return;
        }
        self.history(false);
        self.drop_redo();
        self.sync();
        for f in files {
            let _ = std::fs::remove_file(f);
        }
    }

    /// ✓: the pick placed as it is, the lane closed.
    pub(super) fn rec_lane_keep(&mut self) {
        let Some(l) = &self.rec.lane else { return };
        match (l.stage, l.region) {
            (Stage::Picking, Some(_)) => {}
            // Stopped but not in yet: kept as soon as it is.
            (Stage::Stopping, _) => {
                if let Some(l) = &mut self.rec.lane {
                    l.keep_when_in = true;
                }
                return;
            }
            _ => return,
        }
        if l.dirty || l.applied.is_none() {
            self.rec_lane_apply();
        }
        let Some(l) = &self.rec.lane else { return };
        if l.applied.is_none() {
            // It could not be placed (the status says why): the lane stays.
            return;
        }
        let words = l.kept.clone();
        // The track plays the take from now on, not its input.
        self.rec.heard_before = false;
        self.rec_lane_mute(false);
        self.rec_lane_close(words);
    }

    /// ✕: the take thrown away, the track as it was.
    pub(super) fn rec_lane_discard(&mut self) {
        let Some(l) = &self.rec.lane else { return };
        match l.stage {
            Stage::Capturing | Stage::Stopping if l.roll => self.cancel_roll_take(),
            Stage::Capturing | Stage::Stopping => self.cancel_take(),
            Stage::Picking => self.rec_lane_unapply(),
        }
        self.rec_lane_mute(false);
        self.rec_lane_close(Some("take thrown away".into()));
    }

    /// The take can go no further: thrown away, saying why.
    pub(in crate::app) fn rec_lane_fail(&mut self, why: &str) {
        if self.rec.lane.is_none() {
            self.cancel_take();
            self.cancel_roll_take();
            return;
        }
        self.rec_lane_discard();
        self.status = Some((why.to_string(), Instant::now()));
    }

    /// The lane and its helper closed (`note`: said in the status line). A take driven from
    /// the phone leaves the helper open, the note in it.
    fn rec_lane_close(&mut self, note: Option<String>) {
        let lane = self.rec.lane.take();
        if lane.as_ref().is_some_and(|l| l.phone && !l.roll) {
            self.rec.note = note;
            return;
        }
        if lane.as_ref().is_some_and(|l| l.phone_loop.is_some()) {
            // No helper is its: those open stay.
            self.status = note.map(|n| (n, Instant::now()));
            return;
        }
        let audio = self.rec.open.take();
        self.roll_rec.open = None;
        self.rec.note = None;
        self.roll_rec.note = None;
        if let Some(t) = audio {
            self.helper_closed(t);
        }
        if let Some(n) = note.filter(|_| lane.is_some()) {
            self.status = Some((n, Instant::now()));
        }
    }

    /// Each tick: the time axis eases to the take; picked, the loop's playhead follows the song,
    /// and another edit (or an undo of the pick's) closes the lane.
    pub(super) fn rec_lane_tick(&mut self) {
        let now = Instant::now();
        let playing = self.player.is_playing() || self.shot_play.is_some();
        let pos = self.timeline_beat();
        let top = self.top_serial();
        let Some(l) = &mut self.rec.lane else { return };
        let target = l.cap.span();
        let dt = now.saturating_duration_since(l.eased).as_secs_f64();
        let k = 1.0 - (-dt / EASE).exp();
        l.span = (l.span.0 + (target.0 - l.span.0) * k, l.span.1 + (target.1 - l.span.1) * k);
        l.eased = now;
        if l.stage != Stage::Picking {
            return;
        }
        let song = l.song.beats(pos);
        l.head = match l.region.filter(|_| playing) {
            Some(r) => Some(r.from + aa::loop_phase(&l.cap, r, song)),
            None => None,
        };
        if let Some(serial) = l.applied
            && top != Some(serial)
        {
            // Undone: thrown away; another edit after it: kept as it is.
            let undone = self.studio.engine.stack_serials().1.contains(&serial);
            self.rec_lane_mute(false);
            self.rec_lane_close(Some(if undone { "take undone".into() } else { "take kept".into() }));
        }
    }

    /// Whether the lane animates (frames wanted): recording (or its last input on its way),
    /// opening, its time axis still easing, or its pick heard looping while the song plays.
    /// Stopped and waiting for ✓ or ✕, nothing on it moves.
    pub(super) fn rec_lane_live(&self) -> bool {
        self.rec.lane.as_ref().is_some_and(|l| {
            l.stage != Stage::Picking
                || l.opened.elapsed() < OPEN
                || !l.cap.eased(l.span)
                || self.player.is_playing()
                || self.shot_play.is_some()
        })
    }

    /// Enter: a picked take kept; one still recording that has a cycle to offer stops and that is
    /// kept. Whether it took the key.
    pub(super) fn rec_lane_enter(&mut self) -> bool {
        if let Some(l) = self.rec.lane.as_mut().filter(|l| l.capturing() && l.offered) {
            l.keep_when_in = true;
            self.rec_lane_stop();
            return true;
        }
        if !self.rec.lane.as_ref().is_some_and(|l| l.stage == Stage::Picking) {
            return false;
        }
        self.rec_lane_keep();
        true
    }

    pub(super) fn rec_lane_msg(&mut self, m: RecLaneMsg) {
        match m {
            RecLaneMsg::Lane(input) => self.rec_lane_input(input),
            RecLaneMsg::Keep => self.rec_lane_keep(),
            RecLaneMsg::Discard => self.rec_lane_discard(),
            RecLaneMsg::Repeat => {
                let on = self.rec_repeat();
                if let Some(l) = &mut self.rec.lane {
                    l.repeat = Some(!on);
                    l.dirty = true;
                }
                self.look.prefs.overdub_once = on;
                self.save_look();
                self.rec_lane_apply();
            }
        }
    }

    fn rec_lane_input(&mut self, input: LaneInput) {
        let Some(l) = &self.rec.lane else { return };
        // A press while recording stops it (and picks).
        if l.capturing() && matches!(input, LaneInput::Pick { .. } | LaneInput::Grip { .. }) {
            self.rec_lane_stop();
        }
        let Some(l) = self.rec.lane.as_mut().filter(|l| !l.capturing()) else { return };
        match input {
            LaneInput::Hover(_) | LaneInput::Scroll(_) | LaneInput::Now | LaneInput::Idle(_) => {}
            LaneInput::Release => {
                l.drag_from = None;
                if l.dirty {
                    self.rec_lane_apply();
                }
            }
            LaneInput::Pick { a, b, bars } => {
                let unit = if bars { l.cap.bar } else { l.cap.beat };
                l.region = Some(aa::span_pick(&l.cap, a, b, unit));
                (l.offered, l.dirty) = (false, true);
            }
            LaneInput::Grip { grip, to, free } => {
                let Some(r) = l.region else { return };
                // The body moves from where it was when the drag began.
                let r = if grip == aa::Grip::Body { *l.drag_from.get_or_insert(r) } else { r };
                l.region = Some(aa::moved(&l.cap, r, grip, to, free));
                (l.offered, l.dirty) = (false, true);
            }
        }
    }

    // ---- the view ---------------------------------------------------------------------------

    /// The helper's words: `note` (why a take did not start), while no take's lane says more.
    pub(super) fn rec_words<'a>(&'a self, t: TrackId, note: Option<&str>) -> Element<'a, Message> {
        let busy = self.rec.lane.as_ref().is_some_and(|l| l.track == t);
        let words = if busy { "" } else { note.unwrap_or("") };
        let words = text(words.to_string()).type_size(theme::CAPTION).color(theme::text_faint());
        container(words.wrapping(text::Wrapping::None)).width(Length::Fill).clip(true).into()
    }

    /// The take's lane under the helper's input row, ✓ and ✕ at its right (and "repeat", where
    /// it applies). With no take (it could not start), a quiet empty field of the same height.
    pub(super) fn rec_lane_view(&self, t: TrackId) -> Element<'_, Message> {
        let Some(l) = self.rec.lane.as_ref().filter(|l| l.track == t) else {
            return container(text("")).height(LANE_H).width(Length::Fill).into();
        };
        let color = theme::track_ink(if l.drums {
            self.drum_color(t)
        } else if l.roll {
            self.roll_color(t)
        } else {
            self.audio_color(t)
        });
        let picking = l.stage == Stage::Picking;
        let hint = match (l.stage, l.region) {
            (Stage::Capturing, Some(_)) => Some("recording · enter keeps the last cycle · space stops · esc throws away".to_string()),
            (Stage::Capturing, _) => Some("recording · space stops · esc throws away".to_string()),
            (Stage::Stopping, _) => Some("…".to_string()),
            (Stage::Picking, Some(r)) => Some(length_words(r, l.cap.bar)),
            (Stage::Picking, None) if l.roll && l.notes.is_empty() => Some("nothing played · pick a piece to replace with silence".to_string()),
            (Stage::Picking, None) => Some("pick a piece".to_string()),
        };
        let open = (Instant::now().saturating_duration_since(l.opened).as_secs_f32() / OPEN.as_secs_f32()).clamp(0.0, 1.0);
        let lane = Lane {
            cap: &l.cap,
            body: if l.roll { Body::Notes(&l.notes) } else { Body::Wave(&l.wave) },
            span: l.span,
            region: l.region,
            head: l.head,
            ink: color,
            hint,
            legend: None,
            alpha: 1.0 - (1.0 - open) * (1.0 - open),
            pick: true,
            rolling: l.rolling(Instant::now()),
            scroll: None,
            quiet: false,
            loops: l.lap.map_or_else(Vec::new, |p| p.lines(&l.cap)),
            idle: Vec::new(),
            idle_words: false,
            // (While it records, a press inside it stops and picks as anywhere.)
            offered: l.capturing(),
        };
        let scope = scope_lane::view(lane, LANE_H, |i| Message::RecLane(RecLaneMsg::Lane(i)));
        let keep = picking && l.region.is_some();
        let b = |which: Icon, on: bool, m: Message, words: &'static str| -> Element<'_, Message> {
            let c = if on { theme::text() } else { theme::text_faint() };
            let btn = button(container(icon(which, 12.0, c)).center(16)).padding(2).style(theme::icon_button(false)).on_press_maybe(on.then_some(m));
            let tip = container(text(words).type_size(theme::CAPTION)).padding([4, 8]).style(theme::popover);
            tooltip(btn, tip, tooltip::Position::Left).gap(4).into()
        };
        let what = if l.drums {
            "keep: the piece's hits go on the track's grid (enter)"
        } else if l.roll { "keep: the piece becomes the track's notes (enter)" } else { "keep: the piece becomes the track's loop (enter)" };
        let buttons = iced::widget::column![
            b(Icon::Check, keep, Message::RecLane(RecLaneMsg::Keep), what),
            b(Icon::Reset, true, Message::RecLane(RecLaneMsg::Discard), "throw the take away: the track plays as before (esc)"),
        ]
        .spacing(4);
        // Repeat: always there (no width where it does not apply), so the lane keeps its place.
        let shows = self.repeat_shows(l);
        let toggle = crate::ui::controls::toggle_in("repeat", shows && self.rec_repeat(), color, shows.then_some(Message::RecLane(RecLaneMsg::Repeat)));
        let toggle = crate::ui::audio_header::tip(toggle, "repeat the piece across the part (off: once, where it was played)");
        let repeat = container(toggle).width(if shows { REPEAT_W } else { 0.0 }).height(LANE_H).center_y(LANE_H).clip(true);
        row![container(scope).width(Length::Fill), repeat, container(buttons).height(LANE_H).center_y(LANE_H)]
            .spacing(4)
            .align_y(Alignment::Center)
            .into()
    }
}

impl Tangents {
    /// The look-only instance's steps (see `look`): `rec:<audio|roll|drums>[:<stage>][:add]`
    /// (drums: see `drum_record`; its stages also `kept`), a
    /// made-up take on a new audio track or piano roll instrument in a two-bar arrangement, begun
    /// half a bar in; the stage
    /// is `recording` (mid-take, the default), `stopped` (stopped, the whole bars picked and
    /// heard) or `loop` (a one-bar piece picked from the middle instead); `add`: a piano roll
    /// overdub over a two-bar part of its own (a one-bar loop then shows "repeat").
    pub(super) fn look_rec(&mut self, what: &str) -> bool {
        let mut parts = what.split(':');
        let kind = parts.next();
        let roll = kind == Some("roll");
        let stage = parts.next().unwrap_or("recording");
        let add = parts.next() == Some("add");
        // A two-bar arrangement (so the lane's bar numbers count 1, 2, 1, 2).
        let r = self.studio.action("bars", |s, k| s.set_bars(k, 2));
        self.report(r);
        self.sync();
        let tpq = soundcraft_time::TICKS_PER_QUARTER as f64;
        let rate = self.studio.engine.session().sample_rate.hz();
        let spb = self.samples_per_beat().max(1.0);
        let bar = self.studio.ticks_per_bar() as f64 / tpq;
        // Begun half a bar into the song; 9.5 beats in, or stopped at 13.
        let origin = bar / 2.0;
        let len = if stage == "recording" { 9.5 } else { 13.0 };
        if kind == Some("drums") {
            return self.look_rec_drums(stage, origin, len);
        }
        let t = if roll {
            let _ = self.update(Message::AddRollTrack);
            let Some(t) = self.studio.roll_tracks().last().map(|i| i.track) else { return false };
            if add {
                // A two-bar part of its own: a bass line on the bars' first beats.
                let clip = self.studio.roll_tracks().last().map(|i| i.clip);
                let q = self.studio.ticks_per_beat();
                let notes: Vec<(NoteKey, u8)> = [(0, 36), (2 * q, 43), (4 * q, 38), (6 * q, 41)]
                    .iter()
                    .map(|&(start, pitch)| (NoteKey { pitch, start, length: q + q / 2 }, 100))
                    .collect();
                let part = crate::model::settings::Part::whole(2 * self.studio.ticks_per_bar());
                let r = self.studio.action("notes", |s, k| {
                    s.hold_part(k, t, Some(part))?;
                    s.add_hand_notes(k, clip.ok_or("no clip")?, &notes)
                });
                self.report(r);
                let mut all = self.projects.meta.tracks.clone();
                let mut st = crate::model::settings::of(&all, t.0);
                st.part = Some(part);
                crate::model::settings::put(&mut all, t.0, st);
                self.projects.set_tracks(all);
                self.sync();
            }
            self.roll_rec.open = Some(t);
            self.set_midi_rec(t, |r| r.add = add);
            t
        } else {
            let _ = self.update(Message::AddAudio);
            let Some(t) = self.audio.first().map(|a| a.track) else { return false };
            self.rec.open = Some(t);
            t
        };
        self.rec_lane_begin(t, roll, origin, add);
        // A made-up performance: a beat with a swelling pad (audio), a melody (notes).
        let start = self.studio.samples_at(self.studio.loop_range().0) + (origin * spb).round() as i64;
        let secs = len * spb / f64::from(rate.max(1));
        let beat = crate::audio_tracks::fixtures::beat(secs, rate, self.studio.bpm());
        let field = crate::audio_tracks::fixtures::field(secs, rate);
        let sound: Vec<f32> = beat.iter().zip(&field).enumerate().map(|(i, (b, f))| b * (0.5 + 0.5 * (i as f32 / 70_000.0).sin().abs()) + f * 0.8).collect();
        let melody: Vec<(f64, f64, u8)> = (0..((len * 2.0) as usize))
            .filter(|i| i % 3 != 2)
            .map(|i| {
                let at = i as f64 * 0.5 + 0.04 * ((i * 7) % 5) as f64 - 0.06;
                let pitch = [60u8, 63, 67, 70, 72, 70, 67, 65, 63][i % 9];
                (at.max(0.02), at.max(0.02) + 0.38, pitch)
            })
            .filter(|n| n.0 < len)
            .collect();
        let shown_upto = |n: &&(f64, f64, u8)| n.0 < len;
        if stage == "recording" {
            if let Some(l) = &mut self.rec.lane {
                l.opened = Instant::now().checked_sub(OPEN).unwrap_or_else(Instant::now);
                l.cap.push(len, [0.0; 2]);
                l.head = Some(len);
                l.span = l.cap.span();
                if roll {
                    l.notes = melody.iter().filter(shown_upto).map(|&(a, b, p)| (a, b.min(len), p)).collect();
                } else {
                    l.wave = rec_take::envelope(std::slice::from_ref(&sound), 0.0, spb, 32);
                }
            }
            return true;
        }
        self.rec_lane_stopped(len);
        if roll {
            let played: Vec<(NoteKey, u8)> = melody
                .iter()
                .map(|&(a, b, p)| {
                    let s0 = ((origin + a) * tpq).round() as i64;
                    (NoteKey { pitch: p, start: s0, length: (((b - a) * tpq).round() as i64).max(1) }, 96)
                })
                .collect();
            self.rec_lane_roll(played, melody, false);
        } else {
            let c = Captured { channels: vec![sound], rate, first: start, start, gain: 1.0, multi: None, dir: self.takes_dir(), problem: None };
            self.rec_lane_audio(c);
        }
        if stage == "loop" {
            let pick = self.rec.lane.as_ref().map(|l| aa::span_pick(&l.cap, 6.5, 6.5, l.cap.bar));
            if let Some(l) = &mut self.rec.lane {
                l.region = pick;
                l.dirty = true;
            }
            self.rec_lane_apply();
        }
        if let Some(l) = &mut self.rec.lane {
            l.span = l.cap.span();
            l.opened = Instant::now().checked_sub(OPEN).unwrap_or_else(Instant::now);
        }
        // Playing, half a bar into the loop: its playhead shows.
        self.shot_play = Some(self.studio.ticks_per_bar() / 2);
        true
    }
}

#[cfg(test)]
mod tests;
