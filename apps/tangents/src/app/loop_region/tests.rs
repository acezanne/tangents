//! The loop switch and region: the header's drags, playback against the mixdown (time driven by
//! hand, block by block), the tangents file, the bounce.

use crate::app::projects::Projects;
use crate::app::roll::tests_support::app;
use crate::app::{Message, Tangents};
use crate::model::notes::{NoteKey, RULER_H};
use crate::model::project::{ProjectFile, Store};
use crate::model::transform::Mods;
use crate::ui::canvas::CanvasInput;
use crate::ui::piano_roll::RollInput;
use iced::Point;
use soundcraft_playback::{Driver, Player};
use soundcraft_time::Range;

/// Four bars, a drum hit and a short note on each bar's second beat (a pitch of its own per
/// bar), all quiet again by the bar's end; the app plays through a driven player.
fn song() -> (Tangents, Driver) {
    let mut a = app();
    let (bar, q) = (a.studio.ticks_per_bar(), a.studio.ticks_per_beat());
    let t = a.studio.base_drums;
    a.studio
        .action("song", |s, k| {
            s.set_bars(k, 4)?;
            let gone: Vec<(usize, i64)> = s.drum_hits_full(t).iter().map(|h| (h.0, h.1)).collect();
            s.delete_drum_hits(k, t, &gone)?;
            let hits: Vec<crate::studio::FullHit> = (0..4).map(|i| (i as usize, i * bar + q, q / 4, 100, 0)).collect();
            s.add_drum_hits(k, t, &hits)?;
            let clip = s.synth_clip;
            let old: Vec<NoteKey> = s.hand_notes_of(clip).iter().map(|n| n.0).collect();
            s.delete_hand_notes(k, clip, &old)?;
            (0..4).try_for_each(|i| s.add_note(k, &NoteKey { pitch: 60 + 2 * i as u8, start: i * bar + q, length: q / 4 }).map(drop))
        })
        .unwrap();
    a.sync();
    let driver = drive(&mut a);
    (a, driver)
}

fn drive(a: &mut Tangents) -> Driver {
    let (player, driver) = Player::driven(a.studio.engine.session_arc());
    player.hand_over(&a.player.handed_over());
    crate::app::scoped::Scoped::set_main(&mut a.player, player);
    driver
}

/// The next `frames` heard (left), in callbacks of 256.
fn hear(driver: &mut Driver, frames: i64) -> Vec<f32> {
    let mut out = Vec::new();
    let mut left = usize::try_from(frames).unwrap();
    while left > 0 {
        let n = left.min(256);
        out.extend(driver.render(n).chunks(2).map(|f| f[0]));
        left -= n;
    }
    out
}

fn mixdown(a: &Tangents) -> Vec<f32> {
    let s = a.studio.engine.session();
    soundcraft_mix::render_range(s, Range::new(0, a.studio.loop_range().1), 512).swap_remove(0)
}

fn same(a: &[f32], b: &[f32], what: &str) {
    assert_eq!(a.len(), b.len(), "{what}");
    let d = a.iter().zip(b).map(|(x, y)| (x - y).abs()).fold(0.0, f32::max);
    assert!(d < 1e-3, "{what}: off by {d}");
}

fn loud(x: &[f32]) -> bool {
    x.iter().any(|v| v.abs() > 0.01)
}

/// Sets the region in bars and tells the player, as letting a drag go does.
fn region(a: &mut Tangents, bars: (i64, i64)) {
    let bar = a.studio.ticks_per_bar();
    a.studio.region = Some((bars.0 * bar, bars.1 * bar));
    a.loop_changed();
}

fn bar(a: &Tangents) -> i64 {
    a.studio.samples_at(a.studio.ticks_per_bar())
}

fn at(x: &[f32], from: i64, to: i64) -> &[f32] {
    &x[usize::try_from(from).unwrap()..usize::try_from(to).unwrap()]
}

#[test]
fn loop_on_is_the_arrangement_looping_exactly_as_the_plain_player_loops_it() {
    let (mut a, mut driver) = song();
    let (s, e) = a.studio.loop_range();
    let _ = a.update(Message::TogglePlay);
    let heard = hear(&mut driver, 2 * e + 5000);
    // The player as the app played it before there was a switch.
    let (player, mut plain) = Player::driven(a.studio.engine.session_arc());
    player.hand_over(&a.player.handed_over());
    player.play(s, None, Some(Range::new(s, e)));
    assert_eq!(heard, hear(&mut plain, 2 * e + 5000), "bit for bit");
    assert!(loud(&heard) && a.player.is_playing() && a.player.region_back() == 0);
}

#[test]
fn loop_off_plays_to_the_end_and_stops_and_the_next_play_starts_over() {
    let (mut a, mut driver) = song();
    let end = a.studio.loop_range().1;
    let whole = mixdown(&a);
    let _ = a.update(Message::ToggleLoop);
    let _ = a.update(Message::TogglePlay);
    same(&hear(&mut driver, end), &whole, "to the end");
    let after = hear(&mut driver, bar(&a));
    assert!(!loud(&after) && !a.player.is_playing(), "stopped: nothing of a second round");
    assert_eq!((a.player.position(), a.head_ticks()), (end, a.studio.total_ticks()), "the playhead where it stopped");
    let _ = a.update(Message::TogglePlay);
    let _ = hear(&mut driver, 1000);
    assert!(a.player.is_playing() && a.player.position() < 2000);
}

#[test]
fn switching_while_playing_takes_effect_without_a_seek() {
    let (mut a, mut driver) = song();
    let end = a.studio.loop_range().1;
    let whole = mixdown(&a);
    let _ = a.update(Message::TogglePlay);
    let mut heard = hear(&mut driver, end + bar(&a));
    let resets = a.player.resets();
    let _ = a.update(Message::ToggleLoop);
    heard.extend(hear(&mut driver, bar(&a)));
    let _ = a.update(Message::ToggleLoop);
    heard.extend(hear(&mut driver, bar(&a)));
    let _ = a.update(Message::ToggleLoop);
    heard.extend(hear(&mut driver, bar(&a)));
    assert_eq!(a.player.resets(), resets, "nothing cut");
    same(&heard, &whole.repeat(2), "played straight on");
    let _ = hear(&mut driver, 1000);
    assert!(!a.player.is_playing(), "off as the second round ended: stopped there");
}

#[test]
fn a_region_loops_sample_accurately_what_the_mixdown_has_there() {
    let (mut a, mut driver) = song();
    let (whole, b) = (mixdown(&a), bar(&a));
    region(&mut a, (1, 3));
    // From before it: played into, then round it.
    let _ = a.update(Message::TogglePlay);
    let mut want = at(&whole, 0, 3 * b).to_vec();
    for _ in 0..3 {
        want.extend_from_slice(at(&whole, b, 3 * b));
    }
    same(&hear(&mut driver, 9 * b), &want, "into it and round it");
    assert_eq!((a.player.free_position(), a.player.lap_position() - a.player.position()), (9 * b, 0), "still the arrangement's first pass");
    // From past its end: at its start.
    let _ = a.update(Message::TogglePlay);
    let _ = hear(&mut driver, 2 * b);
    a.player.locate(3 * b + 777);
    let _ = hear(&mut driver, 1000);
    let _ = a.update(Message::TogglePlay);
    same(&hear(&mut driver, 2 * b), at(&whole, b, 3 * b), "past it: from its start");
}

#[test]
fn an_off_grid_region_wraps_on_its_own_sample() {
    let (mut a, mut driver) = song();
    let (whole, bt) = (mixdown(&a), a.studio.ticks_per_bar());
    a.studio.region = Some((bt + 7, 2 * bt + 131));
    let (s, e) = a.studio.lap_range();
    a.player.locate(s);
    let _ = a.update(Message::TogglePlay);
    let want = at(&whole, s, e).repeat(3);
    same(&hear(&mut driver, 3 * (e - s)), &want, "three rounds");
}

#[test]
fn loop_off_with_a_region_stops_at_its_end_but_a_playhead_past_it_plays_on() {
    let (mut a, mut driver) = song();
    let (b, end) = (bar(&a), a.studio.loop_range().1);
    region(&mut a, (1, 2));
    let _ = a.update(Message::ToggleLoop);
    let _ = a.update(Message::TogglePlay);
    let _ = hear(&mut driver, 2 * b + 512);
    assert_eq!((a.player.is_playing(), a.player.position()), (false, 2 * b));
    // Playing, the playhead put past it by hand: on to the arrangement's end.
    let _ = a.update(Message::TogglePlay);
    let _ = hear(&mut driver, 512);
    assert_eq!(a.player.position(), b + 512, "from the region's start");
    a.player.locate(2 * b);
    let _ = hear(&mut driver, b);
    assert!(a.player.is_playing());
    let _ = hear(&mut driver, b + 512);
    assert_eq!((a.player.is_playing(), a.player.position()), (false, end));
}

#[test]
fn a_region_set_behind_the_playhead_is_joined_on_the_beat_without_a_cut() {
    let (mut a, mut driver) = song();
    let (whole, b) = (mixdown(&a), bar(&a));
    let _ = a.update(Message::TogglePlay);
    let _ = hear(&mut driver, 3 * b + b / 8);
    let resets = a.player.resets();
    region(&mut a, (0, 2));
    // Bar 4's second eighth goes on as bar 2's.
    same(&hear(&mut driver, b), &[at(&whole, b + b / 8, 2 * b), at(&whole, 0, b / 8)].concat(), "bar 2, then bar 1");
    assert_eq!(a.player.resets(), resets);
    // Moved and cleared while playing: straight on.
    region(&mut a, (0, 3));
    let _ = hear(&mut driver, 2 * b);
    // (The player renders in pieces of 64: it may be one ahead of what was heard.)
    let near = |p: i64, want: i64| (0..64).contains(&(p - want));
    assert!(near(a.player.position(), 2 * b + b / 8));
    a.studio.region = None;
    a.loop_changed();
    let _ = hear(&mut driver, b);
    assert!(near(a.player.position(), 3 * b + b / 8) && a.player.resets() == resets, "past the old end");
}

#[test]
fn the_shown_playhead_and_pass_follow_the_region_with_the_output_behind() {
    let (mut a, mut driver) = song();
    let b = bar(&a);
    region(&mut a, (1, 2));
    let _ = a.update(Message::TogglePlay);
    let _ = hear(&mut driver, 3 * b + 256);
    // The output is 1000 samples behind: still before the wrap the player has made.
    a.rec.fake_clock = Some((a.player.free_position() - 1000, 0));
    let (_, at) = a.heard_head().unwrap();
    assert_eq!(at, 2 * b - 744);
    assert_eq!(a.ear().unwrap().pass, 0);
    a.rec.fake_clock = None;
}

// ---- the header ---------------------------------------------------------------------------------

/// Where tick `t` is in the roll's header; `low`: in its lower half.
fn spot(a: &Tangents, t: i64, low: bool) -> Point {
    Point::new(a.view.vp.x_of(t), if low { RULER_H - 5.0 } else { 4.0 })
}

fn press(a: &mut Tangents, p: Point) {
    let _ = a.update(Message::Roll(RollInput::Press { at: p, shift: false }));
}

fn drag(a: &mut Tangents, from: Point, to: Point, free: bool) {
    a.header.clicked = None;
    press(a, from);
    for k in [0.3, 1.0] {
        let _ = a.update(Message::Roll(RollInput::Header { x: from.x + (to.x - from.x) * k, free }));
    }
    let _ = a.update(Message::Roll(RollInput::Release { at: to }));
}

fn click(a: &mut Tangents, p: Point) {
    press(a, p);
    let _ = a.update(Message::Roll(RollInput::Header { x: p.x + 1.0, free: false }));
    let _ = a.update(Message::Roll(RollInput::Release { at: p }));
}

#[test]
fn a_click_sets_the_playhead_and_a_drag_the_region() {
    let (mut a, _d) = song();
    let q = a.studio.ticks_per_beat();
    let p = spot(&a, 5 * q + 9, false);
    click(&mut a, p);
    assert_eq!((a.head_ticks(), a.studio.region), (5 * q, None), "a click (a point's wobble too)");
    let undo = a.studio.engine.undo_history().len();
    let (from, to) = (spot(&a, 2 * q + 11, false), spot(&a, 8 * q - 13, false));
    drag(&mut a, from, to, false);
    assert_eq!((a.head_ticks(), a.studio.region), (5 * q, Some((2 * q, 8 * q))), "snapped, the playhead left alone");
    assert_eq!(a.studio.engine.undo_history().len(), undo, "not an undo step");
    // Its handles, its bar, and the header's upper half for a new one.
    let (from, to) = (spot(&a, 8 * q, true), spot(&a, 10 * q, true));
    drag(&mut a, from, to, false);
    assert_eq!(a.studio.region, Some((2 * q, 10 * q)));
    let (from, to) = (spot(&a, 2 * q, true), spot(&a, 4 * q, true));
    drag(&mut a, from, to, false);
    assert_eq!(a.studio.region, Some((4 * q, 10 * q)));
    let (from, to) = (spot(&a, 7 * q, true), spot(&a, 9 * q, true));
    drag(&mut a, from, to, false);
    assert_eq!(a.studio.region, Some((6 * q, 12 * q)), "moved");
    let (from, to) = (spot(&a, 8 * q, false), spot(&a, 9 * q, false));
    drag(&mut a, from, to, false);
    assert_eq!(a.studio.region, Some((8 * q, 9 * q)), "a new one");
}

#[test]
fn alt_or_snap_off_sets_it_freely_and_a_double_click_clears_it() {
    let (mut a, _d) = song();
    let q = a.studio.ticks_per_beat();
    let (from, to) = (spot(&a, 2 * q + 37, false), spot(&a, 7 * q + 41, false));
    drag(&mut a, from, to, true);
    let free = a.studio.region.unwrap();
    assert!((free.0 - 2 * q - 37).abs() <= 2 && (free.1 - 7 * q - 41).abs() <= 2, "{free:?}");
    a.studio.region = None;
    let _ = a.update(Message::ToggleSnap);
    drag(&mut a, from, to, false);
    assert_eq!(a.studio.region, Some(free));
    a.header.clicked = None;
    let p = spot(&a, 5 * q, true);
    click(&mut a, p);
    assert!(a.studio.region.is_some(), "one click leaves it");
    click(&mut a, p);
    assert_eq!((a.studio.region, a.projects.meta.loop_region), (None, None));
}

#[test]
fn the_canvas_header_sets_it_too_and_its_handle_still_scrubs() {
    let (mut a, _d) = song();
    a.set_editor(crate::state::Editor::Canvas);
    let q = a.studio.ticks_per_beat();
    let mut go = |from: Point, to: Point| {
        let _ = a.update(Message::Canvas(CanvasInput::Press { at: from, mods: Mods::default(), double: false }));
        let _ = a.update(Message::Canvas(CanvasInput::Drag { at: to, mods: Mods::default() }));
        let _ = a.update(Message::Canvas(CanvasInput::Release { at: to }));
        (a.studio.region, a.head_ticks())
    };
    let vp = go(Point::new(-100.0, 0.0), Point::new(-100.0, 0.0));
    assert_eq!(vp, (None, 0), "outside the header: nothing");
    let x = |t: i64, a: &Tangents| a.view.vp.x_of(t);
    let (x0, x4, x8) = {
        let (b, _d) = song();
        (x(0, &b), x(4 * q, &b), x(8 * q, &b))
    };
    assert_eq!(go(Point::new(x4, 4.0), Point::new(x8, 4.0)), (Some((4 * q, 8 * q)), 0));
    assert_eq!(go(Point::new(x0, 4.0), Point::new(x4, 4.0)), (Some((4 * q, 8 * q)), 4 * q), "the playhead's handle");
}

#[test]
fn only_what_lies_outside_the_region_is_dimmed_by_the_one_factor() {
    use crate::ui::region::{DIM, outside};
    let (mut a, _d) = song();
    let t = a.studio.synth;
    let q = a.studio.ticks_per_beat();
    assert!(outside(&a.time_of(t), 1000.0).is_empty(), "no region: nothing");
    a.studio.region = Some((4 * q, 8 * q));
    let time = a.time_of(t);
    let got = outside(&time, time.vp.x_of(time.total) + 100.0);
    assert_eq!(got.len(), 2, "{got:?} of {:?}", (time.vp.x_of(4 * q), time.vp.x_of(8 * q)));
    assert_eq!((got[0].1, got[1].0), (time.vp.x_of(4 * q), time.vp.x_of(8 * q)), "up to its edges");
    const { assert!(DIM > 0.0 && DIM < 1.0) };
    a.studio.region = Some((0, a.studio.total_ticks()));
    assert!(outside(&a.time_of(t), 1000.0).is_empty(), "all of it: nothing");
}

// ---- the file and the bounce --------------------------------------------------------------------

#[test]
fn both_are_saved_and_a_file_without_them_loops_the_arrangement() {
    let root = crate::tempdir::TempDir::new("tangents-loop-region");
    let (studio, projects, _) = Projects::boot(Some(Store::new(root.to_path_buf())));
    let mut a = Tangents::with(studio, projects);
    let q = a.studio.ticks_per_beat();
    let _ = a.update(Message::ToggleLoop);
    a.studio.region = Some((q, 3 * q));
    a.loop_changed();
    a.projects.save(&mut a.studio).unwrap();
    let (again, p2, _) = Projects::boot(Some(Store::new(root.to_path_buf())));
    let b = Tangents::with(again, p2);
    assert_eq!((b.studio.looping, b.studio.region), (false, Some((q, 3 * q))));
    // Neither is written at its default, and a file without them opens with it.
    let mut plain = a.projects.meta.clone();
    (plain.loop_off, plain.loop_region) = (false, None);
    let text = serde_json::to_string(&plain).unwrap();
    assert!(!text.contains("loop_off") && !text.contains("loop_region"));
    let old: ProjectFile = serde_json::from_str(&text).unwrap();
    assert_eq!((old.loop_off, old.loop_region), (false, None));
}

#[test]
fn a_bounce_ignores_the_switch_and_the_region() {
    let (mut a, _d) = song();
    let dir = crate::tempdir::TempDir::new("tangents-loop-bounce");
    std::fs::create_dir_all(&dir).unwrap();
    let (p, q) = (dir.join("a.wav"), dir.join("b.wav"));
    a.studio.bounce(&p).unwrap();
    region(&mut a, (1, 2));
    let _ = a.update(Message::ToggleLoop);
    a.studio.bounce(&q).unwrap();
    assert!(std::fs::read(&p).unwrap() == std::fs::read(&q).unwrap(), "byte for byte");
}

#[test]
fn a_region_past_the_arrangements_end_waits_and_a_long_part_repeats_its_stretch() {
    let (mut a, _d) = song();
    let bt = a.studio.ticks_per_bar();
    a.studio.region = Some((2 * bt, 4 * bt));
    a.studio.action("bars", |s, k| s.set_bars(k, 3)).unwrap();
    assert_eq!(a.studio.region_now(), Some((2 * bt, 3 * bt)), "cut at the end");
    a.studio.action("bars", |s, k| s.set_bars(k, 2)).unwrap();
    assert_eq!((a.studio.region_now(), a.studio.lap_ticks()), (None, (0, 2 * bt)), "nothing of it left");
    assert_eq!(a.studio.region, Some((2 * bt, 4 * bt)), "kept for when the bars are back");
}

/// Code patterns and piano roll parts longer than the arrangement are played by the pass: in a
/// region they repeat the pass they are in (the lap clock stands still but for the region).
#[test]
fn a_part_longer_than_the_arrangement_repeats_the_same_stretch_in_a_region() {
    let (mut a, mut driver) = song();
    let bt = a.studio.ticks_per_bar();
    let b = bar(&a);
    // A six bar part over four bars, silent but for one note in bar 3 and another in bar 6.
    let _ = a.update(Message::AddRollTrack);
    let inst = *a.studio.roll_tracks().last().unwrap();
    let part = crate::model::settings::Part::whole(6 * bt);
    let key = a.studio.gesture("part");
    a.studio.hold_part(&key, inst.track, Some(part)).unwrap();
    let q = bt / 4;
    a.studio.add_hand_notes(&key, inst.clip, &[(NoteKey { pitch: 72, start: 2 * bt + q, length: q / 4 }, 120)]).unwrap();
    a.studio.end_gesture();
    let mut all = a.projects.meta.tracks.clone();
    let mut s = crate::model::settings::of(&all, inst.track.0);
    s.part = Some(part);
    crate::model::settings::put(&mut all, inst.track.0, s);
    a.projects.set_tracks(all);
    // Only the part is heard.
    let _ = a.studio.action("solo", |s, k| s.set_mute(k, s.drums, true));
    let notes: Vec<NoteKey> = a.studio.hand_notes_of(a.studio.synth_clip).iter().map(|n| n.0).collect();
    let clip = a.studio.synth_clip;
    a.studio.action("quiet", |s, k| s.delete_hand_notes(k, clip, &notes)).unwrap();
    a.sync();
    region(&mut a, (2, 3));
    a.player.locate(2 * b);
    let _ = a.update(Message::TogglePlay);
    for round in 0..5 {
        assert!(loud(&hear(&mut driver, b)), "round {round}: bar 3 of the part again");
    }
}
