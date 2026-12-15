//! tg-noise through the engine (tangents fork): its pump ducks on another track's hits, handed
//! to it as key hits (never as played notes), ahead of the hit by the lookahead, the same in any
//! block size and in a bounce.

use super::*;
use soundcraft_model::Insert;

const SR: usize = 48_000;
const BEAT: i64 = 24_000;

fn notes(beats: &[i64], pitch: u8) -> soundcraft_midi::Sequence {
    let mut seq = soundcraft_midi::Sequence::default();
    for b in beats {
        seq.notes.push(soundcraft_midi::Note { pitch, velocity: 127, release_velocity: 64, channel: 0, start: b * 960, length: 240 });
    }
    seq
}

/// A muted kick track hitting pitch 36 on `beats`, and a tg-noise track (level 1, pump 1) keyed
/// by it (`source`: the kick, or none), itself playing `own` (pitch 36 on those beats).
fn session(beats: &[i64], keyed: bool, own: &[i64]) -> Session {
    let mut s = Session::default();
    let kick = s.add_track(TrackKind::Instrument, ChannelFormat::Stereo, None);
    let cid = s.new_clip_id();
    if let Some(t) = s.track_mut(kick) {
        t.instrument = Some(Insert::new("subtractive_synth"));
        t.mixer.mute = true;
        t.playlist_mut().unwrap().clips.push(Clip::midi(cid, "kick", 0, 16 * BEAT, notes(beats, 36)));
    }
    let noise = s.add_track(TrackKind::Instrument, ChannelFormat::Stereo, None);
    let cid = s.new_clip_id();
    let mut ins = Insert::new("tg-noise");
    ins.params.insert("level".into(), 1.0);
    ins.params.insert("pump".into(), 1.0);
    ins.params.insert("source".into(), if keyed { kick.0 as f32 } else { 0.0 });
    if let Some(t) = s.track_mut(noise) {
        t.instrument = Some(ins);
        t.playlist_mut().unwrap().clips.push(Clip::midi(cid, "own", 0, 16 * BEAT, notes(own, 36)));
    }
    s
}

fn play(s: &Session, block: usize, total: usize) -> Vec<f32> {
    let mut eng = MixEngine::new(SR as f32, block);
    let mut out = vec![vec![0.0; block]; 2];
    let (mut pos, mut got) = (0i64, Vec::new());
    while got.len() < total {
        eng.free_clock = Some(pos);
        eng.render(s, pos, block, &mut out);
        got.extend_from_slice(&out[0]);
        pos += block as i64;
    }
    got.truncate(total);
    got
}

fn rms(x: &[f32]) -> f32 {
    (x.iter().map(|v| v * v).sum::<f32>() / x.len() as f32).sqrt()
}

#[test]
fn the_kick_ducks_the_noise_on_the_hit_with_no_latency() {
    let s = session(&[1, 3], true, &[]);
    let out = play(&s, 512, 4 * BEAT as usize);
    let hit = BEAT as usize;
    let before = rms(&out[hit - 4000..hit - 2000]);
    assert!(before > 0.02, "the noise sounds: {before}");
    assert!(rms(&out[hit + 100..hit + 400]) < before * 0.1, "ducked on the hit");
    // The duck starts ahead of the hit (the lookahead lets it), not after it.
    assert!(rms(&out[hit - 40..hit]) < before * 0.7, "already going down at the hit");
    assert!(rms(&out[2 * hit - 3000..2 * hit - 1000]) > before * 0.5, "back before the next beat");
    assert_eq!(play(&s, 64, 4 * BEAT as usize), out, "any block size");
}

#[test]
fn its_own_notes_are_not_keys_and_no_source_is_no_pump() {
    // The noise track plays pitch 36 itself, listens to nothing: no ducking at all.
    let s = session(&[], false, &[1, 2]);
    let out = play(&s, 512, 4 * BEAT as usize);
    let a = rms(&out[BEAT as usize - 4000..BEAT as usize - 2000]);
    let b = rms(&out[BEAT as usize + 100..BEAT as usize + 2100]);
    assert!(b > a * 0.5, "{a} {b}");
}

#[test]
fn a_bounce_ducks_as_the_live_transport_does() {
    let s = session(&[1, 2, 3, 5], true, &[]);
    let n = 6 * BEAT as usize;
    let live = play(&s, 300, n);
    let bounced = render_range(&s, Range::new(0, n as i64), 1024);
    let diff = (0..n).map(|i| (live[i] - bounced[0][i]).abs()).fold(0.0f32, f32::max);
    assert!(diff < 1e-6, "bounce = live: {diff}");
}
