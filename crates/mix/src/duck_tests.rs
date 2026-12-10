//! tg-duck through the engine (tangents fork): a steady tone ducked by another track's notes,
//! on their own samples (ahead of them by the anticipation, which needs no latency), the same
//! in any block size, round a loop, and not at all when the source has gone.

use super::*;
use craft_audio::AudioBuffer;
use soundcraft_model::{Insert, SourceAudio, SourceId};

const SR: usize = 48_000;
/// A quarter note at the default 120 bpm.
const BEAT: i64 = 24_000;
const TONE: SourceId = SourceId(907);

/// A muted instrument track playing pitch 36 on each of `beats` (velocity `vel`), and an audio
/// track holding 0.5 through tg-duck (`params`) listening to it.
fn session(beats: &[i64], vel: u8, params: &[(&str, f32)]) -> (Session, TrackId, TrackId) {
    let mut s = Session::default();
    let src = s.add_track(TrackKind::Instrument, ChannelFormat::Stereo, None);
    let mut seq = soundcraft_midi::Sequence::default();
    for b in beats {
        seq.notes.push(soundcraft_midi::Note { pitch: 36, velocity: vel, release_velocity: 64, channel: 0, start: b * 960, length: 240 });
    }
    let cid = s.new_clip_id();
    if let Some(t) = s.track_mut(src) {
        t.instrument = Some(Insert::new("subtractive_synth"));
        t.mixer.mute = true;
        t.playlist_mut().unwrap().clips.push(Clip::midi(cid, "kick", 0, 16 * BEAT, seq));
    }
    let bass = s.add_track(TrackKind::Audio, ChannelFormat::Mono, None);
    let len = 16 * BEAT as usize;
    s.pool.insert(TONE, Arc::new(SourceAudio::new(AudioBuffer { sample_rate: SR as u32, channels: vec![vec![0.5; len]] })));
    let id = s.new_clip_id();
    let mut ins = Insert::new("tg-duck");
    ins.params.insert("source".into(), src.0 as f32);
    ins.params.insert("velocity".into(), 0.0);
    for (k, v) in params {
        ins.params.insert((*k).into(), *v);
    }
    if let Some(t) = s.track_mut(bass) {
        t.playlist_mut().unwrap().clips.push(Clip::audio(id, "tone", TONE, 0, 0, len as i64));
        t.mixer.inserts[0] = Some(ins);
    }
    (s, src, bass)
}

/// The left output played from 0 in blocks of `block`, looping over `0..loop_end` if given.
fn play(s: &Session, block: usize, loop_end: Option<i64>, total: usize) -> Vec<f32> {
    let mut eng = MixEngine::new(SR as f32, block);
    let mut out = vec![vec![0.0; block]; 2];
    let (mut pos, mut clock, mut got) = (0i64, 0i64, Vec::new());
    eng.looped = loop_end.map(|e| Range::new(0, e));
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

fn ms(x: f64) -> usize {
    (x * SR as f64 / 1000.0).round() as usize
}

#[test]
fn a_kick_ducks_the_tone_on_its_own_sample_and_ahead_of_it_by_the_anticipation() {
    // 12 dB; onset all the way early (30 ms ahead).
    let (s, ..) = session(&[1, 3], 127, &[("depth", 0.5), ("onset", 0.0)]);
    let out = play(&s, 512, None, 4 * BEAT as usize);
    let level = out[1000];
    assert!(level > 0.1, "the tone sounds: {level}");
    let hit = BEAT as usize;
    let start = out[100..].iter().position(|v| *v < level * 0.9999).unwrap() + 100;
    assert!((start as i64 - (hit - ms(30.0)) as i64).abs() <= 1, "it starts 30 ms before the hit: {start}");
    let db = 20.0 * (out[hit] / level).log10();
    assert!((db + 12.0).abs() < 0.1, "all the way down on the hit: {db}");
    assert!((out[2 * BEAT as usize] - level).abs() < 1e-4, "back by the next beat");
    // The same in any block size.
    assert_eq!(play(&s, 64, None, 4 * BEAT as usize), out);
}

#[test]
fn round_a_loop_the_first_hit_is_anticipated_too() {
    // A two-beat loop with the kick on its first beat: after the first pass the duck starts 30
    // ms before the loop comes round.
    let (s, ..) = session(&[0], 127, &[("depth", 0.5), ("onset", 0.0)]);
    let out = play(&s, 480, Some(2 * BEAT), 5 * BEAT as usize);
    let level = out[ms(500.0)];
    let wrap = 2 * BEAT as usize;
    let before = out[wrap - ms(40.0)..wrap].iter().position(|v| *v < level * 0.9999).map(|p| wrap - ms(40.0) + p);
    assert!(before.is_some_and(|b| (b as i64 - (wrap - ms(30.0)) as i64).abs() <= 1), "{before:?}");
    assert!((20.0 * (out[wrap] / level).log10() + 12.0).abs() < 0.1);
}

#[test]
fn velocity_scales_and_a_gone_source_or_another_note_leaves_the_tone_alone() {
    let (s, ..) = session(&[1], 64, &[("depth", std::f32::consts::FRAC_1_SQRT_2), ("velocity", 100.0)]);
    let out = play(&s, 256, None, 2 * BEAT as usize);
    let db = 20.0 * (out[BEAT as usize + ms(1.0)] / out[1000]).log10();
    assert!((db + 24.0 * 64.0 / 127.0).abs() < 0.2, "{db}");
    // The source deleted: nothing ducks, nothing fails.
    let (mut s, src, _) = session(&[1], 127, &[]);
    s.tracks.retain(|t| t.id != src);
    let out = play(&s, 256, None, 2 * BEAT as usize);
    assert!(out[ms(10.0)..].iter().all(|v| (*v - out[ms(10.0)]).abs() < 1e-6));
    // Listening for the snare only.
    let (s, ..) = session(&[1], 127, &[("note", 38.0)]);
    let out = play(&s, 256, None, 2 * BEAT as usize);
    assert!(out[ms(10.0)..].iter().all(|v| (*v - out[ms(10.0)]).abs() < 1e-6));
}

#[test]
fn a_bounce_ducks_as_the_live_transport_does() {
    let (s, ..) = session(&[1, 2, 3, 5], 110, &[("onset", 0.15), ("curve", 0.9), ("hold", 20.0)]);
    let n = 6 * BEAT as usize;
    let live = play(&s, 300, None, n);
    let bounced = render_range(&s, Range::new(0, n as i64), 1024);
    let diff = (0..n).map(|i| (live[i] - bounced[0][i]).abs()).fold(0.0f32, f32::max);
    assert!(diff < 1e-6, "bounce = live: {diff}");
}

#[test]
fn a_muted_row_still_ducks_and_a_third_duck_on_a_strip_stays_still() {
    // The source track is muted (see `session`) and now its kick's row too: still the pump.
    let (s, src, bass) = session(&[1], 127, &[("depth", 0.5), ("onset", 0.0)]);
    let mut eng = MixEngine::new(SR as f32, 512);
    let mutes = Arc::new(NoteMutes::new());
    assert!(mutes.set(src, 1 << 36));
    eng.note_mutes = Some(mutes);
    let mut out = vec![vec![0.0; 512]; 2];
    let mut got = Vec::new();
    let mut pos = 0i64;
    while got.len() < 2 * BEAT as usize {
        eng.free_clock = Some(pos);
        eng.render(&s, pos, 512, &mut out);
        got.extend_from_slice(&out[0]);
        pos += 512;
    }
    let db = 20.0 * (got[BEAT as usize] / got[1000]).log10();
    assert!((db + 12.0).abs() < 0.1, "a ghost kick: {db}");
    // Three tg-ducks, each 12 dB: the first two duck (24 dB), the third stays still.
    let mut s3 = s.clone();
    let first = s3.track(bass).unwrap().mixer.inserts[0].clone();
    if let Some(t) = s3.track_mut(bass) {
        t.mixer.inserts[1] = first.clone();
        t.mixer.inserts[2] = first;
    }
    let out = play(&s3, 512, None, 2 * BEAT as usize);
    let db = 20.0 * (out[BEAT as usize] / out[1000]).log10();
    assert!((db + 24.0).abs() < 0.1, "two of three: {db}");
}
