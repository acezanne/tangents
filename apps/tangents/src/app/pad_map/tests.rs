//! With a fake gamepad (`controls::pads::FakePads`, served by hand): no real controller here.

use super::*;
use crate::app::mixer::MixMsg;
use crate::controls::pads::{FakePads, PadEvent, PadInfo};
use crate::model::matrix::{Row, Source};
use crate::ui::chop::Which;
use crate::ui::xy::XyInput;
use soundcraft_dsp::plugins::chop::{CHOP_INFO, DEAD};

const BASS: Channel = Channel::Inst(0);
const PAD: &str = "DualSense Wireless Controller";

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

/// Events from the fake pad, then a step of the controls (as the thread would) and the
/// settings' view of the pads.
fn send(a: &mut Tangents, events: Vec<PadEvent>) {
    let mut fake = FakePads { queue: events, connected: a.ctl.status.pads.clone() };
    a.ctl.controls.step(0.01, Some(&mut fake));
    a.ctl.status.pads = a.ctl.controls.status().pads;
    a.pad_map_tick();
}

fn app_with_chop() -> (Tangents, usize) {
    let mut a = crate::app::roll::tests_support::app();
    let _ = a.update(Message::Mix(MixMsg::Tab(BASS)));
    let _ = a.update(Message::Mix(MixMsg::AddFx(CHOP_INFO.id.into())));
    let slot = a.studio.effects(BASS).iter().find(|f| f.plugin == CHOP_INFO.id).unwrap().slot;
    (a, slot)
}

fn stick(side: Side, axis: Axis, value: f32) -> PadEvent {
    PadEvent::Stick { pad: PAD.into(), side, axis, value }
}

/// What the table sets parameter `param` of the chop to (its units), NaN when nothing does.
fn sounding(a: &Tangents, slot: usize, what: What) -> f32 {
    let t = Target { track: a.studio.channel_track(BASS).unwrap().0, what };
    let Some(table) = a.matrix.table.as_ref() else { return f32::NAN };
    let m = a.resolve_target(&t).unwrap();
    let Some(i) = table.targets().iter().position(|x| x.track == m.track && x.param == m.param) else { return f32::NAN };
    let mut v = Vec::new();
    table.look(0.0, &mut v);
    let _ = slot;
    v[i]
}

fn param(a: &Tangents, slot: usize, id: &str) -> f32 {
    let plugin = CHOP_INFO.id.to_string();
    sounding(a, slot, What::Param { slot: Slot::Insert { slot: u8::try_from(slot).unwrap(), plugin }, param: id.into() })
}

/// The matrix's own rows on the pad: its left stick's x on the synth's volume, its south button
/// on its pan.
fn rows_on_the_pad(a: &mut Tangents) -> Vec<Row> {
    let t = a.studio.channel_track(BASS).unwrap().0;
    a.edit_matrix("rows", |m| {
        let x = Control::Pad { pad: Some(PAD.into()), input: PadInput::Stick { side: Side::Left, axis: Axis::X, mode: StickMode::Position } };
        let south = Control::Pad { pad: None, input: PadInput::Button { button: PadButton::South } };
        let (i, j) = (m.next_id(), m.next_id());
        m.rows.push(Row::new(i, Source::Control { control: x }, vec![Target { track: t, what: What::Volume }]));
        m.rows.push(Row::new(j, Source::Control { control: south }, vec![Target { track: t, what: What::Pan }]));
    });
    a.projects.meta.matrix.rows.clone()
}

#[test]
fn the_icon_maps_the_first_pad_to_every_control_and_holds_every_other_mapping_of_it() {
    let (mut a, slot) = app_with_chop();
    let rows = rows_on_the_pad(&mut a);
    send(&mut a, vec![PadEvent::Connected(dualsense()), stick(Side::Left, Axis::X, 1.0)]);
    a.apply_matrix();
    assert!(sounding(&a, slot, What::Volume).is_finite(), "before: the matrix row moves the volume");
    let _ = a.update(Message::PadMap(PadMapMsg::Toggle(BASS, slot)));
    assert!(a.holds_pad(BASS, slot));
    // Every other mapping of the pad waits, shown as held; its rows are as they were.
    for r in &rows {
        assert_eq!(a.source_status(&r.source), Some("held by tg-chop"));
    }
    assert_eq!(a.projects.meta.matrix.rows, rows, "nothing about them changed");
    assert!(
        sounding(&a, slot, What::Volume).is_nan() && sounding(&a, slot, What::Pan).is_nan(),
        "the row on the stick and the unclaimed south button do nothing"
    );
    // The layout drives every control.
    send(
        &mut a,
        vec![
            PadEvent::Trigger { pad: PAD.into(), side: Side::Left, value: 1.0 },
            PadEvent::Trigger { pad: PAD.into(), side: Side::Right, value: 0.5 },
            stick(Side::Left, Axis::X, -1.0),
            stick(Side::Left, Axis::Y, 1.0),
            stick(Side::Right, Axis::X, 1.0),
            stick(Side::Right, Axis::Y, -1.0),
            PadEvent::Button { pad: PAD.into(), button: PadButton::LeftShoulder, pressed: true },
            PadEvent::Button { pad: PAD.into(), button: PadButton::RightShoulder, pressed: true },
            PadEvent::Button { pad: PAD.into(), button: PadButton::South, pressed: true },
        ],
    );
    let want =
        [("lowpass", 1.0), ("highpass", 0.5), ("shift", -1.0), ("pitch", 12.0), ("repeat", 1.0), ("shape", -1.0), ("left", 1.0), ("right", 1.0)];
    for (id, v) in want {
        assert!((param(&a, slot, id) - v).abs() < 1e-4, "{id}: {} not {v}", param(&a, slot, id));
    }
    assert!(sounding(&a, slot, What::Pan).is_nan(), "south still does nothing");
    // The pucks follow the sticks.
    assert_eq!(a.pad_at(BASS, slot, Which::Repeat.ids(), Which::Repeat.reset()), (1.0, 0.0));
    // Sticks spring back: let go, at rest (the dead zone from the settings takes a resting
    // stick's wobble); bumpers let go, the samples stop.
    send(
        &mut a,
        vec![
            stick(Side::Right, Axis::X, 0.03),
            stick(Side::Right, Axis::Y, 0.0),
            stick(Side::Left, Axis::X, -0.02),
            stick(Side::Left, Axis::Y, 0.0),
            PadEvent::Button { pad: PAD.into(), button: PadButton::LeftShoulder, pressed: false },
        ],
    );
    for (id, v) in [("repeat", 0.0), ("shift", 0.0), ("shape", 0.0), ("pitch", 0.0), ("left", 0.0)] {
        assert!((param(&a, slot, id) - v).abs() < 1e-4, "{id} rests: {}", param(&a, slot, id));
    }
    // The icon off: everything as it was, at once.
    let _ = a.update(Message::PadMap(PadMapMsg::Toggle(BASS, slot)));
    assert!(!a.holds_pad(BASS, slot));
    assert!(rows.iter().all(|r| a.source_status(&r.source).is_none()));
    assert!(sounding(&a, slot, What::Volume).is_finite() && sounding(&a, slot, What::Pan).is_finite(), "the rows move again");
    assert!(param(&a, slot, "repeat").is_nan(), "the device's parameters are its own again");
    assert_eq!(a.projects.meta.matrix.rows, rows);
}

#[test]
fn armed_without_a_pad_it_maps_the_first_that_appears_and_only_one_panel_holds_it() {
    let (mut a, slot) = app_with_chop();
    let _ = a.update(Message::Mix(MixMsg::AddFx(CHOP_INFO.id.into())));
    let other = a.studio.effects(BASS).iter().filter(|f| f.plugin == CHOP_INFO.id).map(|f| f.slot).find(|s| *s != slot).unwrap();
    let _ = a.update(Message::PadMap(PadMapMsg::Toggle(BASS, slot)));
    assert!(a.pad_device(BASS, slot).is_some_and(|d| d.armed) && !a.holds_pad(BASS, slot), "armed, no pad");
    send(&mut a, vec![PadEvent::Connected(dualsense())]);
    assert!(a.holds_pad(BASS, slot), "the pad appeared: mapped");
    let _ = a.update(Message::PadMap(PadMapMsg::Toggle(BASS, other)));
    assert!(a.holds_pad(BASS, other) && !a.holds_pad(BASS, slot), "one panel at a time");
    // Removing the device lets go of the pad.
    a.remove_effect(BASS, other);
    assert!(a.pad_holder().is_none());
    // The pad gone: nothing held.
    let _ = a.update(Message::PadMap(PadMapMsg::Toggle(BASS, slot)));
    send(&mut a, vec![PadEvent::Disconnected(PAD.into())]);
    assert!(!a.holds_pad(BASS, slot) && a.pad_device(BASS, slot).is_some_and(|d| d.armed));
}

#[test]
fn the_mouse_still_moves_a_held_pad_and_a_resting_stick_does_not_take_it_back() {
    let (mut a, slot) = app_with_chop();
    send(&mut a, vec![PadEvent::Connected(dualsense())]);
    let _ = a.update(Message::PadMap(PadMapMsg::Toggle(BASS, slot)));
    let steps = a.studio.engine.undo_history().len();
    let _ = a.update(Message::Mix(MixMsg::Chop(BASS, slot, Which::Repeat, XyInput::Begin(Some((0.0, 0.5))))));
    assert!((param(&a, slot, "repeat") + 1.0).abs() < 1e-4, "1/64 by hand");
    // Let go, it springs back like the stick.
    let _ = a.update(Message::Mix(MixMsg::Chop(BASS, slot, Which::Repeat, XyInput::End)));
    assert!(param(&a, slot, "repeat").abs() < 1e-4, "{}", param(&a, slot, "repeat"));
    // Sticky with the spring off.
    let _ = a.update(Message::PadMap(PadMapMsg::Spring(BASS, slot)));
    let _ = a.update(Message::Mix(MixMsg::Chop(BASS, slot, Which::Repeat, XyInput::Begin(Some((0.0, 0.5))))));
    let _ = a.update(Message::Mix(MixMsg::Chop(BASS, slot, Which::Repeat, XyInput::End)));
    assert!((param(&a, slot, "repeat") + 1.0).abs() < 1e-4, "1/64 by hand, left there");
    // A resting stick keeps sending its middle: the hand's value stays.
    send(&mut a, vec![stick(Side::Right, Axis::X, 0.01), stick(Side::Right, Axis::X, 0.02)]);
    assert!((param(&a, slot, "repeat") + 1.0).abs() < 1e-4, "sticky");
    // The stick really moving takes over.
    send(&mut a, vec![stick(Side::Right, Axis::X, 0.6)]);
    assert!(param(&a, slot, "repeat") > 0.3);
    // A trigger's fader by hand.
    let _ = a.update(Message::Mix(MixMsg::Param(
        crate::app::mixer::Target::Fx(BASS, slot),
        "lowpass",
        crate::ui::knob::KnobInput::Drag { dy: -80.0, fine: false },
    )));
    assert!(param(&a, slot, "lowpass") > 0.3, "{}", param(&a, slot, "lowpass"));
    assert_eq!(a.studio.engine.undo_history().len(), steps, "playing is no edit");
}

#[test]
fn the_gyro_moves_this_tracks_sends_from_where_they_were() {
    let (mut a, slot) = app_with_chop();
    send(&mut a, vec![PadEvent::Connected(dualsense())]);
    let motion = |what, value| PadEvent::Input { pad: PAD.into(), input: PadInput::Motion { what }, value };
    send(&mut a, vec![motion(PadMotion::TiltX, 0.7), motion(PadMotion::TiltY, 0.4)]);
    let _ = a.update(Message::PadMap(PadMapMsg::Toggle(BASS, slot)));
    let _ = a.update(Message::PadMap(PadMapMsg::Gyro(BASS, slot)));
    assert!(a.pad_holder().is_some_and(|h| h.gyro));
    let send_of = |a: &Tangents, n: u8| sounding(a, slot, What::Send { n });
    let off = crate::model::mix::DB_OFF;
    // On: no jump (each send where it was: off).
    a.ctl.controls.step(1.0, None);
    assert!(send_of(&a, 0) <= off + 0.5 && send_of(&a, 1) <= off + 0.5, "{} {}", send_of(&a, 0), send_of(&a, 1));
    // Rolled right and pitched: the sends rise from there, smoothed.
    send(&mut a, vec![motion(PadMotion::TiltX, 1.0), motion(PadMotion::TiltY, 0.9)]);
    let early = send_of(&a, 0);
    for _ in 0..100 {
        a.ctl.controls.step(0.01, None);
    }
    assert!(send_of(&a, 0) > early && send_of(&a, 0) > off + 10.0, "{early} → {}", send_of(&a, 0));
    assert!(send_of(&a, 1) > send_of(&a, 0), "pitched further than rolled");
    // Kept with the project; without the pad's motion (gilrs) unavailable.
    let text = serde_json::to_string(&a.projects.meta).unwrap();
    let back: crate::model::project::ProjectFile = serde_json::from_str(&text).unwrap();
    assert_eq!(back.pad_devices, a.projects.meta.pad_devices);
    assert!(back.pad_devices.iter().any(|d| d.armed && d.gyro));
    a.ctl.status.pads[0].backend = "gilrs";
    assert_eq!(a.gyro_available(), Err(NO_GYRO));
}

#[test]
fn the_right_sticks_last_fifth_cranks_the_sends_and_lifts_the_gyros() {
    let (mut a, slot) = app_with_chop();
    send(&mut a, vec![PadEvent::Connected(dualsense())]);
    let _ = a.update(Message::PadMap(PadMapMsg::Toggle(BASS, slot)));
    a.studio.action("send", |s, k| s.set_send(k, BASS, 0, -24.0)).unwrap();
    let steps = a.studio.engine.undo_history().len();
    let send_of = |a: &Tangents, n: u8| sounding(a, slot, What::Send { n });
    let crank = |a: &mut Tangents, y: f32| {
        send(a, vec![stick(Side::Right, Axis::Y, y)]);
        a.crank_tick();
        a.ctl.controls.step(0.01, None);
    };
    // Gyro off: the stick down to the bottom cranks the sends (from -24 db and from off) to full.
    crank(&mut a, -0.5);
    assert!(send_of(&a, 0).is_nan(), "the phaser only");
    crank(&mut a, -1.0);
    assert!(send_of(&a, 0).abs() < 0.01 && send_of(&a, 1).abs() < 0.01, "{} {}", send_of(&a, 0), send_of(&a, 1));
    crank(&mut a, 0.0);
    assert!(send_of(&a, 0).is_nan(), "let go: the sends their own");
    assert_eq!(a.studio.send(BASS, 0), -24.0);
    // Gyro on: it has the sends; the crank lifts them towards full on top of the tilt.
    let motion = |what, value| PadEvent::Input { pad: PAD.into(), input: PadInput::Motion { what }, value };
    let _ = a.update(Message::PadMap(PadMapMsg::Gyro(BASS, slot)));
    send(&mut a, vec![motion(PadMotion::TiltX, 0.5), motion(PadMotion::TiltY, 0.5)]);
    for _ in 0..100 {
        a.ctl.controls.step(0.01, None);
    }
    let tilted = send_of(&a, 0);
    assert!((tilted + 24.0).abs() < 0.5, "where it was: {tilted}");
    crank(&mut a, -(DEAD + (1.0 - DEAD) * 0.9));
    let lifted = send_of(&a, 0);
    // (The settings' dead zone narrows the stick a little: the crank as the effect has it.)
    let c = soundcraft_dsp::plugins::chop::sends_crank(param(&a, slot, "shape"));
    assert!(c > 0.3 && c < 0.6, "{c}");
    let want = crate::model::mix::send_db(0.5 + 0.5 * c);
    assert!((lifted - want).abs() < 0.2, "from the gyro's -24 db towards full: {lifted}, want {want}");
    assert!(a.crank_rows().is_empty(), "no rows of its own: the gyro's are lifted");
    crank(&mut a, 0.0);
    assert!((send_of(&a, 0) - tilted).abs() < 0.01, "back to the gyro's: {}", send_of(&a, 0));
    assert_eq!(a.studio.engine.undo_history().len(), steps, "no steps (the gyro's sends existed)");
}

/// tg-sunnnnnnn's relative layout: let go, every control is where the panel has it; the sticks
/// and triggers move them from there; the panel still stores; its pads never spring back.
#[test]
fn the_amp_plays_around_its_panel_and_its_pads_stay_put() {
    use soundcraft_dsp::plugins::sunnnnnnn::SUNNNNNNN_INFO;
    let mut a = crate::app::roll::tests_support::app();
    let _ = a.update(Message::Mix(MixMsg::Tab(BASS)));
    let _ = a.update(Message::Mix(MixMsg::AddFx(SUNNNNNNN_INFO.id.into())));
    let slot = a.studio.effects(BASS).iter().find(|f| f.plugin == SUNNNNNNN_INFO.id).unwrap().slot;
    let amp = |a: &Tangents, id: &str| {
        let plugin = SUNNNNNNN_INFO.id.to_string();
        sounding(a, slot, What::Param { slot: Slot::Insert { slot: u8::try_from(slot).unwrap(), plugin }, param: id.into() })
    };
    let trigger = |side, value| PadEvent::Trigger { pad: PAD.into(), side, value };
    send(&mut a, vec![PadEvent::Connected(dualsense())]);
    let _ = a.update(Message::PadMap(PadMapMsg::Toggle(BASS, slot)));
    assert!(a.holds_pad(BASS, slot));
    assert!(!a.springs(BASS, slot));
    send(&mut a, vec![stick(Side::Left, Axis::X, 0.0), trigger(Side::Left, 0.0)]);
    assert!((amp(&a, "normal") - 0.5).abs() < 1e-3 && (amp(&a, "master") - 0.6).abs() < 1e-3, "{} {}", amp(&a, "normal"), amp(&a, "master"));
    // The panel's pad stores (an undo step) and stays where left.
    let steps = a.studio.engine.undo_history().len();
    let _ = a.update(Message::Mix(MixMsg::Sunnnnnnn(BASS, slot, crate::ui::sunnnnnnn::Which::Volume, XyInput::Begin(Some((0.2, 0.4))))));
    let _ = a.update(Message::Mix(MixMsg::Sunnnnnnn(BASS, slot, crate::ui::sunnnnnnn::Which::Volume, XyInput::End)));
    assert_eq!(a.studio.engine.undo_history().len(), steps + 1);
    assert!((a.studio.fx_param(BASS, slot, "normal").unwrap() - 0.2).abs() < 1e-5);
    send(&mut a, vec![stick(Side::Left, Axis::X, 0.01)]);
    assert!((amp(&a, "normal") - 0.2).abs() < 1e-2, "at rest: the panel's ({})", amp(&a, "normal"));
    // The stick moves it from there; the trigger pushes the master up from the panel's.
    send(&mut a, vec![stick(Side::Left, Axis::X, 0.6), trigger(Side::Left, 0.2)]);
    // (the stick's dead zone takes a little off)
    assert!((0.42..0.51).contains(&amp(&a, "normal")), "{}", amp(&a, "normal"));
    assert!((0.72..0.81).contains(&amp(&a, "master")), "{}", amp(&a, "master"));
    assert!((a.studio.fx_param(BASS, slot, "normal").unwrap() - 0.2).abs() < 1e-5, "playing is no edit");
}
