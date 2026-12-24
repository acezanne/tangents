//! The overload watchdog (tangents fork, see `watchdog`): what it sheds, and what it never does.

use super::*;
use soundcraft_midi::{Note, Sequence};
use soundcraft_model::Insert;
use std::sync::Mutex;

const RATE: f64 = 48_000.0;
const FRAMES: usize = 256;

/// `secs` of callbacks each taking `load` of their buffer period.
fn run(w: &Watchdog, load: f64, secs: f64) {
    let period = FRAMES as f64 / RATE;
    for _ in 0..(secs / period).ceil() as usize {
        w.observe(load * period, FRAMES, RATE);
    }
}

#[test]
fn pressure_rises_at_once_and_falls_only_after_a_calm_while() {
    let w = Watchdog::new();
    run(&w, 0.2, 1.0);
    assert_eq!(w.pressure(), Pressure::Calm);
    // One heavy callback is enough to go up...
    w.observe(0.8 * FRAMES as f64 / RATE, FRAMES, RATE);
    assert_eq!(w.pressure(), Pressure::Shedding);
    // ...a moment of calm is not enough to come down, a long one is, level by level.
    run(&w, 0.2, 0.5);
    assert_eq!(w.pressure(), Pressure::Shedding);
    let mut seen = vec![w.pressure()];
    for _ in 0..40 {
        run(&w, 0.2, 0.5);
        if seen.last() != Some(&w.pressure()) {
            seen.push(w.pressure());
        }
    }
    assert_eq!(seen, vec![Pressure::Shedding, Pressure::Heavy, Pressure::Calm]);
    // A callback that overran its period is counted and is an emergency.
    w.observe(1.5 * FRAMES as f64 / RATE, FRAMES, RATE);
    assert_eq!(w.pressure(), Pressure::Emergency);
    assert_eq!(w.status().overruns, 1);
}

/// How long (s) of light load it takes to leave the shedding level.
fn eases_after(w: &Watchdog) -> f64 {
    let mut secs = 0.0;
    while w.pressure() >= Pressure::Shedding && secs < 600.0 {
        run(w, 0.2, 0.25);
        secs += 0.25;
    }
    secs
}

#[test]
fn shedding_again_right_after_easing_off_waits_longer_the_next_time() {
    let w = Watchdog::new();
    run(&w, 0.8, 0.1);
    let first = eases_after(&w);
    run(&w, 0.8, 0.1);
    let second = eases_after(&w);
    run(&w, 0.8, 0.1);
    let third = eases_after(&w);
    assert!(second > first && third > second, "{first} {second} {third}");
    // After a long calm it is as patient as at first again.
    run(&w, 0.2, 300.0);
    run(&w, 0.8, 0.1);
    assert!(eases_after(&w) <= first);
}

#[test]
fn the_costly_tracks_are_shed_first_and_protected_ones_never() {
    let w = Watchdog::new();
    let (drums, light, heavy) = (TrackId(1), TrackId(2), TrackId(3));
    w.protect(drums, true);
    let period = FRAMES as f64 / RATE;
    for _ in 0..200 {
        // The drums cost the most of all: protected all the same.
        w.cost(drums, 0.30 * period, FRAMES, RATE);
        w.cost(light, 0.02 * period, FRAMES, RATE);
        w.cost(heavy, 0.25 * period, FRAMES, RATE);
    }
    let budgets = |w: &Watchdog| [drums, light, heavy].map(|t| w.budget(t));
    run(&w, 0.6, 0.1);
    assert_eq!(w.pressure(), Pressure::Heavy);
    assert_eq!(budgets(&w), [u32::MAX; 3], "a warning only: nothing is dropped yet");
    run(&w, 0.8, 0.1);
    assert_eq!(budgets(&w), [u32::MAX, u32::MAX, THINNED]);
    run(&w, 0.95, 0.1);
    assert_eq!(budgets(&w), [u32::MAX, THINNED, 0]);
    // Unprotected, the drums are the costliest track and go first.
    w.protect(drums, false);
    run(&w, 0.95, 0.1);
    assert_eq!(w.budget(drums), 0);
    // A track that went is forgotten; one the watchdog never saw is never shed.
    w.retain(|t| t != heavy);
    assert_eq!(w.budget(heavy), u32::MAX);
    assert_eq!(w.budget(TrackId(99)), u32::MAX);
}

type Heard = Arc<Mutex<Vec<(bool, u8)>>>;

struct Scribe {
    inner: Box<dyn Plugin>,
    heard: Heard,
}

impl Plugin for Scribe {
    fn info(&self) -> &'static soundcraft_dsp::PluginInfo {
        self.inner.info()
    }
    fn prepare(&mut self, sr: f32, mb: usize, ch: usize) {
        self.inner.prepare(sr, mb, ch);
    }
    fn reset(&mut self) {
        self.inner.reset();
    }
    fn set_param(&mut self, id: &str, v: f32) -> bool {
        self.inner.set_param(id, v)
    }
    fn param(&self, id: &str) -> Option<f32> {
        self.inner.param(id)
    }
    fn process(&mut self, io: &mut [Vec<f32>], frames: usize) {
        self.inner.process(io, frames);
    }
    fn note_on(&mut self, _offset: usize, note: u8, _velocity: u8) {
        self.heard.lock().unwrap().push((true, note));
    }
    fn note_off(&mut self, _offset: usize, note: u8) {
        self.heard.lock().unwrap().push((false, note));
    }
}

/// Two instrument tracks each striking a cluster of 12 notes at once on every beat of a bar.
fn clusters() -> (Session, [TrackId; 2]) {
    let mut s = Session::default();
    let tracks = [(); 2].map(|_| {
        let t = s.add_track(TrackKind::Instrument, ChannelFormat::Stereo, None);
        s.track_mut(t).unwrap().instrument = Some(Insert::new("clap:test.scribe"));
        let mut seq = Sequence::default();
        for beat in 0..4 {
            for p in 0..12u8 {
                seq.notes.push(Note { pitch: 48 + p, velocity: 100, release_velocity: 64, channel: 0, start: beat * TICKS_PER_QUARTER, length: 120 });
            }
        }
        seq.sort();
        let end = s.tempo.tick_to_samples(4 * TICKS_PER_QUARTER, s.sample_rate);
        let cid = s.new_clip_id();
        s.track_mut(t).unwrap().playlist_mut().unwrap().clips.push(Clip::midi(cid, "m", 0, end, seq));
        t
    });
    (s, tracks)
}

#[test]
fn a_shed_track_strikes_fewer_notes_and_a_protected_one_all_of_them() {
    let (s, [kept, shed]) = clusters();
    let heard: [Heard; 2] = Default::default();
    let mut eng = MixEngine::new(48_000.0, 512);
    eng.set_external_instances(true);
    eng.adopt(
        [kept, shed]
            .iter()
            .zip(&heard)
            .map(|(t, h)| PreparedInstance {
                track: *t,
                slot: INSTRUMENT_SLOT,
                id: "clap:test.scribe".into(),
                ch: 2,
                plugin: Box::new(Scribe { inner: soundcraft_dsp::create("gain").unwrap(), heard: Arc::clone(h) }),
            })
            .collect(),
    );
    let w = Arc::new(Watchdog::new());
    w.protect(kept, true);
    eng.watchdog = Some(Arc::clone(&w));
    // An emergency from the first block on (the engine's own timings are of no account here).
    w.observe(2.0, 512, 48_000.0);
    assert_eq!(w.pressure(), Pressure::Emergency);
    let end = s.tempo.tick_to_samples(4 * TICKS_PER_QUARTER, s.sample_rate) + 4096;
    let mut out = vec![vec![0.0f32; 512]; 2];
    let mut pos = 0;
    while pos < end {
        eng.render(&s, pos, 512, &mut out);
        pos += 512;
    }
    let count = |h: &Heard, on: bool| h.lock().unwrap().iter().filter(|e| e.0 == on).count();
    assert_eq!(count(&heard[0], true), 48, "the protected track plays every note");
    let struck = count(&heard[1], true);
    assert!(struck < 48, "the other is shed: {struck}");
    // What it lost is counted, on that track only, and nothing hangs: every note-off still came.
    let status = w.status();
    assert_eq!(status.shed as usize, 48 - struck);
    assert_eq!(status.tracks.iter().find(|t| t.track == kept).map(|t| t.shed), Some(0));
    assert_eq!(count(&heard[1], false), 48);
    // Both strips were timed.
    assert!(status.tracks.iter().all(|t| t.cost >= 0.0) && status.tracks.len() == 2);
}
