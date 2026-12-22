//! The chord field's transposition depth in the app (its arithmetic: `model::depth`): what the
//! player and a mixdown play, the project file, undo.

use super::Message;
use super::Tangents;
use super::chords::ChordMsg;
use super::roll::tests_support::app;
use crate::model::chords::Kind;
use crate::model::notes::NoteKey;
use crate::ui::knob::KnobInput;
use soundcraft_engine::model::TrackId;

const DRAWN: [(u8, i64, i64); 8] =
    [(60, 0, 480), (64, 480, 240), (69, 960, 960), (72, 1920, 240), (76, 2160, 120), (57, 2880, 960), (65, 3840, 480), (60, 4560, 120)];

/// A canvas instrument and a piano roll one, each with a phrase in C major.
fn rig() -> (Tangents, TrackId, TrackId) {
    let mut a = app();
    let _ = a.update(Message::SetRoot(0));
    let _ = a.update(Message::SetMode("major".into()));
    let lead = a.studio.synth;
    let _ = a.update(Message::AddRollTrack);
    let roll = *a.studio.roll_tracks().last().unwrap();
    let canvas = a.studio.instruments()[0];
    a.studio.action("bars", |s, k| s.set_bars(k, 2)).unwrap();
    let keys = |down: u8| DRAWN.map(|(p, start, length)| (NoteKey { pitch: p - down, start, length }, 90));
    a.studio.action("notes", |s, k| s.add_hand_notes(k, canvas.clip, &keys(0))).unwrap();
    a.studio.action("notes", |s, k| s.add_hand_notes(k, roll.clip, &keys(24))).unwrap();
    let _ = a.update(Message::Tick(std::time::Instant::now()));
    assert_eq!(canvas.track, lead);
    (a, lead, roll.track)
}

fn five(a: &mut Tangents) {
    let _ = a.update(Message::Chords(ChordMsg::Pick(Some((4, Kind::Triad)))));
}

fn turn(a: &mut Tangents, i: KnobInput) {
    let _ = a.update(Message::Chords(ChordMsg::Depth(i)));
}

/// The slider dragged from where it is to `percent`, in three moves.
fn drag(a: &mut Tangents, percent: f32) {
    let by = (a.projects.meta.chords.depth.percent() - percent) / 100.0 * crate::ui::fader::DRAG_RANGE_PX;
    turn(a, KnobInput::Begin);
    for _ in 0..3 {
        turn(a, KnobInput::Drag { dy: by / 3.0, fine: false });
    }
    turn(a, KnobInput::End);
    assert_eq!(a.projects.meta.chords.depth.percent(), percent);
}

/// What the player's table makes of `t`'s phrase, `down` semitones lower: pitch and gain.
fn plays(a: &Tangents, t: TrackId, down: u8) -> Vec<(u8, u16)> {
    let strong = |start: i64, len: i64| start % 960 == 0 || len >= 960;
    DRAWN.iter().map(|(p, start, len)| a.chords.maps.sound(t, (p - down, Some(*start)), strong(*start, *len), None)).collect()
}

fn bounce(a: &mut Tangents) -> Vec<Vec<f32>> {
    let dir = crate::tempdir::TempDir::new("tangents-depth");
    std::fs::create_dir_all(&dir).unwrap();
    let f = dir.join("b.wav");
    a.studio.bounce(&f).unwrap();
    crate::recording::read_wav(&f).unwrap().0
}

#[test]
fn the_depth_moves_some_of_the_notes_in_the_player_and_the_editors_alike() {
    let (mut a, lead, roll) = rig();
    let written: Vec<(u8, u16)> = DRAWN.iter().map(|n| (n.0, 1000)).collect();
    five(&mut a);
    let full = plays(&a, lead, 0);
    let full_maps = a.studio.chord_maps.clone();
    assert!(full.iter().zip(&written).filter(|(f, w)| f != w).count() >= 4);
    assert!(full_maps.iter().all(|m| m.1.notes.is_none()), "at 100 % the maps alone, as before");
    drag(&mut a, 0.0);
    assert_eq!(plays(&a, lead, 0), written);
    assert!(a.studio.chord_maps.is_empty() && a.roll_sound(roll).is_none());
    drag(&mut a, 50.0);
    let half = plays(&a, lead, 0);
    let low = plays(&a, roll, 24);
    assert!(half.iter().zip(full.iter().zip(&written)).all(|(h, (f, w))| h == f || h == w));
    let moved = half.iter().zip(&written).filter(|(h, w)| h != w).count() + low.iter().zip(&written).filter(|(h, w)| h.0 + 24 != w.0).count();
    assert!(moved > 0 && half != full, "{half:?} {low:?}");
    // The editors draw what plays.
    for (t, down) in [(lead, 0), (roll, 24)] {
        let v = a.studio.chord_maps.iter().find(|m| m.0 == t).unwrap().1.clone();
        let seen: Vec<u8> = DRAWN.iter().map(|(p, s, l)| v.heard(p - down, *s, *l)).collect();
        assert_eq!(seen, plays(&a, t, down).iter().map(|p| p.0).collect::<Vec<_>>());
    }
    let sounding = a.sounding_notes(roll, &DRAWN.map(|(p, start, length)| NoteKey { pitch: p - 24, start, length }));
    assert!(sounding.iter().any(|n| DRAWN.iter().any(|d| d.1 == n.start && d.0 - 24 != n.pitch)));
    // Back at 100 %: as it was.
    turn(&mut a, KnobInput::Reset);
    assert_eq!((plays(&a, lead, 0), &a.studio.chord_maps), (full, &full_maps));
}

#[test]
fn a_mixdown_plays_the_depth_and_its_ends_are_the_old_ones() {
    let (mut a, _, _) = rig();
    let off = bounce(&mut a);
    five(&mut a);
    let full = bounce(&mut a);
    assert_ne!(off, full);
    drag(&mut a, 0.0);
    assert_eq!(bounce(&mut a), off, "0 %: as with the chords off");
    drag(&mut a, 50.0);
    let half = bounce(&mut a);
    assert!(half != off && half != full);
    let _ = a.update(Message::Chords(ChordMsg::DepthDim));
    let velocities =
        |a: &Tangents| a.studio.instruments().iter().chain(&a.studio.roll_tracks()).flat_map(|i| a.studio.hand_notes_of(i.clip)).collect::<Vec<_>>();
    let stored = velocities(&a);
    assert_ne!(bounce(&mut a), half, "dimmed");
    assert!(stored == velocities(&a) && stored.iter().all(|n| n.1 == 90), "stored velocities stay");
    drag(&mut a, 100.0);
    assert_eq!(bounce(&mut a), full, "100 %, dimming on or off: all of the chord");
}

#[test]
fn a_drag_is_one_undo_step_and_the_switch_another() {
    let (mut a, lead, _) = rig();
    five(&mut a);
    let full = plays(&a, lead, 0);
    drag(&mut a, 30.0);
    let some = plays(&a, lead, 0);
    let _ = a.update(Message::Chords(ChordMsg::DepthDim));
    assert!(a.projects.meta.chords.depth.dim);
    let _ = a.update(Message::Undo);
    let d = a.projects.meta.chords.depth;
    assert_eq!((d.percent(), d.dim), (30.0, false));
    assert_eq!(plays(&a, lead, 0), some);
    let _ = a.update(Message::Undo);
    assert_eq!((a.projects.meta.chords.depth.percent(), plays(&a, lead, 0)), (100.0, full));
    assert!(a.projects.meta.chords.pick.is_some(), "the chord stays chosen");
    assert_eq!(a.studio.hand_notes_of(a.studio.instruments()[0].clip).len(), DRAWN.len());
    let _ = a.update(Message::Redo);
    assert_eq!((a.projects.meta.chords.depth.percent(), plays(&a, lead, 0)), (30.0, some));
}

#[test]
fn an_edit_ranks_the_notes_again() {
    let (mut a, _, _) = rig();
    five(&mut a);
    drag(&mut a, 50.0);
    let before = a.studio.chord_maps.clone();
    let clip = a.studio.instruments()[0].clip;
    a.studio.action("more", |s, k| s.add_hand_notes(k, clip, &[(NoteKey { pitch: 72, start: 5760, length: 960 }, 90)])).unwrap();
    let _ = a.update(Message::Tick(std::time::Instant::now()));
    assert_ne!(a.studio.chord_maps, before);
}

#[test]
fn it_is_kept_in_the_project_file_and_absent_in_an_old_one() {
    let (mut a, _, _) = rig();
    five(&mut a);
    let text = serde_json::to_string(&a.projects.meta).unwrap();
    assert!(!text.contains("\"depth\":") && !text.contains("depth_dim"), "nothing written at 100 %, off");
    let old: crate::model::project::ProjectFile = serde_json::from_str(&text).unwrap();
    assert_eq!(old.chords.depth, crate::model::depth::Depth::default());
    assert_eq!(old.chords.depth.percent(), 100.0);
    drag(&mut a, 40.0);
    let _ = a.update(Message::Chords(ChordMsg::DepthDim));
    let text = serde_json::to_string(&a.projects.meta).unwrap();
    let back: crate::model::project::ProjectFile = serde_json::from_str(&text).unwrap();
    assert_eq!(back.chords, a.projects.meta.chords);
    assert_eq!((back.chords.depth.percent(), back.chords.depth.dim), (40.0, true));
}

#[test]
fn a_parts_mixdown_plan_ranks_each_of_its_chords() {
    use crate::model::chords::Pick;
    use crate::model::sections::{Section, Sounding, Step};
    let (mut a, lead, _) = rig();
    let chord = |at: f64, degree: usize| Step {
        at,
        sound: Sounding { pick: Some(Pick { degree, kind: Kind::Triad, mode: None, abs: None }), root: 0, mode: "major".into() },
    };
    let part = Section { id: 1, name: "A".into(), beats: 8.0, steps: vec![chord(0.0, 3), chord(4.0, 4)] };
    let (_, notes, changes) = a.part_plan(&part, 2);
    assert!(notes.is_empty() && changes.iter().all(|c| c.notes.is_none()), "100 %: the maps alone");
    drag(&mut a, 50.0);
    let (init, notes, changes) = a.part_plan(&part, 2);
    let first = &notes.iter().find(|n| n.0 == lead).unwrap().1;
    let then = changes.iter().find(|c| c.track == lead).unwrap().notes.clone().unwrap();
    assert!(init.iter().any(|i| i.0 == lead) && first.notes() != then.notes(), "a table for each chord");
}
