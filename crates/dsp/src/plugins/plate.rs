//! tg-plate: a sheet of metal (or glass, wood, plastic, rubber) floating on springs, as a plate
//! reverb you can also knock on.
//!
//! As an insert the track's sound shakes the sheet through a transducer (its low and high cut
//! before it), and one or two pickups listen: two are the left and the right, as wide apart as
//! `width` says. Notes strike the sheet with one or two exciters, each of its own material: as an
//! instrument the track's notes, as an insert those of the track it is on or of another
//! (`source`, `note`, as tg-duck's), or none but the hand's kept knocks
//! ([`super::contraption::MANUALLY`]). Knocks kept on tracks of their own strike it besides
//! ([`super::contraption::KNOCKS`]). With `pitch` at tuned a note strikes a copy of the sheet as thick
//! as has its lowest tone at the note's pitch, one for each note that sounds (its size, its own
//! thickness and its springs make no difference to those); all else goes on with the sheet itself.
//! Instead of a flat sheet it can be a cymbal (`body`): round, arched, with a bell, of the same stuffs
//! and sizes (its size is then its diameter, its `shape` says nothing), everything else the same
//! ([`super::contraption::cymbal`]). It can be of two alloys molten together, and its form is three curves
//! from its middle to its rim, drawn by nine points each: its shape, how thick it is, and how far over the
//! shape's line the metal lies ([`super::contraption::formed`]).
//! Where everything is on the sheet decides which of its modes are heard and struck. The springs it floats on are not drawn, but they are there: soft, the
//! sheet only sways on them; stiff, they lift its lowest modes into hearing.
//!
//! There is no reverb algorithm here: the sheet is a physical model with up to
//! [`super::contraption::DETAIL_MAX`] modes (see [`super::contraption`]), and this device is that
//! toolkit's config with a panel's worth of parameters.

use super::contraption::bodies::Form;
use super::contraption::chain::{Chain, LENGTHS};
use super::contraption::formed::{Formed, POINTS};
use super::contraption::mics::{APART, FARTHEST, Mics, NEAREST, ROOMS};
use super::contraption::presets::PLATE;
use super::contraption::sway::SCALE_MAX;
use super::contraption::{
    Contraption, DETAIL_MAX, Exciter, KNOCK, KNOCKS, Kind, LIGHTEST, MANUALLY, MATERIALS, NOTES, Notes, PULSE, PULSES, Pickup, ROLLS, Rig, SENSES,
    Sense, Sensor, Spot, Stuff, TIP_NAMES, Transducer,
};
use crate::params::{Params, choice, lin, log, param_plumbing};
use crate::{Category, ParamInfo, Plugin, PluginInfo, Unit};

pub const PLATE_ID: &str = "tg-plate";

/// The sheet's materials, by name (`MATERIALS`' order; a test holds them together).
pub static STUFFS: [&str; 13] =
    ["rubber", "plastic", "wood", "glass", "steel", "copper", "aluminum", "gold", "cork", "bell bronze", "light bronze", "brass", "nickel silver"];
/// What it is that is struck and shaken.
pub static BODIES: [&str; 2] = ["sheet", "cymbal"];
/// One or two of something.
pub static COUNTS: [&str; 2] = ["one", "two"];
/// How many sensors sit on the sheet.
pub static SENSOR_COUNTS: [&str; 3] = ["none", "one", "two"];

/// Whether the microphones stand about it.
pub static MICS_ON: [&str; 2] = ["off", "on"];
pub static CHAIN_ON: [&str; 2] = ["off", "on"];

/// What pitch notes have: the sheet's own tones, or each its own.
pub static PITCHES: [&str; 2] = ["free", "tuned"];

/// Whether the sheet is sounded with a third of its modes, for a third of the work (its high
/// ones thinned: a little less dense up there, the same below).
pub static ECOS: [&str; 2] = ["off", "on"];
/// The share of its modes an eco sheet keeps.
const ECO_SHARE: usize = 3;

const P: Contraption = PLATE;
const FORM: Formed = Formed::USUAL;
const AIR: Mics = Mics::USUAL;

static PLATE_PARAMS: [ParamInfo; 113] = [
    lin("level", "Level", -36.0, 12.0, 0.0, Unit::Db),
    // (Both full in the middle: the dry sound fades out above it, the plate below it.)
    lin("mix", "Mix", 0.0, 100.0, 50.0, Unit::Percent),
    choice("material", "Material", &STUFFS, 4),
    log("size", "Size", 10.0, 300.0, P.bodies[0].size, Unit::None),
    log("thickness", "Thickness", 0.1, 10.0, P.bodies[0].thickness, Unit::None),
    lin("damping", "Damping", 0.0, 1.0, 0.2, Unit::None),
    lin("drive", "Transducer Level", -36.0, 12.0, 0.0, Unit::Db),
    log("low_cut", "Transducer Low Cut", 20.0, 2000.0, P.transducer.low_cut, Unit::Hz),
    log("high_cut", "Transducer High Cut", 100.0, 20_000.0, P.transducer.high_cut, Unit::Hz),
    lin("shake_x", "Transducer X", 0.0, 1.0, P.transducer.at.x, Unit::None),
    lin("shake_y", "Transducer Y", 0.0, 1.0, P.transducer.at.y, Unit::None),
    choice("pickups", "Pickups", &COUNTS, 1),
    choice("pickup_type", "Pickup Type", &SENSES, 1),
    lin("width", "Pickup Width", 0.0, 1.0, 1.0, Unit::None),
    lin("pickup1_x", "Pickup 1 X", 0.0, 1.0, P.pickups[0].at.x, Unit::None),
    lin("pickup1_y", "Pickup 1 Y", 0.0, 1.0, P.pickups[0].at.y, Unit::None),
    lin("pickup2_x", "Pickup 2 X", 0.0, 1.0, P.pickups[1].at.x, Unit::None),
    lin("pickup2_y", "Pickup 2 Y", 0.0, 1.0, P.pickups[1].at.y, Unit::None),
    choice("exciters", "Exciters", &COUNTS, 0),
    choice("notes", "Notes", &NOTES, 0),
    choice("exciter1_material", "Exciter 1 Material", &TIP_NAMES, P.exciters[0].tip),
    lin("exciter1_weight", "Exciter 1 Weight", LIGHTEST, 1.0, P.exciters[0].weight, Unit::None),
    lin("exciter1_force", "Exciter 1 Force", 0.0, 1.0, P.exciters[0].force, Unit::None),
    lin("exciter1_x", "Exciter 1 X", 0.0, 1.0, P.exciters[0].at.x, Unit::None),
    lin("exciter1_y", "Exciter 1 Y", 0.0, 1.0, P.exciters[0].at.y, Unit::None),
    choice("exciter2_material", "Exciter 2 Material", &TIP_NAMES, P.exciters[1].tip),
    lin("exciter2_weight", "Exciter 2 Weight", LIGHTEST, 1.0, P.exciters[1].weight, Unit::None),
    lin("exciter2_force", "Exciter 2 Force", 0.0, 1.0, P.exciters[1].force, Unit::None),
    lin("exciter2_x", "Exciter 2 X", 0.0, 1.0, P.exciters[1].at.x, Unit::None),
    lin("exciter2_y", "Exciter 2 Y", 0.0, 1.0, P.exciters[1].at.y, Unit::None),
    lin("shape", "Shape", 1.0, 3.0, P.bodies[0].shape, Unit::None),
    log("springs", "Spring Stiffness", 20.0, 200_000.0, P.bodies[0].springs.stiffness, Unit::None),
    lin("source", "Source", 0.0, MANUALLY, 0.0, Unit::None),
    lin("note", "Note", -1.0, 127.0, -1.0, Unit::None),
    KNOCKED[0],
    KNOCKED[1],
    KNOCKED[2],
    KNOCKED[3],
    choice("pitch", "Pitch", &PITCHES, 0),
    choice("eco", "Eco", &ECOS, 0),
    choice("sensors", "Sensors", &SENSOR_COUNTS, 0),
    lin("sensor1_x", "Sensor 1 X", 0.0, 1.0, Sensor::APART[0].at.x, Unit::None),
    lin("sensor1_y", "Sensor 1 Y", 0.0, 1.0, Sensor::APART[0].at.y, Unit::None),
    lin("sensor1_smooth", "Sensor 1 Smoothing", 0.0, 1.0, Sensor::NONE.smooth, Unit::None),
    lin("sensor1_scale", "Sensor 1 Scale", 0.0, SCALE_MAX, Sensor::NONE.scale, Unit::None),
    lin("sensor2_x", "Sensor 2 X", 0.0, 1.0, Sensor::APART[1].at.x, Unit::None),
    lin("sensor2_y", "Sensor 2 Y", 0.0, 1.0, Sensor::APART[1].at.y, Unit::None),
    lin("sensor2_smooth", "Sensor 2 Smoothing", 0.0, 1.0, Sensor::NONE.smooth, Unit::None),
    lin("sensor2_scale", "Sensor 2 Scale", 0.0, SCALE_MAX, Sensor::NONE.scale, Unit::None),
    choice("body", "Body", &BODIES, 0),
    // (What a cymbal is: a second alloy and how much of it, and its form, point by point.)
    choice("material2", "Second Material", &STUFFS, 10),
    lin("blend", "Blend", 0.0, 1.0, 0.0, Unit::None),
    lin("uneven", "Hammering", 0.0, 3.0, FORM.uneven, Unit::Percent),
    lin("s1", "Shape 1", 0.0, 40.0, FORM.shape[0], Unit::Percent),
    lin("s2", "Shape 2", 0.0, 40.0, FORM.shape[1], Unit::Percent),
    lin("s3", "Shape 3", 0.0, 40.0, FORM.shape[2], Unit::Percent),
    lin("s4", "Shape 4", 0.0, 40.0, FORM.shape[3], Unit::Percent),
    lin("s5", "Shape 5", 0.0, 40.0, FORM.shape[4], Unit::Percent),
    lin("s6", "Shape 6", 0.0, 40.0, FORM.shape[5], Unit::Percent),
    lin("s7", "Shape 7", 0.0, 40.0, FORM.shape[6], Unit::Percent),
    lin("s8", "Shape 8", 0.0, 40.0, FORM.shape[7], Unit::Percent),
    lin("s9", "Shape 9", 0.0, 40.0, FORM.shape[8], Unit::Percent),
    lin("t1", "Thickness 1", 0.1, 3.0, FORM.thick[0], Unit::None),
    lin("t2", "Thickness 2", 0.1, 3.0, FORM.thick[1], Unit::None),
    lin("t3", "Thickness 3", 0.1, 3.0, FORM.thick[2], Unit::None),
    lin("t4", "Thickness 4", 0.1, 3.0, FORM.thick[3], Unit::None),
    lin("t5", "Thickness 5", 0.1, 3.0, FORM.thick[4], Unit::None),
    lin("t6", "Thickness 6", 0.1, 3.0, FORM.thick[5], Unit::None),
    lin("t7", "Thickness 7", 0.1, 3.0, FORM.thick[6], Unit::None),
    lin("t8", "Thickness 8", 0.1, 3.0, FORM.thick[7], Unit::None),
    lin("t9", "Thickness 9", 0.1, 3.0, FORM.thick[8], Unit::None),
    lin("o1", "Offset 1", -2.0, 2.0, FORM.offset[0], Unit::None),
    lin("o2", "Offset 2", -2.0, 2.0, FORM.offset[1], Unit::None),
    lin("o3", "Offset 3", -2.0, 2.0, FORM.offset[2], Unit::None),
    lin("o4", "Offset 4", -2.0, 2.0, FORM.offset[3], Unit::None),
    lin("o5", "Offset 5", -2.0, 2.0, FORM.offset[4], Unit::None),
    lin("o6", "Offset 6", -2.0, 2.0, FORM.offset[5], Unit::None),
    lin("o7", "Offset 7", -2.0, 2.0, FORM.offset[6], Unit::None),
    lin("o8", "Offset 8", -2.0, 2.0, FORM.offset[7], Unit::None),
    lin("o9", "Offset 9", -2.0, 2.0, FORM.offset[8], Unit::None),
    lin("r2", "Point 2 Out", 0.0, 1.0, FORM.out[1], Unit::None),
    lin("r3", "Point 3 Out", 0.0, 1.0, FORM.out[2], Unit::None),
    lin("r4", "Point 4 Out", 0.0, 1.0, FORM.out[3], Unit::None),
    lin("r5", "Point 5 Out", 0.0, 1.0, FORM.out[4], Unit::None),
    lin("r6", "Point 6 Out", 0.0, 1.0, FORM.out[5], Unit::None),
    lin("r7", "Point 7 Out", 0.0, 1.0, FORM.out[6], Unit::None),
    lin("r8", "Point 8 Out", 0.0, 1.0, FORM.out[7], Unit::None),
    // (How hard each exciter is pushed back down as it bounces, and what one that is held strikes on.)
    lin("exciter1_rebound", "Exciter 1 Rebound", 0.0, 1.0, 0.0, Unit::None),
    lin("exciter2_rebound", "Exciter 2 Rebound", 0.0, 1.0, 0.0, Unit::None),
    choice("pulse", "Pulse", &PULSES, PULSE),
    // (Whether one that is rolled keeps its own time.)
    choice("roll", "Roll", &ROLLS, 0),
    // Two microphones on a bar in the air about it, and the room (see [`super::contraption::mics`]).
    choice("mics", "Mics", &MICS_ON, 0),
    lin("mic_mix", "Mics or Pickups", 0.0, 1.0, AIR.mix, Unit::None),
    lin("mic_turn", "Mics Round", -180.0, 180.0, AIR.turn, Unit::None),
    lin("mic_up", "Mics Up", -90.0, 90.0, AIR.up, Unit::None),
    log("mic_far", "Mics Distance", NEAREST, FARTHEST, AIR.far, Unit::None),
    lin("mic_yaw", "Mics Turned Sideways", -180.0, 180.0, AIR.yaw, Unit::None),
    lin("mic_pitch", "Mics Turned Up", -180.0, 180.0, AIR.pitch, Unit::None),
    lin("mic_roll", "Mics Turned Over", -180.0, 180.0, AIR.roll, Unit::None),
    log("mic_apart", "Mics Apart", APART[0], APART[1], AIR.apart, Unit::None),
    lin("mic1_angle", "Mic 1 Angle", -180.0, 180.0, AIR.angles[0], Unit::None),
    lin("mic2_angle", "Mic 2 Angle", -180.0, 180.0, AIR.angles[1], Unit::None),
    lin("mic_pattern", "Mics Pattern", 0.0, 1.0, AIR.pattern, Unit::None),
    lin("mic_level", "Mics Level", -24.0, 12.0, AIR.level, Unit::Db),
    log("room_size", "Room Size", ROOMS[0], ROOMS[1], AIR.room, Unit::None),
    lin("room_reflections", "Room Reflections", 0.0, 1.0, AIR.reflections, Unit::None),
    lin("room_tone", "Room Tone", 0.0, 1.0, AIR.tone, Unit::None),
    // A chain that lies on the cymbal and sizzles (see [`super::contraption::chain`]).
    choice("chain", "Chain", &CHAIN_ON, 0),
    lin("chain_turn", "Chain Round", -180.0, 180.0, Chain::NONE.turn, Unit::None),
    lin("chain_length", "Chain Length", LENGTHS[0], LENGTHS[1], Chain::NONE.length, Unit::None),
    lin("chain_links", "Chain Links", 0.0, 1.0, Chain::NONE.links, Unit::None),
    lin("chain_weight", "Chain Weight", 0.0, 1.0, Chain::NONE.weight, Unit::None),
    lin("chain_loose", "Chain Looseness", 0.0, 1.0, Chain::NONE.loose, Unit::None),
];
/// The tracks whose notes are its kept knocks (what tg-plate and tg-workshop share).
pub(super) const KNOCKED: [ParamInfo; KNOCKS.len()] = [
    lin(KNOCKS[0], "Knocks 1", 0.0, MANUALLY, 0.0, Unit::None),
    lin(KNOCKS[1], "Knocks 2", 0.0, MANUALLY, 0.0, Unit::None),
    lin(KNOCKS[2], "Knocks 3", 0.0, MANUALLY, 0.0, Unit::None),
    lin(KNOCKS[3], "Knocks 4", 0.0, MANUALLY, 0.0, Unit::None),
];
const MATERIAL: usize = 2;
const DAMPING: usize = 5;
const DRIVE: usize = 6;
const PICKUPS: usize = 11;
const EXCITERS: usize = 18;
const EXCITER: usize = 20;
const SHAPE: usize = 30;
const SPRINGS: usize = 31;
const SOURCE: usize = 32;
const NOTE: usize = 33;
const PITCH: usize = 38;
const ECO: usize = 39;
const SENSORS: usize = 40;
const BODY: usize = 49;
const ALLOY: usize = 50;
/// Where the curves start: nine points each of the shape, the thickness and the offset, then how far out the
/// seven between the middle and the rim are.
const CURVES: usize = 53;
const REBOUND: usize = 87;
const PULSED: usize = 89;
const MICS: usize = 91;
const CHAIN: usize = 107;
/// Where the copies' lowest tone is before a note tunes it, Hz: amid what is played.
const AMID: f64 = 220.0;
/// The springs under a copy, N/m for each kilogram: it sways a few times a second.
const SWAYS: f32 = 30.0;

pub static PLATE_INFO: PluginInfo = PluginInfo {
    id: PLATE_ID,
    name: "tg-plate",
    short_name: "tg-plate",
    category: Category::Reverb,
    params: &PLATE_PARAMS,
    is_instrument: true,
    audiosuite: false,
};

/// What the damping slider takes from every mode, a second.
pub fn air_of(damping: f32) -> f32 {
    let d = damping.clamp(0.0, 1.0);
    0.35 + 30.0 * d * d
}

/// How long the sheet rings on (seconds, to a thousandth) at `hz`, by its stuff's loss and its damping.
pub fn rings_for(loss: f32, damping: f32, hz: f32) -> f32 {
    6.91 / (0.5 * loss * std::f32::consts::TAU * hz + air_of(damping))
}

/// The contraption the parameters `v` (by their places in the table) say.
fn contraption(v: impl Fn(usize) -> f32) -> Contraption {
    let pick = |i: usize| v(i).round().max(0.0) as usize;
    let mut c = PLATE;
    let sheet = &mut c.bodies[0];
    let stuff = |i: usize| Stuff::of(pick(i).min(MATERIALS.len() - 1));
    sheet.stuff = stuff(MATERIAL);
    (sheet.size, sheet.thickness, sheet.shape) = (v(MATERIAL + 1), v(MATERIAL + 2), v(SHAPE));
    sheet.springs.stiffness = v(SPRINGS);
    if v(BODY) >= 0.5 {
        sheet.kind = Kind::Cymbal;
        sheet.stuff = sheet.stuff.blend(&stuff(ALLOY), v(ALLOY + 1));
        let curve = |n: usize| std::array::from_fn(|i| v(CURVES + n * POINTS + i));
        sheet.formed = Formed {
            out: std::array::from_fn(|i| if (1..POINTS - 1).contains(&i) { v(CURVES + 3 * POINTS + i - 1) } else { FORM.out[i] }),
            shape: curve(0),
            thick: curve(1),
            offset: curve(2),
            uneven: v(ALLOY + 2),
        };
    }
    c.air = air_of(v(DAMPING));
    c.detail = if v(ECO) >= 0.5 { DETAIL_MAX / ECO_SHARE } else { DETAIL_MAX };
    let t = &mut c.transducer;
    (t.level, t.low_cut, t.high_cut) = (v(DRIVE), v(DRIVE + 1), v(DRIVE + 2));
    t.at = Spot::on(0, v(DRIVE + 3), v(DRIVE + 4));
    c.width = v(PICKUPS + 2);
    for (i, p) in c.pickups.iter_mut().enumerate() {
        p.sense = Sense::of(pick(PICKUPS + 1));
        p.at = Spot::on(0, v(PICKUPS + 3 + 2 * i), v(PICKUPS + 4 + 2 * i));
    }
    if pick(PICKUPS) == 0 {
        c.pickups[1] = Pickup::NONE;
    }
    c.notes = Notes::of(pick(EXCITERS + 1));
    for (i, e) in c.exciters.iter_mut().enumerate() {
        let at = EXCITER + 5 * i;
        (e.tip, e.weight, e.force) = (pick(at), v(at + 1), v(at + 2));
        e.at = Spot::on(0, v(at + 3), v(at + 4));
        e.rebound = v(REBOUND + i);
    }
    if pick(EXCITERS) == 0 {
        c.exciters[1] = Exciter::NONE;
    }
    let m = |i: usize| v(MICS + i);
    c.mics = Mics {
        on: m(0) >= 0.5,
        mix: m(1),
        turn: m(2),
        up: m(3),
        far: m(4),
        yaw: m(5),
        pitch: m(6),
        roll: m(7),
        apart: m(8),
        angles: [m(9), m(10)],
        pattern: m(11),
        level: m(12),
        room: m(13),
        reflections: m(14),
        tone: m(15),
    };
    let m = |i: usize| v(CHAIN + i);
    c.chain = Chain { on: m(0) >= 0.5, turn: m(1), length: m(2), links: m(3), weight: m(4), loose: m(5) };
    for (i, s) in c.sensors.iter_mut().enumerate().take(pick(SENSORS)) {
        let at = SENSORS + 1 + 4 * i;
        *s = Sensor { at: Spot::on(0, v(at), v(at + 1)), smooth: v(at + 2), scale: v(at + 3) };
    }
    c
}

/// The copy of the sheet of `c` that notes tune: its own sizes but for the thickness.
fn in_tune(mut c: Contraption) -> Contraption {
    c.tuned = Some(0);
    c.transducer = Transducer::NONE;
    c.detail = 0;
    // (Struck, not held: it rings on as the sheet does.)
    c.release = 0.0;
    // (A note cannot be a place and a pitch.)
    if c.notes == Notes::Place {
        c.notes = Notes::Both;
    }
    let sheet = &mut c.bodies[0];
    sheet.thickness *= (AMID * std::f64::consts::TAU / Form::of(sheet).low) as f32;
    // (Its springs only hold it: stiff ones would pull its tones up, off the note.)
    sheet.springs.stiffness = SWAYS * Form::of(sheet).mass as f32;
    c
}

/// The contraption the parameters say (`v`: by their ids; a missing one is at its default).
pub fn of(v: impl Fn(&str) -> Option<f32>) -> Contraption {
    contraption(|i| PLATE_PARAMS.get(i).map_or(0.0, |p| v(p.id).unwrap_or(p.default)))
}

/// A cymbal to begin with: how large and thick it is, what of, and its form.
#[derive(Clone, Copy, Debug)]
pub struct Cymbal {
    pub name: &'static str,
    /// Modelled on real ones, or nothing anyone could hammer.
    pub real: bool,
    pub size: f32,
    pub thickness: f32,
    /// Its two alloys ([`STUFFS`]), and how much of it is the second.
    pub alloys: [usize; 2],
    pub blend: f32,
    pub formed: Formed,
}

const BELL_BRONZE: usize = 9;
const LIGHT_BRONZE: usize = 10;
const BRASS: usize = 11;
const NICKEL_SILVER: usize = 12;

pub static CYMBALS: [Cymbal; 6] = [
    Cymbal { name: "ride", real: true, size: 51.0, thickness: 1.5, alloys: [BELL_BRONZE, LIGHT_BRONZE], blend: 0.0, formed: FORM },
    // (Thin, thinner still at its rim, a small bell on a low bow.)
    Cymbal {
        name: "crash",
        real: true,
        size: 41.0,
        thickness: 0.9,
        alloys: [BELL_BRONZE, LIGHT_BRONZE],
        blend: 0.3,
        formed: Formed {
            shape: [16.5, 14.6, 8.8, 6.3, 5.7, 4.6, 3.2, 1.6, 0.0],
            thick: [1.4, 1.4, 1.35, 1.25, 1.1, 0.95, 0.8, 0.65, 0.5],
            uneven: 0.4,
            ..FORM
        },
    },
    // (A bell with a flat top and steep sides, and a rim turned up.)
    Cymbal {
        name: "china",
        real: true,
        size: 46.0,
        thickness: 1.0,
        alloys: [LIGHT_BRONZE, BRASS],
        blend: 0.25,
        formed: Formed {
            out: [0.0, 0.1, 0.17, 0.22, 0.38, 0.6, 0.8, 0.9, 1.0],
            shape: [20.0, 19.8, 18.0, 12.0, 9.5, 6.5, 3.0, 2.6, 6.5],
            thick: [1.2, 1.2, 1.2, 1.15, 1.05, 1.0, 0.9, 0.85, 0.8],
            uneven: 0.8,
            ..FORM
        },
    },
    // (Hardly a cymbal: small, deep, and as thick as a bell.)
    Cymbal {
        name: "deep bowl",
        real: false,
        size: 24.0,
        thickness: 3.0,
        alloys: [BELL_BRONZE, STEEL],
        blend: 0.3,
        formed: Formed {
            shape: [40.0, 39.5, 38.5, 37.0, 34.0, 27.5, 18.5, 9.0, 0.0],
            thick: [0.8, 0.8, 0.8, 0.85, 0.9, 1.0, 1.1, 1.3, 1.6],
            uneven: 0.6,
            ..FORM
        },
    },
    Cymbal {
        name: "ripples",
        real: false,
        size: 62.0,
        thickness: 0.8,
        alloys: [NICKEL_SILVER, GLASS],
        blend: 0.5,
        formed: Formed {
            out: [0.0, 0.12, 0.25, 0.37, 0.5, 0.62, 0.75, 0.87, 1.0],
            shape: [18.0, 8.0, 17.0, 7.0, 15.0, 5.0, 13.0, 3.0, 9.0],
            thick: [0.5, 1.6, 0.5, 1.6, 0.5, 1.6, 0.5, 1.6, 0.5],
            uneven: 1.5,
            ..FORM
        },
    },
    // (Its bell hangs under it, it is a membrane in the middle, and most of it is rim.)
    Cymbal {
        name: "heavy rim",
        real: false,
        size: 90.0,
        thickness: 1.2,
        alloys: [GOLD, ALUMINUM],
        blend: 0.35,
        formed: Formed {
            shape: [0.0, 1.0, 7.0, 11.0, 10.5, 9.0, 7.0, 4.0, 1.0],
            thick: [0.2, 0.2, 0.25, 0.3, 0.4, 0.6, 1.0, 2.0, 3.0],
            offset: [0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.5, 1.0, 2.0],
            uneven: 2.5,
            ..FORM
        },
    },
];
const GLASS: usize = 3;
const STEEL: usize = 4;
const ALUMINUM: usize = 6;
const GOLD: usize = 7;

impl Cymbal {
    /// The parameters that say it, each one's id and value.
    pub fn values(&self) -> Vec<(&'static str, f32)> {
        let f = &self.formed;
        let curves = f.shape.into_iter().chain(f.thick).chain(f.offset).chain(f.out[1..POINTS - 1].iter().copied());
        let first = [
            (BODY, 1.0),
            (MATERIAL, self.alloys[0] as f32),
            (MATERIAL + 1, self.size),
            (MATERIAL + 2, self.thickness),
            (ALLOY, self.alloys[1] as f32),
            (ALLOY + 1, self.blend),
            (ALLOY + 2, f.uneven),
        ];
        first.into_iter().chain((CURVES..).zip(curves)).map(|(i, v)| (PLATE_PARAMS[i].id, v)).collect()
    }

    /// Whether the parameters, as `v` says they are, are this one's.
    pub fn is(&self, v: impl Fn(&str) -> f32) -> bool {
        self.values().into_iter().all(|(id, set)| (v(id) - set).abs() < 1e-3)
    }
}

pub struct Plate {
    p: Params,
    rig: Rig,
    dirty: bool,
}

impl Default for Plate {
    fn default() -> Self {
        Self::new()
    }
}

impl Plate {
    pub fn new() -> Plate {
        let mut p = Plate { p: Params::new(&PLATE_PARAMS), rig: Rig::tunable(), dirty: true };
        p.prepare(48_000.0, 512, 2);
        p
    }

    fn update(&mut self) {
        self.dirty = true;
    }

    fn tuned(&self) -> Option<Contraption> {
        (self.p.v(PITCH) >= 0.5).then(|| in_tune(contraption(|i| self.p.v(i))))
    }

    fn in_time(&self) -> bool {
        self.p.v(PULSED + 1) >= 0.5
    }

    fn pulse(&self) -> usize {
        self.p.v(PULSED).round().max(0.0) as usize
    }

    fn now(&self) -> (Contraption, f32, f32) {
        (by_source(contraption(|i| self.p.v(i)), self.p.v(SOURCE)), self.p.v(0), self.p.v(1) / 100.0)
    }
}

/// `c` as a device whose `source` is that plays it: struck by hand only, the notes it does take are
/// kept knocks, which go by place whatever its `notes` says.
pub(super) fn by_source(mut c: Contraption, source: f32) -> Contraption {
    if source == MANUALLY {
        c.notes = Notes::Place;
    }
    c
}

/// Has the rig's part of a [`Plugin`] done by the field `rig` (what tg-plate and tg-workshop share:
/// everything but their parameters). `now` gives the contraption, level and mix; `source`
/// whose notes strike it, `note` the pitch another track's hits must have.
macro_rules! rigged {
    ($source:expr, $note:expr) => {
        fn prepare(&mut self, sample_rate: f32, _max_block: usize, channels: usize) {
            let (c, level, mix) = self.now();
            self.rig.set_tuned(self.tuned());
            self.rig.set_pulse(self.pulse());
            self.rig.set_in_time(self.in_time());
            self.rig.prepare(sample_rate, channels, c, level, mix);
            self.dirty = false;
        }

        fn reset(&mut self) {
            self.rig.reset();
        }

        fn set_transport(&mut self, song: &crate::Transport) {
            self.rig.transport(song);
        }

        fn note_on(&mut self, offset: usize, note: u8, velocity: u8) {
            self.note_on_variant(offset, note, velocity, 0);
        }

        fn note_on_variant(&mut self, offset: usize, note: u8, velocity: u8, variant: u8) {
            if self.p.v($source) != MANUALLY || variant == KNOCK {
                self.rig.note_on(offset, note, velocity);
            }
        }

        fn note_off(&mut self, offset: usize, note: u8) {
            self.rig.note_off(offset, note);
        }

        fn midi(&mut self, offset: usize, msg: [u8; 3]) {
            self.rig.midi(offset, msg);
        }

        fn slide(&mut self, offset: usize, semitones: f32) -> bool {
            self.rig.slide(offset, semitones);
            true
        }

        fn all_notes_off(&mut self) {
            self.rig.all_notes_off();
        }

        fn wants_key(&self) -> bool {
            true
        }

        fn key_on(&mut self, offset: usize, note: u8, velocity: u8) {
            let want = self.p.v($note);
            if velocity > 0 && self.p.v($source) != MANUALLY && (want < 0.0 || want.round() as i32 == i32::from(note)) {
                self.rig.key_on(offset, note, velocity);
            }
        }

        fn key_reset(&mut self) {
            self.rig.forget(None);
        }

        fn knock_on(&mut self, offset: usize, from: usize, note: u8, velocity: u8) {
            if velocity > 0 {
                self.rig.knock_on(offset, from, note, velocity);
            }
        }

        fn knock_reset(&mut self, from: usize) {
            self.rig.forget(Some(from));
        }

        fn process(&mut self, io: &mut [Vec<f32>], frames: usize) {
            if std::mem::take(&mut self.dirty) {
                let (c, level, mix) = self.now();
                self.rig.set(c, level, mix);
                self.rig.set_tuned(self.tuned());
                self.rig.set_pulse(self.pulse());
                self.rig.set_in_time(self.in_time());
            }
            self.rig.process(io, frames);
        }

        fn contraption_reading(&self) -> Option<crate::ContraptionReading> {
            Some(self.rig.reading())
        }

        fn tail_samples(&self) -> usize {
            self.rig.tail_samples()
        }
    };
}
pub(super) use rigged;

impl Plugin for Plate {
    param_plumbing!(PLATE_INFO);
    rigged!(SOURCE, NOTE);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at_defaults() -> Contraption {
        of(|_| None)
    }

    #[test]
    fn its_defaults_are_the_preset_with_one_exciter() {
        let mut want = PLATE;
        want.exciters[1] = Exciter::NONE;
        assert_eq!(at_defaults(), want);
        assert_eq!(STUFFS, MATERIALS.map(|m| m.name));
    }

    /// What a cymbal's values say is that cymbal, none of them past its control's ends, and they sound as loud
    /// as each other, more or less.
    #[test]
    fn the_cymbals_are_what_their_values_say() {
        for cymbal in &CYMBALS {
            let values = cymbal.values();
            for (id, v) in &values {
                let p = PLATE_INFO.param(id).unwrap();
                assert!((p.min..=p.max).contains(v), "{}: {id} {v}", cymbal.name);
            }
            let b = of(|id| values.iter().find(|v| v.0 == id).map(|v| v.1)).bodies[0];
            assert_eq!((b.kind, b.size, b.thickness, b.formed), (Kind::Cymbal, cymbal.size, cymbal.thickness, cymbal.formed));
            assert_eq!(b.stuff, Stuff::of(cymbal.alloys[0]).blend(&Stuff::of(cymbal.alloys[1]), cymbal.blend));
            let mut p = Plate::new();
            assert!(values.iter().all(|(id, v)| p.set_param(id, *v)));
            p.prepare(48_000.0, 512, 2);
            p.note_on(0, 60, 100);
            let mut io = vec![vec![0.0f32; 24_000]; 2];
            p.process(&mut io, 24_000);
            let most = io[0].iter().fold(0.0f32, |a, x| a.max(x.abs()));
            assert!(most.is_finite() && (0.005..1.5).contains(&most), "{}: {most}", cymbal.name);
        }
    }

    #[test]
    fn every_parameter_but_the_source_moves_the_contraption_or_the_mix() {
        // (With two of everything, or the second's would rightly change nothing.)
        let two = |i: usize| match PLATE_PARAMS[i].id {
            "exciters" => 1.0,
            "sensors" => 2.0,
            // (Two alloys are only a cymbal's.)
            "body" => 1.0,
            "blend" => 0.5,
            _ => PLATE_PARAMS[i].default,
        };
        let was = contraption(two);
        for (i, p) in PLATE_PARAMS
            .iter()
            .enumerate()
            .filter(|(_, p)| !["level", "mix", "pitch", "pulse", "roll"].contains(&p.id) && !super::super::contraption::is_link(p.id))
        {
            let other = if two(i) == p.min { p.max } else { p.min };
            assert_ne!(contraption(|k| if k == i { other } else { two(k) }), was, "{}", p.id);
        }
    }

    /// Kept knocks strike either device by place whatever `notes` and `source` say, and a jump of one
    /// of their tracks leaves the others' knocks and the notes told of alone.
    #[test]
    fn kept_knocks_strike_by_place_and_are_void_track_by_track() {
        use super::super::contraption::EXCITER_NOTE;
        use super::super::workshop::Workshop;
        let heard = |source: f32, tell: &dyn Fn(&mut dyn Plugin)| {
            let devices: [Box<dyn Plugin>; 2] = [Box::new(Plate::new()), Box::new(Workshop::new())];
            devices.map(|mut p| {
                p.set_param("source", source);
                let mut io = vec![vec![0.0f32; 4800]; 2];
                tell(&mut *p);
                p.process(&mut io, 4800);
                io[0].iter().position(|x| x.abs() > 1e-5)
            })
        };
        for source in [0.0, 7.0, MANUALLY] {
            for note in [30, EXCITER_NOTE] {
                assert!(heard(source, &|p| p.knock_on(100, 0, note, 127)).iter().all(|at| at.is_some_and(|at| at >= 100)), "{source}, {note}");
            }
            assert_eq!(heard(source, &|p| p.knock_on(0, 0, 127, 127)), [None; 2], "a note that is no place");
        }
        let two = |p: &mut dyn Plugin| (0..2).for_each(|k| p.knock_on(100 + 2000 * k, k, 30, 127));
        let late = heard(0.0, &|p| {
            two(p);
            p.knock_reset(0);
        });
        assert!(late.iter().all(|at| at.is_some_and(|at| at >= 2100)), "{late:?}");
        let early = heard(0.0, &|p| {
            two(p);
            p.key_on(3000, 60, 127);
            p.key_reset();
        });
        assert!(early.iter().all(|at| at.is_some_and(|at| (100..2000).contains(&at))), "{early:?}");
    }

    /// What `p` sounds like once told, `blocks` of 512, with `x` coming in.
    fn sound(p: &mut Plate, blocks: usize, x: f32) -> Vec<f32> {
        let mut out = Vec::new();
        for b in 0..blocks {
            let input: Vec<f32> = (0..512).map(|i| x * ((b * 512 + i) as f32 * 0.1).sin()).collect();
            let mut io = vec![input; 2];
            p.process(&mut io, 512);
            out.extend_from_slice(&io[0]);
        }
        out
    }

    fn set(values: &[(&str, f32)]) -> Plate {
        let mut p = Plate::new();
        for (id, v) in values {
            p.set_param(id, *v);
        }
        p
    }

    /// How much of `hz` is in `x`.
    fn tone(x: &[f32], hz: f64) -> f64 {
        let turn = |i: usize| std::f64::consts::TAU * hz / 48_000.0 * i as f64;
        let window = |i: usize| 0.5 - 0.5 * (std::f64::consts::TAU * i as f64 / x.len() as f64).cos();
        let (re, im) = x.iter().enumerate().fold((0.0, 0.0), |(re, im), (i, v)| {
            let v = f64::from(*v) * window(i);
            (re + v * turn(i).cos(), im + v * turn(i).sin())
        });
        re.hypot(im)
    }

    /// In tune a note's lowest tone is at its pitch, whatever the sheet, about as loud all over two
    /// octaves, and bent as the wheel bends it; free, every note sounds the same.
    #[test]
    fn in_tune_a_note_has_its_pitch() {
        for sheet in
            [[4.0, 100.0, 0.5, 1.3, 400.0], [3.0, 40.0, 3.0, 1.0, 20.0], [6.0, 200.0, 8.0, 1.6, 200_000.0], [4.0, 100.0, 0.5, 1.3, 200_000.0]]
        {
            let heard = |tuned: f32, note: u8, bent: bool| {
                let [material, size, thickness, shape, springs] = sheet;
                let mut p = set(&[
                    ("mix", 100.0),
                    ("material", material),
                    ("size", size),
                    ("thickness", thickness),
                    ("shape", shape),
                    ("springs", springs),
                    ("pitch", tuned),
                ]);
                p.set_param("exciter1_x", 0.1);
                p.set_param("exciter1_y", 0.1);
                if bent {
                    p.midi(0, [0xE0, 0x7F, 0x7F]);
                }
                p.note_on(0, note, 100);
                sound(&mut p, 32, 0.0)
            };
            assert_eq!(heard(0.0, 48, false), heard(0.0, 65, false), "{sheet:?}: free");
            let mut loud = Vec::new();
            for note in [48, 53, 60, 65, 72] {
                let x = heard(1.0, note, false);
                let hz = |n: u8| 440.0 * 2f64.powf((f64::from(n) - 69.0) / 12.0);
                let its = tone(&x[2048..], hz(note));
                for other in [note - 5, note - 1, note + 1] {
                    assert!(its > 5.0 * tone(&x[2048..], hz(other)), "{sheet:?}: {note} against {other}");
                }
                loud.push(x.iter().map(|v| v * v).sum::<f32>().sqrt());
                let up = heard(1.0, note, true);
                assert!(tone(&up[2048..], hz(note + 2)) > 5.0 * tone(&up[2048..], hz(note)), "{sheet:?}: {note} bent");
            }
            let (least, most) = loud.iter().fold((f32::MAX, 0.0f32), |(a, b), v| (a.min(*v), b.max(*v)));
            assert!(most < 3.0 * least, "{sheet:?}: {loud:?}");
        }
    }

    /// Only what notes strike is tuned: sound coming in, the hand and kept knocks have the sheet itself.
    #[test]
    fn in_tune_the_sheet_itself_goes_on_as_it_is() {
        let tells: [(&dyn Fn(&mut Plate), f32); 2] = [(&|_| {}, 0.3), (&|p| p.knock_on(0, 0, 30, 100), 0.0)];
        for (tell, x) in tells {
            let [free, tuned] = [0.0, 1.0].map(|tuned| {
                let mut p = set(&[("pitch", tuned)]);
                tell(&mut p);
                sound(&mut p, 8, x)
            });
            assert!(free == tuned && free.iter().any(|v| v.abs() > 1e-4));
        }
        // What rang in tune rings on when it is free again; and all comes to rest.
        let mut p = set(&[("pitch", 1.0), ("mix", 100.0), ("damping", 1.0)]);
        p.note_on(0, 60, 127);
        let was = sound(&mut p, 4, 0.0);
        assert_eq!(p.contraption_reading().unwrap().exciters[0].0, 1, "and is seen");
        p.set_param("pitch", 0.0);
        let on = sound(&mut p, 1, 0.0);
        assert!(was.iter().chain(&on[256..]).any(|v| *v != 0.0) && on[256..].iter().any(|v| v.abs() > 1e-5));
        let rests = (0..60).position(|_| sound(&mut p, 50, 0.0).iter().all(|v| *v == 0.0));
        assert!(rests.is_some_and(|half_seconds| half_seconds < 20), "{rests:?}");
    }

    /// The picture is told of every strike by a note or a kept knock, each once and when it sounds, not of the
    /// hand's; and how loud the transducer is, by its own level.
    #[test]
    fn its_reading_tells_what_notes_struck_and_how_loud_the_transducer_is() {
        use super::super::contraption::{EXCITER_NOTE, hand, note_at};
        let mut p = Plate::new();
        let mut io = vec![vec![0.0f32; 480]; 2];
        let mut after = |p: &mut Plate, x: f32| {
            io.iter_mut().for_each(|c| c.iter_mut().enumerate().for_each(|(i, v)| *v = x * (i as f32 * 0.1).sin()));
            p.process(&mut io, 480);
            p.contraption_reading().unwrap()
        };
        p.note_on(0, 60, 127);
        p.key_on(480 + 100, 60, 64);
        assert_eq!(after(&mut p, 0.0).exciters.map(|e| e.0), [1, 0], "the second is not due yet, and there is one exciter");
        let r = after(&mut p, 0.0);
        assert!(r.exciters[0].0 == 2 && (r.exciters[0].1 - 0.5).abs() < 0.01 && r.places == 0, "{r:?}");
        p.knock_on(0, 0, EXCITER_NOTE, 127);
        p.knock_on(0, 0, note_at([0.2, 0.9]), 127);
        let r = after(&mut p, 0.0);
        assert_eq!((r.exciters[0].0, r.places), (3, 1));
        let (at, hard) = r.struck[0];
        assert!(at.body == Some(0) && (at.x - 0.2).abs() < 0.1 && (at.y - 0.9).abs() < 0.1 && hard == 1.0, "{at:?}");
        for (c, v) in [(hand::WITH, 1), (hand::HARD, 127), (hand::KNOCK, 1), (hand::WITH, 0), (hand::KNOCK, 2)] {
            p.midi(0, [0xB0, c, v]);
        }
        let r = after(&mut p, 0.0);
        assert_eq!((r.exciters[0].0, r.places, r.shake), (3, 1, 0.0), "the hand's own, seen already");
        let quiet = after(&mut p, 0.1).shake;
        let loud = after(&mut p, 0.4).shake;
        assert!(quiet > 0.02 && loud > 2.0 * quiet && loud < 1.0, "{quiet}, {loud}");
        let gone = (0..100).map(|_| after(&mut p, 0.0).shake).last().unwrap();
        assert!(gone < 0.01, "{gone}");
    }

    /// Struck "manually" neither device takes a note, its own or another track's; a kept knock and the
    /// hand strike it, a knock by its place whatever `notes` says. `source` still means what it did.
    #[test]
    fn struck_manually_only_the_hand_and_its_kept_knocks_strike() {
        use super::super::contraption::{EXCITER_NOTE, hand};
        use super::super::workshop::Workshop;
        let heard = |source: f32, notes: f32, tell: &dyn Fn(&mut dyn Plugin)| {
            let devices: [Box<dyn Plugin>; 2] = [Box::new(Plate::new()), Box::new(Workshop::new())];
            devices.map(|mut p| {
                p.set_param("source", source);
                p.set_param("notes", notes);
                let mut io = vec![vec![0.0f32; 4800]; 2];
                tell(&mut *p);
                p.process(&mut io, 4800);
                io[0].iter().fold(0.0f32, |m, x| m.max(x.abs())) > 1e-4
            })
        };
        let first = 3.0;
        for source in [0.0, 1.0, 7.0, 16_777_214.0] {
            assert_eq!(heard(source, first, &|p| p.note_on(0, 60, 127)), [true; 2], "{source}");
            assert_eq!(heard(source, first, &|p| p.key_on(0, 60, 127)), [true; 2], "{source}");
        }
        assert_eq!(heard(MANUALLY, first, &|p| p.note_on(0, 60, 127)), [false; 2]);
        assert_eq!(heard(MANUALLY, first, &|p| p.note_on_variant(0, 60, 127, 1)), [false; 2]);
        assert_eq!(heard(MANUALLY, first, &|p| p.key_on(0, 60, 127)), [false; 2]);
        assert_eq!(heard(MANUALLY, first, &|p| p.note_on_variant(0, EXCITER_NOTE, 127, KNOCK)), [true; 2]);
        // (No exciter's note: silent by place, though the first exciter would take it.)
        assert_eq!(heard(MANUALLY, first, &|p| p.note_on_variant(0, 127, 127, KNOCK)), [false; 2]);
        let knock = |p: &mut dyn Plugin| [(hand::WITH, 1), (hand::HARD, 127), (hand::KNOCK, 1)].iter().for_each(|&(c, v)| p.midi(0, [0xB0, c, v]));
        assert_eq!(heard(MANUALLY, first, &knock), [true; 2]);
        for p in [&PLATE_INFO, &super::super::workshop::WORKSHOP_INFO].map(|i| i.param("source").unwrap()) {
            assert_eq!((p.min, p.max, p.default, p.clamp(MANUALLY)), (0.0, 16_777_215.0, 0.0, MANUALLY), "its range is as it was");
        }
    }
}
