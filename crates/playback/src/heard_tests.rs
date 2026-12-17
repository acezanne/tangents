//! tangents fork: the heard playhead ([`Player::heard`], [`clock::position_at`]) against the
//! sound itself. A one-second loop of clicks plays for ten minutes through the player's own
//! callback path ([`Player::driven_at`]) at device rates other than the session's and at its
//! own, in regular and irregular callbacks; each click is found in the device's output, and
//! the position the UI would read at that moment must be the click's, within a millisecond.

use super::*;
use soundcraft_model::{ChannelFormat, Clip, SourceAudio, SourceId, TrackKind};

/// The session's rate, and the loop's length (one second).
const SESSION: i64 = 48_000;
/// Where the clicks are in the loop.
const CLICKS: [i64; 4] = [1_000, 13_000, 25_000, 37_000];

fn clicks() -> Arc<Session> {
    let mut s = Session::default();
    assert_eq!(i64::from(s.sample_rate.hz()), SESSION);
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

/// How far the heard playhead was from the clicks (in session frames): the worst, with the
/// pair noted as the player notes it, and with the free clock at the callback taken as heard
/// (as before); and how many clicks were heard.
#[derive(Debug)]
struct Run {
    worst: f64,
    worst_before: f64,
    heard: usize,
}

/// The click (its free-clock position) nearest `at`.
fn nearest_click(at: f64) -> i64 {
    let pass = (at / SESSION as f64).floor() as i64;
    (pass - 1..=pass + 1)
        .flat_map(|p| CLICKS.map(|c| p * SESSION + c))
        .min_by(|a, b| (*a as f64 - at).abs().total_cmp(&(*b as f64 - at).abs()))
        .unwrap_or(0)
}

/// `seconds` of the loop at `device_rate`, in callbacks of `calls` frames in turn.
fn run(device_rate: u32, calls: &[usize], seconds: u64) -> Run {
    let (player, mut driver) = Player::driven_at(clicks(), device_rate);
    player.play(0, None, Some(Range::new(0, SESSION)));
    let rate = f64::from(device_rate);
    let step = SESSION as f64 / rate;
    // A device frame's time on the caller's clock (no output latency).
    let ns_of = |frame: u64| (frame as f64 * 1e9 / rate).round() as u64;
    let total = seconds * u64::from(device_rate);
    let (mut done, mut k) = (0u64, 0usize);
    let mut run = Run { worst: 0.0, worst_before: 0.0, heard: 0 };
    // The last two output frames (value, frame) and the pairs they were heard by.
    let mut last: [(f32, u64); 2] = [(0.0, 0); 2];
    let mut pairs = [((0i64, 0u64), (0i64, 0u64)); 2];
    while done < total {
        let n = calls[k % calls.len()];
        k += 1;
        let before = (player.free_position(), ns_of(done));
        let out = driver.render_at(n, ns_of(done));
        let pair = player.heard();
        for (i, f) in out.chunks(2).enumerate() {
            let frame = done + i as u64;
            let x = f[0];
            // A click's peak: the frame before this one.
            let (p1, p2) = (last[1], last[0]);
            if p1.0 > 0.25 && p1.0 >= p2.0 && p1.0 > x {
                // The resampler reads two session frames behind (none at the session's rate).
                let lag = if device_rate == SESSION as u32 { 0.0 } else { 2.0 };
                let click = nearest_click(p1.1 as f64 * step - lag);
                let (now, old) = pairs[1];
                let off = |pair: (i64, u64)| (clock::position_at(pair, ns_of(p1.1), SESSION as u32) - click).abs() as f64;
                run.worst = run.worst.max(off(now));
                run.worst_before = run.worst_before.max(off(old));
                run.heard += 1;
            }
            last = [last[1], (x, frame)];
            pairs = [pairs[1], (pair.unwrap_or((0, 0)), before)];
        }
        done += n as u64;
    }
    run
}

#[test]
fn the_heard_playhead_is_the_sound_for_ten_minutes_at_any_device_rate_and_callback() {
    let ms = SESSION as f64 / 1000.0;
    for rate in [44_100, 48_000, 96_000] {
        for calls in [&[1024][..], &[1024, 333, 512, 1500, 64, 997, 4096, 17][..]] {
            let r = run(rate, calls, 600);
            eprintln!(
                "{rate} Hz, callbacks {calls:?}: {} clicks, heard playhead off by at most {:.3} ms (free clock as heard: {:.3} ms)",
                r.heard,
                r.worst / ms,
                r.worst_before / ms
            );
            assert!(r.heard >= 4 * 590, "{rate} {calls:?}: {r:?}");
            assert!(r.worst <= ms, "{rate} Hz {calls:?}: {:.3} ms off", r.worst / ms);
        }
    }
}

/// MIDI recorded while the device runs at another rate than the session: each event's place is
/// its age counted at the session's rate back from the callback's position, so the take keeps
/// the performance's timing (no stretch by the ratio of the rates). The position it is counted
/// from is the transport's at the callback, which runs ahead of what is out of the device by
/// what waits in the resampler (under one block) — not compensated, as the output latency
/// is not either.
#[test]
fn midi_recorded_through_a_device_at_another_rate_keeps_its_timing() {
    use soundcraft_model::{ChannelFormat, Insert};
    for device in [44_100u32, 96_000] {
        let mut s = Session::default();
        let t = s.add_track(TrackKind::Instrument, ChannelFormat::Stereo, None);
        let tr = s.track_mut(t).unwrap();
        tr.instrument = Some(Insert::new("subtractive_synth"));
        tr.mixer.record_arm = true;
        let (player, mut driver) = Player::driven_at(Arc::new(s), device);
        let feed = Arc::new(midi::MidiFeed::default());
        feed.set_connected(1);
        player.set_midi(Arc::clone(&feed));
        player.set_recording(true);
        player.play(0, None, None);
        let us_of = |frame: u64| (frame as f64 * 1e6 / f64::from(device)).round() as i64;
        // A note every 0.37 s for ten seconds, each between two callbacks.
        let played: Vec<i64> = (1..27).map(|k| k * 370_000).collect();
        let (mut done, mut next, mut k) = (0u64, 0usize, 0usize);
        while us_of(done) < 10_000_000 {
            let n = [1024, 333, 1500][k % 3];
            k += 1;
            feed.set_clock(us_of(done) + 1);
            let _ = driver.render(n);
            done += n as u64;
            while next < played.len() && played[next] < us_of(done) {
                feed.set_clock(played[next] + 1);
                feed.receive(0, &[0x90, 60, 100]);
                next += 1;
            }
        }
        let mut rec = Vec::new();
        feed.take_recorded(&mut rec);
        assert_eq!(rec.len(), played.len(), "{device} Hz");
        for (e, us) in rec.iter().zip(&played) {
            // Where it was played on the session's clock, and where it was written.
            let at = (*us as f64 * SESSION as f64 / 1e6).round() as i64;
            assert!((e.at - at).abs() <= BLOCK as i64 + 2, "{device} Hz: played at {at}, recorded at {}", e.at);
        }
        let span = rec.last().unwrap().at - rec[0].at;
        let want = (played.last().unwrap() - played[0]) * SESSION / 1_000_000;
        assert!((span - want).abs() <= BLOCK as i64 + 2, "{device} Hz: {span} frames from first to last, played {want}");
    }
}
