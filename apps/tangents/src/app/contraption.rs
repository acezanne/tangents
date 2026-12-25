//! tg-plate and tg-workshop in the app: physical models put together from parts (see
//! `soundcraft_dsp::plugins::contraption`), each a track's instrument or a channel's insert
//! ([`Seat`]); their panels are in `panel::contraption`, their 3D view in `ui::contraption3d`.
//!
//! **The view** floats over the whole window (a header button; escape, its ×, or the button again
//! puts it away): the wheel makes the contraption as large as the window. Presses on it are the
//! hand's: a knock on a plate or a bar, a pull on a stick or a string, a drag on a mark (the
//! transducer, a pickup, an exciter…) which moves the same two parameters its pad does, through
//! the same bound control. Everything well beside it is the app's, as if the view were not there.
//!
//! **The hand** goes to the device as control changes on its track's channel, as tg-pop's does,
//! preceded by which of the track's devices it is on (see `contraption::hand`).
//!
//! **Presets** (tg-workshop's): the toolkit's own and the user's (see `crate::contraptions`);
//! choosing one sets every parameter of the contraption in one undo step.
//!
//! What floats, the bench's part shown and the name being typed are UI state only (not saved).

use super::mixer::{MixMsg, Target};
use super::{Message, Tangents};
use crate::contraptions::{self, Saved};
use crate::model::matrix::Target as Axis;
use crate::model::mix::Channel;
use crate::model::theme::CurveColour;
use crate::ui::contraption3d::{self, Hand, Handle};
use crate::ui::knob::{KnobEvent, KnobInput};
use crate::ui::place_pad::Mark;
use crate::ui::synth_pads::Which;
use crate::ui::theme::{self, Typeset as _};
use crate::ui::xy::XyInput;
use iced::widget::{button, column, container, row, space, stack, text};
use iced::{Alignment, Element, Length, Padding};
use soundcraft_dsp::PluginInfo;
use soundcraft_dsp::plugins::contraption::presets::PRESETS;
use soundcraft_dsp::plugins::contraption::{Contraption, MATERIALS, Spot, Way, hand};
use soundcraft_dsp::plugins::plate::{self, PLATE_ID};
use soundcraft_dsp::plugins::pop::aim_value;
use soundcraft_dsp::plugins::workshop::{self, WORKSHOP_ID};
use soundcraft_engine::model::TrackId;
use std::path::Path;

/// Where a contraption stands: a channel's instrument (no slot), or one of its inserts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Seat {
    pub ch: Channel,
    pub slot: Option<usize>,
}

impl Seat {
    /// The message of parameter `id`'s slider here.
    pub fn knob(self, id: &'static str, input: KnobInput) -> Message {
        match self.slot {
            None => Message::Knob(KnobEvent { id, input }),
            Some(slot) => Message::Mix(MixMsg::Param(Target::Fx(self.ch, slot), id, input)),
        }
    }

    /// The message of the pad of the place `ids` here.
    pub fn pad(self, ids: &'static [&'static str; 2], input: XyInput) -> Message {
        match self.slot {
            None => Message::SynthPad(Which::Place(ids), input),
            Some(slot) => Message::Mix(MixMsg::Place(self.ch, slot, ids, input)),
        }
    }

    /// The message of option `i` of the choice `id` here.
    pub fn pick(self, id: &'static str, i: usize) -> Message {
        match self.slot {
            None => Message::Choice(id, i as f32),
            Some(_) => Message::Contraption(ConMsg::Choose(self, id, i as f32)),
        }
    }
}

/// tg-plate's panel, part by part.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PlatePart {
    Sheet,
    Transducer,
    Pickups,
    Exciters,
    Output,
}

impl PlatePart {
    /// An effect's, in order.
    pub const ALL: [PlatePart; 5] = [PlatePart::Sheet, PlatePart::Transducer, PlatePart::Pickups, PlatePart::Exciters, PlatePart::Output];
    /// An instrument's: no sound comes in, so nothing shakes it but the exciters.
    pub const PLAYED: [PlatePart; 4] = [PlatePart::Sheet, PlatePart::Pickups, PlatePart::Exciters, PlatePart::Output];

    pub fn name(self) -> &'static str {
        match self {
            PlatePart::Sheet => "plate",
            PlatePart::Transducer => "transducer",
            PlatePart::Pickups => "pickups",
            PlatePart::Exciters => "exciters",
            PlatePart::Output => "output",
        }
    }
}

/// tg-workshop's bench, part by part.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Bench {
    #[default]
    Presets,
    Bodies,
    Joints,
    Dampers,
    Exciters,
    Sound,
}

impl Bench {
    pub const ALL: [Bench; 6] = [Bench::Presets, Bench::Bodies, Bench::Joints, Bench::Dampers, Bench::Exciters, Bench::Sound];

    pub fn name(self) -> &'static str {
        match self {
            Bench::Presets => "presets",
            Bench::Bodies => "bodies",
            Bench::Joints => "joints",
            Bench::Dampers => "dampers",
            Bench::Exciters => "exciters",
            Bench::Sound => "in · out",
        }
    }
}

/// One of tg-workshop's presets.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Preset {
    /// `PRESETS[i]`.
    Own(usize),
    /// The user's of that name.
    Mine(String),
}

#[derive(Debug, Clone)]
pub enum ConMsg {
    /// A device's pop-out button: float its contraption, or put it away.
    PopOut(Seat),
    Close,
    /// The hand on the floating contraption.
    Hand(Hand),
    /// A drag on one of its marks: the place it moves.
    Mark(&'static [&'static str; 2], XyInput),
    /// A choice of an insert set.
    Choose(Seat, &'static str, f32),
    /// tg-workshop's body `i` made of `MATERIALS[k]`.
    Material(Seat, usize, usize),
    /// Whose notes strike an insert: another track (and which of its notes), or none, its own.
    Source(Seat, Option<(TrackId, Option<u8>)>),
    /// The bench's part shown.
    Bench(Bench),
    Load(Seat, Preset),
    /// The name to save under, as it is typed.
    Name(String),
    Save(Seat),
    Delete(String),
}

#[derive(Debug, Default)]
pub struct ContraptionState {
    /// The track and slot whose contraption floats in the window.
    pub open: Option<(TrackId, Option<usize>)>,
    pub bench: Bench,
    pub name: String,
    /// The user's contraptions, as last read.
    pub mine: Vec<Saved>,
    /// The plucks and knocks sent so far (each goes out with a value of its own: a controller
    /// that does not change does nothing).
    pub(super) sent: u8,
}

impl ContraptionState {
    pub fn new(data: Option<&Path>) -> ContraptionState {
        ContraptionState { mine: data.map(contraptions::list).unwrap_or_default(), ..ContraptionState::default() }
    }
}

/// Every place tg-plate and tg-workshop have, as the pair of parameters it is.
pub static PLACES: [[&str; 2]; 14] = [
    ["shake_x", "shake_y"],
    ["pickup1_x", "pickup1_y"],
    ["pickup2_x", "pickup2_y"],
    ["exciter1_x", "exciter1_y"],
    ["exciter2_x", "exciter2_y"],
    ["transducer_x", "transducer_y"],
    ["damper1_x", "damper1_y"],
    ["damper2_x", "damper2_y"],
    ["joint1_from_x", "joint1_from_y"],
    ["joint1_to_x", "joint1_to_y"],
    ["joint2_from_x", "joint2_from_y"],
    ["joint2_to_x", "joint2_to_y"],
    ["joint3_from_x", "joint3_from_y"],
    ["joint3_to_x", "joint3_to_y"],
];

/// The place whose first parameter is `x`.
pub fn place(x: &str) -> Option<&'static [&'static str; 2]> {
    PLACES.iter().find(|p| p[0] == x)
}

/// What is placed on `c`'s bodies and which parameters place it, in the order drawn (joints and
/// dampers under the rest). `plate`: tg-plate's, whose transducer's parameters have their own names;
/// `insert`: whether any sound comes in for the transducer to shake it with.
pub fn marks(c: &Contraption, plate: bool, insert: bool) -> Vec<(Mark, Spot, &'static [&'static str; 2])> {
    let mut out: Vec<(Mark, Spot, &str)> = Vec::new();
    for (j, [from, to]) in c.joints.iter().zip([["joint1_from_x", "joint1_to_x"], ["joint2_from_x", "joint2_to_x"], ["joint3_from_x", "joint3_to_x"]])
    {
        if j.hold.index() != 0 {
            out.extend([(Mark::Joint, j.from, from), (Mark::Joint, j.to, to)]);
        }
    }
    out.extend(c.dampers.iter().zip(["damper1_x", "damper2_x"]).filter(|(d, _)| d.amount > 0.0).map(|(d, id)| (Mark::Damper, d.at, id)));
    if insert {
        out.push((Mark::Transducer, c.transducer.at, if plate { "shake_x" } else { "transducer_x" }));
    }
    out.extend(c.pickups.iter().zip(["pickup1_x", "pickup2_x"]).map(|(p, id)| (Mark::Pickup, p.at, id)));
    out.extend(c.exciters.iter().zip(["exciter1_x", "exciter2_x"]).filter(|(e, _)| e.way != Way::None).map(|(e, id)| (Mark::Exciter, e.at, id)));
    out.into_iter().filter(|(_, at, _)| c.there(at)).filter_map(|(m, at, id)| Some((m, at, place(id)?))).collect()
}

/// A share 0 … 1 as a controller's value.
fn cc(v: f32) -> u8 {
    (v.clamp(0.0, 1.0) * 127.0).round() as u8
}

impl Tangents {
    /// The contraption device at `seat`: tg-plate's or tg-workshop's descriptor.
    pub(super) fn con_info(&self, seat: Seat) -> Option<&'static PluginInfo> {
        let plugin = match seat.slot {
            None => self.studio.instrument(self.studio.channel_track(seat.ch)?)?,
            Some(slot) => self.studio.insert(seat.ch, slot)?.plugin,
        };
        soundcraft_dsp::plugin_info(&plugin).filter(|i| crate::mixer::BOTH.contains(&i.id))
    }

    /// The axes of the parameters `ids` of the device at `seat`, one each.
    pub(super) fn con_axes(&self, seat: Seat, ids: &[&str]) -> Vec<Vec<Axis>> {
        match seat.slot {
            None => self.inst_axes(seat.ch, ids),
            Some(slot) => self.fx_axes(seat.ch, slot, ids),
        }
    }

    /// Whether a lane drives parameter `id` of the device at `seat`.
    pub(super) fn con_automated(&self, seat: Seat, id: &str) -> bool {
        match (seat.slot, self.studio.channel_track(seat.ch)) {
            (Some(slot), _) => self.studio.fx_automated(seat.ch, slot, id),
            (None, Some(t)) => self.studio.automated(t).iter().any(|a| a == id),
            _ => false,
        }
    }

    /// Parameter `id` of the device at `seat` as it is now: what the matrix moves it to, what
    /// its lane says at the playhead, else as set.
    pub(super) fn con_value(&self, seat: Seat, info: &'static PluginInfo, id: &str) -> f32 {
        let Some(p) = info.param(id) else { return 0.0 };
        let head = self.player.position();
        let set = match (seat.slot, self.studio.channel_track(seat.ch)) {
            (Some(slot), _) => self.studio.fx_sounding(seat.ch, slot, id, head),
            (None, Some(t)) => self.studio.sounding(t, id, head).or_else(|| self.studio.param_of(t, id)),
            _ => None,
        };
        self.moved_or(&super::bind::knob_press(self.con_axes(seat, &[id])), 0, set.unwrap_or(p.default))
    }

    /// The contraption at `seat` as it is now.
    pub(super) fn con_now(&self, seat: Seat) -> Option<(&'static PluginInfo, Contraption)> {
        let info = self.con_info(seat)?;
        let v = |id: &str| Some(self.con_value(seat, info, id));
        Some((info, if info.id == PLATE_ID { plate::of(v) } else { workshop::of(v) }))
    }

    /// Where the floating contraption stands, while it is there.
    pub(super) fn con_seat(&self) -> Option<Seat> {
        let (t, slot) = self.contraption.open?;
        let seat = Seat { ch: self.channel_of_track(t)?, slot };
        self.con_info(seat).map(|_| seat)
    }

    pub(super) fn con_msg(&mut self, m: ConMsg) {
        match m {
            ConMsg::PopOut(seat) => {
                let now = self.studio.channel_track(seat.ch).map(|t| (t, seat.slot));
                self.contraption.open = if self.contraption.open == now { None } else { now };
                // One thing floats at a time.
                self.object.open = false;
                self.pop.open = None;
            }
            ConMsg::Close => self.contraption.open = None,
            ConMsg::Hand(h) => {
                if let Some((t, slot)) = self.contraption.open.filter(|_| self.con_seat().is_some()) {
                    self.con_hand(t, slot, h);
                }
            }
            ConMsg::Mark(ids, input) => {
                if let Some(seat) = self.con_seat() {
                    // As if its channel were inspected (the instrument's pads are the inspected one's).
                    let _ = self.hot_msg(super::hotspots::HotMsg::Via(seat.ch, Box::new(seat.pad(ids, input))));
                }
            }
            ConMsg::Choose(seat, id, v) => self.con_set(seat, "contraption", &[(id, v)]),
            ConMsg::Material(seat, i, k) => {
                let ids = [
                    ["body1_stiffness", "body1_density", "body1_loss"],
                    ["body2_stiffness", "body2_density", "body2_loss"],
                    ["body3_stiffness", "body3_density", "body3_loss"],
                ];
                if let (Some([stiffness, density, loss]), Some(m)) = (ids.get(i), MATERIALS.get(k)) {
                    self.con_set(seat, "material", &[(stiffness, m.stiffness), (density, m.density), (loss, m.damping)]);
                }
            }
            ConMsg::Source(seat, from) => {
                self.view.popup = None;
                let own = self.studio.channel_track(seat.ch);
                let (track, note) = from.filter(|(t, _)| Some(*t) != own).map_or((0.0, -1.0), |(t, n)| (t.0 as f32, n.map_or(-1.0, f32::from)));
                self.con_set(seat, "struck by", &[("source", track), ("note", note)]);
            }
            ConMsg::Bench(b) => self.contraption.bench = b,
            ConMsg::Load(seat, preset) => {
                let values = match &preset {
                    Preset::Own(i) => PRESETS.get(*i).map(|p| workshop::write(&p.contraption)),
                    Preset::Mine(name) => self.contraption.mine.iter().find(|s| s.name == *name).map(|s| s.values.clone()),
                };
                if let (Some(values), Some(WORKSHOP_ID)) = (values, self.con_info(seat).map(|i| i.id)) {
                    self.con_set(seat, "contraption", &values);
                    if let Preset::Mine(name) = preset {
                        self.contraption.name = name;
                    }
                }
            }
            ConMsg::Name(s) => self.contraption.name = s.chars().take(contraptions::NAME_MAX).collect(),
            ConMsg::Save(seat) => self.con_save(seat),
            ConMsg::Delete(name) => {
                if let Some(s) = self.contraption.mine.iter().find(|s| s.name == name) {
                    let r = contraptions::delete(s);
                    self.report(r);
                    self.con_list();
                }
            }
        }
    }

    /// The user's contraptions read again.
    fn con_list(&mut self) {
        self.contraption.mine = self.data_dir().map(|d| contraptions::list(&d)).unwrap_or_default();
    }

    /// Keeps the contraption at `seat`, as it is set (not as a lane or the matrix has it just
    /// now), under the name typed.
    fn con_save(&mut self, seat: Seat) {
        let Some(name) = contraptions::tidy(&self.contraption.name) else { return };
        let Some(info) = self.con_info(seat).filter(|i| i.id == WORKSHOP_ID) else { return };
        let r = match self.data_dir() {
            None => Err("no data folder to keep it in".to_string()),
            Some(data) => {
                let own = self.studio.channel_track(seat.ch);
                let set = |id: &str| match seat.slot {
                    Some(slot) => self.studio.fx_param(seat.ch, slot, id),
                    None => own.and_then(|t| self.studio.param_of(t, id)),
                };
                let values: Vec<(&'static str, f32)> = info.params.iter().map(|p| (p.id, set(p.id).unwrap_or(p.default))).collect();
                contraptions::save(&data, &name, &values)
            }
        };
        self.report(r);
        self.contraption.name = name;
        self.con_list();
    }

    /// Parameters of the device at `seat` set together: one undo step.
    fn con_set(&mut self, seat: Seat, what: &str, values: &[(&str, f32)]) {
        if self.con_info(seat).is_none() {
            return;
        }
        let own = self.studio.channel_track(seat.ch);
        let r = self.studio.action(what, |s, k| {
            values.iter().try_for_each(|(id, v)| match (seat.slot, own) {
                (Some(slot), _) => s.set_fx_param(k, seat.ch, slot, id, *v),
                (None, Some(t)) => s.set_param_of(k, t, id, *v),
                _ => Ok(()),
            })
        });
        self.report(r);
    }

    /// What the hand did, to the device in `slot` of track `t` (its instrument: none).
    fn con_hand(&mut self, t: TrackId, slot: Option<usize>, h: Hand) {
        let ch = self.studio.audition_channel(t);
        let device = slot.map_or(hand::INSTRUMENT, |s| u8::try_from(s).unwrap_or(hand::INSTRUMENT - 1).min(hand::INSTRUMENT - 1));
        self.contraption.sent = self.contraption.sent % 127 + 1;
        let n = self.contraption.sent;
        let body = |b: usize| u8::try_from(b).unwrap_or(0);
        let aim = |a: f32| aim_value(2.0 * a - 1.0);
        let done: [Option<(u8, u8)>; 6] = match h {
            Hand::Grab => [Some((hand::HOLD, 127)), None, None, None, None, None],
            Hand::Drop => [Some((hand::HOLD, 0)), None, None, None, None, None],
            Hand::Knock { body: b, at, strength } => [
                Some((hand::BODY, body(b))),
                Some((hand::X, aim(at[0]))),
                Some((hand::Y, aim(at[1]))),
                Some((hand::HARD, cc(strength))),
                Some((hand::KNOCK, n)),
                None,
            ],
            Hand::Twang { body: b, at, strength } => [
                Some((hand::BODY, body(b))),
                Some((hand::X, aim(at[0]))),
                Some((hand::Y, aim(at[1]))),
                Some((hand::HARD, cc(strength))),
                Some((hand::PLUCK, n)),
                None,
            ],
            Hand::Pull { body: b, pull, height } => [
                Some((hand::HOLD, 0)),
                Some((hand::BODY, body(b))),
                Some((hand::X, aim_value(pull[0]))),
                Some((hand::Y, aim_value(pull[1]))),
                Some((hand::HARD, cc(height))),
                Some((hand::PLUCK, n)),
            ],
        };
        self.audition.control(ch, hand::DEVICE, device);
        for (c, v) in done.into_iter().flatten() {
            self.audition.control(ch, c, v);
        }
    }

    /// Escape puts the floating contraption away: whether it did.
    pub(super) fn con_escape(&mut self) -> bool {
        self.contraption.open.take().is_some()
    }

    /// The window's floating layer, while a contraption is out.
    pub(super) fn con_layer(&self) -> Option<Element<'_, Message>> {
        let seat = self.con_seat()?;
        let (info, c) = self.con_now(seat)?;
        let track = self.studio.channel_track(seat.ch)?;
        let plate = info.id == PLATE_ID;
        let marks = marks(&c, plate, seat.slot.is_some());
        let handles = marks.iter().map(|(mark, at, _)| Handle { mark: *mark, body: at.body.unwrap_or(0), at: [at.x, at.y] }).collect();
        let axes: Vec<_> = marks.iter().map(|(_, _, ids)| (*ids, self.con_axes(seat, *ids))).collect();
        // What was struck last, on the track's own channel or a live key.
        let channel = self.studio.audition_channel(track).saturating_sub(1);
        let kick = self.audition.held().last_strike_on(|_, c| c == channel).map(|(when, velocity)| (when, f32::from(velocity.min(127)) / 127.0));
        // An insert's sheet shivers with what its channel plays.
        let shake = if seat.slot.is_some() && self.player.is_playing() { self.meters.tracks.get(&track).map_or(0.0, |m| m.level) } else { 0.0 };
        let view = contraption3d::View {
            contraption: c,
            springs: !plate,
            body: self.channel_color(seat.ch),
            inlay: theme::curve_ink(CurveColour::Pink),
            dark: theme::is_dark(),
            handles,
            kick,
            shake,
            on_hand: |h| Message::Contraption(ConMsg::Hand(h)),
            on_mark: Box::new(move |i, input| match axes.get(i) {
                Some((ids, axes)) => super::bind::mark_msg(axes.clone(), input, Message::Contraption(ConMsg::Mark(ids, input))),
                None => Message::Contraption(ConMsg::Hand(Hand::Drop)),
            }),
        };
        let bar = container(Self::con_bar(info, seat, plate))
            .center_x(Length::Fill)
            .padding(Padding { top: theme::TOOLBAR_TOP + theme::TOOLBAR_H + 8.0, ..Padding::ZERO });
        Some(stack![contraption3d::view(view), column![bar]].width(Length::Fill).height(Length::Fill).into())
    }

    /// The quiet line over the contraption: its name, what the hand can do, close.
    fn con_bar<'a>(info: &'static PluginInfo, seat: Seat, plate: bool) -> Element<'a, Message> {
        let faint = |s: &'static str| text(s).type_size(theme::CAPTION).color(theme::text_faint()).wrapping(text::Wrapping::None);
        let words =
            if plate { "knock it · drag the marks · scroll to scale it" } else { "knock or pull it · drag the marks · scroll to scale it" };
        let what = if seat.slot.is_some() { "effect" } else { "instrument" };
        let close = button(text("×").type_size(theme::TEXT_SM).color(theme::text_dim()))
            .padding([1, 7])
            .style(theme::menu_item(false))
            .on_press(Message::Contraption(ConMsg::Close));
        let r = row![
            text(info.name).type_size(theme::CAPTION).color(theme::text_dim()),
            faint(what),
            space().width(6),
            faint(words),
            space().width(4),
            close
        ]
        .spacing(6)
        .align_y(Alignment::Center);
        container(r).padding([2, 8]).align_y(Alignment::Center).style(theme::popover).into()
    }

    /// The look-only instance's steps: `plate` (the first instrument plays tg-plate, its
    /// inspector shown), `plate-fx` (tg-plate on the first instrument's track as an effect),
    /// `workshop` (the first instrument plays tg-workshop), `workshop:<preset>` (so, with one of
    /// its own presets by number), `workshop-<bench>` (so, that part of the bench); each with
    /// `-open` after it: its contraption floating.
    pub(super) fn look_contraption(&mut self, what: &str) -> bool {
        use super::inst_switch::{InstMsg, Pos};
        let (what, open) = what.strip_suffix("-open").map_or((what, false), |w| (w, true));
        let ch = Channel::Inst(0);
        let _ = self.update(Message::Mix(MixMsg::Tab(ch)));
        let t = self.studio.synth;
        let seat = if what == "plate-fx" {
            let _ = self.update(Message::Mix(MixMsg::AddFx(PLATE_ID.into())));
            Seat { ch, slot: self.studio.effects(ch).last().map(|f| f.slot) }
        } else {
            let pos = if what == "plate" { Pos::Plate } else { Pos::Workshop };
            let _ = self.update(Message::Inst(InstMsg::Pick(t.0, pos)));
            Seat { ch, slot: None }
        };
        match what.strip_prefix("workshop") {
            None if !matches!(what, "plate" | "plate-fx") => return false,
            None | Some("") => {}
            Some(rest) => {
                if let Some(i) = rest.strip_prefix(':').and_then(|n| n.parse().ok()) {
                    self.con_msg(ConMsg::Load(seat, Preset::Own(i)));
                } else if let Some(b) = Bench::ALL.into_iter().find(|b| rest.strip_prefix('-') == Some(b.name())) {
                    self.contraption.bench = b;
                } else if rest == "-sound" {
                    self.contraption.bench = Bench::Sound;
                } else {
                    return false;
                }
            }
        }
        if open {
            self.contraption.open = Some((t, seat.slot));
        }
        true
    }
}

#[cfg(test)]
mod tests;
