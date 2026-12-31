//! A contraption's sensors in the app: a reading aimed takes the next control as its target, a
//! row of its own that the engine keeps the value of; the row says when its sensor is off or
//! its device gone, follows its effect to another slot, and goes with it; what a knock does to
//! the sheet in the view is what the sensor reads.

use super::*;
use crate::app::chords::ChordMsg;
use crate::app::context::CtxMsg;
use crate::app::contraption::ConMsg;
use crate::app::devices;
use crate::app::inst_switch::{InstMsg, Pos};
use crate::app::mixer::MixMsg;
use crate::model::matrix::What;
use crate::model::mix::Channel;
use crate::ui::contraption3d::Hand;
use crate::ui::contraption3d::sim::{Feel, Sim};
use soundcraft_dsp::plugins::contraption::sway::Sway;
use soundcraft_dsp::plugins::contraption::{Sensor, Spot};
use soundcraft_dsp::plugins::workshop::WORKSHOP_ID;

const CH: Channel = Channel::Inst(0);

/// The first instrument plays `plugin`, or has it as an effect; `sensors` of its sensors are on.
fn put(a: &mut Tangents, plugin: &str, insert: bool, sensors: usize) -> Seat {
    let _ = a.update(Message::Mix(MixMsg::Tab(CH)));
    let seat = if insert {
        let _ = a.update(Message::Mix(MixMsg::AddFx(plugin.into())));
        Seat { ch: CH, slot: a.studio.effects(CH).last().map(|f| f.slot) }
    } else {
        let t = a.studio.synth;
        let _ = a.update(Message::Inst(InstMsg::Pick(t.0, if plugin == PLATE_ID { Pos::Plate } else { Pos::Workshop })));
        Seat { ch: CH, slot: None }
    };
    if plugin == PLATE_ID {
        let _ = a.update(Message::Contraption(ConMsg::Choose(seat, "sensors", sensors as f32)));
    } else {
        for (n, id) in ["sensor1_on", "sensor2_on"].into_iter().enumerate() {
            let _ = a.update(Message::Contraption(ConMsg::Choose(seat, id, if n < sensors { 1.0 } else { 0.0 })));
        }
    }
    seat
}

fn app(plugin: &str, insert: bool, sensors: usize) -> (Tangents, Seat) {
    let mut a = crate::app::roll::tests_support::app();
    let seat = put(&mut a, plugin, insert, sensors);
    (a, seat)
}

/// Reading `read` of sensor `sensor` aimed at parameter `param` of the device itself: the row's id.
fn aimed(a: &mut Tangents, seat: Seat, sensor: usize, read: usize, param: &str) -> u64 {
    let _ = a.update(Message::Contraption(ConMsg::SensorAim(seat, sensor, read)));
    assert!(a.sensor_aimed().is_some(), "aiming");
    let targets = a.con_axes(seat, &[param]).into_iter().flatten().collect();
    let _ = a.update(Message::Ctx(CtxMsg::Connect(NO_SHAPE, targets)));
    a.projects.meta.matrix.rows.last().map(|r| r.id).unwrap()
}

#[test]
fn a_reading_aimed_takes_the_next_control_as_its_target() {
    for (plugin, insert) in [(PLATE_ID, false), (PLATE_ID, true), (WORKSHOP_ID, false)] {
        let (mut a, seat) = app(plugin, insert, 2);
        let undo = a.studio.engine.undo_history().len();
        let _ = a.update(Message::Contraption(ConMsg::SensorAim(seat, 1, 2)));
        assert_eq!(a.ctx.picking, Some(NO_SHAPE), "{plugin}: pick mode");
        assert!(a.pick_hint().is_some() && a.sensor_hint().is_some_and(|h| h.contains("sensor 2 · tilt y")), "{plugin}: its hint says which");
        // A click on a chord: taken as the target, not chosen.
        let _ = a.update(Message::Chords(ChordMsg::Pick(Some((4, crate::model::chords::Kind::Triad)))));
        assert!(a.ctx.picking.is_none() && a.sensor_aimed().is_none(), "{plugin}: pick mode ends");
        let row = a.projects.meta.matrix.rows.last().unwrap().clone();
        assert_eq!(row.source, Source::Control { control: a.sensor_control(seat, 1, 2).unwrap() }, "{plugin}");
        assert_eq!(row.targets[0].target, Target { track: 0, what: What::Chord }, "{plugin}");
        assert!(!a.matrix_open(), "{plugin}: the matrix window stays away");
        assert_eq!(a.studio.engine.undo_history().len(), undo + 1, "{plugin}: one step");
        assert_eq!(a.sensor_rows(seat, 1).len(), 1, "{plugin}: listed under its sensor");
        assert!(a.sensor_rows(seat, 0).is_empty(), "{plugin}: and not under the other");
        // The same icon again leaves pick mode; escape does too.
        let _ = a.update(Message::Contraption(ConMsg::SensorAim(seat, 0, 0)));
        let _ = a.update(Message::Contraption(ConMsg::SensorAim(seat, 0, 0)));
        assert!(a.ctx.picking.is_none(), "{plugin}: clicked again, out of it");
        let _ = a.update(Message::Contraption(ConMsg::SensorAim(seat, 0, 0)));
        let _ = a.update(Message::Escape);
        assert!(a.ctx.picking.is_none() && a.sensor_aimed().is_none(), "{plugin}: escape cancels");
        assert_eq!(a.projects.meta.matrix.rows.len(), 1, "{plugin}: nothing more was connected");
        // Saved and read back with the project's file.
        let text = serde_json::to_string(&a.projects.meta).unwrap();
        let back: crate::model::project::ProjectFile = serde_json::from_str(&text).unwrap();
        assert_eq!(back.matrix, a.projects.meta.matrix, "{plugin}");
    }
}

#[test]
fn the_engine_is_given_the_rows_cell_and_only_while_the_sensor_is_there() {
    let (mut a, seat) = app(PLATE_ID, true, 1);
    let row = aimed(&mut a, seat, 0, 0, "size");
    let source = a.projects.meta.matrix.rows[0].source.clone();
    assert_eq!(a.source_status(&source), None);
    assert!(a.source_label(&source).ends_with("sensor 1 · height"), "{}", a.source_label(&source));
    let sensors = a.matrix.table.as_ref().unwrap().sensors().to_vec();
    assert_eq!(sensors.len(), 1);
    assert_eq!((sensors[0].track, sensors[0].slot, sensors[0].sensor, sensors[0].read), (a.studio.synth, seat.slot.unwrap(), 0, 0));
    assert!(std::sync::Arc::ptr_eq(&sensors[0].cell, &a.ctl.cells[&row]), "the row's own cell");
    assert!(
        a.matrix_built().conns.iter().any(|c| c.live.as_ref().is_some_and(|l| std::sync::Arc::ptr_eq(l, &sensors[0].cell))),
        "which its target follows"
    );
    assert!(a.studio.engine.modulation.is_some(), "the engine has the table");
    // A physics transformer on the row goes to the engine with it (no thread serves a sensor),
    // in beats at the project's tempo; taken off the row, off the table.
    assert_eq!(sensors[0].physics, None);
    let heavy = crate::model::physics::Settings { inertia: 0.8, ..Default::default() };
    a.edit_matrix("heavy", |m| m.row_mut(row).unwrap().set_physics(Some(heavy)));
    let bps = (a.studio.bpm() / 60.0) as f32;
    assert_eq!(a.matrix.table.as_ref().unwrap().sensors()[0].physics, Some((heavy.physics(), bps)));
    a.edit_matrix("light", |m| m.row_mut(row).unwrap().set_physics(None));
    assert_eq!(a.matrix.table.as_ref().unwrap().sensors()[0].physics, None);
    // The matrix window's picker offers the sensor's three readings, and no more.
    let offered = |a: &Tangents| a.source_items().into_iter().filter(|i| i.group == "controllers · sensors").count();
    assert_eq!(offered(&a), 3);
    assert!(a.source_items().iter().any(|i| i.pick == SourcePick::Is(source.clone())), "this one among them");
    // Switched off: the row says so and nothing reads it.
    let _ = a.update(Message::Contraption(ConMsg::Choose(seat, "sensors", 0.0)));
    assert_eq!(a.source_status(&source), Some("the sensor is switched off"));
    assert!(a.matrix.table.as_ref().unwrap().sensors().is_empty());
    assert_eq!(offered(&a), 0, "nor is it offered");
    let _ = a.update(Message::Contraption(ConMsg::Choose(seat, "sensors", 1.0)));
    assert_eq!(a.matrix.table.as_ref().unwrap().sensors().len(), 1, "and on again");
}

#[test]
fn a_row_follows_its_effect_to_another_slot_and_goes_with_it() {
    let mut m = crate::model::matrix::Matrix::default();
    let slot = |slot: u8| Slot::Insert { slot, plugin: PLATE_ID.into() };
    let on = |slot: Slot| Source::Control { control: Control::Sensor { track: 7, slot, sensor: 0, read: 1 } };
    let pan = Target { track: 3, what: What::Pan };
    m.add_row(on(slot(0)), vec![pan.clone()]);
    m.add_row(on(Slot::Instrument), vec![pan.clone()]);
    m.add_row(Source::Control { control: Control::Sensor { track: 8, slot: slot(0), sensor: 0, read: 1 } }, vec![pan]);
    assert!(m.follow_inserts(7, &[2, 0, 1]), "moved");
    assert_eq!(m.rows[0].source, on(slot(2)), "with its effect");
    assert_eq!(m.rows[1].source, on(Slot::Instrument), "an instrument's stays");
    assert_eq!(m.rows[2].source.sensor(), Some((8, &slot(0))), "another track's stays");
    m.drop_insert(7, 2);
    assert_eq!(m.rows.len(), 2, "its effect gone, the row is");
    assert!(m.rows.iter().all(|r| r.source != on(slot(2))));
}

/// The row of a device that is no longer there says so, and the engine is not asked to read it.
#[test]
fn a_row_whose_device_is_gone_says_so() {
    let (mut a, seat) = app(PLATE_ID, false, 1);
    aimed(&mut a, seat, 0, 1, "size");
    let source = a.projects.meta.matrix.rows[0].source.clone();
    let t = a.studio.synth;
    let _ = a.update(Message::Inst(InstMsg::Pick(t.0, Pos::Synth)));
    assert_eq!(a.source_status(&source), Some("sensor gone"), "no contraption plays there now");
    assert!(a.matrix.table.as_ref().is_none_or(|t| t.sensors().is_empty()));
}

/// A knock moves the sheet in the view and under the sensor alike: the same swings at the same
/// rates (the view steps by frames, the device by samples).
#[test]
fn the_sensor_reads_what_the_view_shows() {
    let (a, seat) = app(PLATE_ID, false, 0);
    let (_, mut c) = a.con_now(seat).unwrap();
    c.sensors[0] = Sensor { at: Spot { body: Some(0), x: 0.8, y: 0.3 }, smooth: 0.0, scale: 1.0 };
    let feel = Feel::of(&c);
    let (mut sim, mut sway) = (Sim::default(), Sway::new());
    let rate = 48_000.0;
    sway.set(&c, rate);
    sim.knock(&feel, 0, [0.3, 0.7], 0.8);
    sway.knock(0, [0.3, 0.7], 0.8);
    let mut far = 0.0f32;
    for _ in 0..40 {
        // A fortieth of a second at a time, the view in steps of a few hundred to a second.
        for _ in 0..8 {
            sim.advance(1.0 / 320.0, &feel);
        }
        sway.run(1200, None);
        let (seen, read) = (&sim.bodies[0], &sway.bodies()[0]);
        let pairs = [
            (seen.lift.at, read.lift.at),
            (seen.tilt[0].at, read.tilt[0].at),
            (seen.tilt[1].at, read.tilt[1].at),
            (seen.bumps[0].at, read.bumps[0].at),
        ];
        for (s, r) in pairs {
            assert!((s - r).abs() < 0.03 + 0.1 * r.abs(), "the view at {s}, the sensor's at {r}");
            far = far.max(r.abs());
        }
    }
    assert!(far > 0.05, "and it moved: {far}");
}

/// Played: a knock on the sheet moves the reading away from its rest, the target with it, and
/// both come back.
#[test]
fn a_knock_moves_the_reading_and_it_comes_back_to_rest() {
    let (mut a, mut d) = devices::driven(|| Tangents::boot(None));
    let seat = put(&mut a, PLATE_ID, false, 1);
    let row = aimed(&mut a, seat, 0, 0, "level");
    let mut run = |a: &mut Tangents, secs: f32| {
        let mut far = 0.0f32;
        for _ in 0..(secs * 48_000.0 / 512.0) as usize {
            d.render(512);
            far = far.max((a.live_value(row).unwrap() - 0.5).abs());
        }
        far
    };
    assert_eq!(run(&mut a, 0.2), 0.0, "at rest it reads the middle");
    let _ = a.update(Message::Contraption(ConMsg::Hand(Hand::Knock { body: 0, at: [0.3, 0.6], strength: 1.0 })));
    let far = run(&mut a, 0.6);
    assert!(far > 0.02, "knocked, it reads the sway: {far}");
    run(&mut a, 20.0);
    assert_eq!(run(&mut a, 0.2), 0.0, "and it comes to rest in the middle again");
}
