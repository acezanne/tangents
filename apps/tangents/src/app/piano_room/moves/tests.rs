//! The loop moved by the chord sheet (see `moves`): chords, keys and "off" by hand, the key
//! followed, lines, bars picked, and a project made with all of it along.

use super::super::handover::LoopClock;
use super::super::roll::{Bar, Phase};
use super::super::{RoomMsg, Tangents};
use crate::app::Message;
use crate::app::key_panel::KeyMsg;
use crate::app::super_matrix::SuperMsg;
use crate::app::super_matrix::tests::{open_in_room, send, triad};
use crate::model::progressions::Block;
use crate::model::structures::Line;

/// C, E and G on the metronome's second bar at 120 (2 to 4 s), looped, not playing; in C major.
fn looped() -> Tangents {
    // (Driven: a project made takes over on the output's clock.)
    let (mut a, driver) = crate::app::devices::driven(|| open_in_room(None));
    std::mem::forget(driver);
    let r = &mut a.room;
    (r.metronome, r.code.bpm, r.meter, r.clock_t0) = (true, 120.0, (4, 4), 0.0);
    r.roll.bars = [(60u8, 2.0), (64, 2.5), (67, 3.0)].map(|(pitch, start)| Bar { pitch, start, end: Some(start + 0.5), vel: 90 }).to_vec();
    r.time = 7.0;
    (r.band, r.band_file) = (Some((2.0, 4.0)), false);
    a.room_moves(false);
    a
}

/// What the loop's three notes sound at.
fn heard(a: &Tangents) -> Vec<u8> {
    [(60, 2.0), (64, 2.5), (67, 3.0)].iter().map(|&(p, t)| a.room.heard(p, t, t + 0.5)).collect()
}

fn within(pitches: &[u8], chord: [u8; 3]) -> bool {
    pitches.iter().all(|p| chord.contains(&(p % 12)))
}

const F: [u8; 3] = [5, 9, 0];
const G: [u8; 3] = [7, 11, 2];

#[test]
fn a_chord_chosen_moves_the_loop_and_off_gives_it_back_as_played() {
    let mut a = looped();
    assert_eq!(heard(&a), [60, 64, 67]);
    assert_eq!(a.super_is_off(), (true, true));
    a.super_choose(triad(5, false));
    assert!(within(&heard(&a), F), "{:?}", heard(&a));
    assert_eq!(a.room.heard(60, 5.0, 5.5), 60, "outside the loop nothing moves");
    assert_eq!(a.super_lit().map(|c| c.root), Some(5), "the sheet shows it chosen");
    let shown: Vec<u8> = a.room.shown(4_000.0).iter().map(|b| b.pitch).collect();
    assert_eq!(shown, heard(&a), "the roll shows the notes where they sound");
    assert_eq!(a.room.roll.bars.iter().map(|b| b.pitch).collect::<Vec<_>>(), [60, 64, 67], "played notes kept");
    let lane = a.room_lane().expect("a lane over a loop");
    assert!(lane.blocks.len() == 1 && lane.blocks[0].words == "IV", "{lane:?}");
    send(&mut a, SuperMsg::Off);
    assert_eq!(heard(&a), [60, 64, 67]);
    assert!(a.super_is_off().0);
}

#[test]
fn a_key_in_the_sheet_moves_the_loop_and_the_room_follows_until_a_key_by_hand() {
    let mut a = looped();
    let _ = a.update(Message::Room(RoomMsg::Root(0)));
    assert!(!a.room.moves.follow);
    send(&mut a, SuperMsg::Key(KeyMsg::Root(2)));
    assert_eq!(heard(&a), [62, 66, 69], "C major's 1 3 5 in D major");
    assert!(a.room.moves.follow, "a change in the sheet switches it on");
    assert_eq!(a.room.key_now().0, 2);
    let _ = a.update(Message::Room(RoomMsg::Root(7)));
    assert!(!a.room.moves.follow, "a key by hand switches it off");
    assert_eq!((a.room.key_now().0, a.super_key().0), (7, 2));
    assert_eq!(heard(&a), [62, 66, 69], "the loop stays where it is");
    let _ = a.update(Message::Room(RoomMsg::FollowSheet(true)));
    assert_eq!(a.room.key_now().0, 2);
    send(&mut a, SuperMsg::Off);
    assert_eq!((heard(&a), a.room.key_now().0), (vec![60, 64, 67], 0));
}

#[test]
fn bars_picked_in_the_lane_take_their_own_chord() {
    let mut a = looped();
    a.room.band = Some((2.0, 6.0));
    a.room_moves(false);
    a.room_lane_press(Phase::Press, 4.5);
    a.room_lane_press(Phase::Let, 4.5);
    a.super_choose(triad(7, false));
    assert_eq!(heard(&a), [60, 64, 67], "the first bar as played");
    assert!(within(&[a.room.heard(60, 4.0, 4.5)], G));
    assert_eq!(a.room_lane().map(|l| l.blocks.len()), Some(2));
    a.room_lane_press(Phase::Press, 4.5);
    assert!(a.room_lane().is_some_and(|l| l.picked.is_none()) && !a.super_is_off().0, "a chord over one bar is not off");
}

/// A row of F then G, a bar each; its id.
fn row(a: &mut Tangents) -> u64 {
    send(a, SuperMsg::AddRow);
    let id = a.super_meta().progressions[0].id;
    a.super_change("blocks", |s| {
        s.rows[0].blocks = [5, 7].map(|r| Block { chord: triad(r, false), beats: 4.0, own: None }).to_vec();
    });
    id
}

#[test]
fn a_row_runs_across_the_loops_ends_and_becomes_a_part_that_plays_too() {
    let mut a = looped();
    let id = row(&mut a);
    a.room_line(Line::Row(id));
    assert!(a.super_line_on(Line::Row(id)) && a.room.moves.follow);
    let plan = a.room.moves.plan.clone().unwrap();
    let from = a.room.wraps();
    let round = |k: u64| plan.heard(60, 2.0, 2.5, from + k);
    // (It waits for the bar the loop is in to end where it plays already.)
    assert!((1..5).all(|k| within(&[round(k)], F) != within(&[round(k + 1)], F)), "bar by bar, turn about");
    send(&mut a, SuperMsg::ToPart(id));
    let part = a.super_meta().sections[0].clone();
    assert_eq!((part.beats, part.steps.len()), (8.0, 2));
    a.room_line(Line::Part(part.id));
    assert!(a.super_line_on(Line::Part(part.id)) && !a.super_line_on(Line::Row(id)));
    a.super_choose(triad(0, false));
    assert!(a.room.line_on().is_none(), "the hand takes over");
    send(&mut a, SuperMsg::DeletePart(part.id));
    assert!(a.super_meta().sections.is_empty());
}

/// "make project" to the switch, on a made-up clock of the loop, half a second into it.
fn make(a: &mut Tangents) {
    let _ = a.update(Message::Room(RoomMsg::Make));
    let now = 50_000_000;
    let clock = LoopClock { ns: now, played: 2.5, span: (2.0, 4.0), speed: 1.0, wraps: 0 };
    a.room_making_step(now, Some(clock));
    a.room_making_step(now, Some(clock));
    let at = a.room.making.as_ref().and_then(|m| m.at).expect("armed");
    a.room_making_step(at + 1, None);
    assert!(a.room.making.is_none() && !a.room.open, "the editor shows it: {:?}", a.status);
}

/// What the project's tracks sound a note of `pitch` on a beat at.
fn project_sounds(a: &Tangents, pitch: u8) -> Vec<u8> {
    a.studio.roll_tracks().iter().map(|i| a.chords.maps.map(i.track, pitch, true, None)).collect()
}

#[test]
fn a_project_made_with_loose_chords_plays_a_new_part_of_them_at_once() {
    let mut a = looped();
    a.super_choose(triad(5, false));
    let want = heard(&a);
    make(&mut a);
    let m = &a.projects.meta;
    assert_eq!(m.sections.len(), 1);
    assert_eq!(m.playing, Some(Line::Part(m.sections[0].id)));
    assert!(project_sounds(&a, 60).contains(&want[0]), "sounds as the loop did: {:?} {want:?}", project_sounds(&a, 60));
}

#[test]
fn a_project_made_with_a_row_playing_has_it_playing() {
    let mut a = looped();
    let id = row(&mut a);
    a.room_line(Line::Row(id));
    make(&mut a);
    assert_eq!((a.projects.meta.playing, a.projects.meta.sections.len()), (Some(Line::Row(id)), 0));
    let at = a.sec_beat().rem_euclid(8.0);
    assert!(project_sounds(&a, 60).iter().any(|p| within(&[*p], if at < 4.0 { F } else { G })), "{at}: {:?}", project_sounds(&a, 60));
}

#[test]
fn a_project_made_with_parts_has_them_as_they_are() {
    let mut a = looped();
    a.super_choose(triad(5, false));
    send(&mut a, SuperMsg::LoopPart);
    send(&mut a, SuperMsg::Off);
    let parts = a.super_meta().sections.clone();
    assert_eq!(parts.len(), 1);
    make(&mut a);
    assert_eq!(a.projects.meta.sections, parts);
    assert_eq!(a.projects.meta.playing, None, "nothing over the loop: nothing plays there");
}
