//! tg-plate: a sheet of metal (or glass, wood, plastic, rubber) floating on springs, as a plate
//! reverb you can also knock on.
//!
//! As an insert the track's sound shakes the sheet through a transducer (its low and high cut
//! before it), and one or two pickups listen: two are the left and the right, as wide apart as
//! `width` says. Notes strike the sheet with one or two exciters, each of its own material: as an
//! instrument the track's notes, as an insert those of the track it is on or of another
//! (`source`, `note`, as tg-duck's), or none but the hand's kept knocks
//! ([`super::contraption::MANUALLY`]). Knocks kept on tracks of their own strike it besides
//! ([`super::contraption::KNOCKS`]). Where everything is on the sheet decides which of its modes
//! are heard and struck. The springs it floats on are not drawn, but they are there: soft, the
//! sheet only sways on them; stiff, they lift its lowest modes into hearing.
//!
//! There is no reverb algorithm here: the sheet is a physical model with up to
//! [`super::contraption::DETAIL_MAX`] modes (see [`super::contraption`]), and this device is that
//! toolkit's config with a panel's worth of parameters.

use super::contraption::presets::PLATE;
use super::contraption::{Contraption, DETAIL_MAX, Exciter, KNOCK, KNOCKS, MANUALLY, MATERIALS, NOTES, Notes, Pickup, Rig, SENSES, Sense, Spot, Stuff, TIP_NAMES};
use crate::params::{Params, choice, lin, log, param_plumbing};
use crate::{Category, ParamInfo, Plugin, PluginInfo, Unit};

pub const PLATE_ID: &str = "tg-plate";

/// The sheet's materials, by name (`MATERIALS`' order; a test holds them together).
pub static STUFFS: [&str; 8] = ["rubber", "plastic", "wood", "glass", "steel", "copper", "aluminum", "gold"];
/// One or two of something.
pub static COUNTS: [&str; 2] = ["one", "two"];

const P: Contraption = PLATE;

static PLATE_PARAMS: [ParamInfo; 38] = [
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
    lin("exciter1_weight", "Exciter 1 Weight", 0.0, 1.0, P.exciters[0].weight, Unit::None),
    lin("exciter1_force", "Exciter 1 Force", 0.0, 1.0, P.exciters[0].force, Unit::None),
    lin("exciter1_x", "Exciter 1 X", 0.0, 1.0, P.exciters[0].at.x, Unit::None),
    lin("exciter1_y", "Exciter 1 Y", 0.0, 1.0, P.exciters[0].at.y, Unit::None),
    choice("exciter2_material", "Exciter 2 Material", &TIP_NAMES, P.exciters[1].tip),
    lin("exciter2_weight", "Exciter 2 Weight", 0.0, 1.0, P.exciters[1].weight, Unit::None),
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

/// How long the sheet rings on (seconds, to a thousandth) at `hz`, by its material and damping.
pub fn rings_for(material: usize, damping: f32, hz: f32) -> f32 {
    let loss = MATERIALS.get(material).map_or(0.0, |m| m.damping);
    6.91 / (0.5 * loss * std::f32::consts::TAU * hz + air_of(damping))
}

/// The contraption the parameters `v` (by their places in the table) say.
fn contraption(v: impl Fn(usize) -> f32) -> Contraption {
    let pick = |i: usize| v(i).round().max(0.0) as usize;
    let mut c = PLATE;
    let sheet = &mut c.bodies[0];
    let m = &MATERIALS[pick(MATERIAL).min(MATERIALS.len() - 1)];
    sheet.stuff = Stuff { stiffness: m.stiffness, density: m.density, loss: m.damping };
    (sheet.size, sheet.thickness, sheet.shape) = (v(MATERIAL + 1), v(MATERIAL + 2), v(SHAPE));
    sheet.springs.stiffness = v(SPRINGS);
    c.air = air_of(v(DAMPING));
    c.detail = DETAIL_MAX;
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
    }
    if pick(EXCITERS) == 0 {
        c.exciters[1] = Exciter::NONE;
    }
    c
}

/// The contraption the parameters say (`v`: by their ids; a missing one is at its default).
pub fn of(v: impl Fn(&str) -> Option<f32>) -> Contraption {
    contraption(|i| PLATE_PARAMS.get(i).map_or(0.0, |p| v(p.id).unwrap_or(p.default)))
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
        let mut p = Plate { p: Params::new(&PLATE_PARAMS), rig: Rig::new(), dirty: true };
        p.prepare(48_000.0, 512, 2);
        p
    }

    fn update(&mut self) {
        self.dirty = true;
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
            self.rig.prepare(sample_rate, channels, c, level, mix);
            self.dirty = false;
        }

        fn reset(&mut self) {
            self.rig.reset();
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
            }
            self.rig.process(io, frames);
        }

        fn contraption_reading(&self) -> Option<crate::ContraptionReading> {
            Some(self.rig.machine().reading())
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

    #[test]
    fn every_parameter_but_the_source_moves_the_contraption_or_the_mix() {
        // (With two of everything, or the second's would rightly change nothing.)
        let two = |i: usize| if PLATE_PARAMS[i].id == "exciters" { 1.0 } else { PLATE_PARAMS[i].default };
        let was = contraption(two);
        for (i, p) in PLATE_PARAMS.iter().enumerate().filter(|(_, p)| !["level", "mix"].contains(&p.id) && !super::super::contraption::is_link(p.id)) {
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
