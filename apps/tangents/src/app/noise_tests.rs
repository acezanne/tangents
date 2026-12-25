//! tg-noise in the app: chosen on the instrument switch (its sends made), its rows, its pads as
//! gestures, every parameter a lane's and the matrix's and a bound control's, saved with the
//! project, kept across a switch; the default gamepad layout (absolute sticks, triggers, bumpers),
//! the sticks' last tenth cranking the sends, the bumpers' aux solo and lift.

use crate::app::inst_switch::{InstMsg, Pos};
use crate::app::pad_map::{INST_SLOT, PadMapMsg};
use crate::app::{Message, Tangents};
use crate::controls::pads::{FakePads, PadEvent, PadInfo};
use crate::controls::{Axis, PadButton, PadInput, PadMotion, Side};
use crate::model::matrix::{Slot, Target, What};
use crate::model::mix::Channel;
use crate::ui::synth_pads::Which;
use crate::ui::theme::{self, Palette};
use crate::ui::xy::XyInput;
use soundcraft_dsp::plugins::noise::{NOISE_ID, NOISE_INFO};

const CH: Channel = Channel::Inst(0);
const PAD: &str = "DualSense Wireless Controller";

fn app() -> Tangents {
    let mut a = crate::app::roll::tests_support::app();
    let _ = a.update(Message::Mix(crate::app::mixer::MixMsg::Tab(CH)));
    let t = a.studio.synth;
    let _ = a.update(Message::Inst(InstMsg::Pick(t.0, Pos::Noise)));
    a
}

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

fn send(a: &mut Tangents, events: Vec<PadEvent>) {
    let mut fake = FakePads { queue: events, connected: a.ctl.status.pads.clone() };
    a.ctl.controls.step(0.01, Some(&mut fake));
    a.ctl.status.pads = a.ctl.controls.status().pads;
    a.pad_map_tick();
}

fn stick(side: Side, axis: Axis, value: f32) -> PadEvent {
    PadEvent::Stick { pad: PAD.into(), side, axis, value }
}

fn trigger(side: Side, value: f32) -> PadEvent {
    PadEvent::Trigger { pad: PAD.into(), side, value }
}

fn button(button: PadButton, pressed: bool) -> PadEvent {
    PadEvent::Button { pad: PAD.into(), button, pressed }
}

/// What the matrix's table sets `what` to, NaN when nothing does.
fn sounding(a: &Tangents, what: What, track: u64) -> f32 {
    let t = Target { track, what };
    let Some(table) = a.matrix.table.as_ref() else { return f32::NAN };
    let Ok(m) = a.resolve_target(&t) else { return f32::NAN };
    let Some(i) = table.targets().iter().position(|x| x.track == m.track && x.param == m.param) else { return f32::NAN };
    let mut v = Vec::new();
    table.look(0.0, &mut v);
    v[i]
}

fn param_row(a: &Tangents, id: &str) -> f32 {
    let t = a.studio.synth.0;
    sounding(a, What::Param { slot: Slot::Instrument, param: id.into() }, t)
}

fn held(a: &mut Tangents) {
    send(a, vec![PadEvent::Connected(dualsense())]);
    let _ = a.update(Message::PadMap(PadMapMsg::Toggle(CH, INST_SLOT)));
    assert!(a.holds_pad(CH, INST_SLOT), "the icon holds the pad");
}

fn both_themes(a: &mut Tangents) {
    for p in [Palette::DARK, Palette::LIGHT] {
        theme::install(p);
        let _ = a.view();
    }
    theme::install(Palette::DARK);
}

#[test]
fn chosen_on_the_switch_it_is_listed_has_its_sends_its_key_and_its_rows() {
    let a = app();
    assert_eq!(a.studio.instrument(a.studio.synth).as_deref(), Some(NOISE_ID));
    assert!(a.builtin.iter().any(|p| p.id == NOISE_ID), "listed with the built-in instruments");
    assert_eq!(a.instrument_name(Some(NOISE_ID)), "tg-noise");
    assert_eq!(a.inst_pos(a.studio.synth), Pos::Noise);
    assert_eq!(a.sound_rows(CH), vec![crate::app::hotspots::RowKind::NoiseDeck, crate::app::hotspots::RowKind::NoiseUnder]);
    let t = a.studio.synth.0;
    assert!(a.has_send(t, 0) && a.has_send(t, 1), "its two sends are made");
    // Silent, pink and keyed by the main drums' bass drum.
    assert_eq!(a.studio.param("level"), Some(0.0));
    assert_eq!((a.studio.param("color"), a.studio.param("focus"), a.studio.param("grain")), (Some(0.5), Some(0.5), Some(0.5)));
    let drums = a.studio.base_drums;
    assert_eq!(a.studio.param("source"), Some(drums.0 as f32));
    assert_eq!(a.studio.param("note"), Some(f32::from(a.studio.drum_map_of(drums).note(0))));
    assert!(a.studio.duck_source_text(a.studio.param("source").unwrap(), a.studio.param("note").unwrap()).ends_with("bd"));
}

#[test]
fn every_parameter_is_a_lane_a_matrix_target_and_a_bound_control_target() {
    let a = app();
    let lane = crate::app::lane::LaneParams::for_instrument(Some(NOISE_ID));
    let ids: Vec<&str> = lane.all().iter().map(|p| p.id).collect();
    assert_eq!(ids, NOISE_INFO.params.iter().map(|p| p.id).collect::<Vec<_>>(), "every parameter on a lane");
    for p in NOISE_INFO.params {
        assert!(crate::app::matrix::find_param(NOISE_ID, p.id).is_some(), "{} a matrix target", p.id);
    }
    // The panel's controls: each parameter has its axes (the move menu, pick mode, auto-automate).
    for id in ["level", "color", "focus", "grain", "drop", "pump", "lift", "gate", "width"] {
        assert!(a.inst_axes(CH, &[id]).iter().all(|ax| !ax.is_empty()), "{id}");
    }
    assert!(a.inst_axes(CH, &Which::NoiseColour.ids()).len() == 2 && a.inst_axes(CH, &Which::NoiseGrain.ids()).len() == 2);
}

#[test]
fn the_panel_builds_in_both_themes_at_rest_and_busy() {
    let mut a = app();
    both_themes(&mut a);
    let r = a.studio.action("t", |s, k| {
        for (id, v) in [
            ("level", 1.0),
            ("color", 0.0),
            ("focus", 1.0),
            ("grain", 1.0),
            ("drop", 1.0),
            ("pump", 1.0),
            ("lift", 1.0),
            ("gate", 1.0),
            ("width", 0.0),
        ] {
            s.set_param(k, id, v)?;
        }
        Ok(())
    });
    assert!(r.is_ok());
    both_themes(&mut a);
    let _ = a.update(Message::Toggle(crate::state::Popup::NoiseKey(CH)));
    both_themes(&mut a);
}

#[test]
fn the_pads_are_gestures_and_a_double_click_puts_them_at_pink() {
    let mut a = app();
    let steps = a.studio.engine.undo_history().len();
    let _ = a.update(Message::SynthPad(Which::NoiseColour, XyInput::Begin(Some((0.2, 0.7)))));
    let _ = a.update(Message::SynthPad(Which::NoiseColour, XyInput::End));
    assert_eq!((a.studio.param("color"), a.studio.param("focus")), (Some(0.2), Some(0.7)));
    assert_eq!(a.studio.engine.undo_history().len(), steps + 1, "one step");
    let _ = a.update(Message::SynthPad(Which::NoiseGrain, XyInput::Begin(Some((0.9, 0.1)))));
    let _ = a.update(Message::SynthPad(Which::NoiseGrain, XyInput::End));
    assert_eq!((a.studio.param("grain"), a.studio.param("drop")), (Some(0.9), Some(0.1)));
    let _ = a.update(Message::SynthPad(Which::NoiseColour, XyInput::Reset));
    assert_eq!((a.studio.param("color"), a.studio.param("focus")), (Some(0.5), Some(0.5)));
}

#[test]
fn the_switch_has_its_entries_in_order_and_remembers_the_noise() {
    let labels: Vec<&str> = crate::app::inst_switch::POSITIONS.iter().map(|p| p.1).collect();
    assert_eq!(labels, ["tg-synth", "tg-mid", "tg-piano", "tg-noise", "tg-plate", "tg-pop", "tg-workshop", "plug-in", "off"]);
    let rows = crate::app::inst_switch::rows_for(&labels);
    assert_eq!(rows.iter().sum::<usize>(), labels.len(), "{rows:?}");
    let mut a = app();
    let t = a.studio.synth;
    let _ = a.update(Message::SynthPad(Which::NoiseColour, XyInput::Begin(Some((0.1, 0.9)))));
    let _ = a.update(Message::SynthPad(Which::NoiseColour, XyInput::End));
    let r = a.studio.action("t", |s, k| s.set_param(k, "level", 0.6));
    assert!(r.is_ok());
    let _ = a.update(Message::Inst(InstMsg::Pick(t.0, Pos::Synth)));
    assert_eq!(a.inst_pos(t), Pos::Synth);
    assert!(a.settings_of(t).dormant.contains_key(NOISE_ID), "kept");
    let _ = a.update(Message::Inst(InstMsg::Pick(t.0, Pos::Noise)));
    assert_eq!((a.studio.param("color"), a.studio.param("focus"), a.studio.param("level")), (Some(0.1), Some(0.9), Some(0.6)));
}

#[test]
fn it_is_saved_with_the_project() {
    let mut a = app();
    let set =
        [("level", 0.7), ("color", 0.3), ("focus", 0.8), ("grain", 0.95), ("drop", 0.2), ("pump", 0.5), ("lift", 0.4), ("gate", 1.0), ("width", 0.6)];
    a.studio
        .action("noise", |s, k| {
            for (id, v) in set {
                s.set_param(k, id, v)?;
            }
            Ok(())
        })
        .unwrap();
    let seed = a.studio.param("seed");
    let dir = crate::tempdir::TempDir::new("tangents-noise-save");
    let path = dir.join("session.scraft");
    a.studio.save(&path).unwrap();
    let o = crate::studio::Studio::open(&path).unwrap();
    assert_eq!(o.instrument(o.synth).as_deref(), Some(NOISE_ID));
    for (id, v) in set {
        assert_eq!(o.param_of(o.synth, id), Some(v), "{id}");
    }
    assert_eq!(o.param_of(o.synth, "seed"), seed);
}

#[test]
fn the_default_layout_maps_triggers_sticks_and_bumpers() {
    let mut a = app();
    held(&mut a);
    send(
        &mut a,
        vec![
            trigger(Side::Right, 0.5),
            trigger(Side::Left, 1.0),
            stick(Side::Left, Axis::X, -0.5),
            stick(Side::Left, Axis::Y, 0.5),
            stick(Side::Right, Axis::X, 0.0),
            stick(Side::Right, Axis::Y, -0.5),
        ],
    );
    a.apply_matrix();
    let near = |got: f32, want: f32| (got - want).abs() < 0.08;
    assert!(near(param_row(&a, "level"), 0.5), "r2 the level: {}", param_row(&a, "level"));
    assert!(near(param_row(&a, "pump"), 1.0), "l2 the pump: {}", param_row(&a, "pump"));
    assert!(near(param_row(&a, "color"), 0.25), "left x the colour: {}", param_row(&a, "color"));
    assert!(near(param_row(&a, "focus"), 0.75), "left y the focus: {}", param_row(&a, "focus"));
    // Absolute: a stick at its centre is the pad's centre, smooth pink.
    assert!(near(param_row(&a, "grain"), 0.5), "right x the grain, centred: {}", param_row(&a, "grain"));
    assert!(near(param_row(&a, "drop"), 0.25), "right y the drop: {}", param_row(&a, "drop"));
    // Let go, the triggers are 0 (the defaults) and the sticks centre.
    send(&mut a, vec![trigger(Side::Right, 0.0), trigger(Side::Left, 0.0), stick(Side::Left, Axis::X, 0.0), stick(Side::Left, Axis::Y, 0.0)]);
    assert!(near(param_row(&a, "level"), 0.0) && near(param_row(&a, "color"), 0.5) && near(param_row(&a, "focus"), 0.5));
    // Nothing was written to the project.
    assert_eq!(a.studio.param("level"), Some(0.0));
}

#[test]
fn the_right_bumper_holds_the_aux_solo_and_the_left_the_lift() {
    let mut a = app();
    held(&mut a);
    let main = a.studio.main_track().map(|t| t.0);
    send(&mut a, vec![button(PadButton::RightShoulder, true), button(PadButton::LeftShoulder, true)]);
    a.apply_matrix();
    assert!(param_row(&a, "lift") >= 0.99, "l1 held: lift 1");
    if let Some(m) = main {
        assert!(sounding(&a, What::AuxSolo, m) >= 0.5, "r1 held: the main aux solo");
    }
    send(&mut a, vec![button(PadButton::RightShoulder, false), button(PadButton::LeftShoulder, false)]);
    assert!(param_row(&a, "lift") <= 0.01, "released: lift 0");
    if let Some(m) = main {
        assert!(sounding(&a, What::AuxSolo, m) < 0.5, "released: off");
    }
    assert_eq!(a.studio.param("lift"), Some(0.0), "nothing written");
}

#[test]
fn a_stick_past_nine_tenths_cranks_its_send_and_only_its_and_restores() {
    assert_eq!(crate::app::chop::noise_edge(0.5, 0.5), 0.0);
    assert_eq!(crate::app::chop::noise_edge(0.95, 0.5), 0.0, "deflection 0.9 is the edge itself");
    assert!((crate::app::chop::noise_edge(0.975, 0.5) - 0.5).abs() < 1e-5);
    assert_eq!(crate::app::chop::noise_edge(1.0, 0.5), 1.0);
    assert!(crate::app::chop::noise_edge(1.0, 1.0) == 1.0, "any direction");
    let mut a = app();
    let t = a.studio.synth.0;
    held(&mut a);
    send(&mut a, vec![stick(Side::Left, Axis::X, 0.5)]);
    a.crank_tick();
    assert!(a.crank_rows().is_empty(), "inside 0.9: nothing");
    let steps = a.studio.engine.undo_history().len();
    send(&mut a, vec![stick(Side::Left, Axis::X, 1.0)]);
    a.crank_tick();
    let rows = a.crank_rows();
    assert_eq!(
        rows.iter().map(|r| (r.1.track, r.1.what.clone())).collect::<Vec<_>>(),
        vec![(t, What::Send { n: 0 })],
        "the left stick: the first send alone"
    );
    assert_eq!(a.studio.engine.undo_history().len(), steps, "no undo step");
    send(&mut a, vec![stick(Side::Left, Axis::X, 0.0), stick(Side::Right, Axis::Y, 1.0)]);
    a.crank_tick();
    let rows = a.crank_rows();
    assert_eq!(rows.iter().map(|r| r.1.what.clone()).collect::<Vec<_>>(), vec![What::Send { n: 1 }], "the right stick: the second");
    send(&mut a, vec![stick(Side::Right, Axis::Y, 0.0)]);
    a.crank_tick();
    assert!(a.crank_rows().is_empty(), "back inside: the set levels again");
}

#[test]
fn a_pad_dragged_to_its_outer_tenth_with_the_mouse_cranks_too() {
    let mut a = app();
    let _ = a.update(Message::SynthPad(Which::NoiseGrain, XyInput::Begin(Some((1.0, 0.5)))));
    a.crank_tick();
    assert_eq!(a.crank_rows().len(), 1, "the right pad: the second send");
    let _ = a.update(Message::SynthPad(Which::NoiseGrain, XyInput::End));
    let _ = a.update(Message::SynthPad(Which::NoiseGrain, XyInput::Reset));
    a.crank_tick();
    assert!(a.crank_rows().is_empty());
}

#[test]
fn the_lift_button_held_with_the_mouse_lifts_and_lets_go() {
    let mut a = app();
    let _ = a.update(Message::NoiseLift(true));
    assert_eq!(a.studio.param("lift"), Some(1.0));
    let _ = a.update(Message::NoiseLift(false));
    assert_eq!(a.studio.param("lift"), Some(0.0));
}
