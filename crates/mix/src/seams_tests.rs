//! Loop seams crossfaded (tangents fork), played through the engine: the jump at a seam goes,
//! nothing else changes (not a sample elsewhere, not the length, not where anything plays),
//! playback and a bounce agree, one-shots and switched-off tracks play as cut.

use super::super::*;
use super::{FADE_SECS, Neighbours, neighbours};
use craft_audio::AudioBuffer;
use soundcraft_model::{ClipId, SourceAudio, SourceId};
use std::sync::Arc;

const SR: usize = 48_000;
const SOURCE: SourceId = SourceId(907);
const HZ: f64 = 220.0;

/// A file of a 220 Hz sine (`pre` frames, then the loop's `window`, then `post`), the window
/// cut mid-cycle, played as `tiles` tiles of a loop (one loop id) from 0, at the file's speed.
fn session(pre: usize, window: usize, post: usize, tiles: usize, looped: bool) -> (Session, TrackId) {
    let mut s = Session::default();
    let t = s.add_track(TrackKind::Audio, ChannelFormat::Mono, None);
    let n = pre + window + post;
    let sine: Vec<f32> = (0..n).map(|i| (0.5 * (std::f64::consts::TAU * HZ * i as f64 / SR as f64).sin()) as f32).collect();
    s.pool.insert(SOURCE, Arc::new(SourceAudio::new(AudioBuffer { sample_rate: SR as u32, channels: vec![sine] })));
    let lid = s.new_clip_id().0;
    for k in 0..tiles {
        let id = s.new_clip_id();
        if let Some(pl) = s.track_mut(t).and_then(|t| t.playlist_mut()) {
            let mut c = Clip::audio(id, "loop", SOURCE, pre as i64, (k * window) as i64, window as i64);
            c.loop_id = looped.then_some(lid);
            pl.clips.push(c);
        }
    }
    (s, t)
}

/// The left output of `total` samples played from 0 in blocks of `block` (looping over
/// `0..loop_end`), the seams of `plain` as cut.
fn play(s: &Session, plain: Option<TrackId>, free: Option<Arc<FreeRun>>, loop_end: Option<i64>, total: usize, block: usize) -> Vec<f32> {
    let mut eng = MixEngine::new(SR as f32, block);
    let grains = Arc::new(Grains::default());
    if let Some(t) = plain {
        assert!(grains.set_plain_seams(t, true));
    }
    eng.grains = Some(grains);
    eng.free_run = free;
    let mut out = vec![vec![0.0; block]; 2];
    let (mut pos, mut clock, mut got) = (0i64, 0i64, Vec::new());
    while got.len() < total {
        if loop_end.is_some_and(|e| pos >= e) {
            pos = 0;
        }
        let n = loop_end.map_or(block, |e| block.min((e - pos) as usize));
        eng.free_clock = Some(clock);
        eng.render(s, pos, n, &mut out);
        got.extend_from_slice(&out[0][..n]);
        pos += n as i64;
        clock += n as i64;
    }
    got.truncate(total);
    got
}

/// The jump into sample `at` (from the one before).
fn jump(x: &[f32], at: usize) -> f32 {
    (x[at] - x[at - 1]).abs()
}

/// The largest jump between samples anywhere in `x` away from `seams` (± `room`).
fn smooth(x: &[f32], seams: &[usize], room: usize) -> f32 {
    (1..x.len()).filter(|i| seams.iter().all(|s| i.abs_diff(*s) > room)).map(|i| jump(x, i)).fold(0.0, f32::max)
}

fn fade() -> usize {
    (FADE_SECS * SR as f64).round() as usize
}

/// A window of 0.25 s plus a third of a cycle: cut mid-waveform, far from a zero crossing.
fn window() -> usize {
    SR / 4 + (SR as f64 / HZ / 3.0).round() as usize
}

#[test]
fn a_seam_cut_mid_waveform_no_longer_jumps_and_nothing_else_changes() {
    let w = window();
    let (s, t) = session(4_000, w, 0, 4, true);
    let total = 4 * w;
    let cut = play(&s, Some(t), None, None, total, 256);
    let faded = play(&s, None, None, None, total, 256);
    assert_eq!((cut.len(), faded.len()), (total, total), "the length");
    let seams = [w, 2 * w, 3 * w];
    let inside = smooth(&cut, &seams, 0);
    for at in seams {
        assert!(jump(&cut, at) > 10.0 * inside, "as cut, the seam jumps: {} vs {inside}", jump(&cut, at));
        assert!(jump(&faded, at) <= inside * 1.05, "crossfaded: {} vs {inside}", jump(&faded, at));
    }
    assert!(smooth(&faded, &[], 0) <= inside * 1.05, "and nowhere else in the crossfade");
    // Only the last fade's samples before each seam change, the rest bit for bit (the
    // pre-roll crossfade: the next pass starts exactly as before).
    let f = fade();
    for (i, (a, b)) in cut.iter().zip(&faded).enumerate() {
        let near = seams.iter().chain(std::iter::once(&total)).any(|s| i < *s && i + f >= *s);
        if !near {
            assert_eq!(a.to_bits(), b.to_bits(), "sample {i} changed");
        }
    }
    assert!(cut.iter().zip(&faded).any(|(a, b)| a != b));
}

#[test]
fn the_same_played_live_in_any_blocks_and_bounced() {
    let w = window();
    let (s, _) = session(4_000, w, 0, 3, true);
    let total = 3 * w;
    let live = play(&s, None, None, None, total, 256);
    assert_eq!(play(&s, None, None, None, total, 64), live, "the block size does not matter");
    let mut r = RangeRender::new(&s, None, Range::new(0, total as i64), 1000);
    let mut bounced = Vec::new();
    while let Some((buf, n)) = r.next_block(&s) {
        bounced.extend_from_slice(&buf[0][..n]);
    }
    assert_eq!(bounced, live, "the bounce is playback");
}

#[test]
fn without_a_pre_roll_the_post_roll_or_a_dip_and_the_wrap_too() {
    let w = window();
    // From the file's start, the file going on after the window: its beginning fades in from
    // the post-roll; the end is left as it is.
    let (s, t) = session(0, w, 4_000, 3, true);
    let cut = play(&s, Some(t), None, None, 3 * w, 256);
    let faded = play(&s, None, None, None, 3 * w, 256);
    let inside = smooth(&cut, &[w, 2 * w], 0);
    // (A crossfade of 1.25 ms: a little steeper than the sine itself, no step.)
    for at in [w, 2 * w] {
        assert!(jump(&cut, at) > 10.0 * inside && jump(&faded, at) <= inside * 2.0, "{} → {}", jump(&cut, at), jump(&faded, at));
    }
    assert!(smooth(&faded, &[], 0) <= inside * 2.0);
    let f = fade();
    let changed: Vec<usize> = (0..cut.len()).filter(|i| cut[*i] != faded[*i]).collect();
    // (The first pass's beginning too: it is the wrap's, played as a bounce plays it.)
    assert!(changed.iter().all(|i| [0, w, 2 * w].iter().any(|s| *i >= *s && *i < s + f / 8)), "only just after the seams");
    // The window the whole file: a short dip, no jump.
    let (s, t) = session(0, w, 0, 2, true);
    let cut = play(&s, Some(t), None, None, 2 * w, 256);
    let faded = play(&s, None, None, None, 2 * w, 256);
    assert!(jump(&faded, w) < 0.02 && jump(&cut, w) > 0.2, "{} → {}", jump(&cut, w), jump(&faded, w));
    assert!(faded[w - 1].abs() < 0.01 && faded[w].abs() < 0.01, "down to nothing at the seam");
    // The arrangement's wrap (one tile, the transport going round it): its seam too.
    let (s, t) = session(4_000, w, 0, 1, true);
    let cut = play(&s, Some(t), None, Some(w as i64), 3 * w, 256);
    let faded = play(&s, None, None, Some(w as i64), 3 * w, 256);
    let inside = smooth(&cut, &[w, 2 * w], 0);
    assert!(jump(&cut, w) > 10.0 * inside && jump(&faded, w) <= inside * 1.05, "{} → {}", jump(&cut, w), jump(&faded, w));
    // A bar-locked loop (one clip cycling on the free clock under a shorter arrangement).
    let free = Arc::new(FreeRun::default());
    assert!(free.set_locked(t, Some(0)));
    let cut = play(&s, Some(t), Some(Arc::clone(&free)), Some(5_000), 2 * w + 10, 256);
    let faded = play(&s, None, Some(free), Some(5_000), 2 * w + 10, 256);
    assert!(jump(&cut, w) > 10.0 * inside && jump(&faded, w) <= inside * 1.05, "{} → {}", jump(&cut, w), jump(&faded, w));
}

#[test]
fn one_shots_play_as_cut() {
    let w = window();
    let (s, t) = session(4_000, w, 0, 3, false);
    assert_eq!(play(&s, None, None, None, 3 * w, 256), play(&s, Some(t), None, None, 3 * w, 256));
}

#[test]
fn the_crossfade_is_short_and_at_most_an_eighth_of_a_short_loop() {
    let (s, t) = session(4_000, window(), 0, 3, true);
    let clips = s.track(t).unwrap().clips().to_vec();
    let n = neighbours(&clips, &clips[1], SR as f32, false).unwrap();
    assert_eq!(n, Neighbours { fade: 480, next: Some(4_000.0), prev: Some((4_000 + window()) as f64) });
    // The last tile wraps to the first, which begins with the arrangement.
    assert_eq!(neighbours(&clips, &clips[2], SR as f32, false).unwrap().next, Some(4_000.0));
    // A loop of 1 600 samples: a 200-sample crossfade.
    let (s, t) = session(4_000, 1_600, 0, 3, true);
    let clips = s.track(t).unwrap().clips().to_vec();
    assert_eq!(neighbours(&clips, &clips[0], SR as f32, false).unwrap().fade, 200);
    let cut = play(&s, Some(t), None, None, 4_800, 64);
    let faded = play(&s, None, None, None, 4_800, 64);
    let changed: Vec<usize> = (0..cut.len()).filter(|i| cut[*i] != faded[*i]).collect();
    assert!(changed.iter().all(|i| [1_600, 3_200, 4_800].iter().any(|s| i < s && i + 200 >= *s)), "{:?}", changed.first());
    assert!(jump(&faded, 1_600) < 0.03, "{}", jump(&faded, 1_600));
    // A file running on across a join is no seam: split tiles of a longer window change nothing.
    let (mut s, t) = session(4_000, 4_000, 4_000, 1, true);
    if let Some(pl) = s.track_mut(t).and_then(|t| t.playlist_mut()) {
        let mut second = pl.clips[0].clone();
        second.id = ClipId(9_999);
        (second.start, second.content) = (2_000, ClipContent::Audio { source: SOURCE, offset: 6_000 });
        pl.clips[0].length = 2_000;
        second.length = 2_000;
        pl.clips.push(second);
    }
    let clips = s.track(t).unwrap().clips().to_vec();
    assert_eq!(neighbours(&clips, &clips[0], SR as f32, false).map(|n| n.next), Some(None), "the join runs on; only the wrap is a seam");
}
