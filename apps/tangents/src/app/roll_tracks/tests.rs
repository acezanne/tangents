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

/// On the canvas's screen the canvas tool is the lanes' too: the brush draws, select drags a
/// marquee that selects (and never draws), whatever the piano roll editor's own tool was.
#[test]
fn on_the_canvas_screen_the_select_tool_marquees_in_a_lane_and_draws_nothing() {
    let (mut a, t) = with_roll();
    a.set_editor(crate::state::Editor::Canvas);
    a.view.tool = crate::state::Tool::Draw;
    let _ = a.update(Message::SetCanvasTool(crate::state::CanvasTool::Brush));
    let p = at(&a, t, 45, 0);
    lane(&mut a, t, RollInput::Press { at: p, shift: false });
    lane(&mut a, t, RollInput::Release { at: p });
    let drawn = notes_of(&a, t);
    assert_eq!(drawn.len(), 1, "the brush draws");
    let _ = a.update(Message::SetCanvasTool(crate::state::CanvasTool::Select));
    a.view.selection.clear();
    // From empty space above and after the note, across it.
    let bar = a.studio.ticks_per_bar();
    let from = at(&a, t, 48, bar);
    let to = Point::new(p.x - 1.0, at(&a, t, 43, 0).y);
    lane(&mut a, t, RollInput::Press { at: from, shift: false });
    assert!(a.drag.as_ref().and_then(crate::app::roll::Drag::marquee).is_some(), "a marquee");
    lane(&mut a, t, RollInput::Drag { at: to, shift: false });
    lane(&mut a, t, RollInput::Release { at: to });
    assert_eq!(notes_of(&a, t), drawn, "nothing drawn");
    assert_eq!(a.view.selection, drawn, "the note selected");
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
    lane(&mut a, t, RollInput::Wheel { at: Point::new(200.0, 50.0), dx: 0.0, dy: 30.0, zoom: false, lines: false });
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

#[test]
fn snap_to_scale_sounds_the_notes_on_the_scale_without_changing_them() {
    let (mut a, t) = with_roll();
    let clip = a.studio.roll_tracks()[0].clip;
    let q = a.studio.ticks_per_beat();
    let k = |start, pitch| (NoteKey { pitch, start, length: q }, 100);
    a.studio.action("notes", |s, key| s.add_hand_notes(key, clip, &[k(0, 61), k(q, 64)])).unwrap();
    let _ = a.update(Message::SetRoot(0));
    let _ = a.update(Message::SetMode("major".into()));
    let written = notes_of(&a, t);
    assert_eq!(a.chords.maps.map(t, 61, false, None), 61, "off: as written");
    let undo = a.studio.engine.undo_history().len();
    let _ = a.update(Message::OnRoll(t.0, RollMsg::Snap));
    assert!(a.settings_of(t).snap);
    assert_eq!(a.studio.engine.undo_history().len(), undo + 1, "an undo step");
    assert_eq!(notes_of(&a, t), written, "the notes stay as written");
    assert_eq!(a.chords.maps.map(t, 61, false, None), 60, "c# sounds as c (ties go down)");
    assert_eq!(a.chords.maps.map(t, 64, true, None), 64);
    assert!(a.chords.maps.live_map(t).is_some_and(|m| m[66] == 65), "live input plays through it");
    // The lane: a ghost where the note sounds; the labels and extract hear the same.
    assert_eq!(a.sounding_notes(t, &written).iter().map(|n| n.pitch).collect::<Vec<_>>(), [60, 64]);
    // A key change snaps again: d major has c#.
    let _ = a.update(Message::SetRoot(2));
    assert_eq!(a.chords.maps.map(t, 61, false, None), 61);
    assert_eq!(a.chords.maps.map(t, 60, false, None), 59, "c between b and c#: down");
    // Its own scale overrides the project's.
    a.set_override(t, crate::app::settings::Ov::Mode(Some("minor pentatonic".into())));
    assert_eq!(a.chords.maps.map(t, 64, false, None), 65, "d f g a c: e is nearer f");
    let _ = a.update(Message::Undo);
    let _ = a.update(Message::Undo);
    let _ = a.update(Message::Undo);
    assert!(!a.settings_of(t).snap, "undo turns it off");
    assert_eq!(a.chords.maps.map(t, 61, false, None), 61, "and it sounds as written again");
    assert!(a.chords.maps.live_map(t).is_none());
}

#[test]
fn drawing_with_snap_lands_on_the_scale() {
    let (mut a, t) = with_roll();
    let _ = a.update(Message::SetRoot(0));
    let _ = a.update(Message::SetMode("major".into()));
    let _ = a.update(Message::OnRoll(t.0, RollMsg::Snap));
    a.view.tool = crate::state::Tool::Draw;
    let p = at(&a, t, 42, 0);
    lane(&mut a, t, RollInput::Press { at: p, shift: false });
    lane(&mut a, t, RollInput::Release { at: p });
    assert_eq!(notes_of(&a, t).iter().map(|n| n.pitch).collect::<Vec<_>>(), [41], "f# drawn as f");
}

#[test]
fn the_live_display_names_what_is_held_and_offers_its_key() {
    let (mut a, t) = with_roll();
    let _ = a.update(Message::SetRoot(0));
    let ch = a.studio.audition_channel(t);
    a.audition.key_down(ch, 40, 100);
    a.roll_live_tick();
    assert_eq!(a.rolls_ui.live.pitches, [40]);
    assert_eq!(crate::model::harmony::held_words(&a.rolls_ui.live.pitches, false).as_deref(), Some("e2"));
    // Not the key's root: the button sets it, one undo step.
    let undo = a.studio.engine.undo_history().len();
    let _ = a.update(Message::SetRoot(40 % 12));
    assert_eq!(a.studio.key().0, 4);
    assert_eq!(a.studio.engine.undo_history().len(), undo + 1);
    let _ = a.update(Message::Undo);
    assert_eq!(a.studio.key().0, 0);
    // A chord.
    a.audition.key_down(ch, 45, 100);
    a.audition.key_down(ch, 48, 100);
    a.roll_live_tick();
    assert_eq!(crate::model::harmony::held_words(&a.rolls_ui.live.pitches, false).as_deref(), Some("am/e"));
    // Let go: it lingers a moment, then clears.
    for p in [40, 45, 48] {
        a.audition.key_up(ch, p);
    }
    a.roll_live_tick();
    assert_eq!(a.rolls_ui.live.pitches.len(), 3);
    assert!(a.rolls_ui.live.gone.is_some());
    a.rolls_ui.live.gone = Some(std::time::Instant::now() - LINGER);
    a.roll_live_tick();
    assert!(a.rolls_ui.live.pitches.is_empty());
    // Another track's channel is not this track's input.
    a.audition.key_down(ch % 16 + 1, 50, 100);
    a.roll_live_tick();
    assert!(a.rolls_ui.live.pitches.is_empty());
    // Snapping, it shows what sounds.
    let _ = a.update(Message::OnRoll(t.0, RollMsg::Snap));
    a.audition.key_down(ch, 42, 100);
    a.roll_live_tick();
    assert_eq!(a.rolls_ui.live.pitches, [41]);
    assert_eq!(a.rolls_ui.live.keys, [42], "and the key it came from");
}

#[test]
fn snapped_pitches_become_one_where_they_meet() {
    let m = crate::model::harmony::snap_map(0, "major");
    let n = |start, length, pitch| (NoteKey { pitch, start, length }, 90);
    let got = snapped_pitches([n(0, 100, 60), n(50, 100, 61), n(200, 10, 61)], &m);
    assert_eq!(got, [(NoteKey { pitch: 60, start: 0, length: 150 }, 90), (NoteKey { pitch: 60, start: 200, length: 10 }, 90)]);
}

/// A project with two piano roll tracks, opened from the store (as from the welcome screen):
/// each lane has its own canvas layers from the first frame. Lanes drawing one shared layer in
/// the same frame make iced reuse one text cache at two versions, and wgpu aborts the app
/// ("StagingBelt staging buffer is still mapped").
#[test]
fn a_reopened_project_gives_every_piano_roll_lane_its_own_layers() {
    let dir = crate::tempdir::TempDir::new("tangents-reopen-rolls");
    let store = crate::model::project::Store::new(dir.to_path_buf());
    let (studio, projects, _) = crate::app::projects::Projects::boot(Some(store));
    let mut a = crate::app::Tangents::with(studio, projects);
    a.dialogs = false;
    let _ = a.update(Message::AddRollTrack);
    let _ = a.update(Message::AddRollTrack);
    let id = a.projects.meta.id.clone();
    a.projects.save(&mut a.studio).unwrap();
    a.new_project();
    let _ = a.update(Message::OpenProject(id.clone()));
    assert_eq!(a.projects.meta.id, id);
    let rolls: Vec<u64> = a.studio.roll_tracks().iter().map(|i| i.track.0).collect();
    assert_eq!(rolls.len(), 2);
    for t in &rolls {
        assert!(a.rolls_ui.has_caches(*t), "lane {t} has layers of its own");
    }
}

/// C major, a C chord's V (G B D) chosen; the roll's notes C4 and E4 a beat each.
fn with_chord() -> (Tangents, TrackId) {
    let (mut a, t) = with_roll();
    let clip = a.studio.roll_tracks()[0].clip;
    let q = a.studio.ticks_per_beat();
    let k = |start, pitch| (NoteKey { pitch, start, length: q }, 100);
    a.studio.action("notes", |s, key| s.add_hand_notes(key, clip, &[k(0, 60), k(q, 64)])).unwrap();
    let _ = a.update(Message::SetRoot(0));
    let _ = a.update(Message::SetMode("major".into()));
    let _ = a.update(Message::Chords(crate::app::chords::ChordMsg::Pick(Some((4, crate::model::chords::Kind::Triad)))));
    (a, t)
}

#[test]
fn a_new_piano_roll_instrument_follows_the_chords_as_a_canvas_instrument_does() {
    use crate::app::chords::ChordMsg;
    use crate::model::chords::Role;
    let (mut a, t) = with_chord();
    assert!(a.settings_of(t).roll_chords && a.settings_of(t).chord_role.is_none(), "follows by default, nothing of its own");
    assert_eq!(a.chord_role_of(t), Role::Follow);
    // As the canvas lead in `chords`: C and E snap to the chord's B and D.
    assert_eq!((a.chords.maps.map(t, 60, false, None), a.chords.maps.map(t, 64, false, None)), (59, 62));
    // The lane shows where they sound, faintly, beside the notes as written.
    let written = notes_of(&a, t);
    assert_eq!(a.sounding_notes(t, &written).iter().map(|n| n.pitch).collect::<Vec<_>>(), [59, 62]);
    // Keys played live are not moved to it.
    assert!(a.chords.maps.live_map(t).is_none());
    // Its role, an undo step: ignore, then root only; undo, back.
    let _ = a.update(Message::Chords(ChordMsg::Role(t.0, Role::Ignore)));
    assert_eq!(a.settings_of(t).chord_role, Some(Role::Ignore));
    assert_eq!(a.chords.maps.map(t, 64, false, None), 64);
    assert!(a.sounding_notes(t, &written).iter().map(|n| n.pitch).eq([60, 64]));
    let _ = a.update(Message::Chords(ChordMsg::Role(t.0, Role::Root)));
    assert_eq!(a.chords.maps.map(t, 64, false, None) % 12, 7, "the chord's bass tone, g");
    let _ = a.update(Message::Undo);
    let _ = a.update(Message::Undo);
    assert_eq!(a.chords.maps.map(t, 64, false, None), 62, "following again");
    // With snap to scale too: snapped first, then to the chord (c# to c, then to b).
    let _ = a.update(Message::OnRoll(t.0, RollMsg::Snap));
    assert_eq!(a.chords.maps.map(t, 61, false, None), 59);
    // The chord off: as written (snapped).
    let _ = a.update(Message::Chords(ChordMsg::Pick(None)));
    assert_eq!((a.chords.maps.map(t, 64, false, None), a.chords.maps.map(t, 61, false, None)), (64, 60));
}

#[test]
fn an_old_projects_piano_roll_instrument_ignores_the_chords_until_told_to_follow() {
    use crate::app::chords::ChordMsg;
    use crate::model::chords::Role;
    let (mut a, t) = with_chord();
    // As an older project has it: no `roll_chords`.
    let mut all = a.projects.meta.tracks.clone();
    let mut s = crate::model::settings::of(&all, t.0);
    s.roll_chords = false;
    crate::model::settings::put(&mut all, t.0, s);
    a.projects.set_tracks(all);
    a.apply_chords(false);
    assert_eq!(a.chord_role_of(t), Role::Ignore);
    assert_eq!(a.chords.maps.map(t, 64, false, None), 64, "it sounds as it did");
    // Following, by hand: its own role.
    let _ = a.update(Message::Chords(ChordMsg::Role(t.0, Role::Follow)));
    assert_eq!(a.settings_of(t).chord_role, Some(Role::Follow));
    assert_eq!(a.chords.maps.map(t, 64, false, None), 62);
}

#[test]
fn the_chord_role_is_kept_with_the_project_and_old_files_read_as_ignoring() {
    let text = serde_json::to_string(&crate::model::settings::TrackSettings { roll: true, roll_chords: true, ..Default::default() }).unwrap();
    assert_eq!(text, r#"{"roll":true,"roll_chords":true}"#);
    let old: crate::model::settings::TrackSettings = serde_json::from_str(r#"{"roll":true}"#).unwrap();
    assert!(!old.roll_chords);
    let dir = crate::tempdir::TempDir::new("tangents-roll-chords");
    let store = Store::new(dir.to_path_buf());
    let (studio, projects, _) = Projects::boot(Some(store.clone()));
    let mut a = Tangents::with(studio, projects);
    let _ = a.update(Message::AddRollTrack);
    let t = a.studio.roll_tracks()[0].track;
    let _ = a.update(Message::Chords(crate::app::chords::ChordMsg::Role(t.0, crate::model::chords::Role::Root)));
    assert!(a.projects.save(&mut a.studio).is_ok());
    let (studio, projects, _) = Projects::boot(Some(store));
    let b = Tangents::with(studio, projects);
    assert!(b.settings_of(t).roll_chords);
    assert_eq!(b.chord_role_of(t), crate::model::chords::Role::Root);
}

/// A project as the owner had it: "synth", a piano roll instrument "keys" with notes drawn in
/// it, then a canvas instrument "synth 2" after it in the session, its shapes rendered. Saved.
/// Returns the app, keys and synth 2.
fn keys_before_synth_2(store: &Store) -> (Tangents, crate::studio::Inst, crate::studio::Inst) {
    use crate::model::shapes::{Anchor, Pt, Shape};
    let (studio, projects, _) = Projects::boot(Some(store.clone()));
    let mut a = Tangents::with(studio, projects);
    a.dialogs = false;
    let _ = a.update(Message::AddRollTrack);
    let keys = a.studio.roll_tracks()[0];
    for (pitch, start) in [(36u8, 0i64), (43, 960)] {
        let n = NoteKey { pitch, start, length: 480 };
        a.studio.action("hand", |s, k| s.add_note(k, &n)).unwrap();
    }
    let _ = a.update(Message::SetEditor(crate::state::Editor::Canvas));
    let _ = a.update(Message::AddInstrument);
    let line = |inst: usize, d: f64| Shape::new(inst, vec![Anchor::corner(Pt::new(0.0, d)), Anchor::corner(Pt::new(2.0, d))]);
    a.edit_shapes("setup", vec![line(0, 0.0), line(1, 2.0)]);
    let all = a.studio.instruments();
    assert_eq!(all.len(), 2, "keys is not one of the canvas' instruments");
    let synth_2 = all[1];
    let order: Vec<u64> = a.studio.engine.session().tracks.iter().map(|t| t.id.0).collect();
    let at = |t: TrackId| order.iter().position(|x| *x == t.0).unwrap();
    assert!(at(keys.track) < at(synth_2.track), "keys comes first in the session");
    assert!(!a.studio.rendered_notes_of(synth_2.clip).is_empty(), "synth 2's shape renders");
    assert!(a.studio.rendered_notes_of(keys.clip).is_empty());
    a.projects.save(&mut a.studio).unwrap();
    (a, keys, synth_2)
}

/// Opening such a project rendered the second canvas instrument's shapes into keys (it counted
/// as a canvas instrument until the app read the kinds) and took them from synth 2: keys then
/// played the shapes' notes for good.
#[test]
fn opening_a_project_renders_no_shape_into_a_piano_roll_instrument() {
    let dir = crate::tempdir::TempDir::new("tangents-rolls-open-render");
    let store = Store::new(dir.to_path_buf());
    let (a, keys, synth_2) = keys_before_synth_2(&store);
    let hand = a.studio.hand_notes_of(keys.clip);
    let shaped = a.studio.rendered_notes_of(synth_2.clip);
    let (b, _) = Projects::load(&store, &a.projects.meta.id).unwrap();
    assert!(b.rendered_notes_of(keys.clip).is_empty(), "no shape notes in keys");
    assert_eq!(b.hand_notes_of(keys.clip), hand);
    assert_eq!(b.rendered_notes_of(synth_2.clip), shaped, "synth 2 keeps its shapes' notes");
    assert!(!b.engine.can_undo(), "nothing needed repairing");
    // As the app opens it.
    let (studio, projects, _) = Projects::boot(Some(store));
    let c = Tangents::with(studio, projects);
    assert!(c.studio.rendered_notes_of(keys.clip).is_empty());
    assert_eq!(c.studio.rendered_notes_of(synth_2.clip), shaped);
}

/// A project an older tangents spoiled that way: the shapes' notes in keys go when it is opened
/// (before its history goes on), keys' drawn notes and synth 2's shape notes stay; and in an
/// app holding one (an undo back to such a step), the next render takes them out.
#[test]
fn shape_notes_in_a_piano_roll_instrument_go_on_opening_and_on_the_next_render() {
    let dir = crate::tempdir::TempDir::new("tangents-rolls-repair");
    let store = Store::new(dir.to_path_buf());
    let (mut a, keys, synth_2) = keys_before_synth_2(&store);
    let hand = a.studio.hand_notes_of(keys.clip);
    let shaped = a.studio.rendered_notes_of(synth_2.clip);
    // What the older opening did: the shapes rendered with keys taken for a canvas instrument.
    let want = crate::app::canvas::render_for(&a.studio, &a.canvas.shapes, a.view.grid, &a.projects.meta.tracks);
    let rolls = std::mem::take(&mut a.studio.rolls);
    a.studio.action("spoil", |s, k| s.replace_rendered(k, &want)).unwrap();
    a.studio.rolls = rolls;
    let stray = a.studio.rendered_notes_of(keys.clip);
    assert!(!stray.is_empty(), "keys holds shape notes");
    assert!(a.studio.rolls_hold_rendered());
    a.projects.save(&mut a.studio).unwrap();

    let (b, _) = Projects::load(&store, &a.projects.meta.id).unwrap();
    assert!(b.rendered_notes_of(keys.clip).is_empty(), "the shape notes left keys");
    assert_eq!(b.hand_notes_of(keys.clip), hand, "keys' drawn notes stay");
    assert_eq!(b.rendered_notes_of(synth_2.clip), shaped, "synth 2 has its shape notes");
    assert!(!b.engine.can_undo(), "the repair is where the history starts");

    // In the app: a canvas edit renders, and takes them out in the same undo step.
    a.edit_shapes("again", a.canvas.shapes.clone());
    assert!(a.studio.rendered_notes_of(keys.clip).is_empty());
    assert_eq!(a.studio.hand_notes_of(keys.clip), hand);
    assert_eq!(a.studio.rendered_notes_of(synth_2.clip), shaped);
    let _ = a.update(Message::Undo);
    assert_eq!(a.studio.rendered_notes_of(keys.clip), stray, "an undo brings the step back as it was");
}

/// C for two beats then Am7 for two in lane `t`.
fn c_then_am7(a: &mut Tangents, t: TrackId) {
    let clip = a.studio.roll_tracks().into_iter().find(|i| i.track == t).unwrap().clip;
    let q = a.studio.ticks_per_beat();
    let notes: Vec<_> = [(0, &[48u8, 52, 55][..]), (2, &[57, 60, 64, 67][..])]
        .iter()
        .flat_map(|(at, ps)| ps.iter().map(move |p| (NoteKey { pitch: *p, start: at * q, length: 2 * q }, 100)))
        .collect();
    let r = a.studio.action("notes", |s, k| s.add_hand_notes(k, clip, &notes));
    a.report(r);
}

#[test]
fn the_recognised_chords_are_blocks_and_one_not_kept_offers_its_plus() {
    use crate::app::chord_panel::PanelMsg;
    use crate::app::chords::ChordMsg;
    use crate::model::chords::{Abs, Kind};
    let (mut a, t) = with_roll();
    let _ = a.update(Message::SetRoot(0));
    let _ = a.update(Message::SetMode("major".into()));
    c_then_am7(&mut a, t);
    let c = Abs { root: 0, kind: Kind::Triad, stack: vec![0, 4, 7], implied: None };
    let am7 = Abs { root: 9, kind: Kind::Seventh, stack: vec![0, 3, 7, 10], implied: None };
    let _ = a.update(Message::Chords(ChordMsg::Panel(PanelMsg::Add(c.clone()))));
    let notes = notes_of(&a, t);
    let strip = a.strip_of(t, &notes, false);
    let shown: Vec<_> = strip.chords.iter().map(|c| (c.words.as_str(), c.abs.clone(), c.kept)).collect();
    assert_eq!(shown, vec![("C", Some(c.clone()), true), ("Am7", Some(am7.clone()), false)], "as the lane names them");
    // One block each, over its stretch, apart and inside the strip.
    let w = a.view.block(a.studio.total_ticks()).width();
    let blocks = strip.blocks(w, STRIP_H);
    assert_eq!(blocks.len(), 2);
    let (r0, r1) = (blocks[0].1, blocks[1].1);
    assert!(r0.x + r0.width <= r1.x && r0.y >= 0.0 && r0.y + r0.height <= STRIP_H);
    assert!((r0.x - a.view.vp.x_of(0)).abs() < 2.0 && (r1.x - a.view.vp.x_of(2 * a.studio.ticks_per_beat())).abs() < 2.0);
    // The "+" at the right end of the one the scratchpad lacks; none on the one it has.
    let size = iced::Size::new(w, STRIP_H);
    let plus = Strip::add_box(r1);
    assert!(plus.x + plus.width <= r1.x + r1.width + 0.01 && plus.x > r1.x);
    assert_eq!(strip.addable_at(plus.center(), size).map(|b| b.0), Some(1));
    assert_eq!(strip.addable_at(Strip::add_box(r0).center(), size), None, "kept: no button");
    // Pressed: added at the end, one undo step.
    let _ = a.update(Message::Chords(ChordMsg::Panel(PanelMsg::Add(am7.clone()))));
    assert_eq!(a.projects.meta.scratchpad, vec![c.clone(), am7.clone()]);
    assert!(a.strip_of(t, &notes, false).chords.iter().all(|c| c.kept), "now both kept");
    let _ = a.update(Message::Undo);
    assert_eq!(a.projects.meta.scratchpad, vec![c]);
}

#[test]
fn a_kept_view_from_when_pitch_119_was_the_top_row_shows_the_same_rows() {
    let (mut a, t) = with_roll();
    let mut tracks = a.projects.meta.tracks.clone();
    let mut s = settings::of(&tracks, t.0);
    s.roll_view = Some((242.0, 4.0));
    settings::put(&mut tracks, t.0, s);
    a.projects.set_tracks(tracks);
    let v = a.roll_view_of(t);
    // Its top row was 119 - floor(242 / 4), its bottom one 119 - floor((242 + 189) / 4).
    assert_eq!(shown(v, LANE_H), (12, 59));
    a.set_roll_view(t, v);
    assert_eq!(a.settings_of(t).roll_view, Some((242.0, 4.0)), "and is kept as it was");
}

#[test]
fn a_lane_reaches_the_lowest_and_the_highest_notes_there_are() {
    let (mut a, t) = with_roll();
    a.set_roll_view(t, (0.0, 10.0));
    assert_eq!(shown(a.roll_view_of(t), LANE_H).1, 127);
    a.set_roll_view(t, (f32::MAX, 10.0));
    assert_eq!(shown(a.roll_view_of(t), LANE_H).0, 0);
    // The places along a plate's near edge are the notes under 12.
    let clip = a.studio.roll_tracks()[0].clip;
    let notes: Vec<(NoteKey, u8)> = [0u8, 11].map(|pitch| (NoteKey { pitch, start: 0, length: 120 }, 100)).to_vec();
    let r = a.studio.action("t", |s, k| s.add_knocks(k, clip, &notes));
    a.report(r);
    lane(&mut a, t, RollInput::Control(LaneControl::Fit));
    let (bottom, top) = shown(a.roll_view_of(t), LANE_H);
    assert!(bottom <= 0 && top >= 11, "{bottom}..={top}");
}
