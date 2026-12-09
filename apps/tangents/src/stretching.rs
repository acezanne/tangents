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
}

impl Spec {
    /// The same audio (a tempo change only moves the window's rounding by a frame or so).
    fn same_audio(&self, o: &Spec) -> bool {
        self.source == o.source && (self.from - o.from).abs() <= 2 && (self.frames - o.frames).abs() <= 2
    }
}

struct Job {
    track: TrackId,
    spec: Spec,
    audio: Arc<SourceAudio>,
    rate: f64,
}

type Done = Arc<Mutex<Vec<(TrackId, Spec, Arc<Stretched>)>>>;

/// The copies: made, asked for, and the worker that makes them.
#[derive(Default)]
pub struct Cache {
    made: HashMap<TrackId, (Spec, Arc<Stretched>)>,
    asked: HashMap<TrackId, Spec>,
    table: Arc<Stretches>,
    tx: Option<Sender<Job>>,
    done: Done,
}

/// The stretched copy for `spec` from `audio`.
fn render(spec: Spec, audio: &SourceAudio, rate: f64) -> Stretched {
    let from = usize::try_from(spec.from.max(0)).unwrap_or(0);
    let to = from + usize::try_from(spec.frames.max(1)).unwrap_or(1);
    let channels: Vec<&[f32]> = audio.buffer.channels.iter().map(|c| c.get(from..to.min(c.len())).unwrap_or(&[])).collect();
    let out = soundcraft_mix::stretch_loop(&channels, usize::try_from(spec.out_len.max(1)).unwrap_or(1), rate);
    Stretched { source: spec.source, from: spec.from, frames: spec.frames, ratio: spec.ratio, audio: out }
}

impl Cache {
    fn sender(&mut self) -> Option<&Sender<Job>> {
        if self.tx.is_none() {
            let (tx, rx) = mpsc::channel::<Job>();
            let done = Arc::clone(&self.done);
            let spawned = std::thread::Builder::new().name("tangents-stretch".into()).spawn(move || {
                while let Ok(first) = rx.recv() {
                    let mut pending: Vec<Job> = vec![first];
                    // Wait for the requests to stop, keeping the latest of each track.
                    loop {
                        match rx.recv_timeout(SETTLE) {
                            Ok(j) => {
                                pending.retain(|p| p.track != j.track);
                                pending.push(j);
                            }
                            Err(RecvTimeoutError::Timeout) => break,
                            Err(RecvTimeoutError::Disconnected) => return,
                        }
                    }
                    for j in pending {
                        let s = Arc::new(render(j.spec, &j.audio, j.rate));
                        done.lock().unwrap_or_else(PoisonError::into_inner).push((j.track, j.spec, s));
                    }
                }
            });
            match spawned {
                Ok(_) => self.tx = Some(tx),
                Err(e) => eprintln!("tangents: no stretch worker: {e}"),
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
        self.keep_pitch.contains(&t)
    }

    /// What loop `a`'s stretched copy is made of and for, as `lay_out` lays it out (none: not a
    /// loop, or no file).
    pub fn loop_spec(&self, a: &AudioTrack) -> Option<Spec> {
        if a.layout.mode != Mode::Loop || a.missing {
            return None;
        }
        let source = a.source?;
        let frames = a.frames.max(1);
        let tpb = self.ticks_per_bar() as f64;
        let whole = a.layout.bars.clamp(0.5, audio::MAX_SET_BARS);
        let whole_ticks = ((whole * tpb).round() as i64).max(1);
        let ratio = (self.samples_at(whole_ticks) as f64 / frames as f64).max(1e-6);
        let (from, bars) = window_in(a.layout.window, whole);
        let len = ((bars * tpb).round() as i64).max(1);
        let frames_in = |ticks: i64| (self.samples_at(ticks) as f64 / ratio).round() as i64;
        let skip = frames_in((from * tpb).round() as i64).clamp(0, frames - 1);
        let in_len = frames_in(len).clamp(1, frames - skip);
        let out_len = (self.samples_at(len) - self.samples_at(0)).max(1);
        Some(Spec { source, from: skip, frames: in_len, out_len, ratio })
    }

    /// What each loop keeping its pitch needs now.
    fn stretch_wants(&self) -> HashMap<TrackId, Spec> {
        self.audio_tracks().iter().filter(|a| self.keeps_pitch(a.track)).filter_map(|a| Some((a.track, self.loop_spec(a)?))).collect()
    }

    /// Brings the copies up to date with the session: drops those no longer wanted (or of other
    /// audio), asks for those that differ, takes in those made. True when the table changed.
    pub fn sync_stretches(&mut self) -> bool {
        let wants = self.stretch_wants();
        let mut changed = false;
        let c = &mut self.stretch;
        let before = c.made.len();
        c.made.retain(|t, (spec, _)| wants.get(t).is_some_and(|w| w.same_audio(spec)));
        changed |= c.made.len() != before;
        c.asked.retain(|t, _| wants.contains_key(t));
        let done: Vec<_> = std::mem::take(&mut *c.done.lock().unwrap_or_else(PoisonError::into_inner));
        for (t, spec, s) in done {
            if wants.get(&t) == Some(&spec) {
                c.made.insert(t, (spec, s));
                changed = true;
            }
        }
        let rate = self.engine.session().sample_rate.as_f64();
        let mut ask = Vec::new();
        for (t, w) in &wants {
            let made = self.stretch.made.get(t).is_some_and(|(s, _)| s == w);
            if !made
                && self.stretch.asked.get(t) != Some(w)
                && let Some(audio) = self.engine.session().pool.get(w.source)
            {
                ask.push(Job { track: *t, spec: *w, audio: Arc::clone(audio), rate });
            }
        }
        for j in ask {
            self.stretch.asked.insert(j.track, j.spec);
            if let Some(tx) = self.stretch.sender() {
                let _ = tx.send(j);
            }
        }
        if changed {
            self.publish_stretches();
        }
        changed
    }

    /// Renders now whatever is still missing (for a bounce: it plays what the loops ask for).
    pub fn settle_stretches(&mut self) {
        self.sync_stretches();
        let wants = self.stretch_wants();
        let rate = self.engine.session().sample_rate.as_f64();
        let mut changed = false;
        for (t, w) in wants {
            if self.stretch.made.get(&t).is_some_and(|(s, _)| *s == w) {
                continue;
            }
            if let Some(audio) = self.engine.session().pool.get(w.source).cloned() {
                self.stretch.made.insert(t, (w, Arc::new(render(w, &audio, rate))));
                changed = true;
            }
        }
        if changed {
            self.publish_stretches();
        }
    }

    /// Whether a copy is still being made.
    pub fn stretching(&self) -> bool {
        self.stretch.asked.iter().any(|(t, a)| self.stretch.made.get(t).is_none_or(|(m, _)| m != a))
    }

    /// The table the player and the bounce play loops from.
    pub fn stretch_table(&self) -> Arc<Stretches> {
        Arc::clone(&self.stretch.table)
    }

    fn publish_stretches(&mut self) {
        let mut entries: Vec<_> = self.stretch.made.iter().map(|(t, (_, s))| (*t, Arc::clone(s))).collect();
        entries.sort_by_key(|(t, _)| t.0);
        self.stretch.table = Arc::new(Stretches::new(entries));
        self.engine.stretches = (!self.stretch.table.is_empty()).then(|| Arc::clone(&self.stretch.table));
    }
}

#[cfg(test)]
mod tests {
    use crate::studio::Studio;
    use soundcraft_engine::model::TrackId;

    /// A loop of a 440 Hz sine, one bar at 120 bpm, in a two-bar arrangement with the drums
    /// muted; keeping its pitch or not.
    fn sine_loop(keep: bool) -> (Studio, TrackId, std::path::PathBuf) {
        let mut s = Studio::new().unwrap();
        s.action("bars", |s, k| s.set_bars(k, 2)).unwrap();
        let rate = s.engine.session().sample_rate.hz();
        let dir = std::env::temp_dir().join(format!("tangents-keep-{}", crate::model::project::new_id()));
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
