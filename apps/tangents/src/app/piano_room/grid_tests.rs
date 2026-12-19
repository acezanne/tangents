//! A session that mixes parts played freely with parts played to the metronome, in the app: the
//! timeline's regions (see `grid`) as they are made, drawn, clicked, looped, kept in the capture
//! and read back; and what is played while listening back, set aside.

use super::capture::Line;
use super::made::Bars;
use super::roll::Phase;
use super::{RoomMsg, grid::Regions};
use crate::app::{Message, Projects, Tangents};
use crate::ui::room3d::Input;
use std::time::{Duration, Instant};

const BASE: u64 = 1_000_000_000_000;

fn booted(root: &std::path::Path) -> Tangents {
    crate::piano_samples::ensure(true);
    let (studio, projects, _) = Projects::boot(Some(crate::model::project::Store::new(root.to_path_buf())));
    let mut a = Tangents::with(studio, projects);
    a.dialogs = false;
    let _ = a.update(Message::Room(RoomMsg::Enter));
    a.finish_slide();
    a
}

/// The room's clock put at `t` (the real clock under it, which stamps what is played, and the
/// output's), and a tick there.
fn at(a: &mut Tangents, t: f64) {
    let now = Instant::now();
    a.room.since = now.checked_sub(Duration::from_secs_f64(t));
    (a.room.out_base, a.room.out_now) = (Some(BASE), Some(BASE + (t * 1e9) as u64));
    a.room_tick(now);
}

fn room(a: &mut Tangents, m: RoomMsg) {
    let _ = a.update(Message::Room(m));
}

/// A short note by hand at `t`.
fn play(a: &mut Tangents, t: f64, pitch: u8) {
    at(a, t);
    room(a, RoomMsg::Pointer(Input::Down(pitch, 90)));
    a.room_heard();
    at(a, t + 0.1);
    room(a, RoomMsg::Pointer(Input::Up(pitch)));
    a.room_heard();
    at(a, t + 0.15);
}

/// Freely to 4 s; the metronome at 120 in 4/4 to 8 s; at 90 in 3/4 to 12 s; freely after.
fn session(a: &mut Tangents) {
    at(a, 0.0);
    play(a, 1.0, 60);
    play(a, 1.5, 62);
    at(a, 4.0);
    room(a, RoomMsg::Metronome(true));
    play(a, 4.5, 64);
    play(a, 5.0, 65);
    at(a, 8.0);
    room(a, RoomMsg::Bpm("90".into()));
    room(a, RoomMsg::Meter(Some(3), None));
    play(a, 8.7, 67);
    at(a, 12.0);
    room(a, RoomMsg::Metronome(true));
    play(a, 12.5, 69);
    at(a, 15.0);
}

/// The regions as (from, tempo and beats to a bar and bar 1's place while on the grid), to a
/// millisecond.
fn shape(r: &Regions) -> Shape {
    let ms = |x: f64| (x * 1e3).round() as i64;
    r.all().iter().map(|r| (ms(r.from), r.clock.map(|c| (ms(c.bpm), c.num, ms(c.t0))))).collect()
}

/// The roll's lines around `t` (24 s across), as (time to a millisecond, a bar's).
fn lines(a: &mut Tangents, t: f64) -> Vec<(i64, bool)> {
    a.room.zoom = 40.0;
    a.room.playhead = 0.5;
    a.room.view = Some(t);
    a.room_grid(960.0).iter().map(|l| ((l.t * 1e3).round() as i64, l.bar)).collect()
}

type Shape = Vec<(i64, Option<(i64, u8, i64)>)>;

/// The session's regions.
fn parts() -> Shape {
    vec![(0, None), (4000, Some((120_000, 4, 4000))), (8000, Some((90_000, 3, 8000))), (12_000, None)]
}

#[test]
fn a_session_keeps_which_parts_were_played_to_the_metronome_and_draws_clicks_and_loops_each_on_its_own() {
    let root = crate::tempdir::TempDir::new("tangents-room-grid");
    let mut a = booted(&root);
    session(&mut a);
    let path = drawn_and_kept(&mut a);
    played_again(&mut a);
    looped(&mut a);
    listened_back(&mut a);
    another_visit(a, &root, &path);
}

/// D: the grid is the timeline's parts', each with its own tempo and signature; B, C: drawn
/// where it was played to the metronome and only there; A: kept in the capture.
fn drawn_and_kept(a: &mut Tangents) -> std::path::PathBuf {
    let want = parts();
    assert_eq!(shape(&a.room.regions), want);
    assert!(!a.room.metronome, "off now");
    // B, C: bar lines always, and only, where it was played to the metronome (the switch off).
    let l = lines(a, 7.5);
    assert!(l.iter().all(|l| (4000..12_000).contains(&l.0)), "none in the free parts: {l:?}");
    let first: Vec<(i64, bool)> = l.iter().copied().filter(|l| l.0 < 8000).collect();
    assert_eq!(first, vec![(4000, true), (4500, false), (5000, false), (5500, false), (6000, true), (6500, false), (7000, false), (7500, false)]);
    let second: Vec<i64> = l.iter().filter(|l| l.0 >= 8000 && l.1).map(|l| l.0).collect();
    assert_eq!(second, vec![8000, 10_000], "three beats of 2/3 s to a bar from its own bar 1");
    assert!(a.room.has_bars() && a.room.bars_at(5.0) && !a.room.bars_at(2.0) && !a.room.bars_at(13.0));
    assert_eq!((a.room.bar_of(5.1), a.room.bar_of(9.0)), ((4.0, 6.0), (8.0, 10.0)), "bars to loop: each part's own");
    // The capture has it, note by note (a bar and beat only on the grid) and region by region.
    a.room_capture_flush();
    let path = a.room.capture.path.clone().expect("a capture");
    let kept = super::capture::lines(&std::fs::read_to_string(&path).unwrap());
    let bars: Vec<(u8, Option<(i64, u32)>)> =
        kept.iter().filter_map(|l| if let Line::On { p, bar, .. } = l { Some((*p, *bar)) } else { None }).collect();
    assert_eq!(bars, vec![(60, None), (62, None), (64, Some((1, 2))), (65, Some((1, 3))), (67, Some((1, 2))), (69, None)]);
    assert_eq!(shape(&Regions::read(&kept)), want, "read back from its grid lines");
    assert!(
        kept.iter().any(|l| matches!(l, Line::Metronome { on: true, .. })) && kept.iter().any(|l| matches!(l, Line::Tempo { .. })),
        "the older lines beside them"
    );
    path
}

fn seek(a: &mut Tangents, t: f64) -> Option<soundcraft_playback::beats::Beats> {
    a.room.replay.as_ref().unwrap().seek(t);
    a.room_click_sync();
    a.room.click
}

/// B: a free part played again never clicks, whatever the switch says, and the switch stays;
/// C, D: a part on the grid clicks on its own beats, and the switch is its sound alone.
fn played_again(a: &mut Tangents) {
    let want = parts();
    let drawn = lines(a, 7.5).len();
    room(a, RoomMsg::Metronome(true));
    assert!(a.room.metronome);
    assert_eq!(shape(&a.room.regions), want, "switched while looking back: only its sound");
    a.room_replay(0.5);
    a.room_click_sync();
    assert!(a.room.click.is_none() && a.room.metronome, "off the grid: no click, the switch still on");
    // C, D: a part on the grid clicks on its own beats, to its end.
    let b = seek(a, 4.2).expect("on the grid: its click");
    assert_eq!((b.period_ns, b.bar, b.phase), (500_000_000, 4, 1));
    assert!(b.until_ns.is_some(), "none past the part's end");
    let b = seek(a, 9.0).expect("the next part's");
    assert_eq!((b.period_ns, b.bar, b.phase), (666_666_667, 3, 2));
    // C: the switch while it plays is the click's sound alone.
    room(a, RoomMsg::Metronome(true));
    assert!(a.room.click.is_none() && a.room.replay.as_ref().is_some_and(|p| !p.paused()), "silent, playing on");
    assert_eq!(shape(&a.room.regions), want);
    assert_eq!(lines(a, 7.5).len(), drawn, "its bars still drawn");
    a.room.view = None;
    room(a, RoomMsg::Metronome(true));
    assert!(a.room.click.is_some());
    assert!(seek(a, 12.3).is_none(), "into the free part: silent again");
}

/// Bars of a part chosen in the strip: a project from them takes that part's tempo and time.
fn looped(a: &mut Tangents) {
    a.room_strip(Phase::Press, 9.0);
    a.room_strip(Phase::Drag, 9.1);
    a.room_strip(Phase::Let, 9.1);
    assert_eq!(a.room.loop_span(), Some((8.0, 10.0)));
    let take = a.room_take().expect("bars chosen");
    assert!(matches!(take.bars, Bars::Clock(c) if c.num == 3 && (c.bpm - 90.0).abs() < 1e-9) && take.meter == (3, 4) && take.bpm == 90.0);
    a.room_strip(Phase::Press, 2.0);
    a.room_strip(Phase::Let, 2.0);
    assert_eq!(a.room.loop_span(), Some((8.0, 10.0)), "no bars in a free part: nothing to choose there");
    a.room.band = None;
    a.room_apply_loop();
}

/// E: played while listening back, a note sounds but is not kept, and the capture plays on.
fn listened_back(a: &mut Tangents) {
    let _ = seek(a, 4.2);
    let notes = (a.room.roll.bars.len(), a.room.capture.notes);
    at(a, 16.0);
    room(a, RoomMsg::Pointer(Input::Down(72, 90)));
    a.room_heard();
    at(a, 16.1);
    assert!(a.room.sound.as_ref().is_some_and(|s| s.held().contains(&72)), "it sounds");
    room(a, RoomMsg::Pointer(Input::Up(72)));
    a.room_heard();
    at(a, 16.2);
    assert_eq!((a.room.roll.bars.len(), a.room.capture.notes), notes, "not in the roll, not in the capture");
    assert!(a.room.replay.as_ref().is_some_and(|p| !p.paused()), "the capture plays on");
    // Paused, a note is live again: back to now, kept, and the timeline goes on as the switch
    // says (on: a new part on the grid, its bar 1 at the note).
    room(a, RoomMsg::RollPlay);
    assert!(a.room.replay.as_ref().is_some_and(super::FilePlay::paused));
    play(a, 17.0, 74);
    assert!(a.room.replay.is_none() && a.room.view.is_none());
    assert_eq!(a.room.roll.bars.len(), notes.0 + 1);
    let last = a.room.regions.last().copied().unwrap();
    assert!((last.from - 17.0).abs() < 0.05 && last.clock.is_some_and(|c| (c.t0 - last.from).abs() < 1e-9 && c.num == 3), "{last:?}");
    assert_eq!(a.room.regions.all().len(), 5);
}

/// A: left, everything is in the file; another visit lists it and loads it with its regions.
fn another_visit(mut a: Tangents, root: &std::path::Path, path: &std::path::Path) {
    let visit = shape(&a.room.regions);
    room(&mut a, RoomMsg::Leave);
    let kept = super::capture::lines(&std::fs::read_to_string(path).unwrap());
    assert!(!kept.iter().any(|l| matches!(l, Line::On { p: 72, .. } | Line::Off { p: 72, .. })), "what was played along is not in it");
    assert!(matches!(kept.iter().rev().find_map(|l| if let Line::On { p: 74, bar, .. } = l { Some(*bar) } else { None }), Some(Some((1, 1)))));
    assert_eq!(shape(&Regions::read(&kept)), visit);
    drop(a);
    let mut b = booted(root);
    at(&mut b, 0.0);
    play(&mut b, 1.0, 50);
    let own = shape(&b.room.regions);
    room(&mut b, RoomMsg::CaptureLoad(path.to_path_buf()));
    assert_eq!(shape(&b.room.regions), visit, "the capture's own regions");
    assert!(lines(&mut b, 7.5).contains(&(6000, true)), "its bars drawn");
    assert!(b.room.click.is_none(), "shown, not playing: no click");
    room(&mut b, RoomMsg::CaptureLoad(path.to_path_buf()));
    assert_eq!(shape(&b.room.regions), own, "let go: this visit's back");
}

#[test]
fn a_capture_made_before_the_grid_lines_loads_with_its_metronome_parts() {
    let root = crate::tempdir::TempDir::new("tangents-room-grid-old");
    let mut a = booted(&root);
    let dir = a.room_captures_dir().unwrap();
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("2026-12-01_10-00-00.jsonl");
    let old = r#"{"k":"start","at":"2026-12-01T10:00:00+01:00","bpm":100.0,"meter":[4,4],"instrument":null}
{"k":"on","t":1.0,"p":60,"v":90,"src":"hand"}
{"k":"off","t":1.5,"p":60,"src":"hand"}
{"k":"tempo","t":3.0,"bpm":100.0}
{"k":"meter","t":3.0,"num":4,"den":4}
{"k":"metronome","t":3.0,"on":true}
{"k":"instrument","t":3.0,"id":null}
{"k":"on","t":3.6,"p":62,"v":90,"src":"hand","bar":[1,2]}
{"k":"off","t":4.0,"p":62,"src":"hand"}
{"k":"end","t":9.0}
"#;
    std::fs::write(&path, old).unwrap();
    at(&mut a, 0.0);
    room(&mut a, RoomMsg::CaptureLoad(path.clone()));
    assert_eq!(a.room.roll.bars.iter().map(|b| b.pitch).collect::<Vec<_>>(), vec![60, 62]);
    assert_eq!(shape(&a.room.regions), vec![(0, None), (3000, Some((100_000, 4, 3000)))]);
    let l = lines(&mut a, 5.0);
    assert!(l.contains(&(3000, true)) && l.contains(&(3600, false)) && l.iter().all(|l| l.0 >= 3000), "{l:?}");
    assert_eq!(std::fs::read_to_string(&path).unwrap(), old, "read, not rewritten");
}
