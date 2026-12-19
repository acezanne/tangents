//! The room's one timeline in the app: the metronome kept on the roll (pause, play, scrub, the
//! loop), the bars found in free playing drawn, corrected and kept, the roll's note colours.

use super::RoomMsg;
use super::roll::RollInput;
use crate::app::scoped::Scoped;
use crate::app::{Message, Projects, Tangents};
use std::time::{Duration, Instant};

const RATE: f64 = 48_000.0;

fn entered() -> Tangents {
    crate::piano_samples::ensure(true);
    let (studio, projects, _) = Projects::boot(None);
    let mut a = Tangents::with(studio, projects);
    a.dialogs = false;
    let _ = a.update(Message::Room(RoomMsg::Enter));
    a.finish_slide();
    a
}

/// The made-up output clock at the room's time 0 (ns), and at its time `t`.
const BASE: u64 = 1_000_000_000_000;

fn ns(t: f64) -> u64 {
    BASE + (t * 1e9).round() as u64
}

/// The room's clock (and the output's) put at `t` by hand.
fn at(a: &mut Tangents, t: f32) {
    a.room.out_base = Some(BASE);
    a.room.time = t;
    a.room.out_now = Some(ns(f64::from(t)));
}

/// The metronome on at the room's time `t` (bar 1 there), the clock set by hand.
fn metronome_at(a: &mut Tangents, t: f32) {
    at(a, t);
    let _ = a.update(Message::Room(RoomMsg::Metronome(true)));
    assert_eq!(a.room.clock_t0, f64::from(t));
}

fn room_blocks(a: &mut Tangents, secs: f64) -> Vec<f32> {
    let d = a.room.sound.as_mut().and_then(|s| s.driver.as_mut()).expect("tests drive the room's player");
    let blocks = (secs * RATE / 512.0).ceil() as usize;
    (0..blocks).map(|_| d.render(512).iter().fold(0.0f32, |m, x| m.max(x.abs()))).collect()
}

#[test]
fn pause_stops_the_click_and_play_goes_on_from_the_playhead_in_phase() {
    let mut a = entered();
    metronome_at(&mut a, 1.0);
    let b = a.room.click.expect("the live timeline runs: the click with it");
    assert_eq!((b.origin_ns, b.period_ns, b.bar, b.phase), (ns(1.0), 500_000_000, 4, 0), "bar 1 where it was switched on");
    assert!(!Scoped::alt(&a.player).unwrap().is_playing(), "the room's transport never runs for it");
    // Later, the same beats: nothing is given again.
    at(&mut a, 2.2);
    a.room_click_sync();
    assert_eq!(a.room.click, Some(b));
    // Paused at an arbitrary place.
    let place = 3.37f32;
    at(&mut a, place);
    a.room_click_sync();
    let _ = a.update(Message::Room(RoomMsg::RollPlay));
    assert_eq!(a.room.view, Some(f64::from(place)), "held where it is");
    assert!(a.room.click.is_none(), "pause stops the click");
    let swing = a.room_swing();
    at(&mut a, 9.0);
    assert_eq!(a.room_swing(), swing, "the pendulum rests where the playhead is");
    let _ = a.update(Message::Room(RoomMsg::RollPlay));
    let b = a.room.click.expect("play: the click again");
    // The count carries on from where it stopped: 4.74 beats in, the next line 0.13 s on.
    let beats = a.room.music().beats_at(a.room.head());
    assert!((beats - (f64::from(place) - 1.0) / 0.5).abs() < 1e-4, "{beats}");
    let next = (beats.ceil() - beats) * 0.5;
    assert!(b.origin_ns.abs_diff(ns(9.0 + next)) < 1_000 && b.phase == 1, "its beat lines are the clock's: {b:?}");
    assert_eq!(a.room.regions.all().len(), 1, "nothing played: one region, moved with the count");
}

#[test]
fn scrubbing_clicks_at_beat_lines_either_way_damped_the_bars_accented() {
    let mut a = entered();
    metronome_at(&mut a, 0.0);
    for k in 0..16 {
        a.room.roll.strike(60, 90, f64::from(k) * 0.5 + 0.1);
        a.room.roll.off(60, f64::from(k) * 0.5 + 0.3);
    }
    at(&mut a, 8.2);
    let _ = a.update(Message::Room(RoomMsg::RollPlay));
    a.room.view = Some(1.8);
    let _ = room_blocks(&mut a, 0.2);
    let t = Instant::now();
    let zoom = f64::from(a.room.zoom);
    a.room_roll(RollInput::Grab(500.0), t);
    let p = Scoped::alt(&a.player).unwrap();
    let before = (p.clicks(), p.resets());
    // Forward over bar 2's line (2.0 s).
    a.room_roll(RollInput::Move((500.0 - 0.3 * zoom) as f32), t + Duration::from_millis(100));
    assert_eq!(a.room.click_shots, 1);
    let bar = room_blocks(&mut a, 0.06).into_iter().fold(0.0f32, f32::max);
    // On over 2.5 (a beat), then back over it.
    a.room_roll(RollInput::Move((500.0 - 0.8 * zoom) as f32), t + Duration::from_millis(200));
    let beat = room_blocks(&mut a, 0.06).into_iter().fold(0.0f32, f32::max);
    assert_eq!(a.room.click_shots, 2);
    a.room_roll(RollInput::Move((500.0 - 0.6 * zoom) as f32), t + Duration::from_millis(300));
    assert_eq!(a.room.click_shots, 3, "back over 2.5: once more");
    let _ = room_blocks(&mut a, 0.06);
    let p = Scoped::alt(&a.player).unwrap();
    assert_eq!((p.clicks() - before.0, p.resets() - before.1), (3, 0), "three clicks struck, nothing silenced");
    assert!(beat > 0.0 && bar > beat * 1.1, "the bar's line accented: {bar} against {beat}");
}

#[test]
fn after_a_scrub_what_was_playing_plays_on_and_what_was_paused_stays_paused() {
    let mut a = entered();
    for k in 0..16 {
        a.room.roll.strike(60, 90, f64::from(k) * 0.5);
        a.room.roll.off(60, f64::from(k) * 0.5 + 0.2);
    }
    a.room.time = 9.0;
    a.room_replay(1.0);
    let t = Instant::now();
    // Grabbed while playing, let go still (no glide): it plays on.
    a.room_roll(RollInput::Grab(400.0), t);
    assert!(a.room.replay.as_ref().unwrap().paused(), "held: paused");
    a.room_roll(RollInput::Move(380.0), t + Duration::from_millis(50));
    a.room_roll(RollInput::Let(380.0), t + Duration::from_millis(400));
    assert!(!a.room.replay.as_ref().unwrap().paused(), "let go: playing on");
    // Flicked forward while playing: the glide eases into playback (at the playing speed).
    a.room_roll(RollInput::Grab(400.0), t);
    for k in 1..=6 {
        a.room_roll(RollInput::Move(400.0 - 20.0 * k as f32), t + Duration::from_millis(8 * k));
    }
    a.room_roll(RollInput::Let(280.0), t + Duration::from_millis(48));
    assert!(a.room.glide.moving() && a.room.replay.as_ref().unwrap().paused(), "gliding");
    let mut now = t + Duration::from_millis(48);
    for _ in 0..2000 {
        if !a.room.glide.moving() {
            break;
        }
        now += Duration::from_millis(16);
        a.room_glide(now);
    }
    assert!(!a.room.glide.moving() && !a.room.replay.as_ref().unwrap().paused(), "slowed to the playing speed: it plays");
    // Paused before: stays paused.
    a.room.replay.as_ref().unwrap().set_paused(true);
    a.room_roll(RollInput::Grab(400.0), now);
    a.room_roll(RollInput::Let(400.0), now + Duration::from_millis(300));
    assert!(a.room.replay.as_ref().unwrap().paused());
}

#[test]
fn the_click_goes_round_a_loop_of_whole_bars_on_the_beat_and_ends_with_any_other() {
    let mut a = entered();
    metronome_at(&mut a, 1.0);
    for k in 0..16 {
        a.room.roll.strike(60, 90, 1.0 + f64::from(k) * 0.5);
        a.room.roll.off(60, 1.2 + f64::from(k) * 0.5);
    }
    at(&mut a, 9.0);
    a.room_click_sync();
    // A bar of the grid (120 bpm in 4/4 from 1 s: 3 … 5 s) looped: the beats run on round it.
    a.room.band = Some((3.0, 5.0));
    a.room_replay(3.0);
    a.room_click_sync();
    let b = a.room.click.expect("the capture plays again: the click on its beats");
    assert!(b.until_ns.is_none() && b.period_ns == 500_000_000, "{b:?}");
    // A span that is no whole bar: the beats end at its end (and are given again from its start).
    a.room.band = Some((3.0, 4.25));
    a.room_apply_loop();
    let b = a.room.click.expect("still clicking");
    assert!(b.until_ns.is_some(), "{b:?}");
    assert_eq!(Scoped::alt(&a.player).unwrap().resets(), 0, "nothing of the piano silenced by any of it");
}

/// A steady 4/4 played by hand into the roll (100 bpm from 1 s).
fn played(a: &mut Tangents) -> Vec<f64> {
    let s = super::beats::tests::render(8, 4, |_| 100.0, super::beats::tests::four_four, 0.0, 1);
    for &(p, on, off, v) in &s.notes {
        a.room.roll.bars.push(super::roll::Bar { pitch: p, start: on, end: Some(off), vel: v });
    }
    a.room.roll.bars.sort_by(|x, y| x.start.total_cmp(&y.start));
    s.bars
}

#[test]
fn bars_are_found_a_second_after_the_last_note_drawn_corrected_and_kept_with_the_capture() {
    let dir = crate::tempdir::TempDir::new("found-bars");
    let mut a = entered();
    let bars = played(&mut a);
    let last = a.room.roll.bars.iter().map(|b| b.start).fold(0.0, f64::max);
    a.room.time = (last + 0.5) as f32;
    a.room_found_tick();
    assert!(a.room.found.map.is_none(), "not while still playing");
    a.room.time = (last + 1.2) as f32;
    a.room_found_tick();
    a.room_found_tick();
    let m = a.room.found_map().expect("found").clone();
    assert!(m.bar_times().iter().zip(&bars).all(|(x, y)| (x - y).abs() < 0.07), "{:?} {bars:?}", m.bar_times());
    // The roll's lines where they were found; numbered; nothing past the last note.
    a.room.view = Some(bars[3]);
    let g = a.room_grid(960.0);
    assert!(g.iter().any(|l| l.bar && (l.t - bars[3]).abs() < 0.07 && l.number == 4));
    assert!(g.iter().all(|l| l.t <= last + 0.06));
    assert!(a.room.has_bars() && a.room_strip_on());
    assert!(a.room_found_words().starts_with("≈ 100 bpm · 4/4"), "{}", a.room_found_words());
    // Nothing more: no new reading.
    a.room_found_tick();
    assert!(a.room.found.map.is_some());
    // A loop on found bars.
    a.room.bar_of(bars[2] + 0.1);
    assert_eq!(a.room.bar_of(bars[2] + 0.1), (m.bar_times()[2], m.bar_times()[3]));
    // ÷2 halves the tempo; kept with a capture (appended), read back on loading it.
    let path = dir.join("2026-12-18_10-00-00.jsonl");
    std::fs::write(&path, "{\"k\":\"start\",\"at\":\"x\",\"bpm\":120.0,\"meter\":[4,4],\"instrument\":null}\n").unwrap();
    let lines: Vec<String> = a
        .room
        .roll
        .bars
        .iter()
        .flat_map(|b| {
            [
                format!("{{\"k\":\"on\",\"t\":{},\"p\":{},\"v\":{},\"src\":\"hand\"}}", b.start, b.pitch, b.vel),
                format!("{{\"k\":\"off\",\"t\":{},\"p\":{},\"src\":\"hand\"}}", b.end.unwrap(), b.pitch),
            ]
        })
        .collect();
    std::fs::write(&path, format!("{}{}\n", std::fs::read_to_string(&path).unwrap(), lines.join("\n"))).unwrap();
    let _ = a.update(Message::Room(RoomMsg::CaptureLoad(path.clone())));
    a.room_found_tick();
    a.room_found_tick();
    let _ = a.update(Message::Room(RoomMsg::Found(super::found::FoundMsg::Half)));
    a.room_found_tick();
    a.room_found_tick();
    assert!(
        a.room.found_map().is_some_and(|m| (m.bpm(None) - 50.0).abs() < 2.0),
        "÷2: {:?} {:?} {:?}",
        a.room.found.map.as_ref().map(|m| (m.bpm(None), m.confidence)),
        a.room.found.fix,
        a.room.loaded
    );
    let kept = super::capture::read(&super::capture::lines(&std::fs::read_to_string(&path).unwrap()));
    assert_eq!(kept.fix.level, -1, "appended to the capture");
    let _ = a.update(Message::Room(RoomMsg::CaptureLoad(path.clone())));
    assert_eq!(a.room.found.fix.level, 0, "this visit's own again");
    let _ = a.update(Message::Room(RoomMsg::CaptureLoad(path)));
    assert_eq!(a.room.found.fix.level, -1, "loaded again: its corrections");
    // What was played off the grid keeps its found lines whatever the metronome's switch says
    // (only its sound is switched while a capture shows); the found bars' own switch hides them.
    a.room_found_tick();
    a.room_found_tick();
    let _ = a.update(Message::Room(RoomMsg::Metronome(true)));
    assert!(a.room.found_map().is_some() && a.room.click.is_none(), "off the grid: found lines, no click");
    let _ = a.update(Message::Room(RoomMsg::Metronome(true)));
    let _ = a.update(Message::Room(RoomMsg::Found(super::found::FoundMsg::Switch(true))));
    assert!(a.room.found_map().is_none() && a.room.prefs().found_bars_off);
}

#[test]
fn a_bar_line_dragged_in_the_strip_is_pinned_and_the_rest_fit_around_it() {
    use super::roll::Phase;
    let mut a = entered();
    let bars = played(&mut a);
    a.room.time = 40.0;
    a.room_found_tick();
    a.room_found_tick();
    let line = a.room.found_map().unwrap().bar_times()[3];
    let beat = 0.6;
    a.room_strip(Phase::Press, line + 0.02);
    assert!(a.room.found.drag.is_some(), "the line taken");
    a.room_strip(Phase::Drag, line + beat);
    a.room.view = Some(line);
    assert!(a.room_grid(960.0).iter().any(|l| l.bar && (l.t - (line + beat)).abs() < 1e-6), "drawn where dragged");
    a.room_strip(Phase::Let, line + beat);
    assert_eq!(a.room.found.fix.pins, vec![line + beat]);
    a.room_found_tick();
    a.room_found_tick();
    let m = a.room.found_map().unwrap();
    assert!(m.bar_times().iter().any(|b| (b - (line + beat)).abs() < 0.015), "a bar line on the pin");
    assert!(
        m.bar_times().iter().filter(|b| **b > line + beat + 0.1).all(|b| bars.iter().all(|x| (x - b).abs() > 0.2)),
        "the later ones moved with it"
    );
}

#[test]
fn the_rolls_notes_take_the_holographic_notes_colours_when_switched_on() {
    let mut a = entered();
    let mode = a.look.prefs.mode;
    assert!(a.room.roll_note_colours(mode).is_none(), "off at first: the accent");
    let _ = a.update(Message::Room(RoomMsg::RollColours(true)));
    assert!(a.room.prefs().roll_colours);
    let c = a.room.roll_note_colours(mode).unwrap();
    assert_eq!(c[64], a.room.note_rgb(64, mode), "fixed: the notes' colour");
    // The colour system reachable without the holographic pane.
    let _ = a.update(Message::Room(RoomMsg::NoteScale(Some(crate::model::note_colour::System::Fifths))));
    assert!(a.room.note_scale.is_some());
    let c = a.room.roll_note_colours(mode).unwrap();
    for p in [60u8, 61, 67, 70] {
        assert_eq!(c[usize::from(p)], a.room.note_rgb(p, mode));
    }
    assert_ne!(c[60], c[61]);
    let _ = a.update(Message::Room(RoomMsg::RollColours(true)));
    assert!(a.room.roll_note_colours(mode).is_none());
}
