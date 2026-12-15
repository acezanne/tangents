//! Tests of "split off to a new track": the canvas' shapes and the piano roll's notes.

use super::*;
use crate::app::context::CtxMsg;
use crate::model::matrix::{Source, Target, What};
use crate::model::notes::NoteKey;
use crate::model::shape_xf::Field;
use crate::state::Editor;

fn split(a: &mut Tangents, shapes: bool) {
    let _ = a.update(Message::Ctx(CtxMsg::SplitOff(shapes)));
}

/// The instrument, effects, strip, sends and automation of a track as the session has them.
fn sound_side(a: &Tangents, t: TrackId) -> String {
    let tr = a.studio.engine.session().track(t).unwrap();
    format!("{:?}\n{:?}\n{:?}", tr.instrument, tr.mixer, tr.automation)
}

/// Every instrument's rendered notes, as a sorted multiset (which instrument aside).
fn all_rendered(a: &Tangents) -> Vec<NoteKey> {
    let mut v: Vec<NoteKey> = a.studio.rendered().into_iter().map(|r| r.key).collect();
    v.sort_by_key(|n| (n.start, n.pitch, n.length));
    v
}

fn bounce(a: &mut Tangents) -> Vec<Vec<f32>> {
    let path = crate::tempdir::TempFile::new("tangents-split", "b.wav");
    a.studio.bounce(&path).unwrap();
    crate::recording::read_wav(&path).unwrap().0
}

/// Two instruments on the canvas: the first with four shapes (the last two a group, the third
/// with a transform automated), a hand-drawn note, a worked-on strip and chain; the second one
/// shape.
fn canvas() -> (Tangents, TrackId) {
    let mut a = app();
    let _ = a.update(Message::SetEditor(Editor::Canvas));
    let _ = a.update(Message::AddInstrument);
    let _ = a.update(Message::Mix(MixMsg::Tab(Channel::Inst(0))));
    let src = a.studio.synth;
    let grouped = |inst, d| Shape { group: vec![7], ..shape(inst, d) };
    a.edit_shapes("draw", vec![shape(0, 2.0), shape(1, 5.0), grouped(0, 4.0), grouped(0, 6.0)]);
    let id = a.canvas.shapes[2].id;
    let mut m = a.projects.meta.matrix.clone();
    let c = m.add_curve();
    m.add_row(Source::Curve { id: c }, vec![Target { track: 0, what: What::ShapeXf { shape: id, field: Field::Dy } }]).unwrap();
    a.projects.set_matrix(m);
    a.edit_shapes("mark", a.canvas.shapes.clone());
    a.studio.action("note", |s, k| s.add_note(k, &NoteKey { pitch: 72, start: 480, length: 240 })).unwrap();
    (a, src)
}

#[test]
fn shapes_split_off_to_a_copy_that_holds_only_them() {
    let (mut a, src) = canvas();
    mixed(&mut a, Channel::Inst(0), src);
    let settings_before = settings::of(&a.projects.meta.tracks, src.0);
    let rendered = all_rendered(&a);
    let ids: Vec<u64> = a.canvas.shapes.iter().map(|s| s.id).collect();
    a.view.shape_sel = vec![2, 3];
    split(&mut a, true);
    assert!(a.status.is_none(), "{:?}", a.status);
    let insts: Vec<TrackId> = a.studio.instruments().iter().map(|i| i.track).collect();
    assert_eq!(insts.len(), 3);
    let copy = insts[1];
    assert_eq!(insts[0], src);
    assert_eq!(a.studio.engine.session().track(copy).unwrap().name, "synth copy", "named as a duplicate");
    // Instrument, effects, strip, sends, automation lanes and settings as the original's.
    assert_eq!(sound_side(&a, copy), sound_side(&a, src));
    assert_eq!(settings::of(&a.projects.meta.tracks, copy.0), settings_before);
    // The shapes moved, not copied: their ids, group and automation kept.
    assert_eq!(a.canvas.shapes.iter().map(|s| s.inst).collect::<Vec<_>>(), vec![0, 2, 1, 1]);
    assert_eq!(a.canvas.shapes.iter().map(|s| s.id).collect::<Vec<_>>(), ids);
    assert_eq!((a.canvas.shapes[2].group.clone(), a.canvas.shapes[3].group.clone()), (vec![7], vec![7]));
    let on = |id: u64| a.projects.meta.matrix.rows.iter().any(|r| r.targets.iter().any(|l| matches!(l.target.what, What::ShapeXf { shape, .. } if shape == id)));
    assert!(on(ids[2]), "the moved shape's automation goes with it");
    assert_eq!(a.projects.meta.matrix.rows.len(), 1, "and is not copied");
    // What plays: the same notes, now on two instruments; the hand note stays.
    assert_eq!(all_rendered(&a), rendered);
    assert!(a.studio.rendered().iter().any(|r| r.inst == 1) && a.studio.rendered().iter().any(|r| r.inst == 0));
    let hand = |a: &Tangents, t: TrackId| a.studio.instruments().iter().find(|i| i.track == t).map(|i| a.studio.hand_notes_of(i.clip).len());
    assert_eq!((hand(&a, src), hand(&a, copy)), (Some(1), Some(0)));
    // The copy active, the moved shapes selected.
    assert_eq!((a.tab(), a.studio.synth), (Channel::Inst(1), copy));
    assert_eq!(a.view.shape_sel, vec![2, 3]);
    // One undo step.
    let _ = a.update(Message::Undo);
    assert_eq!(a.studio.instruments().len(), 2);
    assert_eq!(a.canvas.shapes.iter().map(|s| s.inst).collect::<Vec<_>>(), vec![0, 1, 0, 0]);
    assert_eq!(all_rendered(&a), rendered);
    assert_eq!(hand(&a, src), Some(1));
}

/// Without effects that bend the sum (a saturator on two halves is not one on the whole), the
/// mix is the same: two synths play what one did.
#[test]
fn a_split_sounds_as_before() {
    let (mut a, _) = canvas();
    let before = bounce(&mut a);
    a.view.shape_sel = vec![2, 3];
    split(&mut a, true);
    let after = bounce(&mut a);
    assert_eq!(before.len(), after.len());
    let peak = before[0].iter().fold(0.0_f32, |m, v| m.max(v.abs()));
    assert!(peak > 1e-3, "heard");
    let diff = before.iter().zip(&after).flat_map(|(x, y)| x.iter().zip(y).map(|(p, q)| (p - q).abs())).fold(0.0_f32, f32::max);
    assert!(diff < 1e-3 * peak.max(1.0), "the same mix within float rounding: {diff} (peak {peak})");
}

#[test]
fn notes_split_off_from_the_piano_roll_with_their_velocity() {
    let mut a = app();
    let _ = a.update(Message::SetEditor(Editor::Roll));
    let src = a.studio.synth;
    let keys = [NoteKey { pitch: 60, start: 0, length: 240 }, NoteKey { pitch: 64, start: 480, length: 240 }, NoteKey { pitch: 67, start: 960, length: 480 }];
    let clip = a.studio.synth_clip;
    a.studio.action("notes", |s, k| s.add_hand_notes(k, clip, &[(keys[0], 40), (keys[1], 90), (keys[2], 120)])).unwrap();
    a.notes = a.studio.notes();
    a.view.selection = vec![keys[1], keys[2]];
    split(&mut a, false);
    assert!(a.status.is_none(), "{:?}", a.status);
    let copy = a.studio.synth;
    assert_ne!(copy, src);
    assert_eq!(sound_side(&a, copy), sound_side(&a, src));
    let of = |a: &Tangents, t: TrackId| {
        let c = a.studio.instruments().into_iter().find(|i| i.track == t).unwrap().clip;
        let mut v = a.studio.hand_notes_of(c);
        v.sort_by_key(|(n, _)| n.start);
        v
    };
    assert_eq!(of(&a, src), vec![(keys[0], 40)]);
    assert_eq!(of(&a, copy), vec![(keys[1], 90), (keys[2], 120)]);
    let mut sel = a.view.selection.clone();
    sel.sort_by_key(|n| n.start);
    assert_eq!(sel, vec![keys[1], keys[2]], "the moved notes selected");
    let _ = a.update(Message::Undo);
    assert_eq!(a.studio.instruments().len(), 1);
    assert_eq!(of(&a, src).len(), 3);
}

#[test]
fn a_piano_roll_tracks_notes_split_off_to_its_copy() {
    let mut a = app();
    let _ = a.update(Message::AddRollTrack);
    let src = a.studio.synth;
    assert!(a.studio.is_roll_track(src));
    let keys = [NoteKey { pitch: 50, start: 0, length: 240 }, NoteKey { pitch: 55, start: 240, length: 240 }];
    let clip = a.studio.synth_clip;
    a.studio.action("notes", |s, k| s.add_hand_notes(k, clip, &[(keys[0], 70), (keys[1], 80)])).unwrap();
    a.notes = a.studio.notes();
    a.view.selection = vec![keys[0]];
    split(&mut a, false);
    let copy = a.studio.synth;
    assert!(copy != src && a.studio.is_roll_track(copy));
    let of = |a: &Tangents, t: TrackId| a.studio.hand_notes_of(a.studio.roll_tracks().into_iter().find(|i| i.track == t).unwrap().clip);
    assert_eq!((of(&a, src), of(&a, copy)), (vec![(keys[1], 80)], vec![(keys[0], 70)]));
}

#[test]
fn shapes_of_two_instruments_and_a_full_project_are_refused() {
    let (mut a, _) = canvas();
    a.view.shape_sel = vec![0, 1];
    let rev = a.studio.engine.revision;
    split(&mut a, true);
    assert!(a.status.take().is_some_and(|s| s.0.contains("more than one instrument")));
    assert_eq!(a.studio.engine.revision, rev);
    while a.studio.room_for_a_track().is_ok() {
        let _ = a.update(Message::AddInstrument);
    }
    let rev = a.studio.engine.revision;
    a.view.shape_sel = vec![2];
    split(&mut a, true);
    assert!(a.status.take().is_some_and(|s| s.0.contains("no room")));
    assert_eq!(a.studio.engine.revision, rev);
}

#[test]
fn a_split_project_opens_split() {
    let (mut a, _) = canvas();
    a.view.shape_sel = vec![2, 3];
    split(&mut a, true);
    let dir = crate::tempdir::TempDir::new("tangents-split-save");
    let path = dir.join("session.scraft");
    a.studio.save(&path).unwrap();
    let o = crate::studio::Studio::open(&path).unwrap();
    assert_eq!(o.instruments().len(), 3);
    let notes = |s: &crate::studio::Studio| s.instruments().iter().map(|i| s.rendered_notes_of(i.clip).len()).collect::<Vec<_>>();
    assert_eq!(notes(&o), notes(&a.studio));
    assert!(notes(&o)[1] > 0);
}
