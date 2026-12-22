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
    a.view.canvas_tool = CanvasTool::Select;
    assert!(a.shape_panel().is_none(), "nothing selected: none");
    let names = |a: &Tangents| -> Vec<String> { a.shape_panel().unwrap().2.into_iter().map(|m| m.0).collect() };
    let gaps = |a: &Tangents, of: &[&str]| {
        let (size, _, marks) = a.shape_panel().unwrap();
        assert_eq!(size.0, PANEL_W);
        assert_eq!(PANEL_W, SLIDER_W + 2.0 * PANEL_PAD + REACH, "the head's toggles set the room kept, the owner's line the rest");
        for w in marks.windows(2) {
            if of.contains(&w[0].0.as_str()) {
                assert_eq!(w[1].1 - w[0].1, STACK_H + ROW_GAP, "{}: its name's line, then its slider's", w[0].0);
            }
        }
        size.1
    };
    // A curve: the head's two lines, its toggles, three sliders.
    a.view.shape_sel = vec![0];
    assert_eq!(names(&a), ["title", "place", "toggles", "more toggles", "aids", "mirror", "velocity", "smooth", "simplify"]);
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
    toggles: Option<Rectangle>,
    texts: Vec<(String, Rectangle)>,
    /// The words from the panel on (it is a layer over the window: the margin's words it lies
    /// over come before it).
    panel_from: usize,
}

impl Operation for Seen {
    fn traverse(&mut self, operate: &mut dyn FnMut(&mut dyn Operation)) {
        operate(self);
    }
    fn container(&mut self, id: Option<&Id>, bounds: Rectangle) {
        if id == Some(&Id::new(PANEL_ID)) {
            self.panel = Some(bounds);
            self.panel_from = self.texts.len();
        }
        if id == Some(&Id::new(TOGGLES_ID)) {
            self.toggles = Some(bounds);
        }
    }
    fn text(&mut self, _id: Option<&Id>, bounds: Rectangle, text: &str) {
        self.texts.push((text.to_string(), bounds));
    }
}

/// In the window, small and large, the inspector open and shut: with a drawing tool on (its
/// options' strip beside the rail) there is no panel; with the select tool the panel ends on
/// its line by the canvas (see `tool_row`), not over the tools' row; each slider's name stands at the panel's
/// left with its readout at the right on one line, the next row a slider's height under it.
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
                let _ = look.app.update(Message::SetCanvasTool(tool));
                look.settle(&[]);
                let mut seen = Seen::default();
                look.operate(&mut seen);
                if tool != CanvasTool::Select {
                    assert!(seen.panel.is_none(), "{what}, {tool:?}: no panel with a drawing tool");
                    let strip = look.app.submenu_at().0 + theme::RAIL_W;
                    assert!(strip <= look.app.canvas_origin().0, "{what}, {tool:?}: the strip to {strip}");
                    continue;
                }
                let panel = seen.panel.unwrap_or_else(|| panic!("{what}: the panel"));
                // (Taller than the room down to the zoom corner, it scrolls: what shows of it.)
                let shown = Rectangle { height: panel.height.min(look.app.panel_room()), ..panel };
                let (ox, _) = look.app.canvas_origin();
                assert!((panel.width - PANEL_W).abs() < 0.5, "{what}: {panel:?}");
                let line = look.app.panel_line();
                assert!(line <= ox || look.app.panel_over_margin(), "{what}: clear of the margin where there is room");
                assert!((panel.x + panel.width - line).abs() < 0.5, "{what}, {tool:?}: the panel to {}, the line at {line}", panel.x + panel.width);
                // The row (where it is drawn, see `tool_row`): not under the panel.
                for t in look.app.tools_in_window() {
                    assert!(!t.intersects(&shown), "{what}, {tool:?}: the panel {shown:?} over the tools' {t:?}");
                }
                // The rows: name left, readout right, on one line; the next a row down.
                let inside: Vec<&(String, Rectangle)> =
                    seen.texts[seen.panel_from..].iter().filter(|t| t.1.x >= panel.x && t.1.x < panel.x + panel.width && t.1.y >= panel.y).collect();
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

/// Mirror and invert are in the panel, under its head: a click there flips the selection (one
/// undo step); with nothing selected there is no panel and nothing there to press.
#[test]
fn mirror_and_invert_in_the_panel_act_on_the_selection() {
    let Ok(mut look) = crate::look::Look::new(Tangents::boot(None)) else {
        eprintln!("no GPU: skipped");
        return;
    };
    look.step("size=1440x900").unwrap();
    let _ = look.app.update(Message::SetEditor(Editor::Canvas));
    // (Lopsided, so either mirror changes it.)
    let lop = Shape::new(0, crate::model::shapes::smooth(&[Pt::new(4.0, 0.0), Pt::new(4.5, 3.0), Pt::new(6.0, 1.0)]));
    look.app.edit_shapes("setup", vec![lop, curve(0)]);
    look.app.view.shape_sel = vec![0];
    let _ = look.app.update(Message::SetCanvasTool(CanvasTool::Select));
    look.settle(&[]);
    let mut seen = Seen::default();
    look.operate(&mut seen);
    let panel = seen.panel.expect("the panel");
    let (_, _, marks) = look.app.shape_panel().unwrap();
    let names: Vec<&str> = marks.iter().map(|m| m.0.as_str()).collect();
    let after_head = names.iter().position(|n| *n == "mirror").expect("a mirror row");
    assert!(names[..after_head].iter().all(|n| ["title", "place", "toggles", "more toggles", "aids"].contains(n)), "right under the head: {names:?}");
    let y = panel.y + marks[after_head].1 + MIRROR_H / 2.0;
    let (time, pitch) = (iced::Point::new(panel.x + PANEL_PAD + MIRROR_H / 2.0, y), iced::Point::new(panel.x + PANEL_PAD + MIRROR_H * 1.5 + 4.0, y));
    let before = look.app.canvas.shapes.clone();
    for (at, axis) in [(time, "time"), (pitch, "pitch")] {
        look.step(&format!("click={},{}", at.x, at.y)).unwrap();
        assert_ne!(look.app.canvas.shapes[0], before[0], "the selected shape mirrored in {axis}");
        assert_eq!(look.app.canvas.shapes[1], before[1], "the other one as it was");
        assert_eq!(look.app.view.shape_sel, vec![0], "still selected");
        let _ = look.app.update(Message::Undo);
        assert_eq!(look.app.canvas.shapes, before, "one undo step");
        look.settle(&[]);
    }
    // Nothing selected: no panel, nothing to press there.
    look.app.view.shape_sel.clear();
    let _ = look.app.update(Message::SetCanvasTool(CanvasTool::Select));
    look.settle(&[]);
    look.step(&format!("click={},{}", time.x, time.y)).unwrap();
    assert_eq!(look.app.canvas.shapes, before, "no mirror without a selection");
}

/// The head's steps and transform fit the inner width just so (they set it), at both sizes.
#[test]
fn in_the_window_the_steps_and_transform_line_sets_the_panels_width() {
    for size in ["960x640", "1440x900"] {
        let Ok(mut look) = crate::look::Look::new(Tangents::boot(None)) else {
            eprintln!("no GPU: skipped");
            return;
        };
        look.step(&format!("size={size}")).unwrap();
        let _ = look.app.update(Message::SetEditor(Editor::Canvas));
        look.app.edit_shapes("setup", vec![curve(0)]);
        look.app.view.shape_sel = vec![0];
        let _ = look.app.update(Message::SetCanvasTool(CanvasTool::Select));
        look.settle(&[]);
        let mut seen = Seen::default();
        look.operate(&mut seen);
        let toggles = seen.toggles.unwrap_or_else(|| panic!("{size}: the toggles' line"));
        let words: Vec<&str> = seen.texts.iter().filter(|t| toggles.contains(t.1.center())).map(|t| t.0.as_str()).collect();
        assert_eq!(words, ["steps", "transform"], "{size}: both on the line");
        // (The line shrinks to its content: the chips and the spacing between them.)
        eprintln!("{size}: the toggles' line {toggles:?}");
        assert!(toggles.width <= SLIDER_W + 0.01, "{size}: fits: {} of {SLIDER_W}", toggles.width);
        assert!(toggles.width >= SLIDER_W - 4.0, "{size}: just so: {} of {SLIDER_W}", toggles.width);
    }
}

/// Duplicate is in the panel, after mirror and invert: a click there duplicates the selection
/// as one undo step.
#[test]
fn duplicate_in_the_panel_duplicates_the_selection_as_one_undo_step() {
    let Ok(mut look) = crate::look::Look::new(Tangents::boot(None)) else {
        eprintln!("no GPU: skipped");
        return;
    };
    look.step("size=1440x900").unwrap();
    let _ = look.app.update(Message::SetEditor(Editor::Canvas));
    look.app.edit_shapes("setup", vec![curve(0)]);
    look.app.view.shape_sel = vec![0];
    let _ = look.app.update(Message::SetCanvasTool(CanvasTool::Select));
    look.settle(&[]);
    let mut seen = Seen::default();
    look.operate(&mut seen);
    let panel = seen.panel.expect("the panel");
    let (_, _, marks) = look.app.shape_panel().unwrap();
    let y = panel.y + marks.iter().find(|m| m.0 == "mirror").unwrap().1 + MIRROR_H / 2.0;
    let x = panel.x + PANEL_PAD + MIRROR_H * 2.5 + 8.0;
    let before = look.app.canvas.shapes.clone();
    look.step(&format!("click={x},{y}")).unwrap();
    assert_eq!(look.app.canvas.shapes.len(), 2, "duplicated");
    assert_eq!(look.app.canvas.shapes[0], before[0], "the original kept");
    let _ = look.app.update(Message::Undo);
    assert_eq!(look.app.canvas.shapes, before, "one undo step");
}

/// Note per grid step and the shape's own grid in the panel: they change the selected shapes
/// that take them, one undo step each, show mixed where those differ, and are unavailable for
/// shapes without note handles.
#[test]
fn the_panels_per_step_and_grid_change_the_selected_shapes_only_mixed_and_unavailable() {
    use crate::app::draw_aids::Common;
    use crate::app::tips::TipMsg;
    use crate::model::grid::Grid;
    let mut a = app();
    let _ = a.update(Message::SetEditor(Editor::Canvas));
    let held = |d: f64| Shape::new(0, vec![Anchor::corner(Pt::new(0.0, d)), Anchor::corner(Pt::new(1.0, d))]);
    let block = Shape::of_block(0, crate::model::block::Block::new(Pt::new(2.0, 0.0), Pt::new(3.0, 4.0)));
    let modc = Shape { mod_curve: true, ..held(6.0) };
    a.edit_shapes("setup", vec![held(0.0), held(3.0), block, modc]);
    a.studio.reset_history();
    a.view.canvas_tool = CanvasTool::Select;
    let count = |a: &Tangents, i: usize| a.notes_of(&a.canvas.shapes[i]).len();
    let rendered = |a: &Tangents| a.studio.rendered().len();
    assert_eq!((count(&a, 0), count(&a, 1)), (1, 1));
    let (n0, others) = (rendered(&a), a.canvas.shapes[1..].to_vec());
    // One shape: per step on, its notes rendered anew, one undo step.
    a.view.shape_sel = vec![0];
    assert_eq!(a.shape_aids(), (Some(Common::All(false)), Some(Common::All(None))));
    let _ = a.update(Message::Tip(TipMsg::PerStep(true)));
    let per = count(&a, 0);
    assert!(per > 1 && a.canvas.shapes[0].per_step, "a note a step");
    assert_eq!(rendered(&a), n0 + per - 1);
    assert_eq!(a.canvas.shapes[1..], others[..], "the others as they were");
    // Its own grid: 1/8.
    let _ = a.update(Message::Tip(TipMsg::ShapeGrid(Some(Grid { den: 8, triplet: false }))));
    assert_eq!(a.canvas.shapes[0].grid.as_deref(), Some("1/8"));
    assert_eq!(count(&a, 0), 2, "two eighths in the beat");
    assert_eq!(a.canvas.shapes[1..], others[..]);
    let _ = a.update(Message::Undo);
    assert!(a.canvas.shapes[0].grid.is_none() && a.canvas.shapes[0].per_step, "one undo step each");
    // Two that differ: mixed; a change goes to both (the block chord and the modulation curve
    // selected with them are left alone).
    a.view.shape_sel = vec![0, 1, 2, 3];
    assert_eq!(a.shape_aids().0, Some(Common::Mixed));
    let _ = a.update(Message::Tip(TipMsg::ShapeGrid(Some(Grid { den: 8, triplet: true }))));
    assert_eq!(a.shape_aids().1, Some(Common::All(Some(Grid { den: 8, triplet: true }))));
    a.view.shape_sel = vec![1];
    let _ = a.update(Message::Tip(TipMsg::ShapeGrid(None)));
    a.view.shape_sel = vec![0, 1];
    assert_eq!(a.shape_aids().1, Some(Common::Mixed));
    let _ = a.update(Message::Tip(TipMsg::PerStep(false)));
    assert!(!a.canvas.shapes[0].per_step && !a.canvas.shapes[1].per_step);
    assert_eq!(a.canvas.shapes[2..], others[1..], "block chord and modulation curve untouched");
    // Only those: unavailable, and a message changes nothing.
    for sel in [vec![2], vec![3], vec![2, 3]] {
        a.view.shape_sel = sel;
        assert_eq!(a.shape_aids(), (None, None));
        assert!(a.shape_panel().unwrap().2.iter().any(|m| m.0 == "aids"), "shown, unavailable");
        let before = a.canvas.shapes.clone();
        let _ = a.update(Message::Tip(TipMsg::PerStep(true)));
        assert_eq!(a.canvas.shapes, before);
    }
}
