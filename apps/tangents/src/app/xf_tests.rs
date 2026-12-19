//! Shapes' offset and scale in the app (see `model::shape_xf`): what plays, what is picked and
//! where edits land.

use super::roll::tests_support::app;
use super::{Message, Tangents};
use crate::model::bars::BarStep;
use crate::model::notes::NoteKey;
use crate::model::shape_xf::Xf;
use crate::model::shapes::{Anchor, Pt, Shape};
use crate::model::transform::Mods;
use crate::state::{CanvasTool, Editor};
use crate::ui::canvas::CanvasInput;
use iced::Point;

const Q: i64 = soundcraft_time::TICKS_PER_QUARTER;

pub(super) fn canvas_app(shapes: Vec<Shape>) -> Tangents {
    let mut a = app();
    let _ = a.update(Message::SetEditor(Editor::Canvas));
    let _ = a.update(Message::Canvas(CanvasInput::Resized(iced::Size::new(1000.0, 600.0))));
    let _ = a.update(Message::SetCanvasTool(CanvasTool::Select));
    a.edit_shapes("setup", shapes);
    a.studio.reset_history();
    a
}

pub(super) fn line(pts: &[(f64, f64)]) -> Shape {
    Shape::new(0, pts.iter().map(|&(t, d)| Anchor::corner(Pt::new(t, d))).collect())
}

pub(super) fn rendered(a: &Tangents) -> Vec<NoteKey> {
    let mut v: Vec<NoteKey> = a.studio.rendered().into_iter().map(|r| r.key).collect();
    v.sort();
    v
}

fn at(a: &Tangents, t: f64, d: f64) -> Point {
    let (x, y) = a.canvas_view().to_screen(Pt::new(t, d));
    Point::new(x, y)
}

fn drag(a: &mut Tangents, pts: &[Point]) {
    // Ctrl: a highlighted curve's anchors, not its note handles (see `note_handles`).
    let mods = Mods { ctrl: true, ..Mods::default() };
    let _ = a.update(Message::Canvas(CanvasInput::Press { at: pts[0], mods, double: false }));
    for p in &pts[1..] {
        let _ = a.update(Message::Canvas(CanvasInput::Drag { at: *p, mods }));
    }
    let _ = a.update(Message::Canvas(CanvasInput::Release { at: pts[pts.len() - 1] }));
}

/// Shape 0 given `xf` (one undo step).
pub(super) fn set_xf(a: &mut Tangents, xf: Xf) {
    let mut all = a.canvas.shapes.clone();
    all[0].xf = xf;
    a.edit_shapes("xf", all);
}

#[test]
fn neutral_renders_exactly_as_before_and_an_anchor_alone_changes_nothing() {
    let shapes = vec![line(&[(0.0, 0.0), (1.0, 0.0), (1.0, 3.0), (2.5, 4.0)]), line(&[(0.5, 2.0), (3.0, -2.0)])];
    let a = canvas_app(shapes.clone());
    let before = rendered(&a);
    assert!(!before.is_empty());
    let mut b = canvas_app(shapes);
    set_xf(&mut b, Xf { anchor: 2, ..Xf::default() });
    assert_eq!(rendered(&b), before, "bit-identical");
    assert!(matches!(b.shown_shapes(), std::borrow::Cow::Borrowed(_)));
}

#[test]
fn the_offset_moves_the_notes_and_undo_takes_it_back() {
    let mut a = canvas_app(vec![line(&[(0.0, 0.0), (1.0, 0.0)])]);
    let before = rendered(&a);
    set_xf(&mut a, Xf { dx: 2.0, dy: 12.0, ..Xf::default() });
    let after = rendered(&a);
    assert_eq!(after.len(), before.len());
    assert_eq!((after[0].pitch, after[0].start), (before[0].pitch + 12, before[0].start + 2 * Q));
    let _ = a.update(Message::Undo);
    assert_eq!(rendered(&a), before);
    assert!(a.canvas.shapes[0].xf.is_default());
}

#[test]
fn the_shape_is_picked_where_it_shows_and_a_move_follows_the_pointer() {
    let mut a = canvas_app(vec![line(&[(0.0, 0.0), (2.0, 0.0)])]);
    set_xf(&mut a, Xf { dx: 4.0, ..Xf::default() });
    // Where it was drawn there is nothing now; where it shows, it is.
    let _ = a.update(Message::Canvas(CanvasInput::Press { at: at(&a, 1.0, 0.0), mods: Mods::default(), double: false }));
    let _ = a.update(Message::Canvas(CanvasInput::Release { at: at(&a, 1.0, 0.0) }));
    assert!(a.view.shape_sel.is_empty());
    let pts = [at(&a, 5.0, 0.0), at(&a, 5.5, 0.0), at(&a, 6.0, 0.0)];
    drag(&mut a, &pts);
    assert_eq!(a.view.shape_sel, vec![0]);
    // Moved a beat; its offset stays.
    let s = &a.canvas.shapes[0];
    assert_eq!(s.anchors[0].at, Pt::new(1.0, 0.0));
    assert_eq!(s.xf.dx, 4.0);
    assert_eq!(a.shown_shape(0).unwrap().anchors[0].at, Pt::new(5.0, 0.0));
}

#[test]
fn an_anchor_dragged_on_a_scaled_shape_lands_under_the_pointer() {
    let mut a = canvas_app(vec![line(&[(0.0, 0.0), (2.0, 0.0), (4.0, 2.0)])]);
    set_xf(&mut a, Xf { sx: 50.0, sy: 200.0, anchor: 6, ..Xf::default() });
    a.view.snap = false;
    let shown = a.shown_shape(0).unwrap();
    // Select it, then its last anchor, and drag that.
    let mid = shown.anchors[1].at;
    let p = at(&a, mid.t, mid.d);
    drag(&mut a, &[p]);
    let end = shown.anchors[2].at;
    let to = Pt::new(end.t + 0.5, end.d - 1.0);
    let pts = [at(&a, end.t, end.d), at(&a, (end.t + to.t) / 2.0, end.d), at(&a, to.t, to.d)];
    drag(&mut a, &pts);
    let now = a.shown_shape(0).unwrap();
    let got = now.anchors[2].at;
    let v = a.canvas_view();
    let (gx, gy) = v.to_screen(got);
    let (wx, wy) = v.to_screen(to);
    assert!((gx - wx).abs() < 1.0 && (gy - wy).abs() < 1.0, "{got:?} vs {to:?}");
    // The other anchors stay where they showed.
    let (ox, oy) = v.to_screen(now.anchors[0].at);
    let (px, py) = v.to_screen(shown.anchors[0].at);
    assert!((ox - px).abs() < 1.0 && (oy - py).abs() < 1.0);
}

#[test]
fn bars_duplicates_copies_and_layers_keep_the_transform() {
    let xf = Xf { dx: 0.5, dy: -3.0, sx: 150.0, sy: 80.0, anchor: 1 };
    let mut a = canvas_app(vec![line(&[(0.0, 0.0), (2.0, 2.0)])]);
    set_xf(&mut a, xf);
    let _ = a.update(Message::Canvas(CanvasInput::Bars(BarStep::Double)));
    assert!(a.canvas.shapes.len() >= 2 && a.canvas.shapes.iter().all(|s| s.xf == xf), "×2");
    let _ = a.update(Message::Canvas(CanvasInput::Bars(BarStep::Halve)));
    assert!(a.canvas.shapes.iter().all(|s| s.xf == xf), "/2");
    let _ = a.update(Message::Canvas(CanvasInput::Bars(BarStep::Add)));
    assert!(a.canvas.shapes.iter().all(|s| s.xf == xf), "+1");
    a.view.shape_sel = vec![0];
    a.duplicate();
    let n = a.canvas.shapes.len();
    assert_eq!(a.canvas.shapes[n - 1].xf, xf, "duplicate");
    assert_ne!(a.canvas.shapes[n - 1].id, a.canvas.shapes[0].id);
    a.view.shape_sel = vec![0];
    a.move_layer(None);
    assert!(a.canvas.shapes[0].mod_curve && a.canvas.shapes[0].xf == xf, "made a curve");
}

#[test]
fn a_curve_s_offset_and_scale_change_what_it_sends() {
    let mut c = line(&[(0.0, 0.0), (4.0, 4.0)]);
    c.mod_curve = true;
    let mut a = canvas_app(vec![c]);
    let src = crate::model::matrix::Source::Shape { index: 0 };
    let before = a.source_signal(&src).unwrap();
    // Half as tall about its bottom: it reaches half way.
    set_xf(&mut a, Xf { sy: 50.0, anchor: 7, ..Xf::default() });
    let half = a.source_signal(&src).unwrap();
    let top = |s: &[f32]| s.iter().copied().fold(0.0_f32, f32::max);
    assert!((top(&before) - 1.0).abs() < 0.01 && (top(&half) - 0.5).abs() < 0.02, "{} {}", top(&before), top(&half));
    // Later by two beats: it starts rising two beats later.
    set_xf(&mut a, Xf { dx: 2.0, ..Xf::default() });
    let later = a.source_signal(&src).unwrap();
    let rise = |s: &[f32]| s.iter().position(|v| *v > 0.1).unwrap_or(0);
    assert!(rise(&later) > rise(&before));
}

#[test]
fn a_shape_cut_with_the_knife_stays_where_it_showed() {
    let mut a = canvas_app(vec![line(&[(0.0, 0.0), (4.0, 0.0)])]);
    set_xf(&mut a, Xf { sx: 50.0, dx: 1.0, ..Xf::default() });
    a.view.snap = false;
    let shown = a.shown_shape(0).unwrap().bounds().unwrap();
    let _ = a.update(Message::SetCanvasTool(CanvasTool::Knife));
    let p = at(&a, (shown.0 + shown.1) / 2.0, 0.0);
    let _ = a.update(Message::Canvas(CanvasInput::Press { at: p, mods: Mods::default(), double: false }));
    let _ = a.update(Message::Canvas(CanvasInput::Release { at: p }));
    assert_eq!(a.canvas.shapes.len(), 2);
    let pieces: Vec<(f64, f64)> = (0..2).map(|i| a.shown_shape(i).unwrap().bounds().map(|b| (b.0, b.1)).unwrap()).collect();
    let lo = pieces.iter().map(|p| p.0).fold(f64::INFINITY, f64::min);
    let hi = pieces.iter().map(|p| p.1).fold(f64::NEG_INFINITY, f64::max);
    assert!((lo - shown.0).abs() < 1e-6 && (hi - shown.1).abs() < 1e-6, "{pieces:?} vs {shown:?}");
}
