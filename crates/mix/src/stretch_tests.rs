//! Audio loops that keep their pitch (tangents fork), played through the engine: the tiles play
//! the stretched circle exactly (length, no drift, the seam), a bounce and a bar-locked loop play
//! what playback plays, and without a stretch nothing changes.

use super::*;
use craft_audio::AudioBuffer;
use soundcraft_model::{SourceAudio, SourceId};
use std::sync::Arc;

const SR: usize = 48_000;
const SOURCE: SourceId = SourceId(905);

/// A 220 Hz sine of `frames`, tiled `tiles` times at vari-speed `ratio` (each tile the file's
/// length × ratio), from 0. The track, the tile length.
fn loop_session(frames: usize, ratio: f64, tiles: usize) -> (Session, TrackId, i64, Vec<f32>) {
    let mut s = Session::default();
    let t = s.add_track(TrackKind::Audio, ChannelFormat::Mono, None);
    let sine: Vec<f32> = (0..frames).map(|i| (0.5 * (std::f64::consts::TAU * 220.0 * i as f64 / SR as f64).sin()) as f32).collect();
    s.pool.insert(SOURCE, Arc::new(SourceAudio::new(AudioBuffer { sample_rate: SR as u32, channels: vec![sine.clone()] })));
    let len = (frames as f64 * ratio).round() as i64;
    for k in 0..tiles {
        let id = s.new_clip_id();
        if let Some(pl) = s.track_mut(t).and_then(|t| t.playlist_mut()) {
            let mut c = Clip::audio(id, "loop", SOURCE, 0, k as i64 * len, len);
            c.stretch = ratio;
            pl.clips.push(c);
        }
    }
    (s, t, len, sine)
}

fn table(t: TrackId, sine: &[f32], ratio: f64, len: i64) -> Arc<Stretches> {
    let audio = stretch_loop(&[sine], len as usize, SR as f64);
    Arc::new(Stretches::new(vec![(t, Arc::new(Stretched { source: SOURCE, from: 0, frames: sine.len() as i64, ratio, audio }))]))
}

/// The left output of `total` samples played from 0 in blocks (looping over `0..loop_end`).
fn play(s: &Session, k: Option<Arc<Stretches>>, free: Option<Arc<FreeRun>>, loop_end: Option<i64>, total: usize) -> Vec<f32> {
    const BLOCK: usize = 256;
    let mut eng = MixEngine::new(SR as f32, BLOCK);
    eng.stretches = k;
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

fn max_diff(a: &[f32], b: &[f32]) -> f32 {
    a.iter().zip(b).map(|(x, y)| (x - y).abs()).fold(0.0, f32::max)
}

#[test]
fn tiles_play_the_stretched_circle_exactly_and_land_on_their_bars() {
    // A one-second loop at a slower tempo (1.2× as long), four tiles.
    let (s, t, len, sine) = loop_session(48_000, 1.2, 4);
    let k = table(t, &sine, 1.2, len);
    let got = play(&s, Some(k.clone()), None, None, 4 * len as usize);
    let stretched = &k.get(t).unwrap().audio[0];
    assert_eq!(stretched.len() as i64, len, "exactly the tile's length");
    // Every tile is the stretched audio, sample for sample (through the pan law: a constant).
    let g = got[1_000] / stretched[1_000];
    for tile in 0..4 {
        let from = tile * len as usize;
        let want: Vec<f32> = stretched.iter().map(|v| v * g).collect();
        let d = max_diff(&got[from..from + len as usize], &want);
        assert!(d < 1e-5, "tile {tile} differs by {d}: no drift over repeats");
    }
    // The seams between tiles are no rougher than inside.
    let step = |i: usize| (got[i + 1] - got[i]).abs();
    let inside = (100..len as usize - 100).map(step).fold(0.0f32, f32::max);
    for tile in 1..4 {
        let at = tile * len as usize - 1;
        assert!(step(at) <= inside * 1.01, "seam {tile}: {} vs {inside}", step(at));
    }
    // Its pitch is the file's: 220 Hz (a vari-speed tile would be 183.3 Hz).
    let ups = got.windows(2).filter(|w| w[0] < 0.0 && w[1] >= 0.0).count();
    let hz = ups as f64 / (got.len() as f64 / SR as f64);
    assert!((hz - 220.0).abs() < 1.0, "{hz} Hz");
}

#[test]
fn without_a_stretch_it_plays_as_before_bit_for_bit() {
    let (s, t, len, sine) = loop_session(48_000, 1.2, 3);
    let before = play(&s, None, None, None, 3 * len as usize);
    // A table of other tracks only, and one of another file: the plain vari-speed all the same.
    let other = Arc::new(Stretches::new(vec![(TrackId(t.0 + 99), table(t, &sine, 1.2, len).entries()[0].1.clone())]));
    assert_eq!(play(&s, Some(other), None, None, 3 * len as usize), before);
    let k = table(t, &sine, 1.2, len);
    let mut wrong = (*k.get(t).unwrap()).clone();
    wrong.source = SourceId(1);
    let wrong = Arc::new(Stretches::new(vec![(t, Arc::new(wrong))]));
    assert_eq!(play(&s, Some(wrong), None, None, 3 * len as usize), before);
}

#[test]
fn made_for_another_tempo_it_plays_on_scaled_until_the_new_one_comes() {
    // Rendered for 1.1×, the tiles now 1.2×: read 1.1/1.2 as fast, never silent.
    let (s, t, len, sine) = loop_session(48_000, 1.2, 2);
    let old_len = (48_000.0 * 1.1f64).round() as i64;
    let k = table(t, &sine, 1.1, old_len);
    let got = play(&s, Some(k), None, None, 2 * len as usize);
    let quiet = got.chunks(480).filter(|c| c.iter().all(|v| v.abs() < 0.05)).count();
    assert_eq!(quiet, 0, "no gaps");
    let ups = got.windows(2).filter(|w| w[0] < 0.0 && w[1] >= 0.0).count();
    let hz = ups as f64 / (got.len() as f64 / SR as f64);
    assert!((hz - 220.0 * 1.1 / 1.2).abs() < 1.5, "only the tempo change moves it: {hz} Hz");
}

#[test]
fn a_bounce_and_a_bar_locked_loop_play_what_playback_plays() {
    let (s, t, len, sine) = loop_session(48_000, 1.25, 1);
    let k = table(t, &sine, 1.25, len);
    let total = len as usize;
    let live = play(&s, Some(k.clone()), None, None, total);
    let mut r = RangeRender::new(&s, None, Range::new(0, total as i64), 1000);
    r.set_stretches(Some(k.clone()));
    let mut bounced = Vec::new();
    while let Some((buf, n)) = r.next_block(&s) {
        bounced.extend_from_slice(&buf[0][..n]);
    }
    assert!(bounced.len() == total && max_diff(&bounced, &live) < 1e-6, "the bounce differs by {}", max_diff(&bounced, &live));
    // Longer than a 20 000-sample arrangement: bar-locked, it plays on through the wraps,
    // round its circle.
    let free = Arc::new(FreeRun::default());
    assert!(free.set_locked(t, Some(0)));
    let locked = play(&s, Some(k), Some(free), Some(20_000), 2 * total);
    assert!(max_diff(&locked[..total], &live) < 1e-6, "the first pass");
    assert!(max_diff(&locked[total..], &live) < 1e-6, "and round again");
}
