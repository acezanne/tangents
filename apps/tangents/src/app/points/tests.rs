use super::*;
use crate::app::Message;
use crate::app::keys::Nudge;
use crate::app::roll::tests_support::app;
use crate::model::shapes::Anchor;
use crate::model::transform::Mods;
use crate::state::{CanvasTool, Editor};
use crate::ui::canvas::CanvasInput;

/// Two zigzags of four points (beats 0 to 3), on degrees 0/1 and 4/5.
fn shapes() -> Vec<Shape> {
    let zig = |d: f64| Shape::new(0, (0..4).map(|k| Anchor::corner(Pt::new(f64::from(k), d + f64::from(k % 2)))).collect());
    vec![zig(0.0), zig(4.0)]
}

fn canvas_app() -> Tangents {
    let mut a = app();
    let _ = a.update(Message::SetEditor(Editor::Canvas));
    let _ = a.update(Message::Canvas(CanvasInput::Resized(iced::Size::new(1000.0, 600.0))));
    a.edit_shapes("setup", shapes());
    a.studio.reset_history();
    let _ = a.update(Message::SetCanvasTool(CanvasTool::Select));
    a
}

fn at(a: &Tangents, t: f64, d: f64) -> Point {
    let (x, y) = a.canvas_view().to_screen(Pt::new(t, d));
    Point::new(x, y)
}

fn drag(a: &mut Tangents, from: Point, to: Point) {
    let _ = a.update(Message::Canvas(CanvasInput::Press { at: from, mods: Mods::default(), double: false }));
    for k in 1..=4 {
        let f = k as f32 / 4.0;
        let p = Point::new(from.x + (to.x - from.x) * f, from.y + (to.y - from.y) * f);
        let _ = a.update(Message::Canvas(CanvasInput::Drag { at: p, mods: Mods::default() }));
    }
    let _ = a.update(Message::Canvas(CanvasInput::Release { at: to }));
}

/// A marquee over beats 1.5 to 3.5, every degree: the last two points of each shape.
fn subselect(a: &mut Tangents) {
    let (p, q) = (at(a, 1.6, 7.0), at(a, 3.4, -1.0));
    drag(a, p, q);
}

#[test]
fn a_marquee_selects_the_shapes_and_the_points_inside_it() {
    let mut a = canvas_app();
    subselect(&mut a);
    assert_eq!(a.view.shape_sel, vec![0, 1], "the shapes it touches, as ever");
    let mut p = a.points();
    p.sort_unstable();
    assert_eq!(p, vec![(0, 2), (0, 3), (1, 2), (1, 3)]);
}

#[test]
fn dragging_a_subselected_point_moves_them_all_in_one_undo_step() {
    let mut a = canvas_app();
    subselect(&mut a);
    // The grabbed point a beat later and a degree up (snapped: a hair off lands on them).
    let (from, to) = (at(&a, 2.0, 0.0), at(&a, 3.02, 1.05));
    drag(&mut a, from, to);
    let orig = shapes();
    for (i, s) in a.canvas.shapes.iter().enumerate() {
        for (k, an) in s.anchors.iter().enumerate() {
            let o = orig[i].anchors[k].at;
            let want = if k >= 2 { Pt::new(o.t + 1.0, o.d + 1.0) } else { o };
            assert!((an.at.t - want.t).abs() < 1e-9 && (an.at.d - want.d).abs() < 1e-9, "shape {i} point {k}: {:?}", an.at);
        }
    }
    let _ = a.update(Message::Undo);
    assert_eq!(a.canvas.shapes, orig, "one undo step");
    assert!(!a.studio.engine.can_undo());
}

#[test]
fn every_point_of_a_shape_moved_is_the_shape_moved() {
    let s = crate::model::tidy::tidy(&shapes()[0], Some(0.5), None);
    let all: Vec<(usize, usize)> = (0..s.anchors.len()).map(|k| (0, k)).collect();
    assert_eq!(moved_points(&[(0, s.clone())], &all, 1.0, 2.0), vec![(0, s.shifted(1.0, 2.0))], "its smoothing kept");
}

#[test]
fn the_arrows_nudge_the_subselection() {
    let mut a = canvas_app();
    subselect(&mut a);
    let _ = a.update(Message::Nudge(Nudge { steps: 0, beats: 0, semitones: 1 }));
    assert_eq!(a.canvas.shapes[0].anchors[3].at.d, 2.0);
    assert_eq!(a.canvas.shapes[0].anchors[1].at.d, 1.0, "the others stay");
}

#[test]
fn a_click_on_empty_canvas_escape_or_another_point_lets_it_go() {
    let mut a = canvas_app();
    subselect(&mut a);
    let p = at(&a, 0.5, 10.0);
    drag(&mut a, p, p);
    assert!(a.points().is_empty(), "a click on empty canvas");
    subselect(&mut a);
    let _ = a.update(Message::Escape);
    assert!(a.points().is_empty(), "escape");
    assert_eq!(a.view.shape_sel, vec![0, 1], "the shapes stay selected (escape again drops them)");
    // One shape, two of its points; a press on its first point (not subselected) drags it alone.
    let (p, q) = (at(&a, 1.6, 2.0), at(&a, 3.4, -1.0));
    drag(&mut a, p, q);
    assert_eq!(a.view.shape_sel, vec![0]);
    assert_eq!(a.points().len(), 2);
    let (from, to) = (at(&a, 0.0, 0.0), at(&a, 0.0, -1.0));
    drag(&mut a, from, to);
    assert!(a.points().is_empty(), "the subselection let go");
    assert_eq!(a.canvas.shapes[0].anchors[0].at, Pt::new(0.0, -1.0));
    assert_eq!(a.canvas.shapes[0].anchors[3].at, shapes()[0].anchors[3].at, "the others where they were");
}
