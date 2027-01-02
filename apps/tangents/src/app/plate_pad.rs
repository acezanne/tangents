//! tg-plate played with a gamepad, while its gamepad icon is on (see `pad_map` for the icon, and what
//! holding the pad means for its other mappings):
//!
//! - the left stick pushes exciter 1 over the plate and the right one exciter 2, as the plate is seen: up is away
//!   from the eye however the model is turned. Faster the further it is pushed; let go, the exciter stays where it is;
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
//! **A cymbal** is played with its bumpers and triggers, the pad's left side exciter 1 and its right
//! side exciter 2:
//!
//! - a bumper strikes, and held it goes on striking on the device's `pulse`, which keeps the time itself (see
//!   the rig's `hand::HELD`);
//! - a trigger pulled alone, from a twentieth of its way on, is the fingers that keep the stick bouncing: a roll, in its own
//!   time and faster the further it is pulled, or on the song's lines if the device's `roll` says so (the device
//!   keeps the time, see the rig's `hand::ROLL`). With the bumper held it is how hard the
//!   exciter is pushed back down as it bounces: from what the panel's rebound says at rest to all the way,
//!   always back with the trigger;
//! - the touchpad pressed grabs it, which damps it until it is let go (snap back has its switch in the panel);
//! - the sticks pressed and the d-pad do what they do on the sheet, and a right trigger brings in
//!   the second exciter as the right bumper does.
//!
//! What a bumper or a trigger goes on striking is kept in the events lane on its very beat.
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
use soundcraft_dsp::plugins::contraption::cymbal::on_it;
use soundcraft_dsp::plugins::contraption::{EXCITER_NOTE, EXCITERS, Kind, PULSE, PULSE_QUARTERS, pressed_pulse, roll};
use soundcraft_engine::model::TrackId;
use std::time::{Duration, Instant};

/// What the pad moves: each exciter's place, the plate's size and thickness, then what it goes through
/// the choices of, and a cymbal's exciters' rebound.
pub(crate) const MOVED: [&str; 11] =
    ["exciter1_x", "exciter1_y", "exciter2_x", "exciter2_y", SIZE, THICKNESS, HEADS[0], HEADS[1], MATERIAL, REBOUND[0], REBOUND[1]];
pub(crate) const REBOUND: [&str; 2] = ["exciter1_rebound", "exciter2_rebound"];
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
/// How far a trigger is pulled before its exciter rolls, and how far back before it stops.
const ROLLS: f32 = 0.05;
const STILLS: f32 = 0.03;
/// A beat this near after the last strike (of the time between two) is that strike, as the device has it.
const SAME: f64 = 0.4;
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
    /// The undo steps there were before it, and whether its own is open still as it ends.
    steps: usize,
    open: bool,
}

/// A cymbal's exciters held down by their bumpers.
#[derive(Debug)]
struct Down {
    seat: Seat,
    on: [bool; EXCITERS],
    beats: [Beat; EXCITERS],
}

/// A cymbal's exciters rolled by their triggers.
#[derive(Debug, Default)]
struct Rolls {
    seat: Option<Seat>,
    press: [f32; EXCITERS],
    /// How far each is from one stroke to the next (0 … 1), and on the song's lines since when.
    phase: [f64; EXCITERS],
    beats: Option<[Beat; EXCITERS]>,
    last: Option<Instant>,
}

/// When something held struck last, and the number of the song's line it was at (while it plays).
#[derive(Clone, Copy, Debug)]
pub(super) struct Beat {
    last: Instant,
    line: i64,
}

#[derive(Debug, Default)]
pub struct PlatePad {
    down: Option<Down>,
    /// The cymbal the touchpad holds.
    grabs: Option<Seat>,
    /// How hard the exciters are rolled (0: not), on which plate, and how far each is from one stroke to the next.
    rolls: Rolls,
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
    /// How far the triggers are pulled, and whether the bumpers are down.
    pub triggers: [f32; EXCITERS],
    pub down: [bool; EXCITERS],
    /// How hard the exciters are rolled (0: not).
    pub rolls: [f32; EXCITERS],
    /// Whether the touchpad is pressed.
    pub grab: bool,
    /// It is a cymbal that is played.
    pub round: bool,
    /// Whether the d-pad is held up or down.
    pub held: bool,
}

impl Moves {
    /// On by `dt` seconds as things are `pushed`, or (`snaps`) as far from home as they are; `tap`: what is
    /// left of a tap of the d-pad, which goes all its way however soon it is let go.
    pub fn go(&mut self, dt: f32, pushed: &Pushed, snaps: bool, tap: &mut f32) {
        (0..EXCITERS).for_each(|e| self.place(e, dt, pushed, snaps));
        for (id, at) in &mut self.at {
            if MOVED[..2 * EXCITERS].contains(id) {
                continue;
            }
            let v = pushed.what.iter().find(|(i, _)| i == id).map_or(0.0, |(_, v)| *v);
            let mut by = v * speed(id) * dt;
            if *id == THICKNESS {
                if by.abs() < tap.abs() {
                    *tap -= by;
                } else if *tap != 0.0 {
                    by = if pushed.held { by } else { *tap };
                    *tap = 0.0;
                }
            } else if snaps || REBOUND.contains(id) {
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

    /// Exciter `e` the way its stick is pushed, or (`snaps`) as far from home towards the edge.
    fn place(&mut self, e: usize, dt: f32, pushed: &Pushed, snaps: bool) {
        let ids = [MOVED[2 * e], MOVED[2 * e + 1]];
        let of = |list: &[(&'static str, f32)], id| list.iter().find(|(i, _)| *i == id).map(|(_, v)| *v);
        let was = ids.map(|id| of(&self.at, id));
        let push = ids.map(|id| of(&pushed.what, id).unwrap_or(0.0));
        let home = ids.map(|id| self.home.iter().find(|h| h.0 == id).map(|h| h.1));
        let mut to = was.map(|v| v.unwrap_or(0.5));
        if snaps {
            let from = [0, 1].map(|k| home[k].unwrap_or(to[k]));
            let far = push[0].hypot(push[1]);
            to = from;
            if far > 0.0 {
                let way = push.map(|p| p / far);
                let reach = reach(from, way, pushed.round);
                to = [0, 1].map(|k| from[k] + way[k] * reach * far.min(1.0));
            }
        } else {
            to = [0, 1].map(|k| to[k] + push[k] * dt / NUDGE_SECONDS);
        }
        let to = if pushed.round && push != [0.0; 2] { on_it(to[0], to[1]).map(|v| 0.5 + 0.5 * v) } else { to };
        for (id, at) in &mut self.at {
            if let Some(k) = ids.iter().position(|i| i == id) {
                *at = to[k].clamp(0.0, 1.0);
            }
        }
    }

    /// Everything let go: back home with all that does not stay. Whether anything does that.
    pub fn let_go(&mut self, snaps: bool) -> bool {
        if snaps {
            self.go(0.0, &Pushed::default(), true, &mut 0.0);
            return true;
        }
        let mut back = false;
        for (id, at) in self.at.iter_mut().filter(|(id, _)| REBOUND.contains(id)) {
            *at = self.home.iter().find(|h| h.0 == *id).map_or(*at, |h| h.1);
            back = true;
        }
        back
    }

    /// Whether everything is where it was before.
    fn is_home(&self) -> bool {
        self.at.iter().all(|(id, at)| self.home.iter().any(|h| h.0 == *id && h.1 == *at))
    }
}

/// How far it is from `from` to the edge going `way` (a length of 1), on a square or (`round`) the disc in it.
fn reach(from: [f32; 2], way: [f32; 2], round: bool) -> f32 {
    if round {
        let p = from.map(|v| v - 0.5);
        let (along, out) = (p[0] * way[0] + p[1] * way[1], p[0] * p[0] + p[1] * p[1]);
        return ((along * along + 0.25 - out).max(0.0).sqrt() - along).max(0.0);
    }
    let side = |k: usize| match way[k] {
        w if w > 1e-6 => (1.0 - from[k]) / w,
        w if w < -1e-6 => -from[k] / w,
        _ => f32::INFINITY,
    };
    side(0).min(side(1)).max(0.0)
}

/// A stick's push as it is seen (right, and up: away from the eye) as one over the plate: its view turned by
/// `yaw`, itself `shape` times as wide as deep.
pub(crate) fn over_plate([right, away]: [f32; 2], yaw: f32, shape: f32) -> [f32; 2] {
    let ((s, c), wide) = (yaw.sin_cos(), shape.max(0.01).sqrt());
    let [x, y] = [(right * c + away * s) / wide, (away * c - right * s) * wide];
    // (As far as the stick is: it is the way that is seen so.)
    let far = if x == 0.0 && y == 0.0 { 1.0 } else { right.hypot(away) / x.hypot(y) };
    [x * far, y * far]
}

/// How hard each exciter is rolled by its trigger, pulled so far (0: not), having been rolled `was`.
pub(crate) fn rolled(triggers: [f32; EXCITERS], was: [f32; EXCITERS]) -> [f32; EXCITERS] {
    std::array::from_fn(|e| {
        let on = triggers[e] >= if was[e] > 0.0 { STILLS } else { ROLLS };
        if on { ((triggers[e] - STILLS) / (1.0 - STILLS)).clamp(0.01, 1.0) } else { 0.0 }
    })
}

/// How fast `id` goes, pushed all the way (travel a second).
pub(crate) fn speed(id: &str) -> f32 {
    if id == SIZE || id == THICKNESS { 1.0 / SIZE_SECONDS } else { 1.0 / NUDGE_SECONDS }
}

/// What a pad plays: whether a cymbal, how its view is turned (none: it is not seen in one) and the plate's shape,
/// and how hard its exciters are rolled already.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Plays {
    pub round: bool,
    pub yaw: Option<f32>,
    pub shape: f32,
    pub rolls: [f32; EXCITERS],
}

/// How far gamepad `pad` pushes each parameter now, by what `hub` has of it since `since`; `tap`: what is
/// left of a tap of the d-pad; `plays`: what.
pub(crate) fn pushes(hub: &crate::controls::Hub, pad: &str, since: u64, tap: f32, plays: Plays) -> Pushed {
    let round = plays.round;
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
        let push = plays.yaw.map_or([x, y], |yaw| over_plate([x, y], yaw, if round { 1.0 } else { plays.shape }));
        what.extend(ids.into_iter().zip(push).map(|(id, v)| (id, v * far)));
    }
    let pulled = [Side::Left, Side::Right].map(|side| at(PadInput::Trigger { side }));
    let triggers = pulled.map(|v| dead_zone(v, TRIGGER_REST));
    let down = [PadButton::LeftShoulder, PadButton::RightShoulder].map(|button| at(PadInput::Button { button }) >= 0.5);
    let rolls = if round { rolled(pulled, plays.rolls) } else { [0.0; EXCITERS] };
    if round {
        what.extend((0..EXCITERS).filter(|e| down[*e] || rolls[*e] == 0.0).map(|e| (REBOUND[e], triggers[e])));
    } else {
        what.push((SIZE, triggers[1].powi(2) - triggers[0].powi(2)));
    }
    let [up, down_] = [PadButton::DPadUp, PadButton::DPadDown].map(|button| at(PadInput::Button { button }).round());
    what.push((THICKNESS, if tap == 0.0 { up - down_ } else { tap.signum() }));
    // (On a cymbal both of a place's numbers move, whichever way it is pushed: at its rim the one goes with the other.)
    let moves = |id: &str| what.iter().any(|(i, v)| *v != 0.0 && (*i == id || round && MOVED[..4].contains(&id) && i.starts_with(&id[..8])));
    let what = what.iter().copied().filter(|(id, _)| moves(id)).collect();
    let grab = at(PadInput::Button { button: PadButton::Touchpad }) >= 0.5;
    Pushed { what, right: far, held: up != down_, triggers, rolls, down, grab, round }
}

impl Tangents {
    /// The tg-plate the gamepad plays, and that pad.
    fn plate_pad(&self) -> Option<(Seat, String)> {
        let h = self.pad_holder().filter(|h| h.layout == PLATE.plugin)?;
        let slot = Some(usize::from(h.slot)).filter(|s| *s != INST_SLOT);
        Some((Seat { ch: self.channel_of_track(TrackId(h.track))?, slot }, h.pad))
    }

    /// Whether a stick or a trigger is moving something, or a bumper is held (frames wanted).
    pub(super) fn plate_pad_moving(&self) -> bool {
        self.contraption.pad.push.is_some()
            || self.contraption.pad.down.is_some()
            || self.contraption.pad.grabs.is_some()
            || self.contraption.pad.rolls.seat.is_some()
            || self.contraption.playing.is_some()
    }

    /// Whether the plate at `seat` is a cymbal.
    pub(super) fn plate_pad_round(&self, seat: Seat) -> bool {
        self.con_now(seat).is_some_and(|(_, c)| c.bodies[0].kind == Kind::Cymbal)
    }

    /// Whether what the sticks and triggers move of the plate at `seat` snaps back when they are let go.
    pub(super) fn plate_pad_snaps(&self, seat: Seat) -> bool {
        self.pad_device(seat.ch, seat.slot.unwrap_or(INST_SLOT)).is_some_and(|d| d.snap)
    }

    /// How far each parameter is pushed now.
    fn plate_pad_pushes(&self, seat: Seat, pad: &str, since: u64) -> Pushed {
        // (Seen as the floating model stands; put away, as its map in the panel.)
        let yaw = self.contraption.eye.now().filter(|_| self.con_is_out(seat)).map(|s| s.turn[0]);
        let shape = self.con_info(seat).map_or(1.0, |info| self.con_value(seat, info, "shape"));
        let plays = Plays { round: self.plate_pad_round(seat), yaw, shape, rolls: self.contraption.pad.rolls.press };
        pushes(&self.ctl.controls.hub, pad, since, self.contraption.pad.tap, plays)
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
            PadButton::Touchpad if self.plate_pad_round(seat) => {
                self.plate_pad_grab(Some(seat));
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
        let mut pushed = on.as_ref().map(|(seat, pad)| self.plate_pad_pushes(*seat, pad, since)).unwrap_or_default();
        if let Some((seat, _)) = &on
            && (pushed.right > 0.0 || pushed.round && pushed.triggers[1] > 0.0)
        {
            let wanted = pushed.right >= BRING_IN || pushed.round && pushed.triggers[1] > 0.0;
            let (two, bring) = self.plate_pad_second(*seat, wanted);
            out.extend(bring);
            if !two {
                pushed.what.retain(|(id, _)| !id.starts_with("exciter2"));
            }
        }
        let holds = on.as_ref().map(|(seat, _)| *seat).filter(|_| pushed.round);
        self.plate_pad_hold(holds, pushed.down, now);
        self.plate_pad_roll(holds, &pushed, now);
        self.plate_pad_grab(holds.filter(|_| pushed.grab));
        let seat = on.map(|(seat, _)| seat).filter(|_| !pushed.what.is_empty());
        // Everything at rest (or another plate's turn): what snaps back is back, and the step ends.
        if let Some(mut p) = self.contraption.pad.push.take_if(|p| Some(p.seat) != seat) {
            self.contraption.pad.tap = 0.0;
            p.open = self.studio.engine.merge_key() == Some(p.key.as_str());
            if p.moves.let_go(self.plate_pad_snaps(p.seat)) {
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
                steps: self.studio.engine.undo_history().len(),
                open: false,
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

    /// The device told how hard its exciters are rolled, and what they have struck since the last tick kept in
    /// the events lane: what the device does, worked out once more.
    fn plate_pad_roll(&mut self, seat: Option<Seat>, pushed: &Pushed, now: Instant) {
        let mut was = std::mem::take(&mut self.contraption.pad.rolls);
        let want = seat.filter(|_| pushed.rolls != [0.0; EXCITERS]);
        if let Some(old) = was.seat.filter(|old| want != Some(*old)) {
            (0..EXCITERS).filter(|e| was.press[*e] > 0.0).for_each(|e| self.plate_pad_rolls(old, e, 0.0));
            was = Rolls::default();
        }
        let Some((seat, t)) = want.and_then(|seat| Some((seat, self.studio.channel_track(seat.ch)?))) else { return };
        let Some((info, c)) = self.con_now(seat) else { return };
        let in_time = self.con_value(seat, info, "roll") >= 0.5;
        let seconds = was.last.map_or(0.0, |last| now.saturating_duration_since(last).as_secs_f64());
        let mut beats = was.beats.unwrap_or([self.beat_at(1.0, now); EXCITERS]);
        for e in 0..EXCITERS {
            let (before, press) = (was.press[e], pushed.rolls[e]);
            if before != press {
                self.plate_pad_rolls(seat, e, press);
            }
            if press == 0.0 {
                continue;
            }
            // (As the device is told it, in 127 steps.)
            let press = (press * 127.0).round() / 127.0;
            let (gap, hard) = roll(press, c.exciters[e].tip, c.exciters[e].weight);
            let pulse = PULSE_QUARTERS[pressed_pulse(press)];
            if pushed.down[e] {
                (was.phase[e], beats[e]) = (0.0, self.beat_at(pulse, now));
                continue;
            }
            let ago = if before == 0.0 {
                (was.phase[e], beats[e]) = (0.0, self.beat_at(pulse, now));
                Some(0.0)
            } else if in_time {
                self.beat_due(pulse, &mut beats[e], now)
            } else {
                was.phase[e] += seconds / gap;
                let struck = was.phase[e] >= 1.0;
                was.phase[e] = was.phase[e].fract();
                struck.then(|| was.phase[e] * gap * self.studio.bpm() / 60.0)
            };
            if let (Some(ago), true, Ok(n)) = (ago, self.con_whose_project(), u8::try_from(e)) {
                self.events_knock(t, seat.slot, EXCITER_NOTE + n, (STRIKE * hard * 127.0).round() as u8, ago);
            }
        }
        self.contraption.pad.rolls = Rolls { seat: Some(seat), press: pushed.rolls, phase: was.phase, beats: Some(beats), last: Some(now) };
    }

    fn plate_pad_rolls(&mut self, seat: Seat, exciter: usize, press: f32) {
        if let Some(t) = self.studio.channel_track(seat.ch) {
            self.con_send(t, seat.slot, Hand::Roll { exciter, press, strength: STRIKE });
        }
    }

    /// The device told which exciters are held, and what they have struck on its beats since the last tick
    /// kept in the events lane.
    fn plate_pad_hold(&mut self, seat: Option<Seat>, down: [bool; EXCITERS], now: Instant) {
        let mut was = self.contraption.pad.down.take();
        let want = seat.filter(|_| down.contains(&true));
        if let Some(old) = was.take_if(|old| want != Some(old.seat)) {
            self.plate_pad_held(old.seat, [false; EXCITERS]);
        }
        let Some(seat) = want else { return };
        let pulse = self.plate_pad_pulse(Some(seat));
        let fresh = self.beat_at(pulse, now);
        let on = was.as_ref().map_or([false; EXCITERS], |w| w.on);
        if on != down {
            self.plate_pad_held(seat, down);
        }
        let mut beats = was.map_or([fresh; EXCITERS], |w| w.beats);
        for (e, beat) in beats.iter_mut().enumerate().filter(|(e, _)| down[*e]) {
            if !on[e] {
                *beat = fresh;
            } else if let Some(ago) = self.beat_due(pulse, beat, now)
                && self.con_whose_project()
                && let (Some(t), Ok(e)) = (self.studio.channel_track(seat.ch), u8::try_from(e))
            {
                self.events_knock(t, seat.slot, EXCITER_NOTE + e, (STRIKE * 127.0).round() as u8, ago);
            }
        }
        self.contraption.pad.down = Some(Down { seat, on: down, beats });
    }

    /// A strike `now` of what strikes on every `pulse` quarter notes, for [`Self::beat_due`].
    pub(super) fn beat_at(&self, pulse: f64, now: Instant) -> Beat {
        let line = self.sec_playing().then(|| (self.sec_beat() / pulse).floor() as i64);
        Beat { last: now, line: line.unwrap_or(0) }
    }

    /// Whether what strikes on every `pulse` quarter notes did since `beat`, which then is that strike: how many
    /// quarter notes ago it did.
    pub(super) fn beat_due(&self, pulse: f64, beat: &mut Beat, now: Instant) -> Option<f64> {
        let a_second = (self.studio.bpm() / 60.0 / pulse).max(1e-6);
        let since = now.saturating_duration_since(beat.last).as_secs_f64() * a_second;
        let ago = if self.sec_playing() {
            let at = self.sec_beat() / pulse;
            let line = at.floor() as i64;
            let new = std::mem::replace(&mut beat.line, line) != line;
            new.then(|| at - at.floor()).filter(|ago| since - ago >= SAME)
        } else {
            (since >= 1.0).then(|| since - since.floor())
        }?;
        beat.last = now.checked_sub(Duration::from_secs_f64(ago / a_second)).unwrap_or(now);
        Some(ago * pulse)
    }

    /// The time between two strikes of a held exciter of the plate at `seat`, quarter notes.
    pub(super) fn plate_pad_pulse(&self, seat: Option<Seat>) -> f64 {
        let which = seat
            .and_then(|seat| Some((seat, self.con_info(seat)?)))
            .map_or(PULSE, |(seat, info)| self.con_value(seat, info, "pulse").round().max(0.0) as usize);
        PULSE_QUARTERS.get(which).copied().unwrap_or(PULSE_QUARTERS[PULSE])
    }

    /// The touchpad's hand holds the cymbal at `seat` (none: it lets go).
    fn plate_pad_grab(&mut self, seat: Option<Seat>) {
        if seat == self.contraption.pad.grabs {
            return;
        }
        for (seat, hand) in [(self.contraption.pad.grabs, Hand::Drop), (seat, Hand::Grab)] {
            if let Some((seat, t)) = seat.and_then(|seat| Some((seat, self.studio.channel_track(seat.ch)?))) {
                self.con_send(t, seat.slot, hand);
            }
        }
        self.contraption.pad.grabs = seat;
    }

    fn plate_pad_held(&mut self, seat: Seat, on: [bool; EXCITERS]) {
        if let Some(t) = self.studio.channel_track(seat.ch) {
            self.con_hand(t, seat.slot, Hand::Held { on, strength: STRIKE });
        }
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
                let push = self.contraption.pad.push.take();
                self.studio.end_gesture();
                // On a cymbal all is back where it was (triggers that only bounced a stick): no step to undo is
                // left of it.
                if let Some(p) = push.filter(|p| p.open && !self.movement.taking() && self.studio.engine.undo_history().len() == p.steps + 1)
                    && self.plate_pad_round(p.seat)
                    && !p.moves.at.iter().any(|(id, _)| self.con_automated(p.seat, id))
                    && p.moves.is_home()
                {
                    let r = self.studio.undo().map(|_| ());
                    self.report(r);
                    self.drop_redo();
                }
            }
            _ => {}
        }
    }

    fn plate_pad_write(&mut self) {
        let Some(p) = self.contraption.pad.push.take() else { return };
        let Some((info, own)) = self.con_info(p.seat).zip(self.studio.channel_track(p.seat.ch)) else { return };
        let at = self.write_at();
        let from = p.written.filter(|_| self.player.is_playing());
        let values = p.moves.at.iter().filter_map(|(id, n)| {
            let home = p.moves.home.iter().find(|h| h.0 == *id && h.1 == *n).map(|h| h.2);
            Some((*id, home.or_else(|| info.param(id).map(|param| param.from_normalized(*n)))?))
        });
        self.con_write(p.seat, own, p.key.as_str(), &values.collect::<Vec<_>>(), (at, from));
        self.contraption.pad.push = Some(Push { written: Some(at), ..p });
    }

    /// Parameters of the device at `seat`, on track `own`, moved together by a gesture `key`: on their lanes, those
    /// that have one, `at` the playhead (and from where it was the last time), else as they are set.
    pub(super) fn con_write(&mut self, seat: Seat, own: TrackId, key: &str, values: &[(&str, f32)], (at, from): (i64, Option<i64>)) {
        let ch = seat.ch;
        let r = values.iter().try_for_each(|(id, v)| {
            let lane = self.con_automated(seat, id) && !self.movement.taking();
            match (seat.slot, lane) {
                (Some(slot), true) => self.studio.write_fx_point(key, (ch, slot), id, at, *v, from),
                (Some(slot), false) => self.studio.set_fx_param(key, ch, slot, id, *v),
                (None, true) => self.studio.write_point_of(key, own, id, at, *v, from).map(drop),
                (None, false) => self.studio.set_param_of(key, own, id, *v),
            }
        });
        self.report(r);
    }
}

#[cfg(test)]
mod tests;
