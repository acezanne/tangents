//! The hand-over (see `handover`): the loop's ends on the output clock, a playing file ending at
//! a loop end, and the project taking over on the loop's end through driven players on one
//! deterministic clock: in time with the loop played on, nothing twice, its beat kept; called
//! off; the fall-back; the room's tails.

use super::handover::{LoopClock, same_output};
use super::midi_play::{Event, FilePlay, Schedule};
use super::roll::Bar;
use super::{RoomMsg, Tangents, sound};
use crate::app::scoped::Scoped;
use crate::app::{Message, Projects};
use soundcraft_playback::{Driver, Player};
use std::time::{Duration, Instant};

const RATE: f64 = 48_000.0;

fn ns_of(frame: i64) -> u64 {
    (frame as f64 * 1e9 / RATE).round() as u64
}

fn app() -> (Tangents, Driver) {
    crate::piano_samples::ensure(true);
    let (mut a, d) = crate::app::devices::driven(|| {
        let (studio, projects, _) = Projects::boot(None);
        Tangents::with(studio, projects)
    });
    a.dialogs = false;
    let _ = a.update(Message::Room(RoomMsg::Enter));
    a.finish_slide();
    (a, d)
}

/// The metronome at 120 in 4/4 from 0; bar 2 (2 … 4 s) chosen, a note on its first and third
/// beats (a quarter long).
fn looped(a: &mut Tangents) -> (f64, f64) {
    let r = &mut a.room;
    (r.metronome, r.code.bpm, r.meter, r.clock_t0) = (true, 120.0, (4, 4), 0.0);
    r.roll.bars = vec![Bar { pitch: 60, start: 2.0, end: Some(2.25), vel: 110 }, Bar { pitch: 67, start: 3.0, end: Some(3.25), vel: 110 }];
    r.time = 5.0;
    (r.band, r.band_file) = (Some((2.0, 4.0)), false);
    (2.0, 4.0)
}

/// Onsets (frames) in `x` (left channel, starting at frame `from`): a 64-frame window's peak
/// four times the three before it, at the first frame there a tenth of that peak; one a note
/// within 50 ms.
fn onsets(x: &[f32], from: i64) -> Vec<i64> {
    let w: Vec<f32> = x.chunks(64).map(|c| c.iter().fold(0.0f32, |m, v| m.max(v.abs()))).collect();
    let mut out = Vec::new();
    for k in 3..w.len() {
        let before = w[k - 3].max(w[k - 2]).max(w[k - 1]);
        if w[k] > 0.005 && w[k] > 4.0 * before {
            let i = x[k * 64..].iter().position(|v| v.abs() > 0.1 * w[k]).unwrap_or(0);
            let at = from + (k * 64 + i) as i64;
            // (One note's attack can rise twice: one onset.)
            if out.last().is_none_or(|&l| at - l > 2_400) {
                out.push(at);
            }
        }
    }
    out
}

/// The main output from frame `from` to `to` in callbacks of 512, each heard at its frame's time.
fn render(d: &mut Driver, from: i64, to: i64) -> Vec<f32> {
    let mut out = Vec::new();
    let mut at = from;
    while at < to {
        out.extend(d.render_at(512, ns_of(at)).chunks(2).map(|f| f[0]));
        at += 512;
    }
    out
}

#[test]
fn the_loops_ends_are_known_on_the_output_clock() {
    let c = LoopClock { ns: 1_000_000_000, played: 1.5, span: (1.0, 3.0), speed: 1.0, wraps: 4 };
    assert_eq!(c.end_ns(5), 2_500_000_000, "the next end, 1.5 s on");
    assert_eq!(c.end_ns(6), 4_500_000_000, "a round later");
    assert_eq!(c.next_end(1_000_000_000, 100_000_000), (5, 2_500_000_000));
    assert_eq!(c.next_end(2_000_000_000, 600_000_000), (6, 4_500_000_000), "too near: the one after");
    let fast = LoopClock { speed: 2.0, ..c };
    assert_eq!(fast.end_ns(5), 1_750_000_000, "a file played faster");
    // One output, one rate.
    let s = std::sync::Arc::new(soundcraft_engine::model::Session::default());
    let (p48, _d) = Player::driven_at(std::sync::Arc::clone(&s), 48_000);
    let (p44, _e) = Player::driven_at(std::sync::Arc::clone(&s), 44_100);
    let (q48, _f) = Player::driven_at(s, 48_000);
    assert!(same_output(&p48, &q48).is_ok());
    assert!(same_output(&p48, &p44).is_err());
}

#[test]
fn a_playing_file_ends_at_the_loop_end_it_is_told() {
    let (a, _d) = app();
    let out = a.room_out(sound::FROM_FILE).expect("the room's way in");
    let s = Schedule { events: vec![Event { at: 0.0, kind: 0x90, d1: 60, d2: 90 }, Event { at: 0.05, kind: 0x80, d1: 60, d2: 0 }, Event { at: 0.06, kind: 0x90, d1: 64, d2: 90 }], beats: Vec::new(), source: None };
    let p = FilePlay::start(s, out);
    p.set_speed(8.0);
    p.set_loop(Some((0.0, 0.1)));
    p.end_at_wrap(Some(3));
    let until = Instant::now() + Duration::from_secs(10);
    while !p.done() && Instant::now() < until {
        std::thread::sleep(Duration::from_millis(2));
    }
    assert!(p.done() && p.wraps() == 3, "it stopped at its third end");
    let taps = a.room.link.drain();
    let ons = taps.iter().filter(|t| t.kind == 0x90).count();
    assert_eq!(ons, 6, "three rounds, nothing of a fourth");
    assert!(taps.iter().rev().take(2).any(|t| t.kind == 0x80 && t.d1 == 64), "its notes let go at the end");
    p.stop();
}

/// Made and armed: the project built (one step), its player waiting for the loop's end after
/// `now` (another). The loop is half a second into its bars at `now`.
fn armed(a: &mut Tangents, now: u64) -> u64 {
    let _ = a.update(Message::Room(RoomMsg::Make));
    assert!(a.room.making.is_some(), "making");
    assert!(a.room.replay.is_some(), "the bars loop on (they were not playing)");
    let clock = LoopClock { ns: now, played: 2.5, span: (2.0, 4.0), speed: 1.0, wraps: 0 };
    a.room_making_step(now, Some(clock));
    assert!(a.room.making.as_ref().is_some_and(|m| m.built.is_some() && m.at.is_none()), "built first");
    a.room_making_step(now, Some(clock));
    a.room.making.as_ref().and_then(|m| m.at).expect("armed")
}

#[test]
fn the_project_takes_over_on_the_loops_end_in_time_with_nothing_twice() {
    let (mut a, mut main) = app();
    let before = a.projects.meta.id.clone();
    looped(&mut a);
    let now = 50_000_000;
    let at = armed(&mut a, now);
    // The loop's end 1.5 s on, heard a buffer later (the room's MIDI is heard a buffer after it
    // is sent).
    assert_eq!(at, now + 1_500_000_000 + (512.0 / RATE * 1e9).round() as u64);
    assert!(a.room.click_until.is_some_and(|u| u < at && at - u < 10_000_000), "the room's click ends just before it");
    assert_eq!(a.projects.meta.id, before, "nothing opened yet");
    let switch = (at as f64 * RATE / 1e9).round() as i64;
    // Up to just past the switch, then the editor takes the project; on for two more rounds.
    let first = render(&mut main, 0, switch + 4_096);
    a.room_making_step(at + 1, None);
    assert!(a.room.making.is_none() && a.projects.meta.id != before, "opened");
    assert!(a.projects.meta.name.starts_with("piano room "));
    assert!(a.player.is_playing(), "still playing");
    assert!(!a.room.open && a.gallery.welcome.is_none(), "the editor shows it");
    let rest = render(&mut main, switch + 4_096, switch + 4 * 48_000);
    let mut x = first;
    x.extend(rest);
    let heard: Vec<i64> = onsets(&x, 0).iter().map(|f| f - switch).collect();
    assert!(heard.iter().all(|&f| f >= -64), "nothing before the switch: {heard:?}");
    // The same project played plainly from its first bar on the same player: what the loop
    // played on sounds like, its notes where they fall.
    a.player.stop();
    a.player.silence();
    let quiet = switch + 6 * 48_000;
    let _ = render(&mut main, switch + 4 * 48_000, quiet);
    let (from, to) = a.studio.loop_range();
    a.player.play(from, None, Some(soundcraft_time::Range::new(from, to)));
    let want: Vec<i64> = onsets(&render(&mut main, quiet, quiet + 4 * 48_000), quiet).iter().map(|f| f - quiet).collect();
    assert!(want.len() >= 4, "the plain play's notes: {want:?}");
    assert_eq!(heard.len(), want.len(), "every note once: {heard:?} against {want:?}");
    let worst = heard.iter().zip(&want).map(|(h, w)| (h - w).abs()).max().unwrap_or(0);
    eprintln!("hand-over: the project's notes against the loop played on: worst {:.3} ms ({worst} frames)", worst as f64 / RATE * 1e3);
    assert!(worst <= 48, "within a millisecond of the loop's beat ({worst} frames)");
}

#[test]
fn esc_calls_the_making_off_and_the_room_loops_on() {
    let (mut a, mut main) = app();
    let before = a.projects.meta.id.clone();
    looped(&mut a);
    let at = armed(&mut a, 0);
    let esc = Message::Key(iced::keyboard::Event::KeyPressed {
        key: iced::keyboard::Key::Named(iced::keyboard::key::Named::Escape),
        modified_key: iced::keyboard::Key::Named(iced::keyboard::key::Named::Escape),
        physical_key: iced::keyboard::key::Physical::Code(iced::keyboard::key::Code::Escape),
        location: iced::keyboard::Location::Standard,
        modifiers: iced::keyboard::Modifiers::default(),
        text: None,
        repeat: false,
    });
    let _ = a.update(esc);
    assert!(a.room.making.is_none() && a.room.open, "called off, the room stays");
    assert!(a.room.replay.as_ref().is_some_and(|p| !p.paused() && !p.done()), "its loop plays on");
    assert_eq!(a.projects.meta.id, before, "no project");
    assert!(!a.player.is_playing());
    let x = render(&mut main, 0, (at as f64 * RATE / 1e9) as i64 + 96_000);
    assert!(onsets(&x, 0).is_empty(), "the project's player plays nothing");
    assert_eq!(a.room_make_words().0, "make project");
}

#[test]
fn without_the_loop_running_the_project_opens_at_its_first_bar() {
    let (mut a, _main) = app();
    looped(&mut a);
    let _ = a.update(Message::Room(RoomMsg::Make));
    a.room_making_step(0, None);
    a.room_stop_replay();
    a.room_making_step(0, None);
    assert!(a.room.making.as_ref().is_some_and(|m| m.fallback.is_some()), "the fall-back: {:?}", a.status);
    a.room_making_step(0, None);
    assert!(a.room.making.is_none() && a.projects.meta.name.starts_with("piano room "), "opened");
    assert!(a.player.is_playing() && a.player.position() < 4_800, "from its first bar");
    assert!(a.status.as_ref().is_some_and(|s| s.0.contains("first bar")), "{:?}", a.status);
}

#[test]
fn the_rooms_piano_rings_on_after_the_switch_and_then_goes() {
    let (mut a, _main) = app();
    looped(&mut a);
    let at = armed(&mut a, 0);
    let s = a.room.sound.as_mut().expect("the room's piano");
    s.down(48, 120);
    let _ = s.driver.as_mut().expect("driven").render(4_800);
    // At the switch: every note let go.
    let was = (a.gallery.welcome.is_some(), a.room.open);
    a.room_making_step(at, None);
    a.slide_follow(was.0, was.1);
    assert!(!a.room.open && a.room.sound.is_some(), "the room's piano is still there");
    let d = a.room.sound.as_mut().and_then(|s| s.driver.as_mut()).expect("driven");
    let _ = d.render(2_400);
    let tail = d.render(4_800).iter().fold(0.0f32, |m, v| m.max(v.abs()));
    assert!(tail > 1e-4, "it rings on ({tail})");
    let _ = a.update(Message::Tick(Instant::now() + Duration::from_secs(2)));
    assert!(a.room.sound.is_none() && Scoped::alt(&a.studio).is_none(), "freed when the slide is over");
}
