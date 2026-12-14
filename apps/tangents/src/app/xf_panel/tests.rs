use super::super::tips::TipMsg;
use super::super::xf_tests::{canvas_app, line, rendered};
use super::{from_slider, to_slider, words};
use crate::app::Message;
use crate::model::shape_xf::{Field, Xf};

fn tip(a: &mut crate::app::Tangents, m: TipMsg) {
    let _ = a.update(Message::Tip(m));
}

#[test]
fn a_slider_drag_sets_every_selected_shape_and_is_one_undo_step() {
    let mut a = canvas_app(vec![line(&[(0.0, 0.0), (1.0, 0.0)]), line(&[(2.0, 2.0), (3.0, 2.0)])]);
    let before = rendered(&a);
    a.view.shape_sel = vec![0, 1];
    assert!(!a.xf_open(), "folded while as drawn");
    for x in [0.5_f32, 1.0, 1.5, 2.0] {
        tip(&mut a, TipMsg::Xf(Field::Dx, x));
    }
    tip(&mut a, TipMsg::Done);
    assert!(a.canvas.shapes.iter().all(|s| s.xf.dx == 2.0));
    assert!(a.xf_open(), "open once moved");
    assert_ne!(rendered(&a), before);
    let _ = a.update(Message::Undo);
    assert!(a.canvas.shapes.iter().all(|s| s.xf.is_default()), "the whole drag in one step");
    assert_eq!(rendered(&a), before);
}

#[test]
fn reset_anchor_and_fold() {
    let mut a = canvas_app(vec![line(&[(0.0, 0.0), (1.0, 0.0)])]);
    a.view.shape_sel = vec![0];
    tip(&mut a, TipMsg::Xf(Field::Sy, to_slider(Field::Sy, 200.0)));
    tip(&mut a, TipMsg::Done);
    assert_eq!(a.canvas.shapes[0].xf.sy, 200.0);
    tip(&mut a, TipMsg::XfAnchor(7));
    assert_eq!(a.canvas.shapes[0].xf.anchor, 7);
    tip(&mut a, TipMsg::XfReset(Field::Sy));
    assert_eq!(a.canvas.shapes[0].xf, Xf { anchor: 7, ..Xf::default() });
    let _ = a.update(Message::Undo);
    assert_eq!(a.canvas.shapes[0].xf.sy, 200.0, "a reset is its own step");
    let _ = a.update(Message::Undo);
    assert_eq!(a.canvas.shapes[0].xf.anchor, 4, "so is the anchor");
    // A cmd-click (the slider sends the neutral value with no drag) resets in one step.
    tip(&mut a, TipMsg::Xf(Field::Sy, to_slider(Field::Sy, 100.0)));
    assert_eq!(a.canvas.shapes[0].xf.sy, 100.0);
    assert!(a.tips.drag_is_none(), "no drag left open");
    // Folding by hand.
    assert!(!a.xf_open());
    tip(&mut a, TipMsg::XfFold);
    assert!(a.xf_open());
    tip(&mut a, TipMsg::XfFold);
    assert!(!a.xf_open());
}

#[test]
fn readouts_show_values_units_and_ranges() {
    assert_eq!(words(Field::Dx, &[0.25]), "+0.25 beats");
    assert_eq!(words(Field::Dy, &[-3.0, -3.0]), "-3 st");
    assert_eq!(words(Field::Sx, &[50.0, 200.0]), "50–200 %");
    assert_eq!(words(Field::Dy, &[-3.0, 5.0]), "-3–+5 st");
    for v in [10.0, 37.5, 100.0, 250.0, 400.0] {
        assert!((from_slider(Field::Sx, to_slider(Field::Sx, v)) - v).abs() < 0.11, "{v}");
    }
    assert_eq!(from_slider(Field::Sx, to_slider(Field::Sx, 101.0)), 100.0, "a detent at 100 %");
}
