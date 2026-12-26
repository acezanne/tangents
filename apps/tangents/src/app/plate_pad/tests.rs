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

    /// What is set, of [`MOVED`].
    fn now(&self) -> [f32; 5] {
        MOVED
            .map(|id| match self.seat.slot {
                Some(slot) => self.a.studio.fx_param(CH, slot, id),
                None => self.a.studio.param_of(self.a.studio.synth, id),
            })
            .map(Option::unwrap)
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

/// Each parameter of `now` against `was`: less, as it was, more.
fn went(was: [f32; 5], now: [f32; 5]) -> [i8; 5] {
    std::array::from_fn(|i| i8::from(now[i] > was[i]) - i8::from(now[i] < was[i]))
}

#[test]
fn the_sticks_push_the_exciters_and_the_triggers_the_size_and_they_stay() {
    for insert in [false, true] {
        let mut r = rig(insert);
        assert!(r.a.holds_pad(CH, r.seat.slot.unwrap_or(INST_SLOT)), "insert {insert}: the icon holds the pad");
        for id in MOVED {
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
