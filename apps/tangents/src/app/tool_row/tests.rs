use super::*;
use crate::app::Message;
use crate::model::shapes::{Pt, Shape};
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
fn the_switcher_is_the_row_while_the_panel_shows_the_rail_otherwise_and_nothing_ticks() {
    let mut a = on_canvas();
    assert!(!a.tools_compact(), "nothing selected: the rail");
    let idle = a.frame_reasons();
    a.view.shape_sel = vec![0];
    let _ = a.update(Message::SetCanvasTool(CanvasTool::Select));
    assert!(a.tools_compact(), "the panel shows: the row");
    assert_eq!(ROW_TOOLS, [CanvasTool::Select, CanvasTool::Brush, CanvasTool::Wave, CanvasTool::Block, CanvasTool::Knife], "five tools, in the rail's order");
    let rail: Vec<CanvasTool> = CANVAS_TOOLS.iter().map(|t| t.0).filter(|t| ROW_TOOLS.contains(t)).collect();
    assert_eq!(rail, ROW_TOOLS, "the rail's order");
    assert_eq!(a.frame_reasons(), idle, "the switch is instant: no frames for it");
    let _ = a.update(Message::SetCanvasTool(CanvasTool::Brush));
    assert!(!a.shape_panel_shown() && !a.tools_compact(), "a drawing tool: no panel, the rail back");
}

/// The tools not in the row stay a quick switch or a key away while the panel shows.
#[test]
fn the_tools_not_in_the_row_are_a_quick_switch_away() {
    use crate::app::quick_tool::{CELL, QuickMsg};
    use crate::ui::context_area::ChordEvent;
    let mut a = on_canvas();
    a.view.window_w = 1440.0;
    a.view.window_h = 900.0;
    let _ = a.update(Message::Canvas(crate::ui::canvas::CanvasInput::Resized(iced::Size::new(1000.0, 600.0))));
    let missing: Vec<CanvasTool> = CANVAS_TOOLS.iter().map(|t| t.0).filter(|t| !ROW_TOOLS.contains(t)).collect();
    assert_eq!(missing, [CanvasTool::Line, CanvasTool::Curve]);
    let q = |a: &mut Tangents, e: ChordEvent| {
        let _ = a.update(Message::Quick(QuickMsg::Area(e)));
    };
    for t in missing {
        a.view.shape_sel = vec![0];
        let _ = a.update(Message::SetCanvasTool(CanvasTool::Select));
        assert!(a.tools_compact() && a.quick_ready(), "{t:?}: the quick switch is ready with the row up");
        let p = iced::Point::new(700.0, 400.0);
        q(&mut a, ChordEvent::LeftDown);
        q(&mut a, ChordEvent::RightDown(p));
        let to = CANVAS_TOOLS.iter().position(|c| c.0 == t).unwrap() as f32;
        // From the select tool (the strip's first, under the pointer), a cell a tool.
        q(&mut a, ChordEvent::Move(iced::Point::new(p.x + to * CELL + 2.0, p.y)));
        q(&mut a, ChordEvent::RightUp);
        q(&mut a, ChordEvent::LeftUp);
        assert_eq!(a.view.canvas_tool, t, "picked through the quick switch");
    }
}

#[test]
fn the_panel_and_the_rail_stand_left_of_the_margin_wherever_they_fit() {
    use super::super::shape_panel::PANEL_W;
    let rail = theme::OUTER + theme::RAIL_W;
    for (margin_x, under, want) in [
        // The least room (the canvas right of the rail).
        (122.0, 400.0, Stand::Over),
        (182.0, 400.0, Stand::Over),
        (184.0, 400.0, Stand::Under),
        (184.0, 200.0, Stand::Row),
        (246.0, 400.0, Stand::Under),
        (248.0, 400.0, Stand::Beside),
        (248.0, 0.0, Stand::Beside),
        // The owner's window.
        (296.0, 400.0, Stand::Beside),
        (700.0, 400.0, Stand::Beside),
    ] {
        let got = stand(margin_x, under);
        assert_eq!(got, want, "{margin_x}, {under}");
        let left = margin_x - CLEAR_OF_MARGIN - PANEL_W;
        assert_eq!(left >= FROM_EDGE, got != Stand::Over, "{margin_x}: over the margin only where it must");
        assert_eq!(left >= rail + FROM_EDGE, got == Stand::Beside, "{margin_x}: beside the rail, clear of it");
    }
}

/// The panel's box, the events lane's slot (in the window).
#[derive(Default)]
struct Seen {
    panel: Option<Rectangle>,
    slot: Option<Rectangle>,
}

impl Operation for Seen {
    fn traverse(&mut self, operate: &mut dyn FnMut(&mut dyn Operation)) {
        operate(self);
    }
    fn container(&mut self, id: Option<&Id>, bounds: Rectangle) {
        if id == Some(&Id::new(super::super::shape_panel::PANEL_ID)) {
            self.panel = Some(bounds);
        }
        if id == Some(&Id::new(super::super::events::SLOT_ID)) {
            self.slot = Some(bounds);
        }
    }
}

/// The curve selected with the select tool, settled: what the window shows.
fn select(look: &mut crate::look::Look) -> Seen {
    look.app.view.shape_sel = vec![0];
    let _ = look.app.update(Message::SetCanvasTool(CanvasTool::Select));
    look.app.view.shape_sel = vec![0];
    look.settle(&[]);
    let mut seen = Seen::default();
    look.operate(&mut seen);
    seen
}

/// In the window, small and large: the panel's right edge on the line in the canvas' margin, its top just
/// under the chord row, clear of the zoom corner; the row on the chord row's line, ending on the same line, its four tools picked
/// where they are drawn; with a drawing tool, the full rail back; keys reach the others.
#[test]
fn in_the_window_the_panel_stands_by_the_canvas_and_the_row_picks_its_tools() {
    for size in ["960x640", "1440x900"] {
        let Ok(mut look) = crate::look::Look::new(Tangents::boot(None)) else {
            eprintln!("no GPU: skipped");
            return;
        };
        look.step(&format!("size={size}")).unwrap();
        // (Long enough to fill the room: none left of the canvas.)
        look.step("msg=bars=8").unwrap();
        let _ = look.app.update(Message::SetEditor(Editor::Canvas));
        look.app.edit_shapes("setup", vec![curve()]);
        let seen = select(&mut look);
        let panel = seen.panel.unwrap_or_else(|| panic!("{size}: the panel"));
        let slot = seen.slot.unwrap_or_else(|| panic!("{size}: the events lane"));
        let line = slot.y + slot.height + look.app.chord_row_top() - look.app.events_slot_h();
        let under = line + look.app.chord_row_h() + super::super::events::PAD;
        assert!((panel.y - under).abs() < 0.5, "{size}: the panel's top {} just under the chord row, {under}", panel.y);
        let (ox, _) = look.app.canvas_origin();
        let edge = ox + crate::model::viewport::GUTTER - LINE_IN;
        assert!((panel.x + panel.width - edge).abs() < 0.5, "{size}: the panel to {}, the line at {edge}", panel.x + panel.width);
        // Down to the zoom corner, clear of it (what shows of it: taller, it scrolls).
        let wh = look.app.view.window_h;
        let corner = wh - (theme::OUTER + theme::ZOOM_ROW_H + 10.0 + super::super::zoom::V_SLIDER_H + 10.0 + super::super::bug::BUTTON);
        let shown = panel.height.min(look.app.panel_room());
        assert!(panel.y + shown <= corner, "{size}: clear of the corner at {corner}: {panel:?}");
        eprintln!("{size}: panel {panel:?}, shows {shown} of it, canvas from {ox}");
        // Widened to the owner's line: its left edge REACH left of where it was, the canvas
        // where it was (the room kept left of it as before).
        use super::super::shape_panel::{NARROW_W, PANEL_W, REACH};
        let left = edge - NARROW_W - REACH;
        assert!((panel.x - left).abs() < 0.5 && (panel.width - PANEL_W).abs() < 0.5, "{size}: the panel from the line at {left}: {panel:?}");
        assert_eq!(crate::state::PANEL_ROOM, 40.0, "the room kept left of the canvas as before");
        // The row: on the chord row's line, above the panel.
        let [row] = look.app.tools_in_window()[..] else { panic!("{size}: the row alone") };
        assert!(row.y >= line && row.y + row.height <= line + look.app.chord_row_h(), "{size}: {row:?} on the line from {line}");
        assert!(row.y + row.height <= panel.y, "{size}: the row above the panel");
        assert!((row.width - ROW_W).abs() < 0.01 && (row.x + row.width - edge).abs() < 0.01, "{size}: {row:?} to the line at {edge}");
        assert!((row.x - left).abs() < 0.5, "{size}: the row from the line at {left}: {row:?}");
        // Each of its tools picked where it is drawn (a drawing tool hides the panel: select
        // again before the next).
        for (i, t) in ROW_TOOLS.iter().enumerate() {
            let _ = look.app.update(Message::SetCanvasTool(CanvasTool::Line));
            let _ = select(&mut look);
            assert!(look.app.tools_compact(), "{size}: the row up");
            let x = row.x + ROW_PAD + i as f32 * (ROW_BUTTON + ROW_SPACING) + ROW_BUTTON / 2.0;
            look.step(&format!("click={x},{}", row.y + ROW_H / 2.0)).unwrap();
            assert_eq!(look.app.view.canvas_tool, *t, "{size}: the row's tool {i}");
        }
        // The knife on: no panel, the full rail back at the top; its third tool the line.
        look.settle(&[]);
        assert!(!look.app.tools_compact());
        let rail = look.app.tools_in_window()[0];
        assert_eq!((rail.x, rail.y, rail.width, rail.height), (theme::OUTER, TOP, theme::RAIL_W, look.app.rail_h()), "{size}: the rail");
        let at = (rail.x + theme::RAIL_W / 2.0, rail.y + PAD + theme::RAIL_BUTTON * 2.5 + 2.0 * SPACING);
        look.step(&format!("click={},{}", at.0, at.1)).unwrap();
        assert_eq!(look.app.view.canvas_tool, CanvasTool::Line, "{size}: the rail picks where it is drawn");
        // With the row up, the keys still reach the tools it leaves out.
        for (key, t) in [("c", CanvasTool::Curve), ("l", CanvasTool::Line)] {
            let _ = select(&mut look);
            assert!(look.app.tools_compact());
            look.step(&format!("key={key}")).unwrap();
            assert_eq!(look.app.view.canvas_tool, t, "{size}: key {key}");
        }
    }
}

/// In a window with room left of the canvas: the rail stays, the panel clear of it and of the
/// canvas' margin; the headers and the note colours' switch where they always are.
#[test]
fn in_a_wide_window_the_rail_stays_and_the_panel_is_clear_of_the_margin() {
    let Ok(mut look) = crate::look::Look::new(Tangents::boot(None)) else {
        eprintln!("no GPU: skipped");
        return;
    };
    look.step("size=1920x1080").unwrap();
    let _ = look.app.update(Message::SetEditor(Editor::Canvas));
    look.app.edit_shapes("setup", vec![curve()]);
    // Zoomed out, the canvas narrow in the window's middle.
    look.app.view.vp.px_per_beat = 80.0;
    look.settle(&[]);
    let panel = select(&mut look).panel.expect("the panel");
    let (ox, _) = look.app.canvas_origin();
    assert_eq!(look.app.panel_stand(), Stand::Beside, "the canvas from {ox}");
    assert!((panel.x + panel.width - (ox - CLEAR_OF_MARGIN)).abs() < 0.5, "{panel:?}, the margin from {ox}");
    let [rail] = look.app.tools_in_window()[..] else { panic!("the rail alone") };
    assert_eq!(rail.width, theme::RAIL_W);
    assert!(rail.x + rail.width <= panel.x, "{rail:?} {panel:?}");
    assert!(!look.app.tools_compact());
    assert_eq!(look.app.header_indent(), 0.0);
    look.step(&format!("click={},{}", rail.x + theme::RAIL_W / 2.0, rail.y + PAD + theme::RAIL_BUTTON * 2.5 + 2.0 * SPACING)).unwrap();
    assert_eq!(look.app.view.canvas_tool, CanvasTool::Line, "the rail picks");
}

/// In the window, small and large: the canvas stands in one place with and without the panel
/// (the layout keeps its room either way), and a press on the panel where it lies over the
/// canvas' margin controls is the panel's: nothing under it reacts.
#[test]
fn in_the_window_the_canvas_stays_put_and_the_panel_takes_the_presses_over_the_margin() {
    use crate::app::Message as M;
    let under = |m: &M| !matches!(m, M::Tip(_) | M::Bound(_) | M::Phys(_) | M::Mirror(_) | M::Duplicate);
    for size in ["960x640", "1440x900"] {
        let Ok(mut look) = crate::look::Look::new(Tangents::boot(None)) else {
            eprintln!("no GPU: skipped");
            return;
        };
        look.step(&format!("size={size}")).unwrap();
        // (Long enough to fill the room: none left of the canvas.)
        look.step("msg=bars=8").unwrap();
        let _ = look.app.update(Message::SetEditor(Editor::Canvas));
        look.app.edit_shapes("setup", vec![curve()]);
        let seen = select(&mut look);
        let panel = seen.panel.unwrap_or_else(|| panic!("{size}: the panel"));
        let shown = Rectangle { height: panel.height.min(look.app.panel_room()), ..panel };
        let with = look.app.canvas_origin();
        // The panel hidden (nothing selected): the canvas where it was.
        look.app.view.shape_sel.clear();
        let _ = look.app.update(Message::SetCanvasTool(CanvasTool::Select));
        look.settle(&[]);
        assert!(!look.app.shape_panel_shown());
        assert_eq!(look.app.canvas_origin(), with, "{size}: the canvas does not move for the panel");
        let reserve = look.app.view.reserve();
        assert_eq!(reserve, crate::state::PANEL_ROOM, "{size}: the room kept whole");
        // The margin's controls under where the panel stands: what a press there does without it.
        let (ox, _) = with;
        let mut hits = Vec::new();
        for x in [ox + 14.0, ox + 22.0, ox + 30.0, ox + 38.0] {
            let mut y = shown.y + 4.0;
            while y < shown.y + shown.height - 4.0 {
                let at = iced::Point::new(x, y);
                let ms: Vec<String> = look.press_messages(at).iter().filter(|m| under(m)).map(|m| format!("{m:?}")).collect();
                look.settle(&[iced::Event::Mouse(iced::mouse::Event::ButtonReleased(iced::mouse::Button::Left))]);
                // (The rec button over the instruments' list is among them: its own panel away.)
                look.app.sing_stop();
                if !ms.is_empty() {
                    hits.push((at, ms));
                }
                y += 5.0;
            }
        }
        assert!(!hits.is_empty(), "{size}: margin controls under the panel's place");
        // The panel back: the same presses reach none of them.
        for (at, was) in &hits {
            // (The panel's own buttons are among them: the shape and the panel as they were for each.)
            if look.app.canvas.shapes.len() != 1 {
                look.app.edit_shapes("setup", vec![curve()]);
            }
            look.app.view.popup = None;
            let _ = select(&mut look);
            let now: Vec<String> = look.press_messages(*at).iter().filter(|m| under(m)).map(|m| format!("{m:?}")).collect();
            look.settle(&[iced::Event::Mouse(iced::mouse::Event::ButtonReleased(iced::mouse::Button::Left))]);
            assert!(now.is_empty(), "{size}: a press at {at:?} on the panel reached {now:?} (without it: {was:?})");
        }
        eprintln!("{size}: {} presses on margin controls, none through the panel", hits.len());
    }
}

/// The track headers' fold chevrons in the window, top to bottom.
#[derive(Default)]
struct Chevrons(Vec<Rectangle>);

impl Operation for Chevrons {
    fn traverse(&mut self, operate: &mut dyn FnMut(&mut dyn Operation)) {
        operate(self);
    }
    fn container(&mut self, id: Option<&Id>, bounds: Rectangle) {
        if id == Some(&Id::new(theme::CHEVRON_ID)) {
            self.0.push(bounds);
        }
    }
}

/// In the window, small and large: while the panel shows, the track headers under the canvas
/// are indented, each chevron on the canvas' left border and still folding its track; without
/// the panel they are where they were.
#[test]
fn in_the_window_the_headers_step_in_while_the_panel_shows_and_their_chevrons_still_fold() {
    for size in ["960x640", "1440x900"] {
        let Ok(mut look) = crate::look::Look::new(Tangents::boot(None)) else {
            eprintln!("no GPU: skipped");
            return;
        };
        look.step(&format!("size={size}")).unwrap();
        // (Long enough to fill the room: none left of the canvas.)
        look.step("msg=bars=8").unwrap();
        let _ = look.app.update(Message::SetEditor(Editor::Canvas));
        look.app.edit_shapes("setup", vec![curve()]);
        look.settle(&[]);
        let (ox, oy) = look.app.canvas_origin();
        let border = ox + crate::model::viewport::GUTTER;
        let chevrons = |look: &mut crate::look::Look| {
            let mut c = Chevrons::default();
            look.operate(&mut c);
            let mut v: Vec<Rectangle> = c.0.into_iter().filter(|r| r.y > oy).collect();
            v.sort_by(|a, b| a.y.total_cmp(&b.y));
            v
        };
        let before = chevrons(&mut look);
        assert!(!before.is_empty(), "{size}: track headers");
        let normal = ox + theme::HEADER_PAD_X + theme::CHEVRON_PAD_X;
        assert!(before.iter().all(|r| (r.x - normal).abs() < 0.5), "{size}: in the margin as before: {before:?}");
        let _ = select(&mut look);
        assert!(look.app.shape_panel_shown());
        let after = chevrons(&mut look);
        assert_eq!(after.len(), before.len());
        assert!(after.iter().all(|r| (r.x - border).abs() < 0.5), "{size}: on the border at {border}: {after:?}");
        // The drums' (the last header): a click on its chevron folds the track.
        let base = look.app.studio.base_drums.0;
        let folded = look.app.drum_folded(base);
        let r = *after.last().unwrap();
        look.step(&format!("click={},{}", r.center_x(), r.center_y())).unwrap();
        // (A click on a chevron is passed on once a double click's time is over.)
        look.step("wait=350").unwrap();
        look.step(&format!("move={},{}", r.center_x(), r.center_y() + 1.0)).unwrap();
        assert_ne!(look.app.drum_folded(base), folded, "{size}: the chevron folds its track");
        // The panel gone: back in the margin.
        look.app.view.shape_sel.clear();
        look.step("wait=1600").unwrap();
        look.step("move=1,1").unwrap();
        assert!(chevrons(&mut look).iter().all(|r| (r.x - normal).abs() < 0.5), "{size}: back in the margin");
    }
}
