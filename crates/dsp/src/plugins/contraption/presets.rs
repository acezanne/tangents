//! Contraptions ready made: nothing but config. The first two are tg-pop and tg-plate (the devices
//! of those names, put together from the toolkit's parts); the others show what else there is.

use super::{Body, Contraption, Damper, Exciter, Hold, Joint, Kind, Notes, Pickup, Sense, Spot, Springs, Stuff, Transducer, Way};

/// A contraption by name.
pub struct Preset {
    pub name: &'static str,
    /// What it is, in a line.
    pub about: &'static str,
    pub contraption: Contraption,
}

/// `MATERIALS`' and `TIPS`' numbers.
const PLASTIC: usize = 1;
const WOOD: usize = 2;
const STEEL: usize = 4;
const WOODEN: usize = 0;
const FELT: usize = 3;
const RUBBER: usize = 4;

const E: Contraption = Contraption::EMPTY;

/// tg-pop at its defaults: a plastic stick standing on a sheet of steel on four springs. Notes
/// pull the stick, stiffened to their pitch; the hand knocks on the plate.
pub const POP: Contraption = Contraption {
    bodies: [
        Body {
            kind: Kind::Plate,
            stuff: Stuff::of(STEEL),
            size: 20.0,
            shape: 1.3,
            thickness: 2.0,
            springs: Springs { stiffness: 2000.0, loss: 0.01, place: 0.2 },
            ..Body::NONE
        },
        Body { kind: Kind::Stick, stuff: Stuff::of(PLASTIC), size: 10.0, thickness: 6.0, ..Body::NONE },
        Body::NONE,
    ],
    joints: [Joint { hold: Hold::Stand, from: Spot::on(1, 0.0, 0.5), to: Spot::on(0, 0.38, 0.44), ..Joint::NONE }, Joint::NONE, Joint::NONE],
    exciters: [
        Exciter { way: Way::Pluck, at: Spot::on(1, 1.0, 0.5), tip: WOODEN, weight: 0.5, force: 1.0, rebound: 0.0 },
        Exciter { way: Way::Strike, at: Spot::on(0, 0.5, 0.5), tip: WOODEN, weight: 0.5, force: 1.0, rebound: 0.0 },
    ],
    pickups: [Pickup { at: Spot::on(0, 0.3, 0.3), ..Pickup::NONE }, Pickup { at: Spot::on(0, 0.7, 0.3), ..Pickup::NONE }],
    notes: Notes::First,
    tuned: Some(1),
    detail: 36,
    ..E
};

/// tg-plate at its defaults: a large thin sheet of steel, a transducer to shake it with the
/// track, two pickups, and a wooden and a felt beater for the notes.
pub const PLATE: Contraption = Contraption {
    bodies: [
        Body {
            kind: Kind::Plate,
            stuff: Stuff::of(STEEL),
            size: 100.0,
            shape: 1.3,
            thickness: 0.5,
            springs: Springs { stiffness: 400.0, loss: 0.02, place: 0.2 },
            ..Body::NONE
        },
        Body::NONE,
        Body::NONE,
    ],
    exciters: [
        Exciter { way: Way::Strike, at: Spot::on(0, 0.32, 0.68), tip: WOODEN, weight: 0.5, force: 0.7, rebound: 0.0 },
        Exciter { way: Way::Strike, at: Spot::on(0, 0.7, 0.6), tip: FELT, weight: 0.5, force: 0.7, rebound: 0.0 },
    ],
    transducer: Transducer { at: Spot::on(0, 0.44, 0.42), level: 0.0, low_cut: 80.0, high_cut: 7000.0 },
    pickups: [Pickup { at: Spot::on(0, 0.18, 0.28), ..Pickup::NONE }, Pickup { at: Spot::on(0, 0.83, 0.36), ..Pickup::NONE }],
    // (The device's damping at 0.2, see `plate::air_of`.)
    air: 0.35 + 30.0 * 0.2 * 0.2,
    detail: super::DETAIL_MAX,
    ..E
};

/// Two strings, a fifth apart in length, whose bridges stand on a wooden board.
const STRINGS: Contraption = Contraption {
    bodies: [
        Body {
            kind: Kind::Plate,
            stuff: Stuff::of(WOOD),
            size: 60.0,
            shape: 1.6,
            thickness: 4.0,
            springs: Springs { stiffness: 20_000.0, loss: 0.05, place: 0.05 },
            ..Body::NONE
        },
        Body { kind: Kind::String, stuff: Stuff::of(STEEL), size: 90.0, thickness: 0.8, ..Body::NONE },
        Body { kind: Kind::String, stuff: Stuff::of(STEEL), size: 60.0, thickness: 0.6, ..Body::NONE },
    ],
    joints: [
        Joint { hold: Hold::Spring, from: Spot::on(1, 0.04, 0.5), to: Spot::on(0, 0.35, 0.4), stiffness: 30_000.0, loss: 0.02 },
        Joint { hold: Hold::Spring, from: Spot::on(2, 0.05, 0.5), to: Spot::on(0, 0.6, 0.45), stiffness: 30_000.0, loss: 0.02 },
        Joint::NONE,
    ],
    exciters: [
        Exciter { way: Way::Pluck, at: Spot::on(1, 0.18, 0.5), tip: WOODEN, weight: 0.5, force: 0.8, rebound: 0.0 },
        Exciter { way: Way::Pluck, at: Spot::on(2, 0.22, 0.5), tip: WOODEN, weight: 0.5, force: 0.8, rebound: 0.0 },
    ],
    transducer: Transducer { at: Spot::on(0, 0.5, 0.5), level: 0.0, low_cut: 60.0, high_cut: 9000.0 },
    pickups: [Pickup { at: Spot::on(0, 0.3, 0.7), ..Pickup::NONE }, Pickup { at: Spot::on(0, 0.75, 0.65), ..Pickup::NONE }],
    notes: Notes::Split,
    detail: 512,
    ..E
};

/// A wooden bar on two springs, tuned by the notes, felt and wood to strike it.
const BARS: Contraption = Contraption {
    bodies: [
        Body {
            kind: Kind::Bar,
            stuff: Stuff { stiffness: 14.0, density: 800.0, loss: 0.006 },
            size: 32.0,
            shape: 6.0,
            thickness: 18.0,
            springs: Springs { stiffness: 3000.0, loss: 0.1, place: 0.224 },
            ..Body::NONE
        },
        Body::NONE,
        Body::NONE,
    ],
    exciters: [
        Exciter { way: Way::Strike, at: Spot::on(0, 0.5, 0.5), tip: RUBBER, weight: 0.3, force: 0.8, rebound: 0.0 },
        Exciter { way: Way::Strike, at: Spot::on(0, 0.12, 0.5), tip: WOODEN, weight: 0.2, force: 0.15, rebound: 0.0 },
    ],
    pickups: [Pickup { at: Spot::on(0, 0.42, 0.5), ..Pickup::NONE }, Pickup { at: Spot::on(0, 0.58, 0.5), ..Pickup::NONE }],
    tuned: Some(0),
    release: 0.0,
    ..E
};

/// A small thick glass plate hung from a large thin steel one by a spring: what shakes the first
/// is heard in the second.
const SHEETS: Contraption = Contraption {
    bodies: [
        Body {
            kind: Kind::Plate,
            stuff: Stuff::of(3),
            size: 24.0,
            shape: 1.2,
            thickness: 3.0,
            springs: Springs { stiffness: 1500.0, loss: 0.03, place: 0.2 },
            ..Body::NONE
        },
        Body {
            kind: Kind::Plate,
            stuff: Stuff::of(STEEL),
            size: 120.0,
            shape: 1.5,
            thickness: 0.6,
            springs: Springs { stiffness: 400.0, loss: 0.05, place: 0.2 },
            ..Body::NONE
        },
        Body::NONE,
    ],
    joints: [
        Joint { hold: Hold::Spring, from: Spot::on(0, 0.85, 0.8), to: Spot::on(1, 0.3, 0.35), stiffness: 300_000.0, loss: 0.01 },
        Joint::NONE,
        Joint::NONE,
    ],
    dampers: [Damper { at: Spot::on(1, 0.95, 0.9), amount: 0.12, width: 0.4 }, Damper::NONE],
    exciters: [
        Exciter { way: Way::Strike, at: Spot::on(0, 0.3, 0.3), tip: WOODEN, weight: 0.4, force: 0.8, rebound: 0.0 },
        Exciter { way: Way::Strike, at: Spot::on(1, 0.6, 0.6), tip: FELT, weight: 0.8, force: 0.6, rebound: 0.0 },
    ],
    transducer: Transducer { at: Spot::on(0, 0.4, 0.6), level: 6.0, low_cut: 60.0, high_cut: 12_000.0 },
    pickups: [
        Pickup { at: Spot::on(1, 0.15, 0.3), sense: Sense::Velocity, level: 6.0 },
        Pickup { at: Spot::on(1, 0.8, 0.4), sense: Sense::Velocity, level: 6.0 },
    ],
    notes: Notes::Split,
    ..E
};

/// A cymbal: notes below middle c strike its bow, those from there up its bell.
const CYMBAL: Contraption = Contraption {
    bodies: [
        Body {
            kind: Kind::Cymbal,
            stuff: Stuff::of(STEEL),
            size: 51.0,
            thickness: 1.2,
            springs: Springs { stiffness: 400.0, loss: 0.02, place: 0.2 },
            ..Body::NONE
        },
        Body::NONE,
        Body::NONE,
    ],
    exciters: [
        Exciter { way: Way::Strike, at: Spot::on(0, 0.24, 0.3), tip: WOODEN, weight: 0.1, force: 0.7, rebound: 0.0 },
        Exciter { way: Way::Strike, at: Spot::on(0, 0.56, 0.47), tip: WOODEN, weight: 0.1, force: 0.7, rebound: 0.0 },
    ],
    transducer: PLATE.transducer,
    pickups: [
        Pickup { at: Spot::on(0, 0.2, 0.7), sense: Sense::Air, level: 0.0 },
        Pickup { at: Spot::on(0, 0.82, 0.62), sense: Sense::Air, level: 0.0 },
    ],
    notes: Notes::Split,
    ..E
};

pub static PRESETS: [Preset; 6] = [
    Preset { name: "tg-pop", about: "a plastic stick on a steel plate: notes pull it", contraption: POP },
    Preset { name: "tg-plate", about: "a large steel sheet: a reverb you can knock on", contraption: PLATE },
    Preset { name: "strings on a board", about: "two plucked strings whose bridges stand on wood", contraption: STRINGS },
    Preset { name: "wooden bars", about: "a bar on springs, tuned by the notes", contraption: BARS },
    Preset { name: "two sheets", about: "glass hung from steel by a spring", contraption: SHEETS },
    Preset { name: "cymbal", about: "steel, round and arched: low notes strike its bow, high ones its bell", contraption: CYMBAL },
];
