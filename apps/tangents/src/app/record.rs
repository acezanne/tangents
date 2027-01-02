//! Recording into an audio track: its rec button records at once (playback starting if it was
//! stopped) and opens a helper under the track: the input (channel, mono or stereo, input gain
//! with a meter, monitoring, multitrack) and, under it, the take's lane (see `app::rec_lane`):
//! the incoming audio drawn against the beat while the track's own audio is muted. Space, the
//! rec button again or a press in the lane's marks stops it; then a piece of it is picked
//! (the whole bars played to begin with) and loops against the arrangement at once; ✓ keeps it
//! as the track's loop, on the bars it was played on, one undo step; ✕ (or esc) throws it away
//! and the track plays as before. Changing the input while recording starts the take again.
//!
//! The input is opened when a take first starts (on macOS that asks for the microphone, on
//! behalf of whatever launched tangents). The take is written by the recorder's own thread into
//! the project's `Takes` folder; the kept piece into a file of its own there, which the project
//! copies into its audio files when saved (see `crate::recording` for the arithmetic).

use super::{Message, Tangents};
use crate::audio_tracks::Layout;
use crate::model::audio::Mode;
use crate::model::autoauto::Region;
use crate::model::mix::Meter;
use crate::model::rec_take;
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
/// How long after a take's stop the recorder runs on, so the input (later than the output by
/// the device's latencies) has delivered all of it.
pub(super) const TAIL: Duration = Duration::from_millis(250);

#[derive(Debug, Clone)]
pub enum RecMsg {
    /// The rec button: records at once; recording, stops; stopped, keeps the piece picked.
    Toggle(u64),
    /// The input channel, one (a pair, in stereo) up or down.
    Channel(u64, bool),
    Stereo(u64),
    Gain(u64, KnobInput),
    /// The input heard through the track or not, its helper open or not.
    Monitor(u64),
    /// The inspector's input section opened or folded.
    Fold,
    /// Multitrack on or off, and an input channel picked or not (see `crate::multitrack`).
    Multi(u64),
    Pick(u64, usize),
    /// A group's submixer clicks, channel by channel (see `app::multitrack`).
    Sub(u64, super::multitrack::SubMsg),
}

/// A take recording, on the free clock (see `crate::recording`).
pub struct Take {
    pub track: TrackId,
    /// Where it began (the rec button), and where bars are counted from (the arrangement's
    /// start), free-clock samples.
    pub start: i64,
    pub origin: i64,
    raw: PathBuf,
    rec: Rec,
    /// A multitrack take: the input channels it records, a file each when kept (none: one file).
    pub multi: Option<Vec<usize>>,
    /// What it was planned against (a bar, the arrangement, the loop range): a change cancels it.
    plan: (i64, i64, (i64, i64)),
    /// Stopped: when the input has caught up with it.
    pub stopping: Option<Instant>,
}

/// The recording side of the app.
#[derive(Default)]
pub struct RecState {
    /// The track whose helper is open.
    pub open: Option<TrackId>,
    pub recorder: Option<Recorder>,
    pub take: Option<Take>,
    /// The take's lane, an audio track's or a piano roll's (see `app::rec_lane`).
    pub lane: Option<super::rec_lane::RecLane>,
    /// A quiet word in the helper: why there is no input.
    pub note: Option<String>,
    /// The helper's track's input, metered.
    pub levels: Levels,
    /// The gain fader being dragged: its travel.
    gain_drag: Option<f32>,
    /// The same for the input section in the inspector (its track need not be the helper's).
    pub side: Levels,
    /// The helper's track was heard already when the helper opened (switched on in the
    /// inspector): so it is again once the helper closes, unless a take was kept.
    pub(super) heard_before: bool,
    last_meter: Option<Instant>,
    /// For tests and `--smoke`: the free clock now, and when it was heard (none: the player's).
    pub fake_clock: Option<(i64, u64)>,
}

/// What comes in, as metered: the input's level, and each input channel's (dB; none: silent).
#[derive(Default)]
pub struct Levels {
    pub meter: Meter,
    pub chans: Vec<Option<f32>>,
}

/// Moves the meter of a track that takes the channels `ins`, `gain` dB up, `dt` on by the input
/// channels' `peaks`, and each channel's own,
/// for the multitrack picks: up at once, falling back slowly. Returns the loudest with its gain.
fn step_levels(ins: &[usize], gain: f32, peaks: &[f32], dt: f32, levels: &mut Levels) -> f32 {
    let db = |p: f32| (p > 0.0).then(|| 20.0 * p.log10() + gain);
    let peak = ins.iter().filter_map(|i| peaks.get(*i)).fold(0.0f32, |a, b| a.max(*b));
    levels.meter.step(db(peak), dt);
    levels.chans.resize(peaks.len(), None);
    for (l, now) in levels.chans.iter_mut().zip(peaks.iter().map(|p| db(*p))) {
        let fallen = l.map(|x| x - 30.0 * dt).filter(|x| *x > crate::model::mix::DB_LOW);
        *l = match (fallen, now) {
            (Some(a), Some(b)) => Some(a.max(b)),
            (a, b) => a.or(b),
        };
    }
    peak * 10f32.powf(gain / 20.0)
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
            RecMsg::Toggle(t) => self.rec_button(TrackId(t), false),
            RecMsg::Channel(t, up) => {
                let n = self.input_channels();
                self.set_rec(TrackId(t), |r| {
                    let step = if r.stereo { 2 } else { 1 };
                    r.channel = if up { (r.channel + step).min(n.saturating_sub(step)) } else { r.channel.saturating_sub(step) };
                });
                self.input_changed(TrackId(t));
            }
            RecMsg::Stereo(t) => {
                self.set_rec(TrackId(t), |r| {
                    r.stereo = !r.stereo;
                    if r.stereo {
                        r.channel -= r.channel % 2;
                    }
                });
                self.input_changed(TrackId(t));
            }
            RecMsg::Gain(t, input) => self.gain_input(TrackId(t), input),
            RecMsg::Monitor(t) => self.monitor_pressed(TrackId(t)),
            RecMsg::Fold => {
                self.view.input_open = !self.view.input_open;
                // Its channels and its meter are the open device's.
                if self.view.input_open {
                    self.rec.note = None;
                    self.open_input();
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
                self.input_changed(TrackId(t));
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
                self.input_changed(TrackId(t));
            }
            RecMsg::Sub(t, m) => self.submix(TrackId(t), m),
        }
    }

    /// The input changed: heard as it is now; a take recording on `t` starts again from it (a
    /// helper open without one, waiting for a usable input, starts it).
    fn input_changed(&mut self, t: TrackId) {
        self.route_monitor(t);
        if self.rec.open != Some(t) {
            return;
        }
        let recording = self.rec.take.as_ref().is_some_and(|k| k.track == t && k.stopping.is_none());
        let waiting = self.rec.take.is_none() && self.rec.lane.is_none();
        if recording {
            self.cancel_take();
            self.rec_lane_mute(false);
            self.rec.lane = None;
        }
        if recording || waiting {
            let r = self.start_take(t);
            if let Err(e) = r {
                self.rec.note = Some(e);
            }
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

    /// Whether track `t` is monitoring: with its helper open, as set there; without it, as it is
    /// heard now (a kept take or a file placed on the track ends it).
    pub(super) fn monitoring(&self, t: TrackId) -> bool {
        if self.rec.open == Some(t) { self.rec_of(t).monitor } else { self.hears_input(t) }
    }

    /// Whether the engine sends `t` (a group: any of its channels) its input.
    fn hears_input(&self, t: TrackId) -> bool {
        let s = self.studio.engine.session();
        let on = |t: TrackId| s.track(t).is_some_and(|x| x.mixer.input_monitor);
        if self.studio.is_group(t) { self.studio.members(t).into_iter().any(on) } else { on(t) }
    }

    /// The monitor toggle, in the helper or the inspector: heard at once, or no more.
    fn monitor_pressed(&mut self, t: TrackId) {
        let on = !self.monitoring(t);
        let helper = self.rec.open == Some(t);
        if on && !helper {
            self.rec.note = None;
            self.open_input();
            if self.rec.recorder.is_none() {
                let why = self.rec.note.clone().unwrap_or_else(|| "no audio input".into());
                self.status = Some((why, Instant::now()));
                return;
            }
        }
        if !on && helper {
            self.rec.heard_before = false;
        }
        self.set_rec(t, |r| r.monitor = on);
        self.hear_input(t, on);
        if on && !helper && !self.hears_input(t) {
            self.status = Some(("the picked inputs have no channels in this group yet: they are heard after a take".into(), Instant::now()));
        }
    }

    /// Track `t`'s helper opens: whether its input was heard already is kept for its close.
    pub(super) fn helper_opens(&mut self, t: TrackId) {
        self.rec.heard_before = self.hears_input(t);
    }

    /// Track `t`'s helper closed: its input is heard on only if it was before the helper opened
    /// and no take was kept (the track plays the take then).
    pub(super) fn helper_closed(&mut self, t: TrackId) {
        let before = std::mem::take(&mut self.rec.heard_before) && self.studio.engine.session().track(t).is_some();
        // (Picking a piece put it on the track, its input unheard: thrown away, heard again.)
        if before || self.hears_input(t) {
            self.hear_input(t, before);
        }
    }

    /// Whether anything needs the input device open: a helper, the input section in the
    /// inspector, a track monitoring.
    pub(super) fn wants_input(&self) -> bool {
        self.rec.open.is_some() || self.sing.listening() || self.input_shown().is_some() || self.audio.iter().any(|a| self.hears_input(a.track))
    }

    /// The audio track whose input section is open in the inspector.
    pub(super) fn input_shown(&self) -> Option<TrackId> {
        match self.tab() {
            crate::model::mix::Channel::Audio(t) if self.view.input_open => Some(TrackId(t)),
            _ => None,
        }
    }

    /// Track `t`'s input as set now, heard if it is monitoring.
    pub(super) fn route_monitor(&mut self, t: TrackId) {
        self.hear_input(t, self.monitoring(t));
    }

    /// Track `t` hears its input, as set, or not (naming another input is an undo
    /// step, as the engine keeps it).
    fn hear_input(&mut self, t: TrackId, on: bool) {
        let rec = self.rec_of(t);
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
    /// renders offline without one).
    pub(super) fn set_click(&mut self, on: bool) {
        self.player.set_click(Some(on));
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

    /// Session samples a beat (a quarter note).
    pub(super) fn samples_per_beat(&self) -> f64 {
        self.studio.samples_at(soundcraft_time::TICKS_PER_QUARTER) as f64
    }

    /// An audio take on `t` starts now: the recorder armed, playback started if stopped, the
    /// lane open (see `app::rec_lane`).
    pub(super) fn start_take(&mut self, t: TrackId) -> Result<(), String> {
        if self.rec.take.is_some() || self.rec.lane.is_some() {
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
        let origin = self.studio.samples_at(self.studio.loop_range().0) + self.player.region_back();
        let raw = self.takes_dir().join(format!("raw-{}-{}.wav", t.0, crate::model::project::new_id()));
        let files = TakeFiles { samples: soundcraft_engine::io::take_file_samples(rate, session_rate), part: soundcraft_engine::io::take_part };
        let recorder = self.rec.recorder.as_mut().ok_or("no audio input")?;
        recorder.arm(vec![(t, ins.clone(), raw.clone())], files)?;
        let multi = rec.multi.then_some(ins);
        self.rec.take = Some(Take { track: t, start: now, origin, raw, rec, multi, plan: self.take_plan(), stopping: None });
        self.rec.note = None;
        let spb = self.samples_per_beat().max(1.0);
        self.rec_lane_begin(t, false, (now - origin) as f64 / spb, false);
        Ok(())
    }

    /// Space while a take records: it stops (the arrangement plays on) and its lane waits for a
    /// pick. Returns whether a take took the key.
    pub(super) fn rec_space(&mut self) -> bool {
        self.rec_lane_space()
    }

    /// The audio take stops: the recorder runs on for the tail, then the lane takes it.
    pub(super) fn stop_take(&mut self) -> bool {
        let Some(take) = &self.rec.take else { return false };
        if take.stopping.is_some() {
            return true;
        }
        let (now, _) = self.heard_now();
        let end = (now - take.start) as f64 / self.samples_per_beat().max(1.0);
        // A made-up input (tests, the look) has delivered everything already.
        let wait = if self.rec.fake_clock.is_some() { Duration::ZERO } else { TAIL };
        if let Some(take) = &mut self.rec.take {
            take.stopping = Some(Instant::now() + wait);
        }
        self.rec_lane_stopped(end);
        true
    }

    /// Esc while a take is on its way or picked: it is thrown away. Returns whether it took the
    /// key.
    pub(super) fn rec_escape(&mut self) -> bool {
        if self.rec.lane.is_none() {
            return false;
        }
        self.rec_lane_discard();
        true
    }

    /// Stops the recorder and throws the take's raw files away (the lane is the caller's).
    pub(super) fn cancel_take(&mut self) {
        let Some(take) = self.rec.take.take() else { return };
        if let Some(r) = &mut self.rec.recorder {
            let (files, _) = r.finish();
            for (_, f) in files {
                let _ = std::fs::remove_file(f);
            }
        }
        let _ = std::fs::remove_file(&take.raw);
    }

    /// Every tick: the meter, and a take's progress (its peaks into the lane; once stopped and
    /// the tail in, the take to the lane).
    pub(super) fn rec_tick(&mut self) {
        let now = Instant::now();
        let dt = self.rec.last_meter.map_or(0.0, |l| now.duration_since(l).as_secs_f32()).min(0.25);
        self.rec.last_meter = Some(now);
        let mut level = None;
        let shown = self.input_shown();
        if shown.is_none() {
            self.rec.side = Levels::default();
        }
        let n = self.input_channels();
        if (self.rec.open.is_some() || shown.is_some())
            && let Some(peaks) = self.rec.recorder.as_ref().map(Recorder::take_peaks)
        {
            if let Some(t) = self.rec.open {
                let rec = self.rec_of(t);
                level = Some(step_levels(&inputs(&rec, n), rec.gain_db as f32, &peaks, dt, &mut self.rec.levels));
            }
            if let Some(t) = shown {
                let rec = self.rec_of(t);
                step_levels(&inputs(&rec, n), rec.gain_db as f32, &peaks, dt, &mut self.rec.side);
            }
        }
        let Some(take) = &self.rec.take else { return };
        if self.take_plan() != take.plan {
            self.rec_lane_fail("the tempo or the arrangement changed: take cancelled");
            return;
        }
        if let Some(trouble) = self.rec.recorder.as_mut().and_then(Recorder::trouble) {
            self.rec_lane_fail(&format!("take cancelled: {trouble:?}").to_lowercase());
            return;
        }
        match take.stopping {
            None => {
                // The transport stopped some other way: the take ends there.
                if !self.player.is_playing() && self.rec.fake_clock.is_none() {
                    self.stop_take();
                    return;
                }
                let (at, _) = self.heard_now();
                let beat = (at - take.start) as f64 / self.samples_per_beat().max(1.0);
                self.rec_lane_peak(beat, level.unwrap_or(0.0));
            }
            Some(when) if now >= when => {
                let r = self.finish_capture();
                if let Err(e) = r {
                    self.rec_lane_fail(&e);
                }
            }
            Some(_) => {}
        }
    }

    /// The take, stopped and its tail in, read back and handed to the lane.
    fn finish_capture(&mut self) -> Result<(), String> {
        let Some(take) = self.rec.take.take() else { return Ok(()) };
        let recorder = self.rec.recorder.as_mut().ok_or("no audio input")?;
        let started = recorder.take_started();
        let rate = recorder.sample_rate;
        let (files, problem) = recorder.finish();
        let session_rate = self.studio.engine.session().sample_rate.hz();
        let mut channels: Vec<Vec<f32>> = Vec::new();
        for (_, f) in &files {
            let (ch, _) = recording::read_wav(f)?;
            if channels.is_empty() {
                channels = ch;
            } else {
                for (c, more) in channels.iter_mut().zip(ch) {
                    c.extend(more);
                }
            }
            let _ = std::fs::remove_file(f);
        }
        let _ = std::fs::remove_file(&take.raw);
        let started = started.ok_or("the input sent nothing: no take")?;
        // The take's first sample on the free clock.
        let heard = match self.rec.fake_clock {
            Some(c) => c,
            None => self.player.heard().unwrap_or((self.player.free_position(), clock::now_ns())),
        };
        let first = clock::position_at(heard, started, session_rate);
        let gain = 10f32.powf(take.rec.gain_db as f32 / 20.0);
        let captured = super::rec_lane::Captured {
            channels,
            rate,
            first,
            start: take.start,
            gain,
            multi: take.multi,
            dir: take.raw.parent().map_or_else(|| self.takes_dir(), Path::to_path_buf),
            problem: problem.map(|p| format!("{p:?}").to_lowercase()),
        };
        self.rec_lane_audio(captured);
        Ok(())
    }

    /// The piece `r` (capture beats) of the lane's audio take placed as its track's loop, on
    /// the bars it was played on: one undo step. Returns the files written.
    pub(super) fn place_audio_selection(&mut self, r: Region) -> Result<Vec<PathBuf>, String> {
        let lane = self.rec.lane.as_ref().ok_or("no take")?;
        let c = lane.audio.as_ref().ok_or("no take")?;
        let t = lane.track;
        let session_rate = self.studio.engine.session().sample_rate.hz();
        let spb = lane.spb;
        let bar = lane.cap.bar;
        let from = c.start + (r.from * spb).round() as i64;
        let len = (r.beats() * spb).round() as i64;
        let piece = recording::kept_span(&c.channels, (c.rate, session_rate), (c.first, from), len, c.gain);
        // A loop shorter than half a bar: written over until it is (all its copies alike).
        let reps = rec_take::audio_repeats(r.beats() / bar);
        let piece: Vec<Vec<f32>> = piece.iter().map(|ch| ch.repeat(reps as usize)).collect();
        let id = crate::model::project::new_id();
        let mut paths = Vec::new();
        let mut files = Vec::new();
        match &c.multi {
            Some(ins) => {
                for (input, ch) in ins.iter().zip(&piece) {
                    let path = c.dir.join(format!("take-{}-{}-{id}.wav", t.0, input + 1));
                    recording::write_wav(&path, std::slice::from_ref(ch), c.rate)?;
                    paths.push(path.to_str().ok_or("the take's path is not text")?.to_string());
                    files.push(path);
                }
            }
            None => {
                let path = c.dir.join(format!("take-{}-{id}.wav", t.0));
                recording::write_wav(&path, &piece, c.rate)?;
                paths.push(path.to_str().ok_or("the take's path is not text")?.to_string());
                files.push(path);
            }
        }
        let bars = r.beats() * f64::from(reps) / bar;
        let arrangement = self.studio.total_ticks() as f64 / self.studio.ticks_per_bar().max(1) as f64;
        let tpq = soundcraft_time::TICKS_PER_QUARTER as f64;
        let at = lane.cap.origin + r.from;
        // Heard in a loop region's later round: back where it sounded.
        let at = at + lane.folded_by((at * tpq).round() as i64) as f64 / tpq;
        let phase = rec_take::audio_phase(at / bar, bars, arrangement);
        let multi = c.multi.clone();
        let r = self.place_audio_take(t, &paths, multi.as_deref(), bars, phase);
        if r.is_err() {
            for f in &files {
                let _ = std::fs::remove_file(f);
            }
        }
        r.map(|()| files)
    }

    /// The files at `paths` (one, or one per input of a multitrack take) become audio track
    /// `t`'s loop, `bars` long on phase `phase`: one undo step (the track's audio before stays
    /// in the session's files).
    fn place_audio_take(&mut self, t: TrackId, paths: &[String], multi: Option<&[usize]>, bars: f64, phase: f64) -> Result<(), String> {
        let key = self.studio.gesture("record");
        let r = self.place_audio_take_in(&key, t, paths, multi, bars, phase);
        self.studio.end_gesture();
        r?;
        self.sync();
        Ok(())
    }

    /// [`Self::place_audio_take`] within gesture `key` (the caller ends it and syncs).
    pub(super) fn place_audio_take_in(&mut self, key: &str, t: TrackId, paths: &[String], multi: Option<&[usize]>, bars: f64, phase: f64) -> Result<(), String> {
        let key = key.to_string();
        let mark = self.new_mark();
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
        let layout = Layout { mode: Mode::Loop, start: 0.0, bars, semitones: 0.0, stretch: None, window: None, phase: Some(phase) };
        s.group = match multi {
            Some(ins) => Some(self.place_group_take(&key, t, ins, paths, layout)?),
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
    }

    /// Whether `rec`'s picks fit (see `crate::multitrack::MAX_CHANNELS`): the channels track `t`
    /// would have beyond those it has.
    fn room_for_picks(&self, t: TrackId, rec: &Rec) -> Result<(), String> {
        let want = crate::multitrack::picks(rec, self.input_channels()).len();
        let has = self.studio.members(t).len();
        self.studio.room_for_channels(want.saturating_sub(has))
    }
}

/// The rec button's message.
pub fn toggle(t: u64) -> Message {
    Message::Rec(RecMsg::Toggle(t))
}

#[cfg(test)]
mod tests {
    use super::*;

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
