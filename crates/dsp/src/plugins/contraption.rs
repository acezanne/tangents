//! A toolkit for contraptions: physical models put together from parts, by config alone.
//!
//! A [`Contraption`] is a plain value that says what there is and where: up to [`BODIES`] things
//! that ring (a plate, a cymbal, a bar, a standing stick, a string, each of a size and a stuff), the
//! [`Joint`]s between them, felt [`Damper`]s, the [`Exciter`]s that strike or pull them when a
//! note comes, a [`Transducer`] that shakes one of them with the incoming sound, the
//! [`Pickup`]s that listen, and the [`Sensor`]s that say how the place they sit on moves (see `sway`). There is no code per contraption: tg-plate and tg-workshop's presets
//! are values of this type (see `presets`), and [`Machine`] runs any of them.
//!
//! **How it sounds.** Every body is a bank of damped modes whose frequencies, shapes and losses
//! come from its stuff and size (see `bodies`). Everything is linear, so one body carries any
//! number of strikes at once. Modes come in two kinds:
//! - *tied* modes (see `tied`): the lowest [`tied::EACH`] of a body that a joint holds or that
//!   the notes tune. They push and pull each other through the joints, so they are stepped
//!   together, each sample, with the trapezoid rule and a small solve for the joints' forces.
//! - *free* modes (see `bank`): all others, up to the contraption's `detail`. They only ring,
//!   so each is one rotation a sample, and there can be more than a thousand of them: what makes
//!   a large thin plate a reverb.
//!
//! **Places** ([`Spot`]) are a body and two shares 0 … 1: along and across a plate; along a bar
//! or a string; up a stick, and the way it is pulled or read there (0.5 along the plate it stands
//! on, 0 and 1 across it).
//!
//! **Notes** strike the exciters ([`Notes`] says which). With a body to tune
//! ([`Contraption::tuned`]) each note has a contraption of its own, that body stiffened to the
//! note's pitch.
//!
//! Nothing here allocates once prepared, and a contraption at rest is exactly silent.

mod bank;
pub mod bodies;
pub mod chain;
pub mod cymbal;
pub mod formed;
mod machine;
pub mod mics;
pub mod presets;
mod rebound;
mod rig;
mod room;
pub mod sway;
#[cfg(test)]
mod tests;
mod tied;

pub use super::pop::{MATERIALS, Material};
use chain::Chain;
use formed::Formed;
pub use machine::{DETAIL_MAX, Machine, VOICES};
use mics::Mics;
pub use rebound::{pressed_pulse, roll};
pub use rig::{Rig, hand};

pub const BODIES: usize = 3;
pub const JOINTS: usize = 3;
pub const DAMPERS: usize = 2;
pub const EXCITERS: usize = 2;
pub const PICKUPS: usize = 2;
pub const SENSORS: usize = 2;
/// The places a chain rests on a cymbal at.
pub const RESTS: usize = 4;

/// What a body is.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Kind {
    #[default]
    None,
    /// A thin sheet with free edges, held up by four springs.
    Plate,
    /// A bar with free ends, held up by two springs.
    Bar,
    /// A round rod standing on its foot (on the ground, or on a plate with [`Hold::Stand`]).
    Stick,
    /// A string stretched between two fixed ends.
    String,
    /// A round, arched sheet with a bell in its middle, held there (see [`cymbal`]). Its `shape` and its
    /// springs' `place` say nothing.
    Cymbal,
}

pub static KINDS: [&str; 6] = ["none", "plate", "bar", "stick", "string", "cymbal"];

impl Kind {
    pub fn of(i: usize) -> Kind {
        [Kind::None, Kind::Plate, Kind::Bar, Kind::Stick, Kind::String, Kind::Cymbal].get(i).copied().unwrap_or_default()
    }

    pub fn index(self) -> usize {
        self as usize
    }

    /// Whether it lies there to be struck from above.
    pub fn lies(self) -> bool {
        matches!(self, Kind::Plate | Kind::Bar | Kind::Cymbal)
    }

    /// Whether it is as wide as it is long, more or less: it leans both ways.
    pub fn is_wide(self) -> bool {
        matches!(self, Kind::Plate | Kind::Cymbal)
    }
}

/// What a body is made of: Young's modulus (GPa), density (kg/m³), loss factor.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Stuff {
    pub stiffness: f32,
    pub density: f32,
    pub loss: f32,
}

impl Stuff {
    /// `MATERIALS[i]`.
    pub const fn of(i: usize) -> Stuff {
        let m = MATERIALS_BY_VALUE[i];
        Stuff { stiffness: m[0], density: m[1], loss: m[2] }
    }

    /// Two molten together, `share` (0 … 1) of it `to`. (What a blend loses goes from the one's to the other's
    /// by ratios: they are far apart.)
    pub fn blend(&self, to: &Stuff, share: f32) -> Stuff {
        let share = share.clamp(0.0, 1.0);
        let go = |a: f32, b: f32| a + (b - a) * share;
        let loss = if share <= 0.0 { self.loss } else { self.loss * (to.loss / self.loss).powf(share) };
        Stuff { stiffness: go(self.stiffness, to.stiffness), density: go(self.density, to.density), loss }
    }
}

/// `MATERIALS`' values where a constant can read them (a test holds the two together).
const MATERIALS_BY_VALUE: [[f32; 3]; 13] = [
    [0.05, 1100.0, 0.15],
    [3.0, 1200.0, 0.02],
    [11.0, 600.0, 0.01],
    [70.0, 2500.0, 0.0015],
    [200.0, 7850.0, 0.0008],
    [120.0, 8960.0, 0.002],
    [69.0, 2700.0, 0.0005],
    [78.0, 19_300.0, 0.003],
    [0.02, 200.0, 0.12],
    [100.0, 8600.0, 0.0005],
    [110.0, 8800.0, 0.0007],
    [103.0, 8440.0, 0.0012],
    [125.0, 8700.0, 0.0009],
];

/// The springs under a plate or a bar: each one's stiffness (N/m), how far they are on the way
/// to stopping its bounce (0 … 1), and how far in from the corners (or ends) they stand.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Springs {
    pub stiffness: f32,
    pub loss: f32,
    pub place: f32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Body {
    pub kind: Kind,
    pub stuff: Stuff,
    /// Its length, cm.
    pub size: f32,
    /// Its length over its width (plates and bars).
    pub shape: f32,
    /// Its thickness (or diameter), mm.
    pub thickness: f32,
    pub springs: Springs,
    /// How a cymbal is formed from its middle to its rim.
    pub formed: Formed,
}

impl Body {
    pub const NONE: Body = Body {
        kind: Kind::None,
        stuff: Stuff::of(4),
        size: 30.0,
        shape: 1.0,
        thickness: 1.0,
        springs: Springs { stiffness: 2000.0, loss: 0.02, place: 0.2 },
        formed: Formed::USUAL,
    };

    /// How fast a sheet sways as a whole on its four springs, Hz.
    pub fn sways_at(&self) -> f32 {
        let mass = bodies::Form::of(self).mass;
        ((4.0 * f64::from(self.springs.stiffness.max(0.0)) / mass).sqrt() / std::f64::consts::TAU) as f32
    }
}

/// A place on a body (see the module text).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Spot {
    /// The body's number; none: nowhere (or, for a joint's far end, the ground).
    pub body: Option<usize>,
    pub x: f32,
    pub y: f32,
}

impl Spot {
    pub const NONE: Spot = Spot { body: None, x: 0.5, y: 0.5 };

    pub const fn on(body: usize, x: f32, y: f32) -> Spot {
        Spot { body: Some(body), x, y }
    }
}

/// How a joint holds two bodies together.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Hold {
    #[default]
    None,
    /// A spring with some loss between the two places (or between the first and the ground).
    Spring,
    /// The first, a stick, stands on the second at that place: its foot turns with the
    /// second's slope and its swing turns the second back.
    Stand,
}

pub static HOLDS: [&str; 3] = ["none", "spring", "stand"];

impl Hold {
    pub fn of(i: usize) -> Hold {
        [Hold::None, Hold::Spring, Hold::Stand].get(i).copied().unwrap_or_default()
    }

    pub fn index(self) -> usize {
        self as usize
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Joint {
    pub hold: Hold,
    pub from: Spot,
    pub to: Spot,
    /// A spring's stiffness, N/m, and its loss (0 … 1, as [`Springs::loss`]).
    pub stiffness: f32,
    pub loss: f32,
}

impl Joint {
    pub const NONE: Joint = Joint { hold: Hold::None, from: Spot::NONE, to: Spot::NONE, stiffness: 5000.0, loss: 0.02 };
}

/// A felt pad pressed on a body: how hard (0 … 1) and how wide (0 a point … 1 the whole of it).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Damper {
    pub at: Spot,
    pub amount: f32,
    pub width: f32,
}

impl Damper {
    pub const NONE: Damper = Damper { at: Spot::NONE, amount: 0.0, width: 0.2 };
}

/// What an exciter does.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Way {
    #[default]
    None,
    /// Hits the place with its tip.
    Strike,
    /// Pulls the place away and lets it go.
    Pluck,
}

pub static WAYS: [&str; 3] = ["none", "strike", "pluck"];

impl Way {
    pub fn of(i: usize) -> Way {
        [Way::None, Way::Strike, Way::Pluck].get(i).copied().unwrap_or_default()
    }

    pub fn index(self) -> usize {
        self as usize
    }
}

/// An exciter's tip: how long it stays on what it hits, and what it does there.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Tip {
    pub name: &'static str,
    /// The contact at full velocity and middle weight, seconds.
    pub contact: f64,
    /// How much longer a soft hit stays: `velocity^-give`.
    pub give: f64,
    /// How hard it bounces back onto a sheet that moves up to meet it (the second hit's share).
    pub chatter: f64,
    /// How much of its speed it has left as it leaves what it struck, for a [`Exciter::rebound`].
    pub lively: f64,
}

/// The tips on offer, hard to soft in no order but the one asked for. A project holds one by its number:
/// new ones go at the end.
pub static TIPS: [Tip; 6] = [
    Tip { name: "wood", contact: 0.000_7, give: 0.2, chatter: 0.12, lively: 0.72 },
    Tip { name: "metal", contact: 0.000_16, give: 0.2, chatter: 0.35, lively: 0.78 },
    Tip { name: "glass", contact: 0.000_09, give: 0.2, chatter: 0.22, lively: 0.8 },
    Tip { name: "felt", contact: 0.003_2, give: 0.45, chatter: 0.0, lively: 0.42 },
    Tip { name: "rubber", contact: 0.005_5, give: 0.12, chatter: 0.0, lively: 0.64 },
    Tip { name: "cork", contact: 0.001_6, give: 0.3, chatter: 0.04, lively: 0.52 },
];

/// The beats a held exciter strikes on ([`hand::HELD`]): their names, and how long each is in quarter notes. A
/// project holds one by its number.
pub static PULSES: [&str; 7] = ["1/4", "1/4t", "1/8", "1/8t", "1/16", "1/16t", "1/32"];
pub const PULSE_QUARTERS: [f64; 7] = [1.0, 2.0 / 3.0, 0.5, 1.0 / 3.0, 0.25, 1.0 / 6.0, 0.125];
/// Eighths.
pub const PULSE: usize = 2;

/// What a rolled exciter strikes in ([`hand::ROLL`]): its own time, or the song's.
pub static ROLLS: [&str; 2] = ["free", "in time"];

/// The tips' names, as a parameter's choices (the same order; a test holds them together).
pub static TIP_NAMES: [&str; 6] = ["wood", "metal", "glass", "felt", "rubber", "cork"];

/// The least an exciter weighs. (Under 0: what it weighs was 0 to 1 before drumsticks were asked of it, and what
/// was set then is still what it was.)
pub const LIGHTEST: f32 = -0.5;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Exciter {
    pub way: Way,
    pub at: Spot,
    /// `TIPS[tip]`.
    pub tip: usize,
    /// How heavy it is ([`LIGHTEST`] … 1): heavier stays on longer and hits harder.
    pub weight: f32,
    /// How hard a full velocity is (0 … 1).
    pub force: f32,
    /// How hard it is pushed back down as it bounces off (0 … 1; 0: taken away, it strikes once; see
    /// [`rebound`]).
    pub rebound: f32,
}

impl Exciter {
    pub const NONE: Exciter = Exciter { way: Way::None, at: Spot::NONE, tip: 0, weight: 0.5, force: 0.7, rebound: 0.0 };
}

/// What shakes a body with the incoming sound: its level (dB) and the sound's low and high cut
/// (Hz) before it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Transducer {
    pub at: Spot,
    pub level: f32,
    pub low_cut: f32,
    pub high_cut: f32,
}

impl Transducer {
    pub const NONE: Transducer = Transducer { at: Spot::NONE, level: 0.0, low_cut: 20.0, high_cut: 20_000.0 };
}

/// What a pickup reads: where the body is, how fast it moves, or its acceleration over a patch
/// (as a microphone near it hears it). Dark to bright, about as loud.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Sense {
    Position,
    #[default]
    Velocity,
    Air,
}

pub static SENSES: [&str; 3] = ["position", "velocity", "air"];

impl Sense {
    pub fn of(i: usize) -> Sense {
        [Sense::Position, Sense::Velocity, Sense::Air].get(i).copied().unwrap_or_default()
    }

    pub fn index(self) -> usize {
        self as usize
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pickup {
    pub at: Spot,
    pub sense: Sense,
    /// dB.
    pub level: f32,
}

impl Pickup {
    pub const NONE: Pickup = Pickup { at: Spot::NONE, sense: Sense::Velocity, level: 0.0 };
}

/// A sensor: a chip that says how the place it sits on moves as the contraption sways (how high
/// it is and how it leans, see `sway`), for whatever follows it. `smooth` 0 … 1 is how slowly its
/// readings follow (none … [`sway::SMOOTH_MAX`] seconds), `scale` how far they go (1: the hardest
/// strike takes about the whole range).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Sensor {
    pub at: Spot,
    pub smooth: f32,
    pub scale: f32,
}

impl Sensor {
    pub const NONE: Sensor = Sensor { at: Spot::NONE, smooth: 0.15, scale: 1.0 };

    /// No sensors, each with the place it waits at: apart, so that two switched on do not lie
    /// one on the other.
    pub const APART: [Sensor; SENSORS] =
        [Sensor { at: Spot { body: None, x: 0.82, y: 0.8 }, ..Sensor::NONE }, Sensor { at: Spot { body: None, x: 0.18, y: 0.8 }, ..Sensor::NONE }];
}

/// The devices' `source` when they are struck by hand only: no track's notes, only the hand (see
/// `rig`) and its knocks kept as notes ([`KNOCK`]). Every other value is what it always was (0 the
/// device's own track, else a track's id); this is the parameter's last, which no track has.
pub const MANUALLY: f32 = 16_777_215.0;
/// The variation (see [`crate::Plugin::note_on_variant`]) a kept knock's note names, telling it from
/// a note played: the last there is. Only a device struck by hand only asks.
pub const KNOCK: u8 = 63;

/// The devices' parameters that name the tracks whose notes are their kept knocks (0: none). Those
/// notes strike the device itself, as it is set now, each at the place it has (see [`note_at`]) and
/// besides whatever `source` says.
pub const KNOCKS: [&str; 4] = ["knocks1", "knocks2", "knocks3", "knocks4"];

/// The strikes at places a reading holds at most.
pub const SEEN: usize = 4;

/// What a contraption was seen to do as it sounded, for its picture. The counts only grow (and wrap), so
/// a reader that comes less often than blocks do misses none.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ContraptionReading {
    /// How often notes have set off each exciter, and how hard the last time (0 … 1). What the
    /// hand sets off is not counted: whoever moves the hand sees it already.
    pub exciters: [(u32, f32); EXCITERS],
    /// How often notes have struck a place (see [`Notes::Place`]), and the last [`SEEN`] of those:
    /// where and how hard, the `n`th at `n` % [`SEEN`].
    pub places: u32,
    pub struck: [(Spot, f32); SEEN],
    /// How loud the transducer is: the peak of what it plays, falling off in a tenth of a second.
    pub shake: f32,
    /// What each sensor reads (see [`sway::READ_NAMES`]): 0 … 1, a half at rest and where there is none.
    pub sensors: [[f32; sway::READS]; SENSORS],
    /// How high the links of the chain are thrown where it rests, from the middle out (metres).
    pub chain: [f32; RESTS],
}

impl Default for ContraptionReading {
    fn default() -> Self {
        ContraptionReading {
            exciters: [(0, 0.0); EXCITERS],
            places: 0,
            struck: [(Spot::NONE, 0.0); SEEN],
            shake: 0.0,
            sensors: [[0.5; sway::READS]; SENSORS],
            chain: [0.0; RESTS],
        }
    }
}

/// Whether the devices' parameter `id` says whose notes strike them: a track or a pitch, no
/// setting of the contraption.
pub fn is_link(id: &str) -> bool {
    id == "source" || id == "note" || KNOCKS.contains(&id)
}

/// Which exciters a note strikes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Notes {
    /// Every one, at once.
    #[default]
    Both,
    /// The first, then the second, in turn.
    Turns,
    /// The first below middle c (note 60), the second from there up.
    Split,
    /// The first only (the second is for the hand).
    First,
    /// Each note has a place of its own on the body the first is over, struck with its tip as the
    /// hand knocks there (see [`note_at`]): how knocks are kept as notes.
    Place,
}

pub static NOTES: [&str; 5] = ["both", "in turn", "split at c4", "first", "by place"];

/// The first note of the second exciter's where they are split ([`Notes::Split`]): middle c.
pub const SPLIT: u8 = 60;

/// The places notes have ([`Notes::Place`]): the twelve notes of an octave along the body, the
/// octaves across it.
pub const PLACES: [u8; 2] = [12, 10];
/// The note that is exciter 1 itself, where it stands; the next one is the second.
pub const EXCITER_NOTE: u8 = PLACES[0] * PLACES[1];

/// The note nearest the place `at` (0 … 1 each way).
pub fn note_at(at: [f32; 2]) -> u8 {
    let cell = |v: f32, n: u8| ((v.clamp(0.0, 1.0) * f32::from(n)) as u8).min(n - 1);
    cell(at[0], PLACES[0]) + PLACES[0] * cell(at[1], PLACES[1])
}

/// The place `note` has; none for the exciters' own notes and those over them.
pub fn place_of(note: u8) -> Option<[f32; 2]> {
    let middle = |i: u8, n: u8| (f32::from(i) + 0.5) / f32::from(n);
    (note < EXCITER_NOTE).then(|| [middle(note % PLACES[0], PLACES[0]), middle(note / PLACES[0], PLACES[1])])
}

impl Notes {
    pub fn of(i: usize) -> Notes {
        [Notes::Both, Notes::Turns, Notes::Split, Notes::First, Notes::Place].get(i).copied().unwrap_or_default()
    }

    pub fn index(self) -> usize {
        self as usize
    }
}

/// A whole contraption (see the module text).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Contraption {
    pub bodies: [Body; BODIES],
    pub joints: [Joint; JOINTS],
    pub dampers: [Damper; DAMPERS],
    pub exciters: [Exciter; EXCITERS],
    pub transducer: Transducer,
    pub pickups: [Pickup; PICKUPS],
    pub sensors: [Sensor; SENSORS],
    /// Two microphones in the air about the first body, and the room they are in.
    pub mics: Mics,
    /// A chain on the first body, if that is a cymbal.
    pub chain: Chain,
    /// The first pickup left and the second right (1) … both in the middle (0).
    pub width: f32,
    pub notes: Notes,
    /// The body the notes tune (its number), if any.
    pub tuned: Option<usize>,
    /// How soon a note let go is stopped, where the notes tune a body (0: it rings on).
    pub release: f32,
    /// The loss a second every mode has whatever it is made of: what the air takes, and a
    /// damper over the whole of it.
    pub air: f32,
    /// The most modes it may have.
    pub detail: usize,
}

impl Contraption {
    /// Nothing at all: what a contraption is written over.
    pub const EMPTY: Contraption = Contraption {
        bodies: [Body::NONE; BODIES],
        joints: [Joint::NONE; JOINTS],
        dampers: [Damper::NONE; DAMPERS],
        exciters: [Exciter::NONE; EXCITERS],
        transducer: Transducer::NONE,
        pickups: [Pickup::NONE; PICKUPS],
        sensors: Sensor::APART,
        mics: Mics::USUAL,
        chain: Chain::NONE,
        width: 1.0,
        notes: Notes::Both,
        tuned: None,
        release: 0.25,
        air: 0.35,
        detail: 1024,
    };

    /// Body `i`, when there is one.
    pub fn body(&self, i: usize) -> Option<&Body> {
        self.bodies.get(i).filter(|b| b.kind != Kind::None)
    }

    /// Whether `at` is on a body that is there.
    pub fn there(&self, at: &Spot) -> bool {
        at.body.is_some_and(|b| self.body(b).is_some())
    }

    /// Joint `j` as it holds: none where an end is missing, a stick does not stand (a stand's
    /// first end) or cannot be stood on (its second).
    pub fn holds(&self, j: usize) -> Hold {
        let Some(joint) = self.joints.get(j) else { return Hold::None };
        let kind = |at: &Spot| at.body.and_then(|b| self.body(b)).map(|b| b.kind);
        match joint.hold {
            Hold::Spring if kind(&joint.from).is_some() && (joint.to.body.is_none() || kind(&joint.to).is_some()) => Hold::Spring,
            Hold::Stand if kind(&joint.from) == Some(Kind::Stick) && matches!(kind(&joint.to), Some(Kind::Plate | Kind::Bar)) => Hold::Stand,
            _ => Hold::None,
        }
    }

    /// Whether body `b`'s low modes are stepped with others' (a joint holds it, or the notes
    /// tune it).
    pub fn is_tied(&self, b: usize) -> bool {
        self.body(b).is_some()
            && (self.tuned == Some(b)
                || (0..JOINTS).any(|j| self.holds(j) != Hold::None && (self.joints[j].from.body == Some(b) || self.joints[j].to.body == Some(b))))
    }
}
