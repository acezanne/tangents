//! With a fake gamepad (`controls::pads::FakePads`, served by hand): no real controller here.

use super::*;
use crate::app::mixer::MixMsg;
use crate::controls::pads::{FakePads, PadEvent, PadInfo};
use crate::controls::{Axis, PadMotion, Side, StickMode};
use crate::model::matrix::{Row, Slot, Source};
use soundcraft_dsp::plugins::chop::CHOP_INFO;

const PAD: &str = "DualSense Wireless Controller";
const BASS: Channel = Channel::Inst(0);

fn dualsense() -> PadInfo {
    PadInfo {
        name: PAD.into(),
        sticks: vec![(Side::Left, Axis::X), (Side::Left, Axis::Y), (Side::Right, Axis::X), (Side::Right, Axis::Y)],
        triggers: vec![Side::Left, Side::Right],
        buttons: PadButton::ALL.to_vec(),
        extra: [PadMotion::TiltX, PadMotion::TiltY, PadMotion::Twist].map(|what| PadInput::Motion { what }).to_vec(),
        backend: "gamecontroller",
    }
}

/// Events from the fake pad, served as the controls thread would, then a tick of the window.
fn send(a: &mut Tangents, events: Vec<PadEvent>) {
    let mut fake = FakePads { queue: events, connected: a.ctl.status.pads.clone() };
    a.ctl.controls.step(0.01, Some(&mut fake));
    let _ = a.update(Message::Tick(Instant::now()));
}

fn connect(a: &mut Tangents) {
    send(a, vec![PadEvent::Connected(dualsense())]);
}

/// A quick tap (down and up between two ticks).
fn tap(a: &mut Tangents, button: PadButton) {
    let b = |pressed| PadEvent::Button { pad: PAD.into(), button, pressed };
    send(a, vec![b(true), b(false)]);
}

fn stick(side: Side, axis: Axis, value: f32) -> PadEvent {
    PadEvent::Stick { pad: PAD.into(), side, axis, value }
}

fn app_with_lanes() -> Tangents {
    let mut a = crate::app::roll::tests_support::app();
    let _ = a.update(Message::AddAudio);
    let _ = a.update(Message::AddRollTrack);
    let _ = a.update(Message::Mix(MixMsg::Tab(BASS)));
    connect(&mut a);
    a
}

#[test]
fn the_d_pad_steps_the_channels_across_and_the_lanes_up_and_down_and_edits_nothing() {
    let mut a = app_with_lanes();
    let steps = a.studio.engine.undo_history().len();
    let order = a.tab_order();
    assert!(a.pads_listen(), "a connected pad listens");
    assert!(!a.busy_reasons().contains(&"pads"), "its presses wake the app: no quick poll for them");
    // Across: ctrl+tab's order and wrap (main included, the hotspots first).
    for want in order.iter().skip(1) {
        tap(&mut a, PadButton::DPadRight);
        assert_eq!(a.tab(), *want);
    }
    // After main the hotspots (the leftmost stop), then round to the first.
    tap(&mut a, PadButton::DPadRight);
    assert!(a.view.hotspots && a.status.as_ref().is_some_and(|s| s.0 == "hotspots"));
    tap(&mut a, PadButton::DPadRight);
    assert!(!a.view.hotspots && a.tab() == order[0]);
    tap(&mut a, PadButton::DPadLeft);
    assert!(a.view.hotspots);
    tap(&mut a, PadButton::DPadLeft);
    assert_eq!(a.tab(), Channel::Main);
    assert!(a.status.as_ref().is_some_and(|s| s.0 == a.channel_name(Channel::Main)), "named in a toast");
    // An aux steps as main does.
    let _ = a.update(Message::Mix(MixMsg::Tab(Channel::Aux(0))));
    tap(&mut a, PadButton::DPadRight);
    assert!(a.view.hotspots, "after main: the hotspots");
    tap(&mut a, PadButton::DPadRight);
    assert_eq!(a.tab(), order[0]);
    // Up and down: the canvas's instruments, then the lanes under it; no wrap, no main.
    let lanes = a.lane_order();
    assert_eq!(lanes, order[..order.len() - 1].to_vec());
    assert!(matches!(lanes[0], Channel::Inst(_)) && !lanes.contains(&Channel::Main));
    for want in lanes.iter().skip(1) {
        tap(&mut a, PadButton::DPadDown);
        assert_eq!(a.tab(), *want);
    }
    tap(&mut a, PadButton::DPadDown);
    assert_eq!(a.tab(), *lanes.last().unwrap(), "stops at the bottom");
    tap(&mut a, PadButton::DPadUp);
    assert_eq!(a.tab(), lanes[lanes.len() - 2]);
    let _ = a.update(Message::Mix(MixMsg::Tab(Channel::Main)));
    tap(&mut a, PadButton::DPadDown);
    assert_eq!(a.tab(), lanes[0], "from main: down is the first");
    tap(&mut a, PadButton::DPadUp);
    assert_eq!(a.tab(), lanes[0], "stops at the top");
    assert_eq!(a.studio.engine.undo_history().len(), steps, "navigating is no edit");
}

#[test]
fn cross_mutes_triangle_solos_and_square_plays_the_active_channel() {
    let mut a = app_with_lanes();
    let t = a.studio.channel_track(BASS).unwrap();
    tap(&mut a, PadButton::South);
    assert!(a.studio.muted(t));
    tap(&mut a, PadButton::South);
    assert!(!a.studio.muted(t));
    tap(&mut a, PadButton::North);
    assert!(a.studio.soloed(t));
    tap(&mut a, PadButton::North);
    assert!(!a.studio.soloed(t));
    // Main has neither: nothing happens.
    let _ = a.update(Message::Mix(MixMsg::Tab(Channel::Main)));
    let steps = a.studio.engine.undo_history().len();
    tap(&mut a, PadButton::South);
    assert_eq!(a.studio.engine.undo_history().len(), steps);
    let playing = a.player.is_playing();
    tap(&mut a, PadButton::West);
    assert_eq!(a.player.is_playing(), !playing);
    tap(&mut a, PadButton::West);
    assert_eq!(a.player.is_playing(), playing);
    // Other buttons do nothing.
    let steps = a.studio.engine.undo_history().len();
    for b in [PadButton::Start, PadButton::Select, PadButton::LeftThumb] {
        tap(&mut a, b);
    }
    assert_eq!((a.studio.engine.undo_history().len(), a.player.is_playing()), (steps, playing));
}

#[test]
fn switched_off_for_a_pad_or_read_by_a_matrix_row_a_button_does_nothing() {
    let mut a = app_with_lanes();
    let t = a.studio.channel_track(BASS).unwrap();
    let _ = a.update(Message::Controls(crate::app::controllers::ControlsMsg::PadKeys(PAD.into())));
    assert!(!a.pad_keys_on(PAD) && !a.pads_listen());
    tap(&mut a, PadButton::South);
    tap(&mut a, PadButton::DPadRight);
    assert!(!a.studio.muted(t) && a.tab() == BASS, "off");
    let _ = a.update(Message::Controls(crate::app::controllers::ControlsMsg::PadKeys(PAD.into())));
    assert!(a.pad_keys_on(PAD));
    // A matrix row on cross: the matrix's.
    a.edit_matrix("rows", |m| {
        let south = Control::Pad { pad: None, input: PadInput::Button { button: PadButton::South } };
        let i = m.next_id();
        m.rows.push(Row::new(i, Source::Control { control: south }, vec![Target { track: t.0, what: What::Pan }]));
    });
    tap(&mut a, PadButton::South);
    assert!(!a.studio.muted(t), "the row's");
    tap(&mut a, PadButton::North);
    assert!(a.studio.soloed(t), "the others still work");
}

#[test]
fn the_off_switch_is_kept_in_the_prefs_by_the_pads_name() {
    let (mut a, _d) = crate::app::sessions::tests::stored_app();
    let _ = a.update(Message::Controls(crate::app::controllers::ControlsMsg::PadKeys("PS5 Controller".into())));
    let prefs = a.projects.store.as_ref().unwrap().prefs();
    assert_eq!(prefs.gamepad_keys_off, vec![PAD.to_string()], "by family: one name whichever backend reads it");
    assert!(!a.pad_keys_on(PAD));
}

/// tg-chop on the bass, its panel holding the pad.
fn held_chop() -> (Tangents, usize) {
    let mut a = crate::app::roll::tests_support::app();
    let _ = a.update(Message::Mix(MixMsg::Tab(BASS)));
    let _ = a.update(Message::Mix(MixMsg::AddFx(CHOP_INFO.id.into())));
    let slot = a.studio.effects(BASS).iter().find(|f| f.plugin == CHOP_INFO.id).unwrap().slot;
    connect(&mut a);
    let _ = a.update(Message::PadMap(crate::app::pad_map::PadMapMsg::Toggle(BASS, slot)));
    assert!(a.holds_pad(BASS, slot));
    (a, slot)
}

fn chop_target(a: &Tangents, slot: usize, id: &str) -> Target {
    let plugin = CHOP_INFO.id.to_string();
    Target { track: a.studio.channel_track(BASS).unwrap().0, what: What::Param { slot: Slot::Insert { slot: slot as u8, plugin }, param: id.into() } }
}

/// The free clock at `samples`, a tick.
fn at(a: &mut Tangents, samples: i64) {
    a.rec.fake_clock = Some((samples, 0));
    let _ = a.update(Message::Tick(Instant::now()));
}

#[test]
fn held_by_a_panel_circle_records_every_pad_action_and_square_stops() {
    let (mut a, slot) = held_chop();
    a.rec.fake_clock = Some((0, 0));
    // First press: the helper, on every parameter the layout drives.
    tap(&mut a, PadButton::East);
    assert_eq!(a.pad_rec(), PadRec::Setup);
    let targets = a.movement.panel.as_ref().unwrap().targets.clone();
    assert_eq!(targets.len(), crate::app::pad_map::CHOP.bindings.len());
    assert!(targets.contains(&chop_target(&a, slot, "repeat")) && targets.contains(&chop_target(&a, slot, "left")));
    // Second: started (waiting for the first move).
    tap(&mut a, PadButton::East);
    assert_eq!(a.pad_rec(), PadRec::Taking);
    // The pad plays: the right stick (repeat, then the phaser), the left bumper (a sample).
    at(&mut a, 1000);
    send(&mut a, vec![stick(Side::Right, Axis::X, -0.6)]);
    at(&mut a, 20_000);
    send(&mut a, vec![stick(Side::Right, Axis::Y, -0.9), PadEvent::Button { pad: PAD.into(), button: PadButton::LeftShoulder, pressed: true }]);
    at(&mut a, 40_000);
    send(&mut a, vec![stick(Side::Right, Axis::X, 0.0), stick(Side::Right, Axis::Y, 0.0)]);
    send(&mut a, vec![PadEvent::Button { pad: PAD.into(), button: PadButton::LeftShoulder, pressed: false }]);
    at(&mut a, 60_000);
    // Square stops: one curve for each parameter that moved, none for the rest.
    tap(&mut a, PadButton::West);
    assert_eq!(a.pad_rec(), PadRec::Shown);
    let Some(crate::app::movement::Panel { stage: crate::app::movement::Stage::Edit(e), .. }) = &a.movement.panel else { panic!("the take") };
    let made: Vec<&Target> = targets.iter().zip(&e.axes).filter(|(_, m)| m.is_some()).map(|(t, _)| t).collect();
    let want = ["repeat", "shape", "left"].map(|id| chop_target(&a, slot, id));
    assert_eq!(made.len(), 3, "{made:?}");
    assert!(want.iter().all(|t| made.contains(&t)));
    let rows = &a.projects.meta.matrix.rows;
    assert!(want.iter().all(|t| rows.iter().any(|r| r.enabled && r.targets.iter().any(|l| l.target == *t))));
    // At rest, the bindings let the take play; the stick moving takes it back.
    let repeat_row = crate::app::pad_map::ROW_BASE + 4;
    assert!(!a.device_row_ids().contains(&repeat_row), "the stick at rest: the take plays");
    send(&mut a, vec![stick(Side::Right, Axis::X, 0.8)]);
    assert!(a.device_row_ids().contains(&repeat_row), "the stick moved: the hand wins");
    send(&mut a, vec![stick(Side::Right, Axis::X, 0.0)]);
    assert!(!a.device_row_ids().contains(&repeat_row));
    // Circle on the take: closed, kept; again: a new helper.
    tap(&mut a, PadButton::East);
    assert!(a.movement.panel.is_none());
    assert!(a.projects.meta.matrix.rows.iter().any(|r| r.targets.iter().any(|l| l.target == want[0])));
    tap(&mut a, PadButton::East);
    assert_eq!(a.pad_rec(), PadRec::Setup);
}

#[test]
fn held_by_a_panel_circle_stops_too_and_nothing_moved_keeps_nothing() {
    let (mut a, _slot) = held_chop();
    a.rec.fake_clock = Some((0, 0));
    tap(&mut a, PadButton::East);
    tap(&mut a, PadButton::East);
    // Armed, nothing moved: circle calls it off.
    tap(&mut a, PadButton::East);
    assert_eq!(a.pad_rec(), PadRec::Setup);
    assert!(a.projects.meta.matrix.rows.is_empty());
    // Started by the first move, stopped by circle.
    tap(&mut a, PadButton::East);
    at(&mut a, 1000);
    send(&mut a, vec![stick(Side::Left, Axis::Y, 1.0)]);
    at(&mut a, 30_000);
    tap(&mut a, PadButton::East);
    assert_eq!(a.pad_rec(), PadRec::Shown);
    assert_eq!(a.projects.meta.matrix.rows.len(), 1, "pitch alone");
}

#[test]
fn held_by_no_panel_circle_arms_the_session_starts_it_and_square_ends_it() {
    let (mut a, _d) = crate::app::sessions::tests::stored_app();
    connect(&mut a);
    tap(&mut a, PadButton::East);
    let live = a.sess.live.as_ref().expect("armed: the toolbar's readout");
    assert!(!live.recording() && a.session_readout().is_some());
    assert!(a.movement.panel.is_none());
    tap(&mut a, PadButton::East);
    assert!(a.player.is_playing(), "started with playback");
    assert!(a.sess.live.as_ref().is_some_and(crate::app::sessions::Live::recording));
    tap(&mut a, PadButton::West);
    assert!(a.sess.live.is_none(), "ended");
    assert_eq!(a.sess.listed.len(), 1, "kept");
    // Circle ends one too.
    a.player.stop();
    tap(&mut a, PadButton::East);
    tap(&mut a, PadButton::East);
    tap(&mut a, PadButton::East);
    assert!(a.sess.live.is_none());
    assert_eq!(a.sess.listed.len(), 2);
}

#[test]
fn a_quick_tap_between_two_ticks_is_not_lost_and_the_queue_is_bounded() {
    let mut a = app_with_lanes();
    let b = |button, pressed| PadEvent::Button { pad: PAD.into(), button, pressed };
    let mut fake = FakePads { queue: Vec::new(), connected: a.ctl.status.pads.clone() };
    for _ in 0..3 {
        fake.queue.extend([b(PadButton::DPadDown, true), b(PadButton::DPadDown, false)]);
    }
    a.ctl.controls.step(0.01, Some(&mut fake));
    let _ = a.update(Message::Tick(Instant::now()));
    assert_eq!(a.tab(), a.lane_order()[3], "three steps in one tick");
    for _ in 0..100 {
        fake.queue.extend([b(PadButton::South, true), b(PadButton::South, false)]);
    }
    a.ctl.controls.step(0.01, Some(&mut fake));
    assert_eq!(a.ctl.controls.hub.take_presses().len(), crate::controls::PRESSES_MAX);
    let _ = StickMode::Position;
}

#[test]
fn the_canvas_list_activates_selects_and_fits_an_instrument() {
    let mut a = app_with_lanes();
    let _ = a.update(Message::AddInstrument);
    let n = a.studio.instruments().len();
    assert!(n >= 2);
    let mut shapes = a.canvas.shapes.clone();
    let mk = |inst, t0: f64, d: f64| {
        let mut s = crate::model::shapes::Shape::new(
            inst,
            vec![
                crate::model::shapes::Anchor::corner(crate::model::shapes::Pt::new(t0, d)),
                crate::model::shapes::Anchor::corner(crate::model::shapes::Pt::new(t0 + 2.0, d + 2.0)),
            ],
        );
        s.inst = inst;
        s
    };
    shapes.extend([mk(1, 4.0, 3.0), mk(1, 7.0, 5.0), mk(0, 0.0, 0.0)]);
    a.edit_shapes("shapes", shapes);
    let steps = a.studio.engine.undo_history().len();
    a.view.roll_size = iced::Size::new(800.0, 300.0);
    let _ = a.update(Message::CanvasInst(1));
    assert_eq!(a.tab(), Channel::Inst(1));
    assert_eq!(a.studio.active, 1);
    let sel: Vec<usize> = a.canvas.shapes.iter().enumerate().filter(|(_, s)| s.inst == 1).map(|(k, _)| k).collect();
    assert_eq!(a.view.shape_sel, sel);
    assert_eq!(sel.len(), 2);
    // Fitted across: from beat 4 to 9 in view.
    let v = a.canvas_view();
    assert!(
        v.x_of(4.0) >= GUTTER_X && v.x_of(9.0) <= GUTTER_X + crate::model::viewport::grid_room(a.view.avail()) + 1.0,
        "{} {}",
        v.x_of(4.0),
        v.x_of(9.0)
    );
    assert_eq!(a.studio.engine.undo_history().len(), steps, "no edit");
    assert!(a.canvas_list().is_some());
}

const GUTTER_X: f32 = crate::model::viewport::GUTTER;
