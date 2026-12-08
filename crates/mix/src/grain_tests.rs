//! The 90s sampler's time stretch (tangents fork), measured: length, pitch, the grain-rate
//! sidebands, and that a bounce, a loop wrap and a free-running clip play what playback plays.

use super::*;
use craft_audio::AudioBuffer;
use soundcraft_model::{SourceAudio, SourceId};
use std::sync::Arc;

const SR: usize = 48_000;

/// A mono track playing `secs` of a `hz` sine, laid out `stretch` times as long, at vari-speed
/// `pitch` (0.5: an octave up), from sample `start`.
fn sine_session(hz: f64, secs: f64, stretch: f64, pitch: f64, start: i64) -> (Session, TrackId, i64) {
    let mut s = Session::default();
    let t = s.add_track(TrackKind::Audio, ChannelFormat::Mono, None);
    let n = (secs * SR as f64) as usize;
    let sine: Vec<f32> = (0..n).map(|i| (0.5 * (std::f64::consts::TAU * hz * i as f64 / SR as f64).sin()) as f32).collect();
    s.pool.insert(SourceId(903), Arc::new(SourceAudio::new(AudioBuffer { sample_rate: SR as u32, channels: vec![sine] })));
    let id = s.new_clip_id();
    let len = (n as f64 * stretch).round() as i64;
    if let Some(pl) = s.track_mut(t).and_then(|t| t.playlist_mut()) {
        let mut c = Clip::audio(id, "sine", SourceId(903), 0, start, len);
        c.stretch = pitch;
        pl.clips.push(c);
    }
    (s, t, len)
}

fn grains(t: TrackId, stretch: f64, grain: f64) -> Arc<Grains> {
    let g = Grains::default();
    assert!(g.set(t, Some(GrainSet { stretch, grain })));
    Arc::new(g)
}

/// The left output of `total` samples played from 0 (looping over `0..loop_end` if given).
fn play(s: &Session, g: Option<Arc<Grains>>, free: Option<Arc<FreeRun>>, loop_end: Option<i64>, total: usize) -> Vec<f32> {
    const BLOCK: usize = 256;
    let mut eng = MixEngine::new(SR as f32, BLOCK);
    eng.grains = g;
    eng.free_run = free;
    let mut out = vec![vec![0.0; BLOCK]; 2];
    let (mut pos, mut clock, mut got) = (0i64, 0i64, Vec::new());
    while got.len() < total {
        if loop_end.is_some_and(|e| pos >= e) {
            pos = 0;
        }
        let n = loop_end.map_or(BLOCK, |e| BLOCK.min((e - pos) as usize));
        eng.free_clock = Some(clock);
        eng.render(s, pos, n, &mut out);
        got.extend_from_slice(&out[0][..n]);
        pos += n as i64;
        clock += n as i64;
    }
    got.truncate(total);
    got
}

/// The median rising-zero-crossing period's frequency: the pitch heard within grains (the jumps
/// between grains move a few crossings, not the median).
fn pitch_of(x: &[f32]) -> f64 {
    let ups: Vec<f64> = x
        .windows(2)
        .enumerate()
        .filter(|(_, w)| w[0] < 0.0 && w[1] >= 0.0)
        .map(|(i, w)| i as f64 + f64::from(w[0] / (w[0] - w[1])))
        .collect();
    let mut periods: Vec<f64> = ups.windows(2).map(|w| w[1] - w[0]).collect();
    periods.sort_by(f64::total_cmp);
    SR as f64 / periods[periods.len() / 2]
}

/// Magnitude of `x` at `hz` (Goertzel, Hann window).
fn level(x: &[f32], hz: f64) -> f64 {
    let n = x.len() as f64;
    let w = std::f64::consts::TAU * hz / SR as f64;
    let (mut s1, mut s2) = (0.0, 0.0);
    for (i, v) in x.iter().enumerate() {
        let win = 0.5 - 0.5 * (std::f64::consts::TAU * i as f64 / n).cos();
        let s0 = f64::from(*v) * win + 2.0 * w.cos() * s1 - s2;
        s2 = s1;
        s1 = s0;
    }
    (s1 * s1 + s2 * s2 - 2.0 * w.cos() * s1 * s2).max(0.0).sqrt()
}

/// The frequencies (1 Hz apart) between `lo` and `hi` that stand out: local maxima within
/// `db` of the loudest.
fn peaks(x: &[f32], (lo, hi): (usize, usize), db: f64) -> Vec<usize> {
    let mag: Vec<f64> = (lo..=hi).map(|f| level(x, f as f64)).collect();
    let top = mag.iter().copied().fold(0.0, f64::max);
    let floor = top * 10f64.powf(-db / 20.0);
    (1..mag.len() - 1).filter(|&i| mag[i] > floor && mag[i] >= mag[i - 1] && mag[i] > mag[i + 1]).map(|i| lo + i).collect()
}

#[test]
fn the_stretched_clip_is_as_long_as_laid_out_and_keeps_its_pitch() {
    for stretch in [0.25, 0.5, 2.0, 4.0, 8.0] {
        let (s, t, len) = sine_session(440.0, 0.5, stretch, 1.0, 0);
        let got = play(&s, Some(grains(t, stretch, 0.03)), None, None, len as usize + 4_800);
        // Sound to (nearly) the end of the laid-out length, then nothing.
        let last = got.iter().rposition(|v| v.abs() > 1e-4).unwrap_or(0) as i64;
        assert!(last < len && last > len - 1_440 - 100, "stretch {stretch}: last sound at {last} of {len}");
        assert!(got[len as usize..].iter().all(|v| *v == 0.0));
        let p = pitch_of(&got[..(len as usize - 1_500).max(1_000)]);
        assert!((p - 440.0).abs() < 2.0, "stretch {stretch}: pitch {p}");
    }
    // An octave up (vari-speed 0.5) stays as long and sounds an octave up.
    let (s, t, len) = sine_session(440.0, 0.5, 4.0, 0.5, 0);
    let got = play(&s, Some(grains(t, 4.0, 0.03)), None, None, len as usize);
    let p = pitch_of(&got[..len as usize - 1_500]);
    assert!((p - 880.0).abs() < 4.0, "octave up: {p}");
    let last = got.iter().rposition(|v| v.abs() > 1e-4).unwrap_or(0) as i64;
    assert!(last > len - 1_440 - 100, "octave up: as long as laid out ({last} of {len})");
}

#[test]
fn long_stretches_buzz_with_sidebands_at_the_grain_rate() {
    // 30 ms grains: 33.3 Hz. A sine stretched 8 times has lines spaced by the grain rate; the
    // plain sine has one line.
    let (s, t, len) = sine_session(440.0, 0.25, 8.0, 1.0, 0);
    let stretched = play(&s, Some(grains(t, 8.0, 0.03)), None, None, len as usize);
    let window = &stretched[SR / 2..SR / 2 + SR];
    let lines = peaks(window, (300, 580), 30.0);
    assert!(lines.len() >= 4, "sidebands: {lines:?}");
    for w in lines.windows(2) {
        let gap = (w[1] - w[0]) as f64;
        assert!((gap - 33.3).abs() <= 2.0, "lines {lines:?} are not a grain rate apart");
    }
    let (s, _, _) = sine_session(440.0, 2.0, 1.0, 1.0, 0);
    let plain = play(&s, None, None, None, 2 * SR);
    assert_eq!(peaks(&plain[SR / 2..SR / 2 + SR], (300, 580), 30.0), vec![440], "the plain sine: one line");
}

#[test]
fn bounce_loop_wraps_and_free_running_play_what_playback_plays() {
    let (s, t, len) = sine_session(330.0, 0.2, 3.0, 0.8, 500);
    let g = grains(t, 3.0, 0.02);
    let total = len as usize + 500;
    let live = play(&s, Some(g.clone()), None, None, total);
    // The bounce (offline, other block sizes).
    let mut r = RangeRender::new(&s, None, Range::new(0, total as i64), 1000);
    r.set_grains(Some(g.clone()));
    let mut bounced = Vec::new();
    while let Some((buf, n)) = r.next_block(&s) {
        bounced.extend_from_slice(&buf[0][..n]);
    }
    let d = bounced.iter().zip(&live).map(|(a, b)| (a - b).abs()).fold(0.0f32, f32::max);
    assert!(bounced.len() == total && d < 1e-6, "bounce differs by {d}");
    // Free-running through loop wraps: one whole stretched pass, then again (repeat).
    let free = Arc::new(FreeRun::default());
    free.set(t, Some(true));
    let wrapped = play(&s, Some(g.clone()), Some(free), Some(4_000), total + len as usize);
    let d = wrapped[..total].iter().zip(&live).map(|(a, b)| (a - b).abs()).fold(0.0f32, f32::max);
    assert!(d < 1e-6, "free-running pass differs by {d}");
    let again = &wrapped[total..total + len as usize - 2_000];
    let d = again.iter().zip(&live[500..]).map(|(a, b)| (a - b).abs()).fold(0.0f32, f32::max);
    assert!(d < 1e-6, "the repeat differs by {d}");
    // Taking the stretch away: vari-speed as before.
    g.set(t, None);
    let plain = play(&s, Some(g), None, None, total);
    assert!(plain.iter().zip(&live).any(|(a, b)| (a - b).abs() > 1e-3));
}

#[test]
fn a_bar_locked_clip_cycles_from_its_anchor_live_through_wraps_and_offline() {
    // A ramp 1000 samples long, bar-locked with its beginning at clock 300, under a 400-sample loop.
    let mut s = Session::default();
    let t = s.add_track(TrackKind::Audio, ChannelFormat::Mono, None);
    let ramp: Vec<f32> = (0..1000).map(|i| 0.1 + 0.8 * i as f32 / 1000.0).collect();
    s.pool.insert(SourceId(904), Arc::new(SourceAudio::new(AudioBuffer { sample_rate: SR as u32, channels: vec![ramp.clone()] })));
    let id = s.new_clip_id();
    if let Some(pl) = s.track_mut(t).and_then(|t| t.playlist_mut()) {
        pl.clips.push(Clip::audio(id, "ramp", SourceId(904), 0, 0, 1000));
    }
    let free = Arc::new(FreeRun::default());
    assert!(free.set_locked(t, Some(300)));
    assert_eq!((free.locked(t), free.mode(t)), (Some(300), None));
    let got = play(&s, None, Some(free.clone()), Some(400), 2600);
    // Clock c plays ramp[(c - 300) mod 1000] (through the track's pan law), straight through the
    // loop wraps at 400 and 800.
    let k = got[300] / ramp[0];
    for c in [0usize, 299, 300, 450, 799, 801, 1299, 1300, 2500] {
        let want = k * ramp[((c as i64 - 300).rem_euclid(1000)) as usize];
        assert!((got[c] - want).abs() < 1e-5, "clock {c}: {} vs {want}", got[c]);
    }
    // Offline: the timeline position is the clock (the first pass from the start).
    let mut r = RangeRender::new(&s, None, Range::new(0, 400), 128);
    r.set_free_run(Some(free));
    let mut off = Vec::new();
    while let Some((buf, n)) = r.next_block(&s) {
        off.extend_from_slice(&buf[0][..n]);
    }
    let d = off.iter().zip(&got[..400]).map(|(a, b)| (a - b).abs()).fold(0.0f32, f32::max);
    assert!(off.len() == 400 && d < 1e-6, "offline differs by {d}");
}
