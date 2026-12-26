use super::*;
use crate::app::matrix::Kind;
use crate::app::roll::tests_support::app;
use crate::model::matrix::What;
use crate::model::shapes::{Anchor, Pt, Shape};
use iced::keyboard::{self, Key, Location, Modifiers, key};

type App = Tangents;

fn key_event(k: Key, code: key::Code, text: Option<&str>) -> Message {
    Message::Key(keyboard::Event::KeyPressed {
        key: k.clone(),
        modified_key: k,
        physical_key: key::Physical::Code(code),
        location: Location::Standard,
        modifiers: Modifiers::empty(),
        text: text.map(Into::into),
        repeat: false,
    })
}

fn press(c: &str, code: key::Code) -> Message {
    key_event(Key::Character(c.into()), code, Some(c))
}

fn named(n: key::Named, code: key::Code) -> Message {
    key_event(Key::Named(n), code, None)
}

/// The app with both windows "open" (ids only: no window is made in tests).
fn two_windows() -> (App, window::Id, window::Id) {
    let mut a = app();
    let (main, mx) = (window::Id::unique(), window::Id::unique());
    a.mx.main = Some(main);
    a.mx.window = Some(mx);
    (a, main, mx)
}

fn line(p: (f64, f64), q: (f64, f64)) -> Shape {
    Shape {
        nudge_ms: None, block: None, mod_curve: false, group: Vec::new(),
        tangents: Vec::new(),
        wave: None,
        env: None,
        velocity: None,
        tidy: None,
        ink: None,
        inst: 0,
        anchors: vec![Anchor::corner(Pt::new(p.0, p.1)), Anchor::corner(Pt::new(q.0, q.1))],
        ..Default::default()
    }
}

fn vol(t: u64) -> Target {
    Target { track: t, what: What::Volume }
}

#[test]
fn keys_act_only_in_the_window_that_has_them() {
    let (mut a, main, mx) = two_windows();
    let tool = a.view.canvas_tool;
    // l in the matrix window picks its line tool; the main window's canvas is left alone.
    let _ = a.update(Message::In(mx, Box::new(press("l", key::Code::KeyL))));
    assert_eq!(a.mx.tool, CanvasTool::Line);
    assert_eq!(a.view.canvas_tool, tool, "not the main window's");
    // a (the add menu) and 1 (a drum row's mute) do nothing here.
    let _ = a.update(Message::In(mx, Box::new(press("a", key::Code::KeyA))));
    assert_eq!(a.view.popup, None);
    let before = a.studio.row_mutes_of(a.studio.base_drums);
    let _ = a.update(Message::In(mx, Box::new(press("1", key::Code::Digit1))));
    assert_eq!(a.studio.row_mutes_of(a.studio.base_drums), before, "no drum row muted from the matrix window");
    // The same keys in the main window act there.
    let _ = a.update(Message::In(main, Box::new(press("a", key::Code::KeyA))));
    assert_eq!(a.view.popup, Some(crate::state::Popup::Add));
    let _ = a.update(Message::In(main, Box::new(press("b", key::Code::KeyB))));
    assert_eq!(a.view.canvas_tool, CanvasTool::Brush);
    assert_eq!(a.mx.tool, CanvasTool::Line, "and not the matrix window's");
    // Files dropped on the matrix window are not taken.
    let _ = a.update(Message::In(mx, Box::new(Message::Audio(crate::app::audio::AudioMsg::Hover(true)))));
    assert!(!a.drop_hover);
    let _ = a.update(Message::In(main, Box::new(Message::Audio(crate::app::audio::AudioMsg::Hover(true)))));
    assert!(a.drop_hover, "on the main window they are");
    // Escape here closes the picker, not the main window's popover.
    let _ = a.update(Message::Matrix(MatrixMsg::Pick(PickMsg::Open)));
    let _ = a.update(Message::In(mx, Box::new(named(key::Named::Escape, key::Code::Escape))));
    assert!(a.mx.picker.is_none());
    assert_eq!(a.view.popup, Some(crate::state::Popup::Add));
    // The titles go by window.
    assert_eq!(a.title(mx), "tangents · matrix");
    assert_eq!(a.title(main), "tangents");
}

#[test]
fn closing_the_matrix_window_keeps_the_app_and_its_place() {
    use crate::app::projects::Projects;
    use crate::model::project::Store;
    let root = crate::tempdir::TempDir::new("tangents-matrix-window");
    let (studio, projects, _) = Projects::boot(Some(Store::new(root.to_path_buf())));
    let mut a = Tangents::with(studio, projects);
    a.dialogs = false;
    let (main, mx) = (window::Id::unique(), window::Id::unique());
    a.mx.main = Some(main);
    a.mx.window = Some(mx);
    a.refresh_previews();
    // Moves and resizes of the main window are not the matrix window's.
    let _ = a.update(Message::In(main, Box::new(Message::Moved(Point::new(5.0, 5.0)))));
    assert_eq!(a.mx.place, None);
    let _ = a.update(Message::In(mx, Box::new(Message::Moved(Point::new(300.0, 120.0)))));
    let _ = a.update(Message::In(mx, Box::new(Message::Resized(Size::new(1100.0, 500.0)))));
    // Its close button: the window goes, the app stays, the place is kept.
    let _ = a.update(Message::In(mx, Box::new(Message::CloseRequested)));
    assert!(!a.matrix_open());
    assert!(a.mx.previews.is_empty());
    assert_eq!(a.mx.main, Some(main));
    let place = Store::new(root.to_path_buf()).prefs().matrix_window.expect("kept in the prefs");
    assert_eq!(place, WindowPlace { at: Some((300.0, 120.0)), w: 1100.0, h: 500.0 });
    // Next time it opens there.
    let s = matrix_window(Some(place));
    assert_eq!(s.size, Size::new(1100.0, 500.0));
    assert!(matches!(s.position, window::Position::Specific(p) if p == Point::new(300.0, 120.0)));
    assert!(!s.exit_on_close_request);
    // The first time: centred, its default size; never smaller than its least.
    assert!(matches!(matrix_window(None).position, window::Position::Centered));
    assert_eq!(matrix_window(None).size, DEFAULT_SIZE);
    assert_eq!(matrix_window(Some(WindowPlace { at: None, w: 10.0, h: 10.0 })).size, MIN_SIZE);
    // Reopened at a place on a screen that is gone (opened off every screen): the place is
    // forgotten and the window opens again where a new one goes, its size kept.
    let off = window::Id::unique();
    a.mx.window = Some(off);
    let _ = a.update(Message::Matrix(MatrixMsg::Placed(off, true)));
    assert_eq!(a.mx.window, Some(off), "on a screen: stays");
    let _ = a.update(Message::Matrix(MatrixMsg::Placed(off, false)));
    assert!(a.mx.window.is_some_and(|w| w != off), "opened again");
    assert_eq!(a.mx.place, Some(WindowPlace { at: None, w: 1100.0, h: 500.0 }));
    let _ = a.update(Message::Matrix(MatrixMsg::Placed(a.mx.window.unwrap(), false)));
    assert!(a.mx.window.is_some(), "with no place left, no second try");
    a.mx.window = None;
    // A key from the window that closed is not the matrix window's any more.
    let _ = a.update(Message::In(mx, Box::new(press("l", key::Code::KeyL))));
    assert_ne!(a.mx.tool, CanvasTool::Line);
    // The main window keeps its own settings (as `iced::application` opened it).
    let m = crate::app::main_window();
    assert_eq!(m.size, Size::new(1280.0, 800.0));
    assert!(matches!(m.position, window::Position::Default));
    assert!(!m.exit_on_close_request, "its close goes through `CloseRequested`, which quits");
}

#[test]
fn the_picker_filters_and_groups() {
    let mut a = app();
    let synth = a.studio.synth.0;
    let _ = a.studio.action("fx", |s, k| s.add_effect(k, crate::model::mix::Channel::Inst(0), "tg-brick"));
    a.edit_shapes("draw-shape", vec![line((0.0, 1.0), (4.0, 3.0)), line((4.0, 2.0), (8.0, 1.0))]);
    a.edit_matrix("curve", |m| {
        m.add_curve();
    });
    a.sync();
    let offers = a.matrix_offers();
    // By kind, by track, by words.
    let fx = filter_offers(&offers, "", Some(Kind::Effect), None);
    assert!(!fx.is_empty() && fx.iter().all(|o| o.kind == Kind::Effect));
    let mine = filter_offers(&offers, "", None, Some(synth));
    assert!(!mine.is_empty() && mine.iter().all(|o| o.target.track == synth));
    assert!(mine.len() < offers.len());
    let vols = filter_offers(&offers, "mixer VOLUME", None, None);
    let channels = tracks_of(&offers).into_iter().filter(|(_, name)| name != "chords" && name != "physics" && name != "shapes").count();
    assert_eq!(vols.len(), channels, "one volume a track");
    // The chord and part selectors: their own kind and branch.
    let sel = filter_offers(&offers, "", Some(Kind::Chords), None);
    let settings = crate::model::chord_params::ChordParam::ALL.map(|p| format!("chords · chord field · {}", p.label()));
    let want: Vec<String> = ["chords · chord field · chord", "chords · parts · part"].map(String::from).into_iter().chain(settings).collect();
    assert_eq!(sel.iter().map(|o| o.label()).collect::<Vec<_>>(), want, "and the chord field's settings");
    assert!(filter_offers(&offers, "nothing like this", None, None).is_empty());
    // The tree: each track once, its things in order, every offer in it.
    let all: Vec<&Offer> = offers.iter().collect();
    let t = tree(&all);
    // (The app's own targets share id 0, a branch each: chords, shapes.)
    let mut branches: Vec<(u64, &str)> = offers.iter().map(|o| (o.target.track, o.track.as_str())).collect();
    branches.dedup();
    assert_eq!(t.len(), branches.len());
    assert_eq!(t.iter().map(|b| b.things.iter().map(|(_, p)| p.len()).sum::<usize>()).sum::<usize>(), offers.len());
    assert_eq!(t[0].things[0].0, "mixer");
    // Sources: "new" first, then the curves, then the shapes by instrument.
    let items = a.source_items();
    assert_eq!(items[0].pick, SourcePick::NewCurve);
    assert_eq!(items[1].group, "curves");
    assert_eq!(items.iter().filter(|i| matches!(i.pick, SourcePick::Is(Source::Shape { .. }))).count(), 2);
    assert!(items[2].track == Some(synth) && items[2].label == "shape 1", "{:?}", items[2]);
    // The search narrows them ("new" always stays); the track filter keeps the curves.
    let found = filter_sources(&items, "shape 2", None);
    assert_eq!(found.len(), 2, "{found:?}");
    let other = filter_sources(&items, "", Some(u64::MAX));
    let controllers = items.iter().filter(|i| i.group.starts_with("controllers")).count();
    assert!(controllers >= 5, "learn ×2, new pad and slider, motion");
    assert_eq!(other.len(), 2 + controllers, "new, the curve and the controllers (of no track): {other:?}");
}

#[test]
fn connect_makes_a_row_for_each_source_in_one_step() {
    let (mut a, _, _) = two_windows();
    let synth = a.studio.synth.0;
    let drums = a.studio.base_drums.0;
    a.edit_shapes("draw-shape", vec![line((0.0, 1.0), (4.0, 3.0))]);
    let pk = |a: &mut App, p: PickMsg| {
        let _ = a.update(Message::Matrix(MatrixMsg::Pick(p)));
    };
    pk(&mut a, PickMsg::Open);
    pk(&mut a, PickMsg::Connect);
    assert!(a.mx.picker.is_some() && a.projects.meta.matrix.rows.is_empty(), "nothing picked: nothing made");
    pk(&mut a, PickMsg::Source(SourcePick::NewCurve));
    pk(&mut a, PickMsg::Source(SourcePick::Is(Source::Shape { index: 0 })));
    pk(&mut a, PickMsg::Target(vol(synth)));
    pk(&mut a, PickMsg::Target(vol(drums)));
    pk(&mut a, PickMsg::Target(vol(drums)));
    assert_eq!(a.mx.picker.as_ref().unwrap().targets, [vol(synth)], "a second press takes it back");
    pk(&mut a, PickMsg::Target(vol(drums)));
    pk(&mut a, PickMsg::Connect);
    assert!(a.mx.picker.is_none());
    let m = &a.projects.meta.matrix;
    assert_eq!(m.rows.len(), 2);
    assert_eq!(m.curves.len(), 1, "a new curve");
    assert!(m.rows.iter().all(|r| r.targets.len() == 2));
    assert_eq!(a.mx.curve_open, Some(m.rows[0].id), "its rectangle opens to draw in");
    let _ = a.update(Message::Undo);
    assert!(a.projects.meta.matrix.is_empty(), "one undo step");
    let _ = a.update(Message::Redo);
    // "+ target": more targets for one row, none twice, never past eight.
    let row = a.projects.meta.matrix.rows[1].id;
    let _ = a.update(Message::Matrix(MatrixMsg::AddTargets(row)));
    let offers: Vec<Target> = a.matrix_offers().into_iter().map(|o| o.target).filter(|t| *t != vol(synth) && *t != vol(drums)).collect();
    for t in offers.iter().take(12) {
        pk(&mut a, PickMsg::Target(t.clone()));
    }
    assert_eq!(a.mx.picker.as_ref().unwrap().targets.len(), MAX_TARGETS - 2, "room for six more");
    pk(&mut a, PickMsg::Connect);
    let r = a.projects.meta.matrix.rows.iter().find(|r| r.id == row).unwrap();
    assert_eq!(r.targets.len(), MAX_TARGETS);
}

#[test]
fn rows_show_what_they_do_and_what_is_missing() {
    let (mut a, _, _) = two_windows();
    let synth = a.studio.synth.0;
    let mut c = 0;
    a.edit_matrix("curve", |m| {
        c = m.add_curve();
        m.curve_mut(c).unwrap().strokes = vec![line((0.0, 0.8), (1.0, 0.8))];
    });
    let mut ids = (0, 0);
    a.edit_matrix("rows", |m| {
        ids.0 = m.add_row(Source::Curve { id: c }, vec![vol(synth), vol(9999)]).unwrap();
        ids.1 = m.add_row(Source::Shape { index: 5 }, vec![vol(synth)]).unwrap();
    });
    a.edit_matrix("range", |m| {
        let l = &mut m.row_mut(ids.0).unwrap().targets[0];
        (l.min, l.max) = (0.5, 1.0);
    });
    let rows = a.matrix_rows(0.25);
    let (r0, r1) = (&rows[0], &rows[1]);
    assert_eq!(r0.curve, Some(c));
    assert_eq!(r0.source_missing, None);
    assert!((r0.out.unwrap() - 0.8).abs() < 1e-3, "{:?}", r0.out);
    assert!((r0.targets[0].value.unwrap() - 0.9).abs() < 1e-3, "0.8 into 0.5 … 1");
    assert_eq!(r0.targets[1].missing, Some("track gone"));
    assert_eq!(r0.targets[1].value, None);
    assert_eq!(r1.source_missing, Some("source missing"));
    assert_eq!(r1.out, None);
    // Both rows drive the synth's volume: the tooltip says how they add up, and that it follows
    // the matrix only.
    assert!(r0.targets[0].shared && r1.targets[0].shared && !r0.targets[1].shared);
    let tip = target_tip(&r0.targets[0]);
    assert!(tip.contains(matrix::SUM_RULE) && tip.contains("follows the matrix only"), "{tip}");
    assert!(target_tip(&r0.targets[1]).contains("track gone"));
    // Faster: read further along; bypassed: no values.
    a.edit_matrix("pad", |m| m.row_mut(ids.0).unwrap().standard_mut().speed = -2);
    assert!((a.matrix_rows(0.25)[0].read - 0.5).abs() < 1e-6, "×2");
    assert_eq!(a.matrix_rows(0.25)[0].speed, "×2");
    // The main window marks what the matrix drives (the row with its source gone drives nothing).
    assert_eq!(a.matrix_driven(synth), ["volume"]);
    drop(a.view());
    let _ = a.update(Message::Matrix(MatrixMsg::Enable(ids.0)));
    assert!(a.matrix_rows(0.25)[0].targets.iter().all(|t| t.value.is_none()));
    assert!(a.matrix_driven(synth).is_empty(), "bypassed: its own setting again");
    let _ = a.update(Message::Matrix(MatrixMsg::Remove(ids.1)));
    assert_eq!(a.projects.meta.matrix.rows.len(), 1);
    // The window's view builds, rows and picker alike (headless: no renderer needed).
    drop(a.matrix_view());
    let _ = a.update(Message::Matrix(MatrixMsg::ToggleCurve(ids.0)));
    drop(a.matrix_view());
    let _ = a.update(Message::Matrix(MatrixMsg::Pick(PickMsg::Open)));
    drop(a.matrix_view());
}

#[test]
fn drags_sound_at_once_and_are_one_undo_step() {
    let (mut a, _, _) = two_windows();
    let synth = a.studio.synth.0;
    let mut row = 0;
    a.edit_matrix("row", |m| {
        let c = m.add_curve();
        m.curve_mut(c).unwrap().strokes = vec![line((0.0, 0.0), (1.0, 1.0))];
        row = m.add_row(Source::Curve { id: c }, vec![vol(synth)]).unwrap();
    });
    let send = |a: &mut App, m: MatrixMsg| {
        let _ = a.update(Message::Matrix(m));
    };
    // The pad: to the far left and the top, in steps.
    send(&mut a, MatrixMsg::Pad(row, XyInput::Begin(Some((0.5, 0.0)))));
    send(&mut a, MatrixMsg::Pad(row, XyInput::Drag { dx: -0.5, dy: -0.5, fine: false }));
    let table = a.matrix.table.clone();
    send(&mut a, MatrixMsg::Pad(row, XyInput::Drag { dx: 0.0, dy: -0.5, fine: false }));
    assert!(!std::sync::Arc::ptr_eq(table.as_ref().unwrap(), a.matrix.table.as_ref().unwrap()), "heard while held");
    send(&mut a, MatrixMsg::Pad(row, XyInput::End));
    let st = a.projects.meta.matrix.rows[0].standard();
    assert_eq!((st.speed, st.depth), (-7, -1.0));
    // The gain, a range end.
    use crate::ui::knob::KnobInput;
    let gain = |a: &App| a.projects.meta.matrix.rows[0].standard().gain;
    send(&mut a, MatrixMsg::Gain(row, KnobInput::Begin));
    send(&mut a, MatrixMsg::Gain(row, KnobInput::Drag { dy: 42.0, fine: false }));
    assert_eq!(gain(&a), 0.0, "caught in the middle");
    send(&mut a, MatrixMsg::Gain(row, KnobInput::Drag { dy: 300.0, fine: false }));
    send(&mut a, MatrixMsg::Gain(row, KnobInput::End));
    assert_eq!(gain(&a), -matrix::GAIN_MAX);
    send(&mut a, MatrixMsg::Gain(row, KnobInput::Reset));
    assert_eq!(gain(&a), 1.0, "a double-click: as it was at first");
    let _ = a.update(Message::Undo);
    send(&mut a, MatrixMsg::Range(row, 0, RangeInput::Set(End::Max, 0.4)));
    send(&mut a, MatrixMsg::Range(row, 0, RangeInput::Set(End::Max, 0.3)));
    send(&mut a, MatrixMsg::Range(row, 0, RangeInput::Done));
    assert_eq!(a.projects.meta.matrix.rows[0].targets[0].max, 0.3);
    assert_eq!(a.projects.meta.matrix.rows[0].standard().gain, -matrix::GAIN_MAX);
    let _ = a.update(Message::Undo);
    assert_eq!(a.projects.meta.matrix.rows[0].targets[0].max, 1.0, "the range: one step");
    let _ = a.update(Message::Undo);
    assert_eq!(a.projects.meta.matrix.rows[0].standard().gain, 1.0, "the gain: one step");
    let _ = a.update(Message::Undo);
    assert_eq!(a.projects.meta.matrix.rows[0].standard(), Standard::default(), "the pad: one step");
    // Double-click: back to the default.
    let _ = a.update(Message::Redo);
    send(&mut a, MatrixMsg::Pad(row, XyInput::Reset));
    let st = a.projects.meta.matrix.rows[0].standard();
    assert_eq!((st.speed, st.depth), (0, 1.0));
    send(&mut a, MatrixMsg::Range(row, 0, RangeInput::Set(End::Min, 0.9)));
    send(&mut a, MatrixMsg::Range(row, 0, RangeInput::Reset));
    let l = &a.projects.meta.matrix.rows[0].targets[0];
    assert_eq!((l.min, l.max), (0.0, 1.0));
}

#[test]
fn a_curve_is_drawn_moved_and_cleared_in_its_rectangle() {
    let (mut a, _, mx) = two_windows();
    let synth = a.studio.synth.0;
    let mut ids = (0, 0);
    a.edit_matrix("row", |m| {
        ids.0 = m.add_curve();
        ids.1 = m.add_row(Source::Curve { id: ids.0 }, vec![vol(synth)]).unwrap();
    });
    let (cid, row) = ids;
    let size = Size::new(400.0, 100.0);
    let send = |a: &mut App, m: MatrixMsg| {
        let _ = a.update(Message::Matrix(m));
    };
    send(&mut a, MatrixMsg::ToggleCurve(row));
    assert_eq!(a.open_curve(), Some(cid));
    let strokes = |a: &App| a.projects.meta.matrix.curve(cid).unwrap().strokes.clone();
    // A line, low on the left to high on the right.
    send(&mut a, MatrixMsg::CurveTool(CanvasTool::Line));
    send(&mut a, MatrixMsg::Curve(cid, CurveInput::Press { at: Point::new(0.0, 100.0), size, double: false, mods: Mods::default() }));
    send(&mut a, MatrixMsg::Curve(cid, CurveInput::Drag { at: Point::new(400.0, 0.0), size, mods: Mods::default() }));
    assert!(a.curve_draft().is_some(), "drawn while dragged");
    send(&mut a, MatrixMsg::Curve(cid, CurveInput::Release { at: Point::new(400.0, 0.0), size }));
    assert_eq!(strokes(&a), [line((0.0, 0.0), (1.0, 1.0))]);
    let sig = a.source_signal(&Source::Curve { id: cid }).unwrap();
    assert!((sig[sig.len() / 2] - 0.5).abs() < 0.01, "the row reads it");
    assert!(a.mx.previews.contains_key(&row), "the miniature follows");
    // The brush: a wobbly stroke becomes a few smooth anchors.
    send(&mut a, MatrixMsg::CurveTool(CanvasTool::Brush));
    send(&mut a, MatrixMsg::Curve(cid, CurveInput::Press { at: Point::new(10.0, 50.0), size, double: false, mods: Mods::default() }));
    for k in 1..40 {
        let x = 10.0 + k as f32 * 5.0;
        send(&mut a, MatrixMsg::Curve(cid, CurveInput::Drag { at: Point::new(x, 50.0 + (x / 20.0).sin() * 20.0), size, mods: Mods::default() }));
    }
    send(&mut a, MatrixMsg::Curve(cid, CurveInput::Release { at: Point::new(205.0, 50.0), size }));
    assert_eq!(strokes(&a).len(), 2);
    assert!(strokes(&a)[1].anchors.len() < 20, "simplified");
    // Placing a curve: anchors, return ends it.
    send(&mut a, MatrixMsg::CurveTool(CanvasTool::Curve));
    for x in [250.0, 300.0, 350.0] {
        send(&mut a, MatrixMsg::Curve(cid, CurveInput::Press { at: Point::new(x, 20.0), size, double: false, mods: Mods::default() }));
        send(&mut a, MatrixMsg::Curve(cid, CurveInput::Release { at: Point::new(x, 20.0), size }));
    }
    let _ = a.update(Message::In(mx, Box::new(named(key::Named::Enter, key::Code::Enter))));
    assert_eq!(strokes(&a).len(), 3);
    assert_eq!(strokes(&a)[2].anchors.len(), 3);
    // Select the line by its middle and move it down: one undo step.
    send(&mut a, MatrixMsg::CurveTool(CanvasTool::Select));
    send(&mut a, MatrixMsg::Curve(cid, CurveInput::Press { at: Point::new(100.0, 75.0), size, double: false, mods: Mods::default() }));
    assert_eq!(a.mx.curve.selected, Some(0));
    send(&mut a, MatrixMsg::Curve(cid, CurveInput::Drag { at: Point::new(100.0, 80.0), size, mods: Mods::default() }));
    send(&mut a, MatrixMsg::Curve(cid, CurveInput::Drag { at: Point::new(100.0, 85.0), size, mods: Mods::default() }));
    send(&mut a, MatrixMsg::Curve(cid, CurveInput::Release { at: Point::new(100.0, 85.0), size }));
    let moved = strokes(&a)[0].anchors[0].at;
    assert!((moved.d + 0.1).abs() < 1e-6 && moved.t.abs() < 1e-9, "{moved:?}");
    let _ = a.update(Message::Undo);
    assert_eq!(strokes(&a)[0], line((0.0, 0.0), (1.0, 1.0)), "one step");
    // Delete in the matrix window removes the selected stroke; clear empties the curve.
    a.mx.curve.selected = Some(0);
    let _ = a.update(Message::In(mx, Box::new(named(key::Named::Backspace, key::Code::Backspace))));
    assert_eq!(strokes(&a).len(), 2);
    send(&mut a, MatrixMsg::ClearCurve(cid));
    assert!(strokes(&a).is_empty());
    // Folded back to the miniature.
    send(&mut a, MatrixMsg::ToggleCurve(row));
    assert_eq!(a.open_curve(), None);
}

#[test]
fn a_curve_wave_has_the_canvas_handles_distort_and_shape_menu() {
    use crate::model::wave::WaveKind;
    let (mut a, _, _) = two_windows();
    let synth = a.studio.synth.0;
    let mut ids = (0, 0);
    a.edit_matrix("row", |m| {
        ids.0 = m.add_curve();
        ids.1 = m.add_row(Source::Curve { id: ids.0 }, vec![vol(synth)]).unwrap();
    });
    let (cid, row) = ids;
    let size = Size::new(400.0, 100.0);
    let send = |a: &mut App, m: MatrixMsg| {
        let _ = a.update(Message::Matrix(m));
    };
    let none = Mods::default();
    let press = |a: &mut App, x: f32, y: f32, mods: Mods| {
        send(a, MatrixMsg::Curve(cid, CurveInput::Press { at: Point::new(x, y), size, double: false, mods }))
    };
    let drag = |a: &mut App, x: f32, y: f32, mods: Mods| send(a, MatrixMsg::Curve(cid, CurveInput::Drag { at: Point::new(x, y), size, mods }));
    let release = |a: &mut App, x: f32, y: f32| send(a, MatrixMsg::Curve(cid, CurveInput::Release { at: Point::new(x, y), size }));
    let stroke = |a: &App| a.projects.meta.matrix.curve(cid).unwrap().strokes[0].clone();
    send(&mut a, MatrixMsg::ToggleCurve(row));
    a.view.wave_kind = WaveKind::Sine;
    // A sine across the whole curve, one cycle, in the middle 60 %.
    send(&mut a, MatrixMsg::CurveTool(CanvasTool::Wave));
    press(&mut a, 0.0, 80.0, none);
    drag(&mut a, 400.0, 20.0, none);
    release(&mut a, 400.0, 20.0);
    let w = stroke(&a).wave.expect("a wave");
    assert!((w.period() - 1.0).abs() < 1e-6);
    assert!(a.stroke_ops().is_empty(), "nothing selected: no shape menu");
    // Select it (a right click selects too), then drag its frequency handle (the end of the
    // first cycle, on the middle line) to a quarter: four cycles (shift: not stepped).
    send(&mut a, MatrixMsg::CurveTool(CanvasTool::Brush));
    send(&mut a, MatrixMsg::Curve(cid, CurveInput::Context { at: Point::new(1.0, 50.0), size }));
    assert_eq!((a.mx.curve.selected, a.mx.tool), (Some(0), CanvasTool::Select));
    assert_eq!(a.stroke_ops(), [("make plain", StrokeOp::Plain)]);
    let shift = Mods { shift: true, ..none };
    press(&mut a, 400.0, 50.0, none);
    assert!(matches!(a.mx.curve.drag, Some(CurveDrag::Grip { width: false, .. })), "{:?}", a.mx.curve.drag);
    drag(&mut a, 250.0, 50.0, shift);
    drag(&mut a, 100.0, 50.0, shift);
    release(&mut a, 100.0, 50.0);
    assert!((stroke(&a).wave.unwrap().period() - 0.25).abs() < 1e-3, "{:?}", stroke(&a).wave);
    let _ = a.update(Message::Undo);
    assert!((stroke(&a).wave.unwrap().period() - 1.0).abs() < 1e-6, "one undo step");
    let _ = a.update(Message::Redo);
    // Alt and the wheel over the wave: its frequency a step at a time (an undo step a notch).
    let before = stroke(&a).wave.unwrap().period();
    send(
        &mut a,
        MatrixMsg::Curve(cid, CurveInput::Wheel { at: Point::new(1.0, 50.0), size, dy: -16.0, lines: true, mods: Mods { alt: true, ..none } }),
    );
    assert!(stroke(&a).wave.unwrap().period() < before, "up: faster");
    send(&mut a, MatrixMsg::Curve(cid, CurveInput::Wheel { at: Point::new(1.0, 50.0), size, dy: -16.0, lines: true, mods: none }));
    let stepped = stroke(&a).wave.unwrap().period();
    let _ = a.update(Message::Undo);
    assert!((stroke(&a).wave.unwrap().period() - before).abs() < 1e-9, "without alt nothing; one notch one step ({stepped})");
    // Cmd alt on the box's top right corner, dragged down: a taper (a fading sine).
    let r = curve_rect(&a.projects.meta.matrix.curve(cid).unwrap().strokes, Some(0), size).unwrap().grown(crate::model::transform::BOX_PAD);
    let (cx, cy) = (r.x1 as f32, r.y0 as f32);
    let taper = Mods { cmd: true, alt: true, ..none };
    press(&mut a, cx, cy, taper);
    assert!(matches!(a.mx.curve.drag, Some(CurveDrag::Box { .. })), "{:?}", a.mx.curve.drag);
    drag(&mut a, cx, cy + 15.0, taper);
    drag(&mut a, cx, cy + 25.0, taper);
    release(&mut a, cx, cy + 25.0);
    let q = stroke(&a).quad().expect("distorted");
    assert!(q[2].d < 0.8 - 0.1 && q[1].d > 0.2 + 0.1, "the right side closes in, both ends: {q:?}");
    assert!((q[3].d - 0.8).abs() < 1e-6 && (q[0].d - 0.2).abs() < 1e-6, "the left side stays: {q:?}");
    assert_eq!(a.stroke_ops(), [("reset shape", StrokeOp::Reset), ("make plain", StrokeOp::Plain)]);
    send(&mut a, MatrixMsg::Stroke(StrokeOp::Reset));
    assert!(stroke(&a).env.is_none() && stroke(&a).wave.is_some(), "reset: the wave as drawn");
    // Made plain: anchors only; then the right edge pulled to the middle halves it.
    send(&mut a, MatrixMsg::Stroke(StrokeOp::Plain));
    let plain = stroke(&a);
    assert!(!plain.is_made() && plain.anchors.len() > 4);
    let r = curve_rect(std::slice::from_ref(&plain), Some(0), size).unwrap().grown(crate::model::transform::BOX_PAD);
    let mid = ((r.y0 + r.y1) / 2.0) as f32;
    press(&mut a, r.x1 as f32, mid, none);
    drag(&mut a, 300.0, mid, none);
    drag(&mut a, 200.0, mid, none);
    release(&mut a, 200.0, mid);
    let (t0, t1, ..) = stroke(&a).bounds().unwrap();
    assert!(t0.abs() < 0.03 && (0.45..0.55).contains(&t1), "{t0} {t1}");
    // A random wave's next variation, from the shape menu.
    a.view.wave_kind = WaveKind::Random;
    send(&mut a, MatrixMsg::CurveTool(CanvasTool::Wave));
    press(&mut a, 0.0, 90.0, none);
    drag(&mut a, 400.0, 10.0, none);
    release(&mut a, 400.0, 10.0);
    a.mx.curve.selected = Some(1);
    let strokes = |a: &App| a.projects.meta.matrix.curve(cid).unwrap().strokes.clone();
    let seed = strokes(&a)[1].wave.unwrap().seed;
    assert_eq!(a.stroke_ops()[0], ("new variation", StrokeOp::Variation));
    send(&mut a, MatrixMsg::Stroke(StrokeOp::Variation));
    assert_ne!(strokes(&a)[1].wave.unwrap().seed, seed);
    assert_ne!(strokes(&a)[1].drawing(), {
        let _ = a.update(Message::Undo);
        strokes(&a)[1].drawing()
    });
}

#[test]
fn a_rows_parts_are_picked_in_the_window_one_undo_step_each() {
    use crate::model::sections::Section;
    let mut a = crate::app::roll::tests_support::app();
    let part = |id: u64, name: &str| Section { id, name: name.into(), beats: 4.0, steps: Vec::new() };
    a.projects.set_sections(vec![part(1, "A"), part(2, "B")]);
    let t = Target { track: a.studio.synth.0, what: What::Volume };
    a.edit_matrix("row", |m| {
        let c = m.add_curve();
        m.add_row(Source::Curve { id: c }, vec![t]);
    });
    let id = a.projects.meta.matrix.rows[0].id;
    let text = |a: &Tangents| serde_json::to_string(&a.projects.meta.matrix).unwrap();
    assert!(!text(&a).contains("parts"), "tied to none: written as before");
    let undo = a.studio.engine.undo_history().len();
    for (p, want) in [(Some(2), vec![2]), (Some(1), vec![1, 2]), (Some(2), vec![1]), (None, vec![])] {
        let _ = a.matrix_msg(MatrixMsg::Parts(id, p));
        assert_eq!(a.matrix_rows(0.0)[0].parts, want);
    }
    assert_eq!(a.studio.engine.undo_history().len(), undo + 4);
    let _ = a.update(Message::Undo);
    assert_eq!(a.projects.meta.matrix.rows[0].parts, [1]);
    let back: crate::model::matrix::Matrix = serde_json::from_str(&text(&a)).unwrap();
    assert_eq!(back, a.projects.meta.matrix);
}
