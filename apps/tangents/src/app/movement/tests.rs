use super::*;
use crate::ui::knob::KnobInput;
use crate::ui::xy::XyInput;
use crate::app::roll::tests_support::app;
use crate::model::matrix::PerfKind;
use crate::model::mix::Channel;
use crate::model::transform::Mods;

type App = Tangents;

fn spot() -> Spot {
    Spot { at: Point::new(300.0, 400.0), bounds: Rectangle::new(Point::new(280.0, 380.0), Size::new(30.0, 120.0)) }
}

fn volume(a: &App) -> Target {
    Target { track: a.studio.channel_track(Channel::Inst(0)).unwrap().0, what: What::Volume }
}

/// The first instrument's volume fader on its mixer strip (a bound control).
fn fader(a: &mut App, i: KnobInput) {
    let m = crate::app::bind::strip_volume(a, Channel::Inst(0), i);
    let _ = a.update(m);
}

fn mv(a: &mut App, m: MoveMsg) {
    let _ = a.update(Message::Move(m));
}

/// The free clock at `samples`.
fn at(a: &mut App, samples: i64) {
    a.rec.fake_clock = Some((samples, 0));
    let _ = a.tick(std::time::Instant::now());
}

#[test]
fn a_right_click_opens_the_controls_menu_and_does_not_move_it() {
    let mut a = app();
    let before = a.studio.volume(Channel::Inst(0));
    fader(&mut a, KnobInput::Context(spot()));
    let menu = a.movement.menu.clone().expect("the menu");
    assert_eq!(menu.targets, vec![volume(&a)]);
    assert_eq!(a.studio.volume(Channel::Inst(0)), before);
    assert!(!a.studio.engine.can_undo() || a.studio.engine.undo_history().last().is_none_or(|l| !l.contains("volume")));
    // An xy pad: both axes.
    let m = crate::app::bind::sends_pad(&a, Channel::Inst(0), XyInput::Context(spot()));
    let _ = a.update(m);
    assert_eq!(a.movement.menu.as_ref().unwrap().targets.len(), 2);
}

#[test]
fn a_drawn_shape_makes_its_row_with_its_first_stroke_and_nothing_if_nothing_is_drawn() {
    let mut a = app();
    let t = volume(&a);
    fader(&mut a, KnobInput::Context(spot()));
    mv(&mut a, MoveMsg::Draw);
    mv(&mut a, MoveMsg::Close);
    assert!(a.projects.meta.matrix.rows.is_empty(), "closed with nothing drawn: nothing");
    fader(&mut a, KnobInput::Context(spot()));
    mv(&mut a, MoveMsg::Draw);
    mv(&mut a, MoveMsg::Tool(CanvasTool::Line));
    let size = Size::new(200.0, 100.0);
    let m = Mods::default();
    mv(&mut a, MoveMsg::Curve(0, CurveInput::Press { at: Point::new(0.0, 90.0), size, double: false, mods: m }));
    mv(&mut a, MoveMsg::Curve(0, CurveInput::Drag { at: Point::new(200.0, 10.0), size, mods: m }));
    mv(&mut a, MoveMsg::Curve(0, CurveInput::Release { at: Point::new(200.0, 10.0), size }));
    let rows = &a.projects.meta.matrix.rows;
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].targets[0].target, t);
    let Source::Curve { id } = rows[0].source else { panic!() };
    assert_eq!(a.projects.meta.matrix.curve(id).unwrap().strokes.len(), 1);
    // One undo step takes the row and its stroke.
    let _ = a.update(Message::Undo);
    assert!(a.projects.meta.matrix.rows.is_empty());
}

#[test]
fn a_take_becomes_a_curve_replacing_the_rows_on_it_and_the_fader_goes_back() {
    let mut a = app();
    let t = volume(&a);
    // A row already on the volume.
    a.edit_matrix("old", |m| {
        let c = m.add_curve();
        m.add_row(Source::Curve { id: c }, vec![t.clone()]);
    });
    let old = a.projects.meta.matrix.rows[0].id;
    let before = a.studio.volume(Channel::Inst(0));
    let steps = a.studio.engine.undo_history().len();
    fader(&mut a, KnobInput::Context(spot()));
    mv(&mut a, MoveMsg::Record);
    at(&mut a, 0);
    mv(&mut a, MoveMsg::Start);
    assert!(a.movement.taking());
    assert_eq!(a.matrix.hand.len(), 1, "the hand has the volume");
    let len = a.studio.loop_range().1;
    // Waiting for the first movement: nothing yet.
    at(&mut a, len / 10);
    // Down, then up.
    fader(&mut a, KnobInput::Begin);
    for k in 1..=8 {
        at(&mut a, len / 10 + k * len / 20);
        fader(&mut a, KnobInput::Drag { dy: if k <= 4 { 12.0 } else { -20.0 }, fine: false });
    }
    fader(&mut a, KnobInput::End);
    at(&mut a, len * 6 / 10);
    mv(&mut a, MoveMsg::Stop);
    assert!(!a.movement.taking());
    assert!(a.matrix.hand.is_empty());
    assert_eq!(a.studio.volume(Channel::Inst(0)), before, "the fader back where it was");
    let m = &a.projects.meta.matrix;
    assert_eq!(m.rows.len(), 2);
    assert!(!m.rows.iter().find(|r| r.id == old).unwrap().enabled, "replaced: kept, bypassed");
    let new = m.rows.iter().find(|r| r.id != old).unwrap();
    let Source::Curve { id } = new.source else { panic!() };
    let pts = &m.curve(id).unwrap().strokes[0].anchors;
    assert!(pts.len() >= 3, "{pts:?}");
    assert!(pts.iter().all(|p| (0.0..=1.0).contains(&p.at.t)));
    // One undo step for the take (after the old row's).
    assert_eq!(a.studio.engine.undo_history().len(), steps + 1);
    let Some(Panel { stage: Stage::Edit(e), .. }) = &a.movement.panel else { panic!("the editor") };
    assert!(e.axes[0].is_some());
    // "add" brings the old row back; discard & try again removes the take.
    mv(&mut a, MoveMsg::Add(0, true));
    assert!(a.projects.meta.matrix.rows.iter().all(|r| r.enabled));
    mv(&mut a, MoveMsg::Retry);
    assert_eq!(a.projects.meta.matrix.rows.len(), 1);
    assert!(matches!(a.movement.panel, Some(Panel { stage: Stage::Rec(_), .. })));
}

#[test]
fn escape_calls_a_take_off_and_leaves_nothing() {
    let mut a = app();
    let before = a.studio.volume(Channel::Inst(0));
    fader(&mut a, KnobInput::Context(spot()));
    mv(&mut a, MoveMsg::Record);
    at(&mut a, 0);
    mv(&mut a, MoveMsg::Start);
    fader(&mut a, KnobInput::Begin);
    at(&mut a, 1000);
    fader(&mut a, KnobInput::Drag { dy: 30.0, fine: false });
    fader(&mut a, KnobInput::End);
    let _ = a.update(Message::Escape);
    assert!(!a.movement.taking());
    assert!(a.projects.meta.matrix.rows.is_empty());
    assert_eq!(a.studio.volume(Channel::Inst(0)), before);
    // Not even a redo step.
    assert!(!a.studio.engine.can_redo());
}

#[test]
fn a_pads_take_records_both_axes() {
    let mut a = app();
    let id = {
        let mut id = 0;
        a.edit_matrix("pad", |m| id = m.add_perf(PerfKind::Pad));
        id
    };
    let surface = |a: &mut App, i: SurfaceInput| {
        let _ = a.update(Message::Perf(super::super::perf::PerfMsg::Surface(id, i)));
    };
    surface(&mut a, SurfaceInput::Context(spot()));
    assert_eq!(a.movement.menu.as_ref().unwrap().targets.len(), 2);
    mv(&mut a, MoveMsg::Record);
    at(&mut a, 0);
    mv(&mut a, MoveMsg::Start);
    let len = a.studio.loop_range().1;
    for k in 1..=6 {
        at(&mut a, k * len / 10);
        surface(&mut a, SurfaceInput::Set([k as f32 / 6.0, 1.0 - k as f32 / 6.0]));
    }
    surface(&mut a, SurfaceInput::End);
    mv(&mut a, MoveMsg::Stop);
    let m = &a.projects.meta.matrix;
    assert_eq!(m.rows.len(), 2, "one row per axis");
    assert!(m.rows.iter().all(|r| matches!(r.targets[0].target.what, What::Perf { .. })));
    // A curve on a performance control drives its slot.
    assert_eq!(a.matrix_built().slots.len(), 2);
    // Discarding one axis keeps the other.
    mv(&mut a, MoveMsg::Discard(1));
    assert_eq!(a.projects.meta.matrix.rows.len(), 1);
}

#[test]
fn a_controller_row_on_a_driven_performance_control_reads_the_driven_slot() {
    let mut a = app();
    let t = volume(&a);
    a.edit_matrix("perf", |m| {
        let id = m.add_perf(PerfKind::Slider);
        m.add_row(Source::Control { control: Control::Panel { id, axis: 0 } }, vec![t.clone()]);
        let c = m.add_curve();
        m.add_row(Source::Curve { id: c }, vec![Target { track: 0, what: What::Perf { id, axis: 0 } }]);
    });
    let b = a.matrix_built();
    assert_eq!(b.drivers.len(), 1);
    assert_eq!(b.conns.iter().filter(|c| c.driven == Some(0)).count(), 1, "{:?}", b.conns.len());
}

#[test]
fn panels_stay_in_the_window_and_go_below_near_the_top() {
    let area = Size::new(1280.0, 800.0);
    let size = Size::new(330.0, 300.0);
    let (x, y) = place(Rectangle::new(Point::new(1250.0, 500.0), Size::new(20.0, 100.0)), size, area);
    assert!(x + size.width <= area.width && y + size.height <= 500.0);
    let (_, y) = place(Rectangle::new(Point::new(100.0, 90.0), Size::new(20.0, 100.0)), size, area);
    assert!(y >= 190.0, "below the control");
}

#[test]
fn values_read_in_their_units() {
    let a = app();
    let t = volume(&a);
    assert!(a.target_text(&t, 1.0).ends_with("db"));
    let pan = Target { what: What::Pan, ..t };
    assert_eq!(a.target_text(&pan, 0.5), crate::model::mix::pan_text(0.0));
}

#[test]
fn a_recorded_fader_follows_its_take_while_playing() {
    let mut a = app();
    let before = a.studio.volume(Channel::Inst(0));
    fader(&mut a, KnobInput::Context(spot()));
    mv(&mut a, MoveMsg::Record);
    at(&mut a, 0);
    mv(&mut a, MoveMsg::Start);
    let len = a.studio.loop_range().1;
    at(&mut a, len / 10);
    fader(&mut a, KnobInput::Begin);
    for k in 1..=4 {
        at(&mut a, len / 10 + k * len / 20);
        fader(&mut a, KnobInput::Drag { dy: 15.0, fine: false });
    }
    fader(&mut a, KnobInput::End);
    at(&mut a, len * 6 / 10);
    mv(&mut a, MoveMsg::Stop);
    let press = crate::app::bind::knob_press(a.volume_axes(Channel::Inst(0)));
    // Stopped: the fader shows where it is set.
    assert_eq!(a.moved_by(&press, 0), None);
    let ticks = a.studio.total_ticks();
    let shown = |a: &mut App, frac: f64| {
        let t = (ticks as f64 * frac) as i64;
        a.shot_play = Some(t);
        let s = a.studio.samples_at(t);
        at(a, s);
        a.moved_by(&press, 0).expect("moved while playing")
    };
    let early = shown(&mut a, 0.05);
    let low = shown(&mut a, 0.55);
    assert!((early - before).abs() < 1.0, "before the movement: as it was ({early} vs {before})");
    assert!(low < early - 3.0, "pulled down: the fader follows ({low} vs {early})");
    assert_eq!(a.moved_or(&press, 0, before), low);
}
