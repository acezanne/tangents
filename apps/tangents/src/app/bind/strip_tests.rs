//! The bound controls outside the inspector's rows (stage 3, see `bind`): the mixer strip's
//! volume and pan, the pan's popover, the inspector head's sends pad, the variance pad, a
//! submixer strip in its row. Each: the move menu on its target, pick mode, auto-automate at its
//! host (playing: the lane opens, a pick loops, keep makes the row, discard puts it back), the
//! driven readout with its own setting as a quiet mark, one undo step a gesture.

use super::{BoundEvent, BoundInput, knob_press, popover_pan, sends_pad, strip_pan, strip_volume};
use crate::app::autoauto::{AutoMsg, GRACE, MIXER, RowAt};
use crate::app::roll::tests_support::auto_app as app;
use crate::app::{Message, Tangents};
use crate::model::binding::Drive;
use crate::model::matrix::{Source, Target, What};
use crate::model::mix::Channel;
use crate::model::shapes::{Anchor, Pt, Shape};
use crate::ui::knob::{KnobInput, Spot};
use crate::ui::scope_lane::LaneInput;
use crate::ui::xy::XyInput;
use soundcraft_playback::Player;
use soundcraft_time::Range;
use std::time::{Duration, Instant};

const CH: Channel = Channel::Inst(0);

fn spot() -> Spot {
    Spot { at: iced::Point::new(300.0, 120.0), bounds: iced::Rectangle::new(iced::Point::new(290.0, 60.0), iced::Size::new(30.0, 120.0)) }
}

/// Time passes by `secs` (the lane's clock), then a tick.
fn later(a: &mut Tangents, secs: f64) {
    a.auto.skew += Duration::from_secs_f64(secs);
    let _ = a.update(Message::Tick(Instant::now()));
}

/// The song playing over its loop (a silent clock).
fn play(a: &mut Tangents) {
    let (player, _driver) = Player::driven(a.studio.engine.session_arc());
    crate::app::scoped::Scoped::set_main(&mut a.player, player);
    let (s, e) = a.studio.loop_range();
    a.player.play(s, None, Some(Range::new(s, e)));
}

fn send(a: &mut Tangents, m: Message) {
    let _ = a.update(m);
}

fn volume(a: &Tangents) -> Target {
    Target { track: a.studio.channel_track(CH).unwrap().0, what: What::Volume }
}

fn pan(a: &Tangents) -> Target {
    Target { track: a.studio.channel_track(CH).unwrap().0, what: What::Pan }
}

/// A knob-speaking control (`of` its message for an input) pulled down, held, pushed up, let
/// go; the grace runs out.
fn gesture(a: &mut Tangents, of: impl Fn(&Tangents, KnobInput) -> Message) {
    let m = of(a, KnobInput::Begin);
    send(a, m);
    let m = of(a, KnobInput::Drag { dy: 60.0, fine: false });
    send(a, m);
    for _ in 0..4 {
        later(a, 0.245);
    }
    let m = of(a, KnobInput::Drag { dy: -100.0, fine: false });
    send(a, m);
    later(a, 0.25);
    let m = of(a, KnobInput::End);
    send(a, m);
    later(a, GRACE.as_secs_f64() + 0.05);
}

fn pick_and(a: &mut Tangents, keep: bool) {
    send(a, Message::Auto(AutoMsg::Lane(LaneInput::Pick { a: 0.0, b: 2.0, bars: false })));
    later(a, 0.1);
    send(a, Message::Auto(if keep { AutoMsg::Keep } else { AutoMsg::Discard }));
}

fn flat(d: f64) -> Shape {
    Shape::new(0, vec![Anchor::corner(Pt::new(0.0, d)), Anchor::corner(Pt::new(1.0, d))])
}

#[test]
fn a_strip_faders_right_click_opens_its_move_menu_on_its_volume() {
    let mut a = app();
    let before = a.studio.volume(CH);
    let m = strip_volume(&a, CH, KnobInput::Context(spot()));
    send(&mut a, m);
    let menu = a.movement.menu.as_ref().expect("the move menu");
    assert_eq!(menu.targets, vec![volume(&a)]);
    assert_eq!(a.studio.volume(CH), before, "a right click moves nothing");
    // The pan bead and the popover's slider: the pan.
    for m in [strip_pan(&a, CH, KnobInput::Context(spot())), popover_pan(&a, CH, KnobInput::Context(spot()))] {
        a.movement.menu = None;
        send(&mut a, m);
        assert_eq!(a.movement.menu.as_ref().expect("its menu").targets, vec![pan(&a)]);
    }
    // The sends pad: both sends.
    let m = sends_pad(&a, CH, XyInput::Context(spot()));
    send(&mut a, m);
    let t = a.studio.channel_track(CH).unwrap().0;
    assert_eq!(
        a.movement.menu.as_ref().unwrap().targets,
        vec![Target { track: t, what: What::Send { n: 0 } }, Target { track: t, what: What::Send { n: 1 } }]
    );
}

#[test]
fn pick_mode_connects_a_shape_to_the_pan_popover_and_the_sends_pad() {
    let mut a = crate::app::xf_tests::canvas_app(vec![crate::app::xf_tests::line(&[(0.0, 0.0), (4.0, 2.0)])]);
    let before = a.studio.pan(CH);
    let _ = a.update(Message::Ctx(crate::app::context::CtxMsg::AddTarget(0)));
    for i in [KnobInput::Begin, KnobInput::Drag { dy: -30.0, fine: false }, KnobInput::End] {
        let m = popover_pan(&a, CH, i);
        send(&mut a, m);
    }
    assert_eq!(a.studio.pan(CH), before, "picked, not moved");
    let rows = &a.projects.meta.matrix.rows;
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].targets[0].target, pan(&a));
    // The sends pad: its two axes offered.
    let _ = a.update(Message::Ctx(crate::app::context::CtxMsg::AddTarget(0)));
    for i in [XyInput::Begin(None), XyInput::End] {
        let m = sends_pad(&a, CH, i);
        send(&mut a, m);
    }
    assert_eq!(a.ctx.axes.len(), 2, "{:?}", a.ctx.axes);
}

#[test]
fn a_strip_fader_moved_while_playing_opens_its_lane_under_the_strips_and_a_kept_loop_moves_it() {
    let mut a = app();
    play(&mut a);
    a.studio.reset_history();
    let before = a.studio.volume(CH);
    gesture(&mut a, |a, i| strip_volume(a, CH, i));
    let host = a.strip_host(CH);
    let l = a.auto.lane.as_ref().expect("the lane open");
    assert_eq!(l.row, host, "at the strip");
    assert!(l.row.key.starts_with(MIXER));
    assert!(l.cap.playing, "against the song");
    assert_eq!(l.targets, vec![volume(&a)]);
    assert!(a.auto_slot_h(&host) > 0.0, "the mixer's slot opens");
    assert_eq!(a.studio.engine.undo_history().len(), 1, "the drag one step");
    // A pick loops: the fader shows it (its own setting a quiet mark).
    send(&mut a, Message::Auto(AutoMsg::Lane(LaneInput::Pick { a: 0.0, b: 2.0, bars: false })));
    later(&mut a, 0.1);
    let b = a.binding(a.volume_axes(CH), "", None).unwrap();
    assert_eq!(b.axes[0].drive, Drive::Preview);
    assert!(a.driven_mark(&a.volume_axes(CH)).is_some(), "its own setting marked");
    // Kept: one row looping the pick on the volume, the hand's move taken back.
    send(&mut a, Message::Auto(AutoMsg::Keep));
    let rows = &a.projects.meta.matrix.rows;
    assert_eq!(rows.len(), 1, "{rows:?}");
    assert_eq!(rows[0].targets[0].target, volume(&a));
    assert!(rows[0].cycle.is_some());
    assert_eq!(a.studio.volume(CH), before, "its own setting as before");
    assert_eq!(a.studio.engine.undo_history().len(), 1, "one step: the take");
    assert!(!a.matrix_built().conns.is_empty(), "the row drives it");
    send(&mut a, Message::Undo);
    assert!(a.projects.meta.matrix.rows.is_empty());
}

#[test]
fn discarded_a_strip_faders_loop_puts_its_volume_back() {
    let mut a = app();
    play(&mut a);
    a.studio.reset_history();
    let before = a.studio.volume(CH);
    gesture(&mut a, |a, i| strip_volume(a, CH, i));
    assert_ne!(a.studio.volume(CH), before);
    pick_and(&mut a, false);
    assert_eq!(a.studio.volume(CH), before);
    assert!(a.studio.engine.undo_history().is_empty() && a.projects.meta.matrix.rows.is_empty());
}

#[test]
fn the_pan_bead_and_its_popover_open_the_lane_at_their_strip_one_step_a_drag() {
    let mut a = app();
    play(&mut a);
    a.studio.reset_history();
    gesture(&mut a, |a, i| strip_pan(a, CH, i));
    assert_eq!(a.auto.lane.as_ref().map(|l| l.row.clone()), Some(a.strip_host(CH)));
    assert_eq!(a.auto.lane.as_ref().unwrap().targets, vec![pan(&a)]);
    pick_and(&mut a, false);
    later(&mut a, 1.0);
    assert!(a.auto.lane.is_none());
    // The popover's slider: its own lane, the popover stays open, a drag one step.
    a.view.popup = Some(crate::state::Popup::Pan(CH));
    let steps = a.studio.engine.undo_history().len();
    gesture(&mut a, |a, i| popover_pan(a, CH, i));
    assert_eq!(a.view.popup, Some(crate::state::Popup::Pan(CH)), "still open");
    assert_eq!(a.auto.lane.as_ref().map(|l| l.row.clone()), Some(a.strip_host(CH)));
    assert_eq!(a.studio.engine.undo_history().len(), steps + 1);
    // Reset and the wheel: a step each.
    let m = popover_pan(&a, CH, KnobInput::Reset);
    send(&mut a, m);
    assert_eq!(a.studio.pan(CH), 0.0);
    let m = popover_pan(&a, CH, KnobInput::Step { dir: 5, fine: false });
    send(&mut a, m);
    assert!((a.studio.pan(CH) - 0.1).abs() < 1e-4, "{}", a.studio.pan(CH));
    assert_eq!(a.studio.engine.undo_history().len(), steps + 3);
}

#[test]
fn a_strip_faders_double_click_resets_its_wheel_steps_each_one_step() {
    let mut a = app();
    a.studio.reset_history();
    let m = strip_volume(&a, CH, KnobInput::Step { dir: -3, fine: false });
    send(&mut a, m);
    assert_eq!(a.studio.volume(CH), -3.0);
    let m = strip_volume(&a, CH, KnobInput::Step { dir: 1, fine: true });
    send(&mut a, m);
    assert!((a.studio.volume(CH) + 2.9).abs() < 1e-4, "shift: finer");
    let m = strip_volume(&a, CH, KnobInput::Reset);
    send(&mut a, m);
    assert_eq!(a.studio.volume(CH), 0.0);
    assert_eq!(a.studio.engine.undo_history().len(), 3);
}

/// Loose end of stage 2: while rows drive a fader, its own setting shows as a quiet mark (and
/// none at rest).
#[test]
fn a_driven_strip_fader_shows_the_rows_value_with_its_own_setting_as_a_quiet_mark() {
    let mut a = app();
    let axes = a.volume_axes(CH);
    assert_eq!(a.driven_mark(&axes), None, "at rest: no mark");
    let t = volume(&a);
    a.edit_matrix("curve", |m| {
        let c = m.add_curve();
        m.curve_mut(c).unwrap().strokes = vec![flat(0.2)];
        m.add_row(Source::Curve { id: c }, vec![t.clone()]).unwrap();
    });
    play(&mut a);
    later(&mut a, 0.05);
    let b = a.binding(axes.clone(), "", None).unwrap();
    let x = &b.axes[0];
    assert_eq!(x.drive, Drive::Rows, "{x:?}");
    let own = x.spec.norm(f64::from(a.studio.volume(CH)));
    assert_eq!(a.driven_mark(&axes), Some(own), "its own setting, quietly");
    assert!(x.driven.is_some_and(|v| (x.spec.norm(v) - own).abs() > 0.05), "the rows' value shown: {:?}", x.driven);
    // The strip shows the rows' value.
    let shown = a.moved_or(&knob_press(axes), 0, a.studio.volume(CH));
    assert!((shown - a.studio.volume(CH)).abs() > 0.5, "{shown}");
}

#[test]
fn the_sends_pad_moved_while_playing_opens_its_lane_under_the_head_and_keeps_a_row_each() {
    let mut a = app();
    play(&mut a);
    a.studio.reset_history();
    let pad = |a: &mut Tangents, i: XyInput| {
        let m = sends_pad(a, CH, i);
        send(a, m);
    };
    pad(&mut a, XyInput::Begin(Some((0.2, 0.2))));
    pad(&mut a, XyInput::Drag { dx: 0.3, dy: -0.3, fine: false });
    later(&mut a, 0.5);
    pad(&mut a, XyInput::Drag { dx: 0.2, dy: -0.2, fine: false });
    later(&mut a, 0.5);
    pad(&mut a, XyInput::End);
    later(&mut a, GRACE.as_secs_f64() + 0.05);
    let l = a.auto.lane.as_ref().expect("the lane open");
    assert_eq!(l.row, a.sends_host(CH));
    assert_eq!(l.targets.len(), 2);
    assert_eq!(a.studio.engine.undo_history().len(), 1, "the drag one step");
    pick_and(&mut a, true);
    assert_eq!(a.projects.meta.matrix.rows.len(), 2, "a row each");
    assert_eq!(a.studio.engine.undo_history().len(), 1, "one step: the take");
}

#[test]
fn the_variance_pad_moved_while_playing_opens_its_lane_under_it() {
    let mut a = app();
    let t = a.studio.base_drums;
    let _ = a.update(Message::Variance(crate::app::variance::VarianceMsg::On(t.0)));
    play(&mut a);
    a.studio.reset_history();
    let pad = |a: &mut Tangents, i: XyInput| {
        let m = crate::app::variance::variance_pad_msg(a, t.0, i);
        send(a, m);
    };
    pad(&mut a, XyInput::Begin(Some((0.2, 0.2))));
    pad(&mut a, XyInput::Drag { dx: 0.3, dy: -0.3, fine: false });
    later(&mut a, 0.5);
    pad(&mut a, XyInput::End);
    later(&mut a, GRACE.as_secs_f64() + 0.05);
    let l = a.auto.lane.as_ref().expect("the lane open");
    assert_eq!(l.row, a.variance_host(t));
    assert_eq!(l.targets, vec![Target { track: t.0, what: What::Variance { which: 1 } }, Target { track: t.0, what: What::Variance { which: 0 } }]);
    let m = crate::app::variance::variance_pad_msg(&a, t.0, XyInput::Context(spot()));
    send(&mut a, m);
    assert_eq!(a.movement.menu.as_ref().expect("its menu").targets.len(), 2);
}

/// A submixer strip (in the channels' row of a multitrack group) is hosted by its row: its
/// messages carry no host of their own, the row's wins.
#[test]
fn a_strip_control_in_a_row_opens_its_lane_under_the_row() {
    let mut a = app();
    play(&mut a);
    let row = RowAt { key: "t1:audio.channels".into(), hot: false, ch: CH };
    let of = |a: &Tangents, i: KnobInput| {
        let e = BoundEvent {
            axes: a.volume_axes(CH),
            input: BoundInput::Knob(i),
            host: None,
            apply: Some(Box::new(Message::Mix(crate::app::mixer::MixMsg::Volume(CH, i)))),
        };
        Message::InRow(row.clone(), Box::new(Message::Bound(Box::new(e))))
    };
    gesture(&mut a, of);
    assert_eq!(a.auto.lane.as_ref().map(|l| l.row.clone()), Some(row));
}
