//! tg-pop (an experiment): a plastic stick standing on a sheet of metal that is held up by
//! springs, as a physical model to pluck and knock.
//!
//! **The model** (see `model` for the bodies and `voice` for how they are tied and stepped):
//! three bodies, each a bank of damped modes whose frequencies come from its material and size.
//! The stick is a round beam clamped at its foot (six bending modes each way it can bend); the
//! plate a thin free plate (up to 36 modes: a bounce and two tilts on the springs, the rest
//! bending and twisting); the springs hold the plate where they are placed and take a little of
//! every mode they move. The stick's foot turns with the plate's slope where it stands, and the
//! stick's swing turns the plate: which plate modes a stick hears and drives depends on where
//! it is mounted and which way it swings.
//!
//! **Played** two ways:
//! - *pluck*: the stick is pulled sideways by a hand at some height, held, and let go (the
//!   static bent shape, released from rest). A full pull stores the same energy whatever the
//!   stick is made of, so loudness follows the pull and not the stiffness.
//! - *knock*: a short push on the plate at a point (a raised cosine; `hardness` shortens it, a
//!   harder knock is shorter still). Where it lands decides which modes ring.
//!
//! **Notes** pluck: each takes one of [`VOICES`] contraptions (its own stick and plate). The
//! note's pitch sets the stick's stiffness so that the fundamental of the stick *as it stands
//! on its plate* is the note's (the plate's give is worked out and undone, see
//! [`Pop::kappa_for`]); velocity is how far it is pulled. The pull is along the plate unless a
//! bend is stored (`bend_x`, `bend_z`: the direction and amount at full velocity). A note let
//! go puts a hand on the stick (`release`). The pitch wheel (two semitones) and the canvas'
//! slides restiffen sounding sticks.
//!
//! **By hand** (the 3D view, or any controller): control changes on the instrument's channel.
//! [`AIM_X_CC`] and [`AIM_Y_CC`] say where (64 the middle): the pull's direction and amount for
//! a pluck, the place on the plate for a knock. [`HEIGHT_CC`] is the hand's height on the stick
//! for a pluck, the strength for a knock. [`PLUCK_CC`] and [`KNOCK_CC`] do it when their value
//! changes to anything but 0 (so a host sending its controllers again does nothing), and
//! [`HOLD_CC`] above 0 is a hand taking hold of the stick (it stops ringing). The hand's stick
//! is as stiff as `stick_stiffness` says; it has one contraption of its own.
//!
//! **Pickup**: on the plate (a point, the right channel's mirrored across the long side) or on
//! the stick (a height; left and right lean 30° either way), reading position, velocity, or
//! "air": acceleration, on the plate gathered over a patch about the point as a microphone
//! near it would. Positions and accelerations are scaled by the stick's fundamental so the three
//! are about as loud.
//!
//! Silent and exactly still at rest: a voice whose energy has gone is switched off.

pub mod model;
#[cfg(test)]
mod tests;
mod voice;

use crate::params::{Params, choice, lin, log, param_plumbing};
use crate::util::{Smoother, frames_in, sane_channels, sane_sr};
use crate::{Category, ParamInfo, Plugin, PluginInfo, Unit};
use model::{PLATE_MODES, PlateSpec, SIDE, STICK_MODES};
use std::f64::consts::TAU;
use voice::{Ctx, Plate, Sense, Stick, Voice};

pub use model::{MATERIALS, Material};
// The contraption toolkit's too (see `super::contraption`).
pub(super) use voice::{ENERGY, ceiling, pulse_share};

pub const POP_ID: &str = "tg-pop";
/// Contraptions sounding at once.
pub const VOICES: usize = 6;
/// Events taken in a block at most.
const EVENTS: usize = 64;

/// The hand's controllers (see the module text).
pub const AIM_X_CC: u8 = 20;
pub const AIM_Y_CC: u8 = 21;
pub const HEIGHT_CC: u8 = 22;
pub const PLUCK_CC: u8 = 23;
pub const KNOCK_CC: u8 = 24;
pub const HOLD_CC: u8 = 25;

/// The pitch wheel's range, semitones.
const BEND_RANGE: f32 = 2.0;
/// The loss a second every mode has whatever it is made of (the air's).
const AIR: f64 = 0.35;
/// The loss a hand on the stick adds, a second; a note let go at `release` 1.
const HAND: f64 = 260.0;
const LET_GO: f64 = 420.0;
/// A knock's length at hardness 0 and 1, seconds.
const KNOCK_SOFT: f64 = 0.006;
const KNOCK_HARD: f64 = 0.000_25;
/// The output's scale at level 0 dB.
const GAIN: f32 = 0.5;
/// The pickup's scale on the stick and on the plate (so that either is about as loud), and a
/// full knock against a full pull.
const STICK_HEARD: f64 = 1.5;
const PLATE_HEARD: f64 = 1.25;
const KNOCK: f64 = 0.4;
/// Under this (Hz) the output is cut: the plate's bounce on its springs is seen, not heard.
const RUMBLE: f64 = 25.0;

pub static PICKUP_ON: [&str; 2] = ["plate", "stick"];
pub static PICKUP_TYPE: [&str; 3] = ["position", "velocity", "air"];

static POP_PARAMS: [ParamInfo; 26] = [
    lin("level", "Level", -36.0, 12.0, 0.0, Unit::Db),
    log("stick_stiffness", "Stick Stiffness", 0.01, 300.0, 3.0, Unit::None),
    log("stick_density", "Stick Density", 100.0, 12_000.0, 1200.0, Unit::None),
    log("stick_damping", "Stick Damping", 0.0005, 0.3, 0.02, Unit::None),
    log("stick_length", "Stick Length", 3.0, 40.0, 10.0, Unit::None),
    log("stick_thickness", "Stick Thickness", 1.0, 20.0, 6.0, Unit::None),
    log("plate_stiffness", "Plate Stiffness", 0.01, 300.0, 200.0, Unit::None),
    log("plate_density", "Plate Density", 100.0, 12_000.0, 7850.0, Unit::None),
    log("plate_damping", "Plate Damping", 0.0005, 0.3, 0.0008, Unit::None),
    log("plate_size", "Plate Size", 8.0, 120.0, 20.0, Unit::None),
    lin("plate_shape", "Plate Shape", 1.0, 3.0, 1.3, Unit::None),
    log("plate_thickness", "Plate Thickness", 0.2, 10.0, 2.0, Unit::None),
    log("spring_stiffness", "Spring Stiffness", 20.0, 200_000.0, 2000.0, Unit::None),
    log("spring_damping", "Spring Damping", 0.001, 1.0, 0.01, Unit::None),
    lin("spring_place", "Spring Place", 0.0, 0.45, 0.2, Unit::None),
    lin("mount_x", "Mount X", 0.0, 1.0, 0.38, Unit::None),
    lin("mount_y", "Mount Y", 0.0, 1.0, 0.44, Unit::None),
    choice("pickup_on", "Pickup On", &PICKUP_ON, 0),
    choice("pickup_type", "Pickup Type", &PICKUP_TYPE, 1),
    lin("pickup_x", "Pickup X", 0.0, 1.0, 0.3, Unit::None),
    lin("pickup_y", "Pickup Y", 0.0, 1.0, 0.3, Unit::None),
    lin("grab", "Grab Height", 0.2, 1.0, 1.0, Unit::None),
    lin("hardness", "Knock Hardness", 0.0, 1.0, 0.6, Unit::None),
    lin("release", "Release", 0.0, 1.0, 0.25, Unit::None),
    lin("bend_x", "Bend X", -1.0, 1.0, 0.0, Unit::None),
    lin("bend_z", "Bend Z", -1.0, 1.0, 0.0, Unit::None),
];
const LEVEL: usize = 0;
const STICK: usize = 1;
const PLATE: usize = 6;
const SPRING: usize = 12;
const MOUNT: usize = 15;
const PICKUP_ON_I: usize = 17;
const PICKUP_TYPE_I: usize = 18;
const PICKUP: usize = 19;
const GRAB: usize = 21;
const HARDNESS: usize = 22;
const RELEASE: usize = 23;
const BEND: usize = 24;

pub static POP_INFO: PluginInfo = PluginInfo {
    id: POP_ID,
    name: "tg-pop",
    short_name: "tg-pop",
    category: Category::Instrument,
    params: &POP_PARAMS,
    is_instrument: true,
    audiosuite: false,
};

/// A stick's fundamental (Hz) clamped at its foot, from its sliders: stiffness (GPa), density
/// (kg/m³), length (cm), thickness (mm).
pub fn stick_hz(stiffness: f32, density: f32, length: f32, thickness: f32) -> f32 {
    let w = model::stick_omega(
        f64::from(stiffness.max(1e-4)) * 1e9,
        f64::from(density.max(1.0)),
        f64::from(length.max(0.1)) * 0.01,
        f64::from(thickness.max(0.01)) * 0.001,
    );
    (w / TAU) as f32
}

/// The plate from its sliders: stiffness (GPa), density (kg/m³), size (cm, the long side),
/// shape (long side over short), thickness (mm).
fn plate_spec(stiffness: f32, density: f32, size: f32, shape: f32, thickness: f32) -> PlateSpec {
    let a = f64::from(size.max(0.1)) * 0.01;
    PlateSpec {
        a,
        b: a / f64::from(shape.max(0.1)),
        h: f64::from(thickness.max(0.001)) * 0.001,
        e: f64::from(stiffness.max(1e-4)) * 1e9,
        rho: f64::from(density.max(1.0)),
    }
}

/// A free plate's lowest bending or twisting mode (Hz), from its sliders (as [`plate_spec`]).
pub fn plate_hz(stiffness: f32, density: f32, size: f32, shape: f32, thickness: f32) -> f32 {
    let p = plate_spec(stiffness, density, size, shape, thickness);
    let low = [(1, 1), (2, 0), (0, 2)].into_iter().map(|(i, j)| p.omega(i, j)).fold(f64::MAX, f64::min);
    (low / TAU) as f32
}

/// How fast the plate bounces on its four springs (Hz): the springs' stiffness (N/m each) and
/// the plate's sliders.
pub fn bounce_hz(spring: f32, stiffness: f32, density: f32, size: f32, shape: f32, thickness: f32) -> f32 {
    let p = plate_spec(stiffness, density, size, shape, thickness);
    ((4.0 * f64::from(spring.max(0.0)) / p.mass().max(1e-9)).sqrt() / TAU) as f32
}

/// A value −1 … 1 as an aim controller's (64 the middle).
pub fn aim_value(v: f32) -> u8 {
    (64.0 + v.clamp(-1.0, 1.0) * 63.0).round() as u8
}

pub(super) fn aim_of(v: u8) -> f32 {
    ((f32::from(v.min(127)) - 64.0) / 63.0).clamp(-1.0, 1.0)
}

#[derive(Clone, Copy)]
enum Ev {
    On(u8, u8),
    Off(u8),
    Cc(u8, u8),
    Wheel(f32),
    Slide(f32),
    AllOff,
}

pub struct Pop {
    p: Params,
    sr: f32,
    ch: usize,
    dt: f64,
    dirty: bool,
    plate: Box<Plate>,
    stick: Stick,
    /// The stick's fundamental as its sliders say (rad/s).
    free: f64,
    voices: Box<[Voice; VOICES]>,
    events: [(usize, Ev); EVENTS],
    n_events: usize,
    count: u64,
    /// The hand: where it aims, how high it holds, the last pluck's and knock's numbers.
    aim: [f32; 2],
    height: f32,
    last: [u8; 2],
    /// The wheel and the slide, semitones.
    wheel: f32,
    slide: f32,
    level: Smoother,
    /// The rumble cut: its coefficient and each channel's state.
    cut: f64,
    low: [f64; 2],
}

impl Default for Pop {
    fn default() -> Self {
        Self::new()
    }
}

/// Transparent to 0.8, then bent to 1.
#[inline]
pub(super) fn soft(x: f32) -> f32 {
    let a = x.abs();
    if a <= 0.8 { x } else { (0.8 + 0.2 * ((a - 0.8) * 5.0).tanh()).copysign(x) }
}

impl Pop {
    pub fn new() -> Pop {
        let mut p = Pop {
            p: Params::new(&POP_PARAMS),
            sr: 48_000.0,
            ch: 2,
            dt: 1.0 / 48_000.0,
            dirty: true,
            plate: Box::default(),
            stick: Stick::default(),
            free: TAU * 100.0,
            voices: Box::new(std::array::from_fn(|_| Voice::default())),
            events: [(0, Ev::AllOff); EVENTS],
            n_events: 0,
            count: 0,
            aim: [0.0; 2],
            height: 1.0,
            last: [0; 2],
            wheel: 0.0,
            slide: 0.0,
            level: Smoother::new(GAIN),
            cut: 0.0,
            low: [0.0; 2],
        };
        p.prepare(48_000.0, 512, 2);
        p
    }

    fn update(&mut self) {
        self.dirty = true;
        self.level.set(GAIN * 10f32.powf(self.p.v(LEVEL) / 20.0));
    }

    fn v(&self, i: usize) -> f64 {
        f64::from(self.p.v(i))
    }

    /// The bodies from the sliders, and every sounding voice against them.
    fn rebuild(&mut self) {
        self.dirty = false;
        self.build_stick();
        self.build_plate();
        for i in 0..VOICES {
            if self.voices[i].active {
                self.tune(i);
            }
        }
    }

    fn sense(&self) -> Sense {
        match self.p.choice(PICKUP_TYPE_I) {
            0 => Sense::Position,
            1 => Sense::Velocity,
            _ => Sense::Air,
        }
    }

    fn build_stick(&mut self) {
        let (e, rho, loss) = (self.v(STICK) * 1e9, self.v(STICK + 1), self.v(STICK + 2));
        let (length, diameter) = (self.v(STICK + 3) * 0.01, self.v(STICK + 4) * 0.001);
        let mass = model::stick_mass(rho, length, diameter);
        let s = &mut self.stick;
        for (n, g) in s.g.iter_mut().enumerate().take(STICK_MODES) {
            *g = mass.sqrt() * length * model::stick_turn(n);
        }
        s.j = mass * length * length / 3.0;
        s.loss = loss;
        s.air = AIR;
        let height = f64::from(self.p.v(PICKUP)).clamp(0.05, 1.0);
        for (n, out) in s.out.iter_mut().enumerate().take(STICK_MODES) {
            *out = STICK_HEARD * model::stick_shape(n, height);
        }
        let (c, sn) = (30f64.to_radians().cos(), 30f64.to_radians().sin());
        s.lean = [[c, sn], [c, -sn]];
        self.free = model::stick_omega(e, rho, length, diameter).clamp(TAU * 4.0, 0.5 * ceiling(self.dt));
    }

    /// The shapes along one side at the pickup: a point's, or for air a patch about it.
    fn heard_along(i: usize, at: f64, air: bool) -> f64 {
        if !air {
            return model::side_shape(i, at).0;
        }
        [(-0.18, 0.25), (0.0, 0.5), (0.18, 0.25)].into_iter().map(|(d, w)| w * model::side_shape(i, (at + d).clamp(0.0, 1.0)).0).sum()
    }

    fn build_plate(&mut self) {
        let spec = plate_spec(self.p.v(PLATE), self.p.v(PLATE + 1), self.p.v(PLATE + 3), self.p.v(PLATE + 4), self.p.v(PLATE + 5));
        let loss = self.v(PLATE + 2);
        let (spring, ratio, place) = (self.v(SPRING), self.v(SPRING + 1), self.v(SPRING + 2));
        let (mount, pick) = ([self.v(MOUNT), self.v(MOUNT + 1)], [self.v(PICKUP), self.v(PICKUP + 1)]);
        let air = self.sense() == Sense::Air;
        let mass = spec.mass().max(1e-9);
        // The springs' dampers: `ratio` of what would stop the bounce swinging at all.
        let dashpot = ratio * (spring * mass).sqrt();
        let (dt, top) = (self.dt, ceiling(self.dt));
        let mut along = [[0.0; SIDE]; 2];
        let mut slope = [[0.0; SIDE]; 2];
        let mut reach = [0.0; SIDE];
        let mut heard = [[0.0; SIDE]; 3];
        for i in 0..SIDE {
            for (s, m) in mount.iter().enumerate() {
                (along[s][i], slope[s][i]) = model::side_shape(i, *m);
            }
            let (near, far) = (model::side_shape(i, place).0, model::side_shape(i, 1.0 - place).0);
            reach[i] = near * near + far * far;
            heard[0][i] = Self::heard_along(i, pick[0], air);
            heard[1][i] = Self::heard_along(i, 1.0 - pick[0], air);
            heard[2][i] = Self::heard_along(i, pick[1], air);
        }
        let p = &mut *self.plate;
        p.n = 0;
        p.w = [[0.0; 2]; 2];
        p.w0 = [[0.0; 2]; 2];
        for i in 0..SIDE {
            for j in 0..SIDE {
                let held = reach[i] * reach[j] / mass;
                let free = spec.omega(i, j);
                let omega = (free * free + spring * held).sqrt();
                if omega.is_nan() || omega >= top || p.n >= PLATE_MODES {
                    continue;
                }
                let m = p.n;
                p.n += 1;
                let w = model::prewarp(omega, dt);
                p.k[m] = w * w;
                p.c[m] = loss * w + 2.0 * AIR + dashpot * held;
                p.dinv[m] = 1.0 / (1.0 + 0.5 * dt * p.c[m] + 0.25 * dt * dt * p.k[m]);
                p.h[0][m] = slope[0][i] * along[1][j] / (spec.a * mass.sqrt());
                p.h[1][m] = along[0][i] * slope[1][j] / (spec.b * mass.sqrt());
                p.ij[m] = (i as u8, j as u8);
                p.out[0][m] = PLATE_HEARD * heard[0][i] * heard[2][j];
                p.out[1][m] = PLATE_HEARD * heard[1][i] * heard[2][j];
                for a in 0..2 {
                    for b in 0..2 {
                        p.w0[a][b] += p.h[a][m] * p.h[b][m];
                        p.w[a][b] += p.h[a][m] * p.h[b][m] * p.dinv[m];
                    }
                }
            }
        }
    }

    /// The stiffness (as the clamped stick's fundamental, rad/s) at which the stick *on its
    /// plate*, pulled the way `pull`, rings at `target` (rad/s).
    ///
    /// Without losses the tied bodies ring at `ω` where the plate's slopes at the foot,
    /// `θ = ω² P(ω) (ω² Q(ω) + J) θ`, have an answer: `P` the plate's give there (a 2×2 matrix,
    /// `Σ h_m h_mᵀ / (k_m − ω²)` over its modes) and `Q = Σ g_n² / (k_n − ω²)` over the stick's
    /// (the stick is round: the same both ways). So `1 / (ω² (ω² Q + J))` has to be one of `P`'s
    /// two eigenvalues: one for each of the two ways the stick then swings. The way nearest the
    /// pull is the one tuned (the other, off the pull, lands a little beside it: the beating of
    /// a stick mounted off the plate's middle). `P` at the target is known, so `Q` there is
    /// too, and `Q` falls steadily as the stick stiffens: a bisection finds the stiffness. All
    /// in the step's warped frequencies, where the step is exact.
    fn kappa_for(&self, target: f64, pull: [f64; 2]) -> f64 {
        let (dt, top) = (self.dt, ceiling(self.dt));
        let target = target.clamp(TAU, 0.95 * top);
        let wc = model::prewarp(target, dt);
        let w2 = wc * wc;
        let p = &*self.plate;
        let mut give = [[0.0; 2]; 2];
        for m in 0..p.n {
            let den = p.k[m] - w2;
            let den = if den.abs() < 1e-9 * w2 { (1e-9 * w2).copysign(den) } else { den };
            for (a, row) in give.iter_mut().enumerate() {
                for (b, give) in row.iter_mut().enumerate() {
                    *give += p.h[a][m] * p.h[b][m] / den;
                }
            }
        }
        let x = w2 * Self::give_along(give, pull);
        if x.abs() < 1e-12 {
            return target;
        }
        let wanted = (1.0 / x - self.stick.j) / w2;
        let g = &self.stick.g;
        let q = |kappa: f64| -> f64 {
            let mut sum = 0.0;
            for (n, g) in g.iter().enumerate() {
                let w = kappa * model::stick_ratio(n);
                if w < top {
                    let k = model::prewarp(w, dt);
                    sum += g * g / (k * k - w2);
                }
            }
            sum - wanted
        };
        // Above the target the first mode's share runs from +∞ down; below it, from −∞ up to
        // the next pole: the stiffness is on the side the plate's give asks for.
        let (mut lo, mut hi) =
            if wanted > 0.0 { (target * (1.0 + 1e-9), (4.0 * target).min(0.999 * top)) } else { (0.5 * target, target * (1.0 - 1e-9)) };
        if hi <= lo {
            return target;
        }
        if wanted > 0.0 && q(hi) > 0.0 {
            return hi;
        }
        if wanted <= 0.0 && q(lo) < 0.0 {
            return lo;
        }
        for _ in 0..60 {
            let mid = 0.5 * (lo + hi);
            if q(mid) > 0.0 { lo = mid } else { hi = mid }
        }
        0.5 * (lo + hi)
    }

    /// The eigenvalue of the symmetric `give` whose direction is nearest `pull`.
    fn give_along(give: [[f64; 2]; 2], pull: [f64; 2]) -> f64 {
        let (a, b, d) = (give[0][0], 0.5 * (give[0][1] + give[1][0]), give[1][1]);
        let (mean, half) = (0.5 * (a + d), (0.25 * (a - d) * (a - d) + b * b).sqrt());
        if half <= 1e-300 {
            return mean;
        }
        // The direction of the larger eigenvalue, and how much of the pull lies along it.
        let v = if (a - d).abs() > 0.0 || b != 0.0 {
            if a >= d { [a - d + 2.0 * half, 2.0 * b] } else { [2.0 * b, d - a + 2.0 * half] }
        } else {
            [1.0, 0.0]
        };
        let len = (v[0] * v[0] + v[1] * v[1]).sqrt().max(1e-300);
        let along = (v[0] * pull[0] + v[1] * pull[1]) / len;
        let all = pull[0] * pull[0] + pull[1] * pull[1];
        if along * along >= 0.5 * all { mean + half } else { mean - half }
    }

    /// Voice `i`'s stick stiffened for what it plays, against the bodies as they are.
    fn tune(&mut self, i: usize) {
        let kappa = match self.voices[i].hz {
            Some(hz) => self.kappa_for(TAU * hz * 2f64.powf(f64::from(self.wheel + self.slide) / 12.0), self.voices[i].pulled),
            None => self.free,
        };
        let ctx = Ctx { dt: self.dt, plate: &self.plate, stick: &self.stick, on_stick: self.p.choice(PICKUP_ON_I) == 1, sense: self.sense() };
        let v = &mut self.voices[i];
        v.kappa = kappa;
        v.retune(&ctx);
    }

    /// The voice a strike takes: the one `same` picks if any, else one at rest, else the one
    /// struck longest ago.
    fn take(&mut self, same: impl Fn(&Voice) -> bool) -> usize {
        let v = &self.voices;
        let i = (0..VOICES)
            .find(|i| v[*i].active && same(&v[*i]))
            .or_else(|| (0..VOICES).find(|i| !v[*i].active))
            .unwrap_or_else(|| (0..VOICES).min_by_key(|i| v[*i].age).unwrap_or(0));
        self.count += 1;
        self.voices[i].age = self.count;
        i
    }

    fn pluck(&mut self, i: usize, pull: [f64; 2], height: f64) {
        let len = (pull[0] * pull[0] + pull[1] * pull[1]).sqrt();
        let pull = if len > 1.0 { [pull[0] / len, pull[1] / len] } else { pull };
        self.voices[i].damp = 0.0;
        self.voices[i].pulled = pull;
        self.tune(i);
        let ctx = Ctx { dt: self.dt, plate: &self.plate, stick: &self.stick, on_stick: false, sense: Sense::Velocity };
        self.voices[i].pluck(pull, height.clamp(0.05, 1.0), &ctx);
    }

    fn note_pluck(&mut self, note: u8, velocity: u8) {
        let i = self.take(|v| v.note == Some(note));
        let amount = (f64::from(velocity.min(127)) / 127.0).powf(0.8);
        let bend = [self.v(BEND), self.v(BEND + 1)];
        let pull = if bend == [0.0, 0.0] { [amount, 0.0] } else { [bend[0] * amount, bend[1] * amount] };
        let v = &mut self.voices[i];
        v.note = Some(note);
        v.held = true;
        v.hz = Some(440.0 * 2f64.powf((f64::from(note) - 69.0) / 12.0));
        let height = self.v(GRAB);
        self.pluck(i, pull, height);
    }

    fn note_release(&mut self, note: u8) {
        let let_go = LET_GO * self.v(RELEASE) * self.v(RELEASE);
        for i in 0..VOICES {
            let v = &mut self.voices[i];
            if v.active && v.held && v.note == Some(note) {
                v.held = false;
                if let_go > 0.0 {
                    v.damp = let_go;
                    self.tune(i);
                }
            }
        }
    }

    /// The hand's voice, made if there is none: its stick as the sliders say.
    fn hand(&mut self) -> usize {
        let i = self.take(|v| v.note.is_none());
        let v = &mut self.voices[i];
        let fresh = !v.active || v.note.is_some();
        v.note = None;
        v.held = false;
        v.hz = None;
        if fresh {
            v.damp = 0.0;
            v.active = true;
            self.tune(i);
        }
        i
    }

    fn control(&mut self, cc: u8, value: u8) {
        match cc {
            AIM_X_CC => self.aim[0] = aim_of(value),
            AIM_Y_CC => self.aim[1] = aim_of(value),
            HEIGHT_CC => self.height = f32::from(value.min(127)) / 127.0,
            PLUCK_CC => {
                if value != 0 && value != self.last[0] {
                    let i = self.hand();
                    let (pull, height) = ([f64::from(self.aim[0]), f64::from(self.aim[1])], f64::from(self.height));
                    self.pluck(i, pull, height);
                }
                self.last[0] = value;
            }
            KNOCK_CC => {
                if value != 0 && value != self.last[1] {
                    self.knock();
                }
                self.last[1] = value;
            }
            HOLD_CC => {
                let found = (0..VOICES).find(|i| self.voices[*i].active && self.voices[*i].note.is_none());
                if let (Some(i), true) = (found, value > 0) {
                    self.voices[i].damp = HAND;
                    self.tune(i);
                }
            }
            120 => self.voices.iter_mut().for_each(|v| {
                v.clear();
                v.active = false;
                v.held = false;
            }),
            121 => {
                self.wheel = 0.0;
                self.slide = 0.0;
                self.retune_notes();
            }
            123 => self.release_all(),
            _ => {}
        }
    }

    /// A knock by the hand: on its own contraption, where it aims, as hard as [`HEIGHT_CC`] says.
    fn knock(&mut self) {
        let i = self.hand();
        let strength = f64::from(self.height).clamp(0.0, 1.0);
        let hardness = self.v(HARDNESS);
        let seconds = KNOCK_SOFT * (KNOCK_HARD / KNOCK_SOFT).powf(hardness) * (1.3 - 0.6 * strength);
        let samples = (seconds / self.dt).round().clamp(2.0, 4096.0) as u32;
        let at = [0.5 + 0.5 * f64::from(self.aim[0]), 0.5 + 0.5 * f64::from(self.aim[1])];
        let ctx = Ctx { dt: self.dt, plate: &self.plate, stick: &self.stick, on_stick: false, sense: Sense::Velocity };
        self.voices[i].knock(at, KNOCK * strength, samples, &ctx);
    }

    fn retune_notes(&mut self) {
        for i in 0..VOICES {
            if self.voices[i].active && self.voices[i].hz.is_some() {
                self.tune(i);
            }
        }
    }

    fn release_all(&mut self) {
        for n in 0..VOICES {
            if let Some(note) = self.voices[n].note.filter(|_| self.voices[n].held) {
                self.note_release(note);
            }
        }
    }

    fn push(&mut self, offset: usize, ev: Ev) {
        if self.n_events == EVENTS {
            // Full: the oldest is done now, so nothing is lost (a release least of all).
            let (_, first) = self.events[0];
            self.events.copy_within(1.., 0);
            self.n_events -= 1;
            self.apply(first);
        }
        // Kept in order of their offsets, those of one offset as they came.
        let mut at = self.n_events;
        while at > 0 && self.events[at - 1].0 > offset {
            self.events[at] = self.events[at - 1];
            at -= 1;
        }
        self.events[at] = (offset, ev);
        self.n_events += 1;
    }

    fn apply(&mut self, ev: Ev) {
        if self.dirty {
            self.rebuild();
        }
        match ev {
            Ev::On(note, velocity) => self.note_pluck(note, velocity),
            Ev::Off(note) => self.note_release(note),
            Ev::Cc(cc, value) => self.control(cc, value),
            Ev::Wheel(semis) => {
                self.wheel = semis;
                self.retune_notes();
            }
            Ev::Slide(semis) => {
                self.slide = semis;
                self.retune_notes();
            }
            Ev::AllOff => self.release_all(),
        }
    }

    /// The events due by sample `i` of the block.
    fn due(&mut self, i: usize) {
        let mut done = 0;
        while done < self.n_events && self.events[done].0 <= i {
            let (_, ev) = self.events[done];
            done += 1;
            // (`apply` may strike voices but never touches the queue.)
            self.apply(ev);
        }
        if done > 0 {
            self.events.copy_within(done..self.n_events, 0);
            self.n_events -= done;
        }
    }

    fn sounding(&self) -> bool {
        self.voices.iter().any(|v| v.active)
    }

    /// How many contraptions sound (tests, displays).
    pub fn voices_sounding(&self) -> usize {
        self.voices.iter().filter(|v| v.active).count()
    }

    /// The fundamental (Hz) the first sounding stick was stiffened to (tests).
    #[cfg(test)]
    fn tuned(&self) -> Option<f64> {
        self.voices.iter().find(|v| v.active).map(|v| v.kappa / TAU)
    }

    /// The energy in every voice (tests).
    #[cfg(test)]
    fn energy(&self) -> f64 {
        self.voices.iter().filter(|v| v.active).map(|v| v.energy(&self.plate, &self.stick)).sum()
    }
}

impl Plugin for Pop {
    param_plumbing!(POP_INFO);

    fn prepare(&mut self, sample_rate: f32, _max_block: usize, channels: usize) {
        self.sr = sane_sr(sample_rate);
        self.dt = 1.0 / f64::from(self.sr);
        self.ch = sane_channels(channels);
        self.level.set_time(20.0, self.sr);
        self.cut = 1.0 - (-TAU * RUMBLE * self.dt).exp();
        self.update();
        self.level.snap();
        self.reset();
        self.rebuild();
    }

    fn reset(&mut self) {
        for v in self.voices.iter_mut() {
            v.clear();
            v.active = false;
            v.held = false;
            v.note = None;
        }
        self.n_events = 0;
        self.low = [0.0; 2];
        self.wheel = 0.0;
        self.slide = 0.0;
        self.last = [0; 2];
    }

    fn note_on(&mut self, offset: usize, note: u8, velocity: u8) {
        self.push(offset, if velocity == 0 { Ev::Off(note) } else { Ev::On(note, velocity) });
    }

    fn note_off(&mut self, offset: usize, note: u8) {
        self.push(offset, Ev::Off(note));
    }

    fn midi(&mut self, offset: usize, msg: [u8; 3]) {
        let [status, d1, d2] = msg;
        match status & 0xF0 {
            0xB0 => self.push(offset, Ev::Cc(d1, d2)),
            0xE0 => {
                let v = (i32::from(d2 & 0x7F) << 7 | i32::from(d1 & 0x7F)) - 8192;
                self.push(offset, Ev::Wheel(v as f32 / 8192.0 * BEND_RANGE));
            }
            _ => {}
        }
    }

    fn slide(&mut self, offset: usize, semitones: f32) -> bool {
        let v = if semitones.is_finite() { semitones.clamp(-crate::SLIDE_SEMIS, crate::SLIDE_SEMIS) } else { 0.0 };
        self.push(offset, Ev::Slide(v));
        true
    }

    fn all_notes_off(&mut self) {
        self.push(0, Ev::AllOff);
    }

    fn process(&mut self, io: &mut [Vec<f32>], frames: usize) {
        let ch = self.ch.min(io.len());
        let n = if ch == 0 { frames } else { frames_in(io, frames, ch) };
        if self.dirty && self.sounding() {
            self.rebuild();
        }
        for i in 0..n {
            if self.n_events > 0 {
                self.due(i);
            }
            let mut heard = [0.0f64; 2];
            if self.sounding() {
                let ctx = Ctx { dt: self.dt, plate: &self.plate, stick: &self.stick, on_stick: self.p.choice(PICKUP_ON_I) == 1, sense: self.sense() };
                for v in self.voices.iter_mut().filter(|v| v.active) {
                    let [a, b] = v.tick(&ctx);
                    heard[0] += a;
                    heard[1] += b;
                }
                for (h, low) in heard.iter_mut().zip(self.low.iter_mut()) {
                    *low += self.cut * (*h - *low);
                    *h -= *low;
                }
            } else {
                self.low = [0.0; 2];
            }
            let g = self.level.next();
            let (l, r) = (soft(heard[0] as f32 * g), soft(heard[1] as f32 * g));
            let mono = 0.5 * (l + r);
            for (c, b) in io.iter_mut().take(ch).enumerate() {
                if let Some(x) = b.get_mut(i) {
                    *x = match (ch, c) {
                        (1, _) => mono,
                        (_, 0) => l,
                        (_, 1) => r,
                        _ => *x,
                    };
                }
            }
        }
        // Whatever was due after the block's end is due now.
        self.due(usize::MAX);
    }

    fn tail_samples(&self) -> usize {
        (self.sr * 6.0) as usize
    }
}
