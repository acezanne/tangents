//! tangents fork: playback started and stopped at an output time ([`Player::play_at`],
//! [`Player::stop_at`]) against the sound itself: a loop of clicks through a driven player's
//! callbacks, each buffer heard at a known time; the first click and the last are found in the
//! output, to the frame.

use super::*;
use soundcraft_model::{ChannelFormat, Clip, SourceAudio, SourceId, TrackKind};

const SESSION: i64 = 48_000;
/// A click at the loop's start and one every 12 000 frames.
const CLICKS: [i64; 4] = [0, 12_000, 24_000, 36_000];

fn clicks() -> Arc<Session> {
    let mut s = Session::default();
    s.edit.click = false;
    let t = s.add_track(TrackKind::Audio, ChannelFormat::Mono, None);
    let mut x = vec![0.0f32; SESSION as usize];
    for c in CLICKS {
        x[c as usize] = 1.0;
    }
    s.pool.insert(SourceId(5), Arc::new(SourceAudio::new(craft_audio::AudioBuffer { sample_rate: 48_000, channels: vec![x] })));
    let id = s.new_clip_id();
    s.track_mut(t).unwrap().playlist_mut().unwrap().clips.push(Clip::audio(id, "clicks", SourceId(5), 0, 0, SESSION));
    Arc::new(s)
}

/// The time of device frame `f` (no output latency).
fn ns_of(f: i64) -> u64 {
    (f as f64 * 1e9 / SESSION as f64).round() as u64
}

/// `frames` of output in callbacks of `call` frames from frame 0, `act` done before the callback
/// at each frame given: the frames where the clicks are.
fn run(call: usize, frames: i64, act: &mut dyn FnMut(i64, &Player), player: &Player, driver: &mut Driver) -> Vec<i64> {
    let mut at = 0i64;
    let mut out = Vec::new();
    while at < frames {
        act(at, player);
        let buf = driver.render_at(call, ns_of(at));
        for (i, f) in buf.chunks(2).enumerate() {
            if f[0] > 0.25 && at + (i as i64) < frames {
                out.push(at + i as i64);
            }
        }
        at += call as i64;
    }
    out
}

#[test]
fn a_play_at_an_output_time_is_heard_from_it_to_the_frame() {
    for call in [512usize, 480, 128] {
        let (player, mut driver) = Player::driven(clicks());
        // Asked for 1000 frames before: from frame 30 000 on, the loop's first click first.
        let start = 30_000i64;
        let heard = run(
            call,
            90_000,
            &mut |at, p| {
                if at <= start - 1_000 && at + call as i64 > start - 1_000 {
                    p.play_at(0, None, Some(Range::new(0, SESSION)), ns_of(start));
                }
            },
            &player,
            &mut driver,
        );
        let want: Vec<i64> = (0..2).flat_map(|k| CLICKS.map(|c| start + k * SESSION + c)).filter(|f| *f < 90_000).collect();
        assert_eq!(heard, want, "callbacks of {call}: every click on its frame");
    }
}

#[test]
fn a_play_asked_for_too_late_starts_on_its_beat() {
    let (player, mut driver) = Player::driven(clicks());
    // The start was 5 000 frames ago: it plays on from where it would be.
    let heard = run(512, 45_000, &mut |at, p| if at == 10_240 { p.play_at(0, None, Some(Range::new(0, SESSION)), ns_of(5_240)) }, &player, &mut driver);
    assert_eq!(heard, vec![5_240 + 12_000, 5_240 + 24_000, 5_240 + 36_000]);
}

#[test]
fn a_stop_at_an_output_time_ends_playback_on_that_frame() {
    let (player, mut driver) = Player::driven(clicks());
    player.play(0, None, Some(Range::new(0, SESSION)));
    // Stopped 1 frame after the loop's second pass begins: its first click, nothing after.
    let stop = SESSION + 1;
    let heard = run(512, 3 * SESSION, &mut |at, p| if at == 40_960 { p.stop_at(ns_of(stop)) }, &player, &mut driver);
    assert_eq!(heard, vec![0, 12_000, 24_000, 36_000, SESSION]);
    assert!(!player.is_playing());
    // A play at an output time, then a stop before it: nothing is heard.
    let (player, mut driver) = Player::driven(clicks());
    let heard = run(
        512,
        SESSION,
        &mut |at, p| {
            if at == 0 {
                p.play_at(0, None, None, ns_of(20_000));
            } else if at == 1_024 {
                p.stop();
            }
        },
        &player,
        &mut driver,
    );
    assert!(heard.is_empty(), "{heard:?}");
}

#[test]
fn the_heard_playhead_waits_with_a_play_at_an_output_time() {
    let (player, mut driver) = Player::driven(clicks());
    player.play_at(0, None, None, ns_of(10_000));
    let _ = driver.render_at(512, ns_of(0));
    let _ = driver.render_at(512, ns_of(512));
    let pair = player.heard().expect("heard");
    assert_eq!(clock::position_at(pair, ns_of(10_000), SESSION as u32), 0, "frame 10 000 is heard as the start");
}
