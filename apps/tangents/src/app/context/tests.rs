use super::*;
use crate::ui::knob::KnobInput;
use crate::ui::xy::XyInput;
use crate::app::mixer::MixMsg;
use crate::app::roll::tests_support::app;
use crate::model::canvas::KNOB_TOP;
use crate::model::shapes::{Anchor, Pt};
use crate::model::transform::{BoxHandle, Mods, box_handles};
use crate::model::wave::Wave;
use crate::state::{CanvasTool, Editor};
use crate::ui::canvas::CanvasInput;
use iced::keyboard::{self, Key, Location, Modifiers, key};

fn canvas_app(shapes: Vec<Shape>) -> Tangents {
    let mut a = app();
    let _ = a.update(Message::SetEditor(Editor::Canvas));
    let _ = a.update(Message::Canvas(CanvasInput::Resized(iced::Size::new(1000.0, 600.0))));
    a.edit_shapes("setup", shapes);
    a.studio.reset_history();
    a
}

fn at(a: &Tangents, t: f64, d: f64) -> Point {
    let (x, y) = a.canvas_view().to_screen(crate::model::shapes::Pt::new(t, d));
    Point::new(x, y)
}

fn canvas(a: &mut Tangents, i: CanvasInput) {
    let _ = a.update(Message::Canvas(i));
}

fn drag(a: &mut Tangents, pts: &[Point], mods: Mods) {
    canvas(a, CanvasInput::Press { at: pts[0], mods, double: false });
    for p in &pts[1..] {
        canvas(a, CanvasInput::Drag { at: *p, mods });
    }
    canvas(a, CanvasInput::Release { at: pts[pts.len() - 1] });
}

/// Mouse wheel notches away from the user (up: faster).
fn wheel(a: &mut Tangents, at: Point, notches: f32, mods: Mods) {
    canvas(a, CanvasInput::Wheel { at, dx: 0.0, dy: -16.0 * notches, zoom: false, lines: true, mods });
}

fn line(p: (f64, f64), q: (f64, f64)) -> Shape {
    Shape::new(0, vec![Anchor::corner(Pt::new(p.0, p.1)), Anchor::corner(Pt::new(q.0, q.1))])
}

/// Beats 0 … 8, two cycles, centre 0, two degrees each way.
fn sine(a: &Tangents) -> Shape {
    Shape::of_wave(a.studio.active, Wave::in_box(WaveKind::Sine, Pt::new(0.0, -2.0), Pt::new(8.0, 2.0), 2.0, 1))
}

fn key_msg(k: Key, code: key::Code, shift: bool, text: Option<&str>) -> Message {
    Message::Key(keyboard::Event::KeyPressed {
        key: k.clone(),
        modified_key: k,
        physical_key: key::Physical::Code(code),
        location: Location::Standard,
        modifiers: if shift { Modifiers::SHIFT } else { Modifiers::empty() },
        text: text.map(Into::into),
        repeat: false,
    })
}

fn letter(c: &str, code: key::Code, shift: bool) -> Message {
    key_msg(Key::Character(c.into()), code, shift, Some(c))
}

fn escape() -> Message {
    key_msg(Key::Named(key::Named::Escape), key::Code::Escape, false, None)
}

fn label(a: &Tangents) -> Option<String> {
    a.canvas_label().map(|l| l.1)
}

#[test]
fn w_picks_the_wave_tool_then_cycles_its_kind() {
    let mut a = canvas_app(vec![]);
    let _ = a.update(letter("w", key::Code::KeyW, false));
    assert_eq!(a.view.canvas_tool, CanvasTool::Wave);
    let first = a.view.wave_kind;
    let _ = a.update(letter("w", key::Code::KeyW, false));
    assert_eq!(a.view.wave_kind, first.cycled(false));
    let _ = a.update(letter("w", key::Code::KeyW, true));
    assert_eq!(a.view.wave_kind, first, "shift w: back");
    let _ = a.update(Message::SetCanvasTool(CanvasTool::Brush));
    let _ = a.update(Message::WaveKind(WaveKind::Pulse));
    assert_eq!((a.view.canvas_tool, a.view.wave_kind), (CanvasTool::Wave, WaveKind::Pulse), "a kind picks the tool too");
}

#[test]
fn drawing_a_wave_with_the_wheel_setting_its_frequency() {
    let mut a = canvas_app(vec![]);
    // Across two bars of a one-bar arrangement: held as drawn (wrapping round off, see
    // `wrap_draw`).
    a.view.wrap_off = true;
    let _ = a.update(Message::WaveKind(WaveKind::Saw));
    let (p, q) = (at(&a, 0.0, 0.0), at(&a, 8.0, 4.0));
    canvas(&mut a, CanvasInput::Press { at: p, mods: Mods::default(), double: false });
    canvas(&mut a, CanvasInput::Drag { at: q, mods: Mods::default() });
    assert_eq!(label(&a).as_deref(), Some("1 per 2 bars · 1 cycles"), "one cycle across to start");
    assert!(a.draft().and_then(|d| d.wave).is_some(), "a live preview");
    // Two notches up: a cycle a bar, then two a bar.
    wheel(&mut a, q, 1.0, Mods::default());
    wheel(&mut a, q, 1.0, Mods::default());
    assert_eq!(label(&a).as_deref(), Some("2 per bar · 4 cycles"));
    // A trackpad: 40 points a step, the rest kept for the next.
    let pad = |a: &mut Tangents| canvas(a, CanvasInput::Wheel { at: q, dx: 0.0, dy: 30.0, zoom: false, lines: false, mods: Mods::default() });
    pad(&mut a);
    assert_eq!(label(&a).as_deref(), Some("2 per bar · 4 cycles"));
    pad(&mut a);
    assert_eq!(label(&a).as_deref(), Some("1 per bar · 2 cycles"), "slower");
    let scroll = (a.view.canvas_scroll_y, a.view.vp);
    canvas(&mut a, CanvasInput::Release { at: q });
    assert_eq!((a.view.canvas_scroll_y, a.view.vp), scroll, "the wheel neither scrolled nor zoomed while drawing");
    assert_eq!(a.canvas.shapes.len(), 1);
    let w = a.canvas.shapes[0].wave.expect("a wave shape");
    assert_eq!((w.kind, w.t0, w.t1, w.cycles), (WaveKind::Saw, 0.0, 8.0, 2.0));
    assert_eq!(a.view.shape_sel, vec![0], "selected");
    assert!(label(&a).is_none());
    let _ = a.update(Message::Undo);
    assert!(a.canvas.shapes.is_empty(), "one undo step");
}

#[test]
fn the_frequency_handle_and_alt_wheel_step_a_selected_wave() {
    let mut a = canvas_app(vec![]);
    let s = sine(&a);
    a.edit_shapes("setup", vec![s.clone()]);
    a.studio.reset_history();
    let _ = a.update(Message::SetCanvasTool(CanvasTool::Select));
    a.view.shape_sel = vec![0];
    // The handle sits at the end of the first cycle (beat 4) on the centre line: dragged to
    // beat 2.3 it steps to a cycle every two beats.
    let h = at(&a, 4.0, 0.0);
    let to = at(&a, 2.3, 0.0);
    drag(&mut a, &[h, Point::new(h.x - 10.0, h.y), to], Mods::default());
    assert_eq!(a.canvas.shapes[0].wave.map(|w| w.cycles), Some(4.0));
    let _ = a.update(Message::Undo);
    assert_eq!(a.canvas.shapes[0], s, "one undo step");
    // Alt and the wheel over it: twice as fast.
    let over = at(&a, 1.0, 2.0);
    wheel(&mut a, over, 1.0, Mods { alt: true, ..Mods::default() });
    assert_eq!(a.canvas.shapes[0].wave.map(|w| w.cycles), Some(4.0));
    // Without alt the wheel scrolls as ever.
    wheel(&mut a, over, 1.0, Mods::default());
    assert_eq!(a.canvas.shapes[0].wave.map(|w| w.cycles), Some(4.0));
}

#[test]
fn cmd_alt_on_a_corner_tapers_a_sine_and_undo_takes_it_back() {
    let mut a = canvas_app(vec![]);
    let s = sine(&a);
    a.edit_shapes("setup", vec![s.clone()]);
    a.studio.reset_history();
    let _ = a.update(Message::SetCanvasTool(CanvasTool::Select));
    a.view.shape_sel = vec![0];
    let r = a.canvas_view().sel_rect(&a.canvas.shapes, &[0]).unwrap();
    let (_, (x, y)) = box_handles(&r, f64::from(KNOB_TOP)).into_iter().find(|(h, _)| *h == BoxHandle::Scale { x: 1, y: -1 }).unwrap();
    let corner = Point::new(x as f32, y as f32);
    // Down by two degrees: the top right corner to the centre line.
    let dy = at(&a, 0.0, 0.0).y - at(&a, 0.0, 2.0).y;
    let mods = Mods { cmd: true, alt: true, shift: false, ctrl: false };
    drag(&mut a, &[corner, Point::new(corner.x, corner.y + 5.0), Point::new(corner.x, corner.y + dy)], mods);
    let faded = a.canvas.shapes[0].clone();
    assert!(faded.wave.is_some() && faded.env.is_some(), "a wave in an envelope");
    let q = faded.quad().unwrap();
    assert!(q[1].d.abs() < 1e-3 && q[2].d.abs() < 1e-3, "the right side pinched to the centre: {q:?}");
    assert!(!a.canvas.rendered.is_empty());
    let _ = a.update(Message::Undo);
    assert_eq!(a.canvas.shapes[0], s);
    let _ = a.update(Message::Redo);
    assert_eq!(a.canvas.shapes[0], faded);
    let _ = a.update(Message::Ctx(CtxMsg::Reset(0)));
    assert_eq!(a.canvas.shapes[0].anchors, s.anchors, "reset shape");
}

#[test]
fn the_menu_has_the_tools_the_new_tracks_and_a_shapes_sections() {
    let mut a = canvas_app(vec![line((0.0, 0.0), (4.0, 0.0))]);
    // On empty space: the general menu.
    let _ = a.update(Message::Ctx(CtxMsg::Open(Point::new(300.0, 200.0))));
    assert_eq!(a.ctx.menu.as_ref().map(|m| m.kind.clone()), Some(MenuKind::Arrange { shape: None, under: Under::Empty }));
    assert!(a.context_layer().is_some());
    let _ = a.update(escape());
    assert!(a.ctx.menu.is_none(), "escape closes it");
    // On the shape: it is selected, the menu has its sections.
    let p = at(&a, 2.0, 0.0);
    canvas(&mut a, CanvasInput::Context { at: p, window: Point::new(400.0, 300.0) });
    assert_eq!(a.ctx.menu.as_ref().map(|m| m.kind.clone()), Some(MenuKind::Arrange { shape: Some(0), under: Under::Object }));
    assert_eq!(a.view.shape_sel, vec![0]);
    // A key other than escape does nothing while it is open.
    let _ = a.update(letter("b", key::Code::KeyB, false));
    assert!(a.ctx.menu.is_some());
    // A tool from its row: switched, the menu closed.
    let _ = a.update(Message::Ctx(CtxMsg::Do(Box::new(Message::SetCanvasTool(CanvasTool::Line)))));
    assert_eq!(a.view.canvas_tool, CanvasTool::Line);
    assert!(a.ctx.menu.is_none());
    // A new track from it, as the "+" does.
    let n = a.studio.instruments().len();
    let _ = a.update(Message::Ctx(CtxMsg::Open(Point::new(10.0, 10.0))));
    let _ = a.update(Message::Ctx(CtxMsg::Do(Box::new(Message::AddInstrument))));
    assert_eq!(a.studio.instruments().len(), n + 1);
    assert!(a.ctx.menu.is_none());
}

#[test]
fn pick_mode_connects_the_shape_to_the_next_fader_in_one_undo_step() {
    let mut a = canvas_app(vec![line((0.0, 0.0), (4.0, 0.0))]);
    let ch = Channel::Inst(0);
    let id = a.studio.channel_track(ch).unwrap();
    let volume = |a: &Tangents| a.studio.engine.session().track(id).map(|t| t.mixer.volume_db);
    let _ = a.update(Message::Ctx(CtxMsg::AddTarget(0)));
    assert_eq!(a.ctx.picking, Some(0));
    assert!(a.pick_hint().is_some());
    // No shortcut acts meanwhile.
    let tool = a.view.canvas_tool;
    let _ = a.update(letter("b", key::Code::KeyB, false));
    assert_eq!(a.view.canvas_tool, tool);
    // The volume fader pressed and dragged: connected, not moved.
    let before = volume(&a);
    let fader = |a: &mut Tangents, i| {
        let m = crate::app::bind::strip_volume(a, ch, i);
        let _ = a.update(m);
    };
    fader(&mut a, KnobInput::Begin);
    fader(&mut a, KnobInput::Drag { dy: -40.0, fine: false });
    fader(&mut a, KnobInput::End);
    assert_eq!(volume(&a), before, "the fader did not move");
    assert!(a.ctx.picking.is_none(), "pick mode ended");
    let rows = a.projects.meta.matrix.rows.clone();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].source, Source::Shape { index: 0 });
    assert_eq!(rows[0].targets[0].target, Target { track: id.0, what: What::Volume });
    assert_eq!((rows[0].targets[0].min, rows[0].targets[0].max), (0.0, 1.0), "the full range");
    assert!(a.matrix_open(), "the matrix window opened");
    assert_eq!(a.mx.flash, Some(rows[0].id), "on the new row");
    // The fader works again.
    fader(&mut a, KnobInput::Begin);
    fader(&mut a, KnobInput::Drag { dy: -40.0, fine: false });
    fader(&mut a, KnobInput::End);
    assert_ne!(volume(&a), before);
    let _ = a.update(Message::Undo);
    assert_eq!(a.projects.meta.matrix.rows.len(), 1, "the fader's move undone first");
    let _ = a.update(Message::Undo);
    assert!(a.projects.meta.matrix.rows.is_empty(), "then the row: one undo step");
    let _ = a.update(Message::Redo);
    assert_eq!(a.projects.meta.matrix.rows, rows);
    // A line of the shape's modulation list: the window on that row.
    a.mx.flash = None;
    let _ = a.update(Message::Ctx(CtxMsg::ShowRow(rows[0].id)));
    assert_eq!(a.mx.flash, Some(rows[0].id));
}

#[test]
fn an_xy_pad_asks_for_its_axis_and_escape_or_a_right_click_cancel() {
    let mut a = canvas_app(vec![line((0.0, 0.0), (4.0, 0.0))]);
    let _ = a.update(Message::Ctx(CtxMsg::AddTarget(0)));
    let _ = a.update(escape());
    assert!(a.ctx.picking.is_none(), "escape cancels");
    let _ = a.update(Message::Ctx(CtxMsg::AddTarget(0)));
    let _ = a.update(Message::Ctx(CtxMsg::Open(Point::new(5.0, 5.0))));
    assert!(a.ctx.picking.is_none() && a.ctx.menu.is_none(), "a right click cancels (and opens nothing)");
    // The variance pad of the default drum track: two axes to choose from in the hint.
    let _ = a.update(Message::Ctx(CtxMsg::AddTarget(0)));
    let t = a.studio.base_drums.0;
    for i in [XyInput::Begin(None), XyInput::End] {
        let m = crate::app::variance::variance_pad_msg(&a, t, i);
        let _ = a.update(m);
    }
    assert_eq!(a.ctx.axes.len(), 2, "{:?}", a.ctx.axes);
    assert!(a.ctx.axes[0].0.contains("predictability") && a.ctx.axes[1].0.contains("intensity"), "{:?}", a.ctx.axes);
    assert!(a.pick_hint().is_some());
    let both: Vec<Target> = a.ctx.axes.iter().map(|x| x.1.clone()).collect();
    let _ = a.update(Message::Ctx(CtxMsg::Connect(0, both.clone())));
    let row = &a.projects.meta.matrix.rows[0];
    assert_eq!(row.targets.iter().map(|l| l.target.clone()).collect::<Vec<_>>(), both);
    assert!(a.ctx.picking.is_none() && a.ctx.axes.is_empty());
}

#[test]
fn every_pickable_control_names_one_of_the_matrixs_own_targets() {
    let a = canvas_app(vec![]);
    let offers = a.matrix_offers();
    let ch = Channel::Inst(0);
    let msgs = [
        crate::app::bind::inst_knob(&a, "cutoff", KnobInput::Begin),
        crate::app::bind::strip_volume(&a, ch, KnobInput::Begin),
        crate::app::bind::strip_pan(&a, ch, KnobInput::Begin),
        crate::app::bind::popover_pan(&a, ch, KnobInput::Begin),
        crate::app::bind::sends_pad(&a, ch, XyInput::Begin(None)),
        crate::app::bind::knob_press(a.inst_axes(Channel::Drums, &["bd_decay"])),
        crate::app::variance::variance_pad_msg(&a, a.studio.base_drums.0, XyInput::Begin(None)),
    ];
    let drums: Vec<String> = offers.iter().filter(|o| o.target.track == a.studio.drums.0).map(|o| format!("{:?}", o.target.what)).collect();
    for m in &msgs {
        let targets = a.control_targets(m).unwrap_or_else(|| panic!("{m:?}"));
        for t in targets {
            assert!(offers.iter().any(|o| o.target == t), "{m:?}: {t:?} is not a matrix target; drums: {drums:?}");
        }
    }
    assert!(a.control_targets(&Message::Mix(MixMsg::Volume(ch, KnobInput::Begin))).is_none(), "the domain message alone is no control's");
}

#[test]
fn a_random_wave_gets_a_new_variation_and_can_be_made_plain() {
    let mut a = canvas_app(vec![]);
    let r = Shape::of_wave(0, Wave::in_box(WaveKind::Random, Pt::new(0.0, 0.0), Pt::new(4.0, 4.0), 8.0, 5));
    a.edit_shapes("setup", vec![r.clone()]);
    let _ = a.update(Message::Ctx(CtxMsg::Variation(0)));
    let v = a.canvas.shapes[0].clone();
    assert_ne!(v.anchors, r.anchors);
    assert_ne!(v.wave.map(|w| w.seed), Some(5));
    let _ = a.update(Message::Ctx(CtxMsg::Plain(0)));
    assert!(a.canvas.shapes[0].wave.is_none() && a.canvas.shapes[0].anchors == v.anchors, "plain: the same points");
}

#[test]
fn wave_shapes_are_matrix_sources_with_their_jumps_and_tangent() {
    use crate::model::matrix::{shape_signal, tangent};
    let a = canvas_app(vec![]);
    let sig = shape_signal(&sine(&a), 8.0, 8);
    assert!((sig[1] - 1.0).abs() < 0.02 && (sig[3]).abs() < 0.02, "a quarter cycle in the top, three quarters the bottom: {sig:?}");
    let saw = Shape::of_wave(0, Wave::in_box(WaveKind::Saw, Pt::new(0.0, 0.0), Pt::new(8.0, 4.0), 2.0, 1));
    let sig = shape_signal(&saw, 8.0, 800);
    let tan = tangent(&sig, 8.0);
    assert!(tan.iter().all(|v| (0.0..=1.0).contains(v)));
    // Rising between the jumps; the jump (beat 4) itself counts as a jump, not the slope scale.
    assert!(tan[200] > 0.6 && tan[600] > 0.6, "{} {}", tan[200], tan[600]);
}

#[test]
fn new_tracks_are_offered_on_empty_space_only_and_unlink_on_what_is_linked() {
    let mut a = canvas_app(vec![line((0.0, 0.0), (4.0, 0.0))]);
    let Ok(mut look) = crate::look::Look::new({
        a.canvas.shapes[0].link = 7;
        a
    }) else {
        return;
    };
    let mut menu = |under: Under, shape: Option<usize>| {
        look.app.open_context(Point::new(300.0, 200.0), shape, under);
        look.settle(&[]);
        let t = look.texts();
        [t.iter().any(|x| x == "new track"), t.iter().any(|x| x == "unlink")]
    };
    assert_eq!(menu(Under::Empty, None), [true, false]);
    assert_eq!(menu(Under::Object, None), [false, false]);
    assert_eq!(menu(Under::Object, Some(0)), [false, true], "a linked shape");
    assert_eq!(menu(Under::Part(1, 2, 0), None), [false, true], "a linked part");
}

#[test]
fn a_right_click_knows_a_hit_a_note_and_empty_space() {
    let mut a = app();
    let _ = a.update(Message::SetEditor(Editor::Canvas));
    let _ = a.update(Message::AddRollTrack);
    let (d, r) = (a.studio.drums, a.studio.synth);
    let old = a.studio.drum_hits_of(d);
    a.studio.action("setup", |s, k| s.delete_drum_hits(k, d, &old).and_then(|()| s.add_drum_hits(k, d, &[(0, 480, 240, 100, 0)]))).unwrap();
    a.studio.action("note", |s, k| s.add_note(k, &crate::model::notes::NoteKey { pitch: 55, start: 480, length: 240 })).unwrap();
    a.sync();
    let x = a.view.vp.x_of(480) + 4.0;
    let rows = a.drum_rows(d);
    let y = crate::model::drums::row_top_in(&rows, 0, a.drum_row_h_of(d)).unwrap() + 3.0;
    assert_eq!((a.under(Some(d.0), Point::new(x, y)), a.under(Some(d.0), Point::new(x + 200.0, y))), (Under::Object, Under::Empty));
    let (scroll_y, row_h) = a.roll_view_of(r);
    let v = crate::model::notes::RollView { vp: a.view.vp, scroll_y, row_h, top: 0.0 };
    let y = v.y_of(55) + row_h / 2.0;
    assert_eq!((a.under(Some(r.0), Point::new(x, y)), a.under(Some(r.0), Point::new(x + 200.0, y))), (Under::Object, Under::Empty));
}
