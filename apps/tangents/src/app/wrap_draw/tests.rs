//! Wrap-around drawing: see the module notes.

use crate::app::roll::tests_support::app;
use crate::app::{Message, Tangents};
use crate::model::notes::NoteKey;
use crate::model::rotate::turned_note;
use crate::model::shapes::Pt;
use crate::model::transform::Mods;
use crate::state::{CanvasTool, Editor};
use crate::ui::canvas::CanvasInput;
use iced::Point;

const Q: i64 = soundcraft_time::TICKS_PER_QUARTER;

/// The canvas on a project `bars` long, laid out (its editors 1000 wide), `tool` on.
fn canvas(bars: i64, tool: CanvasTool) -> Tangents {
    let mut a = app();
    a.studio.action("bars", |s, k| s.set_bars(k, bars)).unwrap();
    a.sync();
    let _ = a.update(Message::SetEditor(Editor::Canvas));
    a.view.avail_w = 1000.0;
    let _ = a.update(Message::Canvas(CanvasInput::Resized(iced::Size::new(1000.0, 600.0))));
    let _ = a.update(Message::SetCanvasTool(tool));
    a.studio.reset_history();
    a
}

fn len(a: &Tangents) -> f64 {
    a.studio.total_ticks() as f64 / Q as f64
}

fn at(a: &Tangents, t: f64, d: f64) -> Point {
    let (x, y) = a.canvas_view().to_screen(Pt::new(t, d));
    Point::new(x, y)
}

fn press(a: &mut Tangents, p: Point) {
    let _ = a.update(Message::Canvas(CanvasInput::Press { at: p, mods: Mods::default(), double: false }));
}

fn drag(a: &mut Tangents, p: Point) {
    let _ = a.update(Message::Canvas(CanvasInput::Drag { at: p, mods: Mods::default() }));
}

fn release(a: &mut Tangents, p: Point) {
    let _ = a.update(Message::Canvas(CanvasInput::Release { at: p }));
}

/// A line from (t0, d0) to (t1, d1), drawn with the pointer (through its middle).
fn draw(a: &mut Tangents, from: (f64, f64), to: (f64, f64)) {
    let (p, q) = (at(a, from.0, from.1), at(a, to.0, to.1));
    press(a, p);
    drag(a, Point::new((p.x + q.x) / 2.0, (p.y + q.y) / 2.0));
    drag(a, q);
    release(a, q);
}

fn rendered(a: &Tangents) -> Vec<NoteKey> {
    let mut v: Vec<NoteKey> = a.studio.rendered().into_iter().map(|r| r.key).collect();
    v.sort_by_key(|n| (n.start, n.pitch, n.length));
    v
}

fn spans(a: &Tangents) -> Vec<(f64, f64)> {
    a.canvas.shapes.iter().map(|s| s.bounds().map(|b| (b.0, b.1)).unwrap()).collect()
}

/// The notes the same line plays on an arrangement twice as long, wrapped round as a loop
/// does (a note across the end in two, the second struck again at the start).
fn looped(bars: i64, from: (f64, f64), to: (f64, f64)) -> Vec<NoteKey> {
    let mut b = canvas(2 * bars, CanvasTool::Line);
    let half = b.studio.total_ticks() / 2;
    draw(&mut b, from, to);
    assert_eq!(b.canvas.shapes.len(), 1, "inside the long one: no wrap");
    let mut v: Vec<NoteKey> = rendered(&b)
        .into_iter()
        .flat_map(|n| turned_note(n.start, n.length, 0, half, true).into_iter().map(move |(s, l)| NoteKey { pitch: n.pitch, start: s, length: l }))
        .collect();
    v.sort_by_key(|n| (n.start, n.pitch, n.length));
    v.dedup();
    v
}

#[test]
fn a_line_drawn_past_the_end_wraps_and_plays_as_a_looped_stroke_in_one_step() {
    let mut a = canvas(2, CanvasTool::Line);
    let l = len(&a);
    let (from, to) = ((l - 2.5, 0.0), (l + 2.5, 5.0));
    draw(&mut a, from, to);
    assert_eq!(spans(&a), vec![(l - 2.5, l + 2.5)], "one shape, as drawn");
    assert!(a.canvas.shapes[0].wrap && a.canvas.shapes[0].group.is_empty(), "going round the end");
    assert_eq!(a.view.shape_sel, vec![0], "selected");
    // Its note handles are on both parts: those of what lies past the end show at the start.
    let handles = a.shown_note_grips(false).expect("note handles");
    assert!(handles.iter().any(|h| h.at.t >= l - 2.5) && handles.iter().any(|h| h.at.t < 2.5), "{handles:?}");
    assert!(handles.iter().all(|h| (0.0..l).contains(&h.at.t)), "all inside the arrangement");
    // The part at the start is the shape too: a press on it picks it, and a note handle there
    // dragged up moves that note (the seam is no end: the notes before it follow).
    let _ = a.update(Message::SetCanvasTool(CanvasTool::Select));
    let on_start = at(&a, 1.0, crate::model::render::degree_on(&a.canvas.shapes[0], l + 1.0).unwrap());
    a.view.shape_sel.clear();
    press(&mut a, on_start);
    release(&mut a, on_start);
    assert_eq!(a.view.shape_sel, vec![0], "picked by its part at the start");
    let before = rendered(&a);
    let h = handles.iter().filter(|h| h.at.t < 2.5).min_by(|x, y| x.at.t.total_cmp(&y.at.t)).unwrap();
    let (h0, h1) = (at(&a, h.at.t, h.at.d), at(&a, h.at.t, h.at.d + 3.0));
    press(&mut a, h0);
    drag(&mut a, Point::new(h0.x, h0.y - 8.0));
    drag(&mut a, h1);
    release(&mut a, h1);
    let after = rendered(&a);
    assert_ne!(after.iter().find(|n| n.start == 0).map(|n| n.pitch), before.iter().find(|n| n.start == 0).map(|n| n.pitch), "the note at the start moved");
    assert!(a.canvas.shapes[0].wrap && a.canvas.shapes.len() == 1);
    let _ = a.update(Message::Undo);
    let _ = a.update(Message::SetCanvasTool(CanvasTool::Line));
    let mut got = rendered(&a);
    got.dedup();
    assert!(!got.is_empty());
    assert_eq!(got, looped(2, from, to), "the notes of the stroke with the arrangement looping under it");
    assert_eq!(a.studio.engine.undo_history().len(), 1, "one step");
    assert!(a.view.wrap_ext.is_none(), "the extension gone on release");
    let _ = a.update(Message::Undo);
    assert!(a.canvas.shapes.is_empty() && rendered(&a).is_empty(), "one undo takes it");
}

#[test]
fn wrapping_off_draws_as_before() {
    let mut a = canvas(2, CanvasTool::Line);
    let _ = a.update(Message::ToggleWrapDraw);
    assert!(!a.wraps());
    let l = len(&a);
    draw(&mut a, (l - 2.5, 0.0), (l + 2.5, 5.0));
    assert_eq!(spans(&a), vec![(l - 2.5, l + 2.5)], "held as drawn, standing out past the end");
    assert!(a.canvas.shapes[0].group.is_empty());
    assert!(rendered(&a).iter().all(|n| (n.start as f64) >= (l - 2.5) * Q as f64 - 1.0), "nothing at the start");
    assert!(a.view.wrap_ext.is_none(), "no extension");
    // The setting travels in the preferences; an older file wraps.
    let p = crate::model::project::Prefs { wrap_draw_off: true, ..Default::default() };
    let back: crate::model::project::Prefs = serde_json::from_str(&serde_json::to_string(&p).unwrap()).unwrap();
    assert!(back.wrap_draw_off);
    let old: crate::model::project::Prefs = serde_json::from_str("{}").unwrap();
    assert!(!old.wrap_draw_off, "on by default");
}

#[test]
fn a_shape_drawn_wholly_past_the_end_moves_to_the_start() {
    let mut a = canvas(2, CanvasTool::Line);
    let l = len(&a);
    draw(&mut a, (l + 1.0, 0.0), (l + 3.0, 4.0));
    assert_eq!(spans(&a), vec![(1.0, 3.0)]);
    assert!(a.canvas.shapes[0].group.is_empty(), "one shape: no group");
}

#[test]
fn a_stroke_ends_one_arrangement_past_the_end() {
    let mut a = canvas(1, CanvasTool::Line);
    let l = len(&a);
    draw(&mut a, (l - 1.0, 0.0), (3.0 * l, 4.0));
    let s = spans(&a);
    assert_eq!(s.len(), 1);
    assert!((s[0].1 - 2.0 * l).abs() < 1e-6, "held at the extension's end: {s:?}");
}

#[test]
fn the_extension_opens_near_the_end_widens_the_block_and_goes_on_release() {
    let mut a = canvas(1, CanvasTool::Brush);
    let total = a.studio.total_ticks();
    let before = a.view.block(total);
    let l = len(&a);
    let p = at(&a, l - 3.0, 0.0);
    press(&mut a, p);
    let p = at(&a, l - 2.0, 1.0);
    drag(&mut a, p);
    assert!(a.view.wrap_ext.is_none(), "not near the end yet");
    let p = at(&a, l - 0.05, 2.0);
    drag(&mut a, p);
    assert_eq!(a.view.wrap_ext, Some(2 * total), "open near the end");
    let wide = a.view.block(total);
    assert_eq!(wide.left, before.left, "the block keeps its place");
    // As far as the room goes (the block is centred: the room right of it); past that the
    // view scrolls on at the edge.
    let room = a.view.avail_w - before.left - crate::model::viewport::GUTTER - crate::model::viewport::TAIL;
    assert!(wide.grid_w > before.grid_w + 20.0 && (wide.grid_w - room).abs() < 0.5, "and grows: {} -> {}", before.grid_w, wide.grid_w);
    assert!(a.wrap_max_scroll().is_some_and(|m| m > 400.0), "the rest of the extension by scrolling");
    let p = at(&a, l + 0.14, 3.0);
    drag(&mut a, p);
    let ghost = a.wrap_view().and_then(|w| w.ghost).expect("the wrapped part's ghost");
    assert!(ghost.bounds().unwrap().0 < 0.0, "at the start");
    assert!(a.frame_reasons().is_empty(), "no frames while the pointer is away from the edge");
    let p = at(&a, l + 0.14, 3.0);
    release(&mut a, p);
    assert!(a.view.wrap_ext.is_none() && a.wrap_view().is_none());
    assert_eq!(a.view.block(total), before, "the block as it was");
    assert_eq!(a.canvas.shapes.len(), 1, "the brush stroke goes round");
    assert!(a.canvas.shapes[0].wrap);
    assert!(a.canvas.shapes.iter().all(|s| s.ink.is_some()));
    // At rest: no edge scroll (the idle audit has the rest), nothing saved of it.
    assert!(!a.frame_reasons().contains(&"draw edge scroll"));
    let json = serde_json::to_string(&a.projects.meta).unwrap();
    assert!(!json.contains("wrap_ext"), "nothing of the extension saved");
}

#[test]
fn a_long_arrangement_scrolls_on_at_the_edge_into_the_extension() {
    let mut a = canvas(16, CanvasTool::Line);
    // All the way out it would all show: zoomed in enough to scroll.
    a.view.vp.px_per_beat = 40.0;
    let total = a.studio.total_ticks();
    let max = a.view.vp.max_scroll(total, a.view.avail());
    assert!(max > 0.0, "it scrolls");
    a.view.vp.scroll_x = max;
    let l = len(&a);
    let right = crate::model::viewport::GUTTER + a.view.block(total).grid_w;
    let p = at(&a, l - 1.0, 0.0);
    press(&mut a, p);
    let edge = Point::new(right - 2.0, at(&a, 0.0, 3.0).y);
    drag(&mut a, edge);
    assert!(a.view.wrap_ext.is_some());
    assert!(a.frame_reasons().contains(&"draw edge scroll"), "{:?}", a.frame_reasons());
    a.wrap_scroll_by(300.0, edge, Mods::default());
    assert!(a.view.vp.scroll_x > max + 299.0, "past the arrangement's end");
    release(&mut a, edge);
    assert!(a.canvas.shapes.len() == 1 && a.canvas.shapes[0].wrap, "wrapped: {:?}", spans(&a));
    assert!(a.view.vp.scroll_x <= max + 0.01, "back inside");
    assert!(!a.frame_reasons().contains(&"draw edge scroll"));
}

#[test]
fn a_curve_placed_past_the_end_wraps_when_finished() {
    let mut a = canvas(2, CanvasTool::Curve);
    let l = len(&a);
    for (t, d) in [(l - 2.0, 0.0), (l - 0.1, 3.0), (l + 1.5, 1.0)] {
        let p = at(&a, t, d);
        press(&mut a, p);
        release(&mut a, p);
    }
    assert!(a.view.wrap_ext.is_some(), "open while the curve is placed");
    let _ = a.update(Message::Enter);
    assert!(a.canvas.shapes.len() == 1 && a.canvas.shapes[0].wrap);
    assert!(a.view.wrap_ext.is_none());
}

#[test]
fn a_wrapped_shape_suggests_no_repeats_a_plain_one_does() {
    let mut a = canvas(2, CanvasTool::Line);
    draw(&mut a, (0.5, 0.0), (1.5, 3.0));
    assert!(a.ar.suggest.is_some(), "a plain line: its repeats");
    let l = len(&a);
    draw(&mut a, (l - 1.0, 0.0), (l + 1.0, 3.0));
    assert!(a.ar.suggest.is_none(), "a wrapped pair: none");
}

#[test]
fn make_this_the_1_after_a_wrap_keeps_the_sound() {
    let mut a = canvas(2, CanvasTool::Line);
    let l = len(&a);
    draw(&mut a, (l - 2.5, 0.0), (l + 2.5, 5.0));
    let total = a.studio.total_ticks();
    let off = a.studio.ticks_per_bar();
    let mut want: Vec<NoteKey> = rendered(&a)
        .into_iter()
        .flat_map(|n| turned_note(n.start, n.length, off, total, true).into_iter().map(move |(s, l)| NoteKey { pitch: n.pitch, start: s, length: l }))
        .collect();
    want.sort_by_key(|n| (n.start, n.pitch, n.length));
    want.dedup();
    a.make_the_one(off);
    assert!(a.status.as_ref().is_none_or(|s| !s.0.starts_with("can't")), "{:?}", a.status);
    let mut got = rendered(&a);
    got.dedup();
    assert_eq!(got, want);
}
