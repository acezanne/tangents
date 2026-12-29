//! Note handles in the app: shown for a highlighted curve (ctrl: its anchors), dragged as one
//! undo step (alt: that note alone), a note begun by a double-click, a note's own timing.

use super::super::roll::tests_support::app;
use crate::app::{Message, Projects, Tangents};
use crate::model::shapes::{Pt, Shape, smooth};
use crate::model::transform::Mods;
use crate::state::{CanvasTool, Editor};
use crate::ui::canvas::CanvasInput;
use iced::Point;

fn canvas_app(a: &mut Tangents, shapes: Vec<Shape>) {
    // Room for the longest of them.
    let end = shapes.iter().filter_map(|s| s.bounds()).map(|b| b.1).fold(4.0, f64::max);
    let bars = (end / 4.0).ceil() as i64;
    if a.studio.bars() < bars {
        a.studio.action("bars", |s, k| s.set_bars(k, bars)).unwrap();
        a.sync();
    }
    let _ = a.update(Message::SetEditor(Editor::Canvas));
    let _ = a.update(Message::Canvas(CanvasInput::Resized(iced::Size::new(1000.0, 600.0))));
    let _ = a.update(Message::SetCanvasTool(CanvasTool::Select));
    a.edit_shapes("setup", shapes);
    a.studio.reset_history();
    a.view.shape_sel = vec![0];
}

/// A rise of a line a beat over four beats.
fn rise() -> Shape {
    // A tenth over the lines: never read exactly half way between two.
    Shape::new(0, smooth(&[Pt::new(0.0, 0.1), Pt::new(2.0, 2.1), Pt::new(4.0, 4.1)]))
}

fn at(a: &Tangents, p: Pt) -> Point {
    let (x, y) = a.canvas_view().to_screen(p);
    Point::new(x, y)
}

fn drag(a: &mut Tangents, pts: &[Point], mods: Mods) {
    let _ = a.update(Message::Canvas(CanvasInput::Press { at: pts[0], mods, double: false }));
    for p in &pts[1..] {
        let _ = a.update(Message::Canvas(CanvasInput::Drag { at: *p, mods }));
    }
    let _ = a.update(Message::Canvas(CanvasInput::Release { at: pts[pts.len() - 1] }));
}

/// The shape's notes: (start, pitch).
fn notes(a: &Tangents) -> Vec<(i64, u8)> {
    a.note_grips_of(0).unwrap().1.iter().map(|n| (n.key.start, n.key.pitch)).collect()
}

/// Note `k`'s handle and its place on the screen.
fn handle(a: &Tangents, k: usize) -> (Pt, Point) {
    let (s, n) = a.note_grips_of(0).unwrap();
    let p = crate::model::note_grips::spot(&s, &n[k]);
    (p, at(a, p))
}

#[test]
fn a_highlighted_curve_shows_note_handles_and_ctrl_its_anchors() {
    let mut a = app();
    canvas_app(&mut a, vec![rise()]);
    let grips = a.shown_note_grips(false).expect("note handles");
    assert_eq!(grips.len(), notes(&a).len());
    assert!(a.shown_note_grips(true).is_none(), "ctrl: the anchors");
    // With ctrl a press on the middle anchor takes it, as ever.
    let mid = at(&a, Pt::new(2.0, 2.1));
    let ctrl = Mods { ctrl: true, ..Mods::default() };
    drag(&mut a, &[mid], ctrl);
    assert_eq!(a.view.anchor_sel, Some(1));
    // Without, a press on a note handle holds its note.
    let (_, h) = handle(&a, 2);
    let _ = a.update(Message::Canvas(CanvasInput::Press { at: h, mods: Mods::default(), double: false }));
    assert!(matches!(&a.canvas.drag, Some(crate::app::canvas::CanvasDrag::Edit(d)) if matches!(d.what, crate::app::canvas_edit::Grip::Note { index: 2, shape: 0 })));
    let _ = a.update(Message::Canvas(CanvasInput::Release { at: h }));
}

#[test]
fn dragging_a_note_handle_lands_its_note_one_undo_step_alt_alone() {
    let mut a = app();
    canvas_app(&mut a, vec![rise()]);
    let before = notes(&a);
    let k = before.len() / 2;
    let (p, h) = handle(&a, k);
    let to = at(&a, Pt::new(p.t + 0.02, p.d + 3.0));
    drag(&mut a, &[h, Point::new(h.x, h.y - 10.0), to], Mods::default());
    let after = notes(&a);
    let scale = a.inst_scale(0);
    let want = scale.pitch(crate::model::render::line_of(p.d) + 3).unwrap();
    assert!(after.contains(&(before[k].0, want)), "the note on the line dropped on: {after:?}");
    assert_eq!(after.first(), before.first(), "far away: as it was");
    assert_eq!(a.canvas.shapes[0].anchors.first().unwrap().at, rise().anchors[0].at, "the end points stay");
    assert_eq!(a.canvas.shapes[0].anchors.last().unwrap().at, rise().anchors[2].at);
    let _ = a.update(Message::Undo);
    assert_eq!(a.canvas.shapes[0], rise(), "one undo step: {:?}", a.canvas.shapes[0].anchors);
    assert!(!a.studio.engine.can_undo());
    // Alt: only that note changes.
    let (p, h) = handle(&a, k);
    let to = at(&a, Pt::new(p.t, p.d - 2.0));
    let alt = Mods { alt: true, ..Mods::default() };
    drag(&mut a, &[h, Point::new(h.x, h.y + 10.0), to], alt);
    let after = notes(&a);
    assert_eq!(after.len(), before.len(), "{before:?} {after:?} {k}");
    for (i, (b, n)) in before.iter().zip(&after).enumerate() {
        if i == k {
            assert_eq!((n.0, n.1), (b.0, scale.pitch(crate::model::render::line_of(p.d) - 2).unwrap()));
        } else {
            assert_eq!(n, b, "note {i} untouched");
        }
    }
}

#[test]
fn a_note_handle_dragged_along_moves_its_note_by_grid_steps() {
    let mut a = app();
    // A held note from beat 1 to 3 between rises.
    let s = Shape::new(0, smooth(&[Pt::new(0.0, -2.0), Pt::new(1.0, 0.0), Pt::new(2.0, 0.1), Pt::new(3.0, 0.0), Pt::new(4.0, 3.0)]));
    canvas_app(&mut a, vec![s]);
    let (_, grips) = a.note_grips_of(0).unwrap();
    let k = grips.iter().position(|n| n.line == 0 && n.key.length >= 960).unwrap();
    let held = grips[k];
    let step = a.steps().beats();
    let (p, h) = handle(&a, k);
    // Two steps and a little later: on the second step.
    let to = at(&a, Pt::new(p.t + 2.3 * step, p.d));
    drag(&mut a, &[h, Point::new(h.x + 8.0, h.y), to], Mods::default());
    let (_, now) = a.note_grips_of(0).unwrap();
    let q = soundcraft_time::TICKS_PER_QUARTER as f64;
    assert!(now.iter().any(|n| n.line == 0 && n.key.start == held.key.start + (2.0 * step * q) as i64), "{now:?}");
}

#[test]
fn a_double_click_between_handles_begins_a_note_on_the_grid_or_half_way() {
    let mut a = app();
    let flat = Shape::new(0, smooth(&[Pt::new(0.0, 0.0), Pt::new(2.0, 0.1), Pt::new(4.0, 0.0)]));
    canvas_app(&mut a, vec![flat]);
    let step = a.steps().beats();
    let q = soundcraft_time::TICKS_PER_QUARTER;
    assert_eq!(notes(&a).len(), 1);
    let s = a.canvas.shapes[0].clone();
    let t = 2.0 + 0.3 * step;
    let p = at(&a, Pt::new(t, crate::model::render::degree_on(&s, t).unwrap()));
    let _ = a.update(Message::Canvas(CanvasInput::Press { at: p, mods: Mods::default(), double: true }));
    let _ = a.update(Message::Canvas(CanvasInput::Release { at: p }));
    let n = notes(&a);
    assert_eq!(n.len(), 2, "{n:?}");
    assert_eq!(n[1].0, 2 * q, "on the nearest grid step");
    assert_eq!(n[0].1, n[1].1, "the same pitch: a fresh note");
    let _ = a.update(Message::Undo);
    assert_eq!(notes(&a).len(), 1, "one undo step");
    // Two notes a grid step each: one begins half way between them.
    let steps = Shape::new(0, smooth(&[Pt::new(0.0, 0.0), Pt::new(step * 0.5, 1.0), Pt::new(step, 2.0), Pt::new(step * 2.0, 4.0)]));
    a.edit_shapes("setup", vec![steps]);
    let before = notes(&a);
    let s = a.canvas.shapes[0].clone();
    let t = step * 0.4;
    let p = at(&a, Pt::new(t, crate::model::render::degree_on(&s, t).unwrap()));
    let _ = a.update(Message::Canvas(CanvasInput::Press { at: p, mods: Mods::default(), double: true }));
    let _ = a.update(Message::Canvas(CanvasInput::Release { at: p }));
    let after = notes(&a);
    assert_eq!(after.len(), before.len() + 1, "{before:?} {after:?}");
    assert!(after.iter().any(|n| n.0 == (step * 0.5 * q as f64).round() as i64), "half a step in: {after:?}");
}

#[test]
fn alt_scroll_on_a_note_handle_gives_that_note_an_offset_kept_with_the_project() {
    use crate::model::project::Store;
    let root = crate::tempdir::TempDir::new("tangents-note-handles");
    let (studio, projects, _) = Projects::boot(Some(Store::new(root.to_path_buf())));
    let mut a = Tangents::with(studio, projects);
    a.dialogs = false;
    canvas_app(&mut a, vec![rise()]);
    let k = 2;
    let (p, h) = handle(&a, k);
    let alt = Mods { alt: true, ..Mods::default() };
    for _ in 0..5 {
        let _ = a.update(Message::Canvas(CanvasInput::Wheel { at: h, dx: 0.0, dy: -16.0, zoom: false, lines: true, mods: alt }));
    }
    assert_eq!(a.curve_note_nudge(0, p.t), Some(5.0));
    assert_eq!(a.canvas.shapes[0].nudge_ms, None, "the shape's own stays");
    assert!(a.status.as_ref().is_some_and(|s| s.0.contains("5 ms late")), "the readout: {:?}", a.status);
    // That note plays it, the others not.
    let start = notes(&a)[k].0;
    let clip = a.studio.instruments()[0].clip;
    let got: Vec<(i64, f64)> = a.studio.nudges_of(clip).into_iter().filter(|(id, _)| id.0 == crate::studio::RENDER_CHANNEL).map(|(id, v)| (id.1, v)).collect();
    assert_eq!(got, vec![(start, 5.0)]);
    a.timing.rest();
    // Alt + shift + scroll: the note a grid step later, its offset with it.
    let _ = a.update(Message::Canvas(CanvasInput::Wheel { at: h, dx: 0.0, dy: -16.0, zoom: false, lines: true, mods: Mods { shift: true, ..alt } }));
    let step = a.steps().beats();
    assert_eq!(a.curve_note_nudge(0, p.t + step), Some(5.0), "moved along");
    a.timing.rest();
    let _ = a.update(Message::Undo);
    a.projects.save(&mut a.studio).unwrap();
    let (again, p2, _) = Projects::boot(Some(Store::new(root.to_path_buf())));
    let b = Tangents::with(again, p2);
    assert_eq!(crate::model::note_grips::nudge_at(&b.canvas.shapes[0], p.t), Some(5.0), "kept with the project");
    let clip = b.studio.instruments()[0].clip;
    assert!(b.studio.nudges_of(clip).iter().any(|(id, v)| id.1 == start && *v == 5.0));
    let _ = std::fs::remove_dir_all(root);
}

/// Steps: two beats, one beat, three beats, two beats.
fn stairs() -> Shape {
    use crate::model::shapes::Anchor;
    let runs = [(0.0, 2.0, 0.0), (2.0, 3.0, 2.0), (3.0, 6.0, 4.0), (6.0, 8.0, 1.0)];
    Shape::new(0, runs.iter().flat_map(|&(a, b, d)| [Anchor::corner(Pt::new(a, d)), Anchor::corner(Pt::new(b, d))]).collect())
}

fn end_of(a: &Tangents, k: usize) -> Point {
    let h = a.shown_note_grips(false).unwrap()[k];
    let (x, y) = crate::model::canvas::note_end(a.canvas_view(), &h);
    Point::new(x, y)
}

fn lengths(a: &Tangents) -> Vec<(i64, i64)> {
    a.note_grips_of(0).unwrap().1.iter().map(|n| (n.key.start, n.key.length)).collect()
}

const Q: i64 = soundcraft_time::TICKS_PER_QUARTER;

// What kept a selected shape from showing handles (item by item, see `note_handles`).

#[test]
fn several_selected_shapes_all_show_their_note_handles() {
    // A phrase played on the margin keyboard comes as a group of shapes; a shape drawn across
    // the end used to be two.
    let mut a = app();
    canvas_app(&mut a, vec![rise(), rise().shifted(5.0, 0.0), stairs().shifted(10.0, 0.0)]);
    a.view.shape_sel = vec![0, 1, 2];
    let shown = a.note_handles(false).expect("handles for all of them");
    for i in 0..3 {
        assert!(shown.iter().any(|h| h.0 == i), "shape {i}");
    }
    // A press on one of the second shape's holds that note.
    let k = shown.iter().position(|h| h.0 == 1).unwrap() + 1;
    let (x, y) = a.canvas_view().to_screen(shown[k].2.at);
    let _ = a.update(Message::Canvas(CanvasInput::Press { at: Point::new(x, y), mods: Mods::default(), double: false }));
    assert!(matches!(&a.canvas.drag, Some(crate::app::canvas::CanvasDrag::Edit(d)) if matches!(d.what, crate::app::canvas_edit::Grip::Note { shape: 1, index: 1 })));
}

#[test]
fn a_shape_that_plays_no_note_shows_its_anchors() {
    let mut a = app();
    // Wholly past the arrangement's end: nothing to put a note handle on.
    canvas_app(&mut a, vec![rise()]);
    let total = a.studio.total_ticks() as f64 / Q as f64;
    a.edit_shapes("setup", vec![rise().shifted(total + 4.0, 0.0)]);
    assert!(a.shown_note_grips(false).is_none(), "its anchors, not nothing");
    // A modulation curve plays none either.
    canvas_app(&mut a, vec![Shape { mod_curve: true, ..rise() }]);
    assert!(a.shown_note_grips(false).is_none());
}

#[test]
fn a_marquee_over_the_whole_shape_keeps_its_note_handles_some_of_its_points_show_anchors() {
    let mut a = app();
    canvas_app(&mut a, vec![rise()]);
    a.view.point_sel = vec![(0, 0), (0, 1), (0, 2)];
    assert!(a.shown_note_grips(false).is_some(), "all of its points: the shape is what is selected");
    // A press on a handle that lies on an anchor takes the note, not the point.
    let (_, h) = handle(&a, 0);
    let _ = a.update(Message::Canvas(CanvasInput::Press { at: h, mods: Mods::default(), double: false }));
    assert!(matches!(&a.canvas.drag, Some(crate::app::canvas::CanvasDrag::Edit(d)) if matches!(d.what, crate::app::canvas_edit::Grip::Note { .. })));
    let _ = a.update(Message::Canvas(CanvasInput::Release { at: h }));
    a.view.point_sel = vec![(0, 1)];
    assert!(a.shown_note_grips(false).is_none(), "one point picked: the anchors");
}

#[test]
fn steps_and_straight_lines_show_note_handles_and_a_handle_moves_its_step() {
    let mut a = app();
    canvas_app(&mut a, vec![stairs()]);
    assert_eq!(a.shown_note_grips(false).map(|g| g.len()), Some(4));
    let (p, h) = handle(&a, 2);
    let to = at(&a, Pt::new(p.t, p.d + 2.0));
    drag(&mut a, &[h, Point::new(h.x, h.y - 10.0), to], Mods::default());
    let s = &a.canvas.shapes[0];
    assert_eq!(s.anchors.iter().map(|x| x.at.d).collect::<Vec<_>>(), vec![0.0, 0.0, 2.0, 2.0, 6.0, 6.0, 1.0, 1.0], "the step itself, still steps");
    assert_eq!(s.anchors.iter().map(|x| x.at.t).collect::<Vec<_>>(), stairs().anchors.iter().map(|x| x.at.t).collect::<Vec<_>>());
    let _ = a.update(Message::Undo);
    assert_eq!(a.canvas.shapes[0], stairs(), "one undo step");
    // A straight line and a flat one.
    use crate::model::shapes::Anchor;
    for line in [vec![Pt::new(0.0, 0.0), Pt::new(4.0, 4.0)], vec![Pt::new(1.0, 2.0), Pt::new(3.0, 2.0)]] {
        canvas_app(&mut a, vec![Shape::new(0, line.into_iter().map(Anchor::corner).collect())]);
        assert!(a.shown_note_grips(false).is_some_and(|g| !g.is_empty()));
    }
}

#[test]
fn a_notes_end_dragged_sets_its_length_on_the_grid_squeezing_the_rest_alt_alone_shift_free() {
    let mut a = app();
    canvas_app(&mut a, vec![stairs()]);
    let step = a.steps().beats();
    assert_eq!(step, 0.25, "sixteenths");
    assert_eq!(lengths(&a), vec![(0, 2 * Q), (2 * Q, Q), (3 * Q, 3 * Q), (6 * Q, 2 * Q)]);
    let px = a.canvas_view().vp.px_per_beat;
    // The second note's end a beat and a bit to the right: a beat longer, on the grid; the
    // notes after it squeezed, the shape's end where it was.
    let e = end_of(&a, 1);
    drag(&mut a, &[e, Point::new(e.x + 6.0, e.y), Point::new(e.x + 1.04 * px, e.y)], Mods::default());
    let now = lengths(&a);
    assert_eq!(now[..2], [(0, 2 * Q), (2 * Q, 2 * Q)], "{now:?}");
    assert_eq!(now[2].0, 4 * Q);
    assert_eq!(now.last().map(|n| n.0 + n.1), Some(8 * Q), "the end stays");
    assert!(a.canvas.shapes[0].anchors.iter().all(|x| x.note.is_none()));
    let _ = a.update(Message::Undo);
    assert_eq!(a.canvas.shapes[0], stairs(), "one undo step");
    // Alt: that note alone, in place.
    let e = end_of(&a, 2);
    drag(&mut a, &[e, Point::new(e.x - 6.0, e.y), Point::new(e.x - 2.0 * px, e.y)], Mods { alt: true, ..Mods::default() });
    assert_eq!(lengths(&a), vec![(0, 2 * Q), (2 * Q, Q), (3 * Q, Q), (6 * Q, 2 * Q)]);
    assert_eq!(a.canvas.shapes[0].flatten(), stairs().flatten());
    let _ = a.update(Message::Undo);
    // Alt + shift: off the grid, and kept with the project.
    use crate::model::project::Store;
    let root = crate::tempdir::TempDir::new("tangents-note-length");
    let (studio, projects, _) = Projects::boot(Some(Store::new(root.to_path_buf())));
    let mut a = Tangents::with(studio, projects);
    a.dialogs = false;
    canvas_app(&mut a, vec![stairs()]);
    let px = a.canvas_view().vp.px_per_beat;
    let e = end_of(&a, 2);
    drag(&mut a, &[e, Point::new(e.x - 6.0, e.y), Point::new(e.x - 1.63 * px, e.y)], Mods { alt: true, shift: true, ..Mods::default() });
    let len = crate::model::note_grips::len_at(&a.canvas.shapes[0], 3.0).expect("a length of its own");
    assert!((len - 1.37).abs() < 0.02 && (len / step).fract().abs() > 0.05, "off the grid: {len}");
    assert_eq!(lengths(&a)[2], (3 * Q, (len * Q as f64).round() as i64));
    a.projects.save(&mut a.studio).unwrap();
    let (again, p2, _) = Projects::boot(Some(Store::new(root.to_path_buf())));
    let b = Tangents::with(again, p2);
    assert_eq!(crate::model::note_grips::len_at(&b.canvas.shapes[0], 3.0), Some(len), "kept with the project");
    assert_eq!(lengths(&b)[2], (3 * Q, (len * Q as f64).round() as i64), "and it plays that long");
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn with_a_drawing_tool_a_selected_shapes_note_handle_is_dragged_not_drawn_over() {
    let mut a = app();
    canvas_app(&mut a, vec![rise()]);
    for tool in [CanvasTool::Brush, CanvasTool::Line, CanvasTool::Curve] {
        let _ = a.update(Message::SetCanvasTool(tool));
        a.view.shape_sel = vec![0];
        assert!(a.shown_note_grips(false).is_some(), "{tool:?}");
        let (p, h) = handle(&a, 2);
        let to = at(&a, Pt::new(p.t, p.d + 2.0));
    drag(&mut a, &[h, Point::new(h.x, h.y - 10.0), to], Mods::default());
        assert_eq!(a.canvas.shapes.len(), 1, "{tool:?}: nothing drawn");
        assert_ne!(a.canvas.shapes[0], rise(), "{tool:?}: the note moved");
        let _ = a.update(Message::Undo);
        assert_eq!(a.canvas.shapes[0], rise());
        // Ctrl draws as ever; so does a press away from the handles.
        let away = Point::new(h.x + 3.0, h.y + 90.0);
        if tool == CanvasTool::Brush {
            drag(&mut a, &[away, Point::new(away.x + 30.0, away.y), Point::new(away.x + 80.0, away.y + 4.0)], Mods::default());
            assert_eq!(a.canvas.shapes.len(), 2, "a stroke beside it");
            let _ = a.update(Message::Undo);
        }
    }
    // The knife cuts: no handles.
    let _ = a.update(Message::SetCanvasTool(CanvasTool::Knife));
    a.view.shape_sel = vec![0];
    assert!(a.shown_note_grips(false).is_none());
}

#[test]
fn a_note_handles_dot_is_lit_only_while_its_note_sounds() {
    use crate::ui::canvas::lit;
    assert_eq!(lit(99, (100, 200)), 0.0);
    assert_eq!(lit(100, (100, 200)), 1.0, "full as it begins");
    assert!(lit(150, (100, 2000)) < 1.0 && lit(1900, (100, 2000)) >= 0.5, "settling, lit while held");
    assert_eq!(lit(200, (100, 200)), 0.0, "over");
    // The handles carry their notes' times.
    let mut a = app();
    canvas_app(&mut a, vec![stairs()]);
    let on: Vec<(i64, i64)> = a.shown_note_grips(false).unwrap().iter().map(|h| h.on).collect();
    assert_eq!(on, vec![(0, 2 * Q), (2 * Q, 3 * Q), (3 * Q, 6 * Q), (6 * Q, 8 * Q)]);
}

/// The handles grew (a larger ring, a thicker line) and the length's grip is a little dot: each
/// is taken at least as far off as before, and a press a few points off the dot, as far as the
/// old bar reached, still drags the note's length.
#[test]
fn the_larger_handles_take_presses_as_far_off_and_the_length_dot_still_drags() {
    use crate::model::canvas::{NOTE_END_TOL, NOTE_TOL};
    use crate::ui::note_mark::{RING_R, RING_W};
    const { assert!(NOTE_TOL >= 8.0 && NOTE_TOL >= RING_R + RING_W / 2.0 + 1.5, "the ring and a little more") };
    const { assert!(NOTE_END_TOL >= 6.0 && NOTE_END_TOL >= crate::ui::canvas::NOTE_END_DOT + 3.5, "the dot, as far off as the bar") };
    let mut a = app();
    canvas_app(&mut a, vec![stairs()]);
    let px = a.canvas_view().vp.px_per_beat;
    // 3.5 points under the dot (the old bar's end): the second note a beat longer.
    let e = end_of(&a, 1);
    let e = Point::new(e.x, e.y + 3.5);
    drag(&mut a, &[e, Point::new(e.x + 6.0, e.y), Point::new(e.x + 1.04 * px, e.y)], Mods::default());
    assert_eq!(lengths(&a)[1], (2 * Q, 2 * Q), "{:?}", lengths(&a));
}

/// A press (`double`: the second of a double-click) and its release at `p`.
fn click(a: &mut Tangents, p: Point, double: bool) {
    let _ = a.update(Message::Canvas(CanvasInput::Press { at: p, mods: Mods::default(), double }));
    let _ = a.update(Message::Canvas(CanvasInput::Release { at: p }));
}

/// The instrument's rendered notes: (start, length, pitch).
fn heard(a: &Tangents) -> Vec<(i64, i64, u8)> {
    let mut v: Vec<(i64, i64, u8)> = a.studio.rendered().iter().map(|r| (r.key.start, r.key.length, r.key.pitch)).collect();
    v.sort_unstable();
    v
}

fn mix(a: &Tangents) -> Vec<f32> {
    let end = a.studio.samples_at(a.studio.total_ticks());
    soundcraft_mix::render_range(a.studio.engine.session(), soundcraft_time::Range::new(0, end), 512).into_iter().next().unwrap_or_default()
}

#[test]
fn a_double_click_on_a_ring_removes_its_note_a_rest_in_its_place_one_undo_step() {
    let mut a = app();
    canvas_app(&mut a, vec![rise()]);
    let (before, sound) = (heard(&a), mix(&a));
    let k = before.len() / 2;
    let (_, h) = handle(&a, k);
    // The first click acts at once: it holds the note (a drag that has not moved), nothing
    // changes.
    let _ = a.update(Message::Canvas(CanvasInput::Press { at: h, mods: Mods::default(), double: false }));
    assert!(matches!(&a.canvas.drag, Some(crate::app::canvas::CanvasDrag::Edit(d)) if matches!(d.what, crate::app::canvas_edit::Grip::Note { index, .. } if index == k)));
    let _ = a.update(Message::Canvas(CanvasInput::Release { at: h }));
    assert_eq!(a.canvas.shapes[0], rise());
    assert!(!a.studio.engine.can_undo(), "a click alone is no edit");
    // The second removes it: no drag begun, no other note moved.
    let _ = a.update(Message::Canvas(CanvasInput::Press { at: h, mods: Mods::default(), double: true }));
    assert!(a.canvas.drag.is_none(), "no drag from the double-click");
    let _ = a.update(Message::Canvas(CanvasInput::Release { at: h }));
    let after = heard(&a);
    let mut want = before.clone();
    want.remove(k);
    assert_eq!(after, want, "only that note goes; the one before keeps its length (silence till the next)");
    assert_eq!(after[k - 1].0 + after[k - 1].1, before[k].0, "the note before ends where the removed one began");
    assert!(after[k].0 > before[k].0);
    assert!(mix(&a) != sound, "the bounce changes");
    assert_eq!(notes(&a).len(), before.len() - 1, "its handle goes");
    assert_eq!(a.removed_marks(false).len(), 1, "a hollow ring in its place");
    // One undo step.
    let _ = a.update(Message::Undo);
    assert_eq!(a.canvas.shapes[0], rise());
    assert_eq!(heard(&a), before);
    assert!(!a.studio.engine.can_undo());
    // With a drawing tool too: removed, nothing drawn.
    let _ = a.update(Message::SetCanvasTool(CanvasTool::Line));
    a.view.shape_sel = vec![0];
    click(&mut a, h, false);
    click(&mut a, h, true);
    assert_eq!(a.canvas.shapes.len(), 1, "no stroke");
    assert_eq!(heard(&a), want);
}

#[test]
fn a_removed_note_comes_back_with_its_accidental_slide_and_timing_by_a_double_click_on_its_hollow_ring() {
    use crate::model::note_grips::{self, slide};
    let mut a = app();
    canvas_app(&mut a, vec![rise()]);
    let k = notes(&a).len() / 2;
    // Note k with an accidental, its own timing and a slide out.
    let (s, n) = a.note_grips_of(0).unwrap();
    let t = n[k].from;
    let step = a.shape_steps(&s).beats();
    let marked = slide::with_slide(&note_grips::with_nudge(&note_grips::accidental::with_accidental(&s, t, 1), t, Some(12.0)), t, slide::SlideSide::Out, 2.0 * step);
    a.edit_shapes("marks", vec![marked.clone()]);
    a.studio.reset_history();
    let clip = a.studio.instruments()[0].clip;
    let (before, sound) = (heard(&a), mix(&a));
    assert!(a.studio.has_slides(clip), "its slide bends");
    let (_, h) = handle(&a, k);
    click(&mut a, h, false);
    click(&mut a, h, true);
    // Removed: what it had is kept, without effect (as a shape whose note was never marked).
    let m = a.canvas.shapes[0].anchors.iter().find_map(|x| x.note.filter(|m| m.removed)).expect("kept");
    assert_eq!((m.accidental, m.nudge_ms, m.slide_out.is_some()), (Some(1), Some(12.0), true));
    let plain = note_grips::with_removed(&s, t, true);
    let r = crate::model::render::render(&[plain], &a.inst_scale(0), a.inst_steps(0), a.studio.total_ticks());
    let mut r: Vec<(i64, i64, u8)> = r.iter().map(|r| (r.key.start, r.key.length, r.key.pitch)).collect();
    r.sort_unstable();
    assert_eq!(heard(&a), r, "no slide, no accidental");
    assert!(!a.studio.has_slides(clip), "no bend");
    // A single click on the hollow ring does nothing; a double-click brings it back.
    let (_, _, p) = a.removed_marks(false)[0];
    let ring = at(&a, p);
    let _ = a.update(Message::Canvas(CanvasInput::Press { at: ring, mods: Mods::default(), double: false }));
    assert!(a.canvas.drag.is_none(), "no drag");
    let _ = a.update(Message::Canvas(CanvasInput::Release { at: ring }));
    assert_eq!(a.removed_marks(false).len(), 1);
    click(&mut a, ring, true);
    assert!(a.removed_marks(false).is_empty());
    assert_eq!(heard(&a), before, "as it was");
    assert!(a.studio.has_slides(clip));
    assert_eq!(mix(&a), sound, "bit for bit");
    // Each was one undo step.
    let _ = a.update(Message::Undo);
    assert_eq!(a.removed_marks(false).len(), 1);
    let _ = a.update(Message::Undo);
    assert_eq!(a.canvas.shapes[0], marked);
    assert!(!a.studio.engine.can_undo());
}

#[test]
fn an_old_project_with_marked_notes_loads_and_bounces_bit_for_bit() {
    use crate::model::project::Store;
    let root = crate::tempdir::TempDir::new("removed-old");
    let (studio, projects, _) = Projects::boot(Some(Store::new(root.to_path_buf())));
    let mut a = Tangents::with(studio, projects);
    canvas_app(&mut a, Vec::new());
    let s = rise();
    let n = crate::model::note_grips::grips(&s, &a.inst_scale(0), a.inst_steps(0), a.studio.total_ticks());
    let s = crate::model::note_grips::accidental::with_accidental(&s, n[2].from, -1);
    let json = serde_json::to_string(&vec![s]).unwrap();
    assert!(json.contains("accidental") && !json.contains("removed"), "as an old project has it");
    a.edit_shapes("old", serde_json::from_str(&json).unwrap());
    let (notes, sound) = (a.studio.rendered(), mix(&a));
    a.projects.save(&mut a.studio).unwrap();
    let (again, p2, _) = Projects::boot(Some(Store::new(root.to_path_buf())));
    let b = Tangents::with(again, p2);
    assert_eq!(b.canvas.shapes, a.canvas.shapes);
    assert_eq!(b.studio.rendered(), notes);
    assert_eq!(mix(&b), sound, "bit for bit");
    assert!(!serde_json::to_string(&b.canvas.shapes).unwrap().contains("removed"));
}

/// A shape whose pulse is unlocked in its panel: a ring takes its note anywhere in time and
/// pitch, a double-click on it deletes the note, one on the path begins a note there; locked
/// again its notes are the pulse's. One undo step each.
#[test]
fn an_unlocked_pulse_frees_the_note_handles_until_it_is_locked_again() {
    use crate::app::tips::TipMsg;
    let mut a = app();
    canvas_app(&mut a, vec![rise()]);
    let drawn = notes(&a);
    assert_eq!(a.pulse_locked(), Some(true), "locked as it is drawn");
    let _ = a.update(Message::Tip(TipMsg::PulseLock(false)));
    assert_eq!(a.pulse_locked(), Some(false));
    assert_eq!(notes(&a), drawn, "nothing heard to change");
    let step = a.steps().at(1);
    let q = soundcraft_time::TICKS_PER_QUARTER as f64;
    // A ring dragged by a part of a step and well off the curve: its note there, in time and in
    // pitch, the ends of the curve as they were.
    let k = drawn.len() / 2;
    let path = a.canvas.shapes[0].flatten();
    let (p, h) = handle(&a, k);
    let by = 0.37 * step as f64 / q;
    let to = at(&a, Pt::new(p.t + by, p.d + 5.0));
    drag(&mut a, &[h, Point::new(h.x + 6.0, h.y), to], Mods { alt: true, ..Mods::default() });
    let now = notes(&a);
    assert_eq!(now.len(), drawn.len());
    assert!(now[k].1 > drawn[k].1, "its pitch too: {:?} from {:?}", now[k], drawn[k]);
    assert!((now[k].0 - drawn[k].0 - (by * q).round() as i64).abs() <= 2 && (now[k].0 - drawn[k].0) % step != 0, "{:?} from {:?}", now[k], drawn[k]);
    assert!(now.iter().zip(&drawn).enumerate().all(|(i, (n, d))| i == k || n == d), "the others stay");
    let same = |x: &[Pt], y: &[Pt]| x.first() == y.first() && x.last() == y.last();
    assert!(same(&a.canvas.shapes[0].flatten(), &path));
    let moved = a.canvas.shapes[0].clone();
    // Up only, the hand a little unsteady: its time is as it was.
    let (p, h) = handle(&a, k);
    let up = at(&a, Pt::new(p.t, p.d + 3.0));
    drag(&mut a, &[h, Point::new(up.x + 4.0, up.y)], Mods::default());
    assert!(notes(&a)[k].0 == now[k].0 && notes(&a)[k].1 > now[k].1, "{:?} from {:?}", notes(&a)[k], now[k]);
    let _ = a.update(Message::Undo);
    let _ = a.update(Message::Undo);
    assert_eq!(notes(&a), drawn, "one undo step each");
    let _ = a.update(Message::Redo);
    assert_eq!(a.canvas.shapes[0], moved);
    // A double-click on a ring: gone for good, no hollow ring.
    let (_, h) = handle(&a, 1);
    let _ = a.update(Message::Canvas(CanvasInput::Press { at: h, mods: Mods::default(), double: true }));
    let _ = a.update(Message::Canvas(CanvasInput::Release { at: h }));
    let fewer = notes(&a);
    assert_eq!(fewer.len(), drawn.len() - 1);
    assert!(a.removed_marks(false).is_empty() && !fewer.contains(&drawn[1]));
    // A double-click on the path: a note right there.
    let t = drawn[1].0 as f64 / q + 0.4 * step as f64 / q;
    let d = crate::model::render::degree_on(&a.canvas.shapes[0], t).unwrap();
    let on = at(&a, Pt::new(t, d));
    let _ = a.update(Message::Canvas(CanvasInput::Press { at: on, mods: Mods::default(), double: true }));
    let _ = a.update(Message::Canvas(CanvasInput::Release { at: on }));
    let more = notes(&a);
    assert_eq!(more.len(), drawn.len(), "{more:?}");
    assert!(more.iter().any(|n| (n.0 - (t * q).round() as i64).abs() <= step / 8), "{more:?}");
    // Locked again: every note on the pulse, on the curve as it was pulled.
    let _ = a.update(Message::Tip(TipMsg::PulseLock(true)));
    let locked = notes(&a);
    assert_eq!(a.pulse_locked(), Some(true));
    assert!(more.iter().any(|n| n.0 % step != 0) && locked.iter().all(|n| n.0 % step == 0), "{locked:?}");
    assert!(locked.iter().map(|n| n.1).max() > drawn.iter().map(|n| n.1).max(), "{locked:?}");
    let _ = a.update(Message::Undo);
    assert_eq!(notes(&a), more, "one undo step");
}

/// A wave has a pulse in its panel and its lock: unlocked it shows note handles, and a ring
/// slides its note along the wave.
#[test]
fn a_wave_takes_a_pulse_and_unlocked_note_handles() {
    use crate::app::draw_aids::Common;
    use crate::app::tips::TipMsg;
    use crate::model::pulse::Pulse;
    use crate::model::wave::{Wave, WaveKind};
    let mut a = app();
    let wave = Wave::in_box(WaveKind::Sine, Pt::new(0.0, 0.1), Pt::new(4.0, 0.5), 2.0, 0);
    canvas_app(&mut a, vec![Shape::of_wave(0, wave)]);
    assert!(a.shape_pulse() == Some(Common::All(Pulse::Change)) && a.pulse_locked() == Some(true));
    assert!(a.shown_note_grips(false).is_none(), "locked: its own handles");
    let held = a.notes_of(&a.canvas.shapes[0]).len();
    let _ = a.update(Message::Tip(TipMsg::Pulse(Pulse::Fixed(None))));
    let per = a.notes_of(&a.canvas.shapes[0]).len();
    assert!(per > held, "a note a step: {per} for {held}");
    let _ = a.update(Message::Tip(TipMsg::PulseLock(false)));
    let drawn = notes(&a);
    assert_eq!(a.shown_note_grips(false).map(|g| g.len()), Some(per));
    let (p, h) = handle(&a, 2);
    let step = a.steps().at(1) as f64 / soundcraft_time::TICKS_PER_QUARTER as f64;
    let to = at(&a, Pt::new(p.t + 0.3 * step, p.d));
    drag(&mut a, &[h, Point::new(h.x + 6.0, h.y), to], Mods::default());
    let now = notes(&a);
    assert!(now[2].0 > drawn[2].0 && now[2].0 < drawn[3].0, "{now:?}");
    assert!(a.canvas.shapes[0].wave.is_some(), "a wave still");
}
