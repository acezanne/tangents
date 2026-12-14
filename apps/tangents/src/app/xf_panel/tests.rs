use super::super::tips::TipMsg;
use super::super::xf_tests::{canvas_app, line, rendered};
use crate::app::Message;
use crate::app::bind::{BoundEvent, BoundInput, drag_field, drag_through, selected_axes};
use crate::model::binding::Spec;
use crate::model::shape_xf::{Field, Xf};
use crate::ui::knob::KnobInput;

fn tip(a: &mut crate::app::Tangents, m: TipMsg) {
    let _ = a.update(Message::Tip(m));
}

/// A bound slider's input on the selected shapes' field `f`.
fn knob(a: &mut crate::app::Tangents, f: Field, input: KnobInput) {
    let axes = selected_axes(a, f);
    let _ = a.update(Message::Bound(Box::new(BoundEvent { axes, input: BoundInput::Knob(input), host: None, apply: None })));
}

#[test]
fn a_slider_drag_sets_every_selected_shape_and_is_one_undo_step() {
    let mut a = canvas_app(vec![line(&[(0.0, 0.0), (1.0, 0.0)]), line(&[(2.0, 2.0), (3.0, 2.0)])]);
    let before = rendered(&a);
    a.view.shape_sel = vec![0, 1];
    assert!(!a.xf_open(), "folded while as drawn");
    let axes = selected_axes(&a, Field::Dx);
    drag_through(&mut a, &axes, &[0.5, 1.0, 1.5, 2.0]);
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
    drag_field(&mut a, Field::Sy, 200.0);
    assert_eq!(a.canvas.shapes[0].xf.sy, 200.0);
    tip(&mut a, TipMsg::XfAnchor(7));
    assert_eq!(a.canvas.shapes[0].xf.anchor, 7);
    // A double-click (on the slider, its name or its value) puts it back: one step.
    knob(&mut a, Field::Sy, KnobInput::Reset);
    assert_eq!(a.canvas.shapes[0].xf, Xf { anchor: 7, ..Xf::default() });
    let _ = a.update(Message::Undo);
    assert_eq!(a.canvas.shapes[0].xf.sy, 200.0, "a reset is its own step");
    let _ = a.update(Message::Undo);
    assert_eq!(a.canvas.shapes[0].xf.anchor, 4, "so is the anchor");
    assert!(!a.bind.held(), "no drag left open");
    // Folding by hand.
    knob(&mut a, Field::Sy, KnobInput::Reset);
    assert!(!a.xf_open());
    tip(&mut a, TipMsg::XfFold);
    assert!(a.xf_open());
    tip(&mut a, TipMsg::XfFold);
    assert!(!a.xf_open());
}

#[test]
fn readouts_show_values_units_and_ranges() {
    let s = |f| Spec::of_field(f);
    assert_eq!(s(Field::Dx).texts(&[0.25]), "+0.25 beats");
    assert_eq!(s(Field::Dy).texts(&[-3.0, -3.0]), "-3 st");
    assert_eq!(s(Field::Sx).texts(&[50.0, 200.0]), "50–200 %");
    assert_eq!(s(Field::Dy).texts(&[-3.0, 5.0]), "-3–+5 st");
    for v in [10.0, 37.5, 100.0, 250.0, 400.0] {
        assert!((s(Field::Sx).value(s(Field::Sx).norm(v)) - v).abs() < 0.11, "{v}");
    }
    assert_eq!(s(Field::Sx).value(s(Field::Sx).norm(101.0)), 100.0, "a detent at 100 %");
}
