use super::*;
use crate::app::roll::tests_support::app;
use crate::model::shapes::{Anchor, Pt};
use crate::state::{CanvasTool, Editor};
use iced::Rectangle;
use iced::advanced::widget::{Id, Operation};

fn curve(inst: usize) -> Shape {
    Shape::new(inst, crate::model::shapes::smooth(&[Pt::new(4.0, 0.0), Pt::new(5.0, 3.0), Pt::new(6.0, 0.0)]))
}

#[test]
fn the_head_stacks_what_and_whose_over_where_and_how_long() {
    assert_eq!(head_lines("curve · synth 3 · 2.1 · 3.75 beats · vel 100"), ("curve · synth 3".into(), Some("2.1 · 3.75 beats".into())));
    assert_eq!(head_lines("3 shapes"), ("3 shapes".into(), None));
}

#[test]
fn the_panel_is_as_wide_as_its_sliders_whatever_is_open_and_every_slider_row_is_two_lines() {
    let mut a = app();
    let _ = a.update(Message::SetEditor(Editor::Canvas));
    let mut brush = curve(0);
    brush.ink = Some(Box::new(crate::model::ink::Ink::drawn(&[(0.0, 0.0), (10.0, 4.0), (30.0, 0.0)], &[0.0, 0.1, 0.2], 0.5, None, 0.1)));
    let block = Shape::of_block(0, crate::model::block::Block::new(Pt::new(0.0, 0.0), Pt::new(2.0, 4.0)));
    let line = Shape::new(0, vec![Anchor::corner(Pt::new(0.0, 5.0)), Anchor::corner(Pt::new(2.0, 5.0))]);
    a.edit_shapes("setup", vec![curve(0), brush, block, line]);
    assert!(a.shape_panel().is_none(), "nothing selected: none");
    let names = |a: &Tangents| -> Vec<String> { a.shape_panel().unwrap().2.into_iter().map(|m| m.0).collect() };
    let gaps = |a: &Tangents, of: &[&str]| {
        let (size, _, marks) = a.shape_panel().unwrap();
        assert_eq!(size.0, PANEL_W);
        assert_eq!(PANEL_W, SLIDER_W + 2.0 * PANEL_PAD, "the sliders set the width");
        for w in marks.windows(2) {
            if of.contains(&w[0].0.as_str()) {
                assert_eq!(w[1].1 - w[0].1, STACK_H + ROW_GAP, "{}: its name's line, then its slider's", w[0].0);
            }
        }
        size.1
    };
    // A curve: the head's two lines, its toggles, three sliders.
    a.view.shape_sel = vec![0];
    assert_eq!(names(&a), ["title", "place", "toggles", "more toggles", "velocity", "smooth", "simplify"]);
    let plain = gaps(&a, &["velocity", "smooth", "simplify"]);
    // Its transform open: the section under them, the panel no wider.
    let _ = a.update(Message::Tip(crate::app::tips::TipMsg::XfFold));
    let open = names(&a);
    assert!(open.ends_with(&["transform", "x offset", "y offset", "anchor", "x scale", "y scale"].map(String::from)), "{open:?}");
    assert!(gaps(&a, &["x offset", "y offset", "x scale"]) > plain);
    // A physics tangent, open: its chips, its four settings, its target.
    let _ = a.update(Message::Phys(crate::app::physics::PhysMsg::Add));
    let with = names(&a);
    for n in ["physics", "tangents", "gravity", "inertia", "friction", "attraction", "target"] {
        assert!(with.iter().any(|x| x == n), "{n} in {with:?}");
    }
    gaps(&a, &["gravity", "inertia", "friction", "attraction"]);
    // A brush stroke, a block chord, several at once.
    a.view.shape_sel = vec![1];
    assert!(names(&a).ends_with(&["expression".to_string(), "tip".to_string()]));
    gaps(&a, &["expression"]);
    a.view.shape_sel = vec![2];
    assert!(names(&a).ends_with(&["steps".to_string(), "roll".to_string(), "chord".to_string()]), "{:?}", names(&a));
    gaps(&a, &["steps", "roll"]);
    a.view.shape_sel = vec![0, 1, 2, 3];
    assert_eq!(names(&a)[0], "title");
    gaps(&a, &["velocity"]);
}

/// The panel's box and its texts' (in the window).
#[derive(Default)]
struct Seen {
    panel: Option<Rectangle>,
    texts: Vec<(String, Rectangle)>,
}

impl Operation for Seen {
    fn traverse(&mut self, operate: &mut dyn FnMut(&mut dyn Operation)) {
        operate(self);
    }
    fn container(&mut self, id: Option<&Id>, bounds: Rectangle) {
        if id == Some(&Id::new(PANEL_ID)) {
            self.panel = Some(bounds);
        }
    }
    fn text(&mut self, _id: Option<&Id>, bounds: Rectangle, text: &str) {
        self.texts.push((text.to_string(), bounds));
    }
}

/// In the window, small and large, the inspector open and shut, a drawing tool on (its options'
/// strip beside the rail): the panel stands between the strip and the canvas, over neither;
/// each slider's name stands at the panel's left with its readout at the right on one line, the
/// next row a slider's height under it.
#[test]
fn in_the_window_the_narrow_panel_stands_clear_of_the_rails_options_and_the_canvas() {
    for size in ["960x640", "1440x900"] {
        for inspector in [true, false] {
            let Ok(mut look) = crate::look::Look::new(Tangents::boot(None)) else {
                eprintln!("no GPU: skipped");
                return;
            };
            let what = format!("{size}, inspector {inspector}");
            look.step(&format!("size={size}")).unwrap();
            let _ = look.app.update(Message::SetEditor(Editor::Canvas));
            if look.app.view.synth_open != inspector {
                let _ = look.app.update(Message::ToggleSynthPane);
            }
            look.app.edit_shapes("setup", vec![curve(0)]);
            look.app.view.shape_sel = vec![0];
            let _ = look.app.update(Message::Tip(crate::app::tips::TipMsg::XfFold));
            for tool in [CanvasTool::Brush, CanvasTool::Wave, CanvasTool::Select] {
                let _ = look.app.update(Message::SetCanvasTool(tool));
                look.app.view.shape_sel = vec![0];
                look.settle(&[]);
                let mut seen = Seen::default();
                look.operate(&mut seen);
                let panel = seen.panel.unwrap_or_else(|| panic!("{what}: the panel"));
                let (ox, _) = look.app.canvas_origin();
                assert!((panel.width - PANEL_W).abs() < 0.5, "{what}: {panel:?}");
                assert!(panel.x + panel.width <= ox + 0.01, "{what}, {tool:?}: the panel to {}, the canvas from {ox}", panel.x + panel.width);
                // The rail and its options' strip (where they are drawn, see `tools`).
                let (_, oy) = look.app.canvas_origin();
                let own = Rectangle { x: panel.x - ox, y: panel.y - oy, ..panel };
                for t in look.app.tools_in_canvas() {
                    assert!(!t.intersects(&own), "{what}, {tool:?}: the panel {own:?} over the tools' {t:?}");
                }
                if look.app.view.reserve() >= crate::state::PANEL_ROOM {
                    let strip = look.app.submenu_at().0 + theme::RAIL_W;
                    assert!(panel.x >= strip, "{what}, {tool:?}: the panel from {}, the strip to {strip}", panel.x);
                }
                // The rows: name left, readout right, on one line; the next a row down.
                let inside: Vec<&(String, Rectangle)> =
                    seen.texts.iter().filter(|t| t.1.x >= panel.x && t.1.x < panel.x + panel.width && t.1.y >= panel.y).collect();
                let of = |w: &str| inside.iter().find(|t| t.0 == w).unwrap_or_else(|| panic!("{what}: `{w}` in the panel")).1;
                let (vel, value, smooth) = (of("velocity"), of("100"), of("smooth"));
                assert!((vel.x - (panel.x + PANEL_PAD)).abs() < 0.5, "{what}: {vel:?}");
                assert!((value.x + value.width - (panel.x + PANEL_W - PANEL_PAD)).abs() < 0.5, "{what}: the readout ends with the slider: {value:?}");
                assert!(
                    (value.center_y() - vel.center_y()).abs() < 1.0 && (smooth.y - vel.y - STACK_H - ROW_GAP).abs() < 0.5,
                    "{what}: {vel:?} {value:?} {smooth:?}"
                );
                assert!(inside.iter().all(|t| t.1.x + t.1.width <= panel.x + PANEL_W - PANEL_PAD + 0.5), "{what}: every word inside: {inside:?}");
            }
        }
    }
}
