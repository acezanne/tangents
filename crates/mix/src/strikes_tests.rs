//! A contraption as an insert, through the engine (tangents fork): struck by its own track's notes
//! or another's, on their own samples and the same in any block size, and by a hand on it alone.

use super::*;
use soundcraft_dsp::plugins::contraption::hand;
use soundcraft_model::Insert;

const SR: usize = 48_000;
const BEAT: i64 = 24_000;

fn plate(source: f32) -> Insert {
    let mut ins = Insert::new("tg-plate");
    ins.params.insert("source".into(), source);
    ins.params.insert("mix".into(), 100.0);
    // (Nothing shakes it: only strikes are heard.)
    ins.params.insert("drive".into(), -36.0);
    ins
}

/// A silent instrument (its level all the way down) hitting pitch 36 on `beats`, a tg-plate after
/// it; and an audio track with nothing on it but a tg-plate struck by the first one's notes.
fn session(beats: &[i64]) -> (Session, TrackId, TrackId) {
    let mut s = Session::default();
    let mut seq = soundcraft_midi::Sequence::default();
    for b in beats {
        seq.notes.push(soundcraft_midi::Note { pitch: 36, velocity: 127, release_velocity: 64, channel: 0, start: b * 960, length: 240 });
    }
    let kick = s.add_track(TrackKind::Instrument, ChannelFormat::Stereo, None);
    let id = s.new_clip_id();
    if let Some(t) = s.track_mut(kick) {
        t.instrument = Some(Insert::new("tg-noise"));
        t.playlist_mut().unwrap().clips.push(Clip::midi(id, "kick", 0, 16 * BEAT, seq));
        t.mixer.inserts[1] = Some(plate(0.0));
    }
    let other = s.add_track(TrackKind::Audio, ChannelFormat::Stereo, None);
    if let Some(t) = s.track_mut(other) {
        t.mixer.inserts[0] = Some(plate(kick.0 as f32));
    }
    (s, kick, other)
}

fn alone(s: &mut Session, t: TrackId) {
    s.tracks.iter_mut().for_each(|x| x.mixer.mute = x.id != t);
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

fn starts(x: &[f32]) -> Option<usize> {
    x.iter().position(|v| v.abs() > 1e-6)
}

/// On the main output, whose inserts are run apart from the tracks'.
#[test]
fn another_tracks_notes_strike_one_on_main() {
    let (mut s, kick, other) = session(&[1]);
    let main = s.add_track(TrackKind::Master, ChannelFormat::Stereo, None);
    if let Some(t) = s.track_mut(main) {
        t.mixer.inserts[0] = Some(plate(kick.0 as f32));
    }
    for t in [kick, other] {
        s.track_mut(t).unwrap().mixer.inserts = Default::default();
    }
    let at = starts(&play(&s, 512, 2 * BEAT as usize)).expect("it is struck");
    assert!((BEAT as usize..BEAT as usize + 48).contains(&at), "at {at}");
}

#[test]
fn notes_strike_an_insert_on_their_own_samples() {
    for which in 0..2 {
        let (mut s, kick, other) = session(&[1]);
        alone(&mut s, [kick, other][which]);
        let out = play(&s, 512, 2 * BEAT as usize);
        let at = starts(&out).expect("it is struck");
        assert!((BEAT as usize..BEAT as usize + 48).contains(&at), "track {which}: at {at}");
        let small = play(&s, 64, 2 * BEAT as usize);
        let apart = out.iter().zip(&small).map(|(a, b)| (a - b).abs()).fold(0.0f32, f32::max);
        assert!(apart < 1e-3, "track {which}: the same in any block size ({apart})");
    }
    let (s, ..) = session(&[]);
    assert_eq!(starts(&play(&s, 512, BEAT as usize)), None, "and silent without notes");
}

#[test]
fn the_hand_knocks_on_the_insert_it_is_on() {
    let (mut s, kick, other) = session(&[]);
    let targets = LiveTargets::new("app");
    targets.set(2, Some(other));
    let ports = Arc::new(MidiPorts::default());
    let port = ports.assign("app");
    let knock = |s: &Session, on: u8| {
        let mut eng = MixEngine::new(SR as f32, 512);
        eng.midi_ports = Some(Arc::clone(&ports));
        eng.live_targets = Some(Arc::new(LiveTargets::new("app")));
        eng.live_targets.as_ref().unwrap().set(2, targets.track(2));
        eng.monitor_only = true;
        let mut out = vec![vec![0.0f32; 512]; 2];
        // Which device, then (a block later) the knock.
        for events in [vec![(hand::DEVICE, on)], vec![(hand::HARD, 127), (hand::KNOCK, 9)]] {
            eng.midi.clear();
            eng.midi.extend(events.iter().map(|&(data1, data2)| LiveMidi { offset: 0, port, status: 0xB2, data1, data2 }));
            eng.render(s, 0, 512, &mut out);
        }
        starts(&out[0]).is_some()
    };
    assert!(knock(&s, 0), "an insert on a track with no notes at all");
    assert!(!knock(&s, 3), "another slot's");
    alone(&mut s, kick);
    assert!(!knock(&s, 0), "and no other track's");
}

/// Struck "manually" no track's notes strike a contraption, an insert or an instrument; a kept knock
/// (a note naming the variation) does, the same live, offline and in any block size.
#[test]
fn struck_manually_notes_are_silent_and_a_kept_knock_sounds() {
    use soundcraft_dsp::plugins::contraption::{EXCITER_NOTE, KNOCK, MANUALLY};
    // An insert: neither its own track's notes nor another's.
    for which in 0..2 {
        let (mut s, kick, other) = session(&[0, 1]);
        for (t, slot) in [(kick, 1), (other, 0)] {
            s.track_mut(t).unwrap().mixer.inserts[slot] = Some(plate(MANUALLY));
        }
        alone(&mut s, [kick, other][which]);
        assert_eq!(starts(&play(&s, 512, 2 * BEAT as usize)), None, "insert {which}");
    }
    // An instrument: a note on beat 0, a knock on beat 1.
    let (mut s, kick, _) = session(&[0, 1]);
    alone(&mut s, kick);
    let t = s.track_mut(kick).unwrap();
    t.mixer.inserts = Default::default();
    t.instrument = Some(plate(MANUALLY));
    let ClipContent::Midi { sequence } = &mut t.playlist_mut().unwrap().clips[0].content else { panic!("notes") };
    (sequence.notes[1].pitch, sequence.notes[1].release_velocity) = (EXCITER_NOTE, release_for(KNOCK));
    let live = play(&s, 512, 2 * BEAT as usize);
    let at = starts(&live).expect("the knock");
    assert!((BEAT as usize..BEAT as usize + 48).contains(&at), "the knock alone: at {at}");
    let offline = {
        let mut eng = MixEngine::new(SR as f32, 512);
        let mut out = vec![vec![0.0; 512]; 2];
        let mut got = Vec::new();
        while got.len() < live.len() {
            eng.render(&s, got.len() as i64, 512, &mut out);
            got.extend_from_slice(&out[0]);
        }
        got
    };
    for (what, x) in [("offline", offline), ("in small blocks", play(&s, 64, live.len()))] {
        let apart = live.iter().zip(&x).map(|(a, b)| (a - b).abs()).fold(0.0f32, f32::max);
        assert!(apart < 1e-3, "the same {what} ({apart})");
    }
    // Struck by its notes, both sound.
    s.track_mut(kick).unwrap().instrument = Some(plate(0.0));
    assert!(starts(&play(&s, 512, BEAT as usize)).is_some_and(|at| at < 48));
}
