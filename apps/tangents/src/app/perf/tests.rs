use super::*;
use crate::app::matrix_window::{MatrixMsg, PickMsg, SourcePick};
use crate::app::roll::tests_support::app;
use crate::controls::{Learn, MidiWhat, PadInput, Side, StickMode};
use crate::model::matrix::{Target, What};
use soundcraft_time::Range;

type App = Tangents;

fn pick(a: &mut App, p: PickMsg) {
    let _ = a.update(Message::Matrix(MatrixMsg::Pick(p)));
}

fn perf(a: &mut App, m: PerfMsg) {
    let _ = a.update(Message::Perf(m));
}

/// A note on every beat of the synth, the drums muted.
pub(crate) fn tone(a: &mut App) {
    let bar = a.studio.ticks_per_bar();
    let key = a.studio.gesture("notes");
    for b in 0..a.studio.bars() {
        for k in 0..4 {
            a.studio.add_note(&key, &crate::model::notes::NoteKey { pitch: 57, start: b * bar + k * 960, length: 900 }).unwrap();
        }
    }
    a.studio.end_gesture();
    let drums = a.studio.base_drums;
    let r = a.studio.action("quiet", |s, k| s.set_mute(k, drums, true));
    a.report(r);
    a.sync();
}

/// The arrangement's left channel's level, rendered as playback renders it (the live table).
pub(crate) fn level(a: &App) -> f32 {
    let (s, e) = a.studio.loop_range();
    let mut r = soundcraft_mix::RangeRender::new(a.studio.engine.session(), None, Range::new(s, e), 1024);
    r.set_modulation(a.studio.engine.modulation.clone());
    let mut out = Vec::new();
    while let Some((c, n)) = r.next_block(a.studio.engine.session()) {
        out.extend_from_slice(&c[0][..n]);
    }
    (out.iter().map(|v| v * v).sum::<f32>() / out.len().max(1) as f32).sqrt()
}

/// A new xy pad from the picker, on the synth's volume.
pub(crate) fn pad_on_volume(a: &mut App) -> u64 {
    let synth = a.studio.synth.0;
    pick(a, PickMsg::Open);
    pick(a, PickMsg::Source(SourcePick::NewPad));
    pick(a, PickMsg::Target(Target { track: synth, what: What::Volume }));
    pick(a, PickMsg::Connect);
    a.projects.meta.matrix.perf[0].id
}

#[test]
fn the_panel_stays_in_the_window_and_in_its_limits() {
    let area = Size::new(1200.0, 800.0);
    assert_eq!(inside((18.0, 100.0), (330.0, 250.0), area), ((18.0, 100.0), (330.0, 250.0)));
    // The window shrinks: the panel comes back in, as big as it can.
    assert_eq!(inside((1000.0, 700.0), (330.0, 250.0), Size::new(900.0, 600.0)), ((570.0, 350.0), (330.0, 250.0)));
    assert_eq!(inside((50.0, 50.0), (330.0, 250.0), Size::new(250.0, 160.0)), ((0.0, 0.0), (250.0, 160.0)));
    // Sizes within their limits; off the top-left is pulled back.
    assert_eq!(inside((-40.0, -5.0), (5000.0, 10.0), area).1, (MAX.width, MIN.height));
    assert_eq!(inside((-40.0, -5.0), (300.0, 200.0), area).0, (0.0, 0.0));
    // Not laid out yet: as kept.
    assert_eq!(inside((-40.0, 9.0), (300.0, 200.0), Size::ZERO), ((-40.0, 9.0), (300.0, 200.0)));
}

#[test]
fn a_pad_made_in_the_picker_opens_the_panel_and_plays_its_targets() {
    let mut a = app();
    tone(&mut a);
    assert_eq!(a.perf_button(), None, "no control: no button");
    let id = pad_on_volume(&mut a);
    let row = &a.projects.meta.matrix.rows[0];
    assert_eq!(row.source, Source::Control { control: Control::Panel { id, axis: 0 } });
    assert!(a.perf_shown(), "opened by itself");
    assert_eq!(a.perf_button(), Some(true));
    assert_eq!(a.source_label(&row.source), "pad 1 · across");
    assert!(a.matrix.table.as_ref().is_some_and(|t| t.is_live()), "a live table");
    // Across at the left: the volume at its bottom; at the right: up.
    perf(&mut a, PerfMsg::Surface(id, SurfaceInput::Set([0.0, 0.3])));
    perf(&mut a, PerfMsg::Surface(id, SurfaceInput::End));
    assert_eq!(a.projects.meta.perf.value(id), [0.0, 0.3], "kept in the project");
    let quiet = level(&a);
    perf(&mut a, PerfMsg::Surface(id, SurfaceInput::Set([1.0, 0.3])));
    let loud = level(&a);
    assert!(quiet < loud * 0.01 && loud > 1e-3, "{quiet} vs {loud}");
    // Up drives nothing yet; its targets show once connected.
    assert!(a.perf_targets(id, 1).is_empty());
    assert_eq!(a.perf_targets(id, 0).len(), 1);
    // The value is not an undo step; the control is.
    let _ = a.update(Message::Undo);
    assert!(a.projects.meta.matrix.perf.is_empty() && a.projects.meta.matrix.rows.is_empty(), "undo: the pad and its row");
    assert_eq!(a.projects.meta.perf.value(id), [1.0, 0.3], "its value stays");
    let _ = a.update(Message::Redo);
    assert_eq!(a.projects.meta.matrix.perf.len(), 1);
    // Double-click: the middle.
    perf(&mut a, PerfMsg::Surface(id, SurfaceInput::Reset));
    assert_eq!(a.projects.meta.perf.value(id), [0.5, 0.5]);
    // The toolbar's button closes and opens it; its close button closes it.
    perf(&mut a, PerfMsg::Toggle);
    assert!(!a.perf_shown());
    assert_eq!(a.perf_button(), Some(false));
    perf(&mut a, PerfMsg::Toggle);
    assert!(a.perf_shown());
    perf(&mut a, PerfMsg::Close);
    assert!(!a.perf_shown());
}

#[test]
fn controls_are_renamed_added_and_removed_as_undo_steps_and_moved_in_the_window() {
    let mut a = app();
    let id = pad_on_volume(&mut a);
    perf(&mut a, PerfMsg::Name(id, "f".into()));
    perf(&mut a, PerfMsg::Name(id, "filter".into()));
    perf(&mut a, PerfMsg::NameDone);
    assert_eq!(a.projects.meta.matrix.perf[0].name, "filter");
    assert_eq!(a.source_label(&a.projects.meta.matrix.rows[0].source), "filter · across");
    let _ = a.update(Message::Undo);
    assert_eq!(a.projects.meta.matrix.perf[0].name, "pad 1", "the rename: one step");
    perf(&mut a, PerfMsg::Add(PerfKind::Slider));
    assert_eq!(a.projects.meta.matrix.perf[1].name, "slider 1");
    // Removing one: its rows show it gone; undo brings it back.
    perf(&mut a, PerfMsg::Remove(id));
    let src = a.projects.meta.matrix.rows[0].source.clone();
    assert_eq!(a.source_status(&src), Some("control gone"));
    assert!(a.matrix.table.as_ref().is_none_or(|t| t.is_empty()), "it plays nothing");
    let _ = a.update(Message::Undo);
    assert_eq!(a.source_status(&src), None);
    assert_eq!(a.projects.meta.matrix.perf.len(), 2);
    // Moved by its header, resized by its corner, kept in the window.
    a.perf.area.set(Size::new(1000.0, 700.0));
    let ((x, y), (w, h)) = a.perf_place();
    assert_eq!((x, y), default_at(), "left, under the toolbar");
    perf(&mut a, PerfMsg::Hover(Point::new(40.0, 10.0)));
    perf(&mut a, PerfMsg::Grab(Grab::Move));
    perf(&mut a, PerfMsg::Drag(Point::new(440.0, 310.0)));
    perf(&mut a, PerfMsg::Release);
    assert_eq!(a.perf_place().0, (400.0, 300.0));
    perf(&mut a, PerfMsg::Grab(Grab::Move));
    perf(&mut a, PerfMsg::Drag(Point::new(5000.0, 5000.0)));
    perf(&mut a, PerfMsg::Release);
    assert_eq!(a.perf_place().0, (1000.0 - w, 700.0 - h), "not past the window");
    perf(&mut a, PerfMsg::Grab(Grab::Resize));
    perf(&mut a, PerfMsg::Drag(Point::new(0.0, 0.0)));
    perf(&mut a, PerfMsg::Release);
    assert_eq!(a.perf_place().1, (MIN.width, MIN.height), "not under its least");
    // After a release the pointer moves nothing.
    let before = a.perf_place();
    perf(&mut a, PerfMsg::Drag(Point::new(10.0, 10.0)));
    assert_eq!(a.perf_place(), before);
    // A smaller window: drawn inside it.
    a.perf.area.set(Size::new(500.0, 400.0));
    let ((x, y), (w, h)) = a.perf_place();
    assert!(x + w <= 500.0 && y + h <= 400.0);
}

#[test]
fn values_and_the_panel_are_kept_in_the_project() {
    use crate::app::projects::Projects;
    use crate::model::project::Store;
    let root = crate::tempdir::TempDir::new("tangents-perf");
    let (studio, projects, _) = Projects::boot(Some(Store::new(root.to_path_buf())));
    let mut a = Tangents::with(studio, projects);
    assert!(!a.ctl.controls.running(), "tests read no device");
    let id = pad_on_volume(&mut a);
    perf(&mut a, PerfMsg::Surface(id, SurfaceInput::Set([0.25, 0.75])));
    a.projects.save(&mut a.studio).unwrap();
    let (again, p2, _) = Projects::boot(Some(Store::new(root.to_path_buf())));
    assert_eq!(p2.meta.perf.value(id), [0.25, 0.75]);
    assert!(p2.meta.perf.open);
    let b = Tangents::with(again, p2);
    let row = b.projects.meta.matrix.rows[0].id;
    assert!((b.live_value(row).unwrap() - 0.25).abs() < 1e-6, "reopened, it is where it was");
    drop(b);
    drop(a);
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn learnt_controllers_become_rows_with_slew_rate_and_stick_modes() {
    let mut a = app();
    let synth = a.studio.synth.0;
    // Learn a MIDI controller: armed, the next CC moved is picked.
    pick(&mut a, PickMsg::Open);
    pick(&mut a, PickMsg::Source(SourcePick::Learn(Learn::Midi)));
    assert_eq!(a.ctl.controls.hub.learning(), Some(Learn::Midi));
    let cc = Control::Midi { port: Some("keys".into()), channel: Some(0), what: MidiWhat::Cc { n: 74 } };
    a.ctl.controls.hub.set(cc.clone(), 0.8);
    let _ = a.update(Message::Tick(std::time::Instant::now()));
    assert_eq!(a.ctl.controls.hub.learning(), None);
    let picked = SourcePick::Is(Source::Control { control: cc.clone() });
    assert_eq!(a.mx.picker.as_ref().unwrap().sources, std::slice::from_ref(&picked));
    assert!(a.source_items().iter().any(|i| i.pick == picked), "listed");
    assert!(a.source_items().iter().any(|i| i.pick == SourcePick::Motion), "device motion is listed");
    pick(&mut a, PickMsg::Source(SourcePick::Motion));
    assert_eq!(a.mx.picker.as_ref().unwrap().sources.len(), 1, "motion is not picked");
    pick(&mut a, PickMsg::Target(Target { track: synth, what: What::Pan }));
    pick(&mut a, PickMsg::Connect);
    let row = a.projects.meta.matrix.rows[0].id;
    assert!((a.live_value(row).unwrap() - 0.8).abs() < 1e-6, "its cell starts where the controller is");
    a.ctl.controls.hub.set(cc.clone(), 0.1);
    a.ctl.controls.step(0.004, None);
    assert!((a.live_value(row).unwrap() - 0.1).abs() < 1e-6);
    // The pad moves the depth only (a controller has no speed).
    let _ = a.update(Message::Matrix(MatrixMsg::Pad(row, crate::ui::xy::XyInput::Begin(Some((0.0, 1.0))))));
    let _ = a.update(Message::Matrix(MatrixMsg::Pad(row, crate::ui::xy::XyInput::End)));
    let st = a.projects.meta.matrix.rows[0].standard();
    assert_eq!((st.speed, st.depth), (0, -1.0));
    // Slew: a live edit, one undo step when let go; the thread is told.
    let _ = a.update(Message::Matrix(MatrixMsg::Slew(row, 0.5)));
    let _ = a.update(Message::Matrix(MatrixMsg::Done));
    assert!((a.projects.meta.matrix.rows[0].standard().slew - crate::model::matrix::slew_at(0.5)).abs() < 1e-6);
    a.ctl.controls.hub.set(cc.clone(), 0.9);
    a.ctl.controls.step(0.004, None);
    let v = a.live_value(row).unwrap();
    assert!(v > 0.1 && v < 0.2, "gliding: {v}");
    let _ = a.update(Message::Undo);
    assert_eq!(a.projects.meta.matrix.rows[0].standard().slew, 0.0);
    // Rate in place of the tangent: still, the middle.
    let _ = a.update(Message::Matrix(MatrixMsg::Tangent(row)));
    for _ in 0..200 {
        a.ctl.controls.step(0.004, None);
    }
    assert!((a.live_value(row).unwrap() - 0.5).abs() < 1e-3);
    // A gamepad stick: position or nudge.
    let stick = Control::Pad {
        pad: Some("gamepad".into()),
        input: PadInput::Stick { side: Side::Left, axis: crate::controls::Axis::X, mode: StickMode::Position },
    };
    a.edit_matrix("c", |m| {
        m.add_row(Source::Control { control: stick.clone() }, vec![Target { track: synth, what: What::Volume }]);
    });
    let srow = a.projects.meta.matrix.rows[1].id;
    let _ = a.update(Message::Matrix(MatrixMsg::StickMode(srow, StickMode::Nudge)));
    assert!(matches!(a.projects.meta.matrix.rows[1].source, Source::Control {
        control: Control::Pad { input: PadInput::Stick { mode: StickMode::Nudge, .. }, .. }
    }));
    a.ctl.controls.hub.set(stick, 1.0);
    for _ in 0..50 {
        a.ctl.controls.step(0.01, None);
    }
    assert!((a.live_value(srow).unwrap() - 1.0).abs() < 1e-3, "pushed half a second right from the middle: the top");
    // The rows as the window shows them: live, with their output.
    a.mx.window = Some(iced::window::Id::unique());
    let views = a.matrix_rows(0.0);
    assert!(views.iter().all(|v| v.control.is_some() && v.out.is_some()));
    let _ = a.update(Message::Tick(std::time::Instant::now()));
    assert!(a.ctl.history.get(&row).is_some_and(|h| !h.is_empty()), "the live trace moves on");
    // An offline render holds the controllers where they are.
    let frozen = a.matrix.table.as_ref().unwrap().frozen();
    assert!(!frozen.is_live());
}
