//! The roll lights what is heard, late in a long piece: a piano roll part longer than the
//! arrangement plays through the loop wraps on the free clock, so each pass of the arrangement
//! hears another stretch of it (not a whole page of it); the roll must show and light that
//! stretch, and the playhead must be where the lights are. Synthetic material only.

use crate::app::roll::tests_support::app;
use crate::app::{Message, Tangents};
use crate::model::notes::NoteKey;
use crate::model::settings::{self, Part};
use soundcraft_engine::model::TrackId;
use soundcraft_playback::{Driver, Player};

const Q: i64 = soundcraft_time::TICKS_PER_QUARTER;
/// The notes: eighths, one after another, each at a pitch of its own among its neighbours.
const NOTE: i64 = Q / 2;

fn pitch_of(i: i64) -> u8 {
    40 + (i % 40) as u8
}

/// A new piano roll track holding a part `bars` long of back-to-back eighths, over an
/// arrangement `arrangement` bars long; the roll edits it. The app plays through a driven
/// player at `device_rate`.
fn piece(arrangement: i64, bars: i64, device_rate: u32) -> (Tangents, TrackId, Driver) {
    let mut a = app();
    a.studio.action("bars", |s, k| s.set_bars(k, arrangement)).unwrap();
    let _ = a.update(Message::AddRollTrack);
    let inst = *a.studio.roll_tracks().last().unwrap();
    let (t, bar) = (inst.track, a.studio.ticks_per_bar());
    let part = Part::whole(bars * bar);
    let key = a.studio.gesture("part");
    a.studio.hold_part(&key, t, Some(part)).unwrap();
    let notes: Vec<(NoteKey, u8)> = (0..bars * bar / NOTE).map(|i| (NoteKey { pitch: pitch_of(i), start: i * NOTE, length: NOTE }, 100)).collect();
    a.studio.add_hand_notes(&key, inst.clip, &notes).unwrap();
    let mut all = a.projects.meta.tracks.clone();
    let mut s = settings::of(&all, t.0);
    s.part = Some(part);
    settings::put(&mut all, t.0, s);
    a.projects.set_tracks(all);
    let mark = a.new_mark();
    a.mark_settings(&key, mark).unwrap();
    a.studio.end_gesture();
    a.sync();
    a.edit_roll(t);
    let (player, driver) = Player::driven_at(a.studio.engine.session_arc(), device_rate);
    player.hand_over(&a.player.handed_over());
    crate::app::scoped::Scoped::set_main(&mut a.player, player);
    (a, t, driver)
}

/// What the roll lights now (pitches), and what sounds at free-clock position `free` (the
/// part's note there, as the player plays the part: `soundcraft_mix`'s `schedule_part`), if not
/// within a few ticks of a note's edge.
fn lit_and_sounding(a: &Tangents, free: i64, part_len: i64) -> (Vec<u8>, Option<u8>) {
    let len = a.studio.samples_at(part_len);
    let p = a.studio.ticks_at(free.rem_euclid(len));
    let edge = p.rem_euclid(NOTE);
    let sounding = (edge > 8 && edge < NOTE - 8).then(|| pitch_of(p / NOTE));
    let mut lit: Vec<u8> = a.lit_notes().into_iter().map(|(n, _)| n.pitch).collect();
    lit.sort_unstable();
    lit.dedup();
    (lit, sounding)
}

/// Plays `passes` passes of the arrangement; after each device callback (the app's tick), the
/// roll's lights against what sounds. Returns the wrong moments (pass, arrangement tick, lit,
/// sounding) and how many were compared.
fn play(a: &mut Tangents, driver: &mut Driver, passes: i64, part_len: i64) -> (Vec<(i64, i64, Vec<u8>, u8)>, usize) {
    let _ = a.update(Message::TogglePlay);
    let end = a.studio.loop_range().1;
    let (mut wrong, mut compared) = (Vec::new(), 0);
    while a.player.free_position() < passes * end {
        let _ = driver.render(1024);
        a.follow_parts();
        let free = a.player.free_position();
        let (lit, sounding) = lit_and_sounding(a, free, part_len);
        let Some(s) = sounding else { continue };
        compared += 1;
        if lit != [s] {
            wrong.push((free / end, a.studio.ticks_at(a.player.position()), lit, s));
        }
        // One playhead: the roll's, the scroll's and the lights' are the one heard.
        let ear = a.ear().map(|e| e.ticks as i64);
        assert!(ear.is_some_and(|e| (e - a.head_ticks()).abs() <= 1), "the playhead {} is not the lights' {ear:?}", a.head_ticks());
    }
    (wrong, compared)
}

#[test]
fn a_part_longer_than_the_arrangement_lights_what_sounds_in_every_pass() {
    // Seven bars over five: the second pass hears bars 6, 7, then 1 to 3 of the part; the third
    // bars 4 to 7, then 1; the fourth bars 2 to 6.
    for rate in [44_100, 48_000] {
        let (mut a, _, mut driver) = piece(5, 7, rate);
        let bar = a.studio.ticks_per_bar();
        let (wrong, compared) = play(&mut a, &mut driver, 4, 7 * bar);
        assert!(compared > 1000, "{compared}");
        let by_pass: Vec<usize> = (0..4).map(|p| wrong.iter().filter(|w| w.0 == p).count()).collect();
        assert!(wrong.is_empty(), "{rate} Hz: {} of {compared} wrong, by pass {by_pass:?}; first {:?}", wrong.len(), wrong.first());
    }
}

#[test]
fn the_lights_follow_the_heard_playhead_not_the_rendered_one() {
    // The output still has 60 ms on its way out: the playhead, the page and the lights are
    // where the sound is, also across the loop's wrap and the part's page turns.
    let (mut a, _, mut driver) = piece(5, 7, 44_100);
    let bar = a.studio.ticks_per_bar();
    let _ = a.update(Message::TogglePlay);
    let end = a.studio.loop_range().1;
    // 60 ms at the session's rate.
    let behind = i64::from(a.studio.engine.session().sample_rate.hz()) * 60 / 1000;
    let (mut wrong, mut compared) = (0, 0);
    while a.player.free_position() < 3 * end {
        let _ = driver.render(1024);
        let heard = (a.player.free_position() - behind).max(0);
        a.rec.fake_clock = Some((heard, 0));
        a.follow_parts();
        let (lit, sounding) = lit_and_sounding(&a, heard, 7 * bar);
        let at = a.studio.ticks_at(heard.rem_euclid(end));
        assert!((a.head_ticks() - at).abs() <= 1, "the playhead {} is the heard {at}", a.head_ticks());
        if let Some(s) = sounding {
            compared += 1;
            wrong += usize::from(lit != [s]);
        }
    }
    a.rec.fake_clock = None;
    assert!(compared > 500 && wrong == 0, "{wrong} of {compared} wrong");
}

/// A session at 48 kHz playing a click every quarter second, round a one-second loop.
fn clicks() -> std::sync::Arc<soundcraft_engine::model::Session> {
    use soundcraft_engine::model::{ChannelFormat, Clip, Session, SourceAudio, SourceId, TrackKind};
    let mut s = Session::default();
    s.edit.click = false;
    let t = s.add_track(TrackKind::Audio, ChannelFormat::Mono, None);
    let mut x = vec![0.0f32; 48_000];
    for c in (1_000..48_000).step_by(12_000) {
        x[c] = 1.0;
    }
    s.pool.insert(SourceId(5), std::sync::Arc::new(SourceAudio::new(craft_audio::AudioBuffer { sample_rate: 48_000, channels: vec![x] })));
    let id = s.new_clip_id();
    s.track_mut(t).unwrap().playlist_mut().unwrap().clips.push(Clip::audio(id, "clicks", SourceId(5), 0, 0, 48_000));
    std::sync::Arc::new(s)
}

/// The peaks over `floor` in `x` (indices).
fn peaks(x: &[f32], floor: f32) -> Vec<usize> {
    (1..x.len().saturating_sub(1)).filter(|&i| x[i] > floor && x[i] >= x[i - 1] && x[i] > x[i + 1]).collect()
}

#[test]
fn a_take_recorded_through_a_device_at_another_rate_lands_on_the_clicks_it_heard() {
    use soundcraft_playback::record::{Recorder, TakeFiles};
    let dir = crate::tempdir::TempDir::new("tangents-heard-take");
    std::fs::create_dir_all(&dir).unwrap();
    for device in [44_100u32, 48_000, 96_000] {
        let session = 48_000u32;
        let (player, mut driver) = Player::driven_at(clicks(), device);
        player.play(0, None, Some(soundcraft_time::Range::new(0, 48_000)));
        // The input hears the output as it plays (a cable from out to in: no latency either
        // way), at the device's rate.
        let mut rec = Recorder::detached(device, 1);
        let raw = dir.join(format!("raw-{device}.wav"));
        let files = TakeFiles { samples: soundcraft_engine::io::take_file_samples(device, session), part: soundcraft_engine::io::take_part };
        let ns_of = |frame: u64| (frame as f64 * 1e9 / f64::from(device)).round() as u64;
        let (mut done, mut k, mut armed) = (0u64, 0usize, false);
        // Armed half a second in, recording five seconds.
        while done < u64::from(device) * 11 / 2 {
            let n = [1024, 333, 1500][k % 3];
            k += 1;
            let out = driver.render_at(n, ns_of(done));
            if done >= u64::from(device) / 2 {
                if !std::mem::replace(&mut armed, true) {
                    rec.arm(vec![(TrackId(1), vec![0], raw.clone())], files).unwrap();
                }
                let mono: Vec<f32> = out.chunks(2).map(|f| f[0]).collect();
                rec.feed(&mono, ns_of(done));
                std::thread::sleep(std::time::Duration::from_millis(2));
            }
            done += n as u64;
        }
        let started = rec.take_started().unwrap();
        let (taken, problem) = rec.finish();
        assert!(problem.is_none(), "{problem:?}");
        let mut take: Vec<f32> = Vec::new();
        for (_, f) in &taken {
            let (ch, rate) = crate::recording::read_wav(f).unwrap();
            assert_eq!(rate, device, "kept at the input's rate");
            take.extend(&ch[0]);
        }
        // Placed as the app places a take (`finish_capture`): its first sample on the free clock,
        // then two seconds from second 2 kept (`kept_span`).
        let first = soundcraft_playback::clock::position_at(player.heard().unwrap(), started, session);
        let (start, len) = (2 * 48_000, 2 * 48_000);
        let kept = crate::recording::kept_span(&[take], (device, session), (first, start), len, 1.0);
        let ratio = f64::from(device) / f64::from(session);
        assert_eq!(kept[0].len(), (len as f64 * ratio).round() as usize, "{device} Hz: two seconds, not stretched");
        // Every click lands where it sounded on the timeline (within a millisecond).
        let at: Vec<f64> = peaks(&kept[0], 0.25).into_iter().map(|i| start as f64 + i as f64 / ratio).collect();
        assert_eq!(at.len(), 8, "{device} Hz: {at:?}");
        for (k, x) in at.iter().enumerate() {
            let click = (start + 1_000 + 12_000 * k as i64) as f64;
            assert!((x - click).abs() <= 48.0, "{device} Hz: click {k} at {x}, played at {click}");
        }
    }
}
