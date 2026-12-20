//! A note handle's length menu in the app.

use super::super::context::{CtxMsg, MenuKind};
use super::super::roll::tests_support::app;
use crate::app::{Message, Tangents};
use crate::model::note_grips::len_at;
use crate::model::shapes::{Anchor, Pt, Shape};
use crate::state::{CanvasTool, Editor};
use crate::ui::canvas::CanvasInput;
use crate::ui::note_len::STOPS;
use iced::Point;

const Q: i64 = soundcraft_time::TICKS_PER_QUARTER;

/// Steps: two beats, one beat, three beats.
fn stairs() -> Shape {
    let runs = [(0.0, 2.0, 0.0), (2.0, 3.0, 2.0), (3.0, 6.0, 4.0)];
    Shape::new(0, runs.iter().flat_map(|&(a, b, d)| [Anchor::corner(Pt::new(a, d)), Anchor::corner(Pt::new(b, d))]).collect())
}

fn setup() -> Tangents {
    let mut a = app();
    let _ = a.update(Message::SetEditor(Editor::Canvas));
    let _ = a.update(Message::Canvas(CanvasInput::Resized(iced::Size::new(1000.0, 600.0))));
    let _ = a.update(Message::SetCanvasTool(CanvasTool::Select));
    a.studio.action("bars", |s, k| s.set_bars(k, 2)).unwrap();
    a.sync();
    a.edit_shapes("setup", vec![stairs()]);
    a.studio.reset_history();
    a.view.shape_sel = vec![0];
    a
}

fn handle(a: &Tangents, k: usize) -> Point {
    let h = a.shown_note_grips(false).unwrap()[k];
    let (x, y) = a.canvas_view().to_screen(h.at);
    Point::new(x, y)
}

fn lengths(a: &Tangents) -> Vec<i64> {
    a.note_grips_of(0).unwrap().1.iter().map(|n| n.key.length).collect()
}

fn set(a: &mut Tangents, stop: usize) {
    let _ = a.update(Message::Ctx(CtxMsg::NoteLen(stop)));
}

#[test]
fn a_right_click_on_a_note_handle_opens_its_length_menu_and_elsewhere_the_usual_one() {
    let mut a = setup();
    let h = handle(&a, 1);
    let _ = a.update(Message::Canvas(CanvasInput::Context { at: h, window: Point::new(400.0, 300.0) }));
    assert!(matches!(a.ctx.menu.as_ref().map(|m| &m.kind), Some(MenuKind::NoteLen { shape: 0, from }) if *from == 2.0), "{:?}", a.ctx.menu);
    assert_eq!(a.note_len_of(0, 2.0), None, "as long as the path holds it: the dash");
    // The grip at the end of its line too.
    let end = a.shown_note_grips(false).unwrap()[1];
    let (x, y) = crate::model::canvas::note_end(a.canvas_view(), &end);
    a.ctx.menu = None;
    let _ = a.update(Message::Canvas(CanvasInput::Context { at: Point::new(x, y), window: Point::new(400.0, 300.0) }));
    assert!(matches!(a.ctx.menu.as_ref().map(|m| &m.kind), Some(MenuKind::NoteLen { .. })));
    // Escape closes it.
    assert!(a.ctx_escape() && a.ctx.menu.is_none());
    // Away from the handles: the arrangement's menu.
    let _ = a.update(Message::Canvas(CanvasInput::Context { at: Point::new(h.x + 40.0, h.y + 60.0), window: Point::new(400.0, 300.0) }));
    assert!(matches!(a.ctx.menu.as_ref().map(|m| &m.kind), Some(MenuKind::Arrange { .. })));
}

#[test]
fn choosing_a_value_gives_the_note_that_length_in_place_down_to_a_thirty_second() {
    let mut a = setup();
    let before = a.canvas.shapes[0].clone();
    let h = handle(&a, 2);
    let _ = a.update(Message::Canvas(CanvasInput::Context { at: h, window: Point::new(400.0, 300.0) }));
    // One press dragged over three values, the last a dotted quarter (stop 4).
    for stop in [2, 3, 4] {
        set(&mut a, stop);
    }
    let _ = a.update(Message::Ctx(CtxMsg::NoteLenEnd));
    assert_eq!(lengths(&a), vec![2 * Q, Q, Q * 3 / 2], "the others as they were");
    assert_eq!(a.note_len_of(0, 3.0), Some(1.5));
    assert_eq!(a.canvas.shapes[0].flatten(), before.flatten(), "the path unchanged: in place");
    // The last stop: a thirty-second.
    set(&mut a, STOPS - 1);
    let _ = a.update(Message::Ctx(CtxMsg::NoteLenEnd));
    assert_eq!(lengths(&a)[2], Q / 8);
    // A triplet (off the grid) is held exactly.
    set(&mut a, 8);
    let _ = a.update(Message::Ctx(CtxMsg::NoteLenEnd));
    assert_eq!(lengths(&a)[2], Q * 2 / 3);
    // Each press was one undo step.
    let _ = a.update(Message::Undo);
    assert_eq!(lengths(&a)[2], Q / 8);
    let _ = a.update(Message::Undo);
    assert_eq!(a.note_len_of(0, 3.0), Some(1.5), "the three values of the first press: one step");
    let _ = a.update(Message::Undo);
    assert_eq!(a.canvas.shapes[0], before);
    assert!(!a.studio.engine.can_undo());
    // The dash takes the note's own length away again.
    set(&mut a, 6);
    let _ = a.update(Message::Ctx(CtxMsg::NoteLenEnd));
    assert_eq!(len_at(&a.canvas.shapes[0], 3.0), Some(1.0));
    set(&mut a, 0);
    assert_eq!(a.canvas.shapes[0], before, "nothing kept on the note");
}
