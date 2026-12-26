//! tg-plate played with a gamepad, while its gamepad icon is on (see `pad_map` for the icon, and what
//! holding the pad means for its other mappings):
//!
//! - the left stick pushes exciter 1 over the plate and the right one exciter 2, faster the further
//!   it is pushed; let go, the exciter stays where it is;
//! - the left bumper sets exciter 1 off and the right one exciter 2, as a click on its spring does:
//!   sounded by the plate as it is, seen on the model, kept in the events lane;
//! - the left trigger makes the plate smaller and the right one bigger, faster the further it is
//!   pulled; let go, it stays that size.
//!
//! With one exciter, the right bumper or a good push of the right stick brings in the second.
//!
//! **As a hand on the controls.** tg-chop's inputs are live connections, each over its parameter's
//! whole range, which let go with the stick. These move on from where the parameters are, so they are
//! set as the panel's own controls set them, through a bound control's message at each tick: from
//! the first push until everything rests is one undo step; a lane gets its points at the playhead,
//! a take records it, and the hand wins over the matrix's rows meanwhile. The hub wakes the app when
//! a stick or a trigger leaves its rest (see `controls::Hub::watch`), and frames are asked for only
//! until all of them are back.

use super::bind::{BoundEvent, BoundInput};
use super::contraption::{ConMsg, Seat};
use super::pad_map::{INST_SLOT, PLATE};
use super::{Message, Tangents};
use crate::controls::pads::canonical;
use crate::controls::{Axis, Control, NUDGE_SECONDS, PadButton, PadInput, Side, StickMode, dead_zone};
use crate::ui::contraption3d::Hand;
use crate::ui::xy::XyInput;
use soundcraft_dsp::plugins::contraption::EXCITERS;
use soundcraft_engine::model::TrackId;
use std::time::{Duration, Instant};

/// What the pad moves: each exciter's place, and the plate's size.
pub(super) const MOVED: [&str; 5] = ["exciter1_x", "exciter1_y", "exciter2_x", "exciter2_y", SIZE];
const SIZE: &str = "size";
/// How hard a bumper sets an exciter off (it does not say how hard it was pressed).
const STRIKE: f32 = 0.8;
/// From the smallest plate to the largest with a trigger pulled all the way (seconds).
const SIZE_SECONDS: f32 = 3.0;
/// How far a trigger may be off its rest and do nothing.
const TRIGGER_REST: f32 = 0.05;
/// How far the right stick must be pushed to bring in the second exciter.
const BRING_IN: f32 = 0.5;
/// The most time one tick moves things on by (a tick may come late), and what the first one does.
const LONGEST: Duration = Duration::from_millis(100);
const FIRST: Duration = Duration::from_millis(16);

/// A push under way: one undo step.
#[derive(Debug)]
struct Push {
    seat: Seat,
    key: String,
    /// What has moved since it began, and where it is (travel).
    at: Vec<(&'static str, f32)>,
    last: Instant,
    /// Where it was last written (what a lane's points are replaced from while playing).
    written: Option<i64>,
}

#[derive(Debug, Default)]
pub struct PlatePad {
    push: Option<Push>,
    /// Whose pad is held, and the hub's count when it was taken: what a stick sent before (or a pad
    /// since unplugged) is no push.
    held: Option<(TrackId, Option<usize>, String, u64)>,
    /// How often its bumpers have set each exciter of the floating model off, and how hard the last
    /// time (the counts wrap).
    pub struck: [(u32, f32); EXCITERS],
}

impl Tangents {
    /// The tg-plate the gamepad plays, and that pad.
    fn plate_pad(&self) -> Option<(Seat, String)> {
        let h = self.pad_holder().filter(|h| h.layout == PLATE.plugin)?;
        let slot = Some(usize::from(h.slot)).filter(|s| *s != INST_SLOT);
        Some((Seat { ch: self.channel_of_track(TrackId(h.track))?, slot }, h.pad))
    }

    /// Whether a stick or a trigger is moving something (frames wanted).
    pub(super) fn plate_pad_moving(&self) -> bool {
        self.contraption.pad.push.is_some()
    }

    /// How fast (travel a second) each parameter is pushed now, and how far the right stick is.
    fn plate_pad_pushes(&self, pad: &str, since: u64) -> (Vec<(&'static str, f32)>, f32) {
        let at = |input| {
            let c = Control::Pad { pad: Some(pad.to_string()), input };
            self.ctl.controls.hub.latest_since(&c, since).unwrap_or_else(|| c.rest())
        };
        let mut out = Vec::new();
        let mut far = 0.0;
        for (side, ids) in [(Side::Left, [MOVED[0], MOVED[1]]), (Side::Right, [MOVED[2], MOVED[3]])] {
            let [x, y] = [Axis::X, Axis::Y].map(|axis| 2.0 * at(PadInput::Stick { side, axis, mode: StickMode::Position }) - 1.0);
            // Slow near the middle, for placing it finely.
            far = x.hypot(y).min(1.0);
            out.extend(ids.into_iter().zip([x, y]).map(|(id, v)| (id, v * far / NUDGE_SECONDS)));
        }
        let [smaller, bigger] = [Side::Left, Side::Right].map(|side| dead_zone(at(PadInput::Trigger { side }), TRIGGER_REST).powi(2));
        out.push((SIZE, (bigger - smaller) / SIZE_SECONDS));
        out.retain(|(_, v)| *v != 0.0);
        (out, far)
    }

    /// Whether the plate at `seat` has its second exciter; `wanted` and there is only one: what brings
    /// it in, unless a lane or a row says how many there are.
    fn plate_pad_second(&mut self, seat: Seat, wanted: bool) -> (bool, Option<Message>) {
        const HOW_MANY: &str = "exciters";
        if self.con_info(seat).is_some_and(|info| self.con_value(seat, info, HOW_MANY) >= 0.5) {
            return (true, None);
        }
        let set = match seat.slot {
            Some(slot) => self.studio.fx_param(seat.ch, slot, HOW_MANY),
            None => self.studio.channel_track(seat.ch).and_then(|t| self.studio.param_of(t, HOW_MANY)),
        };
        if !wanted || self.con_automated(seat, HOW_MANY) || set.is_some_and(|v| v >= 0.5) {
            return (false, None);
        }
        self.status = Some(("the second exciter is on".into(), Instant::now()));
        (false, Some(Message::Contraption(ConMsg::Choose(seat, HOW_MANY, 1.0))))
    }

    /// `button` of gamepad `pad` pressed: what it does to the plate that holds that pad (none: it is no
    /// bumper, or not held).
    pub(super) fn plate_pad_press(&mut self, pad: &str, button: PadButton) -> Option<Vec<Message>> {
        let exciter = match button {
            PadButton::LeftShoulder => 0,
            PadButton::RightShoulder => 1,
            _ => return None,
        };
        let (seat, _) = self.plate_pad().filter(|(_, held)| canonical(held) == canonical(pad))?;
        let bring = if exciter == 1 { self.plate_pad_second(seat, true).1 } else { None };
        Some(bring.into_iter().chain([Message::Contraption(ConMsg::PadStrike(seat, exciter))]).collect())
    }

    /// Exciter `e` of the plate at `seat` set off by its bumper.
    pub(super) fn plate_pad_strike(&mut self, seat: Seat, e: usize) {
        let Some(t) = self.studio.channel_track(seat.ch) else { return };
        if self.con_is_out(seat)
            && let Some((count, hard)) = self.contraption.pad.struck.get_mut(e)
        {
            (*count, *hard) = (count.wrapping_add(1), STRIKE);
        }
        self.con_hand(t, seat.slot, Hand::Trigger { exciter: e, strength: STRIKE });
    }

    /// At each tick: what the sticks and triggers push goes on, as messages.
    pub(super) fn plate_pad_tick(&mut self, now: Instant) -> Vec<Message> {
        let on = self.plate_pad();
        self.ctl.controls.hub.watch(on.is_some());
        let key = on.as_ref().and_then(|(seat, pad)| Some((self.studio.channel_track(seat.ch)?, seat.slot, pad.clone())));
        if key != self.contraption.pad.held.as_ref().map(|(t, slot, pad, _)| (*t, *slot, pad.clone())) {
            let count = self.ctl.controls.hub.with_raw(|r| r.count);
            self.contraption.pad.held = key.map(|(t, slot, pad)| (t, slot, pad, count));
        }
        let mut out = Vec::new();
        let since = self.contraption.pad.held.as_ref().map_or(0, |h| h.3);
        let (mut pushed, right) = on.as_ref().map_or_else(Default::default, |(_, pad)| self.plate_pad_pushes(pad, since));
        if let Some((seat, _)) = &on
            && right > 0.0
        {
            let (two, bring) = self.plate_pad_second(*seat, right >= BRING_IN);
            out.extend(bring);
            if !two {
                pushed.retain(|(id, _)| !id.starts_with("exciter2"));
            }
        }
        let seat = on.map(|(seat, _)| seat).filter(|_| !pushed.is_empty());
        // Everything at rest (or another plate's turn): the step ends.
        if let Some(p) = self.contraption.pad.push.as_ref().filter(|p| Some(p.seat) != seat) {
            out.push(self.plate_pad_msg(p.seat, &p.at, XyInput::End));
            return out;
        }
        let Some((seat, info)) = seat.and_then(|s| Some((s, self.con_info(s)?))) else { return out };
        let mut p = match self.contraption.pad.push.take() {
            Some(p) => p,
            None => Push { seat, key: self.studio.gesture("gamepad"), at: Vec::new(), last: now.checked_sub(FIRST).unwrap_or(now), written: None },
        };
        // Its step was closed under it (an undo, another control's edit): on from what is there now.
        let begun = p.at.len();
        if p.written.is_some() && !self.movement.taking() && self.studio.engine.merge_key() != Some(p.key.as_str()) {
            p.at.clear();
        }
        for (id, _) in &pushed {
            if !p.at.iter().any(|(i, _)| i == id)
                && let Some(param) = info.param(id)
            {
                p.at.push((*id, param.to_normalized(self.con_value(seat, info, id))));
            }
        }
        // What joins in is pressed: the hand is on it from here (see `movement`).
        if p.at.len() != begun {
            p.written = None;
            out.push(self.plate_pad_msg(seat, &p.at, XyInput::Begin(None)));
        }
        let dt = now.saturating_duration_since(p.last).min(LONGEST).as_secs_f32();
        p.last = now;
        for (id, at) in &mut p.at {
            if let Some((_, v)) = pushed.iter().find(|(i, _)| i == id) {
                *at = (*at + v * dt).clamp(0.0, 1.0);
            }
        }
        out.push(self.plate_pad_msg(seat, &p.at, XyInput::Drag { dx: 0.0, dy: 0.0, fine: false }));
        self.contraption.pad.push = Some(p);
        out
    }

    /// The bound control's message of a push on `at`.
    fn plate_pad_msg(&self, seat: Seat, at: &[(&'static str, f32)], input: XyInput) -> Message {
        let ids: Vec<&str> = at.iter().map(|(id, _)| *id).collect();
        let done = Message::Contraption(ConMsg::PadPush(input));
        Message::Bound(Box::new(BoundEvent {
            axes: self.con_axes(seat, &ids),
            input: BoundInput::Xy(input),
            host: None,
            apply: Some(Box::new(done)),
        }))
    }

    /// The push under way: written where it has things now, or over.
    pub(super) fn plate_pad_push(&mut self, input: XyInput) {
        match input {
            XyInput::Drag { .. } => self.plate_pad_write(),
            XyInput::End => {
                self.contraption.pad.push = None;
                self.studio.end_gesture();
            }
            _ => {}
        }
    }

    fn plate_pad_write(&mut self) {
        let Some(p) = self.contraption.pad.push.take() else { return };
        let Some((info, own)) = self.con_info(p.seat).zip(self.studio.channel_track(p.seat.ch)) else { return };
        let at = self.write_at();
        let from = p.written.filter(|_| self.player.is_playing());
        let (key, ch) = (p.key.as_str(), p.seat.ch);
        let r = p.at.iter().try_for_each(|(id, n)| {
            let Some(v) = info.param(id).map(|param| param.from_normalized(*n)) else { return Ok(()) };
            let lane = self.con_automated(p.seat, id) && !self.movement.taking();
            match (p.seat.slot, lane) {
                (Some(slot), true) => self.studio.write_fx_point(key, (ch, slot), id, at, v, from),
                (Some(slot), false) => self.studio.set_fx_param(key, ch, slot, id, v),
                (None, true) => self.studio.write_point_of(key, own, id, at, v, from).map(drop),
                (None, false) => self.studio.set_param_of(key, own, id, v),
            }
        });
        self.report(r);
        self.contraption.pad.push = Some(Push { written: Some(at), ..p });
    }
}

#[cfg(test)]
mod tests;
