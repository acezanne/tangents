//! Drags on the canvas through the window's real widgets (the offscreen `look` harness): the
//! tooltip, the selection's panel and the instrument list over the canvas must never cost the
//! canvas its press or its drag.

use crate::app::{Message, Tangents};
use crate::look::Look;
use crate::model::shapes::{Anchor, Pt, Shape, smooth};
use crate::state::{CanvasTool, Editor};
use crate::ui::canvas::CanvasInput;
use iced::{Event, Point, Vector, mouse};
use std::time::{Duration, Instant};

fn line(inst: usize, a: (f64, f64), b: (f64, f64)) -> Shape {
    Shape {
        nudge_ms: None, block: None, mod_curve: false, group: Vec::new(),
        tangents: Vec::new(),
        wave: None,
        env: None,
        velocity: None,
        tidy: None,
        ink: None,
        inst,
        anchors: vec![Anchor::corner(Pt::new(a.0, a.1)), Anchor::corner(Pt::new(b.0, b.1))],
        ..Default::default()
    }
}

/// The pointer to `p` (window points), then frames.
fn to(look: &mut Look, p: Point) {
    look.step(&format!("move={},{}", p.x, p.y)).unwrap();
}

const PRESS: Event = Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left));
const RELEASE: Event = Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left));

/// The app on the canvas with `shapes`, the select tool on, offscreen; and where the canvas'
/// own origin is in the window.
fn window(shapes: Vec<Shape>) -> Option<(Look, Vector)> {
    let mut look = Look::new(Tangents::boot(None)).ok()?;
    let _ = look.app.update(Message::SetEditor(Editor::Canvas));
    let _ = look.app.update(Message::SetCanvasTool(CanvasTool::Select));
    look.settle(&[]);
    look.app.edit_shapes("setup", shapes);
    look.app.studio.reset_history();
    look.settle(&[]);
    // A press on the canvas' empty grid says where it is: its message has the canvas' own point.
    let probe = Point::new(700.0, 300.0);
    let at = look.press_messages(probe).into_iter().find_map(|m| match m {
        Message::Canvas(CanvasInput::Press { at, .. }) => Some(at),
        _ => None,
    })?;
    look.settle(&[RELEASE]);
    look.app.view.shape_sel.clear();
    look.settle(&[]);
    Some((look, Vector::new(probe.x - at.x, probe.y - at.y)))
}

/// Shape space to the window.
fn win(look: &Look, off: Vector, t: f64, d: f64) -> Point {
    let (x, y) = look.app.canvas_view().to_screen(Pt::new(t, d));
    Point::new(x + off.x, y + off.y)
}

/// The tooltip's delay, as if it had passed.
fn rested(look: &mut Look) {
    if let Some(h) = &mut look.app.tips.hover {
        h.2 = Instant::now().checked_sub(Duration::from_secs(2)).unwrap_or(h.2);
    }
    look.settle(&[]);
}

/// Press at `from`, move to `to` in steps (with `between` after the press), release.
fn drag(look: &mut Look, from: Point, to: Point, between: impl FnOnce(&mut Look)) {
    look.settle(&[PRESS]);
    between(look);
    for k in 1..=6 {
        let f = k as f32 / 6.0;
        self::to(look, Point::new(from.x + (to.x - from.x) * f, from.y + (to.y - from.y) * f));
    }
    look.settle(&[RELEASE]);
}

/// Rests on `p` (the pointer arrives there, the tooltip's delay passes).
fn rest_on(look: &mut Look, p: Point) {
    to(look, Point::new(p.x - 3.0, p.y + 2.0));
    to(look, p);
    rested(look);
}

#[test]
fn a_shape_drags_at_the_first_try_with_its_tooltip_showing() {
    let Some((mut look, off)) = window(vec![line(0, (0.0, 0.0), (2.0, 0.0))]) else {
        eprintln!("no GPU: skipped");
        return;
    };
    let grab = win(&look, off, 1.0, 0.0);
    rest_on(&mut look, grab);
    assert!(look.app.tips.hover.is_some(), "the pointer rests on the shape");
    let to = win(&look, off, 2.0, 2.0);
    drag(&mut look, grab, to, |_| {});
    assert_eq!(look.app.canvas.shapes[0].anchors[0].at, Pt::new(1.0, 2.0), "moved by the first drag");
    assert!(look.app.canvas.drag.is_none());
}

#[test]
fn a_drag_goes_on_when_the_tooltip_comes_up_during_it() {
    let Some((mut look, off)) = window(vec![line(0, (0.0, 0.0), (2.0, 0.0))]) else { return };
    let grab = win(&look, off, 1.0, 0.0);
    to(&mut look, grab);
    let to = win(&look, off, 2.0, 2.0);
    // The pointer had just arrived: the tooltip's delay passes while the shape is held.
    drag(&mut look, grab, to, rested);
    assert_eq!(look.app.canvas.shapes[0].anchors[0].at, Pt::new(1.0, 2.0));
}

#[test]
fn a_selected_shapes_anchor_drags_at_the_first_try_with_the_panel_open() {
    let curve = Shape { anchors: smooth(&[Pt::new(0.0, 0.0), Pt::new(1.0, 3.0), Pt::new(2.0, 0.0)]), ..line(0, (0.0, 0.0), (1.0, 0.0)) };
    let Some((mut look, off)) = window(vec![curve]) else { return };
    // Selected by a click: the panel comes up.
    let end = win(&look, off, 0.0, 0.0);
    to(&mut look, end);
    look.settle(&[PRESS]);
    look.settle(&[RELEASE]);
    assert_eq!(look.app.view.shape_sel, vec![0]);
    // Its middle anchor, a degree up.
    let mid = win(&look, off, 1.0, 3.0);
    rest_on(&mut look, mid);
    let to = win(&look, off, 1.0, 4.0);
    drag(&mut look, mid, to, |_| {});
    assert_eq!(look.app.canvas.shapes[0].anchors[1].at, Pt::new(1.0, 4.0), "the anchor moved at the first try");
    // And again right after.
    let to2 = win(&look, off, 1.0, 5.0);
    drag(&mut look, to, to2, |_| {});
    assert_eq!(look.app.canvas.shapes[0].anchors[1].at, Pt::new(1.0, 5.0), "right after a drag too");
}

#[test]
fn a_shape_of_another_instrument_drags_at_the_first_try() {
    let Some((mut look, off)) = window(vec![]) else { return };
    let _ = look.app.update(Message::AddInstrument);
    look.app.edit_shapes("setup", vec![line(0, (0.0, 0.0), (2.0, 0.0)), line(1, (0.0, 4.0), (2.0, 4.0))]);
    let _ = look.app.update(Message::Mix(crate::app::mixer::MixMsg::Tab(crate::model::mix::Channel::Inst(1))));
    look.settle(&[]);
    // The pointer comes from outside the canvas, rests, presses: the instrument changes and
    // the shape moves in the one gesture.
    to(&mut look, Point::new(5.0, 5.0));
    let grab = win(&look, off, 1.0, 0.0);
    rest_on(&mut look, grab);
    let to = win(&look, off, 2.0, 1.0);
    drag(&mut look, grab, to, |_| {});
    assert_eq!(look.app.studio.active, 0);
    assert_eq!(look.app.canvas.shapes[0].anchors[0].at, Pt::new(1.0, 1.0));
}

#[test]
fn a_shape_just_selected_drags_at_the_first_try_as_its_panel_gives_way() {
    let Some((mut look, off)) = window(vec![line(0, (0.0, 0.0), (2.0, 0.0))]) else { return };
    let grab = win(&look, off, 1.0, 0.0);
    // A click selects it (its panel comes up); a drag at once, no rest: the panel hides as the
    // shape is held.
    to(&mut look, grab);
    look.settle(&[PRESS]);
    look.settle(&[RELEASE]);
    assert_eq!(look.app.view.shape_sel, vec![0]);
    // Not so soon that the press would be a double click.
    std::thread::sleep(Duration::from_millis(400));
    let to2 = win(&look, off, 2.0, 2.0);
    drag(&mut look, grab, to2, |_| {});
    assert_eq!(look.app.canvas.shapes[0].anchors[0].at, Pt::new(1.0, 2.0), "moved by the first drag");
    assert!(look.app.canvas.drag.is_none(), "the release arrived");
}

#[test]
fn a_brush_stroke_goes_on_when_the_tooltip_comes_up_during_it() {
    let Some((mut look, off)) = window(vec![line(0, (0.0, 0.0), (2.0, 0.0))]) else { return };
    let _ = look.app.update(Message::SetCanvasTool(CanvasTool::Brush));
    look.settle(&[]);
    let from = win(&look, off, 1.0, 0.0);
    to(&mut look, from);
    let end = win(&look, off, 3.0, 4.0);
    drag(&mut look, from, end, rested);
    assert_eq!(look.app.canvas.shapes.len(), 2, "the stroke became a shape");
    assert!(look.app.canvas.drag.is_none());
}

/// The pointer's cost on a busy canvas, per move: the frame (the window's update and the app's,
/// the view built again) and the drawing, with each tool. Run with `--ignored --nocapture`.
#[test]
#[ignore = "a timing, not a check"]
fn bench_pointer_moves_on_a_busy_canvas() {
    let mut shapes = Vec::new();
    for i in 0..48 {
        let (t, d) = (f64::from(i % 8) * 0.9, f64::from(i / 8) * 2.5 - 4.0);
        let pts: Vec<Pt> = (0..14).map(|k| Pt::new(t + f64::from(k) * 0.07, d + (f64::from(k) * 0.9).sin() * 1.5)).collect();
        shapes.push(Shape { anchors: smooth(&pts), ..line(0, (0.0, 0.0), (1.0, 0.0)) });
    }
    let Some((mut look, off)) = window(shapes) else { return };
    let n = 300;
    for tool in [CanvasTool::Select, CanvasTool::Brush, CanvasTool::Line] {
        let _ = look.app.update(Message::SetCanvasTool(tool));
        look.settle(&[]);
        let (mut frame, mut draw) = (Duration::ZERO, Duration::ZERO);
        for k in 0..n {
            let f = k as f32 / n as f32;
            let p = win(&look, off, 0.2 + 7.0 * f64::from(f), (f64::from(f) * 40.0).sin() * 6.0);
            let t0 = Instant::now();
            look.move_once(p);
            let t1 = Instant::now();
            look.draw();
            draw += t1.elapsed();
            frame += t1 - t0;
        }
        let us = |d: Duration| d.as_secs_f64() * 1e6 / f64::from(n);
        eprintln!("{tool:?} hover: frame {:.0} µs, draw {:.0} µs per move", us(frame), us(draw));
    }
    // A brush stroke of `n` moves.
    let _ = look.app.update(Message::SetCanvasTool(CanvasTool::Brush));
    let from = win(&look, off, 0.2, 7.0);
    look.move_once(from);
    look.settle(&[PRESS]);
    let (mut frame, mut draw) = (Duration::ZERO, Duration::ZERO);
    for k in 1..=n {
        let f = k as f32 / n as f32;
        let p = win(&look, off, 0.2 + 7.0 * f64::from(f), 7.0 + (f64::from(f) * 12.0).sin());
        let t0 = Instant::now();
        look.move_once(p);
        let t1 = Instant::now();
        look.draw();
        draw += t1.elapsed();
        frame += t1 - t0;
    }
    look.settle(&[RELEASE]);
    let us = |d: Duration| d.as_secs_f64() * 1e6 / f64::from(n);
    eprintln!("Brush stroke: frame {:.0} µs, draw {:.0} µs per move", us(frame), us(draw));
    assert_eq!(look.app.canvas.shapes.len(), 49);
}

#[test]
fn the_brush_shows_the_systems_crosshair_over_the_grid() {
    let Some((mut look, off)) = window(vec![line(0, (0.0, 0.0), (2.0, 0.0))]) else { return };
    let _ = look.app.update(Message::SetCanvasTool(CanvasTool::Brush));
    look.settle(&[]);
    for p in [win(&look, off, 3.0, 3.0), win(&look, off, 1.0, 0.0)] {
        to(&mut look, p);
        assert_eq!(look.interaction(), Some(mouse::Interaction::Crosshair), "a real cursor, never hidden");
    }
}

#[test]
fn a_brush_stroke_right_after_the_brush_smoothing_slider_draws_at_the_first_try() {
    let Some((mut look, off)) = window(vec![]) else { return };
    let _ = look.app.update(Message::SetCanvasTool(CanvasTool::Brush));
    look.settle(&[]);
    // The submenu's upright slider: found down its middle, in the strip beside the rail.
    let (x0, y0) = look.app.submenu_at();
    let x = x0 + crate::ui::theme::RAIL_W / 2.0;
    let on_slider = |look: &mut Look, y: f32| look.press_messages(Point::new(x, y)).iter().any(|m| matches!(m, Message::BrushSmooth(_)));
    let mut grip = None;
    for k in 0..40 {
        let y = y0 + 4.0 * k as f32;
        let hit = on_slider(&mut look, y);
        look.settle(&[RELEASE]);
        if hit {
            grip = Some(y + 6.0);
            break;
        }
    }
    let grip = grip.expect("the slider beside the brush");
    // Moved up, let go.
    to(&mut look, Point::new(x, grip));
    drag(&mut look, Point::new(x, grip), Point::new(x, grip - 50.0), |_| {});
    let set = look.app.view.brush_smooth;
    assert!(set > 0.3, "the slider moved: {set}");
    // At once, a stroke on the canvas.
    let from = win(&look, off, 1.0, 0.0);
    to(&mut look, from);
    let end = win(&look, off, 4.0, 3.0);
    drag(&mut look, from, end, |_| {});
    assert_eq!(look.app.canvas.shapes.len(), 1, "the stroke became a shape at the first try");
    assert!(look.app.canvas.drag.is_none());
    assert_eq!(look.app.canvas.shapes[0].tidy.as_ref().map(|t| t.smooth), Some(set), "with the slider's smoothing");
}

#[test]
fn a_point_subselection_drags_at_the_first_press() {
    let Some((mut look, off)) = window(vec![line(0, (0.0, 0.0), (2.0, 0.0)), line(0, (0.0, 3.0), (2.0, 3.0))]) else { return };
    // A marquee round the right ends of both lines.
    let (a, b) = (win(&look, off, 1.5, 4.0), win(&look, off, 2.5, -1.0));
    to(&mut look, a);
    drag(&mut look, a, b, |_| {});
    assert_eq!(look.app.view.shape_sel, vec![0, 1]);
    assert_eq!(look.app.points().len(), 2);
    // At once, a drag on one of them: both move, at the first try.
    let (p, q) = (win(&look, off, 2.0, 0.0), win(&look, off, 3.0, 1.0));
    to(&mut look, p);
    drag(&mut look, p, q, |_| {});
    let ends: Vec<Pt> = look.app.canvas.shapes.iter().map(|s| s.anchors[1].at).collect();
    assert_eq!(ends, vec![Pt::new(3.0, 1.0), Pt::new(3.0, 4.0)]);
    assert_eq!(look.app.canvas.shapes[0].anchors[0].at, Pt::new(0.0, 0.0), "the left ends stay");
}

/// A selected line across the whole arrangement (the canvas fitted across, so its box's left
/// and right handles are over the pitch gutter and the bar buttons), and the window.
fn full_width() -> Option<(Look, Vector)> {
    let (mut look, _) = window(vec![])?;
    // Tall enough for room under or over a full-height box (the events lane takes some).
    look.step("size=1440x1000").ok()?;
    let _ = look.app.update(Message::ZoomFit);
    look.settle(&[]);
    // Where the canvas is now (a press on its empty grid says).
    let probe = Point::new(700.0, 300.0);
    let at = look.press_messages(probe).into_iter().find_map(|m| match m {
        Message::Canvas(CanvasInput::Press { at, .. }) => Some(at),
        _ => None,
    })?;
    look.settle(&[RELEASE]);
    let off = Vector::new(probe.x - at.x, probe.y - at.y);
    let beats = look.app.studio.total_ticks() as f64 / look.app.studio.ticks_per_beat().max(1) as f64;
    look.app.edit_shapes("setup", vec![line(0, (0.0, 2.0), (beats, 6.0))]);
    look.app.view.shape_sel = vec![0];
    look.settle(&[]);
    Some((look, off))
}

/// Box handle `h` of the selection, in the window.
fn handle_at(look: &Look, off: Vector, h: crate::model::transform::BoxHandle) -> Point {
    let v = look.app.canvas_view();
    let r = v.sel_rect(&look.app.canvas.shapes, &look.app.view.shape_sel).expect("a selection");
    let (_, (x, y)) = crate::model::transform::box_handles(&r, f64::from(crate::model::canvas::KNOB_TOP))
        .into_iter()
        .find(|(k, _)| *k == h)
        .expect("the handle");
    Point::new(x as f32 + off.x, y as f32 + off.y)
}

#[test]
fn a_full_width_shapes_handles_drag_at_the_first_press_wherever_they_are_drawn() {
    use crate::model::transform::BoxHandle;
    let handles = [
        BoxHandle::Scale { x: -1, y: 0 },
        BoxHandle::Scale { x: 1, y: 0 },
        BoxHandle::Scale { x: -1, y: -1 },
        BoxHandle::Scale { x: 1, y: -1 },
        BoxHandle::Scale { x: -1, y: 1 },
        BoxHandle::Scale { x: 1, y: 1 },
        BoxHandle::Rotate,
    ];
    for h in handles {
        let Some((mut look, off)) = full_width() else { return };
        let p = handle_at(&look, off, h);
        if h == (BoxHandle::Scale { x: -1, y: 0 }) {
            assert!(p.x - off.x < crate::model::viewport::GUTTER, "drawn over the pitch gutter: {p:?}");
        }
        let before = look.app.canvas.shapes[0].clone();
        to(&mut look, p);
        // Inward (and down a little), so every handle has room to change the shape.
        let dx = if p.x - off.x < 600.0 { 60.0 } else { -60.0 };
        drag(&mut look, p, Point::new(p.x + dx, p.y + 30.0), |_| {});
        assert_ne!(look.app.canvas.shapes[0], before, "{h:?} at {p:?} took the first press");
        assert!(look.app.canvas.drag.is_none());
        assert_eq!(look.app.view.shape_sel, vec![0], "still selected");
    }
}

#[test]
fn a_press_by_a_handle_where_none_is_still_goes_to_what_is_there() {
    let Some((mut look, off)) = full_width() else { return };
    let before = look.app.canvas.shapes[0].clone();
    // On the ruler, halfway along: a seek, not the shape.
    let mid = handle_at(&look, off, crate::model::transform::BoxHandle::Scale { x: 0, y: -1 });
    let ruler = Point::new(mid.x + 80.0, off.y + crate::model::notes::RULER_H / 2.0);
    to(&mut look, ruler);
    look.settle(&[PRESS]);
    assert!(matches!(look.app.canvas.drag, Some(crate::app::canvas::CanvasDrag::Ruler)), "the ruler took it");
    look.settle(&[RELEASE]);
    assert_eq!(look.app.canvas.shapes[0], before);
}

#[test]
fn the_panel_left_of_a_shape_takes_its_slider_at_the_first_press() {
    let Some((mut look, off)) = window(vec![line(0, (2.5, 0.0), (3.5, 0.0))]) else { return };
    look.app.view.shape_sel = vec![0];
    look.settle(&[]);
    let (p, side) = look.app.tips.spot.get().expect("the panel placed");
    assert_eq!(side, crate::app::tips::Side::Margin, "room on the left: in the canvas' margin");
    let (x0, x1, y) = crate::app::tips::velocity_slider_in(p);
    // A bound slider (see `bind`): the app's lying fader, its track inset from its ends.
    let (x0, x1) = (x0 + crate::ui::fader::PAD, x1 - crate::ui::fader::PAD);
    // From the slider's own value (100), pressed and dragged to its lower third.
    let at = |f: f32| Point::new(x0 + (x1 - x0) * f + off.x, y + off.y);
    let knob = at((100.0 - 1.0) / 126.0);
    to(&mut look, knob);
    drag(&mut look, knob, at(0.3), |_| {});
    let v = look.app.canvas.shapes[0].velocity.expect("a velocity of its own");
    assert!((30..=50).contains(&v), "dragged at the first press: {v}");
    assert_eq!(look.app.canvas.shapes[0].anchors[0].at, Pt::new(2.5, 0.0), "the shape stays");
    assert_eq!(look.app.view.shape_sel, vec![0], "still selected");
    // One undo step.
    let _ = look.app.update(Message::Undo);
    assert_eq!(look.app.canvas.shapes[0].velocity, None);
}

#[test]
fn a_physics_slider_in_the_panel_takes_the_first_press_and_is_one_undo_step() {
    let Some((mut look, off)) = window(vec![line(0, (2.5, 0.0), (3.5, 0.0))]) else { return };
    look.app.view.shape_sel = vec![0];
    look.settle(&[]);
    let _ = look.app.update(Message::Phys(crate::app::physics::PhysMsg::Add));
    look.settle(&[]);
    let (p, side) = look.app.tips.spot.get().expect("the panel placed");
    assert_eq!(side, crate::app::tips::Side::Margin);
    // Rows: velocity, smooth, simplify, the tangents' chips, gravity, inertia: inertia is 5 down.
    let (x0, x1, y) = crate::app::tips::velocity_slider_in(p);
    let y = y + 5.0 * (crate::app::tips::ROW_H + 4.0);
    let at = |f: f32| Point::new(x0 + (x1 - x0) * f + off.x, y + off.y);
    let knob = at(0.0);
    to(&mut look, knob);
    drag(&mut look, knob, at(0.6), |_| {});
    let t = look.app.canvas.shapes[0].tangents[0].clone();
    // The app's lying fader (a bound slider, see `bind`): a drag moves it by as much as the
    // pointer goes (not to where it is let go, as iced's slider did).
    assert!((0.3..=1.0).contains(&t.settings.inertia), "dragged at the first press: {}", t.settings.inertia);
    assert_eq!(look.app.view.shape_sel, vec![0], "still selected");
    let _ = look.app.update(Message::Undo);
    assert!(look.app.canvas.shapes[0].tangents[0].settings.inertia.abs() < 1e-6, "one undo step");
}

#[test]
fn a_full_width_shapes_panel_goes_under_or_over_it_clear_of_its_box() {
    let Some((look, _)) = full_width() else { return };
    let (p, side) = look.app.tips.spot.get().expect("the panel placed");
    assert!(matches!(side, crate::app::tips::Side::Below | crate::app::tips::Side::Above), "no room on the left: {side:?}");
    let v = look.app.canvas_view();
    let r = v.sel_rect(&look.app.canvas.shapes, &look.app.view.shape_sel).expect("a selection");
    let reach = crate::model::transform::BOX_PAD + crate::model::transform::KNOB_RISE;
    let (top, bottom) = (r.y0.min(r.y1) - reach, r.y0.max(r.y1) + reach);
    assert!(f64::from(p.y) >= bottom || f64::from(p.y) < top, "off the box and its knob: {p:?} {top} {bottom}");
}

#[test]
fn a_block_chords_inner_notes_show_the_up_down_cursor_and_its_edges_the_hand() {
    let b = crate::model::block::Block::new(Pt::new(0.0, 0.0), Pt::new(4.0, 7.0));
    let Some((mut look, off)) = window(vec![Shape::of_block(0, b.clone())]) else { return };
    let rows = b.voice_rows(&look.app.inst_scale(0), look.app.steps().beats());
    assert_eq!(rows.len(), 2, "two inner notes");
    for (_, r) in &rows {
        let p = win(&look, off, 2.0, r.degree);
        to(&mut look, p);
        assert_eq!(look.interaction(), Some(mouse::Interaction::ResizingVertically), "inner note at {}", r.degree);
    }
    // The bottom and top are the box's edges: the block, taken whole.
    for d in [0.0, 7.0] {
        let p = win(&look, off, 2.0, d);
        to(&mut look, p);
        assert_eq!(look.interaction(), Some(mouse::Interaction::Grab), "edge at {d}");
    }
    // Inside, off the notes: nothing.
    let p = win(&look, off, 2.0, (rows[0].1.degree + rows[1].1.degree) / 2.0);
    to(&mut look, p);
    assert_eq!(look.interaction(), Some(mouse::Interaction::default()));
    // Pressed and dragged through the window: the voice moves (one undo step).
    let p = win(&look, off, 2.0, rows[0].1.degree);
    let q = win(&look, off, 2.0, rows[0].1.degree + 1.0);
    to(&mut look, p);
    look.settle(&[PRESS]);
    to(&mut look, Point::new(p.x, p.y - 4.0));
    to(&mut look, q);
    assert_eq!(look.interaction(), Some(mouse::Interaction::ResizingVertically), "while dragging too");
    look.settle(&[RELEASE]);
    assert!(look.app.canvas.shapes[0].block.as_deref().unwrap().voices_moved());
}
