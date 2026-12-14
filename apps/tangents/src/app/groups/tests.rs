use crate::app::block_chords::tests::{at, canvas_app, drag, line};
use crate::app::canvas_list::{CURVES, Flag};
use crate::app::{Message, Projects, Tangents};
use crate::model::bars::BarStep;
use crate::model::shapes::{Anchor, Pt, Shape};
use crate::model::transform::Mods;
use crate::state::{CanvasTool, Editor};
use crate::ui::canvas::CanvasInput;
use iced::Point;

fn seg(inst: usize, t: f64, d: f64) -> Shape {
    Shape::new(inst, vec![Anchor::corner(Pt::new(t, d)), Anchor::corner(Pt::new(t + 1.0, d))])
}

/// Two instruments; a line on each and a modulation curve, then a lone line; select tool.
fn app() -> Tangents {
    let mut a = canvas_app();
    let _ = a.update(Message::AddInstrument);
    let mut curve = seg(0, 0.0, 6.0);
    curve.mod_curve = true;
    a.edit_shapes("setup", vec![seg(0, 0.0, 0.0), seg(1, 2.0, 2.0), curve, seg(0, 6.0, 4.0)]);
    let _ = a.update(Message::SetCanvasTool(CanvasTool::Select));
    a
}

fn click(a: &mut Tangents, (t, d): (f64, f64), mods: Mods, double: bool) {
    let p = at(a, t, d);
    let _ = a.update(Message::Canvas(CanvasInput::Press { at: p, mods, double }));
    let _ = a.update(Message::Canvas(CanvasInput::Release { at: p }));
}

fn grouped() -> Tangents {
    let mut a = app();
    a.view.shape_sel = vec![0, 1, 2];
    let _ = a.update(Message::Group(true));
    a.view.shape_sel.clear();
    a
}

#[test]
fn group_and_ungroup_across_instruments_and_curves_undo_one_step_each() {
    let mut a = grouped();
    let g = a.canvas.shapes[0].group.clone();
    assert_eq!(g.len(), 1);
    assert!(a.canvas.shapes[..3].iter().all(|s| s.group == g) && a.canvas.shapes[3].group.is_empty());
    // Membership changes nothing that plays.
    assert_eq!((a.canvas.shapes[1].inst, a.canvas.shapes[2].mod_curve), (1, true));
    // A click on the curve selects them all.
    click(&mut a, (0.5, 6.0), Mods::default(), false);
    assert_eq!(a.view.shape_sel, vec![0, 1, 2]);
    assert!(a.selection_is_group());
    let _ = a.update(Message::Group(false));
    assert!(a.canvas.shapes.iter().all(|s| s.group.is_empty()));
    let _ = a.update(Message::Undo);
    assert_eq!(a.canvas.shapes[0].group, g, "ungroup is one step");
    let _ = a.update(Message::Undo);
    assert!(a.canvas.shapes.iter().all(|s| s.group.is_empty()), "so is group");
}

#[test]
fn the_group_moves_and_stretches_as_one_about_its_box() {
    let mut a = grouped();
    click(&mut a, (0.5, 0.0), Mods::default(), false);
    let (from, to) = (at(&a, 2.5, 2.0), at(&a, 3.5, 2.0));
    drag(&mut a, &[from, Point::new(from.x + 5.0, from.y), to], Mods::default());
    let starts: Vec<f64> = a.canvas.shapes.iter().map(|s| s.anchors[0].at.t).collect();
    assert_eq!(starts, vec![1.0, 3.0, 1.0, 6.0], "the whole group a beat on, the lone line not");
    // Stretched twice as long from its left: every member about the group's box.
    let r = a.canvas_view().sel_rect(&a.canvas.shapes, &a.view.shape_sel).unwrap();
    let (_, h) = crate::model::transform::box_handles(&r, f64::from(crate::model::canvas::KNOB_TOP))
        .into_iter()
        .find(|x| x.0 == crate::model::transform::BoxHandle::Scale { x: 1, y: 0 })
        .unwrap();
    let h = Point::new(h.0 as f32, h.1 as f32);
    let to = Point::new(h.x + (at(&a, 7.0, 0.0).x - at(&a, 4.0, 0.0).x), h.y);
    drag(&mut a, &[h, Point::new(h.x + 5.0, h.y), to], Mods::default());
    let s1 = &a.canvas.shapes[1];
    assert!((s1.anchors[0].at.t - 5.0).abs() < 1e-6 && (s1.anchors[1].at.t - 7.0).abs() < 1e-6, "{:?}", s1.anchors);
}

#[test]
fn duplicates_and_bar_copies_are_groups_of_their_own() {
    let mut a = grouped();
    click(&mut a, (0.5, 0.0), Mods::default(), false);
    let _ = a.update(Message::Duplicate);
    assert_eq!(a.canvas.shapes.len(), 7);
    let (old, new) = (a.canvas.shapes[0].group.clone(), a.canvas.shapes[4].group.clone());
    assert!(!new.is_empty() && new != old);
    assert!(a.canvas.shapes[4..].iter().all(|s| s.group == new));
    assert_eq!(a.view.shape_sel, vec![4, 5, 6]);
    let _ = a.update(Message::Undo);
    let _ = a.update(Message::Canvas(CanvasInput::Bars(BarStep::Double)));
    let ids: std::collections::BTreeSet<Vec<u64>> = a.canvas.shapes.iter().map(|s| s.group.clone()).filter(|g| !g.is_empty()).collect();
    assert_eq!(ids.len(), 2, "the copy a pass on is its own group");
}

#[test]
fn delete_and_remove_from_group_dissolve_a_group_of_one() {
    let mut a = app();
    a.view.shape_sel = vec![0, 1];
    let _ = a.update(Message::Group(true));
    // Cmd-click picks a member alone.
    click(&mut a, (2.5, 2.0), Mods { cmd: true, ..Mods::default() }, false);
    assert_eq!(a.view.shape_sel, vec![1]);
    assert!(a.group_member_picked());
    let _ = a.update(Message::DeleteSelection);
    assert_eq!(a.canvas.shapes.len(), 3);
    assert!(a.canvas.shapes[0].group.is_empty(), "a group of one is none");
    let _ = a.update(Message::Undo);
    // Removed from the group (its menu): so too.
    a.view.shape_sel = vec![1];
    let _ = a.update(Message::Ctx(crate::app::context::CtxMsg::Ungroup));
    assert!(a.canvas.shapes.iter().all(|s| s.group.is_empty()));
}

#[test]
fn a_double_click_enters_the_group_and_escape_or_a_click_outside_leaves() {
    let mut a = grouped();
    click(&mut a, (0.5, 6.0), Mods::default(), true);
    assert!(!a.view.group_iso.is_empty());
    assert_eq!(a.view.shape_sel, vec![2], "the curve alone");
    assert_eq!(a.outside_group(), vec![3], "the rest dimmed");
    // Inside, a click picks one member; it moves alone.
    click(&mut a, (2.5, 2.0), Mods::default(), false);
    assert_eq!(a.view.shape_sel, vec![1]);
    let (from, to) = (at(&a, 2.5, 2.0), at(&a, 3.5, 2.0));
    drag(&mut a, &[from, Point::new(from.x + 5.0, from.y), to], Mods::default());
    assert_eq!(a.canvas.shapes[1].anchors[0].at.t, 3.0);
    assert_eq!(a.canvas.shapes[0].anchors[0].at.t, 0.0);
    let _ = a.update(Message::Escape);
    assert!(a.view.group_iso.is_empty());
    assert_eq!(a.view.shape_sel, vec![0, 1, 2], "the group selected again");
    // In again, then a click on the lone line: out.
    click(&mut a, (0.5, 0.0), Mods::default(), true);
    click(&mut a, (6.5, 4.0), Mods::default(), false);
    assert!(a.view.group_iso.is_empty());
    assert_eq!(a.view.shape_sel, vec![3]);
}

#[test]
fn groups_nest_and_ungroup_one_level() {
    let mut a = grouped();
    a.view.shape_sel = vec![0, 1, 2, 3];
    let _ = a.update(Message::Group(true));
    assert_eq!(a.canvas.shapes[0].group.len(), 2);
    assert_eq!(a.canvas.shapes[3].group.len(), 1);
    click(&mut a, (6.5, 4.0), Mods::default(), false);
    assert_eq!(a.view.shape_sel, vec![0, 1, 2, 3]);
    let _ = a.update(Message::Group(false));
    assert_eq!(a.canvas.shapes[0].group.len(), 1, "the inner group stays");
    assert!(a.canvas.shapes[3].group.is_empty());
}

#[test]
fn hidden_members_are_not_picked_but_go_with_their_group() {
    let mut a = grouped();
    let _ = a.update(Message::CanvasFlag(CURVES, Flag::Hide));
    click(&mut a, (0.5, 6.0), Mods::default(), false);
    assert!(a.view.shape_sel.is_empty(), "the hidden curve is not picked");
    click(&mut a, (0.5, 0.0), Mods::default(), false);
    assert_eq!(a.view.shape_sel, vec![0, 1, 2], "but selected with its group");
    let (from, to) = (at(&a, 0.5, 0.0), at(&a, 1.5, 0.0));
    drag(&mut a, &[from, Point::new(from.x + 5.0, from.y), to], Mods::default());
    assert_eq!(a.canvas.shapes[2].anchors[0].at.t, 1.0, "and moves with it");
    // Moved to the second instrument: the note shapes go, the curve stays a curve.
    let _ = a.update(Message::Ctx(crate::app::context::CtxMsg::Layer(Some(1))));
    assert_eq!((a.canvas.shapes[0].inst, a.canvas.shapes[2].mod_curve), (1, true));
}

#[test]
fn groups_are_saved_and_older_files_have_none() {
    let root = crate::tempdir::TempDir::new("groups-save");
    let (studio, projects, _) = Projects::boot(Some(crate::model::project::Store::new(root.to_path_buf())));
    let mut a = Tangents::with(studio, projects);
    let _ = a.update(Message::SetEditor(Editor::Canvas));
    a.edit_shapes("setup", vec![line(0, 0.0), line(0, 2.0)]);
    a.view.shape_sel = vec![0, 1];
    a.group_selection(true);
    a.projects.save(&mut a.studio).unwrap();
    let (studio, projects, _) = Projects::boot(Some(crate::model::project::Store::new(root.to_path_buf())));
    let b = Tangents::with(studio, projects);
    assert_eq!(b.canvas.shapes[0].group, a.canvas.shapes[0].group);
    assert!(!b.canvas.shapes[0].group.is_empty());
    let old: Shape = serde_json::from_str(r#"{"inst":0,"anchors":[{"at":{"t":0.0,"d":0.0}}]}"#).unwrap();
    assert!(old.group.is_empty());
    assert!(!serde_json::to_string(&line(0, 0.0)).unwrap().contains("group"));
}

#[test]
fn cmd_g_groups_and_cmd_shift_g_ungroups() {
    use iced::keyboard::{Event, Key, Location, Modifiers, key::Code, key::Physical};
    let press = |shift: bool| Event::KeyPressed {
        key: Key::Character("g".into()),
        modified_key: Key::Character("g".into()),
        physical_key: Physical::Code(Code::KeyG),
        location: Location::Standard,
        modifiers: if shift { Modifiers::COMMAND | Modifiers::SHIFT } else { Modifiers::COMMAND },
        text: None,
        repeat: false,
    };
    assert!(matches!(crate::app::keys::shortcut(&press(false)), Some(Message::Group(true))));
    assert!(matches!(crate::app::keys::shortcut(&press(true)), Some(Message::Group(false))));
}

fn row(a: &Tangents) -> usize {
    crate::app::canvas_list::group_row(a.canvas.shapes[0].group[0])
}

fn bounced(a: &mut Tangents) -> Vec<f32> {
    let f = crate::tempdir::TempFile::new("tangents-group-bounce", "b.wav");
    a.studio.bounce(&f).unwrap();
    let (mut ch, _) = crate::recording::read_wav(&f).unwrap();
    ch.swap_remove(0)
}

fn diff(x: &[f32], y: &[f32]) -> f32 {
    x.iter().zip(y).fold(0.0f32, |m, (a, b)| m.max((a - b).abs()))
}

#[test]
fn a_group_has_a_layer_entry_while_it_lasts_and_a_click_on_it_selects_it() {
    let mut a = app();
    assert!(crate::model::group::ids(&a.canvas.shapes).is_empty());
    a.view.shape_sel = vec![0, 1, 2];
    let _ = a.update(Message::Group(true));
    a.view.shape_sel.clear();
    assert_eq!(crate::model::group::ids(&a.canvas.shapes).len(), 1);
    let _ = a.update(Message::CanvasInst(row(&a)));
    assert_eq!(a.view.shape_sel, vec![0, 1, 2]);
    assert!(a.selection_is_group(), "its entry lit");
    let _ = a.update(Message::Duplicate);
    assert_eq!(crate::model::group::ids(&a.canvas.shapes).len(), 2, "a duplicate adds one");
    let _ = a.update(Message::Group(false));
    assert_eq!(crate::model::group::ids(&a.canvas.shapes).len(), 1, "ungrouped: gone");
}

#[test]
fn a_muted_group_plays_no_notes_live_or_bounced_and_its_curve_drives_nothing() {
    let mut a = app();
    let track = a.studio.synth.0;
    a.edit_matrix("rows", |m| {
        m.add_row(
            crate::model::matrix::Source::Shape { index: 2 },
            vec![crate::model::matrix::Target { track, what: crate::model::matrix::What::Pan }],
        );
    });
    // Only the grouped shapes play.
    a.edit_shapes("lone", a.canvas.shapes[..3].to_vec());
    a.edit_shapes("none", Vec::new());
    let without = bounced(&mut a);
    let _ = a.update(Message::Undo);
    a.view.shape_sel = vec![0, 1, 2];
    let _ = a.update(Message::Group(true));
    let notes = a.studio.rendered().len();
    assert!(notes > 0 && diff(&bounced(&mut a), &without) > 1e-3);
    let src = crate::model::matrix::Source::Shape { index: 2 };
    assert!(a.source_status(&src).is_none());
    let _ = a.update(Message::CanvasFlag(row(&a), Flag::Mute));
    assert!(a.studio.rendered().is_empty(), "live: no notes");
    assert!(diff(&bounced(&mut a), &without) < 1e-4, "the bounce as without them");
    assert!(a.source_status(&src).is_some(), "its curve drives nothing");
    let _ = a.update(Message::Undo);
    assert_eq!(a.studio.rendered().len(), notes, "mute is an undo step");
    // Soloed: the others are quiet.
    let _ = a.update(Message::CanvasFlag(row(&a), Flag::Solo));
    assert_eq!(a.studio.rendered().len(), notes);
    let _ = a.update(Message::Undo);
}

#[test]
fn a_member_is_hidden_or_locked_when_its_layer_or_its_group_is() {
    let mut a = grouped();
    // Its group hidden: none of it drawn or picked, the lone line still.
    let _ = a.update(Message::CanvasFlag(row(&a), Flag::Hide));
    let usable = a.editable_mask();
    assert!(a.canvas.shapes[..3].iter().all(|s| !usable(s)) && usable(&a.canvas.shapes[3]));
    click(&mut a, (0.5, 0.0), Mods::default(), false);
    assert!(a.view.shape_sel.is_empty());
    let _ = a.update(Message::CanvasFlag(row(&a), Flag::Hide));
    // Its instrument hidden, the group shown: that member stays hidden.
    let _ = a.update(Message::CanvasFlag(1, Flag::Hide));
    let usable = a.editable_mask();
    assert!(usable(&a.canvas.shapes[0]) && !usable(&a.canvas.shapes[1]));
    // Locked group: not picked.
    let _ = a.update(Message::CanvasFlag(1, Flag::Hide));
    let _ = a.update(Message::CanvasFlag(row(&a), Flag::Lock));
    click(&mut a, (0.5, 0.0), Mods::default(), false);
    assert!(a.view.shape_sel.is_empty());
}

#[test]
fn a_groups_flags_are_saved_and_go_with_it() {
    let root = crate::tempdir::TempDir::new("groups-flags");
    let (studio, projects, _) = Projects::boot(Some(crate::model::project::Store::new(root.to_path_buf())));
    let mut a = Tangents::with(studio, projects);
    let _ = a.update(Message::SetEditor(Editor::Canvas));
    a.edit_shapes("setup", vec![line(0, 0.0), line(0, 2.0)]);
    a.view.shape_sel = vec![0, 1];
    a.group_selection(true);
    let _ = a.update(Message::CanvasFlag(row(&a), Flag::Mute));
    let _ = a.update(Message::CanvasFlag(row(&a), Flag::Hide));
    a.projects.save(&mut a.studio).unwrap();
    let (studio, projects, _) = Projects::boot(Some(crate::model::project::Store::new(root.to_path_buf())));
    let mut b = Tangents::with(studio, projects);
    let g = b.canvas.shapes[0].group[0];
    assert_eq!(b.projects.meta.group_muted, vec![g]);
    assert!(b.studio.rendered().is_empty(), "reopened muted");
    assert!(b.group_view_flags().1.contains(&g));
    // Ungrouped: its flags go (a later group starts afresh).
    b.view.shape_sel = vec![0, 1];
    b.group_selection(false);
    assert!(b.projects.meta.group_muted.is_empty());
    assert!(!b.projects.is_hidden(crate::app::canvas_list::group_track(g)));
    assert!(!b.studio.rendered().is_empty());
}
