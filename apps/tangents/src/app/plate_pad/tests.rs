//! With a fake gamepad (`controls::pads::FakePads`, served by hand): no real controller here.

use super::*;
use crate::app::devices;
use crate::app::inst_switch::{InstMsg, Pos};
use crate::app::mixer::MixMsg;
use crate::app::movement::PadRec;
use crate::app::pad_map::PadMapMsg;
use crate::controls::pads::{FakePads, PadEvent, PadInfo};
use crate::model::matrix::{Row, Source};
use crate::model::mix::Channel;
use soundcraft_dsp::plugins::plate::PLATE_ID;
use soundcraft_playback::Driver;

const PAD: &str = "DualSense Wireless Controller";
const CH: Channel = Channel::Inst(0);
/// What the sticks and triggers move, of [`MOVED`].
const PUSHED: [&str; 5] = [MOVED[0], MOVED[1], MOVED[2], MOVED[3], SIZE];

struct Rig {
    a: Tangents,
    seat: Seat,
    now: Instant,
}

impl Rig {
    /// A tg-plate with both exciters, an insert or the track's instrument, holding a connected pad.
    fn new(mut a: Tangents, insert: bool) -> Rig {
        let _ = a.update(Message::Mix(MixMsg::Tab(CH)));
        let slot = if insert {
            let _ = a.update(Message::Mix(MixMsg::AddFx(PLATE_ID.into())));
            a.studio.effects(CH).last().map(|f| f.slot)
        } else {
            let t = a.studio.synth;
            let _ = a.update(Message::Inst(InstMsg::Pick(t.0, Pos::Plate)));
            None
        };
        let mut r = Rig { a, seat: Seat { ch: CH, slot }, now: Instant::now() };
        let _ = r.a.update(Message::Contraption(ConMsg::Choose(r.seat, "exciters", 1.0)));
        r.connect();
        r.icon();
        r.tick();
        r
    }

    fn icon(&mut self) {
        let _ = self.a.update(Message::PadMap(PadMapMsg::Toggle(CH, self.seat.slot.unwrap_or(INST_SLOT))));
    }

    fn connect(&mut self) {
        let button = PadButton::ALL.to_vec();
        let info = PadInfo { name: PAD.into(), sticks: Vec::new(), triggers: Vec::new(), buttons: button, extra: Vec::new(), backend: "fake" };
        self.send(vec![PadEvent::Connected(info)]);
    }

    fn tick(&mut self) {
        self.now += Duration::from_millis(16);
        let _ = self.a.update(Message::Tick(self.now));
    }

    /// Events from the pad, served as the controls thread would, then a tick of the window.
    fn send(&mut self, events: Vec<PadEvent>) {
        let mut fake = FakePads { queue: events, connected: Vec::new() };
        self.a.ctl.controls.step(0.01, Some(&mut fake));
        self.tick();
    }

    /// The left stick, the right one (each across and up) and the triggers (left, right) held so for
    /// `n` ticks.
    fn hold(&mut self, left: [f32; 2], right: [f32; 2], triggers: [f32; 2], n: usize) {
        let mut events = Vec::new();
        for (side, xy, value) in [(Side::Left, left, triggers[0]), (Side::Right, right, triggers[1])] {
            for (axis, value) in [Axis::X, Axis::Y].into_iter().zip(xy) {
                events.push(PadEvent::Stick { pad: PAD.into(), side, axis, value });
            }
            events.push(PadEvent::Trigger { pad: PAD.into(), side, value });
        }
        self.send(events);
        (1..n).for_each(|_| self.tick());
    }

    fn rest(&mut self) {
        self.hold([0.0; 2], [0.0; 2], [0.0; 2], 3);
    }

    /// A quick tap (down and up between two ticks).
    fn tap(&mut self, button: PadButton) {
        self.send([true, false].map(|pressed| PadEvent::Button { pad: PAD.into(), button, pressed }).to_vec());
    }

    fn press(&mut self, button: PadButton, pressed: bool) {
        self.send(vec![PadEvent::Button { pad: PAD.into(), button, pressed }]);
    }

    /// What `id` is set to.
    fn get(&self, id: &str) -> f32 {
        match self.seat.slot {
            Some(slot) => self.a.studio.fx_param(CH, slot, id),
            None => self.a.studio.param_of(self.a.studio.synth, id),
        }
        .unwrap()
    }

    /// What is set, of [`PUSHED`].
    fn now(&self) -> [f32; 5] {
        PUSHED.map(|id| self.get(id))
    }

    fn set(&mut self, id: &'static str, v: f32) {
        let _ = self.a.update(Message::Contraption(ConMsg::Choose(self.seat, id, v)));
    }

    fn steps(&self) -> usize {
        self.a.studio.engine.undo_history().len()
    }
}

fn rig(insert: bool) -> Rig {
    Rig::new(crate::app::roll::tests_support::app(), insert)
}

/// The plate a cymbal, exciter 1 half out on the right, exciter 2 straight up.
fn round(mut r: Rig) -> Rig {
    for (id, v) in [("body", 1.0), (MOVED[0], 0.75), (MOVED[1], 0.5), (MOVED[2], 0.5), (MOVED[3], 0.8)] {
        r.set(id, v);
    }
    r.tick();
    r
}

/// How far out exciter `e` is and which way (turns, anticlockwise from the right).
fn place(r: &Rig, e: usize) -> (f32, f32) {
    let [x, y] = on_it(r.get(MOVED[2 * e]), r.get(MOVED[2 * e + 1]));
    (x.hypot(y), y.atan2(x) / std::f32::consts::TAU)
}

/// On a cymbal too a stick takes its exciter the way it is pushed, as the model is seen, and along the rim where
/// it can go no further; the triggers leave its size alone.
#[test]
fn the_sticks_go_as_the_model_is_seen() {
    for insert in [false, true] {
        for body in [1.0, 0.0] {
            for yaw in [0.0, -0.5, 1.9, 3.1] {
                let mut r = round(rig(insert));
                r.set("body", body);
                r.set(MOVED[0], 0.5);
                // (The view there is of it, standing so.)
                let eye = &r.a.contraption.eye;
                eye.ask(Some(crate::model::project::Stand { turn: [yaw, 0.5], pan: [0.0; 2], distance: 5.0 }));
                let seen = |r: &Rig| {
                    let (x, y) = (r.get(MOVED[0]) - 0.5, r.get(MOVED[1]) - 0.5);
                    // (The model's own turn: across, and away from the eye.)
                    let wide = if body == 1.0 { 1.0 } else { r.get("shape").sqrt() };
                    let m = crate::ui::object3d::camera::apply(&crate::ui::object3d::camera::rot_y(yaw), [x * wide, 0.0, -y / wide]);
                    [m[0], -m[2]]
                };
                let size = r.get(SIZE);
                let was = seen(&r);
                r.hold([1.0, 0.0], [0.0; 2], [0.0; 2], 8);
                let right = seen(&r);
                assert!(right[0] > was[0] + 0.02 && (right[1] - was[1]).abs() < 1e-3, "{body} {yaw}: {was:?} {right:?}");
                r.hold([0.0, 1.0], [0.0; 2], [0.0; 2], 8);
                let up = seen(&r);
                assert!(up[1] > right[1] + 0.02 && (up[0] - right[0]).abs() < 1e-3, "{body} {yaw}: {right:?} {up:?}");
                if body == 1.0 {
                    r.hold([0.0, 1.0], [0.0; 2], [0.0; 2], 90);
                    let rim = seen(&r);
                    assert!((place(&r, 0).0 - 1.0).abs() < 1e-3 && rim[1] > 0.45, "at the rim, straight up: {rim:?}");
                }
                assert_eq!(r.get(SIZE), size);
                // Snapping back: all the way is the edge at once, and let go it is where it was.
                r.rest();
                let was = r.now();
                let _ = r.a.update(Message::PadMap(PadMapMsg::Spring(CH, r.seat.slot.unwrap_or(INST_SLOT))));
                r.hold([-1.0, 0.0], [0.0; 2], [0.0; 2], 2);
                let there = [r.get(MOVED[0]), r.get(MOVED[1])];
                let far = if body == 1.0 { place(&r, 0).0 } else { there.iter().fold(0.0, |m: f32, v| m.max((2.0 * v - 1.0).abs())) };
                assert!(far > 0.999, "{body} {yaw}: {there:?}");
                r.rest();
                assert_eq!(r.now(), was, "insert {insert}");
            }
        }
    }
}

/// On a cymbal a trigger pulled a little is its exciter's rebound; pulled further alone it rolls, faster the
/// further it is, each stroke kept, and the rebound is what it was. The bumper held, it is the rebound all the
/// way. Let go, there is nothing to undo.
#[test]
fn on_a_cymbal_the_triggers_roll() {
    for insert in [false, true] {
        let (r, mut d) = driven(insert);
        let mut r = round(r);
        r.set(REBOUND[1], 0.25);
        // (Brought in by its trigger it would be a step of its own.)
        r.set("exciters", 1.0);
        let steps = r.steps();
        peak(&mut d, 4);
        let kept = |r: &Rig| r.a.events.body.notes.len();
        let none = kept(&r);
        r.hold([0.0; 2], [0.0; 2], [0.18, 0.0], 30);
        assert!(r.get(REBOUND[0]) > 0.05 && r.get(REBOUND[1]) == 0.25);
        assert_eq!(kept(&r), none, "it only waits for a hit");
        assert!(peak(&mut d, 20) < 1e-5);
        let mut before = 0;
        for pull in [0.3, 0.6, 1.0] {
            let was = kept(&r);
            r.hold([0.0; 2], [0.0; 2], [pull, 0.0], 90);
            let strokes = kept(&r) - was;
            assert!(strokes > before, "{pull}: {strokes} after {before}");
            assert_eq!(REBOUND.map(|id| r.get(id)), [0.0, 0.25]);
            before = strokes;
        }
        assert!(peak(&mut d, 20) > 1e-3, "insert {insert}: heard");
        r.press(PadButton::LeftShoulder, true);
        r.tick();
        assert_eq!(r.get(REBOUND[0]), 1.0);
        r.press(PadButton::LeftShoulder, false);
        r.rest();
        assert_eq!(REBOUND.map(|id| r.get(id)), [0.0, 0.25], "insert {insert}: back");
        assert!(!r.a.plate_pad_moving() && r.steps() == steps, "nothing to undo");
        let done = kept(&r);
        (0..60).for_each(|_| r.tick());
        assert_eq!(kept(&r), done);
        // On the sheet they are the size still.
        r.set("body", 0.0);
        let size = r.get(SIZE);
        r.hold([0.0; 2], [0.0; 2], [0.0, 1.0], 5);
        assert!(r.get(SIZE) > size && r.get(REBOUND[1]) == 0.25 && kept(&r) == done);
    }
}

/// On a cymbal a bumper held goes on striking on the device's pulse, each strike kept; on the sheet it strikes
/// once.
#[test]
fn on_a_cymbal_a_bumper_held_goes_on_striking() {
    for insert in [false, true] {
        for (body, pulse, strikes) in [(1.0, 2.0, 4..=5), (1.0, 0.0, 2..=3), (0.0, 2.0, 1..=1)] {
            let (r, mut d) = driven(insert);
            let mut r = round(r);
            r.set("body", body);
            r.set("pulse", pulse);
            r.tick();
            peak(&mut d, 4);
            r.press(PadButton::LeftShoulder, true);
            // (At 120 an eighth is a quarter of a second: a little over one.)
            let bpm = r.a.studio.bpm();
            let ticks = (1.1 * 120.0 / bpm / 0.016) as usize;
            for _ in 0..ticks {
                peak(&mut d, 1);
                r.tick();
            }
            assert!(strikes.contains(&r.a.events.body.notes.len()), "{insert} {body} {pulse}: {}", r.a.events.body.notes.len());
            r.press(PadButton::LeftShoulder, false);
            r.tick();
            assert!(!r.a.plate_pad_moving());
            let kept = r.a.events.body.notes.len();
            (0..60).for_each(|_| r.tick());
            assert_eq!(r.a.events.body.notes.len(), kept, "let go");
        }
    }
}

/// On a cymbal the touchpad's press grabs it for as long as it is held, and leaves "snap back" alone.
#[test]
fn on_a_cymbal_the_touchpad_grabs_it() {
    for insert in [false, true] {
        let (r, mut d) = driven(insert);
        let mut r = round(r);
        r.tick();
        peak(&mut d, 4);
        r.tap(PadButton::LeftShoulder);
        peak(&mut d, 20);
        r.press(PadButton::Touchpad, true);
        (0..3).for_each(|_| r.tick());
        assert!(r.a.contraption.pad.grabs.is_some() && !r.a.plate_pad_snaps(r.seat), "insert {insert}");
        let loud = peak(&mut d, 4);
        peak(&mut d, 60);
        let held = peak(&mut d, 4);
        assert!(held < 0.05 * loud, "insert {insert}: damped: {loud} -> {held}");
        r.press(PadButton::Touchpad, false);
        r.tick();
        assert!(r.a.contraption.pad.grabs.is_none() && !r.a.plate_pad_moving());
    }
}

/// The device itself keeps the beat of a held bumper, in the sound.
#[test]
fn a_bumper_held_is_heard_on_the_beat() {
    for insert in [false, true] {
        let (r, mut d) = driven(insert);
        let mut r = round(r);
        r.set("damping", 1.0);
        r.set(MATERIAL, 0.0);
        peak(&mut d, 4);
        r.press(PadButton::LeftShoulder, true);
        let eighth = (0.5 * 60.0 / r.a.studio.bpm() * r.a.studio.engine.session().sample_rate.as_f64() / 64.0) as usize;
        let loud: Vec<f32> = (0..eighth * 3 + 20).map(|_| d.render(64).iter().fold(0.0, |m: f32, x| m.max(x.abs()))).collect();
        for beat in 1..=3 {
            let at = beat * eighth;
            let (before, after) = (loud[at - 12..at - 4].iter().sum::<f32>(), loud[at - 2..at + 6].iter().sum::<f32>());
            assert!(after > 1.3 * before, "insert {insert}, beat {beat}: {before} {after}");
        }
        r.press(PadButton::LeftShoulder, false);
    }
}

/// Each parameter of `now` against `was`: less, as it was, more.
fn went(was: [f32; 5], now: [f32; 5]) -> [i8; 5] {
    std::array::from_fn(|i| i8::from(now[i] > was[i]) - i8::from(now[i] < was[i]))
}

#[test]
fn the_sticks_push_the_exciters_and_the_triggers_the_size_and_they_stay() {
    for insert in [false, true] {
        let mut r = rig(insert);
        assert!(r.a.holds_pad(CH, r.seat.slot.unwrap_or(INST_SLOT)), "insert {insert}: the icon holds the pad");
        for id in PUSHED {
            r.set(id, if id == SIZE { 100.0 } else { 0.5 });
        }
        let (was, steps) = (r.now(), r.steps());
        assert!(!r.a.frame_reasons().contains(&"plate pad"), "nothing pushed: no frames");
        // Both sticks and a trigger together: one undo step.
        r.hold([1.0, 0.0], [0.0, -1.0], [0.0, 1.0], 10);
        assert!(r.a.frame_reasons().contains(&"plate pad"), "every frame while they are");
        let far = r.now();
        assert_eq!(went(was, far), [1, 0, 0, -1, 1], "insert {insert}: {was:?} {far:?}");
        r.hold([-0.5, 0.0], [0.0; 2], [0.5, 0.0], 5);
        let back = r.now();
        assert_eq!(went(far, back), [-1, 0, 0, 0, -1], "insert {insert}: from where they were, the other way");
        assert!(was[0] < back[0], "half as far, slower");
        r.rest();
        assert_eq!(r.now(), back, "let go, they stay");
        assert!(!r.a.frame_reasons().contains(&"plate pad") && r.a.studio.engine.merge_key().is_none());
        assert_eq!(r.steps(), steps + 1);
        let _ = r.a.update(Message::Undo);
        assert_eq!(went(was, r.now()), [0; 5], "insert {insert}: undone at once");
        // No further than the edge.
        r.hold([-1.0, 1.0], [0.0; 2], [0.0; 2], 90);
        assert_eq!(r.now()[..2], [0.0, 1.0]);
        r.rest();
        // The icon off, they do nothing.
        r.icon();
        let was = r.now();
        r.hold([1.0, 0.0], [1.0, 0.0], [1.0, 0.0], 5);
        assert_eq!(r.now(), was);
        assert!(!r.a.ctl.controls.hub.watched());
    }
}

#[test]
fn unplugged_while_it_pushes_it_lets_go_and_plugged_in_again_nothing_drifts() {
    let mut r = rig(true);
    r.hold([0.6, 0.0], [0.0; 2], [0.0; 2], 3);
    r.send(vec![PadEvent::Disconnected(PAD.into())]);
    r.tick();
    let was = r.now();
    assert!(!r.a.plate_pad_moving() && r.a.studio.engine.merge_key().is_none());
    r.connect();
    (0..5).for_each(|_| r.tick());
    assert_eq!(r.now(), was);
    r.hold([0.7, 0.0], [0.0; 2], [0.0; 2], 3);
    assert_eq!(went(was, r.now()), [1, 0, 0, 0, 0], "the stick moved again");
}

fn driven(insert: bool) -> (Rig, Driver) {
    let (a, d) = devices::driven(|| Tangents::boot(None));
    (Rig::new(a, insert), d)
}

fn peak(d: &mut Driver, blocks: usize) -> f32 {
    (0..blocks).flat_map(|_| d.render(512)).fold(0.0, |m, x| m.max(x.abs()))
}

/// Each bumper sets its exciter off as a click on its spring does: heard, seen on the model, kept in
/// the events lane, nothing edited.
#[test]
fn the_bumpers_set_the_exciters_off() {
    for insert in [false, true] {
        let (mut r, mut d) = driven(insert);
        let steps = r.steps();
        assert!(peak(&mut d, 20) < 1e-6, "insert {insert}: silent at first");
        for (e, button) in [PadButton::LeftShoulder, PadButton::RightShoulder].into_iter().enumerate() {
            r.tap(button);
            assert_eq!(r.a.contraption.pad.struck.map(|s| s.0), [1, u32::from(e == 1)]);
            assert_eq!(r.a.events.body.notes.len(), e + 1, "kept");
            let loud = peak(&mut d, 30);
            assert!(loud > 0.003, "insert {insert}, exciter {}: {loud}", e + 1);
            assert!((0..5000).any(|_| peak(&mut d, 1) < 1e-6), "it rings out");
        }
        assert_eq!(r.steps(), steps);
        r.icon();
        r.tap(PadButton::LeftShoulder);
        assert!(peak(&mut d, 30) < 1e-5, "the icon off: nothing");
    }
}

/// With one exciter, the right bumper brings in the second and it is heard at once; so does a good push
/// of the right stick, a small one not.
#[test]
fn the_second_exciter_comes_in_when_it_is_asked_for() {
    let (mut r, mut d) = driven(true);
    let two = |r: &Rig| r.a.studio.fx_param(CH, r.seat.slot.unwrap(), "exciters") == Some(1.0);
    r.set("exciters", 0.0);
    peak(&mut d, 4);
    r.tap(PadButton::RightShoulder);
    let loud = peak(&mut d, 30);
    assert!(two(&r) && loud > 0.003, "{loud}");
    r.set("exciters", 0.0);
    let was = r.now();
    r.hold([0.0; 2], [0.3, 0.0], [0.0; 2], 4);
    assert!(!two(&r) && r.now() == was);
    r.hold([0.0; 2], [1.0, 0.0], [0.0; 2], 4);
    assert!(two(&r));
    assert_eq!(went(was, r.now()), [0, 0, 1, 0, 0]);
}

/// On a lane they write its points; over a row the hand has the parameter until it is let go; the pad's
/// record button takes what they move.
#[test]
fn they_move_what_is_automated_as_a_hand_on_the_panel_does() {
    for insert in [false, true] {
        let mut r = rig(insert);
        let t = r.a.studio.channel_track(CH).unwrap();
        let key = r.a.studio.gesture("t");
        match r.seat.slot {
            Some(slot) => r.a.studio.write_fx_point(&key, (CH, slot), SIZE, 0, 50.0, None).unwrap(),
            None => drop(r.a.studio.write_point_of(&key, t, SIZE, 0, 50.0, None).unwrap()),
        }
        r.a.studio.end_gesture();
        r.a.sync();
        let info = r.a.con_info(r.seat).unwrap();
        let (was, sounds) = (r.now(), r.a.con_value(r.seat, info, SIZE));
        r.hold([0.0; 2], [0.0; 2], [0.0, 1.0], 5);
        r.rest();
        assert_eq!(r.now(), was, "insert {insert}: what is set under the lane stays");
        assert!(r.a.con_value(r.seat, info, SIZE) > sounds, "insert {insert}: the lane has it");
        // A row on exciter 1's place.
        let target = r.a.con_axes(r.seat, &[MOVED[0]])[0][0].clone();
        let source = Source::Control { control: Control::Midi { port: None, channel: None, what: crate::controls::MidiWhat::Cc { n: 1 } } };
        r.a.edit_matrix("t", |m| {
            let id = m.next_id();
            m.rows.push(Row::new(id, source, vec![target.clone()]));
        });
        r.hold([1.0, 0.0], [0.0; 2], [0.0; 2], 3);
        assert!(r.a.matrix.hand.iter().any(|(t, _)| *t == target), "insert {insert}: the hand has it");
        r.rest();
        assert!(r.a.matrix.hand.is_empty());
        // Recorded: only what moved.
        r.tap(PadButton::East);
        assert_eq!(r.a.pad_rec(), PadRec::Setup);
        r.tap(PadButton::East);
        assert_eq!(r.a.pad_targets(PAD).map(|t| t.len()), Some(MOVED.len()));
        let was = r.now();
        r.hold([0.0; 2], [-1.0, 0.0], [0.0; 2], 5);
        assert_eq!(went(was, r.now()), [0, 0, -1, 0, 0]);
        assert_eq!(r.a.pad_rec(), PadRec::Taking);
        r.rest();
        r.tap(PadButton::West);
        assert_eq!(r.a.pad_rec(), PadRec::Shown, "insert {insert}: {:?}", r.a.status);
        assert_eq!(r.now(), was, "insert {insert}: a take goes back to where it began");
    }
}

/// The touchpad's press switches snap back: a stick then holds its exciter away from where it was, a
/// trigger the size, and let go they are exactly back, one undo step a push.
#[test]
fn with_snap_back_what_is_let_go_is_where_it_was() {
    for insert in [false, true] {
        let mut r = rig(insert);
        for (id, v) in PUSHED.into_iter().zip([0.5, 0.3, 0.6, 0.5, 100.0]) {
            r.set(id, v);
        }
        r.tap(PadButton::Touchpad);
        assert!(r.a.plate_pad_snaps(r.seat), "insert {insert}");
        let (was, steps) = (r.now(), r.steps());
        r.hold([1.0, 0.0], [0.0, -0.6], [0.0, 1.0], 2);
        let far = r.now();
        assert_eq!(went(was, far), [1, 0, 0, -1, 1], "insert {insert}: {far:?}");
        assert!(far[0] > 0.99, "pushed all the way it is at the edge at once");
        (0..20).for_each(|_| r.tick());
        assert_eq!(r.now(), far, "held, it is held there");
        r.hold([0.4, 0.0], [0.0; 2], [0.6, 0.0], 2);
        let near = r.now();
        assert!(near[0] < far[0] && near[0] > was[0] && near[3] == was[3] && near[4] < was[4], "{near:?}");
        r.rest();
        assert_eq!(r.now(), was, "insert {insert}: back");
        assert!(!r.a.plate_pad_moving());
        assert_eq!(r.steps(), steps + 1);
        // The icon off while it is pushed: back as well.
        r.hold([0.0, 1.0], [0.0; 2], [0.0; 2], 3);
        r.icon();
        r.tick();
        assert_eq!(r.now(), was);
        r.rest();
        r.icon();
        r.tick();
        // Switched off while it is pushed: it stays, from where it is.
        r.hold([0.0, 1.0], [0.0; 2], [0.0; 2], 2);
        r.tap(PadButton::Touchpad);
        r.rest();
        assert!(!r.a.plate_pad_snaps(r.seat) && r.now()[1] > 0.9, "{:?}", r.now());
    }
}

/// The d-pad is the plate's while it holds the pad: a tap a step thicker or thinner, held on and on;
/// across through the materials, round the end; never to another channel, as without the icon.
#[test]
fn the_d_pad_makes_the_plate_thicker_and_changes_its_material() {
    for insert in [false, true] {
        let mut r = rig(insert);
        r.set(THICKNESS, 1.0);
        let (steps, was) = (r.steps(), r.now());
        r.tap(PadButton::DPadUp);
        (0..20).for_each(|_| r.tick());
        let tapped = r.get(THICKNESS);
        assert!((1.15..1.4).contains(&tapped), "insert {insert}: {tapped}");
        assert!(!r.a.plate_pad_moving() && r.steps() == steps + 1 && r.now() == was);
        r.tap(PadButton::DPadDown);
        (0..20).for_each(|_| r.tick());
        assert!((r.get(THICKNESS) - 1.0).abs() < 1e-3, "as far back");
        r.press(PadButton::DPadUp, true);
        (0..60).for_each(|_| r.tick());
        r.press(PadButton::DPadUp, false);
        let held = r.get(THICKNESS);
        (0..5).for_each(|_| r.tick());
        assert!(held > 3.0 * tapped && r.get(THICKNESS) == held, "insert {insert}: {held}");
        // Its materials.
        r.set(MATERIAL, 0.0);
        r.tap(PadButton::DPadRight);
        assert_eq!(r.get(MATERIAL), 1.0);
        r.tap(PadButton::DPadLeft);
        r.tap(PadButton::DPadLeft);
        let info = r.a.con_info(r.seat).unwrap().param(MATERIAL).unwrap();
        assert_eq!(r.get(MATERIAL), info.max, "insert {insert}: round the end");
        assert_eq!(r.a.status.as_ref().unwrap().0, format!("plate: {}", info.choices.last().unwrap()));
        assert_eq!(r.a.tab(), CH);
        r.icon();
        r.tap(PadButton::DPadRight);
        assert!(r.a.tab() != CH && r.get(MATERIAL) == info.max, "the icon off: the general controls again");
    }
}

/// The sticks pressed go through their exciters' heads; the right one brings in the second first.
#[test]
fn the_sticks_pressed_change_the_exciters_heads() {
    for insert in [false, true] {
        let mut r = rig(insert);
        r.set(HEADS[0], 0.0);
        r.set(HEADS[1], 5.0);
        r.tap(PadButton::LeftThumb);
        assert_eq!(HEADS.map(|h| r.get(h)), [1.0, 5.0]);
        r.tap(PadButton::RightThumb);
        assert_eq!(HEADS.map(|h| r.get(h)), [1.0, 0.0], "insert {insert}: cork is the last");
        r.set("exciters", 0.0);
        r.tap(PadButton::RightThumb);
        assert_eq!((r.get("exciters"), r.get(HEADS[1])), (1.0, 0.0));
        r.tap(PadButton::RightThumb);
        assert_eq!(r.get(HEADS[1]), 1.0);
    }
}
