//! tangents fork: a stop ends without a click. Low sines played through the audio callback are
//! stopped anywhere in their wave; the output may not step further between two frames than a
//! fade of the sine itself does, and is silent soon after.

use super::*;
use soundcraft_model::{ChannelFormat, Clip, ClipContent, Insert, Route, SourceAudio, SourceId, TrackKind};

const RATE: usize = 48_000;
const LEVEL: f32 = 0.5;

/// A session playing a 100 Hz sine at [`LEVEL`] for two seconds, through `insert` if given.
fn sine(insert: Option<&str>) -> Session {
    let mut s = Session::default();
    s.edit.click = false;
    let t = s.add_track(TrackKind::Audio, ChannelFormat::Mono, None);
    let x = (0..2 * RATE).map(|i| LEVEL * (std::f32::consts::TAU * 100.0 * i as f32 / RATE as f32).sin()).collect();
    s.pool.insert(SourceId(5), Arc::new(SourceAudio::new(craft_audio::AudioBuffer { sample_rate: 48_000, channels: vec![x] })));
    let id = s.new_clip_id();
    let track = s.track_mut(t).unwrap();
    track.playlist_mut().unwrap().clips.push(Clip::audio(id, "sine", SourceId(5), 0, 0, 2 * RATE as i64));
    track.mixer.inserts[0] = insert.map(Insert::new);
    s
}

/// The left channel of `calls` callbacks of `call` frames.
fn heard(driver: &mut Driver, call: usize, calls: usize) -> Vec<f32> {
    (0..calls).flat_map(|_| driver.render(call).chunks(2).map(|f| f[0]).collect::<Vec<_>>()).collect()
}

/// The largest step between two frames.
fn step(x: &[f32]) -> f32 {
    x.windows(2).map(|w| (w[1] - w[0]).abs()).fold(0.0, f32::max)
}

fn peak(x: &[f32]) -> f32 {
    x.iter().fold(0.0, |m, v| m.max(v.abs()))
}

/// A session holding one low note on a synth for two seconds.
fn note() -> Session {
    let mut s = Session::default();
    s.edit.click = false;
    let t = s.add_track(TrackKind::Instrument, ChannelFormat::Stereo, None);
    let id = s.new_clip_id();
    let mut clip = Clip::midi(id, "note", 0, 2 * RATE as i64, Default::default());
    if let ClipContent::Midi { sequence, .. } = &mut clip.content {
        let low = serde_json::json!({ "pitch": 36, "velocity": 100, "release_velocity": 64, "channel": 0, "start": 0, "length": 3840 });
        sequence.notes.push(serde_json::from_value(low).unwrap());
    }
    let track = s.track_mut(t).unwrap();
    let mut synth = Insert::new("subtractive_synth");
    // A sine-like tone, so that any step is the stop's.
    synth.params.insert("cutoff".into(), 200.0);
    track.instrument = Some(synth);
    track.playlist_mut().unwrap().clips.push(clip);
    s
}

/// Stops after `calls` callbacks by `stop`: what was heard before it, and after.
fn stopped(s: Session, call: usize, calls: usize, stop: impl Fn(&Player)) -> (Vec<f32>, Vec<f32>) {
    let (player, mut driver) = Player::driven(Arc::new(s));
    player.play(0, None, None);
    let before = heard(&mut driver, call, calls);
    stop(&player);
    let mut after = vec![*before.last().unwrap()];
    after.extend(heard(&mut driver, call, RATE / 4 / call));
    (before, after)
}

#[test]
fn a_stop_fades_what_plays_wherever_its_wave_is() {
    for call in [64, 100, 480, 1024] {
        for calls in 20..28 {
            let (before, after) = stopped(sine(None), call, calls, Player::stop);
            assert!(peak(&before) > 0.5 * LEVEL, "it plays");
            assert!(
                step(&after) < 1.5 * step(&before),
                "callbacks of {call}, stopped after {calls}: a step of {} (the sine's own: {})",
                step(&after),
                step(&before)
            );
            assert_eq!(peak(&after[RATE / 20..]), 0.0, "silent within 50 ms");
        }
    }
}

#[test]
fn a_held_note_fades_and_does_not_come_back() {
    for calls in 100..120 {
        let (before, after) = stopped(note(), 100, calls, Player::stop);
        assert!(peak(&before) > 0.01, "it plays: {}", peak(&before));
        assert!(step(&after) < 1.5 * step(&before), "{} against {}", step(&after), step(&before));
        assert_eq!(peak(&after[RATE / 20..]), 0.0);
    }
}

#[test]
fn a_stop_fades_at_another_device_rate_and_across_a_loops_end() {
    for calls in 20..28 {
        let (player, mut driver) = Player::driven(Arc::new(sine(None)));
        driver.state.device_rate = 44_100.0;
        // Ten whole waves: the loop itself joins without a step. Its end comes within the fade
        // of one of the stops.
        player.play(0, None, Some(Range::new(0, 4_800)));
        let before = heard(&mut driver, 100, calls + 20);
        player.stop();
        let mut after = vec![*before.last().unwrap()];
        after.extend(heard(&mut driver, 100, 60));
        assert!(step(&after) < 1.5 * step(&before), "{} against {}", step(&after), step(&before));
        assert_eq!(peak(&after[RATE / 20..]), 0.0);
    }
}

#[test]
fn a_stop_then_a_locate_or_a_silence_in_one_go_fades_too() {
    let acts: [fn(&Player); 3] = [|p| p.locate(0), Player::silence, Player::stop];
    for act in acts {
        for calls in 20..28 {
            let (before, after) = stopped(sine(None), 100, calls, |p| {
                p.stop();
                act(p);
            });
            assert!(step(&after) < 2.0 * step(&before), "{} against {}", step(&after), step(&before));
            assert_eq!(peak(&after[RATE / 20..]), 0.0);
        }
    }
}

#[test]
fn what_waits_in_the_delay_compensation_fades_as_well() {
    // A second, silent track with a look-ahead limiter: the sine waits for it.
    let mut s = sine(None);
    let t = s.add_track(TrackKind::Audio, ChannelFormat::Mono, None);
    s.edit.delay_compensation = true;
    s.track_mut(t).unwrap().mixer.inserts[0] = Some(Insert::new("maximizer"));
    for calls in 20..28 {
        let (before, after) = stopped(s.clone(), 100, calls, Player::stop);
        assert!(step(&after) < 1.5 * step(&before), "{} against {}", step(&after), step(&before));
        assert_eq!(peak(&after[RATE / 10..]), 0.0);
    }
}

#[test]
fn playback_to_an_end_inside_a_clip_fades_out() {
    for end in 4_800..4_810 {
        let (player, mut driver) = Player::driven(Arc::new(sine(None)));
        // Ends spread over the wave.
        player.play(0, Some(end * 7), None);
        let x = heard(&mut driver, 100, 600);
        assert!(!player.is_playing());
        assert!(step(&x) < 1.5 * step(&x[..20_000]), "{end}: {}", step(&x));
        assert_eq!(peak(&x[(end * 7) as usize + RATE / 20..]), 0.0);
        assert_eq!(player.position(), end * 7, "the playhead stands at the end");
    }
}

#[test]
fn a_ringing_reverb_goes_on_through_a_stop_and_fades_when_the_playhead_moves() {
    let mut s = sine(None);
    let bus = s.add_bus("Verb", ChannelFormat::Stereo);
    let aux = s.add_track(TrackKind::Aux, ChannelFormat::Stereo, Some("Verb"));
    let a = s.track_mut(aux).unwrap();
    a.mixer.input = Route::Bus(bus);
    a.mixer.inserts[0] = Some(Insert::new("plate_reverb"));
    s.tracks[0].mixer.output = Route::Bus(bus);
    let (player, mut driver) = Player::driven(Arc::new(s));
    player.play(0, None, None);
    let before = heard(&mut driver, 100, 200);
    player.stop();
    let tail = heard(&mut driver, 100, 20);
    assert!(peak(&tail[1_000..]) > 0.1 * peak(&before), "the tail rings on");
    player.locate(0);
    let mut after = vec![*tail.last().unwrap()];
    after.extend(heard(&mut driver, 100, 50));
    assert!(step(&after) < 1.5 * step(&before), "{} against {}", step(&after), step(&before));
    assert_eq!(peak(&after[RATE / 20..]), 0.0);
    assert_eq!(player.position(), 0);
}
