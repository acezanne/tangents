//! Audio loops that keep their pitch at any tempo ("keep pitch", on by default for loops made in
//! tangents; a track setting, see `settings::TrackSettings::keep_pitch`).
//!
//! A loop still follows the tempo by its clips' vari-speed (see `audio_tracks`), which moves its
//! pitch with the tempo. With keep pitch on, the engine plays it instead from a stretched copy of
//! its window (`soundcraft_mix::Stretches`): the same length at this tempo, its pitch as
//! recorded. The copy is rendered here, off the audio thread:
//!
//! - every change of the session (a tempo, the loop's bars or window, the setting itself) works
//!   out what each loop needs ([`Spec`]); one that differs is asked of a worker thread, which
//!   waits for the requests to stop for a moment (a tempo dragged asks again and again) and
//!   renders the latest;
//! - until it is there the loop plays on from the copy it had, read faster or slower (only the
//!   tempo change moves its pitch, briefly), or, for a new file or window, at plain vari-speed:
//!   never silent;
//! - a finished copy goes into a new table, which the player swaps in whole at its next block
//!   (`Player::set_stretches`) and the bounce plays from (`Engine::stretches`). A bounce or an
//!   export first renders whatever is still missing ([`Studio::settle_stretches`]), so it
//!   always plays what the loops are asked to.
//!
//! Its waveform needs no copy of its own: onsets land exactly at their place times the ratio and
//! the windows in between follow the same line, so the file's waveform drawn over the loop's
//! bars (as always) is the stretched audio's shape.

use crate::audio_tracks::{AudioTrack, window_in};
use crate::model::audio::{self, Mode};
use crate::studio::Studio;
use soundcraft_engine::model::{SourceAudio, SourceId, TrackId};
use soundcraft_mix::{Stretched, Stretches};
use std::collections::HashMap;
use std::sync::mpsc::{self, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

/// How long requests must stop before the worker renders (a dragged tempo).
const SETTLE: Duration = Duration::from_millis(80);

/// What a loop's stretched copy is made of and for.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Spec {
    pub source: SourceId,
    /// The window in the file's frames.
    pub from: i64,
    pub frames: i64,
    /// The copy's length (the window's bars at this tempo) and the clips' vari-speed.
    pub out_len: i64,
    pub ratio: f64,
    /// Its transposition, semitones (see `app::transpose`).
    pub semis: i8,
}

impl Spec {
    /// The same audio (a tempo change only moves the window's rounding by a frame or so).
    fn same_audio(&self, o: &Spec) -> bool {
        self.source == o.source && self.semis == o.semis && (self.from - o.from).abs() <= 2 && (self.frames - o.frames).abs() <= 2
    }

    /// What a copy of it weighs, bytes.
    pub fn bytes(&self, channels: usize) -> usize {
        usize::try_from(self.out_len.max(0)).unwrap_or(0) * channels.max(1) * std::mem::size_of::<f32>()
    }
}

/// The transposed copies kept at most, bytes, over all loops (beyond the one each loop plays and
/// the one waiting for the bar, which are always made).
pub const MAX_SHIFT_BYTES: usize = 384 << 20;

/// A transposed loop (see `app::transpose`): its schedule (from which free-clock sample which
/// transposition plays, oldest first) and the transpositions to have copies of, most needed
/// first (those of the schedule first).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct LoopShift {
    pub schedule: Vec<(i64, i8)>,
    pub want: Vec<i8>,
}

impl LoopShift {
    /// The transposition in force last (what a bounce plays).
    pub fn latest(&self) -> i8 {
        self.schedule.last().map_or(0, |s| s.1)
    }
}

type Key = (TrackId, i8);

struct Job {
    key: Key,
    spec: Spec,
    audio: Arc<SourceAudio>,
    rate: f64,
}

type Done = Arc<Mutex<Vec<(Key, Spec, Arc<Stretched>)>>>;

/// The copies: made, asked for, and the worker that makes them.
#[derive(Default)]
pub struct Cache {
    made: HashMap<Key, (Spec, Arc<Stretched>)>,
    asked: HashMap<Key, Spec>,
    table: Arc<Stretches>,
    tx: Option<Sender<Job>>,
    done: Done,
    /// The transposed loops (none: as recorded).
    shifts: HashMap<TrackId, LoopShift>,
    /// The cap on transposed copies (none: [`MAX_SHIFT_BYTES`]; tests set a small one).
    pub(crate) budget: Option<usize>,
}

/// The stretched copy for `spec` from `audio`.
fn render(spec: Spec, audio: &SourceAudio, rate: f64) -> Stretched {
    let from = usize::try_from(spec.from.max(0)).unwrap_or(0);
    let to = from + usize::try_from(spec.frames.max(1)).unwrap_or(1);
    let channels: Vec<&[f32]> = audio.buffer.channels.iter().map(|c| c.get(from..to.min(c.len())).unwrap_or(&[])).collect();
    let out = soundcraft_mix::shift_loop(&channels, usize::try_from(spec.out_len.max(1)).unwrap_or(1), rate, spec.semis);
    Stretched { source: spec.source, from: spec.from, frames: spec.frames, ratio: spec.ratio, audio: out, semis: spec.semis }
}

impl Cache {
    fn sender(&mut self) -> Option<&Sender<Job>> {
        if self.tx.is_none() {
            let (tx, rx) = mpsc::channel::<Job>();
            let done = Arc::clone(&self.done);
            let spawned = std::thread::Builder::new().name("tangents-stretch".into()).spawn(move || {
                while let Ok(first) = rx.recv() {
                    let mut pending: Vec<Job> = vec![first];
                    // Wait for the requests to stop, keeping the latest of each copy (in the
                    // order asked: the most needed first).
                    loop {
                        match rx.recv_timeout(SETTLE) {
                            Ok(j) => {
                                pending.retain(|p| p.key != j.key);
                                pending.push(j);
                            }
                            Err(RecvTimeoutError::Timeout) => break,
                            Err(RecvTimeoutError::Disconnected) => return,
                        }
                    }
                    for j in pending {
                        let s = Arc::new(render(j.spec, &j.audio, j.rate));
                        done.lock().unwrap_or_else(PoisonError::into_inner).push((j.key, j.spec, s));
                    }
                }
            });
            match spawned {
                Ok(_) => self.tx = Some(tx),
                Err(e) => crate::applog::line(&format!("no stretch worker: {e}")),
            }
        }
        self.tx.as_ref()
    }
}

impl Studio {
    /// The loops that keep their pitch, as the settings say.
    pub fn set_keep_pitch(&mut self, tracks: impl IntoIterator<Item = TrackId>) {
        self.keep_pitch = tracks.into_iter().collect();
    }

    pub fn keeps_pitch(&self, t: TrackId) -> bool {
        // A group's channel: the group's.
        self.keep_pitch.contains(&t) || self.keep_pitch.contains(&self.shown_as(t))
    }

    /// The transposed loops (see `app::transpose`); the others play as recorded.
    pub fn set_loop_shifts(&mut self, shifts: HashMap<TrackId, LoopShift>) {
        self.stretch.shifts = shifts;
    }

    pub fn loop_shifts(&self) -> &HashMap<TrackId, LoopShift> {
        &self.stretch.shifts
    }

    pub fn loop_shift(&self, t: TrackId) -> Option<&LoopShift> {
        self.stretch.shifts.get(&t).or_else(|| self.stretch.shifts.get(&self.shown_as(t)))
    }

    /// What loop `a`'s stretched copy is made of and for, as `lay_out` lays it out (none: not a
    /// loop, or no file), as recorded.
    pub fn loop_spec(&self, a: &AudioTrack) -> Option<Spec> {
        if a.layout.mode != Mode::Loop || a.missing {
            return None;
        }
        let source = a.source?;
        let frames = a.frames.max(1);
        let tpb = self.ticks_per_bar() as f64;
        let whole = a.layout.bars.clamp(0.5, audio::MAX_FILE_BARS);
        let whole_ticks = ((whole * tpb).round() as i64).max(1);
        let ratio = (self.samples_at(whole_ticks) as f64 / frames as f64).max(1e-6);
        let (from, bars) = window_in(a.layout.window, whole);
        let len = ((bars * tpb).round() as i64).max(1);
        let frames_in = |ticks: i64| (self.samples_at(ticks) as f64 / ratio).round() as i64;
        let skip = frames_in((from * tpb).round() as i64).clamp(0, frames - 1);
        let in_len = frames_in(len).clamp(1, frames - skip);
        let out_len = (self.samples_at(len) - self.samples_at(0)).max(1);
        Some(Spec { source, from: skip, frames: in_len, out_len, ratio, semis: 0 })
    }

    /// The copies wanted now, most needed first: per loop keeping its pitch, those its schedule
    /// plays (always), then the others it may need (a chord to come), while the transposed ones
    /// fit in [`MAX_SHIFT_BYTES`].
    fn stretch_wants(&self) -> Vec<(Key, Spec)> {
        let mut first = Vec::new();
        let mut later = Vec::new();
        // As they play: a group's channels each (see `crate::multitrack`).
        for a in self.sounding_audio().iter().filter(|a| self.keeps_pitch(a.track)) {
            let Some(spec) = self.loop_spec(a) else { continue };
            match self.loop_shift(a.track) {
                None => first.push(((a.track, 0), spec)),
                Some(sh) => {
                    let mut seen: Vec<i8> = Vec::new();
                    for (k, semis) in sh.schedule.iter().rev().map(|s| s.1).chain(sh.want.iter().copied()).enumerate() {
                        if seen.contains(&semis) {
                            continue;
                        }
                        seen.push(semis);
                        let w = ((a.track, semis), Spec { semis, ..spec });
                        // The latest and the one before it are always made.
                        if k < 2 && sh.schedule.len() > k { first.push(w) } else { later.push(w) }
                    }
                    if sh.schedule.is_empty() && !seen.contains(&0) {
                        first.push(((a.track, 0), spec));
                    }
                }
            }
        }
        let channels = |t: TrackId| {
            self.sounding_audio()
                .iter()
                .find(|a| a.track == t)
                .and_then(|a| a.source)
                .and_then(|s| self.engine.session().pool.get(s))
                .map_or(2, |a| a.buffer.channels.len())
        };
        let mut used: usize = first.iter().filter(|(k, _)| k.1 != 0).map(|(k, s)| s.bytes(channels(k.0))).sum();
        for w in later {
            let b = w.1.bytes(channels(w.0.0));
            if used + b <= self.stretch.budget.unwrap_or(MAX_SHIFT_BYTES) {
                used += b;
                first.push(w);
            }
        }
        first
    }

    /// Brings the copies up to date with the session: drops those no longer wanted (or of other
    /// audio), asks for those that differ, takes in those made. True when the table changed.
    pub fn sync_stretches(&mut self) -> bool {
        let wants = self.stretch_wants();
        let want = |k: &Key| wants.iter().find(|w| w.0 == *k).map(|w| w.1);
        let mut changed = false;
        let c = &mut self.stretch;
        let before = c.made.len();
        c.made.retain(|k, (spec, _)| want(k).is_some_and(|w| w.same_audio(spec)));
        changed |= c.made.len() != before;
        c.asked.retain(|k, _| want(k).is_some());
        let done: Vec<_> = std::mem::take(&mut *c.done.lock().unwrap_or_else(PoisonError::into_inner));
        for (k, spec, s) in done {
            if want(&k) == Some(spec) {
                c.made.insert(k, (spec, s));
                changed = true;
            }
        }
        let rate = self.engine.session().sample_rate.as_f64();
        let mut ask = Vec::new();
        for (k, w) in &wants {
            let made = self.stretch.made.get(k).is_some_and(|(s, _)| s == w);
            if !made
                && self.stretch.asked.get(k) != Some(w)
                && let Some(audio) = self.engine.session().pool.get(w.source)
            {
                ask.push(Job { key: *k, spec: *w, audio: Arc::clone(audio), rate });
            }
        }
        for j in ask {
            self.stretch.asked.insert(j.key, j.spec);
            if let Some(tx) = self.stretch.sender() {
                let _ = tx.send(j);
            }
        }
        // A new schedule is a new table even with the same copies.
        let schedules = self.schedules();
        if changed || schedules != self.stretch.table.schedules() {
            self.publish_stretches();
            changed = true;
        }
        changed
    }

    /// Renders now whatever a bounce plays and is still missing: each loop's latest
    /// transposition (a bounce plays it throughout, see `Stretches`).
    pub fn settle_stretches(&mut self) {
        self.sync_stretches();
        let rate = self.engine.session().sample_rate.as_f64();
        let mut changed = false;
        for a in self.sounding_audio() {
            if !self.keeps_pitch(a.track) {
                continue;
            }
            let Some(spec) = self.loop_spec(&a) else { continue };
            let semis = self.loop_shift(a.track).map_or(0, LoopShift::latest);
            let w = Spec { semis, ..spec };
            if self.stretch.made.get(&(a.track, semis)).is_some_and(|(s, _)| *s == w) {
                continue;
            }
            if let Some(audio) = self.engine.session().pool.get(w.source).cloned() {
                self.stretch.made.insert((a.track, semis), (w, Arc::new(render(w, &audio, rate))));
                changed = true;
            }
        }
        if changed {
            self.publish_stretches();
        }
    }

    /// Whether a copy is still being made.
    pub fn stretching(&self) -> bool {
        self.stretch.asked.iter().any(|(k, a)| self.stretch.made.get(k).is_none_or(|(m, _)| m != a))
    }

    /// The table the player and the bounce play loops from.
    pub fn stretch_table(&self) -> Arc<Stretches> {
        Arc::clone(&self.stretch.table)
    }

    fn schedules(&self) -> Vec<(TrackId, Vec<(i64, i8)>)> {
        let mut v: Vec<_> = self
            .stretch
            .shifts
            .iter()
            .filter(|(t, _)| self.keeps_pitch(**t))
            // A group's schedule is each of its channels' (see `crate::multitrack`).
            .flat_map(|(t, s)| self.playing_tracks(*t).into_iter().map(move |m| (m, s.schedule.clone())))
            .filter(|(_, s)| !s.is_empty())
            .collect();
        v.sort_by_key(|(t, _)| t.0);
        v
    }

    fn publish_stretches(&mut self) {
        let mut entries: Vec<_> = self.stretch.made.iter().map(|(k, (_, s))| (k.0, Arc::clone(s))).collect();
        entries.sort_by_key(|(t, s)| (t.0, s.semis));
        self.stretch.table = Arc::new(Stretches::new(entries).with_schedules(self.schedules()));
        self.engine.stretches = (!self.stretch.table.is_empty()).then(|| Arc::clone(&self.stretch.table));
    }
}

#[cfg(test)]
mod tests {
    use crate::studio::Studio;
    use soundcraft_engine::model::TrackId;

    /// A loop of a 440 Hz sine, one bar at 120 bpm, in a two-bar arrangement with the drums
    /// muted; keeping its pitch or not.
    fn sine_loop(keep: bool) -> (Studio, TrackId, crate::tempdir::TempDir) {
        let mut s = Studio::new().unwrap();
        s.action("bars", |s, k| s.set_bars(k, 2)).unwrap();
        let rate = s.engine.session().sample_rate.hz();
        let dir = crate::tempdir::TempDir::new("tangents-keep");
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("sine.wav");
        let n = 2 * rate as usize;
        let sine: Vec<f32> = (0..n).map(|i| (0.5 * (std::f64::consts::TAU * 440.0 * i as f64 / f64::from(rate)).sin()) as f32).collect();
        crate::audio_tracks::fixtures::write_wav(&path, &sine, rate).unwrap();
        let t = s.action("audio", |s, k| s.import_audio(k, path.to_str().unwrap())).unwrap();
        s.action("mute drums", |s, k| {
            let d = s.drums;
            s.set_mute(k, d, true)
        })
        .unwrap();
        if keep {
            s.set_keep_pitch([t]);
        }
        (s, t, dir)
    }

    /// The bounce's left channel and the mean frequency of its middle (rising zero crossings).
    fn bounced(s: &mut Studio, dir: &std::path::Path) -> (Vec<f32>, f64) {
        let out = dir.join(format!("bounce-{}.wav", crate::model::project::new_id()));
        s.bounce(&out).unwrap();
        let (ch, rate) = crate::recording::read_wav(&out).unwrap();
        let x = ch[0].clone();
        let mid = &x[x.len() / 8..x.len() * 7 / 8];
        let ups: Vec<f64> =
            mid.windows(2).enumerate().filter(|(_, w)| w[0] < 0.0 && w[1] >= 0.0).map(|(i, w)| i as f64 + f64::from(w[0] / (w[0] - w[1]))).collect();
        let hz = (ups.len() - 1) as f64 / ((ups[ups.len() - 1] - ups[0]) / f64::from(rate));
        (x, hz)
    }

    fn cents(a: f64, b: f64) -> f64 {
        1200.0 * (a / b).log2()
    }

    fn shift(s: &mut Studio, t: TrackId, schedule: Vec<(i64, i8)>, want: Vec<i8>) {
        s.set_loop_shifts([(t, super::LoopShift { schedule, want })].into_iter().collect());
    }

    #[test]
    fn a_transposed_loop_bounces_at_its_new_pitch_and_its_bars() {
        let (mut s, t, dir) = sine_loop(true);
        let (plain, _) = bounced(&mut s, &dir);
        for semis in [4i8, -6] {
            shift(&mut s, t, vec![(i64::MIN, semis)], Vec::new());
            let (x, hz) = bounced(&mut s, &dir);
            let want = 440.0 * 2f64.powf(f64::from(semis) / 12.0);
            assert!(cents(hz, want).abs() < 5.0, "{semis:+}: {hz} Hz for {want} ({:+.2} c)", cents(hz, want));
            assert_eq!(x.len(), plain.len(), "the same length");
            let a = s.audio_tracks().into_iter().find(|a| a.track == t).unwrap();
            let spec = s.loop_spec(&a).unwrap();
            assert_eq!(s.stretch_table().get(t).unwrap().len() as i64, spec.out_len, "exactly its bars");
        }
        // Back to none: the copy as before, bit for bit.
        s.set_loop_shifts(Default::default());
        assert_eq!(bounced(&mut s, &dir).0, plain);
    }

    #[test]
    fn copies_ahead_stay_under_the_cap_and_the_schedule_is_always_made() {
        let (mut s, t, _dir) = sine_loop(true);
        let a = s.audio_tracks().into_iter().find(|a| a.track == t).unwrap();
        let one = s.loop_spec(&a).unwrap().bytes(1);
        s.stretch.budget = Some(one * 3);
        shift(&mut s, t, vec![(i64::MIN, 0), (1_000, 5)], vec![5, 0, 2, -2, 3, -3, 7, -5]);
        let wants: Vec<i8> = s.stretch_wants().iter().map(|w| w.0.1).collect();
        // The schedule's two (5 and 0; as recorded is not counted against the cap), then those
        // that fit: three transposed copies in all.
        assert_eq!(wants, [5, 0, 2, -2]);
        s.stretch.budget = Some(0);
        assert_eq!(s.stretch_wants().iter().map(|w| w.0.1).collect::<Vec<_>>(), [5, 0], "over the cap: what plays and what waits");
    }

    #[test]
    fn a_loop_keeping_its_pitch_bounces_at_its_pitch_at_any_tempo_and_its_bars() {
        for bpm in [100.0, 132.0, 150.0] {
            let (mut s, t, dir) = sine_loop(true);
            s.action("tempo", |s, k| s.set_tempo(k, bpm)).unwrap();
            let (x, hz) = bounced(&mut s, &dir);
            assert!(cents(hz, 440.0).abs() < 3.0, "{bpm} bpm: {hz} Hz ({:+.2} cents)", cents(hz, 440.0));
            // Two bars at this tempo, the loop tiled exactly: the copy is one bar long.
            let bar = s.samples_at(s.ticks_per_bar());
            assert_eq!(x.len() as i64, s.samples_at(2 * s.ticks_per_bar()), "{bpm} bpm");
            let k = s.stretch_table();
            let entry = k.get(t).unwrap();
            assert_eq!(entry.len() as i64, bar);
            let clip = s.engine.session().track(t).unwrap().clips()[0].clone();
            assert!((entry.ratio - clip.stretch).abs() < 1e-12, "made for the clips' speed");
            let _ = std::fs::remove_dir_all(dir);
        }
    }

    #[test]
    fn off_it_plays_by_speed_as_before() {
        let (mut s, _, dir) = sine_loop(false);
        s.action("tempo", |s, k| s.set_tempo(k, 100.0)).unwrap();
        let (off, hz) = bounced(&mut s, &dir);
        assert!(cents(hz, 440.0 * 100.0 / 120.0).abs() < 3.0, "vari-speed: {hz} Hz");
        assert!(s.stretch_table().is_empty() && s.engine.stretches.is_none());
        // And on, then off again: the very same bounce as never on.
        s.set_keep_pitch([s.audio_tracks()[0].track]);
        let (on, _) = bounced(&mut s, &dir);
        assert_ne!(on, off);
        s.set_keep_pitch([]);
        s.sync_stretches();
        let (again, _) = bounced(&mut s, &dir);
        assert_eq!(again, off, "bit for bit");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn the_worker_makes_the_copy_and_a_tempo_change_keeps_the_old_one_till_then() {
        let (mut s, t, dir) = sine_loop(true);
        assert!(s.sync_stretches() || s.stretching());
        let wait = |s: &mut Studio| {
            for _ in 0..400 {
                s.sync_stretches();
                if !s.stretching() {
                    return;
                }
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
            panic!("no copy came");
        };
        wait(&mut s);
        let first = s.stretch_table();
        assert!(first.get(t).is_some());
        s.action("tempo", |s, k| s.set_tempo(k, 110.0)).unwrap();
        s.sync_stretches();
        assert!(s.stretching(), "asked again");
        assert!(s.stretch_table().get(t).is_some(), "the old copy plays on meanwhile");
        wait(&mut s);
        let second = s.stretch_table();
        assert!(!std::sync::Arc::ptr_eq(&first, &second));
        let clip = s.engine.session().track(t).unwrap().clips()[0].clone();
        assert!((second.get(t).unwrap().ratio - clip.stretch).abs() < 1e-12);
        // Another window: the old copy goes at once (its audio is another).
        s.set_loop_extras([(t, crate::audio_tracks::LoopExtra { window: Some((0.0, 0.5)), phase: None })]);
        let l = s.audio_track(t).unwrap().layout;
        s.action("window", |s, k| s.lay_out(k, t, l)).unwrap();
        s.sync_stretches();
        assert!(s.stretch_table().get(t).is_none(), "plain speed until the new one comes");
        wait(&mut s);
        assert_eq!(s.stretch_table().get(t).unwrap().len() as i64, s.samples_at(s.ticks_per_bar() / 2));
        let _ = std::fs::remove_dir_all(dir);
    }
}
