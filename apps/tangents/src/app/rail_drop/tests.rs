use super::*;
use crate::app::Message;
use crate::model::shapes::{Pt, Shape};
use crate::state::CanvasTool;
use iced::Rectangle;
use iced::advanced::widget::{Id, Operation};

fn curve() -> Shape {
    Shape::new(0, crate::model::shapes::smooth(&[Pt::new(4.0, 0.0), Pt::new(5.0, 3.0), Pt::new(6.0, 0.0)]))
}

/// The app on the canvas with a curve, the select tool on.
fn on_canvas() -> Tangents {
    let mut a = crate::app::roll::tests_support::app();
    let _ = a.update(Message::SetEditor(Editor::Canvas));
    let _ = a.update(Message::SetCanvasTool(CanvasTool::Select));
    a.edit_shapes("setup", vec![curve()]);
    a
}

#[test]
fn the_switcher_slides_down_under_the_panel_and_back_only_while_moving() {
    let mut a = on_canvas();
    assert!(!a.rail_drop_sliding() && a.rail_offset() == 0.0, "at rest at the top");
    a.view.shape_sel = vec![0];
    let _ = a.update(Message::SetCanvasTool(CanvasTool::Select));
    assert!(a.shape_panel_shown() && a.rail_drop_sliding(), "a slide down begins");
    assert!(a.frame_reasons().contains(&"tools slide"));
    let t0 = Instant::now();
    a.rail_drop_tick(t0);
    a.rail_drop_tick(t0 + SLIDE / 2);
    let half = a.rail_offset();
    let h = a.shape_panel().unwrap().0.1;
    assert!(half > 0.0 && half < h + theme::GAP, "part way: {half}");
    a.rail_drop_tick(t0 + SLIDE);
    assert!(!a.rail_drop_sliding() && !a.frame_reasons().contains(&"tools slide"), "then nothing ticks");
    assert_eq!(a.rail_offset(), (h + theme::GAP).round(), "the panel's height and a gap down");
    // Nothing selected: back up.
    a.view.shape_sel.clear();
    let _ = a.update(Message::SetCanvasTool(CanvasTool::Select));
    assert!(!a.shape_panel_shown() && a.rail_drop_sliding());
    a.finish_rail_drop();
    assert_eq!(a.rail_offset(), 0.0, "back in its place");
}

#[test]
fn the_panel_is_hidden_with_nothing_selected_or_any_tool_but_select() {
    let mut a = on_canvas();
    assert!(!a.shape_panel_shown(), "nothing selected");
    a.view.shape_sel = vec![0];
    assert!(a.shape_panel_shown(), "selected, the select tool on");
    for t in CANVAS_TOOLS.map(|t| t.0) {
        let _ = a.update(Message::SetCanvasTool(t));
        a.view.shape_sel = vec![0];
        assert_eq!(a.shape_panel_shown(), t == CanvasTool::Select, "{t:?}");
    }
}

#[test]
fn both_fit_in_the_column_at_the_least_window_and_clear_the_corner_in_a_tall_one() {
    let mut a = on_canvas();
    a.view.shape_sel = vec![0];
    for (wh, h) in [(900.0, 200.0), (900.0, 2000.0), (640.0, 200.0), (640.0, 2000.0)] {
        a.view.window_h = wh;
        let (drop, room) = a.column_fit(h);
        let foot = TOP + drop + a.rail_h();
        // Never over the zoom corner's "fit" row.
        assert!(foot <= wh - theme::OUTER - theme::ZOOM_ROW_H, "{wh}, {h}: the rail to {foot}");
        assert!(room >= PANEL_LEAST.min(h) - 0.5 || foot >= wh - theme::OUTER - theme::ZOOM_ROW_H - CLEAR - 0.5, "{wh}, {h}: the panel keeps {room}");
        assert!((drop - room - theme::GAP).abs() < 0.01, "{wh}, {h}: the panel and a gap, then the rail");
        if wh >= 900.0 {
            let corner = wh - (theme::OUTER + theme::ZOOM_ROW_H + 10.0 + super::super::zoom::V_SLIDER_H);
            assert!(foot <= corner, "{wh}, {h}: clear of the corner, the rail to {foot}");
        }
    }
    a.view.window_h = 900.0;
    assert_eq!(a.column_fit(200.0), (200.0 + theme::GAP, 200.0), "room enough: as tall as it is");
}

/// The panel's box (in the window).
#[derive(Default)]
struct Seen {
    panel: Option<Rectangle>,
}

impl Operation for Seen {
    fn traverse(&mut self, operate: &mut dyn FnMut(&mut dyn Operation)) {
        operate(self);
    }
    fn container(&mut self, id: Option<&Id>, bounds: Rectangle) {
        if id == Some(&Id::new(super::super::shape_panel::PANEL_ID)) {
            self.panel = Some(bounds);
        }
    }
}

/// In the window, small and large: the panel at the top of the column, the switcher under it,
/// the panel short of the canvas; nothing selected, the switcher back at the top.
#[test]
fn in_the_window_the_panel_stands_above_the_switcher_and_the_switcher_comes_back() {
    for size in ["960x640", "1440x900"] {
        let Ok(mut look) = crate::look::Look::new(Tangents::boot(None)) else {
            eprintln!("no GPU: skipped");
            return;
        };
        look.step(&format!("size={size}")).unwrap();
        let _ = look.app.update(Message::SetEditor(Editor::Canvas));
        look.app.edit_shapes("setup", vec![curve()]);
        look.app.view.shape_sel = vec![0];
        let _ = look.app.update(Message::SetCanvasTool(CanvasTool::Select));
        look.settle(&[]);
        let mut seen = Seen::default();
        look.operate(&mut seen);
        let panel = seen.panel.unwrap_or_else(|| panic!("{size}: the panel"));
        // (Taller than the column leaves it, it scrolls: what shows of it.)
        let panel = Rectangle { height: panel.height.min(look.app.column_fit(panel.height).1), ..panel };
        let rail = look.app.tools_in_window()[0];
        assert!((panel.x - theme::OUTER).abs() < 0.5 && (panel.y - TOP).abs() < 0.5, "{size}: the column's top: {panel:?}");
        assert!(rail.x == theme::OUTER && rail.y >= panel.y + panel.height + theme::GAP - 0.5, "{size}: the rail {rail:?} under the panel {panel:?}");
        assert!(rail.y + rail.height <= look.app.view.window_h - theme::OUTER - theme::ZOOM_ROW_H, "{size}: above the fit row: {rail:?}");
        let (ox, _) = look.app.canvas_origin();
        assert!(panel.x + panel.width + crate::app::tips::PANEL_GAP <= ox + 0.5, "{size}: short of the canvas at {ox}: {panel:?}");
        // The rail's buttons moved with it: a click on its second (the brush) picks it.
        let at = iced::Point::new(rail.x + theme::RAIL_W / 2.0, rail.y + 6.0 + theme::RAIL_BUTTON * 1.5 + SPACING);
        look.step(&format!("click={},{}", at.x, at.y)).unwrap();
        assert_eq!(look.app.view.canvas_tool, CanvasTool::Brush, "{size}: picked where it is drawn");
        // Nothing selected: the panel goes, the rail is back at the top.
        look.app.view.shape_sel.clear();
        let _ = look.app.update(Message::SetCanvasTool(CanvasTool::Select));
        look.settle(&[]);
        let mut seen = Seen::default();
        look.operate(&mut seen);
        assert!(seen.panel.is_none(), "{size}: no panel");
        assert_eq!(look.app.tools_in_window()[0].y, TOP, "{size}: the rail back in its place");
    }
}
