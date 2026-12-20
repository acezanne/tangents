//! Pick mode on the xy pads, through the window's real widgets: every pad offers a box for its
//! x parameter and one for its y; a click on one connects the curve to that parameter alone,
//! as a click on a slider does.

use crate::app::context::CtxMsg;
use crate::app::{Message, Tangents};
use crate::look::Look;
use crate::model::matrix::{Source, What};
use crate::model::shapes::{Anchor, Pt, Shape};
use crate::state::Editor;
use iced::advanced::widget::{Id, Operation};
use iced::{Point, Rectangle};

/// The window's texts that begin with `lead`, and where they are.
fn labels(look: &mut Look, lead: &str) -> Vec<(String, Rectangle)> {
    struct Found<'a>(&'a str, Vec<(String, Rectangle)>);
    impl Operation for Found<'_> {
        fn traverse(&mut self, operate: &mut dyn FnMut(&mut dyn Operation)) {
            operate(self);
        }
        fn text(&mut self, _id: Option<&Id>, bounds: Rectangle, text: &str) {
            if text.starts_with(self.0) {
                self.1.push((text.to_string(), bounds));
            }
        }
    }
    let mut f = Found(lead, Vec::new());
    look.operate(&mut f);
    f.1
}

/// The canvas with a modulation curve over two bars, the inspector open on the first
/// instrument (the synth: its pads).
fn window() -> Option<Look> {
    let mut look = Look::new(Tangents::boot(None)).ok()?;
    let _ = look.app.update(Message::SetEditor(Editor::Canvas));
    if !look.app.view.synth_open {
        let _ = look.app.update(Message::ToggleSynthPane);
    }
    let curve = Shape { mod_curve: true, ..Shape::new(0, vec![Anchor::corner(Pt::new(0.0, 0.0)), Anchor::corner(Pt::new(8.0, 6.0))]) };
    look.app.edit_shapes("setup", vec![curve]);
    look.app.studio.reset_history();
    look.settle(&[]);
    Some(look)
}

#[test]
fn in_pick_mode_a_pad_offers_its_x_and_its_y_and_a_click_binds_the_curve_to_that_one() {
    let Some(mut look) = window() else {
        eprintln!("no GPU: skipped");
        return;
    };
    // Outside pick mode: no boxes.
    assert!(labels(&mut look, "x · ").is_empty() && labels(&mut look, "y · ").is_empty());
    let _ = look.app.update(Message::Ctx(CtxMsg::AddTarget(0)));
    look.settle(&[]);
    let (xs, ys) = (labels(&mut look, "x · "), labels(&mut look, "y · "));
    assert!(!xs.is_empty() && xs.len() == ys.len(), "a box for each axis of every pad: {xs:?} {ys:?}");
    for (words, _) in xs.iter().chain(&ys) {
        assert_eq!(*words, words.to_lowercase(), "lowercase");
        assert!(words.len() > 4, "the parameter's name: {words}");
    }
    // Every kind of pad has them: the sends pad in the head, the synth's own below.
    assert!(xs.len() >= 2, "{xs:?}");
    // The last pad's two boxes (a synth pad: two of its parameters): apart, never the same one.
    let ((xw, xb), (yw, yb)) = (xs[xs.len() - 1].clone(), ys[ys.len() - 1].clone());
    assert!(xw[4..] != yw[4..] && !xb.intersects(&yb), "{xw} at {xb:?}, {yw} at {yb:?}");
    // A click on x: the curve on the pad's x parameter alone, pick mode over.
    let at = Point::new(xb.center_x(), xb.center_y());
    look.step(&format!("click={},{}", at.x, at.y)).unwrap();
    let a = &mut look.app;
    assert!(a.ctx.picking.is_none() && a.ctx.axes.is_empty(), "picked at once: no axis asked for");
    let rows = a.projects.meta.matrix.rows.clone();
    assert_eq!(rows.len(), 1, "one row");
    assert_eq!(rows[0].source, Source::Shape { index: 0 });
    assert_eq!(rows[0].targets.len(), 1, "that parameter alone");
    let target = rows[0].targets[0].target.clone();
    let offer = a.matrix_offers().into_iter().find(|o| o.target == target).expect("one of the matrix's own targets");
    assert_eq!(format!("x · {}", offer.param.to_lowercase()), xw, "the one its box named");
    // It is applied: the row plays (its source and its target are there) and the table the
    // player moves parameters by has the parameter on it.
    assert!(matches!(target.what, What::Param { .. }), "a sound parameter: {target:?}");
    assert!(a.source_status(&rows[0].source).is_none());
    let m = a.resolve_target(&target).expect("the matrix reaches it");
    let table = a.matrix.table.as_ref().expect("the matrix's table, compiled");
    assert!(table.targets().iter().any(|x| x.track == m.track && x.param == m.param), "the player moves the parameter by the curve");
    // One undo step.
    let _ = a.update(Message::Undo);
    assert!(a.projects.meta.matrix.rows.is_empty());
    // And y, on its own parameter.
    let _ = a.update(Message::Ctx(CtxMsg::AddTarget(0)));
    look.settle(&[]);
    let at = Point::new(yb.center_x(), yb.center_y());
    look.step(&format!("click={},{}", at.x, at.y)).unwrap();
    let rows = &look.app.projects.meta.matrix.rows;
    assert_eq!(rows.len(), 1);
    let other = look.app.matrix_offers().into_iter().find(|o| o.target == rows[0].targets[0].target).unwrap();
    assert_eq!(format!("y · {}", other.param.to_lowercase()), yw);
    assert_ne!(rows[0].targets[0].target, target);
    // Out of pick mode the boxes are gone and the pad is a pad again.
    look.settle(&[]);
    assert!(labels(&mut look, "x · ").is_empty());
}
