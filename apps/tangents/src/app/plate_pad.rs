//! tg-plate played with a gamepad, while its gamepad icon is on (see `pad_map` for the icon, and what
//! holding the pad means for its other mappings):
//!
//! - the left stick pushes exciter 1 over the plate and the right one exciter 2, faster the further
//!   it is pushed; let go, the exciter stays where it is;
//! - the left bumper sets exciter 1 off and the right one exciter 2, as a click on its spring does:
//!   sounded by the plate as it is, seen on the model, kept in the events lane;
//! - the left trigger makes the plate smaller and the right one bigger, faster the further it is
//!   pulled; let go, it stays that size;
//! - the left stick pressed goes to the next material of exciter 1's head, the right one of exciter 2's;
//! - the d-pad, here instead of its general controls (see `pad_keys`): up and down make the plate
//!   thicker and thinner, a step a tap and on while held; left and right go through its materials;
//! - the touchpad pressed switches **snap back** on and off (so does the switch by that name in the
//!   panel and under the model, for a pad that has none; kept in the project). With it a stick holds its
//!   exciter away from where it was, all the way to the edge when pushed all the way, and a trigger the
//!   plate's size; let go, they are back where they began. Pushed while it is switched, what is pushed
//!   goes on from where it is, or back to where it began.
//!
//! With one exciter, the right bumper, the right stick pressed or a good push of it brings in the second.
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
use super::pad_map::{INST_SLOT, PLATE, PadMapMsg};
use super::{Message, Tangents};
use crate::controls::pads::canonical;
use crate::controls::{Axis, Control, NUDGE_SECONDS, PadButton, PadInput, Side, StickMode, dead_zone};
use crate::ui::contraption3d::Hand;
use crate::ui::xy::XyInput;
use soundcraft_dsp::plugins::contraption::EXCITERS;
use soundcraft_engine::model::TrackId;
use std::time::{Duration, Instant};

/// What the pad moves: each exciter's place, the plate's size and thickness, then what it goes through
/// the choices of.
pub(crate) const MOVED: [&str; 9] = ["exciter1_x", "exciter1_y", "exciter2_x", "exciter2_y", SIZE, THICKNESS, HEADS[0], HEADS[1], MATERIAL];
pub(crate) const SIZE: &str = "size";
pub(crate) const THICKNESS: &str = "thickness";
pub(crate) const HEADS: [&str; 2] = ["exciter1_material", "exciter2_material"];
pub(crate) const MATERIAL: &str = "material";
/// How hard a bumper sets an exciter off (it does not say how hard it was pressed).
pub(crate) const STRIKE: f32 = 0.8;
/// From the smallest plate to the largest with a trigger pulled all the way, and from the thinnest to the
/// thickest with the d-pad held (seconds).
const SIZE_SECONDS: f32 = 3.0;
/// How far a tap of the d-pad goes (travel: about a quarter thicker or thinner).
pub(crate) const TAP: f32 = 0.05;
/// How far a trigger pulled all the way takes a size that snaps back (travel: about three times the size,
/// or a third).
const BEND: f32 = 0.33;
/// How far a trigger may be off its rest and do nothing.
pub(crate) const TRIGGER_REST: f32 = 0.05;
/// How far the right stick must be pushed to bring in the second exciter.
pub(crate) const BRING_IN: f32 = 0.5;
/// The most time one tick moves things on by (a tick may come late), and what the first one does.
pub(crate) const LONGEST: Duration = Duration::from_millis(100);
pub(crate) const FIRST: Duration = Duration::from_millis(16);

/// What a push has moved and where from: the part of a push that knows nothing of the app (the
/// plugin's window pushes its own plate with it, see `plugin_window`).
#[derive(Debug, Default)]
pub(crate) struct Moves {
    /// What has moved since it began, and where it is (travel).
    pub at: Vec<(&'static str, f32)>,
    /// The same, where it was before (travel, and the value itself, which is what it goes back to).
    pub home: Vec<(&'static str, f32, f32)>,
}

/// A push under way: one undo step.
#[derive(Debug)]
struct Push {
    seat: Seat,
    key: String,
    moves: Moves,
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
    /// What is left to go of a tap of the d-pad (travel; up is thicker).
    tap: f32,
}

/// What a pad's sticks, triggers and d-pad do just now.
#[derive(Default)]
pub(crate) struct Pushed {
    /// What is pushed, how far (−1 … 1).
    pub what: Vec<(&'static str, f32)>,
    /// How far the right stick is.
    pub right: f32,
    /// Whether the d-pad is held up or down.
    pub held: bool,
}

impl Moves {
    /// On by `dt` seconds as things are `pushed`, or (`snaps`) as far from home as they are; `tap`: what is
    /// left of a tap of the d-pad, which goes all its way however soon it is let go.
    pub fn go(&mut self, dt: f32, pushed: &Pushed, snaps: bool, tap: &mut f32) {
        for (id, at) in &mut self.at {
            let v = pushed.what.iter().find(|(i, _)| i == id).map_or(0.0, |(_, v)| *v);
            let mut by = v * speed(id) * dt;
            if *id == THICKNESS {
                if by.abs() < tap.abs() {
                    *tap -= by;
                } else if *tap != 0.0 {
                    by = if pushed.held { by } else { *tap };
                    *tap = 0.0;
                }
            } else if snaps {
                let home = self.home.iter().find(|h| h.0 == *id).map_or(*at, |h| h.1);
                let far = match *id {
                    SIZE => BEND,
                    _ if v > 0.0 => 1.0 - home,
                    _ => home,
                };
                by = home + v * far - *at;
            }
            *at = (*at + by).clamp(0.0, 1.0);
        }
    }
}

/// How fast `id` goes, pushed all the way (travel a second).
pub(crate) fn speed(id: &str) -> f32 {
    if id == SIZE || id == THICKNESS { 1.0 / SIZE_SECONDS } else { 1.0 / NUDGE_SECONDS }
}

/// How far gamepad `pad` pushes each parameter now, by what `hub` has of it since `since`; `tap`: what is
/// left of a tap of the d-pad.
pub(crate) fn pushes(hub: &crate::controls::Hub, pad: &str, since: u64, tap: f32) -> Pushed {
    let at = |input| {
        let c = Control::Pad { pad: Some(pad.to_string()), input };
        hub.latest_since(&c, since).unwrap_or_else(|| c.rest())
    };
    let mut what = Vec::new();
    let mut far = 0.0;
    for (side, ids) in [(Side::Left, [MOVED[0], MOVED[1]]), (Side::Right, [MOVED[2], MOVED[3]])] {
        let [x, y] = [Axis::X, Axis::Y].map(|axis| 2.0 * at(PadInput::Stick { side, axis, mode: StickMode::Position }) - 1.0);
        // Slow near the middle, for placing it finely.
        far = x.hypot(y).min(1.0);
        what.extend(ids.into_iter().zip([x, y]).map(|(id, v)| (id, v * far)));
    }
    let [smaller, bigger] = [Side::Left, Side::Right].map(|side| dead_zone(at(PadInput::Trigger { side }), TRIGGER_REST).powi(2));
    what.push((SIZE, bigger - smaller));
    let [up, down] = [PadButton::DPadUp, PadButton::DPadDown].map(|button| at(PadInput::Button { button }).round());
    what.push((THICKNESS, if tap == 0.0 { up - down } else { tap.signum() }));
    what.retain(|(_, v)| *v != 0.0);
    Pushed { what, right: far, held: up != down }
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

    /// Whether what the sticks and triggers move of the plate at `seat` snaps back when they are let go.
    pub(super) fn plate_pad_snaps(&self, seat: Seat) -> bool {
        self.pad_device(seat.ch, seat.slot.unwrap_or(INST_SLOT)).is_some_and(|d| d.snap)
    }

    /// How far each parameter is pushed now.
    fn plate_pad_pushes(&self, pad: &str, since: u64) -> Pushed {
        pushes(&self.ctl.controls.hub, pad, since, self.contraption.pad.tap)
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

    /// `button` of gamepad `pad` pressed: what it does to the plate that holds that pad (none: it is not
    /// one of the plate's, or the pad not held).
    pub(super) fn plate_pad_press(&mut self, pad: &str, button: PadButton) -> Option<Vec<Message>> {
        let (seat, _) = self.plate_pad().filter(|(_, held)| canonical(held) == canonical(pad))?;
        let con = |m: ConMsg| Some(vec![Message::Contraption(m)]);
        match button {
            PadButton::LeftShoulder => con(ConMsg::PadStrike(seat, 0)),
            PadButton::RightShoulder => {
                let bring = self.plate_pad_second(seat, true).1;
                Some(bring.into_iter().chain([Message::Contraption(ConMsg::PadStrike(seat, 1))]).collect())
            }
            PadButton::LeftThumb => con(ConMsg::PadNext(seat, HEADS[0], true)),
            // (Brought in, it is first seen as it is.)
            PadButton::RightThumb => match self.plate_pad_second(seat, true) {
                (true, _) => con(ConMsg::PadNext(seat, HEADS[1], true)),
                (false, bring) => Some(bring.into_iter().collect()),
            },
            PadButton::DPadLeft | PadButton::DPadRight => con(ConMsg::PadNext(seat, MATERIAL, button == PadButton::DPadRight)),
            PadButton::DPadUp | PadButton::DPadDown => {
                self.contraption.pad.tap = if button == PadButton::DPadUp { TAP } else { -TAP };
                Some(Vec::new())
            }
            PadButton::Touchpad => Some(vec![Message::PadMap(PadMapMsg::Spring(seat.ch, seat.slot.unwrap_or(INST_SLOT)))]),
            _ => None,
        }
    }

    /// The next (or the last) material of `id`, round and round, as picked in the panel; named in a toast.
    pub(super) fn plate_pad_next(&mut self, seat: Seat, id: &'static str, on: bool) -> iced::Task<Message> {
        let Some((info, param)) = self.con_info(seat).and_then(|info| Some((info, info.param(id)?))) else { return iced::Task::none() };
        let many = param.choices.len().max(1);
        let now = self.con_value(seat, info, id).round().max(0.0) as usize;
        let next = (now + if on { 1 } else { many - 1 }) % many;
        let whose = HEADS.iter().position(|h| *h == id).map_or("plate".to_string(), |e| format!("exciter {}", e + 1));
        self.status = Some((format!("{whose}: {}", param.choices.get(next).copied().unwrap_or_default()), Instant::now()));
        self.update(Message::Bound(Box::new(BoundEvent {
            axes: self.con_axes(seat, &[id]),
            input: BoundInput::Pick(next),
            host: None,
            apply: Some(Box::new(Message::Contraption(ConMsg::Choose(seat, id, next as f32)))),
        })))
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
        self.ctl.controls.hub.watch(on.is_some() || self.panel_holder().is_some());
        let key = on.as_ref().and_then(|(seat, pad)| Some((self.studio.channel_track(seat.ch)?, seat.slot, pad.clone())));
        if key != self.contraption.pad.held.as_ref().map(|(t, slot, pad, _)| (*t, *slot, pad.clone())) {
            let count = self.ctl.controls.hub.with_raw(|r| r.count);
            self.contraption.pad.held = key.map(|(t, slot, pad)| (t, slot, pad, count));
        }
        let mut out = Vec::new();
        let since = self.contraption.pad.held.as_ref().map_or(0, |h| h.3);
        let mut pushed = on.as_ref().map(|(_, pad)| self.plate_pad_pushes(pad, since)).unwrap_or_default();
        if let Some((seat, _)) = &on
            && pushed.right > 0.0
        {
            let (two, bring) = self.plate_pad_second(*seat, pushed.right >= BRING_IN);
            out.extend(bring);
            if !two {
                pushed.what.retain(|(id, _)| !id.starts_with("exciter2"));
            }
        }
        let seat = on.map(|(seat, _)| seat).filter(|_| !pushed.what.is_empty());
        // Everything at rest (or another plate's turn): what snaps back is back, and the step ends.
        if let Some(mut p) = self.contraption.pad.push.take_if(|p| Some(p.seat) != seat) {
            self.contraption.pad.tap = 0.0;
            if self.plate_pad_snaps(p.seat) {
                p.moves.go(0.0, &Pushed::default(), true, &mut 0.0);
                out.push(self.plate_pad_msg(p.seat, &p.moves.at, XyInput::Drag { dx: 0.0, dy: 0.0, fine: false }));
            }
            out.push(self.plate_pad_msg(p.seat, &p.moves.at, XyInput::End));
            self.contraption.pad.push = Some(p);
            return out;
        }
        let Some((seat, info)) = seat.and_then(|s| Some((s, self.con_info(s)?))) else { return out };
        let mut p = match self.contraption.pad.push.take() {
            Some(p) => p,
            None => Push {
                seat,
                key: self.studio.gesture("gamepad"),
                moves: Moves::default(),
                last: now.checked_sub(FIRST).unwrap_or(now),
                written: None,
            },
        };
        // Its step was closed under it (an undo, another control's edit): on from what is there now.
        let begun = p.moves.at.len();
        if p.written.is_some() && !self.movement.taking() && self.studio.engine.merge_key() != Some(p.key.as_str()) {
            p.moves.at.clear();
        }
        for (id, _) in &pushed.what {
            if !p.moves.at.iter().any(|(i, _)| i == id)
                && let Some(param) = info.param(id)
            {
                let v = self.con_value(seat, info, id);
                let at = param.to_normalized(v);
                p.moves.at.push((*id, at));
                if !p.moves.home.iter().any(|h| h.0 == *id) {
                    p.moves.home.push((*id, at, v));
                }
            }
        }
        // What joins in is pressed: the hand is on it from here (see `movement`).
        if p.moves.at.len() != begun {
            p.written = None;
            out.push(self.plate_pad_msg(seat, &p.moves.at, XyInput::Begin(None)));
        }
        let dt = now.saturating_duration_since(p.last).min(LONGEST).as_secs_f32();
        p.last = now;
        let snaps = self.plate_pad_snaps(seat);
        p.moves.go(dt, &pushed, snaps, &mut self.contraption.pad.tap);
        out.push(self.plate_pad_msg(seat, &p.moves.at, XyInput::Drag { dx: 0.0, dy: 0.0, fine: false }));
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
        let r = p.moves.at.iter().try_for_each(|(id, n)| {
            let home = p.moves.home.iter().find(|h| h.0 == *id && h.1 == *n).map(|h| h.2);
            let Some(v) = home.or_else(|| info.param(id).map(|param| param.from_normalized(*n))) else { return Ok(()) };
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
