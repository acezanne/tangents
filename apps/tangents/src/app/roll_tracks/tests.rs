use super::*;
use crate::app::Projects;
use crate::app::roll::tests_support::app;
use crate::model::project::Store;
use iced::Point;

/// An app with a piano roll instrument added (and edited), its lane laid out 800×190.
fn with_roll() -> (Tangents, TrackId) {
    let mut a = app();
    let _ = a.update(Message::AddRollTrack);
    let t = a.studio.roll_tracks()[0].track;
    lane(&mut a, t, RollInput::Resized(Size::new(800.0, LANE_H)));
    (a, t)
}

/// The middle of `pitch`'s row at tick `tick` in lane `t`.
fn at(a: &Tangents, t: TrackId, pitch: u8, tick: i64) -> Point {
    let v = a.roll_view_of(t);
    let view = crate::model::notes::RollView { vp: a.view.vp, scroll_y: v.0, row_h: v.1, top: 0.0 };
    Point::new(a.view.vp.x_of(tick) + 2.0, view.y_of(pitch) + v.1 / 2.0)
}

fn lane(a: &mut Tangents, t: TrackId, i: RollInput) {
    let _ = a.update(Message::OnRoll(t.0, RollMsg::Lane(i)));
}

fn notes_of(a: &Tangents, t: TrackId) -> Vec<NoteKey> {
    let clip = a.studio.roll_tracks().into_iter().find(|i| i.track == t).unwrap().clip;
    a.studio.notes_of(clip)
}

#[test]
fn a_default_view_is_the_keys_octave_from_octave_2_with_three_rows_to_spare() {
    for (root, low) in [(0u8, 36u8), (9, 45), (11, 47), (14, 38)] {
        let v = default_view(root, LANE_H);
        let (bottom, top) = shown(v, LANE_H);
        assert_eq!(bottom, i32::from(low) - 3, "root {root}");
        assert_eq!(top, i32::from(low) + 12 + 3, "root {root}");
        assert_eq!(top - bottom + 1, i32::from(DEFAULT_ROWS));
    }
}

#[test]
fn a_piano_roll_instrument_is_its_own_kind_and_undo_takes_it_away() {
    let mut a = app();
    let canvas_before = a.studio.instruments().len();
    let _ = a.update(Message::AddRollTrack);
    let rolls = a.studio.roll_tracks();
    assert_eq!(rolls.len(), 1);
    let t = rolls[0].track;
    assert!(a.settings_of(t).roll);
    assert_eq!(a.studio.instruments().len(), canvas_before, "not one of the canvas' instruments");
    assert_eq!(a.studio.synth, t, "it is edited");
    assert_eq!(a.view.tab, crate::model::mix::Channel::Roll(t.0));
    assert_eq!(a.studio.engine.session().track(t).unwrap().name, "keys");
    let _ = a.update(Message::Undo);
    assert!(a.studio.roll_tracks().is_empty());
    assert!(a.studio.engine.session().track(t).is_none());
    assert_ne!(a.studio.synth, t);
    let _ = a.update(Message::Redo);
    assert_eq!(a.studio.roll_tracks().len(), 1, "redo brings it back, its kind and all");
    assert_eq!(a.studio.instruments().len(), canvas_before);
}

#[test]
fn notes_are_drawn_given_a_velocity_deleted_and_undone_in_the_lane() {
    let (mut a, t) = with_roll();
    a.view.tool = crate::state::Tool::Draw;
    let p = at(&a, t, 45, 0);
    lane(&mut a, t, RollInput::Press { at: p, shift: false });
    lane(&mut a, t, RollInput::Release { at: p });
    let drawn = notes_of(&a, t);
    assert_eq!(drawn.len(), 1);
    assert_eq!((drawn[0].pitch, drawn[0].start), (45, 0));
    assert_eq!(a.view.focus, crate::state::Focus::Roll);
    // The canvas' instruments have no hand notes from it.
    for i in a.studio.instruments() {
        assert!(a.studio.notes_of(i.clip).is_empty());
    }
    // Velocity: alt-drag up.
    lane(&mut a, t, RollInput::VelocityPress { at: p });
    lane(&mut a, t, RollInput::Drag { at: Point::new(p.x, p.y - 20.0), shift: false });
    lane(&mut a, t, RollInput::Release { at: p });
    let clip = a.studio.roll_tracks()[0].clip;
    assert_eq!(a.studio.hand_notes_of(clip)[0].1, 115);
    let _ = a.update(Message::Undo);
    assert_eq!(a.studio.hand_notes_of(clip)[0].1, crate::studio::VELOCITY, "one undo step");
    // Delete with the keys.
    let _ = a.update(Message::SelectAll);
    let _ = a.update(Message::DeleteSelection);
    assert!(notes_of(&a, t).is_empty());
    let _ = a.update(Message::Undo);
    assert_eq!(notes_of(&a, t).len(), 1);
}

#[test]
fn the_lanes_controls_and_wheel_move_its_rows_not_the_document() {
    let (mut a, t) = with_roll();
    let rev = a.studio.engine.revision;
    let v0 = a.roll_view_of(t);
    lane(&mut a, t, RollInput::Control(LaneControl::OctaveUp));
    let v1 = a.roll_view_of(t);
    assert!((v0.0 - v1.0 - 12.0 * v0.1).abs() < 0.01, "an octave up");
    lane(&mut a, t, RollInput::Control(LaneControl::ZoomIn));
    assert!(a.roll_view_of(t).1 > v1.1);
    lane(&mut a, t, RollInput::Wheel { at: Point::new(200.0, 50.0), dx: 0.0, dy: 30.0, zoom: false });
    lane(&mut a, t, RollInput::Control(LaneControl::Fit));
    assert_eq!(a.roll_view_of(t), default_view(a.effective(t).root, LANE_H), "fit without notes: the default");
    assert_eq!(a.studio.engine.revision, rev, "never an undo step");
}

#[test]
fn the_kind_and_view_are_kept_with_the_project() {
    let dir = crate::tempdir::TempDir::new("tangents-rolls");
    let store = Store::new(dir.to_path_buf());
    let (studio, projects, _) = Projects::boot(Some(store.clone()));
    let mut a = Tangents::with(studio, projects);
    let _ = a.update(Message::AddRollTrack);
    let t = a.studio.roll_tracks()[0].track;
    lane(&mut a, t, RollInput::Control(LaneControl::OctaveDown));
    let v = a.roll_view_of(t);
    let r = a.projects.save(&mut a.studio);
    assert!(r.is_ok(), "{r:?}");
    let (studio, projects, _) = Projects::boot(Some(store));
    let b = Tangents::with(studio, projects);
    assert_eq!(b.studio.roll_tracks().iter().map(|i| i.track).collect::<Vec<_>>(), vec![t]);
    assert_eq!(b.roll_view_of(t), v);
    assert!(!b.studio.instruments().iter().any(|i| i.track == t));
}

/// Old projects (no kinds) open as they were, on the canvas (the piano roll view is not offered).
#[test]
fn old_projects_open_on_the_canvas() {
    let (studio, projects, _) = Projects::boot(None);
    let a = Tangents::with(studio, projects);
    assert!(a.studio.roll_tracks().is_empty());
    assert_eq!(a.view.editor, crate::state::Editor::Canvas);
}

/// A canvas instrument's drawn notes (no longer shown there) move to a new piano roll
/// instrument with the same instrument: one undo step.
#[test]
fn drawn_notes_move_from_a_canvas_instrument_to_a_piano_roll_track() {
    let mut a = app();
    let src = a.studio.synth;
    let n = NoteKey { pitch: 50, start: 0, length: 480 };
    a.studio.action("hand", |s, k| s.add_note(k, &n)).unwrap();
    let _ = a.update(Message::Tick(std::time::Instant::now()));
    assert!(a.hand_notes_line().is_some());
    let _ = a.update(Message::MoveHandNotes(src.0));
    let rolls = a.studio.roll_tracks();
    assert_eq!(rolls.len(), 1);
    let copy = rolls[0].track;
    assert_eq!(a.studio.notes_of(rolls[0].clip), vec![n]);
    assert_eq!(a.studio.instrument(copy), a.studio.instrument(src));
    let inst = a.studio.instruments().into_iter().find(|i| i.track == src).unwrap();
    assert!(a.studio.notes_of(inst.clip).is_empty());
    assert!(a.studio.rendered_notes_of(rolls[0].clip).is_empty(), "no shape notes come along");
    let _ = a.update(Message::Undo);
    assert!(a.studio.roll_tracks().is_empty());
    let inst = a.studio.instruments().into_iter().find(|i| i.track == src).unwrap();
    assert_eq!(a.studio.notes_of(inst.clip), vec![n]);
}
