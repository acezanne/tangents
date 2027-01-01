//! tg-workshop: the contraption toolkit (see [`super::contraption`]) as a device, every number of
//! a [`Contraption`] a parameter of its own. An instrument (notes strike the exciters) and an insert
//! (the track's sound shakes the transducer's body) alike.
//!
//! **A contraption is its parameters**: [`of`] makes one of the values and [`write`] the values
//! of one, both by [`each`], which goes through a contraption's parts in the table's order.
//! So a contraption is saved with the project, undone, automated and moved by the matrix as any
//! device's parameters are, and a preset is a list of values.
//!
//! Raw on purpose: a bench for finding out what is worth making into a device.

use super::contraption::presets::PLATE;
use super::contraption::{BODIES, Contraption, DETAIL_MAX, HOLDS, Hold, KINDS, KNOCK, Kind, LIGHTEST, MANUALLY, NOTES, Notes, Rig, SENSES, Sense, Spot, TIP_NAMES, WAYS, Way};
use super::contraption::sway::SCALE_MAX;
use super::plate::{KNOCKED, by_source, rigged};
use crate::params::{Params, choice, lin, log, param_plumbing};
use crate::{Category, ParamInfo, Plugin, PluginInfo, Unit};

pub const WORKSHOP_ID: &str = "tg-workshop";

/// A place's body, and a joint's far end.
pub static ON: [&str; 4] = ["none", "1", "2", "3"];
pub static TO: [&str; 4] = ["ground", "1", "2", "3"];
pub static TUNED: [&str; 4] = ["none", "1", "2", "3"];

/// What it is before anything is chosen.
const D: Contraption = PLATE;

/// A place's body as a choice.
const fn on(at: &Spot) -> usize {
    match at.body {
        Some(b) => b + 1,
        None => 0,
    }
}

macro_rules! body {
    ($n:literal, $i:literal) => {
        [
            choice(concat!("body", $n), concat!("Body ", $n), &KINDS, D.bodies[$i].kind as usize),
            log(concat!("body", $n, "_stiffness"), concat!("Body ", $n, " Stiffness"), 0.01, 300.0, D.bodies[$i].stuff.stiffness, Unit::None),
            log(concat!("body", $n, "_density"), concat!("Body ", $n, " Density"), 100.0, 20_000.0, D.bodies[$i].stuff.density, Unit::None),
            log(concat!("body", $n, "_loss"), concat!("Body ", $n, " Loss"), 0.0001, 0.3, D.bodies[$i].stuff.loss, Unit::None),
            log(concat!("body", $n, "_size"), concat!("Body ", $n, " Size"), 3.0, 300.0, D.bodies[$i].size, Unit::None),
            log(concat!("body", $n, "_shape"), concat!("Body ", $n, " Shape"), 1.0, 20.0, D.bodies[$i].shape, Unit::None),
            log(concat!("body", $n, "_thickness"), concat!("Body ", $n, " Thickness"), 0.1, 50.0, D.bodies[$i].thickness, Unit::None),
            log(concat!("body", $n, "_springs"), concat!("Body ", $n, " Springs"), 20.0, 200_000.0, D.bodies[$i].springs.stiffness, Unit::None),
            log(concat!("body", $n, "_springs_loss"), concat!("Body ", $n, " Springs Loss"), 0.001, 1.0, D.bodies[$i].springs.loss, Unit::None),
            lin(concat!("body", $n, "_springs_place"), concat!("Body ", $n, " Springs Place"), 0.0, 0.45, D.bodies[$i].springs.place, Unit::None),
        ]
    };
}

macro_rules! joint {
    ($n:literal, $i:literal) => {
        [
            choice(concat!("joint", $n), concat!("Joint ", $n), &HOLDS, D.joints[$i].hold as usize),
            choice(concat!("joint", $n, "_from"), concat!("Joint ", $n, " From"), &ON, on(&D.joints[$i].from)),
            lin(concat!("joint", $n, "_from_x"), concat!("Joint ", $n, " From X"), 0.0, 1.0, D.joints[$i].from.x, Unit::None),
            lin(concat!("joint", $n, "_from_y"), concat!("Joint ", $n, " From Y"), 0.0, 1.0, D.joints[$i].from.y, Unit::None),
            choice(concat!("joint", $n, "_to"), concat!("Joint ", $n, " To"), &TO, on(&D.joints[$i].to)),
            lin(concat!("joint", $n, "_to_x"), concat!("Joint ", $n, " To X"), 0.0, 1.0, D.joints[$i].to.x, Unit::None),
            lin(concat!("joint", $n, "_to_y"), concat!("Joint ", $n, " To Y"), 0.0, 1.0, D.joints[$i].to.y, Unit::None),
            log(concat!("joint", $n, "_stiffness"), concat!("Joint ", $n, " Stiffness"), 20.0, 1_000_000.0, D.joints[$i].stiffness, Unit::None),
            log(concat!("joint", $n, "_loss"), concat!("Joint ", $n, " Loss"), 0.001, 1.0, D.joints[$i].loss, Unit::None),
        ]
    };
}

macro_rules! damper {
    ($n:literal, $i:literal) => {
        [
            choice(concat!("damper", $n, "_on"), concat!("Damper ", $n, " On"), &ON, on(&D.dampers[$i].at)),
            lin(concat!("damper", $n, "_x"), concat!("Damper ", $n, " X"), 0.0, 1.0, D.dampers[$i].at.x, Unit::None),
            lin(concat!("damper", $n, "_y"), concat!("Damper ", $n, " Y"), 0.0, 1.0, D.dampers[$i].at.y, Unit::None),
            lin(concat!("damper", $n, "_amount"), concat!("Damper ", $n, " Amount"), 0.0, 1.0, D.dampers[$i].amount, Unit::None),
            lin(concat!("damper", $n, "_width"), concat!("Damper ", $n, " Width"), 0.0, 1.0, D.dampers[$i].width, Unit::None),
        ]
    };
}

macro_rules! exciter {
    ($n:literal, $i:literal) => {
        [
            choice(concat!("exciter", $n), concat!("Exciter ", $n), &WAYS, D.exciters[$i].way as usize),
            choice(concat!("exciter", $n, "_on"), concat!("Exciter ", $n, " On"), &ON, on(&D.exciters[$i].at)),
            lin(concat!("exciter", $n, "_x"), concat!("Exciter ", $n, " X"), 0.0, 1.0, D.exciters[$i].at.x, Unit::None),
            lin(concat!("exciter", $n, "_y"), concat!("Exciter ", $n, " Y"), 0.0, 1.0, D.exciters[$i].at.y, Unit::None),
            choice(concat!("exciter", $n, "_material"), concat!("Exciter ", $n, " Material"), &TIP_NAMES, D.exciters[$i].tip),
            lin(concat!("exciter", $n, "_weight"), concat!("Exciter ", $n, " Weight"), LIGHTEST, 1.0, D.exciters[$i].weight, Unit::None),
            lin(concat!("exciter", $n, "_force"), concat!("Exciter ", $n, " Force"), 0.0, 1.0, D.exciters[$i].force, Unit::None),
            lin(concat!("exciter", $n, "_rebound"), concat!("Exciter ", $n, " Rebound"), 0.0, 1.0, D.exciters[$i].rebound, Unit::None),
        ]
    };
}

macro_rules! pickup {
    ($n:literal, $i:literal) => {
        [
            choice(concat!("pickup", $n, "_on"), concat!("Pickup ", $n, " On"), &ON, on(&D.pickups[$i].at)),
            lin(concat!("pickup", $n, "_x"), concat!("Pickup ", $n, " X"), 0.0, 1.0, D.pickups[$i].at.x, Unit::None),
            lin(concat!("pickup", $n, "_y"), concat!("Pickup ", $n, " Y"), 0.0, 1.0, D.pickups[$i].at.y, Unit::None),
            choice(concat!("pickup", $n, "_type"), concat!("Pickup ", $n, " Type"), &SENSES, D.pickups[$i].sense as usize),
            lin(concat!("pickup", $n, "_level"), concat!("Pickup ", $n, " Level"), -36.0, 24.0, D.pickups[$i].level, Unit::Db),
        ]
    };
}

macro_rules! sensor {
    ($n:literal, $i:literal) => {
        [
            choice(concat!("sensor", $n, "_on"), concat!("Sensor ", $n, " On"), &ON, on(&D.sensors[$i].at)),
            lin(concat!("sensor", $n, "_x"), concat!("Sensor ", $n, " X"), 0.0, 1.0, D.sensors[$i].at.x, Unit::None),
            lin(concat!("sensor", $n, "_y"), concat!("Sensor ", $n, " Y"), 0.0, 1.0, D.sensors[$i].at.y, Unit::None),
            lin(concat!("sensor", $n, "_smooth"), concat!("Sensor ", $n, " Smoothing"), 0.0, 1.0, D.sensors[$i].smooth, Unit::None),
            lin(concat!("sensor", $n, "_scale"), concat!("Sensor ", $n, " Scale"), 0.0, SCALE_MAX, D.sensors[$i].scale, Unit::None),
        ]
    };
}

const ALL: [ParamInfo; 6] = [
    lin("width", "Width", 0.0, 1.0, D.width, Unit::None),
    choice("notes", "Notes", &NOTES, D.notes as usize),
    choice("tuned", "Tuned Body", &TUNED, 0),
    lin("release", "Release", 0.0, 1.0, D.release, Unit::None),
    log("air", "Air", 0.05, 60.0, D.air, Unit::None),
    log("detail", "Detail", 16.0, DETAIL_MAX as f32, D.detail as f32, Unit::None),
];

const SHAKER: [ParamInfo; 6] = [
    choice("transducer_on", "Transducer On", &ON, on(&D.transducer.at)),
    lin("transducer_x", "Transducer X", 0.0, 1.0, D.transducer.at.x, Unit::None),
    lin("transducer_y", "Transducer Y", 0.0, 1.0, D.transducer.at.y, Unit::None),
    lin("transducer_level", "Transducer Level", -36.0, 24.0, D.transducer.level, Unit::Db),
    log("transducer_low_cut", "Transducer Low Cut", 20.0, 2000.0, D.transducer.low_cut, Unit::Hz),
    log("transducer_high_cut", "Transducer High Cut", 100.0, 20_000.0, D.transducer.high_cut, Unit::Hz),
];

/// The table's parts, in order: [`each`] goes through a contraption the same way.
const OWN: [ParamInfo; 2] = [lin("level", "Level", -36.0, 12.0, 0.0, Unit::Db), lin("mix", "Mix", 0.0, 100.0, 50.0, Unit::Percent)];
const KEY: [ParamInfo; 2] = [lin("source", "Source", 0.0, MANUALLY, 0.0, Unit::None), lin("note", "Note", -1.0, 127.0, -1.0, Unit::None)];
const PARTS: [&[ParamInfo]; 19] = [
    &OWN,
    &ALL,
    &body!("1", 0),
    &body!("2", 1),
    &body!("3", 2),
    &joint!("1", 0),
    &joint!("2", 1),
    &joint!("3", 2),
    &damper!("1", 0),
    &damper!("2", 1),
    &exciter!("1", 0),
    &exciter!("2", 1),
    &SHAKER,
    &pickup!("1", 0),
    &pickup!("2", 1),
    &sensor!("1", 0),
    &sensor!("2", 1),
    &KEY,
    &KNOCKED,
];
const COUNT: usize = {
    let (mut n, mut i) = (0, 0);
    while i < PARTS.len() {
        n += PARTS[i].len();
        i += 1;
    }
    n
};
/// Where a contraption's values start in the table, and the key's track and pitch.
const FROM: usize = OWN.len();
const SOURCE: usize = COUNT - KNOCKED.len() - KEY.len();
const NOTE: usize = SOURCE + 1;

static WORKSHOP_PARAMS: [ParamInfo; COUNT] = {
    let mut out = [OWN[0]; COUNT];
    let (mut n, mut i) = (0, 0);
    while i < PARTS.len() {
        let mut k = 0;
        while k < PARTS[i].len() {
            out[n] = PARTS[i][k];
            n += 1;
            k += 1;
        }
        i += 1;
    }
    out
};

pub static WORKSHOP_INFO: PluginInfo = PluginInfo {
    id: WORKSHOP_ID,
    name: "tg-workshop",
    short_name: "tg-wrksh",
    category: Category::Instrument,
    params: &WORKSHOP_PARAMS,
    is_instrument: true,
    audiosuite: false,
};

/// A part of a contraption as a parameter's value.
trait Value {
    fn get(&self) -> f32;
    fn set(&mut self, v: f32);
}

impl Value for f32 {
    fn get(&self) -> f32 {
        *self
    }
    fn set(&mut self, v: f32) {
        *self = v;
    }
}

fn index(v: f32) -> usize {
    v.round().max(0.0) as usize
}

impl Value for usize {
    fn get(&self) -> f32 {
        *self as f32
    }
    fn set(&mut self, v: f32) {
        *self = index(v);
    }
}

/// A body's number: 0 is none.
impl Value for Option<usize> {
    fn get(&self) -> f32 {
        self.map_or(0.0, |b| (b + 1) as f32)
    }
    fn set(&mut self, v: f32) {
        *self = index(v).checked_sub(1).filter(|b| *b < BODIES);
    }
}

macro_rules! chosen {
    ($($kind:ty),*) => {
        $(impl Value for $kind {
            fn get(&self) -> f32 {
                self.index() as f32
            }
            fn set(&mut self, v: f32) {
                *self = <$kind>::of(index(v));
            }
        })*
    };
}
chosen!(Kind, Hold, Way, Sense, Notes);

/// Goes through everything a contraption says, in the table's order.
fn each(c: &mut Contraption, mut f: impl FnMut(&mut dyn Value)) {
    let mut all = |vs: &mut [&mut dyn Value]| vs.iter_mut().for_each(|v| f(*v));
    all(&mut [&mut c.width, &mut c.notes, &mut c.tuned, &mut c.release, &mut c.air, &mut c.detail]);
    for b in &mut c.bodies {
        all(&mut [&mut b.kind, &mut b.stuff.stiffness, &mut b.stuff.density, &mut b.stuff.loss, &mut b.size, &mut b.shape, &mut b.thickness]);
        all(&mut [&mut b.springs.stiffness, &mut b.springs.loss, &mut b.springs.place]);
    }
    for j in &mut c.joints {
        all(&mut [&mut j.hold, &mut j.from.body, &mut j.from.x, &mut j.from.y, &mut j.to.body, &mut j.to.x, &mut j.to.y]);
        all(&mut [&mut j.stiffness, &mut j.loss]);
    }
    for d in &mut c.dampers {
        all(&mut [&mut d.at.body, &mut d.at.x, &mut d.at.y, &mut d.amount, &mut d.width]);
    }
    for e in &mut c.exciters {
        all(&mut [&mut e.way, &mut e.at.body, &mut e.at.x, &mut e.at.y, &mut e.tip, &mut e.weight, &mut e.force, &mut e.rebound]);
    }
    let t = &mut c.transducer;
    all(&mut [&mut t.at.body, &mut t.at.x, &mut t.at.y, &mut t.level, &mut t.low_cut, &mut t.high_cut]);
    for p in &mut c.pickups {
        all(&mut [&mut p.at.body, &mut p.at.x, &mut p.at.y, &mut p.sense, &mut p.level]);
    }
    for s in &mut c.sensors {
        all(&mut [&mut s.at.body, &mut s.at.x, &mut s.at.y, &mut s.smooth, &mut s.scale]);
    }
}

/// The contraption the parameters say (`v`: by their places in the table).
fn read(v: impl Fn(usize) -> f32) -> Contraption {
    let mut c = Contraption::EMPTY;
    let mut i = FROM;
    each(&mut c, |x| {
        x.set(v(i));
        i += 1;
    });
    c
}

/// The parameters that say `c`: each one's id and value.
pub fn write(c: &Contraption) -> Vec<(&'static str, f32)> {
    let (mut c, mut out) = (*c, Vec::with_capacity(COUNT));
    each(&mut c, |x| {
        if let Some(p) = WORKSHOP_PARAMS.get(FROM + out.len()) {
            out.push((p.id, p.clamp(x.get())));
        }
    });
    out
}

/// The contraption the parameters say (`v`: by their ids; a missing one is at its default).
pub fn of(v: impl Fn(&str) -> Option<f32>) -> Contraption {
    read(|i| WORKSHOP_PARAMS.get(i).map_or(0.0, |p| v(p.id).unwrap_or(p.default)))
}

pub struct Workshop {
    p: Params,
    rig: Rig,
    dirty: bool,
}

impl Default for Workshop {
    fn default() -> Self {
        Self::new()
    }
}

impl Workshop {
    pub fn new() -> Workshop {
        let mut w = Workshop { p: Params::new(&WORKSHOP_PARAMS), rig: Rig::new(), dirty: true };
        w.prepare(48_000.0, 512, 2);
        w
    }

    fn update(&mut self) {
        self.dirty = true;
    }

    /// (Its notes tune what its own `tuned` says.)
    fn tuned(&self) -> Option<Contraption> {
        None
    }

    fn in_time(&self) -> bool {
        false
    }

    fn pulse(&self) -> usize {
        super::contraption::PULSE
    }

    fn now(&self) -> (Contraption, f32, f32) {
        (by_source(read(|i| self.p.v(i)), self.p.v(SOURCE)), self.p.v(0), self.p.v(1) / 100.0)
    }
}

impl Plugin for Workshop {
    param_plumbing!(WORKSHOP_INFO);
    rigged!(SOURCE, NOTE);
}

#[cfg(test)]
mod tests {
    use super::super::contraption::presets::PRESETS;
    use super::*;

    #[test]
    fn a_contraption_is_its_parameters_and_back() {
        for p in &PRESETS {
            let said = write(&p.contraption);
            assert_eq!(said.len(), COUNT - OWN.len() - KEY.len() - KNOCKED.len(), "every parameter is a part and every part a parameter");
            let back = of(|id| said.iter().find(|(i, _)| *i == id).map(|v| v.1));
            assert_eq!(back, p.contraption, "{}: nothing of it is out of the table's ranges", p.name);
        }
    }

    #[test]
    fn its_defaults_are_a_contraption_that_sounds() {
        assert_eq!(of(|_| None), D);
        let mut ids: Vec<_> = WORKSHOP_PARAMS.iter().map(|p| p.id).collect();
        ids.sort_unstable();
        ids.dedup();
        assert_eq!(ids.len(), COUNT, "no two share an id");
    }
}
