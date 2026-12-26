use crate::app::block_chords::tests::{at, canvas_app, drag};
use crate::app::tips::{Item, TipMsg};
use crate::app::{Message, Tangents};
use crate::model::bars::BarStep;
use crate::model::shapes::{Anchor, Pt, Shape, smooth};
use crate::model::transform::{BoxHandle, Mods, box_handles};
use crate::state::{CanvasTool, Focus};
use crate::ui::canvas::CanvasInput;
use iced::Point;

/// A curve in bar 1 of four.
fn curve() -> Shape {
    Shape::new(0, smooth(&[Pt::new(0.0, 0.0), Pt::new(1.0, 3.0), Pt::new(2.0, 1.0)]))
}

fn app(shapes: Vec<Shape>) -> Tangents {
    let mut a = canvas_app();
    let _ = a.update(Message::SetCanvasTool(CanvasTool::Select));
    a.edit_shapes("setup", shapes);
    a.studio.reset_history();
    a.view.focus = Focus::Notes;
    a
}

/// The curve and two copies, a bar apart each; the first selected.
fn three() -> Tangents {
    let mut a = app(vec![curve()]);
    a.view.shape_sel = vec![0];
    let _ = a.update(Message::Duplicate);
    let _ = a.update(Message::Duplicate);
    a.studio.reset_history();
    a.view.shape_sel = vec![0];
    a
}

fn links(a: &Tangents) -> Vec<u64> {
    a.canvas.shapes.iter().map(|s| s.link).collect()
}

/// Whether every shape is the first one, `dt` beats on for each place.
fn in_step(a: &Tangents, dt: f64) -> bool {
    let s = &a.canvas.shapes;
    s.iter().enumerate().all(|(i, x)| crate::model::link::near(&Shape { inst: x.inst, ..s[0].shifted(dt * i as f64, 0.0) }, x))
}

fn paste_in_bar(a: &mut Tangents, bar: i64) {
    a.player.locate(a.studio.samples_at(bar * a.studio.ticks_per_bar() + 240));
    let _ = a.update(Message::Paste);
}

fn starts(a: &Tangents) -> Vec<(f64, f64)> {
    a.canvas.shapes.iter().map(|s| (s.anchors[0].at.t, s.anchors[0].at.d)).collect()
}

/// One undo takes `edit` back everywhere, one redo brings it again.
fn one_step(a: &mut Tangents, edit: impl FnOnce(&mut Tangents)) {
    let before = a.canvas.shapes.clone();
    a.studio.reset_history();
    edit(a);
    let after = a.canvas.shapes.clone();
    assert_ne!(before, after);
    assert!(before.iter().zip(&after).all(|(x, y)| x != y), "every member changed");
    let _ = a.update(Message::Undo);
    assert_eq!(a.canvas.shapes, before);
    assert!(!a.studio.engine.can_undo(), "one step");
    let _ = a.update(Message::Redo);
    assert_eq!(a.canvas.shapes, after);
    assert!(a.status.is_none(), "{:?}", a.status);
}

#[test]
fn every_way_to_duplicate_links_the_copies() {
    // Cmd d, and a copy's copy.
    assert_eq!(links(&three()), [1, 1, 1]);
    // "+": the last bar's shapes.
    let mut a = app(vec![curve().shifted(12.0, 0.0), curve()]);
    let _ = a.update(Message::Canvas(CanvasInput::Bars(BarStep::Add4)));
    assert_eq!(links(&a), [1, 0, 1, 1, 1, 1], "four copies of the last bar's");
    // "×2".
    let mut a = app(vec![curve(), curve().shifted(4.0, 2.0)]);
    let _ = a.update(Message::Canvas(CanvasInput::Bars(BarStep::Double)));
    let l = links(&a);
    assert!(l.len() == 4 && l[0] == l[2] && l[1] == l[3] && l[0] != l[1] && !l.contains(&0), "{l:?}");
    // Duplicate track.
    let mut a = app(vec![curve()]);
    a.duplicate_channel(crate::model::mix::Channel::Inst(0));
    assert_eq!((links(&a), a.canvas.shapes[1].inst), (vec![1, 1], 1));
    // Copy and paste.
    let mut a = app(vec![curve()]);
    a.view.shape_sel = vec![0];
    let _ = a.update(Message::Copy);
    paste_in_bar(&mut a, 1);
    paste_in_bar(&mut a, 2);
    assert_eq!(links(&a), [1, 1, 1]);
}

#[test]
fn a_move_moves_every_copy_live_by_the_same_and_is_one_step() {
    let mut a = three();
    let (from, half, to) = (at(&a, 1.0, 3.0), at(&a, 1.5, 4.0), at(&a, 2.0, 5.0));
    // Mid-drag they have moved already.
    let _ = a.update(Message::Canvas(CanvasInput::Press { at: from, mods: Mods { cmd: true, ..Mods::default() }, double: false }));
    let _ = a.update(Message::Canvas(CanvasInput::Drag { at: half, mods: Mods::default() }));
    let mid = starts(&a);
    assert!(mid[0] != (0.0, 0.0) && mid[1] == (mid[0].0 + 4.0, mid[0].1) && mid[2] == (mid[0].0 + 8.0, mid[0].1), "{mid:?}");
    let _ = a.update(Message::Canvas(CanvasInput::Drag { at: to, mods: Mods::default() }));
    let _ = a.update(Message::Canvas(CanvasInput::Release { at: to }));
    assert_eq!(starts(&a), [(1.0, 2.0), (5.0, 2.0), (9.0, 2.0)]);
    let _ = a.update(Message::Undo);
    assert_eq!(starts(&a), [(0.0, 0.0), (4.0, 0.0), (8.0, 0.0)]);
    assert!(!a.studio.engine.can_undo(), "one step");
    let _ = a.update(Message::Redo);
    assert_eq!(starts(&a), [(1.0, 2.0), (5.0, 2.0), (9.0, 2.0)]);
    // Off the arrangement's start: nothing is held, the copies as far as the one dragged.
    a.view.shape_sel = vec![2];
    for _ in 0..3 {
        let _ = a.update(Message::Nudge(crate::app::keys::Nudge { steps: 0, beats: -1, semitones: 0 }));
    }
    assert_eq!(starts(&a), [(-2.0, 2.0), (2.0, 2.0), (6.0, 2.0)]);
}

#[test]
fn two_copies_moved_together_do_not_move_twice() {
    let mut a = three();
    a.view.shape_sel = vec![0, 1];
    let _ = a.update(Message::Nudge(crate::app::keys::Nudge { steps: 0, beats: 1, semitones: 0 }));
    assert_eq!(starts(&a), [(1.0, 0.0), (5.0, 0.0), (9.0, 0.0)]);
}

#[test]
fn a_stretch_is_about_each_copys_own_box() {
    let mut a = three();
    one_step(&mut a, |a| {
        let r = a.canvas_view().sel_rect(&a.canvas.shapes, &[0]).unwrap();
        let top = f64::from(crate::model::canvas::KNOB_TOP);
        let (_, h) = box_handles(&r, top).into_iter().find(|x| x.0 == BoxHandle::Scale { x: 1, y: 0 }).unwrap();
        let h = Point::new(h.0 as f32, h.1 as f32);
        let beat = at(a, 1.0, 0.0).x - at(a, 0.0, 0.0).x;
        drag(a, &[h, Point::new(h.x + beat * 0.5, h.y), Point::new(h.x + beat, h.y)], Mods::default());
    });
    let spans: Vec<(f64, f64)> = a.canvas.shapes.iter().map(|s| s.bounds().map(|b| (b.0, b.1)).unwrap()).collect();
    for (i, s) in spans.iter().enumerate() {
        let t = 4.0 * i as f64;
        assert!((s.0 - t).abs() < 1e-6 && (s.1 - t - 3.0).abs() < 1e-6, "{spans:?}");
    }
}

#[test]
fn points_mirrors_settings_and_removed_notes_reach_every_copy() {
    let ctrl = Mods { ctrl: true, ..Mods::default() };
    let mut a = three();
    // An anchor of the last copy.
    a.view.shape_sel = vec![2];
    one_step(&mut a, |a| drag(a, &[at(a, 9.0, 3.0), at(a, 9.0, 4.0), at(a, 9.0, 5.0)], ctrl));
    assert_eq!(a.canvas.shapes[0].anchors[1].at, Pt::new(1.0, 5.0));
    assert!(in_step(&a, 4.0));
    a.view.anchor_sel = None;
    one_step(&mut a, |a| drop(a.update(Message::Mirror(crate::state::Axis::Time))));
    assert!(in_step(&a, 4.0));
    one_step(&mut a, |a| {
        a.tip_msg(TipMsg::Velocity(60.0));
        a.tip_msg(TipMsg::Velocity(50.0));
        a.tip_msg(TipMsg::Done);
    });
    assert!(a.canvas.shapes[0].velocity.is_some() && in_step(&a, 4.0));
    one_step(&mut a, |a| a.tip_msg(TipMsg::Pulse(crate::model::pulse::Pulse::Fixed(None))));
    one_step(&mut a, |a| assert!(a.remove_note(2, 1)));
    assert!(a.canvas.shapes[0].anchors.iter().any(|x| x.note.is_some_and(|n| n.removed)));
    assert!(in_step(&a, 4.0));
}

#[test]
fn steps_on_and_off_reach_every_copy_where_it_is() {
    let mut a = three();
    one_step(&mut a, |a| a.tip_msg(TipMsg::Steps(true)));
    assert_eq!(links(&a), [1, 1, 1]);
    let _ = a.update(Message::Nudge(crate::app::keys::Nudge { steps: 0, beats: 1, semitones: 0 }));
    one_step(&mut a, |a| a.tip_msg(TipMsg::Steps(false)));
    assert_eq!(links(&a), [1, 1, 1]);
    assert!(in_step(&a, 4.0));
    assert!((a.canvas.shapes[0].bounds().unwrap().0 - 1.0).abs() < 1e-6, "steps off where it has moved to");
}

#[test]
fn physics_tangents_are_carried_with_ids_and_rows_of_their_own() {
    let mut a = three();
    a.physics_edit("add", |m, shapes| {
        let id = m.next_id();
        shapes[1].tangents.push(crate::model::physics::Tangent::new(id, true));
    });
    let ids = |a: &Tangents| a.canvas.shapes.iter().map(|s| s.tangents.iter().map(|t| t.id).collect::<Vec<_>>()).collect::<Vec<_>>();
    let got = ids(&a);
    assert!(got.iter().all(|t| t.len() == 1) && got[0] != got[1] && got[1] != got[2] && got[0] != got[2], "{got:?}");
    let _ = a.update(Message::Nudge(crate::app::keys::Nudge { steps: 0, beats: 1, semitones: 0 }));
    assert_eq!(ids(&a), got, "kept through edits");
}

#[test]
fn deleting_leaves_the_others_linked_and_the_last_one_alone() {
    let mut a = three();
    let _ = a.update(Message::DeleteSelection);
    assert_eq!(links(&a), [1, 1]);
    assert_eq!(starts(&a), [(4.0, 0.0), (8.0, 0.0)], "nothing else happens to them");
    a.view.shape_sel = vec![0];
    let _ = a.update(Message::DeleteSelection);
    assert_eq!(links(&a), [0], "a group of one is none");
    let _ = a.update(Message::Undo);
    assert_eq!(links(&a), [1, 1]);
}

#[test]
fn the_lines_and_scissors_show_only_for_the_selected_shapes_copies() {
    let mut a = three();
    let mut all = a.canvas.shapes.clone();
    all.extend([curve().shifted(0.0, 5.0), curve().shifted(4.0, 5.0), curve().shifted(8.0, 9.0)]);
    crate::model::link::join(&mut all, 3, 4);
    a.edit_shapes("another pair and one alone", all);
    let of = |a: &Tangents| a.link_groups().iter().map(|g| g.stems.iter().map(|s| s.shape).collect::<Vec<_>>()).collect::<Vec<_>>();
    a.view.shape_sel = Vec::new();
    assert!(of(&a).is_empty(), "nothing selected");
    a.view.shape_sel = vec![5];
    assert!(of(&a).is_empty(), "one linked to nothing");
    a.view.shape_sel = vec![1];
    assert_eq!(of(&a), [vec![0, 1, 2]]);
    a.view.shape_sel = vec![1, 3];
    assert_eq!(of(&a), [vec![0, 1, 2], vec![3, 4]]);
}

#[test]
fn the_scissors_unlink_one_in_one_step_and_have_a_tip() {
    let mut a = three();
    let groups = a.link_groups();
    assert_eq!((groups.len(), groups[0].stems.len()), (1, 3));
    let p = groups[0].stems[1].scissors.unwrap();
    assert_eq!(crate::ui::links::scissors_at(&groups, p), Some(1));
    let _ = a.update(Message::Canvas(CanvasInput::UnlinkTip(Some(1))));
    let (owner, item, _) = a.tips.hover.unwrap();
    assert_eq!((item, a.tip_words(owner, item).as_deref()), (Item::Scissors(1), Some("unlink")));
    let _ = a.update(Message::Canvas(CanvasInput::Unlink(1)));
    assert_eq!(links(&a), [1, 0, 1]);
    assert!(a.tips.hover.is_none());
    // Independent now.
    let _ = a.update(Message::Nudge(crate::app::keys::Nudge { steps: 0, beats: 1, semitones: 0 }));
    assert_eq!(starts(&a), [(1.0, 0.0), (4.0, 0.0), (9.0, 0.0)]);
    let _ = a.update(Message::Undo);
    let _ = a.update(Message::Undo);
    assert_eq!(links(&a), [1, 1, 1]);
    let _ = a.update(Message::Redo);
    let _ = a.update(Message::Canvas(CanvasInput::Unlink(0)));
    assert_eq!(links(&a), [0, 0, 0], "one left: none");
    assert!(a.link_groups().is_empty());
}

#[test]
fn cut_and_paste_is_a_move_that_stays_linked() {
    let mut a = three();
    a.view.shape_sel = vec![2];
    let _ = a.update(Message::Cut);
    assert_eq!(links(&a), [1, 1]);
    // A shape drawn meanwhile is not taken for the one cut.
    let mut all = a.canvas.shapes.clone();
    all.push(Shape::new(0, vec![Anchor::corner(Pt::new(5.0, 9.0)), Anchor::corner(Pt::new(6.0, 9.0))]));
    a.edit_shapes("draw", all);
    paste_in_bar(&mut a, 3);
    assert_eq!(links(&a), [1, 1, 0, 1]);
    assert_eq!(a.canvas.shapes[3].anchors[0].at, Pt::new(12.0, 0.0));
    // One cut out of a pair: the pair is one again.
    let mut a = app(vec![curve()]);
    a.view.shape_sel = vec![0];
    let _ = a.update(Message::Duplicate);
    let _ = a.update(Message::Cut);
    assert_eq!(links(&a), [0]);
    paste_in_bar(&mut a, 2);
    assert!(links(&a)[0] != 0 && links(&a)[0] == links(&a)[1], "{:?}", links(&a));
    // One linked to nothing: moved, linked to nothing; pasted again, the two are.
    let mut a = app(vec![curve()]);
    a.view.shape_sel = vec![0];
    let _ = a.update(Message::Cut);
    paste_in_bar(&mut a, 1);
    assert_eq!(links(&a), [0]);
    paste_in_bar(&mut a, 2);
    assert_eq!(links(&a), [1, 1]);
}

#[test]
fn a_paste_after_an_edit_is_what_the_original_is_now() {
    let mut a = app(vec![curve()]);
    a.view.shape_sel = vec![0];
    let _ = a.update(Message::Copy);
    a.tip_msg(TipMsg::Pulse(crate::model::pulse::Pulse::Fixed(None)));
    paste_in_bar(&mut a, 1);
    assert!(a.canvas.shapes[1].per_step && in_step(&a, 4.0));
}

#[test]
fn pasted_into_another_project_they_are_linked_among_themselves_only() {
    let mut a = three();
    a.view.shape_sel = vec![0, 1];
    let _ = a.update(Message::Copy);
    // Another project: its own shapes have the same ids and link.
    a.projects.meta.id = "another".into();
    a.edit_shapes("theirs", vec![curve().shifted(0.0, 5.0), curve().shifted(4.0, 5.0)]);
    let mut all = a.canvas.shapes.clone();
    crate::model::link::join(&mut all, 0, 1);
    a.edit_shapes("linked", all);
    paste_in_bar(&mut a, 2);
    let l = links(&a);
    assert!(l.len() == 4 && l[0] == l[1] && l[2] == l[3] && l[2] != 0 && l[0] != l[2], "{l:?}");
}

#[test]
fn copies_on_two_tracks_connect_and_a_hidden_tracks_leave_an_open_end() {
    let mut a = app(vec![curve()]);
    a.duplicate_channel(crate::model::mix::Channel::Inst(0));
    a.view.shape_sel = vec![0];
    let g = a.link_groups();
    assert_eq!((g.len(), g[0].stems.len()), (1, 2));
    a.view.shape_sel = vec![1];
    let _ = a.update(Message::Nudge(crate::app::keys::Nudge { steps: 0, beats: 1, semitones: 0 }));
    assert_eq!(starts(&a), [(1.0, 0.0), (1.0, 0.0)]);
    assert_eq!(a.canvas.shapes.iter().map(|s| s.inst).collect::<Vec<_>>(), [0, 1], "each on its own track");
    let t = a.studio.instruments()[1].track;
    a.projects.toggle_view_flag(t, true);
    assert_eq!(a.link_groups()[0].stems.len(), 1);
}

#[test]
fn growing_and_turning_the_arrangement_carry_nothing() {
    let mut a = three();
    // One starts past the end: "×2" moves it alone.
    let _ = a.update(Message::Canvas(CanvasInput::Bars(BarStep::Remove)));
    let _ = a.update(Message::Canvas(CanvasInput::Bars(BarStep::Remove)));
    let n = a.canvas.shapes.len();
    let was = starts(&a);
    let _ = a.update(Message::Canvas(CanvasInput::Bars(BarStep::Double)));
    assert_eq!(starts(&a)[..n], was[..], "the first pass where it was");
    a.make_the_one(a.studio.ticks_per_bar());
    let l = links(&a);
    assert!(l.iter().all(|x| *x == l[0] && *x != 0), "{l:?}");
}

#[test]
fn links_are_saved_and_change_nothing_that_plays() {
    let mut a = three();
    let _ = a.update(Message::Nudge(crate::app::keys::Nudge { steps: 0, beats: 1, semitones: 1 }));
    // Saved (though an unlink changes nothing else of a shape) and read back.
    let _ = a.update(Message::Canvas(CanvasInput::Unlink(2)));
    assert_eq!(a.projects.meta.shapes.iter().map(|s| s.link).collect::<Vec<_>>(), [1, 1, 0]);
    let json = serde_json::to_string(&a.projects.meta).unwrap();
    let back: crate::model::project::ProjectFile = serde_json::from_str(&json).unwrap();
    assert_eq!(back.shapes.iter().map(|s| s.link).collect::<Vec<_>>(), [1, 1, 0]);
    // A file from before links.
    let old: Vec<Shape> = serde_json::from_str(r#"[{"inst":0,"anchors":[{"at":{"t":0.0,"d":0.0}}]}]"#).unwrap();
    assert_eq!(old[0].link, 0);
    assert!(!serde_json::to_string(&old).unwrap().contains("link"), "nor written where there is none");
    // A mixdown with the links and without.
    let bounce = |a: &mut Tangents| {
        let path = crate::tempdir::TempFile::new("tangents-links", "b.wav");
        a.studio.bounce(&path).unwrap();
        crate::recording::read_wav(&path).unwrap().0
    };
    let with = bounce(&mut a);
    let stripped: Vec<Shape> = a.canvas.shapes.iter().map(|s| Shape { link: 0, ..s.clone() }).collect();
    a.edit_shapes("strip", stripped);
    assert_eq!(links(&a), [0, 0, 0]);
    assert!(with.iter().flatten().any(|x| x.abs() > 1e-3), "heard");
    assert!(with == bounce(&mut a));
}

#[test]
fn a_duplicate_or_a_paste_within_the_bar_is_a_plain_copy() {
    // The last bar: a bar later does not fit, so the copy lands a step on.
    let mut a = app(vec![curve().shifted(12.0, 0.0)]);
    a.view.shape_sel = vec![0];
    let _ = a.update(Message::Duplicate);
    assert_eq!((a.canvas.shapes.len(), links(&a)), (2, vec![0, 0]));
    let _ = a.update(Message::Undo);
    assert_eq!(a.canvas.shapes.len(), 1);
    assert!(!a.studio.engine.can_undo(), "one step");
    // Of a linked one: the copy is linked to nothing, the pair stays.
    let mut a = app(vec![curve().shifted(8.0, 0.0)]);
    a.view.shape_sel = vec![0];
    let _ = a.update(Message::Duplicate);
    let _ = a.update(Message::Duplicate);
    assert_eq!(links(&a), [1, 1, 0]);
    // Pasted into the bar of the original, which has moved on in it; then into another bar.
    let mut a = app(vec![curve()]);
    a.view.shape_sel = vec![0];
    let _ = a.update(Message::Copy);
    let _ = a.update(Message::Nudge(crate::app::keys::Nudge { steps: 0, beats: 1, semitones: 0 }));
    paste_in_bar(&mut a, 0);
    assert_eq!((starts(&a), links(&a)), (vec![(1.0, 0.0), (0.0, 0.0)], vec![0, 0]));
    paste_in_bar(&mut a, 1);
    assert_eq!(links(&a), [1, 0, 1]);
}
