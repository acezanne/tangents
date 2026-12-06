//! Automation lanes on a track's instrument parameters (tangents fork): read while notes are held,
//! for the built-in synth and the drum sampler, without touching insert automation.
use soundcraft_midi::{Note, Sequence};
use soundcraft_mix::{INSTRUMENT_LANE_SLOT, instrument_param, instrument_value, render_range};
use soundcraft_model::{AutoParam, AutomationLane, AutomationMode, ChannelFormat, Clip, Insert, Session, TrackId, TrackKind};
use soundcraft_time::{Range, TICKS_PER_QUARTER};

const SR: i64 = 48_000;
/// A held note of four seconds (two bars at the default 120 bpm).
const HELD: i64 = 4 * SR;

/// An instrument track playing `notes` (pitch, start tick, length in ticks) on `plugin`, with
/// `params` stored.
fn session(plugin: &str, params: &[(&str, f32)], notes: &[(u8, i64, i64)]) -> (Session, TrackId) {
    let mut s = Session::default();
    let t = s.add_track(TrackKind::Instrument, ChannelFormat::Stereo, None);
    let mut seq = Sequence::default();
    for &(pitch, start, length) in notes {
        seq.notes.push(Note { pitch, velocity: 100, release_velocity: 64, channel: 0, start, length });
    }
    let cid = s.new_clip_id();
    let tr = s.track_mut(t).unwrap();
    tr.playlist_mut().unwrap().clips.push(Clip::midi(cid, "n", 0, HELD + SR, seq));
    let mut ins = Insert::new(plugin);
    for (k, v) in params {
        ins.params.insert((*k).into(), *v);
    }
    tr.instrument = Some(ins);
    (s, t)
}

/// One synth note held for [`HELD`], its filter envelope out of the way.
fn held_synth(params: &[(&str, f32)]) -> (Session, TrackId) {
    // One plain saw (no second oscillator beating against it).
    let mut p = vec![("filter_env_amount", 0.0), ("cutoff", 2000.0), ("osc_mix", 0.0), ("osc2_detune", 0.0)];
    p.extend_from_slice(params);
    // Eight quarters = four seconds at 120 bpm.
    session("subtractive_synth", &p, &[(48, 0, 8 * TICKS_PER_QUARTER)])
}

fn ramp(s: &mut Session, t: TrackId, param: &str, points: &[(i64, f32)]) {
    let lane = s.track_mut(t).unwrap().lane_mut(&instrument_param(param));
    for &(at, v) in points {
        lane.set_point(at, v);
    }
}

/// Per window of `w` samples: (RMS, brightness), brightness being the RMS of the first difference
/// over the RMS (a crude spectral centroid: it rises with high-frequency content).
fn windows(x: &[f32], w: usize) -> Vec<(f32, f32)> {
    x.chunks(w)
        .filter(|c| c.len() == w)
        .map(|c| {
            let rms = (c.iter().map(|v| v * v).sum::<f32>() / w as f32).sqrt();
            let d = (c.windows(2).map(|p| (p[1] - p[0]).powi(2)).sum::<f32>() / w as f32).sqrt();
            (rms, if rms > 1e-6 { d / rms } else { 0.0 })
        })
        .collect()
}

fn held_windows(s: &Session, block: usize) -> Vec<(f32, f32)> {
    let out = render_range(s, Range::new(0, HELD), block);
    // Half-second windows, from the end of the attack.
    windows(out[0].get(SR as usize / 10..).unwrap_or_default(), SR as usize / 2)
}

#[test]
fn a_cutoff_ramp_sweeps_a_held_note_smoothly() {
    let (plain, _) = held_synth(&[]);
    let (mut swept, t) = held_synth(&[]);
    ramp(&mut swept, t, "cutoff", &[(0, 100.0), (HELD, 8000.0)]);
    let flat = held_windows(&plain, 1024);
    let rising = held_windows(&swept, 1024);
    assert!(rising.len() >= 6);
    // Without the lane the timbre holds; with it every window is brighter than the last.
    let (lo, hi) = flat.iter().fold((f32::MAX, 0.0f32), |(lo, hi), w| (lo.min(w.1), hi.max(w.1)));
    assert!(hi < lo * 1.1, "the plain note keeps its timbre: {flat:?}");
    for pair in rising.windows(2) {
        assert!(pair[1].1 > pair[0].1, "the sweep keeps opening while the note is held: {rising:?}");
    }
    let (first, last) = (rising[0].1, rising[rising.len() - 1].1);
    assert!(last > first * 2.0, "the filter opens across the note: {first} -> {last}");
}

#[test]
fn a_sweep_sounds_alike_in_any_block_size() {
    // Lanes are read once per block (as insert lanes are); the synth smooths the cutoff, so a
    // bounce (1024-frame blocks) and playback (callback-sized blocks) stay close.
    let (mut s, t) = held_synth(&[]);
    ramp(&mut s, t, "cutoff", &[(0, 100.0), (HELD, 8000.0)]);
    let bounce = held_windows(&s, 1024);
    for block in [128, 512] {
        let live = held_windows(&s, block);
        for (a, b) in bounce.iter().zip(&live) {
            assert!((a.0 - b.0).abs() <= a.0 * 0.03, "level at block {block}: {bounce:?} vs {live:?}");
            assert!((a.1 - b.1).abs() <= a.1 * 0.03, "brightness at block {block}: {bounce:?} vs {live:?}");
        }
    }
}

#[test]
fn a_lane_drives_a_parameter_the_instrument_does_not_store() {
    // `track.new` stores no parameter values: the lane must still reach the instrument.
    let (mut s, t) = session("subtractive_synth", &[], &[(48, 0, 8 * TICKS_PER_QUARTER)]);
    s.track_mut(t).unwrap().instrument.as_mut().unwrap().params.clear();
    ramp(&mut s, t, "level", &[(0, -40.0), (HELD, 0.0)]);
    let w = held_windows(&s, 512);
    assert!(w[w.len() - 1].0 > w[0].0 * 20.0, "the level rises 40 dB: {w:?}");
}

#[test]
fn the_lane_overrides_the_knob_until_it_is_emptied_or_the_mode_is_off() {
    let (mut s, t) = held_synth(&[("level", -6.0)]);
    let knob = held_windows(&s, 512);
    ramp(&mut s, t, "level", &[(0, -30.0)]);
    let tr = s.track(t).unwrap();
    assert_eq!(instrument_value(tr, "level", SR), Some(-30.0), "the lane's value sounds");
    assert_eq!(instrument_value(tr, "cutoff", SR), Some(2000.0), "a parameter without a lane keeps its stored value");
    let lane = held_windows(&s, 512);
    assert!(lane[2].0 < knob[2].0 * 0.1, "the lane wins over the stored value");
    // Turning the knob (the stored value) changes nothing while the lane has points.
    s.track_mut(t).unwrap().instrument.as_mut().unwrap().params.insert("level".into(), 0.0);
    assert_eq!(held_windows(&s, 512), lane);
    // Mode off: the knob again.
    s.track_mut(t).unwrap().mixer.automation_mode = AutomationMode::Off;
    assert_eq!(instrument_value(s.track(t).unwrap(), "level", SR), Some(0.0));
    let off = held_windows(&s, 512);
    assert!(off[2].0 > knob[2].0 * 1.5, "mode off plays the knob's 0 dB");
    // An emptied lane hands back to the knob too.
    let tr = s.track_mut(t).unwrap();
    tr.mixer.automation_mode = AutomationMode::Read;
    tr.lane_mut(&instrument_param("level")).points.clear();
    assert_eq!(held_windows(&s, 512), off);
}

#[test]
fn instrument_lanes_and_insert_lanes_stay_apart() {
    let (mut s, t) = held_synth(&[("level", -6.0)]);
    let tr = s.track_mut(t).unwrap();
    let mut gain = Insert::new("gain");
    gain.params.insert("gain".into(), 0.0);
    tr.mixer.inserts[0] = Some(gain);
    let reference = held_windows(&s, 512);
    // An instrument lane named like the insert's parameter leaves the insert alone ...
    ramp(&mut s, t, "gain", &[(0, -60.0)]);
    assert_eq!(held_windows(&s, 512), reference);
    // ... and slot A's lane on the instrument's parameter leaves the instrument alone, while
    // still driving its own insert.
    let mut a = AutomationLane::new(AutoParam::Plugin { slot: 0, param: "level".into() });
    a.set_point(0, -48.0);
    s.track_mut(t).unwrap().automation.push(a);
    assert_eq!(held_windows(&s, 512), reference);
    let mut g = AutomationLane::new(AutoParam::Plugin { slot: 0, param: "gain".into() });
    g.set_point(0, -20.0);
    s.track_mut(t).unwrap().automation.push(g);
    let quieter = held_windows(&s, 512);
    assert!(quieter[2].0 < reference[2].0 * 0.2, "insert automation still works");
    assert_eq!(INSTRUMENT_LANE_SLOT, 254);
}

/// Kicks every quarter for four seconds on the drum sampler.
fn kicks() -> (Session, TrackId) {
    let q = TICKS_PER_QUARTER;
    let notes: Vec<(u8, i64, i64)> = (0..8).map(|i| (36, i * q, q / 4)).collect();
    session("drum_sampler", &[], &notes)
}

/// Peak of each half second (one kick each).
fn hit_peaks(s: &Session) -> Vec<f32> {
    let out = render_range(s, Range::new(0, HELD), 1024);
    out[0].chunks(SR as usize / 2).map(|c| c.iter().fold(0.0f32, |p, x| p.max(x.abs()))).collect()
}

#[test]
fn drum_sampler_kit_and_pad_lanes_play() {
    let (plain, _) = kicks();
    let even = hit_peaks(&plain);
    assert!(even.iter().all(|p| *p > 0.01), "every kick sounds: {even:?}");
    for param in ["level", "bd_level"] {
        let (mut s, t) = kicks();
        ramp(&mut s, t, param, &[(0, -40.0), (HELD, 6.0)]);
        // The first kick starts with the plugin's own level still settling (as with any stored
        // value at the very start of a render): compare from the second.
        let p = hit_peaks(&s)[1..].to_vec();
        assert!(p.windows(2).all(|w| w[1] > w[0]), "{param}: each kick louder than the last: {p:?}");
        assert!(p[p.len() - 1] > p[0] * 20.0, "{param}: {p:?}");
    }
    // A step on the kit choice: the first half plays the first kit, the second half another.
    let (mut s, t) = kicks();
    ramp(&mut s, t, "kit", &[(0, 0.0), (2 * SR - 1, 0.0), (2 * SR, 1.0)]);
    let (a, b) = (render_range(&plain, Range::new(0, HELD), 1024), render_range(&s, Range::new(0, HELD), 1024));
    let half = 2 * SR as usize;
    assert_eq!(a[0][..half], b[0][..half], "the first kit until the step");
    assert_ne!(a[0][half..], b[0][half..], "another kit after it");
}
