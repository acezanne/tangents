//! The modulation matrix played through the engine (tangents fork): a fader, an insert's
//! parameter and the pan follow it; playback in any block size and a bounce render the very same
//! samples; a slow curve goes on across loop passes; and without a matrix nothing changes.

use super::*;
use craft_audio::AudioBuffer;
use soundcraft_model::{Insert, SourceAudio, SourceId};

const SR: i64 = 48_000;
/// The arrangement: one second (two beats at 120 bpm).
const LEN: i64 = SR;

fn dc_session(frames: i64) -> (Session, TrackId) {
    let mut s = Session::default();
    let t = s.add_track(TrackKind::Audio, ChannelFormat::Mono, None);
    let buf = AudioBuffer { sample_rate: SR as u32, channels: vec![vec![0.5; frames as usize]] };
    s.pool.insert(SourceId(907), Arc::new(SourceAudio::new(buf)));
    let id = s.new_clip_id();
    if let Some(pl) = s.track_mut(t).and_then(|t| t.playlist_mut()) {
        pl.clips.push(Clip::audio(id, "dc", SourceId(907), 0, 0, frames));
    }
    (s, t)
}

/// The arrangement in ticks.
fn len_ticks(s: &Session) -> i64 {
    let t = 2 * TICKS_PER_QUARTER;
    assert_eq!(s.tempo.tick_to_samples(t, s.sample_rate), LEN);
    t
}

fn ramp(n: usize) -> Arc<[f32]> {
    (0..n).map(|i| i as f32 / n as f32).collect()
}

fn table(s: &Session, signal: Arc<[f32]>, ratio: f64, targets: Vec<ModTarget>) -> Arc<Modulation> {
    Arc::new(Modulation::new(
        0,
        len_ticks(s),
        vec![ModConnection {
            signal,
            ratio,
            depth: 1.0,
            gain: 1.0,
            targets: targets.into_iter().map(ModLink::full).collect(),
            live: None,
            driven: None,
            scope: crate::ModScope::default(),
        }],
    ))
}

/// The left output of `total` samples played from 0 in blocks of `block`, looping over the
/// arrangement, the free clock running on.
fn play(s: &Session, m: Option<Arc<Modulation>>, block: usize, total: usize) -> Vec<f32> {
    let mut eng = MixEngine::new(SR as f32, block);
    eng.modulation = m;
    let mut out = vec![vec![0.0; block]; 2];
    let (mut pos, mut clock, mut got) = (0i64, 0i64, Vec::new());
    while got.len() < total {
        if pos >= LEN {
            pos = 0;
        }
        let n = block.min((LEN - pos) as usize);
        eng.free_clock = Some(clock);
        eng.render(s, pos, n, &mut out);
        got.extend_from_slice(&out[0][..n]);
        pos += n as i64;
        clock += n as i64;
    }
    got.truncate(total);
    got
}

fn fader(t: TrackId) -> ModTarget {
    ModTarget { track: t, param: ModParam::Volume, range: ModRange::Fader { low: -60.0, high: 0.0 }, rest: None }
}

#[test]
fn the_fader_follows_the_curve() {
    let (s, t) = dc_session(LEN);
    let plain = play(&s, None, 256, LEN as usize);
    let m = table(&s, ramp(1000), 1.0, vec![fader(t)]);
    let out = play(&s, Some(m), 256, LEN as usize);
    let at = |x: &[f32], i: usize| x[i].abs();
    assert!(at(&out, 100) < 0.01, "silent at the curve's foot: {}", at(&out, 100));
    // -30 dB at the middle.
    let mid = 20.0 * (at(&out, LEN as usize / 2) / at(&plain, LEN as usize / 2)).log10();
    assert!((mid + 30.0).abs() < 0.1, "-30 dB at the middle: {mid}");
    assert!(at(&out, LEN as usize - 10) / at(&plain, LEN as usize - 10) > 0.97);
    // Smooth: no step larger than the ramp's slope allows.
    let steps = out.windows(2).map(|w| (w[1] - w[0]).abs()).fold(0.0f32, f32::max);
    assert!(steps < 2e-4, "the fader ramps sample by sample: {steps}");
}

#[test]
fn any_block_size_and_a_bounce_render_the_same() {
    let (mut s, t) = dc_session(LEN);
    let mut ins = Insert::new("gain");
    ins.params.insert("gain".into(), 0.0);
    s.track_mut(t).unwrap().mixer.inserts[0] = Some(ins);
    let sig: Arc<[f32]> = (0..64).map(|i| if i % 2 == 0 { 0.2 } else { 0.9 }).collect();
    let targets = vec![
        fader(t),
        ModTarget { track: t, param: ModParam::Plugin { slot: 0, param: "gain".into() }, range: ModRange::Linear { min: -24.0, max: 0.0 }, rest: None },
    ];
    let m = table(&s, sig, 2.0, targets);
    let a = play(&s, Some(Arc::clone(&m)), 256, 2 * LEN as usize);
    let b = play(&s, Some(Arc::clone(&m)), 333, 2 * LEN as usize);
    let c = play(&s, Some(Arc::clone(&m)), 1024, 2 * LEN as usize);
    // The same values at the same samples; only the fader's ramp, stepped by one ratio per
    // stretch of a block, rounds differently (well under -100 dB).
    let diff = |x: &[f32], y: &[f32]| x.iter().zip(y).map(|(p, q)| (p - q).abs()).fold(0.0f32, f32::max);
    assert!(diff(&a, &b) < 1e-6, "callback-sized blocks: {}", diff(&a, &b));
    assert!(diff(&a, &c) < 1e-6, "bounce-sized blocks: {}", diff(&a, &c));
    // A bounce of the arrangement: the offline renderer, no free clock (the first pass).
    let mut r = RangeRender::new(&s, None, Range::new(0, LEN), 1024);
    r.set_modulation(Some(m));
    let mut off = Vec::new();
    while let Some((buf, n)) = r.next_block(&s) {
        off.extend_from_slice(&buf[0][..n]);
    }
    assert_eq!(off.len(), LEN as usize);
    assert!(diff(&off, &a[..LEN as usize]) < 1e-6, "bounce = live: {}", diff(&off, &a[..LEN as usize]));
}

/// A negative gain is the signal upside down: played and bounced as the turned over signal is.
#[test]
fn a_negative_gain_inverts_live_and_in_a_bounce() {
    let (s, t) = dc_session(LEN);
    let with = |signal: Arc<[f32]>, gain: f32| {
        // (Off the fader's floor, where the last bit decides between -60 dB and silence.)
        let targets = vec![ModLink { min: 0.1, ..ModLink::full(fader(t)) }];
        let c = ModConnection { signal, ratio: 1.0, depth: 1.0, gain, targets, live: None, driven: None, scope: crate::ModScope::default() };
        Arc::new(Modulation::new(0, len_ticks(&s), vec![c]))
    };
    let bounce = |m: Arc<Modulation>| {
        let mut r = RangeRender::new(&s, None, Range::new(0, LEN), 1024);
        r.set_modulation(Some(m));
        let mut off = Vec::new();
        while let Some((buf, n)) = r.next_block(&s) {
            off.extend_from_slice(&buf[0][..n]);
        }
        off
    };
    let diff = |x: &[f32], y: &[f32]| x.iter().zip(y).map(|(p, q)| (p - q).abs()).fold(0.0f32, f32::max);
    let up = ramp(64);
    let over: Arc<[f32]> = up.iter().map(|v| 1.0 - v).collect();
    for gain in [1.0, 3.0] {
        let live = play(&s, Some(with(Arc::clone(&up), -gain)), 256, LEN as usize);
        assert!(diff(&live, &play(&s, Some(with(Arc::clone(&over), gain)), 256, LEN as usize)) < 1e-5, "live, {gain}");
        assert!(diff(&live, &play(&s, Some(with(Arc::clone(&up), gain)), 256, LEN as usize)) > 0.1, "not as drawn");
        assert!(diff(&live, &bounce(with(Arc::clone(&up), -gain))) < 1e-6, "bounce = live, {gain}");
    }
}

#[test]
fn a_slow_curve_goes_on_across_passes() {
    let (s, t) = dc_session(LEN);
    // Over two passes: the first pass climbs to the middle, the second on to the top.
    let m = table(&s, ramp(1000), 0.5, vec![ModTarget { track: t, param: ModParam::Volume, range: ModRange::Linear { min: -40.0, max: 0.0 }, rest: None }]);
    let out = play(&s, Some(m), 512, 2 * LEN as usize);
    let plain = play(&s, None, 512, 2 * LEN as usize);
    let db = |i: usize| 20.0 * (out[i].abs() / plain[i].abs()).log10();
    assert!((db(LEN as usize - 1) - -20.0).abs() < 0.2, "the middle at the first pass's end: {}", db(LEN as usize - 1));
    assert!((db(LEN as usize + 1) - -20.0).abs() < 0.2, "no jump at the wrap: {}", db(LEN as usize + 1));
    assert!(db(2 * LEN as usize - 1) > -0.2, "the top at the second's end: {}", db(2 * LEN as usize - 1));
}

#[test]
fn pan_and_a_missing_track_and_no_matrix() {
    let (s, t) = dc_session(LEN);
    let plain = play(&s, None, 256, 4800);
    // An empty matrix and one on a track that is not there change nothing.
    let empty = Arc::new(Modulation::new(0, len_ticks(&s), Vec::new()));
    assert_eq!(play(&s, Some(empty), 256, 4800), plain);
    let gone = table(&s, ramp(10), 1.0, vec![fader(TrackId(999))]);
    assert_eq!(play(&s, Some(gone), 256, 4800), plain);
    // Hard left: the right channel goes quiet.
    let left = table(
        &s,
        Arc::from([0.0f32].as_slice()),
        1.0,
        vec![ModTarget { track: t, param: ModParam::Pan, range: ModRange::Linear { min: -1.0, max: 1.0 }, rest: None }],
    );
    let mut eng = MixEngine::new(SR as f32, 256);
    eng.modulation = Some(left);
    let mut out = vec![vec![0.0; 256]; 2];
    eng.render(&s, 0, 256, &mut out);
    assert!(out[0][200].abs() > 0.3 && out[1][200].abs() < 1e-3, "left {} right {}", out[0][200], out[1][200]);
}

fn tied(signal: Arc<[f32]>, t: ModTarget, parts: Option<&[u64]>, from_start: bool) -> ModConnection {
    let scope = crate::ModScope { parts: parts.map(Into::into), from_start };
    ModConnection { signal, ratio: 1.0, depth: 1.0, gain: 1.0, targets: vec![ModLink::full(t)], live: None, driven: None, scope }
}

#[test]
fn a_connection_tied_to_parts_counts_only_there_over_the_others_and_from_its_start() {
    use crate::{PartCell, PartNow};
    let (s, t) = dc_session(LEN);
    let flat: Arc<[f32]> = vec![0.25; 4].into();
    let conns = vec![tied(flat, fader(t), None, false), tied(ramp(1000), fader(t), Some(&[7]), true)];
    let cell = Arc::new(PartCell::default());
    let m = Modulation::new(0, len_ticks(&s), conns).with_part(Arc::clone(&cell));
    let at = |clock: i64| {
        let mut v = Vec::new();
        m.evaluate(m.time_at(&s, clock % LEN, Some(clock), Some(clock)), &mut v);
        v[0]
    };
    let global = fader(t).range.value(0.25);
    assert_eq!(at(1000), global);
    let from = LEN / 4;
    cell.set(None, Some((from, Some(PartNow { id: 7, from, pass: LEN as f64 }))));
    assert_eq!((at(from - 1), at(from)), (global, fader(t).range.value(0.0)), "handed over on the sample, its curve from its start");
    assert!((at(from + LEN / 2) - fader(t).range.value(0.5)).abs() < 0.01);
    cell.set(Some(PartNow { id: 8, from, pass: LEN as f64 }), None);
    assert_eq!(at(from + 10), global, "another part");
}

#[test]
fn a_target_moved_only_in_other_parts_plays_as_without_the_matrix() {
    let (s, t) = dc_session(LEN);
    let m = Modulation::new(0, len_ticks(&s), vec![tied(ramp(1000), fader(t), Some(&[7]), false)]);
    assert_eq!(play(&s, Some(Arc::new(m)), 256, LEN as usize), play(&s, None, 256, LEN as usize));
}

#[test]
fn a_renders_parts_take_turns_on_their_samples_each_from_its_start() {
    use crate::{PartCell, PartNow};
    let (s, t) = dc_session(LEN);
    let (turn, pass) = (LEN / 4, LEN as f64);
    let part = |id: u64, from: i64| (from, Some(PartNow { id, from, pass }));
    let cell = PartCell::planned(vec![part(7, 0), part(8, turn), (2 * turn, None), part(7, 3 * turn)]);
    let conns = vec![tied(ramp(1000), fader(t), Some(&[7]), true)];
    let m = Modulation::new(0, len_ticks(&s), conns).with_part(Arc::new(cell));
    let at = |clock: i64| {
        let mut v = Vec::new();
        m.evaluate(m.time_at(&s, clock % LEN, Some(clock), Some(clock)), &mut v);
        v[0]
    };
    assert!(at(turn - 1) > at(0) && at(turn).is_nan() && at(2 * turn).is_nan() && at(3 * turn - 1).is_nan());
    assert_eq!((at(3 * turn), at(3 * turn + 100)), (at(0), at(100)), "its turn again: from the curve's start");
}
