use super::*;
use crate::app::Message;
use crate::model::drums::row_top;
use crate::model::shapes::Pt;
use crate::model::transform::Mods;
use crate::state::Editor;
use crate::ui::canvas::CanvasInput;
use crate::ui::drums::DrumInput;
use iced::keyboard::{Location, Modifiers, key};

fn app() -> Tangents {
    let mut a = crate::app::roll::tests_support::app();
    let _ = a.update(Message::SetEditor(Editor::Canvas));
    let _ = a.update(Message::Canvas(CanvasInput::Resized(Size::new(1000.0, 600.0))));
    a.view.window_w = 1440.0;
    a.view.window_h = 900.0;
    a.qt.fake_now = Some(Instant::now());
    a
}

fn at(a: &Tangents, t: f64, d: f64) -> Point {
    let (x, y) = a.canvas_view().to_screen(Pt::new(t, d));
    Point::new(x, y)
}

fn q(a: &mut Tangents, e: ChordEvent) {
    let _ = a.update(Message::Quick(QuickMsg::Area(e)));
}

fn later(a: &mut Tangents, ms: u64) {
    a.qt.fake_now = a.qt.fake_now.map(|t| t + Duration::from_millis(ms));
}

/// The document, both undo stacks, the shapes.
fn state(a: &Tangents) -> (String, (Vec<u64>, Vec<u64>), String) {
    let doc = serde_json::to_string(a.studio.engine.session()).unwrap();
    (doc, a.studio.engine.stack_serials(), format!("{:?}", a.canvas.shapes))
}

/// A left press (the area's word first, as the window delivers it), the press and drag messages,
/// then the chord: the gesture is called off at once, and stays so through the release (the
/// window drops it; delivered anyway, it does nothing) and the chord's end.
/// Whether the gesture had changed the document before the chord came.
fn chord_mid(a: &mut Tangents, what: &str, press: &[Message], release: &[Message]) -> bool {
    let before = state(a);
    let tool = a.view.canvas_tool;
    // What sounds for a while ends by itself: only a note left held counts.
    let held = |a: &mut Tangents| {
        a.audition.tick(Instant::now() + Duration::from_secs(60));
        a.audition.held().pitches(|_, _| true).len()
    };
    assert_eq!(held(a), 0);
    q(a, ChordEvent::LeftDown);
    let _ = a.update(Message::Insp(crate::app::inspector_tabs::InspMsg::Button(true)));
    for m in press {
        let _ = a.update(m.clone());
    }
    let changed = state(a) != before;
    let p = Point::new(400.0, 300.0);
    q(a, ChordEvent::RightDown(p));
    assert!(a.qt.phase.is_some() && a.qt.swallow, "{what}: the chord begins the switch");
    assert_eq!(state(a), before, "{what}: called off at the chord: the document and its history as they were");
    assert!(a.canvas.drag.is_none() && a.drag.is_none() && a.paint.is_none() && a.drum_drag.is_none(), "{what}: no drag left");
    assert!(!a.gesture_in_progress(), "{what}: no gesture open");
    assert_eq!(held(a), 0, "{what}: nothing left held sounding");
    // The chord held a while (no toggle), let go; then the left button.
    later(a, 300);
    a.quick_tick();
    q(a, ChordEvent::RightUp);
    for m in release {
        let _ = a.update(m.clone());
    }
    q(a, ChordEvent::LeftUp);
    let _ = a.update(Message::Chords(crate::app::chords::ChordMsg::Panel(crate::app::chord_panel::PanelMsg::Release)));
    assert_eq!(state(a), before, "{what}: the release did nothing");
    assert_eq!(a.view.canvas_tool, tool, "{what}: a still hold takes the tool it began on");
    assert!(a.qt.phase.is_none() && !a.qt.swallow && a.status.is_none(), "{what}: {:?}", a.status);
    changed
}

fn press(at: Point) -> Message {
    Message::Canvas(CanvasInput::Press { at, mods: Mods::default(), double: false })
}

fn drag(at: Point) -> Message {
    Message::Canvas(CanvasInput::Drag { at, mods: Mods::default() })
}

fn release(at: Point) -> Message {
    Message::Canvas(CanvasInput::Release { at })
}

fn stroke(a: &mut Tangents, pts: &[Point]) {
    let _ = a.update(press(pts[0]));
    for p in &pts[1..] {
        let _ = a.update(drag(*p));
    }
    let _ = a.update(release(pts[pts.len() - 1]));
}

#[test]
fn a_quick_chord_toggles_select_and_the_last_other_tool() {
    let mut a = app();
    assert_eq!(a.view.canvas_tool, CanvasTool::Brush);
    let click = |a: &mut Tangents| {
        q(a, ChordEvent::LeftDown);
        q(a, ChordEvent::RightDown(Point::new(500.0, 300.0)));
        later(a, 80);
        q(a, ChordEvent::RightUp);
        q(a, ChordEvent::LeftUp);
    };
    click(&mut a);
    assert_eq!(a.view.canvas_tool, CanvasTool::Select);
    click(&mut a);
    assert_eq!(a.view.canvas_tool, CanvasTool::Brush, "back to the brush");
    let _ = a.update(Message::SetCanvasTool(CanvasTool::Line));
    click(&mut a);
    assert_eq!(a.view.canvas_tool, CanvasTool::Select);
    click(&mut a);
    assert_eq!(a.view.canvas_tool, CanvasTool::Line, "the last tool other than select");
    // A tool put in place another way (neither select nor the one remembered): kept for the way back.
    a.view.canvas_tool = CanvasTool::Curve;
    assert_eq!(a.qt.last, CanvasTool::Line);
    click(&mut a);
    assert_eq!(a.view.canvas_tool, CanvasTool::Select);
    click(&mut a);
    assert_eq!(a.view.canvas_tool, CanvasTool::Curve);
    // Letting the left button go first ends it the same way.
    q(&mut a, ChordEvent::LeftDown);
    q(&mut a, ChordEvent::RightDown(Point::new(500.0, 300.0)));
    later(&mut a, 50);
    q(&mut a, ChordEvent::LeftUp);
    assert_eq!(a.view.canvas_tool, CanvasTool::Select);
    q(&mut a, ChordEvent::RightUp);
    assert_eq!(a.view.canvas_tool, CanvasTool::Select, "the right button's release after it changes nothing");
    // Held past the quick time without moving, let go before the strip came: nothing changes.
    q(&mut a, ChordEvent::LeftDown);
    q(&mut a, ChordEvent::RightDown(Point::new(500.0, 300.0)));
    later(&mut a, 260);
    q(&mut a, ChordEvent::RightUp);
    q(&mut a, ChordEvent::LeftUp);
    assert_eq!(a.view.canvas_tool, CanvasTool::Select);
}

#[test]
fn held_the_strip_shows_the_pointer_picks_and_letting_go_takes_it() {
    let mut a = app();
    let p = Point::new(700.0, 400.0);
    q(&mut a, ChordEvent::LeftDown);
    q(&mut a, ChordEvent::RightDown(p));
    later(&mut a, 120);
    a.quick_tick();
    assert!(a.qt.phase.as_ref().is_some_and(|p| p.strip.is_none()), "not yet");
    assert!(a.busy_reasons().contains(&"tool switch"), "ticks while it waits");
    later(&mut a, 100);
    a.quick_tick();
    let ph = a.qt.phase.clone().unwrap();
    let s = ph.strip.unwrap();
    assert!(!a.busy_reasons().contains(&"tool switch"), "no more ticks once it shows");
    // The brush (the rail's second) under the pointer and lit.
    assert_eq!(ph.pick, 1);
    assert!((s.left + PAD + 1.5 * CELL - p.x).abs() < 0.01 && (s.top + Strip::height() / 2.0 - p.y).abs() < 0.01);
    // Two cells right: the curve; far right: held on the last (the knife); far left: select.
    q(&mut a, ChordEvent::Move(Point::new(p.x + 2.0 * CELL + 3.0, p.y + 4.0)));
    assert_eq!(a.qt.phase.as_ref().unwrap().pick, 3);
    q(&mut a, ChordEvent::Move(Point::new(p.x + 20.0 * CELL, p.y)));
    assert_eq!(a.qt.phase.as_ref().unwrap().pick, CANVAS_TOOLS.len() - 1);
    q(&mut a, ChordEvent::Move(Point::new(p.x - 20.0 * CELL, p.y)));
    assert_eq!(a.qt.phase.as_ref().unwrap().pick, 0);
    assert_eq!(a.qt.phase.as_ref().unwrap().strip, Some(s), "the strip stays put");
    q(&mut a, ChordEvent::Move(Point::new(p.x + CELL, p.y)));
    q(&mut a, ChordEvent::RightUp);
    assert_eq!(a.view.canvas_tool, CanvasTool::Line);
    assert!(a.qt.phase.is_none() && a.qt.swallow, "the left button still held: its input still dropped");
    q(&mut a, ChordEvent::LeftUp);
    assert!(!a.qt.swallow);
    // Moved at once (before the hold's time), the strip shows at once.
    q(&mut a, ChordEvent::LeftDown);
    q(&mut a, ChordEvent::RightDown(p));
    q(&mut a, ChordEvent::Move(Point::new(p.x - CELL, p.y)));
    assert_eq!(a.qt.phase.as_ref().and_then(|p| p.strip.map(|_| p.pick)), Some(1), "from the line one left: the brush");
    // Escape puts it away, the tool as it was.
    let _ = a.update(Message::Key(key_event(true, Key::Named(key::Named::Escape), key::Code::Escape)));
    assert!(a.qt.phase.is_none());
    assert_eq!(a.view.canvas_tool, CanvasTool::Line);
    q(&mut a, ChordEvent::RightUp);
    q(&mut a, ChordEvent::LeftUp);
    assert_eq!(a.view.canvas_tool, CanvasTool::Line);
}

#[test]
fn the_wave_tools_kinds_pop_out_the_last_one_under_the_pointer() {
    let mut a = app();
    a.view.wave_kind = WaveKind::Saw;
    let saw = WaveKind::ALL.iter().position(|k| *k == WaveKind::Saw).unwrap();
    let p = Point::new(700.0, 400.0);
    let open = |a: &mut Tangents| {
        q(a, ChordEvent::LeftDown);
        q(a, ChordEvent::RightDown(p));
        later(a, 250);
        a.quick_tick();
    };
    open(&mut a);
    // From the brush three cells right: the wave tool; its kinds above, the saw under the pointer.
    let x = p.x + 3.0 * CELL;
    q(&mut a, ChordEvent::Move(Point::new(x, p.y)));
    let ph = a.qt.phase.clone().unwrap();
    assert_eq!(CANVAS_TOOLS[ph.pick].0, CanvasTool::Wave);
    let sub = ph.sub.expect("the kinds pop out");
    let main = ph.strip.unwrap();
    assert!(sub.above && sub.strip.bottom() <= main.top - SUB_GAP + 0.01, "above the tools");
    assert!((sub.strip.left + PAD + (saw as f32 + 0.5) * CELL - x).abs() < 0.01, "the last kind under the pointer");
    // Up onto it: the saw, straight; one cell right: the next kind.
    let up = main.top - SUB_GAP - 10.0;
    q(&mut a, ChordEvent::Move(Point::new(x, up)));
    assert!(a.qt.phase.as_ref().unwrap().sub.is_some_and(|s| s.inside && s.kind == saw));
    q(&mut a, ChordEvent::Move(Point::new(x + CELL, up)));
    assert_eq!(a.qt.phase.as_ref().unwrap().pick, ph.pick, "the tools' light held on the wave");
    // Back onto the tools: picking tools again (one cell right of the wave: the block chord).
    q(&mut a, ChordEvent::Move(Point::new(x + CELL, p.y)));
    assert_eq!(CANVAS_TOOLS[a.qt.phase.as_ref().unwrap().pick].0, CanvasTool::Block);
    assert!(a.qt.phase.as_ref().unwrap().sub.is_none(), "off the wave: the kinds go");
    // Back to the wave and up, one kind right, let go: the wave tool with that kind.
    q(&mut a, ChordEvent::Move(Point::new(x, p.y)));
    q(&mut a, ChordEvent::Move(Point::new(x, up)));
    q(&mut a, ChordEvent::Move(Point::new(x + CELL, up)));
    q(&mut a, ChordEvent::RightUp);
    q(&mut a, ChordEvent::LeftUp);
    assert_eq!((a.view.canvas_tool, a.view.wave_kind), (CanvasTool::Wave, WaveKind::ALL[saw + 1]));
    // Let go on the wave tool itself: the kind it had.
    let _ = a.update(Message::SetCanvasTool(CanvasTool::Brush));
    open(&mut a);
    q(&mut a, ChordEvent::Move(Point::new(x, p.y)));
    q(&mut a, ChordEvent::RightUp);
    q(&mut a, ChordEvent::LeftUp);
    assert_eq!((a.view.canvas_tool, a.view.wave_kind), (CanvasTool::Wave, WaveKind::ALL[saw + 1]));
    // Escape with the kinds open: neither the tool nor the kind changes.
    let _ = a.update(Message::SetCanvasTool(CanvasTool::Brush));
    open(&mut a);
    q(&mut a, ChordEvent::Move(Point::new(x, p.y)));
    q(&mut a, ChordEvent::Move(Point::new(x - CELL, up)));
    let _ = a.update(Message::Key(key_event(true, Key::Named(key::Named::Escape), key::Code::Escape)));
    q(&mut a, ChordEvent::RightUp);
    q(&mut a, ChordEvent::LeftUp);
    assert_eq!((a.view.canvas_tool, a.view.wave_kind), (CanvasTool::Brush, WaveKind::ALL[saw + 1]));
    // Near the window's top: the kinds below the tools.
    let w = Strip::place(Point::new(700.0, 12.0), 1, CANVAS_TOOLS.len(), a.view.window_size());
    let sub = sub_at(&w, 700.0, WaveKind::Saw, a.view.window_size());
    assert!(!sub.above && sub.strip.top >= w.bottom() + SUB_GAP - 0.01, "{sub:?}");
}

#[test]
fn the_strip_slides_in_by_the_edges_and_steps_over_what_is_not_offered() {
    let win = Size::new(960.0, 640.0);
    let n = CANVAS_TOOLS.len();
    for (p, start) in [(Point::new(2.0, 2.0), n - 1), (Point::new(958.0, 638.0), 0), (Point::new(480.0, 320.0), 3)] {
        let s = Strip::place(p, start, n, win);
        assert!(s.left >= EDGE && s.left + Strip::width(n) <= win.width - EDGE, "{s:?}");
        assert!(s.top >= EDGE && s.bottom() <= win.height - EDGE, "{s:?}");
        // The pick stays relative: the current tool where it began, a cell a step.
        assert_eq!(s.slot(p.x), start);
    }
    let avail = [true, true, false, false, true];
    assert_eq!(nearest(&avail, 2, 1), 4, "moving right over two dim ones: the next offered");
    assert_eq!(nearest(&avail, 3, 4), 1, "moving left: the next offered that way");
    assert_eq!(nearest(&avail, 4, 1), 4);
}

#[test]
fn every_gesture_a_left_press_begins_is_called_off_by_the_chord() {
    // Drawing tools on the canvas.
    let mut a = app();
    let (p0, p1, p2) = (at(&a, 0.1, 0.0), at(&a, 1.0, 2.0), at(&a, 2.0, -1.0));
    // Something for the knife and the select tool to act on.
    let _ = a.update(Message::SetCanvasTool(CanvasTool::Line));
    let line = [at(&a, 0.0, 1.0), at(&a, 3.0, 1.0)];
    stroke(&mut a, &line);
    assert_eq!(a.canvas.shapes.len(), 1);
    for t in [CanvasTool::Brush, CanvasTool::Line, CanvasTool::Curve, CanvasTool::Wave, CanvasTool::Block, CanvasTool::Knife] {
        let _ = a.update(Message::SetCanvasTool(t));
        let curve = a.canvas.curve.clone();
        let cut = at(&a, 1.5, 3.0);
        chord_mid(&mut a, &format!("{t:?}"), &[press(p0), drag(p1), drag(p2), drag(cut)], &[release(cut)]);
        assert_eq!(a.canvas.curve, curve, "{t:?}: no anchor left placed");
    }
    // The select tool: a move of the line (written as it goes), and a marquee.
    let _ = a.update(Message::SetCanvasTool(CanvasTool::Select));
    a.view.shape_sel.clear();
    let on_line = at(&a, 1.5, 1.0);
    let (m1, m2) = (at(&a, 2.0, 3.0), at(&a, 2.5, 4.0));
    assert!(chord_mid(&mut a, "move", &[press(on_line), drag(m1), drag(m2)], &[release(m2)]), "the move was written as it went");
    assert!(a.view.shape_sel.is_empty(), "the selection as it was before the press");
    let (m1, m2) = (at(&a, 0.2, -3.0), at(&a, 3.5, 3.0));
    chord_mid(&mut a, "marquee", &[press(m1), drag(m2)], &[release(m2)]);
    assert!(a.view.shape_sel.is_empty());
    // The ruler: the playhead's seek is no edit; called off like the rest.
    chord_mid(&mut a, "ruler", &[press(Point::new(p1.x, 4.0)), drag(Point::new(p2.x, 4.0))], &[release(Point::new(p2.x, 4.0))]);
    // The drum grid (drawing): a click (a hit on the press), a painted row, the gutter's sound;
    // (selecting): a move of hits.
    let _ = a.update(Message::SetCanvasTool(CanvasTool::Brush));
    let x = |a: &Tangents, t: i64| a.view.vp.x_of(t) + 2.0;
    let cell = Point::new(x(&a, 0), row_top(1) + 4.0);
    assert!(
        chord_mid(&mut a, "drum click", &[Message::Drums(DrumInput::Press { shift: false, at: cell })], &[Message::Drums(DrumInput::Release)]),
        "the hit was made on the press"
    );
    let (row, x0, x720) = (row_top(7) + 4.0, x(&a, 0), x(&a, 720));
    assert!(chord_mid(
        &mut a,
        "drum paint",
        &[Message::Drums(DrumInput::Press { shift: false, at: Point::new(x0, row) }), Message::Drums(DrumInput::Drag { at: Point::new(x720, row) })],
        &[Message::Drums(DrumInput::Release)],
    ));
    chord_mid(
        &mut a,
        "drum audition",
        &[Message::Drums(DrumInput::Press { shift: false, at: Point::new(4.0, row_top(0) + 4.0) })],
        &[Message::Drums(DrumInput::Release)],
    );
    assert!(a.held_row.is_none());
    let _ = a.update(Message::Drums(DrumInput::Press { shift: false, at: cell }));
    let _ = a.update(Message::Drums(DrumInput::Release));
    let _ = a.update(Message::SetCanvasTool(CanvasTool::Select));
    let (c1, c2) = (Point::new(cell.x + 40.0, cell.y), Point::new(cell.x + 120.0, cell.y + 30.0));
    chord_mid(
        &mut a,
        "drum select",
        &[
            Message::Drums(DrumInput::Press { shift: false, at: cell }),
            Message::Drums(DrumInput::Drag { at: c1 }),
            Message::Drums(DrumInput::Drag { at: c2 }),
        ],
        &[Message::Drums(DrumInput::Release)],
    );
    // A drum header's height handle.
    let t = a.studio.drums.0;
    chord_mid(
        &mut a,
        "header height",
        &[Message::TrackHeight(t, crate::app::heights::HeightMsg::Drag(-30.0))],
        &[Message::TrackHeight(t, crate::app::heights::HeightMsg::End)],
    );
    assert!(a.view.resizing.is_none());
    // A chord dragged from the chord panel over the canvas: nothing dropped.
    a.chords.panel.press = Some(crate::app::chord_panel::Source::Cell(0, crate::model::chords::Kind::Seventh));
    a.chords.panel.dragging = true;
    a.chords.panel.canvas_at = Some(p1);
    chord_mid(&mut a, "chord drag", &[], &[]);
    assert!(a.chords.panel.press.is_none() && a.chords.panel.canvas_at.is_none());
    // A margin marquee (a press in the empty space round the editors).
    chord_mid(
        &mut a,
        "margin",
        &[Message::Canvas(CanvasInput::Outside { at: p0, dist: 10.0, mods: Mods::default() }), Message::MarginPress, drag(p2)],
        &[release(p2), Message::MarginRelease],
    );
}

#[test]
fn a_note_drawn_in_a_piano_roll_lane_under_the_canvas_is_called_off_too() {
    use crate::app::roll_tracks::RollMsg;
    use crate::ui::piano_roll::RollInput;
    let mut a = app();
    let _ = a.update(Message::AddRollTrack);
    let _ = a.update(Message::SetEditor(Editor::Canvas));
    let t = a.studio.roll_tracks()[0].track;
    let lane = |i: RollInput| Message::OnRoll(t.0, RollMsg::Lane(i));
    let _ = a.update(lane(RollInput::Resized(Size::new(800.0, crate::app::roll_tracks::LANE_H))));
    let v = a.roll_view_of(t);
    let y = crate::model::notes::RollView { vp: a.view.vp, scroll_y: v.0, row_h: v.1, top: 0.0 }.y_of(45) + v.1 / 2.0;
    let (p0, p1) = (Point::new(a.view.vp.x_of(0) + 2.0, y), Point::new(a.view.vp.x_of(1920) + 2.0, y));
    // The brush on the canvas: the lanes draw.
    let _ = a.update(Message::SetCanvasTool(CanvasTool::Brush));
    let drew = chord_mid(
        &mut a,
        "roll lane",
        &[lane(RollInput::Press { at: p0, shift: false }), lane(RollInput::Drag { at: p1, shift: false })],
        &[lane(RollInput::Release { at: p1 })],
    );
    assert!(drew, "the note was drawn on the press");
}

#[test]
fn a_plain_right_click_and_a_chord_over_the_controls_are_left_alone() {
    let mut a = app();
    // No chord begun: a right button's release is nothing to it.
    q(&mut a, ChordEvent::RightUp);
    assert!(a.qt.phase.is_none());
    // A control held (a fader): the chord does nothing.
    a.fader = Some(("x".into(), 0.5));
    assert!(!a.quick_ready());
    q(&mut a, ChordEvent::LeftDown);
    q(&mut a, ChordEvent::RightDown(Point::new(100.0, 100.0)));
    assert!(a.qt.phase.is_none() && !a.qt.swallow);
    a.fader = None;
    q(&mut a, ChordEvent::LeftUp);
    // Under a menu or a dialog neither.
    a.view.popup = Some(crate::state::Popup::Add);
    assert!(!a.quick_ready());
}

fn key_event(down: bool, k: Key, code: key::Code) -> keyboard::Event {
    let physical_key = key::Physical::Code(code);
    if down {
        keyboard::Event::KeyPressed {
            key: k.clone(),
            modified_key: k,
            physical_key,
            location: Location::Standard,
            modifiers: Modifiers::empty(),
            text: None,
            repeat: false,
        }
    } else {
        keyboard::Event::KeyReleased { key: k.clone(), modified_key: k, physical_key, location: Location::Standard, modifiers: Modifiers::empty() }
    }
}

fn q_key(down: bool) -> keyboard::Event {
    key_event(down, Key::Character("q".into()), key::Code::KeyQ)
}

#[test]
fn the_key_is_plain_q_and_free_on_the_main_screen() {
    assert!(is_key(&q_key(true)) && is_key(&q_key(false)));
    let cmd_q = keyboard::Event::KeyPressed {
        key: Key::Character("q".into()),
        modified_key: Key::Character("q".into()),
        physical_key: key::Physical::Code(key::Code::KeyQ),
        location: Location::Standard,
        modifiers: Modifiers::COMMAND,
        text: None,
        repeat: false,
    };
    assert!(!is_key(&cmd_q), "cmd q quits");
    // No shortcut of the main screen's on it, nor on the computer keyboard's or the drum keys'.
    assert!(crate::app::keys::shortcut(&q_key(true)).is_none());
    assert!(crate::app::computer_keys::semitone(key::Code::KeyQ).is_none());
    assert!(crate::model::drum_take::key_row(key::Code::KeyQ).is_none());
}

#[test]
fn the_held_key_taps_and_holds_as_the_chord_does() {
    let mut a = app();
    let p = Point::new(600.0, 350.0);
    // A tap (the press past the text field check).
    let _ = a.update(Message::Quick(QuickMsg::KeyGo(p)));
    later(&mut a, 90);
    let _ = a.update(Message::Key(q_key(false)));
    assert_eq!(a.view.canvas_tool, CanvasTool::Select);
    let _ = a.update(Message::Quick(QuickMsg::KeyGo(p)));
    let _ = a.update(Message::Key(q_key(false)));
    assert_eq!(a.view.canvas_tool, CanvasTool::Brush);
    // Held: the strip; the pointer moves; let go takes it.
    let _ = a.update(Message::Quick(QuickMsg::KeyGo(p)));
    later(&mut a, 250);
    a.quick_tick();
    assert!(a.qt.phase.as_ref().is_some_and(|p| p.strip.is_some() && p.by == Trigger::Key));
    q(&mut a, ChordEvent::Move(Point::new(p.x + 2.0 * CELL, p.y)));
    q(&mut a, ChordEvent::RightUp);
    q(&mut a, ChordEvent::LeftUp);
    assert!(a.qt.phase.is_some(), "the mouse's buttons do not end the key's switch");
    let _ = a.update(Message::Key(q_key(false)));
    assert_eq!(a.view.canvas_tool, CanvasTool::Curve);
    // Escape while held: put away.
    let _ = a.update(Message::Quick(QuickMsg::KeyGo(p)));
    later(&mut a, 250);
    a.quick_tick();
    let _ = a.update(Message::Key(key_event(true, Key::Named(key::Named::Escape), key::Code::Escape)));
    let _ = a.update(Message::Key(q_key(false)));
    assert_eq!(a.view.canvas_tool, CanvasTool::Curve);
    // Not while a button is held or a dialog is up.
    a.nav.held = true;
    let _ = a.update(Message::Quick(QuickMsg::KeyGo(p)));
    assert!(a.qt.phase.is_none());
    a.nav.held = false;
    a.credits.open = true;
    let _ = a.update(Message::Quick(QuickMsg::KeyGo(p)));
    assert!(a.qt.phase.is_none());
}

// ---- in the window ----------------------------------------------------------------------------

#[derive(Default)]
struct Strips(Vec<iced::Rectangle>, Vec<iced::Rectangle>);

impl iced::advanced::widget::Operation for Strips {
    fn traverse(&mut self, operate: &mut dyn FnMut(&mut dyn iced::advanced::widget::Operation)) {
        operate(self);
    }
    fn container(&mut self, id: Option<&iced::advanced::widget::Id>, bounds: iced::Rectangle) {
        if id == Some(&iced::advanced::widget::Id::new(STRIP_ID)) {
            self.0.push(bounds);
        } else if id == Some(&iced::advanced::widget::Id::new(SUB_ID)) {
            self.1.push(bounds);
        }
    }
}

fn look(size: &str) -> Option<crate::look::Look> {
    let Ok(mut l) = crate::look::Look::new(Tangents::boot(None)) else {
        eprintln!("no GPU: skipped");
        return None;
    };
    l.step(&format!("size={size}")).ok()?;
    let _ = l.app.update(Message::SetEditor(Editor::Canvas));
    l.settle(&[]);
    Some(l)
}

fn mouse(b: iced::mouse::Button, down: bool) -> iced::Event {
    iced::Event::Mouse(if down { iced::mouse::Event::ButtonPressed(b) } else { iced::mouse::Event::ButtonReleased(b) })
}

#[test]
fn in_the_window_the_chord_takes_the_right_press_and_drops_the_left_release() {
    use iced::mouse::Button;
    let Some(mut l) = look("1440x900") else { return };
    let (ox, oy) = l.app.canvas_origin();
    let sz = l.app.view.roll_size;
    let mid = Point::new(ox + sz.width * 0.5, oy + sz.height * 0.5);
    // A plain right click on the canvas: its menu, as ever.
    l.move_once(mid);
    l.settle(&[mouse(Button::Right, true)]);
    l.settle(&[mouse(Button::Right, false)]);
    assert!(l.app.ctx.menu.is_some(), "the canvas' own menu");
    let _ = l.app.update(Message::Escape);
    l.settle(&[]);
    assert!(l.app.ctx.menu.is_none());
    // A brush stroke under way, then the right button: nothing drawn, no menu, no undo step.
    let before = state(&l.app);
    l.settle(&[mouse(Button::Left, true)]);
    l.move_once(Point::new(mid.x + 40.0, mid.y - 30.0));
    l.move_once(Point::new(mid.x + 80.0, mid.y + 20.0));
    assert!(l.app.canvas.drag.is_some(), "the stroke under way");
    l.settle(&[mouse(Button::Right, true)]);
    assert!(l.app.ctx.menu.is_none() && l.app.canvas.drag.is_none() && l.app.qt.phase.is_some());
    l.move_once(Point::new(mid.x + 82.0, mid.y + 20.0));
    l.settle(&[mouse(Button::Right, false)]);
    l.move_once(Point::new(mid.x + 120.0, mid.y + 40.0));
    l.settle(&[mouse(Button::Left, false)]);
    assert_eq!(state(&l.app), before, "nothing drawn, no undo step");
    assert!(l.app.canvas.drag.is_none() && !l.app.qt.swallow && l.app.ctx.menu.is_none());
    // A press on the inspector (off the editors), then the right button: no switch.
    let w = l.app.view.window_size();
    l.move_once(Point::new(w.width - 60.0, 300.0));
    l.settle(&[mouse(Button::Left, true)]);
    l.settle(&[mouse(Button::Right, true)]);
    assert!(l.app.qt.phase.is_none() && !l.app.qt.swallow, "a chord off the editors does nothing new");
    l.settle(&[mouse(Button::Right, false)]);
    l.settle(&[mouse(Button::Left, false)]);
}

#[test]
fn in_the_window_the_key_toggles_and_waits_while_a_field_has_focus() {
    let Some(mut l) = look("1440x900") else { return };
    let (ox, oy) = l.app.canvas_origin();
    let sz = l.app.view.roll_size;
    l.move_once(Point::new(ox + sz.width * 0.5, oy + sz.height * 0.5));
    let tool = l.app.view.canvas_tool;
    l.settle(&[iced::Event::Keyboard(q_key(true))]);
    l.settle(&[iced::Event::Keyboard(q_key(false))]);
    assert_ne!(l.app.view.canvas_tool, tool, "a tap toggles");
    l.settle(&[iced::Event::Keyboard(q_key(true))]);
    l.settle(&[iced::Event::Keyboard(q_key(false))]);
    assert_eq!(l.app.view.canvas_tool, tool, "and back");
    // The tempo field focused: q is typing, never the switch.
    let mut focus = iced::advanced::widget::operation::focusable::focus::<()>(iced::advanced::widget::Id::new(crate::ui::toolbar::TEMPO_ID));
    l.operate(&mut focus);
    l.settle(&[iced::Event::Keyboard(q_key(true))]);
    assert!(l.app.qt.phase.is_none(), "not while a field has focus");
    l.settle(&[iced::Event::Keyboard(q_key(false))]);
    assert_eq!(l.app.view.canvas_tool, tool);
}

#[test]
fn in_the_window_the_strip_stays_on_screen_at_both_sizes() {
    for size in ["1440x900", "960x640"] {
        let Some(mut l) = look(size) else { return };
        let _ = l.app.update(Message::SetCanvasTool(CanvasTool::Brush));
        let (ox, oy) = l.app.canvas_origin();
        let sz = l.app.view.roll_size;
        let w = l.app.view.window_size();
        let spots =
            [Point::new(ox + 4.0, oy + 4.0), Point::new(ox + sz.width - 4.0, oy + sz.height - 4.0), Point::new(ox + sz.width * 0.5, oy + 10.0)];
        for p in spots {
            l.move_once(p);
            l.settle(&[iced::Event::Keyboard(q_key(true))]);
            assert!(l.app.qt.phase.is_some(), "{size} at {p:?}: the key over the editors");
            // To the wave tool (moved: the strip shows; its kinds pop out too).
            l.move_once(Point::new(p.x + 3.0 * CELL, p.y));
            let mut s = Strips::default();
            l.operate(&mut s);
            assert_eq!((s.0.len(), s.1.len()), (1, 1), "{size} at {p:?}: the strip and the kinds show");
            for r in s.0.iter().chain(&s.1) {
                assert!(r.x >= 0.0 && r.y >= 0.0 && r.x + r.width <= w.width && r.y + r.height <= w.height, "{size} at {p:?}: {r:?} in {w:?}");
            }
            assert!(s.0[0].intersection(&s.1[0]).is_none_or(|i| i.width * i.height < 1.0), "{size}: the kinds clear of the tools");
            l.settle(&[iced::Event::Keyboard(key_event(true, Key::Named(key::Named::Escape), key::Code::Escape))]);
            l.settle(&[iced::Event::Keyboard(q_key(false))]);
            assert!(l.app.qt.phase.is_none());
        }
    }
}
