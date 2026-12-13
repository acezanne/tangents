//! Recording a loop into an audio track: its rec button opens a helper bar under the track (input
//! channel, mono or stereo, input gain with a meter, monitoring, bars to wait, bars to record or
//! until stopped, start). A take starts on a bar line after the wait, playback starting or going
//! on as it is; it ends by itself after its bars, or with space (the arrangement plays on; a bar
//! cut short is dropped). Its whole bars become the track's loop at once, on the bars it was
//! recorded on, as one undo step (see `crate::recording` for the arithmetic).
//!
//! The input is opened when a helper first opens (on macOS that asks for the microphone, on
//! behalf of whatever launched tangents). The take is written by the recorder's own thread into
//! the project's `Takes` folder; the kept bars into a file of their own there, which the project
//! copies into its audio files when saved.

use super::{Message, Tangents};
use crate::audio_tracks::Layout;
use crate::model::audio::Mode;
use crate::model::mix::Meter;
use crate::model::settings::Rec;
use crate::recording;
use crate::ui::knob::KnobInput;
use serde_json::json;
use soundcraft_engine::model::TrackId;
use soundcraft_playback::clock;
use soundcraft_playback::record::{Recorder, TakeFiles};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

/// The input gain's range, dB.
pub const GAIN_RANGE: (f64, f64) = (-24.0, 24.0);
/// How long after a take's last bar the recorder runs on, so the input (later than the output
/// by the device's latencies) has delivered all of it.
const TAIL: Duration = Duration::from_millis(250);

#[derive(Debug, Clone)]
pub enum RecMsg {
    /// The rec button: the helper open or closed (closing it cancels a take).
    Toggle(u64),
    /// The input channel, one (a pair, in stereo) up or down.
    Channel(u64, bool),
    Stereo(u64),
    Gain(u64, KnobInput),
    Monitor(u64),
    /// Bars to wait, to record: one up or down; recording until stopped.
    Wait(u64, bool),
    Bars(u64, bool),
    UntilStopped(u64),
    /// The click while a take is on its way.
    Click(u64),
    Start(u64),
    /// Multitrack on or off, and an input channel picked or not (see `crate::multitrack`).
    Multi(u64),
    Pick(u64, usize),
    /// A group's submixer clicks, channel by channel (see `app::multitrack`).
    Sub(u64, super::multitrack::SubMsg),
}

/// A take on its way, on the free clock (see `crate::recording`).
pub struct Take {
    pub track: TrackId,
    /// Where it begins, and where a fixed-length one ends.
    pub start: i64,
    pub end: Option<i64>,
    pub bar: i64,
    /// Where bars are counted from (the arrangement's start).
    pub origin: i64,
    /// When start was pressed (the wait's countdown runs from here to `start`).
    pub armed: i64,
    raw: PathBuf,
    rec: Rec,
    /// A multitrack take: the input channels it records, a file each when kept (none: one file).
    pub multi: Option<Vec<usize>>,
    /// What it was planned against (a bar, the arrangement, the loop range): a change cancels it.
    plan: (i64, i64, (i64, i64)),
    /// Stopped by hand: the bars kept, and when the input has caught up with them.
    pub stopping: Option<(u32, Instant)>,
}

/// The recording side of the app.
#[derive(Default)]
pub struct RecState {
    /// The track whose helper is open.
    pub open: Option<TrackId>,
    pub recorder: Option<Recorder>,
    pub take: Option<Take>,
    /// A quiet word in the helper: why there is no input, what the last take kept.
    pub note: Option<String>,
    pub meter: Meter,
    /// The gain fader being dragged: its travel.
    gain_drag: Option<f32>,
    /// Each input channel's level for the multitrack picks, dB (none: silent).
    pub chan_levels: Vec<Option<f32>>,
    last_meter: Option<Instant>,
    /// For tests and `--smoke`: the free clock now, and when it was heard (none: the player's).
    pub fake_clock: Option<(i64, u64)>,
    /// The click is on (for a take that asked for it).
    pub clicking: bool,
}

/// The input channels a take records: one, or it and the next (within the device's `n`); in
/// multitrack, the picked ones.
pub fn inputs(rec: &Rec, n: usize) -> Vec<usize> {
    if rec.multi {
        return crate::multitrack::picks(rec, n.max(1));
    }
    let n = n.max(1);
    let first = rec.channel.min(n - 1);
    if rec.stereo && first + 1 < n { vec![first, first + 1] } else { vec![first] }
}

/// "in 1", "in 1-2".
pub fn inputs_text(rec: &Rec, n: usize) -> String {
    match inputs(rec, n).as_slice() {
        [a, b] => format!("in {}-{}", a + 1, b + 1),
        [a, ..] => format!("in {}", a + 1),
        [] => "in 1".into(),
    }
}

fn gain_travel(db: f64) -> f32 {
    ((db - GAIN_RANGE.0) / (GAIN_RANGE.1 - GAIN_RANGE.0)).clamp(0.0, 1.0) as f32
}

fn gain_at(n: f32) -> f64 {
    (GAIN_RANGE.0 + f64::from(n.clamp(0.0, 1.0)) * (GAIN_RANGE.1 - GAIN_RANGE.0)).round()
}

impl Tangents {
    /// Audio track `t`'s recording settings.
    pub(super) fn rec_of(&self, t: TrackId) -> Rec {
        self.settings_of(t).rec.unwrap_or_default()
    }

    /// Changes `t`'s recording settings (a setting of the moment: saved, not an undo step).
    fn set_rec(&mut self, t: TrackId, f: impl FnOnce(&mut Rec)) {
        let mut s = self.settings_of(t);
        let mut r = s.rec.unwrap_or_default();
        f(&mut r);
        s.rec = (r != Rec::default()).then_some(r);
        let mut all = self.projects.meta.tracks.clone();
        crate::model::settings::put(&mut all, t.0, s);
        self.projects.set_tracks(all);
    }

    /// The input's channels (none open: one).
    pub(super) fn input_channels(&self) -> usize {
        self.rec.recorder.as_ref().map_or(1, |r| r.channels)
    }

    pub(super) fn record(&mut self, m: RecMsg) {
        match m {
            RecMsg::Toggle(t) => {
                let t = TrackId(t);
                if self.rec.take.as_ref().is_some_and(|k| k.track == t) {
                    self.cancel_take(Some("take cancelled".into()));
                }
                let before = self.rec.open;
                if self.rec.open == Some(t) {
                    self.rec.open = None;
                } else {
                    self.rec.open = Some(t);
                    self.rec.note = None;
                    self.open_input();
                }
                // A monitoring track hears its input only while its helper is open.
                for o in [before, self.rec.open].into_iter().flatten() {
                    if self.rec_of(o).monitor {
                        self.route_monitor(o);
                    }
                }
            }
            RecMsg::Channel(t, up) => {
                let n = self.input_channels();
                self.set_rec(TrackId(t), |r| {
                    let step = if r.stereo { 2 } else { 1 };
                    r.channel = if up { (r.channel + step).min(n.saturating_sub(step)) } else { r.channel.saturating_sub(step) };
                });
                self.route_monitor(TrackId(t));
            }
            RecMsg::Stereo(t) => {
                self.set_rec(TrackId(t), |r| {
                    r.stereo = !r.stereo;
                    if r.stereo {
                        r.channel -= r.channel % 2;
                    }
                });
                self.route_monitor(TrackId(t));
            }
            RecMsg::Gain(t, input) => self.gain_input(TrackId(t), input),
            RecMsg::Monitor(t) => {
                self.set_rec(TrackId(t), |r| r.monitor = !r.monitor);
                self.route_monitor(TrackId(t));
            }
            RecMsg::Wait(t, up) => self.set_rec(TrackId(t), |r| r.wait = if up { (r.wait + 1).min(Rec::WAIT_MAX) } else { r.wait.saturating_sub(1) }),
            RecMsg::Bars(t, up) => self.set_rec(TrackId(t), |r| {
                let b = r.bars.unwrap_or(2);
                r.bars = Some(if up { (b + 1).min(Rec::BARS_MAX) } else { b.saturating_sub(1).max(1) });
            }),
            RecMsg::UntilStopped(t) => self.set_rec(TrackId(t), |r| r.bars = if r.bars.is_some() { None } else { Some(2) }),
            RecMsg::Click(t) => self.set_rec(TrackId(t), |r| r.click = !r.click),
            RecMsg::Start(t) => {
                let r = self.start_take(TrackId(t));
                if let Err(e) = r {
                    self.rec.note = Some(e);
                }
            }
            RecMsg::Multi(t) => {
                let n = self.input_channels();
                self.set_rec(TrackId(t), |r| {
                    r.multi = !r.multi;
                    // First on: the first two inputs (or the one there is) picked.
                    if r.multi && r.picks == 0 {
                        r.picks = if n >= 2 { 0b11 } else { 0b1 };
                    }
                });
                self.route_monitor(TrackId(t));
            }
            RecMsg::Pick(t, i) => {
                let mut r = self.rec_of(TrackId(t));
                crate::multitrack::toggle_pick(&mut r, i);
                // Picks beyond the channels' room are refused, with a word why.
                if let Err(e) = self.room_for_picks(TrackId(t), &r) {
                    self.rec.note = Some(e);
                    return;
                }
                self.set_rec(TrackId(t), |x| *x = r);
                self.route_monitor(TrackId(t));
            }
            RecMsg::Sub(t, m) => self.submix(TrackId(t), m),
        }
    }

    fn gain_input(&mut self, t: TrackId, input: KnobInput) {
        let now = gain_travel(self.rec_of(t).gain_db);
        let n = match input {
            // Taken before it gets here (see `movement`).
            KnobInput::Context(_) => return,
            KnobInput::Begin => {
                self.rec.gain_drag = Some(now);
                return;
            }
            KnobInput::Drag { dy, fine } => {
                let Some(n) = &mut self.rec.gain_drag else { return };
                *n = crate::ui::fader::dragged(*n, dy, fine);
                *n
            }
            KnobInput::End | KnobInput::Lane => {
                self.rec.gain_drag = None;
                return;
            }
            KnobInput::Reset => gain_travel(0.0),
            KnobInput::Step { dir, .. } => now + f32::from(dir) / 48.0,
        };
        self.set_rec(t, |r| r.gain_db = gain_at(n));
    }

    /// Opens the input device (once; the recorder stays open for the app's life).
    pub(super) fn open_input(&mut self) {
        if self.rec.recorder.is_some() {
            return;
        }
        match self.open_recorder() {
            Ok(r) => self.use_recorder(r),
            Err(e) => self.rec.note = Some(format!("no audio input: {e}")),
        }
    }

    /// Records from `r` from now on (tests and `--smoke` hand in a detached one), its input
    /// heard through monitoring tracks.
    pub(super) fn use_recorder(&mut self, r: Recorder) {
        self.player.set_input(std::sync::Arc::clone(&r.monitor));
        self.rec.recorder = Some(r);
    }

    /// Track `t` hears its input while its helper is open and monitoring is on (an undo step
    /// when it changes, as the engine keeps it).
    fn route_monitor(&mut self, t: TrackId) {
        let rec = self.rec_of(t);
        let on = rec.monitor && self.rec.open == Some(t);
        let mut ins = inputs(&rec, self.input_channels());
        // A group hears each picked input through its channel (see `app::multitrack`).
        if self.studio.is_group(t) {
            self.route_group_monitor(t, on, &ins);
            return;
        }
        // Multitrack on a plain track: the first picked channel is heard until its first take.
        if rec.multi {
            ins.truncate(1);
        }
        let input = match ins.as_slice() {
            [a, b] => format!("In {}-{}", a + 1, b + 1),
            [a, ..] => format!("In {}", a + 1),
            [] => "In 1".into(),
        };
        let r = self.studio.action("monitor", |s, k| {
            if on {
                s.merged(k, "track.input", &json!({"tracks": [t.0], "input": input}))?;
            }
            s.merged(k, "mix.input_monitor", &json!({"tracks": [t.0], "value": on})).map(drop)
        });
        self.report(r);
    }

    /// The click on or off at the speakers (the player's metronome; never in a bounce, which
    /// renders offline without one, nor in a take, which records the input).
    pub(super) fn set_click(&mut self, on: bool) {
        self.player.set_click(Some(on));
        self.rec.clicking = on;
    }

    /// The free clock now as heard, and when ([`clock::now_ns`]).
    pub(super) fn heard_now(&self) -> (i64, u64) {
        if let Some(c) = self.rec.fake_clock {
            return c;
        }
        let now = clock::now_ns();
        let rate = self.studio.engine.session().sample_rate.hz();
        match self.player.heard().filter(|_| self.player.is_playing()) {
            Some(h) => (clock::position_at(h, now, rate), now),
            None => (self.player.free_position(), now),
        }
    }

    /// What a take is planned against: a change cancels it.
    fn take_plan(&self) -> (i64, i64, (i64, i64)) {
        (self.studio.samples_at(self.studio.ticks_per_bar()), self.studio.total_ticks(), self.studio.loop_range())
    }

    /// The folder takes go into: the project's own, or (no projects folder) a temporary one.
    pub(crate) fn takes_dir(&self) -> PathBuf {
        match &self.projects.store {
            Some(store) => store.session_path(&self.projects.meta.id).parent().map_or_else(std::env::temp_dir, Path::to_path_buf).join("Takes"),
            // Tests share one folder, so runs leave at most it behind.
            None if cfg!(test) => std::env::temp_dir().join("tangents-takes-tests"),
            None => std::env::temp_dir().join(format!("tangents-takes-{}", std::process::id())),
        }
    }

    fn start_take(&mut self, t: TrackId) -> Result<(), String> {
        if self.rec.take.is_some() {
            return Ok(());
        }
        self.open_input();
        let rec = self.rec_of(t);
        let (rate, session_rate) = (self.rec.recorder.as_ref().ok_or("no audio input")?.sample_rate, self.studio.engine.session().sample_rate.hz());
        let ins = inputs(&rec, self.input_channels());
        if ins.is_empty() {
            return Err("pick the input channels to record".into());
        }
        if rec.multi {
            self.room_for_picks(t, &rec)?;
        }
        if !self.player.is_playing() && self.rec.fake_clock.is_none() {
            self.toggle_play();
        }
        let (now, _) = self.heard_now();
        let bar = self.studio.samples_at(self.studio.ticks_per_bar()).max(1);
        let origin = self.studio.samples_at(self.studio.loop_range().0);
        let start = recording::take_start(now, origin, bar, rec.wait);
        let raw = self.takes_dir().join(format!("raw-{}-{}.wav", t.0, crate::model::project::new_id()));
        let files = TakeFiles { samples: soundcraft_engine::io::take_file_samples(rate, session_rate), part: soundcraft_engine::io::take_part };
        let recorder = self.rec.recorder.as_mut().ok_or("no audio input")?;
        recorder.arm(vec![(t, ins.clone(), raw.clone())], files)?;
        let end = rec.bars.map(|b| start + i64::from(b) * bar);
        if rec.click {
            self.set_click(true);
        }
        let multi = rec.multi.then_some(ins);
        self.rec.take = Some(Take { track: t, start, end, bar, origin, armed: now, raw, rec, multi, plan: self.take_plan(), stopping: None });
        self.rec.note = None;
        Ok(())
    }

    /// Space while a take is on its way: before it begins, it is called off; recording, it ends
    /// at the last whole bar (none: nothing is kept). The arrangement plays on either way.
    /// Returns whether a take took the key.
    pub(super) fn rec_space(&mut self) -> bool {
        self.roll_rec_space() || self.stop_take()
    }

    /// The audio take's part of space (the phone's stop, too): see [`Self::rec_space`].
    pub(super) fn stop_take(&mut self) -> bool {
        let Some(take) = &self.rec.take else { return false };
        if take.stopping.is_some() {
            return true;
        }
        let (now, _) = self.heard_now();
        if now < take.start {
            self.cancel_take(Some("take called off before it began".into()));
            return true;
        }
        let mut keep = recording::whole_bars(take.start, now, take.bar);
        if let Some(end) = take.end {
            keep = keep.min(recording::whole_bars(take.start, end, take.bar));
        }
        if keep == 0 {
            self.cancel_take(Some("under a bar: nothing kept".into()));
        } else if let Some(take) = &mut self.rec.take {
            take.stopping = Some((keep, Instant::now() + TAIL));
        }
        true
    }

    /// Esc while a take is on its way: it is cancelled. Returns whether a take took the key.
    pub(super) fn rec_escape(&mut self) -> bool {
        if self.roll_rec_escape() {
            return true;
        }
        if self.rec.take.is_none() {
            return false;
        }
        self.cancel_take(Some("take cancelled".into()));
        true
    }

    /// Stops the recorder and throws the take away.
    pub(super) fn cancel_take(&mut self, note: Option<String>) {
        let Some(take) = self.rec.take.take() else { return };
        self.set_click(false);
        if let Some(r) = &mut self.rec.recorder {
            let (files, _) = r.finish();
            for (_, f) in files {
                let _ = std::fs::remove_file(f);
            }
        }
        let _ = std::fs::remove_file(&take.raw);
        self.rec.note = note;
    }

    /// Every tick: the meter, and a take's progress (ending it when its bars are in).
    pub(super) fn rec_tick(&mut self) {
        let now = Instant::now();
        let dt = self.rec.last_meter.map_or(0.0, |l| now.duration_since(l).as_secs_f32()).min(0.25);
        self.rec.last_meter = Some(now);
        if let (Some(t), Some(r)) = (self.rec.open, &self.rec.recorder) {
            let rec = self.rec_of(t);
            let peaks = r.take_peaks();
            let peak = inputs(&rec, r.channels).iter().filter_map(|i| peaks.get(*i)).fold(0.0f32, |a, b| a.max(*b));
            let db = (peak > 0.0).then(|| 20.0 * peak.log10() + rec.gain_db as f32);
            self.rec.meter.step(db, dt);
            // Each channel's own, for the multitrack picks: up at once, falling back slowly.
            let levels: Vec<Option<f32>> = peaks.iter().map(|p| (*p > 0.0).then(|| 20.0 * p.log10() + rec.gain_db as f32)).collect();
            self.rec.chan_levels.resize(levels.len(), None);
            for (l, now) in self.rec.chan_levels.iter_mut().zip(levels) {
                let fallen = l.map(|x| x - 30.0 * dt).filter(|x| *x > crate::model::mix::DB_LOW);
                *l = match (fallen, now) {
                    (Some(a), Some(b)) => Some(a.max(b)),
                    (a, b) => a.or(b),
                };
            }
        }
        let Some(take) = &self.rec.take else { return };
        if self.take_plan() != take.plan {
            self.cancel_take(Some("the tempo or the arrangement changed: take cancelled".into()));
            return;
        }
        if let Some(trouble) = self.rec.recorder.as_mut().and_then(Recorder::trouble) {
            self.cancel_take(Some(format!("take cancelled: {trouble:?}").to_lowercase()));
            return;
        }
        let (at, _) = self.heard_now();
        let rate = i64::from(self.studio.engine.session().sample_rate.hz());
        let tail = rate * i64::try_from(TAIL.as_millis()).unwrap_or(250) / 1000;
        let done = match (take.stopping, take.end) {
            (Some((keep, when)), _) => (now >= when).then_some(keep),
            (None, Some(end)) => (at >= end + tail).then(|| recording::whole_bars(take.start, end, take.bar)),
            (None, None) => None,
        };
        if let Some(keep) = done {
            let r = self.finish_take(keep);
            if let Err(e) = r {
                self.rec.note = Some(e);
            }
        }
    }

    /// The take's `keep` whole bars become its track's loop, on the bars it was recorded on: one
    /// undo step (the track's audio before stays in the session's files).
    pub(super) fn finish_take(&mut self, keep: u32) -> Result<(), String> {
        let Some(take) = self.rec.take.take() else { return Ok(()) };
        self.set_click(false);
        let recorder = self.rec.recorder.as_mut().ok_or("no audio input")?;
        let started = recorder.take_started();
        let rate = recorder.sample_rate;
        let (files, problem) = recorder.finish();
        let session_rate = self.studio.engine.session().sample_rate.hz();
        let Some(started) = started else {
            return Err("the input sent nothing: no take".into());
        };
        // The take's first sample on the free clock.
        let heard = match self.rec.fake_clock {
            Some(c) => c,
            None => self.player.heard().unwrap_or((self.player.free_position(), clock::now_ns())),
        };
        let first = clock::position_at(heard, started, session_rate);
        let mut captured: Vec<Vec<f32>> = Vec::new();
        for (_, f) in &files {
            let (ch, _) = recording::read_wav(f)?;
            if captured.is_empty() {
                captured = ch;
            } else {
                for (c, more) in captured.iter_mut().zip(ch) {
                    c.extend(more);
                }
            }
            let _ = std::fs::remove_file(f);
        }
        let gain = 10f32.powf(take.rec.gain_db as f32 / 20.0);
        let kept = recording::kept(&captured, (rate, session_rate), (first, take.start), (keep, take.bar), gain);
        // A file per channel of a multitrack take (each a channel's take, see `app::multitrack`).
        let id = crate::model::project::new_id();
        let mut paths = Vec::new();
        match &take.multi {
            Some(ins) => {
                for (input, ch) in ins.iter().zip(&kept) {
                    let path = take.raw.with_file_name(format!("take-{}-{}-{id}.wav", take.track.0, input + 1));
                    recording::write_wav(&path, std::slice::from_ref(ch), rate)?;
                    paths.push(path.to_str().ok_or("the take's path is not text")?.to_string());
                }
            }
            None => {
                let path = take.raw.with_file_name(format!("take-{}-{id}.wav", take.track.0));
                recording::write_wav(&path, &kept, rate)?;
                paths.push(path.to_str().ok_or("the take's path is not text")?.to_string());
            }
        }
        let bars_now = (self.studio.total_ticks() / self.studio.ticks_per_bar().max(1)).max(1);
        let (phase, _) = recording::placement(take.start, take.origin, take.bar, keep, u32::try_from(bars_now).unwrap_or(1));
        let t = take.track;
        let key = self.studio.gesture("record");
        let mark = self.new_mark();
        let r = (|| -> Result<(), String> {
            let mut s = self.settings_of(t);
            (s.phase, s.window) = (Some(phase), None);
            // A take keeps its pitch when the tempo changes later (see `stretching`).
            s.keep_pitch = true;
            // Recorded in this key (see `transpose`).
            let root = self.studio.key().0;
            s.transpose = Some(s.transpose.unwrap_or_default());
            if let Some(tr) = s.transpose.as_mut() {
                tr.key = Some(root);
            }
            let layout =
                Layout { mode: Mode::Loop, start: 0.0, bars: f64::from(keep), semitones: 0.0, stretch: None, window: None, phase: Some(phase) };
            s.group = match &take.multi {
                Some(ins) => Some(self.place_group_take(&key, t, ins, &paths, layout)?),
                None => {
                    // A take of one input over a group: a plain audio track again.
                    if self.studio.is_group(t) {
                        self.studio.ungroup(&key, t)?;
                    }
                    let path = paths.first().ok_or("no take")?;
                    self.studio.place_take(&key, t, path, layout)?;
                    None
                }
            };
            let mut all = self.projects.meta.tracks.clone();
            crate::model::settings::put(&mut all, t.0, s);
            self.projects.set_tracks(all);
            super::settings::apply_grains(&mut self.studio, &self.projects.meta.tracks);
            self.mark_settings(&key, mark)
        })();
        self.studio.end_gesture();
        r?;
        // The take is to be heard at once, on a stopped track too (see `track_stops`).
        if self.studio.stopped(t) {
            self.studio.play_now(t);
            self.projects.note_stopped(&self.studio);
        }
        self.sync();
        let bars = if keep == 1 { "1 bar".to_string() } else { format!("{keep} bars") };
        self.rec.note = Some(match problem {
            Some(p) => format!("kept {bars} ({p})"),
            None => format!("kept {bars}"),
        });
        Ok(())
    }

    /// Whether `rec`'s picks fit (see `crate::multitrack::MAX_CHANNELS`): the channels track `t`
    /// would have beyond those it has.
    fn room_for_picks(&self, t: TrackId, rec: &Rec) -> Result<(), String> {
        let want = crate::multitrack::picks(rec, self.input_channels()).len();
        let has = self.studio.members(t).len();
        self.studio.room_for_channels(want.saturating_sub(has))
    }

    /// The helper's status: its words, and how far the take is along (see [`Progress`]).
    pub(super) fn take_status(&self) -> Option<(String, Progress)> {
        let take = self.rec.take.as_ref()?;
        let (now, _) = self.heard_now();
        let beat = self.studio.samples_at(self.studio.ticks_per_beat()).max(1);
        let beats_per_bar = (take.bar / beat).max(1);
        if let Some((keep, _)) = take.stopping {
            return Some((format!("keeping {keep} {}", if keep == 1 { "bar" } else { "bars" }), Progress::Recording(None)));
        }
        if now < take.start {
            let left = (take.start - now + beat - 1) / beat;
            let (bars, beats) = (left / beats_per_bar, left % beats_per_bar);
            let words = match (bars, beats) {
                (0, b) => format!("recording in {b} {}", if b == 1 { "beat" } else { "beats" }),
                (a, 0) => format!("recording in {a} {}", if a == 1 { "bar" } else { "bars" }),
                (a, b) => format!("recording in {a} {} {b} {}", if a == 1 { "bar" } else { "bars" }, if b == 1 { "beat" } else { "beats" }),
            };
            let waited = ((now - take.armed) as f32 / (take.start - take.armed).max(1) as f32).clamp(0.0, 1.0);
            return Some((words, Progress::Waiting(waited)));
        }
        let done = (now - take.start) / take.bar;
        Some(match take.end {
            Some(end) => {
                let total = (end - take.start) / take.bar;
                (
                    format!("recording · bar {} of {total} · space stops", (done + 1).min(total)),
                    Progress::Recording(Some(((now - take.start) as f32 / (end - take.start).max(1) as f32).clamp(0.0, 1.0))),
                )
            }
            None => (format!("recording · {done} {} · space stops", if done == 1 { "bar" } else { "bars" }), Progress::Recording(None)),
        })
    }
}

/// How far a take is along: counting in (0 when start was pressed, 1 as it begins), or
/// recording (0..1 of its bars; none when it runs until stopped, or is being kept).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Progress {
    Waiting(f32),
    Recording(Option<f32>),
}

/// The rec button's message.
pub fn toggle(t: u64) -> Message {
    Message::Rec(RecMsg::Toggle(t))
}

#[cfg(test)]
mod tests {
    use super::*;

    const T0: u64 = 1_000_000_000;

    /// A free-clock sample's value in the synthetic input: where it is, so the kept audio shows
    /// exactly which samples it holds.
    fn at(p: i64) -> f32 {
        (p.rem_euclid(10_000)) as f32 / 10_000.0
    }

    struct Rig {
        app: Tangents,
        t: TrackId,
        rate: u32,
        bar: i64,
        origin: i64,
    }

    /// An app with an empty audio track whose helper is open on a detached input at the
    /// session's rate, the free clock heard at `T0` half a bar in.
    fn rig(wait: u32) -> Rig {
        let mut app = crate::app::roll::tests_support::app();
        let _ = app.update(Message::AddAudio);
        let t = app.audio.first().map(|x| x.track).unwrap();
        let rate = app.studio.engine.session().sample_rate.hz();
        app.use_recorder(Recorder::detached(rate, 2));
        app.rec.open = Some(t);
        for _ in 0..2 {
            app.record(RecMsg::Wait(t.0, false));
        }
        for _ in 0..wait {
            app.record(RecMsg::Wait(t.0, true));
        }
        let bar = app.studio.samples_at(app.studio.ticks_per_bar());
        let origin = app.studio.samples_at(app.studio.loop_range().0);
        app.rec.fake_clock = Some((origin + bar / 2, T0));
        Rig { app, t, rate, bar, origin }
    }

    impl Rig {
        fn ns(&self, p: i64) -> u64 {
            let (h, at) = self.app.rec.fake_clock.unwrap();
            (at as i64 + (p - h) * 1_000_000_000 / i64::from(self.rate)) as u64
        }

        /// Feeds the input from free-clock `from` to `to` as the device would deliver it
        /// `late` samples after it was heard (round-trip latency), then moves the clock to `to`.
        fn feed(&mut self, from: i64, to: i64, late: i64) {
            let r = self.app.rec.recorder.as_ref().unwrap();
            let mut p = from;
            while p < to {
                let n = (to - p).min(4096);
                let data: Vec<f32> = (p..p + n).flat_map(|q| [at(q - late), -at(q - late)]).collect();
                r.feed(&data, self.ns(p));
                p += n;
                std::thread::sleep(std::time::Duration::from_millis(1));
            }
            let ns = self.ns(to);
            self.app.rec.fake_clock = Some((to, ns));
        }

        fn kept(&self) -> Vec<f32> {
            let a = self.app.audio_of(self.t).unwrap();
            let src = self.app.studio.engine.session().pool.get(a.source.unwrap()).cloned().unwrap();
            src.channel(0).unwrap().to_vec()
        }
    }

    #[test]
    fn a_fixed_take_starts_on_the_bar_line_ends_by_itself_and_sounds_on_its_bars() {
        let mut r = rig(1);
        r.app.record(RecMsg::Start(r.t.0));
        let take = r.app.rec.take.as_ref().unwrap();
        let (start, end) = (take.start, take.end.unwrap());
        assert_eq!((start, end), (r.origin + 2 * r.bar, r.origin + 4 * r.bar), "the next bar line, one bar's wait, two bars");
        assert!(r.app.take_status().unwrap().0.starts_with("recording in"));
        r.feed(r.origin + r.bar / 2, end, 0);
        r.app.rec_tick();
        assert!(r.app.rec.take.is_some(), "waits for the tail");
        r.feed(end, end + r.bar / 4, 0);
        r.app.rec_tick();
        assert!(r.app.rec.take.is_none(), "{:?}", r.app.rec.note);
        assert_eq!(r.app.rec.note.as_deref(), Some("kept 2 bars"));
        let a = r.app.audio_of(r.t).unwrap();
        assert_eq!((a.layout.mode, a.layout.bars), (Mode::Loop, 2.0));
        let (phase, _) =
            recording::placement(start, r.origin, r.bar, 2, u32::try_from(r.app.studio.total_ticks() / r.app.studio.ticks_per_bar()).unwrap());
        assert_eq!(a.layout.phase, Some(phase), "on the bars it was recorded on");
        let k = r.kept();
        assert_eq!(k.len() as i64, 2 * r.bar);
        assert!((0..k.len()).step_by(997).all(|i| (k[i] - at(start + i as i64)).abs() < 1e-6), "sample for sample from the bar line");
        // Undo: the track is empty again; redo: the take is back.
        let _ = r.app.update(Message::Undo);
        assert!(r.app.audio_of(r.t).unwrap().source.is_none());
        let _ = r.app.update(Message::Redo);
        assert!(r.app.audio_of(r.t).unwrap().source.is_some());
    }

    /// "To the start" in each transport state: stopped (the next play starts there), playing
    /// (it plays on from there), and not while a take records.
    #[test]
    fn to_the_start_stopped_playing_and_not_while_a_take_records() {
        let mut a = crate::app::roll::tests_support::app();
        let (start, end) = a.studio.loop_range();
        a.player.locate(start + (end - start) / 2);
        a.view.vp.scroll_x = 40.0;
        let _ = a.update(Message::ToStart);
        assert_eq!(a.player.position(), start);
        assert!(!a.player.is_playing());
        assert_eq!(a.view.vp.scroll_x, 0.0, "the view back at the start");
        let _ = a.update(Message::TogglePlay);
        assert!(a.player.is_playing());
        a.player.locate(start + (end - start) / 2);
        let _ = a.update(Message::ToStart);
        assert!(a.player.is_playing(), "plays on");
        assert_eq!(a.player.position(), start);
        let _ = a.update(Message::TogglePlay);
        // While a take records, it waits.
        let mut r = rig(1);
        r.app.record(RecMsg::Start(r.t.0));
        assert!(r.app.rec.take.is_some() && !r.app.can_jump());
        r.app.player.locate(r.origin + r.bar);
        let _ = r.app.update(Message::ToStart);
        assert_eq!(r.app.player.position(), r.origin + r.bar, "no jump");
    }

    #[test]
    fn the_take_follows_when_the_output_is_heard() {
        // The output reaches the ears `late` samples after another device would have it: the
        // player plays on, the bar line is heard (and played to) that much later, so the take's
        // first bar starts that much later in what was captured.
        let mut r = rig(0);
        let late = 300;
        r.app.record(RecMsg::Start(r.t.0));
        let (start, end) = {
            let k = r.app.rec.take.as_ref().unwrap();
            (k.start, k.end.unwrap())
        };
        r.feed(r.origin + r.bar / 2, end + r.bar / 4, 0);
        let (h, ns) = r.app.rec.fake_clock.unwrap();
        r.app.rec.fake_clock = Some((h, ns + (late * 1_000_000_000 / i64::from(r.rate)) as u64));
        r.app.finish_take(2).unwrap();
        let k = r.kept();
        assert!((k[0] - at(start + late)).abs() < 1e-6 && (k[1000] - at(start + late + 1000)).abs() < 1e-6, "{} vs {}", k[0], at(start + late));
    }

    #[test]
    fn a_stop_mid_bar_keeps_whole_bars_and_under_a_bar_keeps_nothing() {
        let mut r = rig(0);
        r.app.record(RecMsg::UntilStopped(r.t.0));
        r.app.record(RecMsg::Start(r.t.0));
        let start = r.app.rec.take.as_ref().unwrap().start;
        r.feed(r.origin + r.bar / 2, start + r.bar / 2, 0);
        assert!(r.app.rec_space());
        assert!(r.app.rec.take.is_none());
        assert_eq!(r.app.rec.note.as_deref(), Some("under a bar: nothing kept"));
        assert!(r.app.audio_of(r.t).unwrap().source.is_none());
        assert!(!r.app.rec_space(), "space is space again");

        let mut r = rig(0);
        r.app.record(RecMsg::UntilStopped(r.t.0));
        r.app.record(RecMsg::Start(r.t.0));
        let start = r.app.rec.take.as_ref().unwrap().start;
        r.feed(r.origin + r.bar / 2, start + r.bar + r.bar / 2, 0);
        assert!(r.app.rec_space());
        assert_eq!(r.app.rec.take.as_ref().unwrap().stopping.map(|s| s.0), Some(1));
        r.feed(start + r.bar + r.bar / 2, start + 2 * r.bar, 0);
        std::thread::sleep(TAIL + Duration::from_millis(20));
        r.app.rec_tick();
        assert_eq!(r.app.rec.note.as_deref(), Some("kept 1 bar"));
        assert_eq!(r.kept().len() as i64, r.bar, "the bar cut short is dropped");
    }

    #[test]
    fn esc_or_a_tempo_change_cancels_and_a_new_take_replaces_the_last_as_one_undo_step() {
        let mut r = rig(0);
        r.app.record(RecMsg::Start(r.t.0));
        assert!(r.app.rec_escape());
        assert!(r.app.rec.take.is_none() && r.app.audio_of(r.t).unwrap().source.is_none());
        r.app.record(RecMsg::Start(r.t.0));
        let bpm = r.app.studio.bpm();
        let _ = r.app.studio.action("tempo", |s, k| s.set_tempo(k, bpm + 10.0));
        r.app.rec_tick();
        assert!(r.app.rec.take.is_none());
        assert!(r.app.rec.note.as_deref().unwrap_or("").contains("tempo"));
        let _ = r.app.studio.undo();

        // Two takes: the second replaces the first; one undo brings the first back.
        for _ in 0..2 {
            r.app.record(RecMsg::Start(r.t.0));
            let (start, end) = {
                let k = r.app.rec.take.as_ref().unwrap();
                (k.start, k.end.unwrap())
            };
            let from = r.app.rec.fake_clock.unwrap().0;
            r.feed(from, end + r.bar / 4, 0);
            r.app.rec_tick();
            assert!(r.app.rec.take.is_none() && start < end);
        }
        let second = r.app.audio_of(r.t).unwrap().source;
        let _ = r.app.update(Message::Undo);
        let first = r.app.audio_of(r.t).unwrap().source;
        assert!(first.is_some() && first != second);
        assert_eq!(r.app.audio_of(r.t).unwrap().clips.len(), r.app.studio.audio_track(r.t).unwrap().clips.len());
    }

    #[test]
    fn the_click_sounds_from_start_to_the_end_of_the_take_or_its_cancel() {
        let mut r = rig(0);
        r.app.record(RecMsg::Start(r.t.0));
        assert!(!r.app.rec.clicking, "off unless asked for");
        let _ = r.app.rec_escape();
        r.app.record(RecMsg::Click(r.t.0));
        assert!(r.app.rec_of(r.t).click, "kept with the other settings");
        r.app.record(RecMsg::Start(r.t.0));
        assert!(r.app.rec.clicking, "on through the wait");
        assert!(r.app.rec_escape());
        assert!(!r.app.rec.clicking, "off when cancelled");
        r.app.record(RecMsg::Start(r.t.0));
        let end = r.app.rec.take.as_ref().unwrap().end.unwrap();
        let from = r.app.rec.fake_clock.unwrap().0;
        r.feed(from, end, 0);
        r.app.rec_tick();
        assert!(r.app.rec.clicking, "on through the take");
        r.feed(end, end + r.bar / 4, 0);
        r.app.rec_tick();
        assert!(r.app.rec.take.is_none() && !r.app.rec.clicking, "off when it ends");
    }

    #[test]
    fn the_settings_are_kept_per_track() {
        let mut r = rig(3);
        r.app.record(RecMsg::Stereo(r.t.0));
        r.app.record(RecMsg::Gain(r.t.0, KnobInput::Step { dir: 1, fine: false }));
        let rec = r.app.rec_of(r.t);
        assert_eq!((rec.wait, rec.stereo, rec.bars), (3, true, Some(2)));
        assert!(rec.gain_db > 0.0);
        let saved = serde_json::to_string(&r.app.projects.meta.tracks).unwrap();
        assert!(saved.contains("\"rec\""), "{saved}");
    }

    #[test]
    fn inputs_follow_the_channel_and_stereo() {
        let mut r = Rec::default();
        assert_eq!((inputs(&r, 2), inputs_text(&r, 2)), (vec![0], "in 1".to_string()));
        r.stereo = true;
        assert_eq!((inputs(&r, 2), inputs_text(&r, 2)), (vec![0, 1], "in 1-2".to_string()));
        assert_eq!(inputs(&r, 1), vec![0], "a mono device: one channel");
        r.channel = 5;
        assert_eq!(inputs(&r, 4), vec![3]);
        assert_eq!((gain_at(gain_travel(6.0)), gain_at(gain_travel(-30.0))), (6.0, -24.0));
    }
}
