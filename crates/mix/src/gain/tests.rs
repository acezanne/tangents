use super::*;
use crate::ModParam;
use crate::{MixEngine, ModConnection, ModLink, ModRange, ModScope, ModTarget, Modulation};
use craft_audio::AudioBuffer;
use soundcraft_model::{ChannelFormat, Clip, SourceAudio, SourceId};
use std::sync::Arc;

const SR: f32 = 48_000.0;

/// An audio track playing 0.25 throughout.
fn dc() -> (Session, TrackId) {
    let mut s = Session::default();
    let t = s.add_track(TrackKind::Audio, ChannelFormat::Mono, None);
    let buf = AudioBuffer { sample_rate: 48_000, channels: vec![vec![0.25; 48_000]] };
    s.pool.insert(SourceId(908), Arc::new(SourceAudio::new(buf)));
    let id = s.new_clip_id();
    if let Some(pl) = s.track_mut(t).and_then(|t| t.playlist_mut()) {
        pl.clips.push(Clip::audio(id, "dc", SourceId(908), 0, 0, 48_000));
    }
    (s, t)
}

/// The left of `total` samples from 0 in blocks of `block`; `at` changes the session before each.
fn play(s: &mut Session, m: Option<Arc<Modulation>>, block: usize, total: usize, mut at: impl FnMut(&mut Session, usize)) -> Vec<f32> {
    let mut eng = MixEngine::new(SR, block);
    eng.modulation = m;
    let mut out = vec![vec![0.0; block]; 2];
    let mut got = Vec::new();
    while got.len() < total {
        at(s, got.len());
        eng.free_clock = Some(got.len() as i64);
        let n = block.min(total - got.len());
        eng.render(s, got.len() as i64, n, &mut out);
        got.extend_from_slice(&out[0][..n]);
    }
    got
}

fn table(s: &Session, t: TrackId, signal: Vec<f32>) -> Option<Arc<Modulation>> {
    let len = s.tempo.samples_to_ticks(48_000, s.sample_rate);
    let target = ModTarget { track: t, param: ModParam::Gain, range: ModRange::Linear { min: 0.0, max: GAIN_MAX }, rest: None };
    let conn = ModConnection {
        signal: signal.into(),
        ratio: 1.0,
        depth: 1.0,
        gain: 1.0,
        targets: vec![ModLink::full(target)],
        live: None,
        driven: None,
        scope: ModScope::default(),
    };
    Some(Arc::new(Modulation::new(0, len, vec![conn])))
}

fn steepest(x: &[f32]) -> f32 {
    x.windows(2).map(|w| (w[1] - w[0]).abs()).fold(0.0, f32::max)
}

#[test]
fn silence_as_it_is_and_twice_as_loud() {
    let (mut s, t) = dc();
    let plain = play(&mut s, None, 256, 4096, |_, _| {});
    assert!(plain[2000] > 0.1);
    for (g, want) in [(0.0, 0.0), (0.5, 0.5), (1.0, 1.0), (2.0, 2.0), (9.0, 2.0)] {
        s.edit.values.insert(gain_key(t), g);
        let out = play(&mut s, None, 256, 4096, |_, _| {});
        assert!(out.iter().zip(&plain).all(|(a, b)| (a - b * want).abs() < 1e-6), "gain {g}, from the first sample");
    }
    s.edit.values.insert(gain_key(TrackId(t.0 + 100)), 0.0);
    s.edit.values.remove(&gain_key(t));
    assert_eq!(play(&mut s, None, 256, 4096, |_, _| {}), plain, "another track's is not its");
}

#[test]
fn a_moved_slider_does_not_step() {
    let (mut s, t) = dc();
    let plain = play(&mut s, None, 256, 8192, |_, _| {});
    let out = play(&mut s, None, 256, 8192, |s, at| {
        s.edit.values.insert(gain_key(t), if at < 4096 { 2.0 } else { 0.0 });
    });
    assert!(out[4000] > plain[4000] * 1.9 && out[8000] == 0.0);
    assert!(steepest(&out) < 0.25 * 1.1 / (GAIN_RAMP_S * SR), "{}", steepest(&out));
}

#[test]
fn a_curve_moves_it_smoothly_the_same_at_any_block_size_over_the_slider() {
    let (mut s, t) = dc();
    s.edit.values.insert(gain_key(t), 0.0);
    let ramp: Vec<f32> = (0..512).map(|i| i as f32 / 511.0).collect();
    let m = table(&s, t, ramp);
    let whole = play(&mut s, m.clone(), 1024, 40_000, |_, _| {});
    let plain = {
        let (mut s, _) = dc();
        play(&mut s, None, 1024, 40_000, |_, _| {})
    };
    for at in [6000, 12_000, 24_000, 36_000] {
        let g = whole[at] / plain[at];
        assert!((g - at as f32 / 24_000.0).abs() < 0.02, "linear in gain: {g} at {at}");
    }
    assert!(steepest(&whole) < 1e-4, "no steps: {}", steepest(&whole));
    for block in [37, 128, 512] {
        let out = play(&mut s, m.clone(), block, 40_000, |_, _| {});
        assert!(out.iter().zip(&whole).all(|(a, b)| (a - b).abs() < 1e-5), "block {block}");
    }
    // A square: its jumps are short fades.
    let square = table(&s, t, (0..512).map(|i| if i % 128 < 64 { 1.0 } else { 0.0 }).collect());
    let out = play(&mut s, square, 256, 40_000, |_, _| {});
    assert!(steepest(&out) < 0.25 * 1.1 / (GAIN_RAMP_S * SR), "{}", steepest(&out));
}

#[test]
fn a_lane_on_its_slot_plays() {
    let (mut s, t) = dc();
    let mut l = AutomationLane::new(gain_param());
    l.set_point(0, 0.0);
    l.set_point(24_000, 1.0);
    s.track_mut(t).unwrap().automation.push(l);
    let out = play(&mut s, None, 256, 40_000, |_, _| {});
    assert!(out[0].abs() < 1e-6 && (out[12_000] / out[30_000] - 0.5).abs() < 0.01);
}
