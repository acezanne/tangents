//! The stepped bound controls (stage 4, see `bind`): switches, segments, steppers. Each: the
//! move menu on its target, pick mode, a stepped auto-automate capture at its host (whole steps,
//! no gliding; a kept loop a row in whole steps; discard puts it back), its driven state, one
//! undo step a change.

use super::aux_switch;
use crate::app::autoauto::{AutoMsg, GRACE};
use crate::app::roll::tests_support::auto_app as app;
use crate::app::{Message, Tangents};
use crate::model::matrix::{Target, What};
use crate::ui::knob::Spot;
use crate::ui::scope_lane::LaneInput;
use crate::ui::switch::SwitchInput;
use soundcraft_playback::Player;
use soundcraft_time::Range;
use std::time::{Duration, Instant};

pub(in crate::app) fn spot() -> Spot {
    Spot { at: iced::Point::new(300.0, 120.0), bounds: iced::Rectangle::new(iced::Point::new(290.0, 110.0), iced::Size::new(30.0, 20.0)) }
}

/// Time passes by `secs` (the lane's clock), then a tick.
pub(in crate::app) fn later(a: &mut Tangents, secs: f64) {
    a.auto.skew += Duration::from_secs_f64(secs);
    let _ = a.update(Message::Tick(Instant::now()));
}

/// The song playing over its loop (a silent clock).
pub(in crate::app) fn play(a: &mut Tangents) {
    let (player, _driver) = Player::driven(a.studio.engine.session_arc());
    crate::app::scoped::Scoped::set_main(&mut a.player, player);
    let (s, e) = a.studio.loop_range();
    a.player.play(s, None, Some(Range::new(s, e)));
}

pub(in crate::app) fn send(a: &mut Tangents, m: Message) {
    let _ = a.update(m);
}

pub(in crate::app) fn pick_and(a: &mut Tangents, keep: bool) {
    send(a, Message::Auto(AutoMsg::Lane(LaneInput::Pick { a: 0.0, b: 4.0, bars: false })));
    later(a, 0.1);
    send(a, Message::Auto(if keep { AutoMsg::Keep } else { AutoMsg::Discard }));
}

/// The auto-automate curve kept last: its strokes' values.
pub(in crate::app) fn kept_values(a: &Tangents) -> Vec<f64> {
    let m = &a.projects.meta.matrix;
    let c = m.curves.iter().rev().find(|c| c.name.starts_with(crate::app::autoauto::CURVE_PREFIX)).expect("a kept curve");
    c.strokes.iter().flat_map(|s| s.anchors.iter().map(|x| x.at.d)).collect()
}

/// The aux solo switch clicked (pressed and let go) from its place in main's inspector.
fn click(a: &mut Tangents) {
    let host = Some(a.aux_solo_host());
    let m = aux_switch(a, SwitchInput::Press, host.clone());
    send(a, m);
    let m = aux_switch(a, SwitchInput::Release, host);
    send(a, m);
}

/// Main made (the switch on and off again), the history cleared.
fn with_main() -> Tangents {
    let mut a = app();
    click(&mut a);
    click(&mut a);
    a.auto_close_now();
    a.studio.reset_history();
    a
}

fn solo(a: &Tangents) -> Target {
    a.aux_solo_target().expect("main's track")
}

#[test]
fn the_aux_solo_switchs_right_click_opens_its_move_menu_main_made_first() {
    let mut a = app();
    assert!(a.studio.main_track().is_none());
    let m = aux_switch(&a, SwitchInput::Context(spot()), Some(a.aux_solo_host()));
    send(&mut a, m);
    let menu = a.movement.menu.as_ref().expect("the move menu");
    assert_eq!(menu.targets, vec![Target { track: a.studio.main_track().unwrap().0, what: What::AuxSolo }]);
    assert!(!a.aux_solo_set(), "a right click switches nothing");
}

#[test]
fn pick_mode_connects_a_shape_to_the_aux_solo_switch() {
    let mut a = crate::app::xf_tests::canvas_app(vec![crate::app::xf_tests::line(&[(0.0, 0.0), (4.0, 2.0)])]);
    click(&mut a);
    click(&mut a);
    let _ = a.update(Message::Ctx(crate::app::context::CtxMsg::AddTarget(0)));
    click(&mut a);
    assert!(!a.aux_solo_set(), "picked, not switched");
    let rows = &a.projects.meta.matrix.rows;
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].targets[0].target, solo(&a));
}

#[test]
fn the_aux_solo_switch_is_one_undo_step_a_click_and_shows_a_row_driving_it() {
    let mut a = with_main();
    click(&mut a);
    assert!(a.aux_solo_set());
    assert_eq!(a.studio.engine.undo_history().len(), 1, "one step");
    assert!(a.read_shown(&solo(&a)).is_none(), "nothing drives it");
    let t = solo(&a);
    let mut id = 0;
    a.edit_matrix("curve", |m| id = m.add_curve());
    a.edit_matrix("connect", |m| {
        if let Some(c) = m.curve_mut(id) {
            c.strokes = vec![crate::model::shapes::Shape::new(0, vec![crate::model::shapes::Anchor::corner(crate::model::shapes::Pt::new(0.0, 0.0)), crate::model::shapes::Anchor::corner(crate::model::shapes::Pt::new(1.0, 0.0))])];
        }
        m.add_row(crate::model::matrix::Source::Curve { id }, vec![t.clone()]);
    });
    later(&mut a, 0.05);
    assert!(a.aux_solo_driven(), "driven: the switch shows it");
}

#[test]
fn the_aux_solo_switched_records_a_stepped_lane_under_its_heading() {
    // Stopped: the free clock moves on (a test's song does not).
    let mut a = with_main();
    for _ in 0..3 {
        click(&mut a);
        later(&mut a, 0.3);
    }
    later(&mut a, GRACE.as_secs_f64() + 0.05);
    let host = a.aux_solo_host();
    let l = a.auto.lane.as_ref().expect("the lane open");
    assert_eq!(l.row, host, "under the heading");
    assert_eq!(l.targets, vec![solo(&a)]);
    assert_eq!(l.cap.steps[0], 1, "a switch: one step");
    assert!(l.cap.points.iter().all(|p| p.1[0] == 0.0 || p.1[0] == 1.0), "whole steps: {:?}", l.cap.points);
    assert!(l.cap.points.iter().any(|p| p.1[0] == 0.0) && l.cap.points.iter().any(|p| p.1[0] == 1.0), "{:?} rest {:?}", l.cap.points, l.cap.rest);
    assert!(a.auto_slot_h(&host) > 0.0);
    assert!(a.aux_solo_set(), "switched three times: on");
    // Kept: a row in whole steps, the hand's clicks taken back.
    pick_and(&mut a, true);
    let rows = &a.projects.meta.matrix.rows;
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].targets[0].target, solo(&a));
    assert!(rows[0].cycle.is_some());
    assert!(matches!(a.resolve_target(&solo(&a)).unwrap().range, soundcraft_mix::ModRange::Steps { .. }), "the row's range in steps");
    assert!(kept_values(&a).iter().all(|v| *v == 0.0 || *v == 1.0), "{:?}", kept_values(&a));
    assert!(!a.aux_solo_set(), "its own setting as before");
    assert_eq!(a.studio.engine.undo_history().len(), 1, "one step: the take");
}

#[test]
fn a_discarded_aux_solo_lane_puts_it_back() {
    let mut a = with_main();
    play(&mut a);
    click(&mut a);
    later(&mut a, 0.4);
    click(&mut a);
    later(&mut a, 0.4);
    click(&mut a);
    later(&mut a, GRACE.as_secs_f64() + 0.05);
    assert!(a.aux_solo_set());
    assert_eq!(a.auto.lane.as_ref().map(|l| l.row.clone()), Some(a.aux_solo_host()), "playing: its lane too");
    pick_and(&mut a, false);
    assert!(!a.aux_solo_set());
    assert!(a.studio.engine.undo_history().is_empty() && a.projects.meta.matrix.rows.is_empty());
}

// ---- tg-synth's waves (segments) ----------------------------------------------------------

const CH: crate::model::mix::Channel = crate::model::mix::Channel::Inst(0);

fn osc_row(a: &Tangents) -> crate::app::autoauto::RowAt {
    use crate::app::hotspots::{RowKind, row_key};
    crate::app::autoauto::RowAt { key: row_key(&a.chan_key(CH), &RowKind::Osc), hot: false, ch: CH }
}

/// Oscillator 1's wave as the oscillators' row sends it: `input` (a pick carries its edit).
fn wave(a: &Tangents, input: super::BoundInput) -> Message {
    let axes = a.inst_axes(CH, &["osc1_wave"]);
    let apply = match input {
        super::BoundInput::Pick(i) => Some(Box::new(Message::Choice("osc1_wave", i as f32))),
        _ => None,
    };
    Message::InRow(osc_row(a), Box::new(Message::Bound(Box::new(super::BoundEvent { axes, input, host: None, apply }))))
}

fn wave_now(a: &Tangents) -> f32 {
    a.studio.param_of(a.studio.synth, "osc1_wave").unwrap()
}

fn wave_target(a: &Tangents) -> Target {
    a.inst_target(CH, "osc1_wave")
}

#[test]
fn a_waves_right_click_opens_its_move_menu_and_a_pick_is_one_undo_step() {
    let mut a = app();
    a.studio.reset_history();
    let m = wave(&a, super::BoundInput::Context(spot()));
    send(&mut a, m);
    assert_eq!(a.movement.menu.as_ref().expect("the move menu").targets, vec![wave_target(&a)]);
    assert_eq!(wave_now(&a), 0.0, "a right click picks nothing");
    let m = wave(&a, super::BoundInput::Pick(2));
    send(&mut a, m);
    assert_eq!(wave_now(&a), 2.0);
    assert_eq!(a.studio.engine.undo_history().len(), 1, "one step");
}

#[test]
fn pick_mode_connects_a_shape_to_a_wave_and_waits_for_no_release() {
    let mut a = crate::app::xf_tests::canvas_app(vec![crate::app::xf_tests::line(&[(0.0, 0.0), (4.0, 2.0)])]);
    let before = wave_now(&a);
    let _ = a.update(Message::Ctx(crate::app::context::CtxMsg::AddTarget(0)));
    let m = wave(&a, super::BoundInput::Pick(3));
    send(&mut a, m);
    assert_eq!(wave_now(&a), before, "picked, not changed");
    assert!(!a.swallow_pending(), "a click: nothing to wait for");
    let rows = &a.projects.meta.matrix.rows;
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].targets[0].target, wave_target(&a));
}

/// Waves picked one after the other (a moment between), the grace run out.
fn picks(a: &mut Tangents, of: &[usize]) {
    for i in of {
        let m = wave(a, super::BoundInput::Pick(*i));
        send(a, m);
        later(a, 0.3);
    }
    later(a, GRACE.as_secs_f64() + 0.05);
}

#[test]
fn waves_picked_record_a_stepped_lane_under_the_oscillators_and_a_kept_loop_steps_through_them() {
    let mut a = app();
    a.studio.reset_history();
    picks(&mut a, &[1, 3, 2]);
    let l = a.auto.lane.as_ref().expect("the lane open");
    assert_eq!(l.row, osc_row(&a), "under the oscillators' row");
    assert_eq!(l.cap.steps[0], 3, "four waves: three steps");
    let whole = |v: f64| ((v * 3.0) - (v * 3.0).round()).abs() < 1e-4;
    assert!(l.cap.points.iter().all(|p| whole(f64::from(p.1[0]))), "{:?}", l.cap.points);
    assert_eq!(a.studio.engine.undo_history().len(), 3, "a step a pick");
    // A pick on the lane loops it: the waves show the one it sounds as.
    send(&mut a, Message::Auto(AutoMsg::Lane(LaneInput::Pick { a: 0.0, b: 4.0, bars: false })));
    later(&mut a, 0.1);
    let shown = a.driven_step(&a.inst_axes(CH, &["osc1_wave"]));
    assert!(shown.is_some_and(|k| k <= 3), "driven: {shown:?}");
    send(&mut a, Message::Auto(AutoMsg::Keep));
    let rows = &a.projects.meta.matrix.rows;
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].targets[0].target, wave_target(&a));
    assert!(kept_values(&a).iter().all(|v| whole(*v)), "whole steps: {:?}", kept_values(&a));
    assert_eq!(wave_now(&a), 0.0, "its own setting as before");
    assert_eq!(a.studio.engine.undo_history().len(), 1, "one step: the take");
}

#[test]
fn a_discarded_wave_lane_puts_the_wave_back() {
    let mut a = app();
    play(&mut a);
    a.studio.reset_history();
    picks(&mut a, &[2, 1]);
    assert_eq!(a.auto.lane.as_ref().map(|l| l.row.clone()), Some(osc_row(&a)), "playing: its lane too");
    pick_and(&mut a, false);
    assert_eq!(wave_now(&a), 0.0);
    assert!(a.studio.engine.undo_history().is_empty() && a.projects.meta.matrix.rows.is_empty());
}

// ---- tg-synth's voice switch (poly | mono) -------------------------------------------------

/// The voice switch as the oscillators' row sends it: `input` (a pick carries its edit).
fn voice(a: &Tangents, input: super::BoundInput) -> Message {
    let axes = a.inst_axes(CH, &["voice"]);
    let apply = match input {
        super::BoundInput::Pick(i) => Some(Box::new(Message::Choice("voice", i as f32))),
        _ => None,
    };
    Message::InRow(osc_row(a), Box::new(Message::Bound(Box::new(super::BoundEvent { axes, input, host: None, apply }))))
}

fn voice_now(a: &Tangents) -> f32 {
    a.studio.param_of(a.studio.synth, "voice").unwrap()
}

#[test]
fn the_voice_switch_is_a_stepped_bound_target_its_right_click_the_move_menu() {
    let mut a = app();
    a.studio.reset_history();
    let t = a.inst_target(CH, "voice");
    assert_eq!(a.target_steps(&t), 1, "two options: one step");
    assert_eq!(voice_now(&a), 0.0, "poly by default");
    let m = voice(&a, super::BoundInput::Context(spot()));
    send(&mut a, m);
    assert_eq!(a.movement.menu.as_ref().expect("the move menu").targets, vec![t]);
    assert_eq!(voice_now(&a), 0.0, "a right click switches nothing");
    a.movement.menu = None;
    let m = voice(&a, super::BoundInput::Pick(1));
    send(&mut a, m);
    assert_eq!(voice_now(&a), 1.0, "mono");
    assert_eq!(a.studio.engine.undo_history().len(), 1, "one step");
}

#[test]
fn the_voice_switched_records_a_stepped_lane_under_the_oscillators_and_keeps_one() {
    let mut a = app();
    a.studio.reset_history();
    for i in [1, 0, 1] {
        let m = voice(&a, super::BoundInput::Pick(i));
        send(&mut a, m);
        later(&mut a, 0.3);
    }
    later(&mut a, GRACE.as_secs_f64() + 0.05);
    let l = a.auto.lane.as_ref().expect("the lane open");
    assert_eq!(l.row, osc_row(&a), "under the oscillators");
    assert_eq!(l.cap.steps[0], 1, "a switch: one step");
    assert!(l.cap.points.iter().all(|p| p.1[0] == 0.0 || p.1[0] == 1.0), "whole steps: {:?}", l.cap.points);
    pick_and(&mut a, true);
    let rows = &a.projects.meta.matrix.rows;
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].targets[0].target, a.inst_target(CH, "voice"));
    assert!(kept_values(&a).iter().all(|v| *v == 0.0 || *v == 1.0), "{:?}", kept_values(&a));
    assert_eq!(voice_now(&a), 0.0, "its own setting as before");
}

#[test]
fn pick_mode_connects_a_shape_to_the_voice_switch() {
    let mut a = crate::app::xf_tests::canvas_app(vec![crate::app::xf_tests::line(&[(0.0, 0.0), (4.0, 2.0)])]);
    let _ = a.update(Message::Ctx(crate::app::context::CtxMsg::AddTarget(0)));
    let m = voice(&a, super::BoundInput::Pick(1));
    send(&mut a, m);
    assert_eq!(voice_now(&a), 0.0, "picked, not switched");
    assert_eq!(a.projects.meta.matrix.rows[0].targets[0].target, a.inst_target(CH, "voice"));
}

#[test]
fn the_voice_is_saved_and_an_old_project_opens_poly() {
    use crate::studio::Studio;
    let mut s = Studio::new().unwrap();
    let dir = crate::tempdir::TempDir::new("tangents-voice");
    let path = dir.join("session.scraft");
    s.save(&path).unwrap();
    let old = Studio::open(&path).unwrap();
    let stored = |s: &Studio| s.engine.session().track(s.synth).and_then(|t| t.instrument.as_ref()).map(|i| i.params.contains_key("voice"));
    assert_eq!(stored(&old), Some(false), "a project from before the switch has none");
    assert_eq!(old.param("voice"), Some(0.0), "and plays poly");
    s.action("voice", |s, k| s.set_param(k, "voice", 1.0)).unwrap();
    s.save(&path).unwrap();
    let o = Studio::open(&path).unwrap();
    assert_eq!(o.param("voice"), Some(1.0), "mono reopens mono");
    let _ = std::fs::remove_dir_all(dir);
}

// ---- the effects' toggles and choices ---------------------------------------------------

use crate::app::mixer::MixMsg;
use crate::model::mix::Channel;

/// An effect's stepped control: its plugin, its parameter, how many options, its edit.
struct FxCase {
    plugin: &'static str,
    id: &'static str,
    options: u32,
    apply: fn(Channel, usize, usize) -> Message,
}

fn cases() -> Vec<FxCase> {
    use soundcraft_dsp::plugins::{basics::BASICS_INFO, duck::DUCK_INFO, dub::DUB_INFO, stack::STACK_INFO};
    vec![
        FxCase { plugin: BASICS_INFO.id, id: "auto_makeup", options: 2, apply: |c, s, i| crate::app::basics::set(c, s, "auto_makeup", i as f32) },
        FxCase { plugin: BASICS_INFO.id, id: "mod_type", options: 3, apply: |c, s, i| crate::app::basics::set(c, s, "mod_type", i as f32) },
        FxCase { plugin: STACK_INFO.id, id: "cab", options: 4, apply: |c, s, i| Message::Mix(MixMsg::StackSet(c, s, "cab", i as f32)) },
        FxCase { plugin: STACK_INFO.id, id: "feedback", options: 2, apply: |c, s, i| Message::Mix(MixMsg::StackSet(c, s, "feedback", i as f32)) },
        FxCase { plugin: STACK_INFO.id, id: "wah", options: 2, apply: |c, s, i| Message::Mix(MixMsg::StackSet(c, s, "wah", i as f32)) },
        FxCase { plugin: STACK_INFO.id, id: "fuzz", options: 2, apply: |c, s, i| Message::Mix(MixMsg::StackSet(c, s, "fuzz", i as f32)) },
        FxCase { plugin: STACK_INFO.id, id: "order", options: 2, apply: |c, s, i| Message::Mix(MixMsg::StackSet(c, s, "order", i as f32)) },
        FxCase { plugin: STACK_INFO.id, id: "wah_mode", options: 4, apply: |c, s, i| Message::Mix(MixMsg::StackSet(c, s, "wah_mode", i as f32)) },
        FxCase { plugin: STACK_INFO.id, id: "wah_range", options: 2, apply: |c, s, i| Message::Mix(MixMsg::StackSet(c, s, "wah_range", i as f32)) },
        FxCase { plugin: STACK_INFO.id, id: "wah_sweep", options: 2, apply: |c, s, i| Message::Mix(MixMsg::StackSet(c, s, "wah_sweep", i as f32)) },
        FxCase { plugin: STACK_INFO.id, id: "wah_boost", options: 2, apply: |c, s, i| Message::Mix(MixMsg::StackSet(c, s, "wah_boost", i as f32)) },
        FxCase { plugin: DUB_INFO.id, id: "mode", options: soundcraft_dsp::plugins::dub::MODES.len() as u32, apply: |c, s, i| Message::Mix(MixMsg::DubSet(c, s, "mode", i as f32)) },
        FxCase { plugin: DUB_INFO.id, id: "sync", options: 2, apply: |c, s, i| Message::Mix(MixMsg::DubSet(c, s, "sync", i as f32)) },
        FxCase { plugin: DUB_INFO.id, id: "hold", options: 2, apply: |c, s, i| Message::Mix(MixMsg::DubSet(c, s, "hold", i as f32)) },
        FxCase { plugin: DUCK_INFO.id, id: "sync", options: 2, apply: |c, s, i| Message::Mix(MixMsg::DuckSet(c, s, "sync", i as f32)) },
    ]
}

/// The case's effect on the synth, inspected: its slot.
fn add_fx(a: &mut Tangents, plugin: &str) -> usize {
    send(a, Message::Mix(MixMsg::Tab(CH)));
    send(a, Message::Mix(MixMsg::AddFx(plugin.into())));
    a.studio.effects(CH).iter().find(|f| f.plugin == plugin).expect("added").slot
}

/// The case's control as its effect's row sends it: `input` (a pick carries its edit).
fn fx_msg(a: &Tangents, c: &FxCase, slot: usize, input: super::BoundInput) -> Message {
    use crate::app::hotspots::{RowKind, row_key};
    let axes = a.fx_axes(CH, slot, &[c.id]);
    let apply = match input {
        super::BoundInput::Pick(i) => Some(Box::new((c.apply)(CH, slot, i))),
        _ => None,
    };
    let row = crate::app::autoauto::RowAt { key: row_key(&a.chan_key(CH), &RowKind::Fx(slot, c.plugin.to_string())), hot: false, ch: CH };
    Message::InRow(row, Box::new(Message::Bound(Box::new(super::BoundEvent { axes, input, host: None, apply }))))
}

/// The case's parameter as a travel (0 … 1).
fn fx_travel(a: &Tangents, c: &FxCase, slot: usize) -> f32 {
    a.target_travel(&a.fx_target(CH, slot, c.id).unwrap()).unwrap()
}

#[test]
fn each_effects_toggle_and_choice_is_a_bound_control_with_a_stepped_lane() {
    for c in cases() {
        let what = format!("{} {}", c.plugin, c.id);
        let mut a = app();
        let slot = add_fx(&mut a, c.plugin);
        a.auto_close_now();
        a.studio.reset_history();
        let target = a.fx_target(CH, slot, c.id).unwrap();
        assert_eq!(a.target_steps(&target), c.options - 1, "{what}: its steps");
        // The move menu.
        let m = fx_msg(&a, &c, slot, super::BoundInput::Context(spot()));
        send(&mut a, m);
        assert_eq!(a.movement.menu.as_ref().map(|m| m.targets.clone()), Some(vec![target.clone()]), "{what}: its menu");
        a.movement.menu = None;
        // Picked through: one step each, a stepped lane under its row.
        let before = fx_travel(&a, &c, slot);
        let n = c.options as usize;
        // From the option it is on: each pick a change.
        let cur = (f64::from(before) * f64::from(c.options - 1)).round() as usize;
        let seq: Vec<usize> = (1..=3).map(|k| (cur + k) % n).collect();
        for (k, i) in seq.iter().enumerate() {
            let m = fx_msg(&a, &c, slot, super::BoundInput::Pick(*i));
            send(&mut a, m);
            assert_eq!(a.studio.engine.undo_history().len(), k + 1, "{what}: a step a pick");
            later(&mut a, 0.3);
        }
        later(&mut a, GRACE.as_secs_f64() + 0.05);
        let l = a.auto.lane.as_ref().unwrap_or_else(|| panic!("{what}: its lane"));
        assert!(l.row.key.contains(c.plugin), "{what}: under its row");
        assert_eq!(l.cap.steps[0], c.options - 1, "{what}");
        let k = f64::from(c.options - 1);
        let whole = |v: f64| ((v * k) - (v * k).round()).abs() < 1e-4;
        assert!(l.cap.points.iter().all(|p| whole(f64::from(p.1[0]))), "{what}: {:?}", l.cap.points);
        // Kept: a row in whole steps; its own setting back.
        pick_and(&mut a, true);
        let rows = &a.projects.meta.matrix.rows;
        assert_eq!(rows.len(), 1, "{what}");
        assert_eq!(rows[0].targets[0].target, target, "{what}");
        assert!(kept_values(&a).iter().all(|v| whole(*v)), "{what}: {:?}", kept_values(&a));
        assert_eq!(fx_travel(&a, &c, slot), before, "{what}: its own setting as before");
        assert_eq!(a.studio.engine.undo_history().len(), 1, "{what}: one step: the take: {:?}", a.studio.engine.undo_history());
    }
}

#[test]
fn pick_mode_connects_a_shape_to_an_effects_choice_and_a_discarded_lane_puts_it_back() {
    let c = &cases()[2];
    let mut a = crate::app::xf_tests::canvas_app(vec![crate::app::xf_tests::line(&[(0.0, 0.0), (4.0, 2.0)])]);
    let slot = add_fx(&mut a, c.plugin);
    let before = fx_travel(&a, c, slot);
    let _ = a.update(Message::Ctx(crate::app::context::CtxMsg::AddTarget(0)));
    let m = fx_msg(&a, c, slot, super::BoundInput::Pick(2));
    send(&mut a, m);
    assert_eq!(fx_travel(&a, c, slot), before, "picked, not changed");
    assert_eq!(a.projects.meta.matrix.rows[0].targets[0].target, a.fx_target(CH, slot, c.id).unwrap());
    // Discarded: back where it was.
    let mut a = app();
    let slot = add_fx(&mut a, c.plugin);
    a.auto_close_now();
    a.studio.reset_history();
    for i in [2, 3] {
        let m = fx_msg(&a, c, slot, super::BoundInput::Pick(i));
        send(&mut a, m);
        later(&mut a, 0.3);
    }
    later(&mut a, GRACE.as_secs_f64() + 0.05);
    pick_and(&mut a, false);
    assert_eq!(fx_travel(&a, c, slot), before);
    assert!(a.studio.engine.undo_history().is_empty());
}

// ---- the physics settings (a tangent's, a row's transformer's) ----------------------------

use crate::ui::knob::KnobInput;
use soundcraft_mix::physics::Param;

/// A line with a tangent off its notes (its settings a target), selected: (app, tangent).
fn with_tangent() -> (Tangents, u64) {
    let mut a = crate::app::xf_tests::canvas_app(vec![crate::app::xf_tests::line(&[(0.0, 0.0), (4.0, 2.0)])]);
    a.auto.available = true;
    a.view.shape_sel = vec![0];
    send(&mut a, Message::Phys(crate::app::physics::PhysMsg::Add));
    let id = a.canvas.shapes[0].tangents[0].id;
    send(&mut a, Message::Phys(crate::app::physics::PhysMsg::Notes(id)));
    assert!(!a.canvas.shapes[0].tangents[0].notes);
    a.auto_close_now();
    a.studio.reset_history();
    (a, id)
}

/// The shape panel's slider on setting `p` of `owner`: `input`.
fn phys_knob(a: &Tangents, owner: u64, p: Param, input: KnobInput) -> Message {
    let axes = Tangents::physics_axes(owner, p);
    Message::Bound(Box::new(super::BoundEvent { axes, input: super::BoundInput::Knob(input), host: Some(a.shape_panel_host()), apply: None }))
}

fn inertia(a: &Tangents) -> f32 {
    a.canvas.shapes[0].tangents[0].settings.inertia
}

/// The inertia slider pulled up, held, pushed further, let go; the grace runs out.
fn phys_gesture(a: &mut Tangents, owner: u64) {
    for (input, wait) in [
        (KnobInput::Begin, 0.0),
        (KnobInput::Drag { dy: -40.0, fine: false }, 0.5),
        (KnobInput::Drag { dy: -40.0, fine: false }, 0.25),
        (KnobInput::End, 0.0),
    ] {
        let m = phys_knob(a, owner, Param::Inertia, input);
        send(a, m);
        if wait > 0.0 {
            later(a, wait);
        }
    }
    later(a, GRACE.as_secs_f64() + 0.05);
}

#[test]
fn a_physics_slider_drag_is_one_undo_step_its_reset_and_wheel_too() {
    let (mut a, id) = with_tangent();
    let before = inertia(&a);
    for input in [KnobInput::Begin, KnobInput::Drag { dy: -30.0, fine: false }, KnobInput::Drag { dy: -30.0, fine: false }, KnobInput::End] {
        let m = phys_knob(&a, id, Param::Inertia, input);
        send(&mut a, m);
    }
    assert!(inertia(&a) > before + 0.05, "moved: {}", inertia(&a));
    let one = a.studio.engine.undo_history().len();
    assert_eq!(one, 1, "one step: {:?}", a.studio.engine.undo_history());
    let m = phys_knob(&a, id, Param::Inertia, KnobInput::Reset);
    send(&mut a, m);
    assert_eq!(inertia(&a), Param::Inertia.default_value());
    let m = phys_knob(&a, id, Param::Inertia, KnobInput::Step { dir: 5, fine: false });
    send(&mut a, m);
    assert!(inertia(&a) > Param::Inertia.default_value());
    assert_eq!(a.studio.engine.undo_history().len(), 3, "a step each");
    // Its right click: the move menu on the setting.
    let m = phys_knob(&a, id, Param::Inertia, KnobInput::Context(spot()));
    send(&mut a, m);
    assert_eq!(a.movement.menu.as_ref().map(|m| m.targets.clone()), Some(Tangents::physics_axes(id, Param::Inertia).concat()));
}

#[test]
fn a_physics_slider_moved_opens_its_lane_a_loop_tried_is_solved_again_throttled_and_kept() {
    let (mut a, id) = with_tangent();
    let before = inertia(&a);
    phys_gesture(&mut a, id);
    let l = a.auto.lane.as_ref().expect("the lane open");
    assert_eq!(l.row, a.shape_panel_host(), "under the shape's panel");
    assert_eq!(l.cap.steps[0], 0, "continuous");
    // A loop tried: the slider shows it, the paths are solved again with it.
    send(&mut a, Message::Auto(AutoMsg::Lane(LaneInput::Pick { a: 0.0, b: 2.0, bars: false })));
    later(&mut a, 0.1);
    let b = a.binding(Tangents::physics_axes(id, Param::Inertia), "", None).unwrap();
    assert_eq!(b.axes[0].drive, crate::model::binding::Drive::Preview, "driven: the loop");
    assert!(b.axes[0].set_mark().is_some(), "its own setting marked");
    let base = a.physics_settings(id).unwrap();
    assert!(a.physics_drive(id, base, 1.0, 8, 0).is_some(), "the loop drives the ball");
    let first = a.phys.rebaked.expect("solved again for the loop");
    // Within the throttle: not again, even if the loop moved.
    if let Some((_, c)) = a.matrix.preview.first() {
        c.store(0.99f32.to_bits(), std::sync::atomic::Ordering::Relaxed);
    }
    a.physics_tick();
    if first.elapsed() < crate::app::physics::REBAKE {
        assert_eq!(a.phys.rebaked, Some(first), "throttled");
    }
    // Kept: a row on the setting, its own value back.
    send(&mut a, Message::Auto(AutoMsg::Keep));
    let rows = &a.projects.meta.matrix.rows;
    let t = Tangents::physics_axes(id, Param::Inertia).concat();
    assert!(rows.iter().any(|r| r.targets.iter().any(|l| l.target == t[0]) && r.cycle.is_some()), "{rows:?}");
    assert_eq!(inertia(&a), before, "its own setting as before");
    assert!(a.physics_shown(id, Param::Inertia.index()).is_some(), "rows drive it: the slider shows it");
}

#[test]
fn a_discarded_physics_lane_puts_the_setting_back() {
    let (mut a, id) = with_tangent();
    let before = inertia(&a);
    phys_gesture(&mut a, id);
    assert_ne!(inertia(&a), before);
    pick_and(&mut a, false);
    assert_eq!(inertia(&a), before);
    assert!(a.studio.engine.undo_history().is_empty());
}
