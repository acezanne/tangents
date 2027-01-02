//! tg-plate and tg-workshop in the app: physical models put together from parts (see
//! `soundcraft_dsp::plugins::contraption`), each a track's instrument or a channel's insert
//! ([`Seat`]); their panels are in `panel::contraption`, their 3D view in `ui::contraption3d`.
//!
//! **The view** floats over the whole window from when the device is chosen, added or switched on
//! (the panel's first row, escape or its × put it away, the row brings it back): the wheel makes
//! the contraption as large as the window. Presses on it are the hand's: a knock on a plate or a bar,
//! a pull on a stick or a string, an exciter's spring, a drag on a mark (the transducer, a pickup,
//! an exciter…) which moves the same two parameters its pad does, through the same bound control.
//! Everything well beside it is the app's, as if the view were not there. Under it are a few of the
//! device's controls and the aura: how far the arrangement round it is dimmed (never the toolbar,
//! the rail or the panel), and whether the notes that strike it are seen to; the two are kept in the prefs.
//!
//! **The hand** goes to the device as control changes on its track's channel, as tg-pop's does,
//! preceded by which of the track's devices it is on (see `contraption::hand`).
//!
//! **Presets** (tg-workshop's): the toolkit's own and the user's (see `crate::contraptions`);
//! choosing one sets every parameter of the contraption in one undo step.
//!
//! What floats and how it stands are kept with the project ([`Tangents::float_again`]); the tab and
//! the bench's part shown and the name being typed are UI state only (not saved).

use super::bind::{BoundEvent, BoundInput};
use super::mixer::{MixMsg, Target};
use super::plate_pad::{Beat, PlatePad};
use super::{Message, Tangents};
use crate::contraptions::{self, Saved};
use crate::model::matrix::Target as Axis;
use crate::model::mix::Channel;
use crate::model::project::{Floating, Prefs};
use crate::model::theme::CurveColour;
use crate::ui::contraption3d::mics::Grip;
use crate::ui::contraption3d::{self, Air, Hand, Handle, Wheel, float, scene};
use crate::ui::knob::{KnobEvent, KnobInput};
use crate::ui::object3d::camera::Eye;
use crate::ui::place_pad::Mark;
use crate::ui::synth_pads::Which;
use crate::ui::theme;
use crate::ui::xy::XyInput;
use iced::Element;
use soundcraft_dsp::PluginInfo;
use soundcraft_dsp::plugins::contraption::presets::PRESETS;
use soundcraft_dsp::plugins::contraption::{
    Contraption, ContraptionReading, EXCITER_NOTE, Kind, MANUALLY, MATERIALS, Notes, Spot, Way, hand, note_at,
};
use soundcraft_dsp::plugins::plate::{self, PLATE_ID};
use soundcraft_dsp::plugins::pop::aim_value;
use soundcraft_dsp::plugins::workshop::{self, WORKSHOP_ID};
use soundcraft_engine::model::TrackId;
use soundcraft_mix::INSTRUMENT_SLOT;
use std::path::Path;
use std::time::Instant;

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

/// tg-plate's panel, tab by tab.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PlateTab {
    #[default]
    Sheet,
    Exciters,
    Pickups,
}

impl PlateTab {
    pub const ALL: [PlateTab; 3] = [PlateTab::Sheet, PlateTab::Exciters, PlateTab::Pickups];

    /// Its name; `insert`: whether sound comes in, for the transducer to shake the plate with.
    pub fn name(self, insert: bool) -> &'static str {
        match self {
            PlateTab::Sheet if insert => "plate & transducer",
            PlateTab::Sheet => "plate",
            PlateTab::Exciters => "exciters",
            PlateTab::Pickups => "pickups & output",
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
    Sensors,
}

impl Bench {
    pub const ALL: [Bench; 7] = [Bench::Presets, Bench::Bodies, Bench::Joints, Bench::Dampers, Bench::Exciters, Bench::Sound, Bench::Sensors];

    pub fn name(self) -> &'static str {
        match self {
            Bench::Presets => "presets",
            Bench::Bodies => "bodies",
            Bench::Joints => "joints",
            Bench::Dampers => "dampers",
            Bench::Exciters => "exciters",
            Bench::Sound => "in · out",
            Bench::Sensors => "sensors",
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
    /// The panel's first row: float the device's contraption, or put it away.
    PopOut(Seat),
    Close,
    /// The hand on the floating contraption.
    Hand(Hand),
    /// A drag on one of its marks: the place it moves.
    Mark(&'static [&'static str; 2], XyInput),
    /// The wheel over a cymbal (how hard the hand's stick is pushed back down) or the microphones (how far off they
    /// are), a step up or down.
    Push(Wheel, i8, bool),
    /// The microphones about it taken, moved and let go by their holder.
    Air(Air),
    /// A choice of an insert set.
    Choose(Seat, &'static str, f32),
    /// The target icon of a sensor's reading (the sensor, the reading): pick mode for it, or out
    /// of it (see `sensors`).
    SensorAim(Seat, usize, usize),
    /// tg-plate made the cymbal `CYMBALS[i]`.
    Cymbal(Seat, usize),
    /// tg-workshop's body `i` made of `MATERIALS[k]`.
    Material(Seat, usize, usize),
    /// What a gamepad pushes on a tg-plate goes on, or is let go, and an exciter set off by one (see
    /// `plate_pad`).
    PadPush(XyInput),
    PadStrike(Seat, usize),
    /// A gamepad goes to the next material of the plate or an exciter's head, or (false) the last.
    PadNext(Seat, &'static str, bool),
    /// Whose notes strike it: another track (and which of its notes), or none, its own.
    Source(Seat, Option<(TrackId, Option<u8>)>),
    /// No notes strike it: only clicks on its model, and those kept.
    Manually(Seat),
    /// The tab shown (tg-plate's), the bench's part shown.
    Tab(PlateTab),
    Bench(Bench),
    /// How far the app round it is dimmed; let go: kept.
    Aura(f32),
    AuraDone,
    /// Whether the notes that strike it are seen to.
    Animate(bool),
    /// Its motion drawn tamer (reduce motion).
    Calm(bool),
    Load(Seat, Preset),
    /// The name to save under, as it is typed.
    Name(String),
    Save(Seat),
    Delete(String),
}

/// The choice of the parameter `notes` that has each note strike a place of its own.
pub(crate) const BY_PLACE: f32 = Notes::Place as usize as f32;

/// The aura until it is set.
const AURA: f32 = 0.5;

/// The document a contraption is of: the project's, or the one beside it (see `scoped`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Whose {
    #[default]
    Project,
    /// The piano room's.
    Room,
    /// A mixdown's own mastering, on its page.
    Page,
    /// A session's arrangement: its view shows none.
    Arrangement,
}

/// What the pointer does on tg-plate's model, in a line.
pub(crate) fn how(plate: &Contraption) -> &'static str {
    match (plate.bodies[0].kind == Kind::Cymbal, plate.mics.on) {
        (true, false) => "on it: click hits, hold repeats · wheel: rebound · right button: damp\nbeside it, or with cmd or ctrl: drag, scroll",
        (true, true) => {
            "on it: click hits, hold repeats · wheel: rebound · right button: damp\nbeside it, or with cmd or ctrl: drag, scroll\nmics: drag the knot (wheel: nearer, farther), the bar (shift: over), a clamp, a front"
        }
        (false, false) => "knock · click a spring · drag · scroll",
        (false, true) => {
            "knock · click a spring · drag · scroll\nmics: drag the knot (wheel: nearer, farther), the bar (shift: over), a clamp, a front"
        }
    }
}

/// The seat of insert `slot` (or the instrument) of channel `ch`.
fn slot_seat(ch: Option<Channel>, slot: Option<usize>) -> Option<Seat> {
    ch.map(|ch| Seat { ch, slot })
}

/// A hand that goes on striking a cymbal, as the device keeps its beat.
#[derive(Debug)]
pub(super) struct Playing {
    on: (TrackId, Option<usize>),
    body: usize,
    at: [f32; 2],
    strength: f32,
    beat: Beat,
}

#[derive(Debug, Default)]
pub struct ContraptionState {
    /// The track and slot whose contraption floats in the window.
    pub open: Option<(TrackId, Option<usize>)>,
    /// Whose track that is: it floats there.
    pub whose: Whose,
    /// How the floating view stands, tg-pop's too (one thing floats at a time).
    pub eye: Eye,
    pub tab: PlateTab,
    pub bench: Bench,
    /// How far the app round it is dimmed, 0 … 1.
    pub aura: f32,
    /// Whether the notes that strike it are seen to.
    pub animate: bool,
    /// Its motion is drawn tamer; what it does and how it sounds are the same.
    pub calm: bool,
    pub name: String,
    /// The user's contraptions, as last read.
    pub mine: Vec<Saved>,
    /// The plucks and knocks sent so far (each goes out with a value of its own: a controller
    /// that does not change does nothing).
    pub(super) sent: u8,
    /// The hand that plays a cymbal on and on, and the one that holds it.
    pub(super) playing: Option<Playing>,
    pub(super) grabbed: Option<(TrackId, Option<usize>)>,
    /// The microphones moved by hand: that gesture, and where it wrote last.
    air: Option<(String, Option<i64>)>,
    /// tg-plate's gamepad.
    pub(super) pad: PlatePad,
    /// The sensor's reading pick mode finds a target for, while it does (see `sensors`).
    pub(super) aim: Option<crate::controls::Control>,
}

impl ContraptionState {
    /// The aura and whether notes are seen: as the prefs have them.
    pub fn new(data: Option<&Path>, prefs: Option<&Prefs>) -> ContraptionState {
        let animate = prefs.is_none_or(|p| !p.contraption_notes_still);
        let calm = prefs.is_some_and(|p| p.contraption_calm);
        let aura = prefs.and_then(|p| p.contraption_aura).filter(|a| a.is_finite()).unwrap_or(AURA).clamp(0.0, 1.0);
        ContraptionState { mine: data.map(contraptions::list).unwrap_or_default(), aura, animate, calm, ..ContraptionState::default() }
    }
}

/// Every place tg-plate and tg-workshop have, as the pair of parameters it is.
pub static PLACES: [[&str; 2]; 16] = [
    ["shake_x", "shake_y"],
    ["pickup1_x", "pickup1_y"],
    ["pickup2_x", "pickup2_y"],
    ["exciter1_x", "exciter1_y"],
    ["exciter2_x", "exciter2_y"],
    ["transducer_x", "transducer_y"],
    ["sensor1_x", "sensor1_y"],
    ["sensor2_x", "sensor2_y"],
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
    out.extend(c.sensors.iter().zip([(0, "sensor1_x"), (1, "sensor2_x")]).map(|(s, (n, id))| (Mark::Sensor(n), s.at, id)));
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

    /// Whether the device at `seat` is struck by hand only.
    pub(super) fn con_manually(&self, seat: Seat) -> bool {
        self.con_info(seat).is_some_and(|info| self.con_value(seat, info, "source") == MANUALLY)
    }

    /// The contraption at `seat` as it is now.
    pub(super) fn con_now(&self, seat: Seat) -> Option<(&'static PluginInfo, Contraption)> {
        let info = self.con_info(seat)?;
        let v = |id: &str| Some(self.con_value(seat, info, id));
        Some((info, if info.id == PLATE_ID { plate::of(v) } else { workshop::of(v) }))
    }

    /// Which device `d` is, in words: "tg-plate on lead".
    pub(super) fn con_place(&self, d: crate::knocks::Device) -> String {
        let Some(ch) = self.channel_of_track(d.0) else { return String::new() };
        let name = self.con_info(Seat { ch, slot: d.1 }).map_or("", |i| i.name);
        format!("{name} on {}", self.channel_name(ch))
    }

    /// Whose document is in place now.
    fn con_whose(&self) -> Whose {
        if !self.room_scoped() {
            Whose::Project
        } else if self.arr_live() {
            Whose::Arrangement
        } else if self.page_doc() {
            Whose::Page
        } else {
            Whose::Room
        }
    }

    /// Whether what floats, if anything, is of the document in place now.
    fn con_here(&self) -> bool {
        self.contraption.whose == self.con_whose()
    }

    /// Whether the contraption of the device at `seat` floats.
    pub(super) fn con_is_out(&self, seat: Seat) -> bool {
        self.con_here() && self.contraption.open.is_some() && self.contraption.open == self.studio.channel_track(seat.ch).map(|t| (t, seat.slot))
    }

    /// The contraption of the device at `seat` floats (any other device: nothing changes).
    pub(super) fn con_show(&mut self, seat: Seat) {
        let whose = self.con_whose();
        if whose == Whose::Arrangement {
            return;
        }
        if let (Some(_), Some(t)) = (self.con_info(seat), self.studio.channel_track(seat.ch)) {
            self.contraption.open = Some((t, seat.slot));
            self.contraption.whose = whose;
            // One thing floats at a time.
            self.object.open = false;
            self.pop.open = None;
        }
    }

    /// Where the floating contraption stands, while it is there.
    pub(super) fn con_seat(&self) -> Option<Seat> {
        let (t, slot) = self.contraption.open.filter(|_| self.con_here())?;
        let seat = Seat { ch: self.channel_of_track(t)?, slot };
        self.con_info(seat).map(|_| seat)
    }

    /// The 3D view that floats now: a contraption's or tg-pop's.
    pub(super) fn floating_now(&self) -> Option<Floating> {
        let (track, slot) = match self.con_seat() {
            Some(_) => self.contraption.open?,
            None => (self.pop_track()?, None),
        };
        Some(Floating { track: track.0, slot, stand: self.contraption.eye.now() })
    }

    /// The project just opened: the 3D view it was left with floats again, as it stood (its
    /// device since gone: none does).
    pub(super) fn float_again(&mut self) {
        (self.contraption.open, self.pop.open) = (None, None);
        let Some(f) = self.projects.meta.floating else { return };
        if f.slot.is_none() {
            self.pop.open = Some(f.track);
        }
        if self.pop_track().is_none() {
            self.pop.open = None;
            self.contraption.open = Some((TrackId(f.track), f.slot));
            self.contraption.whose = Whose::Project;
            if self.con_seat().is_none() {
                self.contraption.open = None;
            }
        }
        self.contraption.eye.ask(f.stand);
    }

    pub(super) fn con_msg(&mut self, m: ConMsg) {
        match m {
            ConMsg::PopOut(seat) => {
                if self.con_is_out(seat) {
                    self.contraption.open = None
                } else {
                    self.con_show(seat)
                }
            }
            ConMsg::Close => self.contraption.open = None,
            ConMsg::Hand(h) => {
                if let Some((t, slot)) = self.contraption.open.filter(|_| self.con_seat().is_some()) {
                    self.con_hand(t, slot, h);
                }
            }
            ConMsg::Air(air) => self.con_air(air),
            ConMsg::Push(wheel, dir, fine) => {
                if let Some(seat) = self.con_seat() {
                    let m = seat.knob(wheel.id(), KnobInput::Step { dir, fine });
                    if self.contraption.whose != Whose::Project {
                        let _ = self.handle(m);
                    } else {
                        let _ = self.hot_msg(super::hotspots::HotMsg::Via(seat.ch, Box::new(m)));
                    }
                    if let Some(info) = self.con_info(seat) {
                        let now = self.con_value(seat, info, wheel.id());
                        let words = info.param(wheel.id()).map(|p| super::plate_words(p, now)).unwrap_or_default();
                        let what = if wheel == Wheel::Push { "rebound" } else { "mics" };
                        self.status = Some((format!("{what} {words}"), Instant::now()));
                    }
                }
            }
            ConMsg::Mark(ids, input) => {
                if let Some(seat) = self.con_seat() {
                    // (The room and a mixdown have one channel, always the inspected one.)
                    if self.contraption.whose != Whose::Project {
                        let _ = self.handle(seat.pad(ids, input));
                        return;
                    }
                    // As if its channel were inspected (the instrument's pads are the inspected one's).
                    let _ = self.hot_msg(super::hotspots::HotMsg::Via(seat.ch, Box::new(seat.pad(ids, input))));
                }
            }
            ConMsg::PadPush(input) => self.plate_pad_push(input),
            ConMsg::PadStrike(seat, e) => self.plate_pad_strike(seat, e),
            ConMsg::PadNext(seat, id, on) => drop(self.plate_pad_next(seat, id, on)),
            ConMsg::Choose(seat, id, v) => self.con_set(seat, "contraption", &[(id, v)]),
            ConMsg::Cymbal(seat, i) => {
                if let Some(c) = plate::CYMBALS.get(i) {
                    self.con_set(seat, "cymbal", &c.values());
                }
            }
            ConMsg::SensorAim(seat, sensor, read) => self.sensor_aim(seat, sensor, read),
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
            ConMsg::Manually(seat) => {
                self.view.popup = None;
                self.con_set(seat, "struck by", &[("source", MANUALLY), ("note", -1.0)]);
            }
            ConMsg::Tab(t) => self.contraption.tab = t,
            ConMsg::Bench(b) => self.contraption.bench = b,
            ConMsg::Aura(a) => self.contraption.aura = a.clamp(0.0, 1.0),
            ConMsg::AuraDone => self.con_keep_view(),
            ConMsg::Animate(on) => {
                self.contraption.animate = on;
                self.con_keep_view();
            }
            ConMsg::Calm(on) => {
                self.contraption.calm = on;
                self.con_keep_view();
            }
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

    /// The microphones' holder, by hand.
    fn con_air(&mut self, air: Air) {
        let Some((seat, own)) = self.con_seat().and_then(|s| Some((s, self.studio.channel_track(s.ch)?))) else { return };
        let values: Vec<(&str, f32)> = air.grip.ids().iter().copied().zip(air.values).collect();
        match air.input {
            XyInput::Begin(_) => self.contraption.air = Some((self.studio.gesture("mics"), None)),
            XyInput::Drag { .. } => {
                let Some((key, last)) = self.contraption.air.take() else { return };
                let at = self.write_at();
                self.con_write(seat, own, &key, &values, (at, last.filter(|_| self.player.is_playing())));
                self.contraption.air = Some((key, Some(at)));
            }
            XyInput::End => {
                self.contraption.air = None;
                self.studio.end_gesture();
            }
            XyInput::Reset => self.con_set(seat, "mics", &values),
            XyInput::Context(_) => {}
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

    /// What the pointer's hand did, to the device in `slot` of track `t` (its instrument: none).
    pub(super) fn con_hand(&mut self, t: TrackId, slot: Option<usize>, h: Hand) {
        self.con_holds(t, slot, h);
        self.con_send(t, slot, h);
    }

    /// What a hand did, the pointer's or a gamepad's, sent to that device and kept.
    pub(super) fn con_send(&mut self, t: TrackId, slot: Option<usize>, h: Hand) {
        let ch = self.studio.audition_channel(t);
        let device = slot.map_or(hand::INSTRUMENT, |s| u8::try_from(s).unwrap_or(hand::INSTRUMENT - 1).min(hand::INSTRUMENT - 1));
        self.contraption.sent = self.contraption.sent % 127 + 1;
        let n = self.contraption.sent;
        let body = |b: usize| u8::try_from(b).unwrap_or(0);
        let aim = |a: f32| aim_value(2.0 * a - 1.0);
        let exciter = |e: usize| u8::try_from(e + 1).unwrap_or(0);
        let done: &[(u8, u8)] = &match h {
            Hand::Grab => vec![(hand::HOLD, 127)],
            Hand::Drop => vec![(hand::HOLD, 0)],
            Hand::Knock { body: b, at, strength } => vec![
                (hand::WITH, 0),
                (hand::BODY, body(b)),
                (hand::X, aim(at[0])),
                (hand::Y, aim(at[1])),
                (hand::HARD, cc(strength)),
                (hand::KNOCK, n),
            ],
            Hand::Trigger { exciter: e, strength } => vec![(hand::WITH, exciter(e)), (hand::HARD, cc(strength)), (hand::KNOCK, n)],
            Hand::Play { body: b, at, strength } => vec![
                (hand::WITH, 0),
                (hand::BODY, body(b)),
                (hand::X, aim(at[0])),
                (hand::Y, aim(at[1])),
                (hand::HARD, cc(strength)),
                (hand::KNOCK, n),
                (hand::KEEP, 127),
            ],
            Hand::Aim { body: b, at } => vec![(hand::BODY, body(b)), (hand::X, aim(at[0])), (hand::Y, aim(at[1]))],
            Hand::Rest => vec![(hand::KEEP, 0)],
            Hand::Roll { exciter: e, press, strength } => vec![(hand::WITH, exciter(e)), (hand::HARD, cc(strength)), (hand::ROLL, cc(press))],
            Hand::Held { on, strength } => vec![(hand::HARD, cc(strength)), (hand::HELD, u8::from(on[0]) | u8::from(on[1]) << 1)],
            Hand::Twang { body: b, at, strength } => {
                vec![(hand::BODY, body(b)), (hand::X, aim(at[0])), (hand::Y, aim(at[1])), (hand::HARD, cc(strength)), (hand::PLUCK, n)]
            }
            Hand::Pull { body: b, pull, height } => vec![
                (hand::HOLD, 0),
                (hand::BODY, body(b)),
                (hand::X, aim_value(pull[0])),
                (hand::Y, aim_value(pull[1])),
                (hand::HARD, cc(height)),
                (hand::PLUCK, n),
            ],
        };
        let project = self.con_whose_project();
        let audition = self.audition_now();
        audition.control(ch, hand::DEVICE, device);
        for (c, v) in done {
            audition.control(ch, *c, *v);
        }
        // (The events lane is the project's.)
        if project {
            self.con_struck(t, slot, h, 0.0);
        }
    }

    /// What the hand goes on doing after `h`, and where.
    fn con_holds(&mut self, t: TrackId, slot: Option<usize>, h: Hand) {
        let beat = self.beat_at(self.plate_pad_pulse(slot_seat(self.channel_of_track(t), slot)), Instant::now());
        let c = &mut self.contraption;
        match h {
            Hand::Play { body, at, strength } => c.playing = Some(Playing { on: (t, slot), body, at, strength, beat }),
            Hand::Aim { body, at } => {
                if let Some(p) = &mut c.playing {
                    (p.body, p.at) = (body, at);
                }
            }
            Hand::Rest => c.playing = None,
            Hand::Grab => c.grabbed = Some((t, slot)),
            Hand::Drop => c.grabbed = None,
            _ => {}
        }
    }

    /// At each tick: what the hand struck on the device's beats is kept in the events lane; a hand whose
    /// contraption was put away under it lets go.
    pub(super) fn con_play_tick(&mut self, now: Instant) {
        let open = self.contraption.open;
        if let Some((t, slot)) = self.contraption.grabbed.filter(|on| Some(*on) != open) {
            self.con_hand(t, slot, Hand::Drop);
        }
        let Some(mut p) = self.contraption.playing.take() else { return };
        let (t, slot) = p.on;
        if Some(p.on) != open {
            self.con_hand(t, slot, Hand::Rest);
            return;
        }
        let seat = slot_seat(self.channel_of_track(t), slot);
        if let Some(ago) = self.beat_due(self.plate_pad_pulse(seat), &mut p.beat, now)
            && self.con_whose_project()
        {
            self.con_struck(t, slot, Hand::Knock { body: p.body, at: p.at, strength: p.strength }, ago);
        }
        self.contraption.playing = Some(p);
    }

    /// Whether it is a contraption of the project's that is played.
    pub(super) fn con_whose_project(&self) -> bool {
        self.con_whose() == Whose::Project
    }

    /// What the hand struck, kept in the events lane as the note it would be (see `events::notes`):
    /// a knock on the body exciter 1 is over, or an exciter set off. (What else there is to do with
    /// a contraption has no note.)
    /// It struck `ago` beats ago.
    fn con_struck(&mut self, t: TrackId, slot: Option<usize>, h: Hand, ago: f64) {
        let (note, strength) = match h {
            Hand::Trigger { exciter, strength } => (EXCITER_NOTE + u8::try_from(exciter).unwrap_or(0), strength),
            Hand::Knock { body, at, strength } | Hand::Play { body, at, strength } => {
                let on = self.con_seat().and_then(|s| self.con_now(s)).and_then(|(_, c)| c.exciters[0].at.body);
                if on != Some(body) {
                    return;
                }
                (note_at(at), strength)
            }
            _ => return,
        };
        self.events_knock(t, slot, note, cc(strength), ago);
    }

    /// Escape puts the floating contraption away: whether it did.
    pub(super) fn con_escape(&mut self) -> bool {
        self.contraption.open.take().is_some()
    }

    /// Escape in the piano room or on a mixdown's page, or the document let go: what floats of
    /// `whose` is put away (the project's stays). Whether something was.
    pub(super) fn con_leave(&mut self, whose: Whose) -> bool {
        if self.contraption.whose != whose {
            return false;
        }
        self.contraption.whose = Whose::Project;
        self.con_escape()
    }

    /// What is placed on `c` as its view draws it.
    pub(super) fn con_handles(c: &Contraption, plate: bool, insert: bool) -> Vec<Handle> {
        marks(c, plate, insert).iter().map(|(mark, at, _)| Handle { mark: *mark, body: at.body.unwrap_or(0), at: [at.x, at.y] }).collect()
    }

    /// How far in from the window's edges the arrangement lies (left, top, right, bottom): past the
    /// rail, the toolbar, the panel and what is open beside it.
    fn con_room(&self) -> [f32; 4] {
        let side = if self.hist.rewind.is_some() { self.rewind_width() } else { theme::RAIL_W };
        let settings = (self.view.settings_side.shown * super::settings_side::ROOM_W).round();
        let pane = self.view.pane_w + theme::OUTER + theme::GAP;
        let pane = if self.view.synth_open {
            pane
        } else if self.view.peek.shown {
            self.peek_in() * pane
        } else {
            theme::OUTER
        };
        [theme::OUTER + side + theme::GAP, super::tool_row::TOP, settings + pane, theme::BOTTOM_SPACE]
    }

    /// Keeps how the view is set for the next start.
    fn con_keep_view(&mut self) {
        if let Some(store) = &self.projects.store {
            let c = &self.contraption;
            let prefs = Prefs { contraption_aura: Some(c.aura), contraption_notes_still: !c.animate, contraption_calm: c.calm, ..store.prefs() };
            let r = store.write_prefs(&prefs);
            self.report(r);
        }
    }

    /// What the device at `seat`, on `track`, was last heard to do (none: it has not sounded yet).
    pub(super) fn con_sounds(&self, track: TrackId, seat: Seat) -> Option<ContraptionReading> {
        let (shown, slot) = seat.slot.map_or((&self.meters.fx, INSTRUMENT_SLOT), |s| (self.displays(seat.ch, s), s));
        shown.contraptions.get(&track)?.iter().flatten().find(|(s, _)| *s == slot).map(|(_, r)| *r)
    }

    /// The window's floating layer, while a contraption of the project's, or of the open
    /// mixdown's mastering, is out.
    pub(super) fn con_layer(&self) -> Option<Element<'_, Message>> {
        if self.contraption.whose == Whose::Page {
            return self.master_float();
        }
        // (A session's page has no arrangement to dim.)
        let arranging = self.sess.arr.is_none() && self.sess.page.is_none();
        self.con_float(self.con_room(), if arranging { self.contraption.aura } else { 0.0 }, theme::background())
    }

    /// The floating contraption, its bar kept `room` in from the window's edges, what is round it
    /// dimmed to `back` as far as `aura` says.
    pub(super) fn con_float(&self, room: [f32; 4], aura: f32, back: iced::Color) -> Option<Element<'_, Message>> {
        let seat = self.con_seat()?;
        let (info, c) = self.con_now(seat)?;
        let track = self.studio.channel_track(seat.ch)?;
        let (plate, insert) = (info.id == PLATE_ID, seat.slot.is_some());
        let axes: Vec<_> = marks(&c, plate, insert).iter().map(|(_, _, ids)| (*ids, self.con_axes(seat, *ids))).collect();
        let wheels = [Wheel::Push, Wheel::Far].map(|w| (w, self.con_axes(seat, &[w.id()])));
        let grips = [Grip::Knot, Grip::Bar, Grip::Clamp(0), Grip::Clamp(1), Grip::Front(0), Grip::Front(1)];
        let grips = if c.mics.on { grips.map(|g| (g, self.con_axes(seat, g.ids()))).to_vec() } else { Vec::new() };
        let view = contraption3d::View {
            contraption: c,
            springs: !plate,
            body: self.channel_color(seat.ch),
            inlay: theme::curve_ink(CurveColour::Pink),
            dark: theme::is_dark(),
            handles: Self::con_handles(&c, plate, insert),
            sounds: self.con_sounds(track, seat),
            animate: self.contraption.animate,
            calm: self.contraption.calm,
            set_off: self.contraption.pad.struck,
            aura,
            room,
            back,
            eye: Some(&self.contraption.eye),
            on_hand: |h| Message::Contraption(ConMsg::Hand(h)),
            on_wheel: Box::new(move |wheel, dir, fine| {
                let apply = Some(Box::new(Message::Contraption(ConMsg::Push(wheel, dir, fine))));
                let input = BoundInput::Knob(KnobInput::Step { dir, fine });
                let axes = wheels.iter().find(|w| w.0 == wheel).map(|w| w.1.clone()).unwrap_or_default();
                Message::Bound(Box::new(BoundEvent { axes, input, host: None, apply }))
            }),
            on_air: Box::new(move |air| {
                let axes = grips.iter().find(|g| g.0 == air.grip).map(|g| g.1.clone()).unwrap_or_default();
                super::bind::mark_msg(axes, air.input, Message::Contraption(ConMsg::Air(air)))
            }),
            on_mark: Box::new(move |i, input| match axes.get(i) {
                Some((ids, axes)) => super::bind::mark_msg(axes.clone(), input, Message::Contraption(ConMsg::Mark(ids, input))),
                None => Message::Contraption(ConMsg::Hand(Hand::Drop)),
            }),
        };
        // Its messages are its channel's, whichever is inspected (as a mark's are).
        // (The piano room and a mixdown have the one.)
        let one = self.contraption.whose != Whose::Project;
        let bar = self.con_bar(seat, room).map(move |m| if one { m } else { super::hotspots::via(seat.ch, m) });
        let edges = room.map(|v| v + 6.0);
        Some(float::float(contraption3d::view(view), iced::widget::opaque(bar), scene::Layout::of(&c), edges).into())
    }

    /// The look-only instance's steps: `plate` (the first instrument plays tg-plate, its
    /// inspector shown), `plate-fx` (tg-plate on the first instrument's track as an effect),
    /// `workshop` (the first instrument plays tg-workshop), `workshop:<preset>` (so, with one of
    /// its own presets by number), `workshop-<bench>` (so, that part of the bench); each with
    /// `-open` after it: its contraption floating. `plate-manually`, `plate-fx-manually`: struck
    /// "manually", its exciters shown; `plate-fx-sounding`: its transducer as if it played;
    /// `plate-pad`, `plate-fx-pad`: both exciters on and shown, a made-up gamepad held;
    /// `plate-cork`, `plate-fx-cork`: the plate and its first exciter's head of cork (so `-gold` and
    /// `-copper`, the plate alone); `plate-cymbal`, `plate-cymbal-gold` and the like: it is a cymbal
    /// (`plate-cymbal:<n>`: one of its presets by number).
    /// Then, on the one that floats, `plate-sensors:<n>` and the like (see `look_sensors`).
    pub(super) fn look_contraption(&mut self, what: &str) -> bool {
        use super::inst_switch::{InstMsg, Pos};
        // The sensors' steps, on the contraption that floats (see `sensors::look_sensors`).
        let sensors = what.strip_prefix("plate-").or_else(|| what.strip_prefix("workshop-"));
        if let Some(done) = sensors.and_then(|step| self.look_sensors(step)) {
            return done;
        }
        let (what, open) = what.strip_suffix("-open").map_or((what, false), |w| (w, true));
        let (what, manually) = what.strip_suffix("-manually").map_or((what, false), |w| (w, true));
        let (what, sounding) = what.strip_suffix("-sounding").map_or((what, false), |w| (w, true));
        let made_of = ["cork", "gold", "copper"].into_iter().find_map(|m| Some((what.strip_suffix(m)?.strip_suffix('-')?, m)));
        let (what, made_of) = made_of.map_or((what, None), |(w, m)| (w, Some(m)));
        let (what, like) = what.split_once("-cymbal:").map_or((what, None), |(w, n)| (w, n.parse::<usize>().ok()));
        // (The microphones on; `-mics-far`: a long way off.)
        let (what, far) = what.strip_suffix("-mics-far").map_or((what, false), |w| (w, true));
        let (what, mics) = what.strip_suffix("-mics").map_or((what, far), |w| (w, true));
        let (what, chain) = what.strip_suffix("-chain").map_or((what, false), |w| (w, true));
        let (what, cymbal) = what.strip_suffix("-cymbal").map_or((what, false), |w| (w, true));
        let (what, pad) = what.strip_suffix("-pad").map_or((what, false), |w| (w, true));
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
        if manually {
            self.con_msg(ConMsg::Manually(seat));
            self.con_msg(ConMsg::Tab(PlateTab::Exciters));
        }
        if pad {
            self.con_msg(ConMsg::Choose(seat, "exciters", 1.0));
            self.con_msg(ConMsg::Tab(PlateTab::Exciters));
            self.pad_map.shown = Some(super::pad_map::made_up_pad());
            let _ = self.update(Message::PadMap(super::pad_map::PadMapMsg::Toggle(ch, seat.slot.unwrap_or(super::pad_map::INST_SLOT))));
        }
        if cymbal {
            self.con_msg(ConMsg::Choose(seat, "body", 1.0));
        }
        if let Some(i) = like {
            self.con_msg(ConMsg::Cymbal(seat, i));
        }
        if chain {
            self.con_msg(ConMsg::Choose(seat, "chain", 1.0));
        }
        if mics {
            self.con_msg(ConMsg::Choose(seat, "mics", 1.0));
            self.con_msg(ConMsg::Tab(PlateTab::Pickups));
        }
        if far {
            self.con_set(seat, "mics", &[("mic_far", 5.0), ("mic_up", 25.0), ("mic_turn", 120.0), ("room_size", 9.0)]);
        }
        if let Some(made_of) = made_of {
            for id in ["material", "exciter1_material"] {
                let choices = self.con_info(seat).and_then(|info| info.param(id)).map_or(&[][..], |p| p.choices);
                if let Some(i) = choices.iter().position(|c| *c == made_of) {
                    self.con_msg(ConMsg::Choose(seat, id, i as f32));
                }
            }
        }
        if let (true, Some(slot)) = (sounding, seat.slot) {
            let r = ContraptionReading { shake: 0.4, ..ContraptionReading::default() };
            self.meters.fx.contraptions.insert(t, [Some((slot, r)), None, None]);
            self.meters.frozen = true;
        }
        if open {
            self.con_show(seat);
            if far {
                // (From far enough to have them in the picture.)
                self.contraption.eye.ask(Some(crate::model::project::Stand { turn: [0.5, 0.35], pan: [0.0; 2], distance: 34.0 }));
            }
        } else {
            self.contraption.open = None;
        }
        true
    }
}

#[cfg(test)]
mod tests;
