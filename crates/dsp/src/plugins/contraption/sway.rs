//! What a contraption is seen to do when it is struck, pulled or shaken: a slowed-down likeness of
//! its low shapes, slow enough for the eye to follow. Each body lifts and tilts on its springs
//! and ripples in a few shapes of its own, and a stick's tip swings. Rates and losses follow the
//! config ([`Feel`]): a large thin sheet moves slower than a small thick one, a dead material stops
//! sooner, stiff springs give less.
//!
//! The picture of a contraption moves like this, and so does what its [`Sensor`]s read: a sensor
//! says how high the place it sits on is and how that place leans, as the eye sees it. The
//! modes that sound are far too fast for either. [`Sway`] is that motion where the sound is made,
//! stepped by the samples, so what a sensor moves is the same in a bounce as it was when played.
//!
//! It rests: once every swing is too small to see it is exactly still.

use super::{BODIES, Contraption, Kind, SENSORS, Sensor};
use std::f32::consts::{PI, TAU};

/// The shapes a body ripples in.
pub const BUMPS: usize = 4;
/// Their rates against the first's.
pub const RATES: [f32; BUMPS] = [1.0, 1.42, 1.9, 2.6];
/// The two tilts' rates against the bounce's.
pub const TILT_RATES: [f32; 2] = [1.3, 1.45];
/// A stick's two swings' rates against its own.
pub const TIP_RATES: [f32; 2] = [1.0, 0.94];
/// What a sensor reads of a place: how high it is, how it leans along the body, and across it.
pub const READS: usize = 3;
pub const READ_NAMES: [&str; READS] = ["height", "tilt x", "tilt y"];
/// A sensor's longest smoothing, seconds, and the most it scales by.
pub const SMOOTH_MAX: f32 = 2.0;
pub const SCALE_MAX: f32 = 4.0;

/// A sensor's smoothing as it is set (0 … 1), in seconds: the time its reading takes to come
/// most of the way to what it follows.
pub fn smoothing(set: f32) -> f32 {
    SMOOTH_MAX * set.clamp(0.0, 1.0).powi(2)
}

/// The samples it is stepped by, and how often the sound shivers it, a second.
const STRIDE: usize = 32;
const SHIVERS: f32 = 60.0;
/// The sound's loudness below which it shakes nothing.
const LEAST_SHAKE: f32 = 0.02;
/// Too small to see: a place, and a speed (a second).
const STILL: f32 = 4.0e-4;
/// How far the edge of a sheet goes by a full tilt, and its surface by a full bump, against a
/// full lift (as they are drawn).
const TILT: f32 = 1.25;
const RIPPLE: f32 = 0.34;
/// What brings the hardest strike to about the whole of a sensor's range.
const FULL: f32 = 2.5;

/// `v` between `lo` and `hi` as a share, by its ratio.
fn along(v: f32, lo: f32, hi: f32) -> f32 {
    ((v.max(1e-9) / lo).ln() / (hi / lo).ln()).clamp(0.0, 1.0)
}

/// The bump `k` of a body of `kind` at (`x`, `y`), −1 … 1 each way: the likes of its lowest
/// shapes (a free sheet's twist, saddle and rings; a free bar's bends; a string's halves).
pub fn bump(kind: Kind, k: usize, x: f32, y: f32) -> f32 {
    match (kind, k) {
        (Kind::String, k) => ((k as f32 + 1.0) * PI * 0.5 * (x + 1.0)).sin(),
        (Kind::Stick | Kind::None, _) => 0.0,
        (Kind::Bar, 0) => 1.5 * x * x - 0.6,
        (Kind::Bar, 1) => 1.6 * x * x * x - x,
        (Kind::Bar, 2) => (2.0 * PI * x).cos() * 0.7,
        (Kind::Bar, _) => (2.5 * PI * x).sin() * 0.5,
        (Kind::Plate | Kind::Cymbal, 0) => x * y,
        (Kind::Plate | Kind::Cymbal, 1) => 0.8 * (x * x - y * y),
        (Kind::Plate | Kind::Cymbal, 2) => 0.8 * (0.5 - (x * x + y * y)).clamp(-1.2, 0.5),
        (Kind::Plate | Kind::Cymbal, _) => 0.6 * (PI * 1.5 * x).sin() * (PI * y).cos(),
    }
}

/// The place of `at` as a body's motion takes it: −1 … 1 along and away from the eye.
pub fn about(at: [f32; 2]) -> [f32; 2] {
    at.map(|v| 2.0 * v - 1.0)
}

/// How a body moves (see the module text).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Feel {
    pub kind: Kind,
    /// Its first ripple (or a stick's swing), a second, and how long it lasts.
    pub hz: f32,
    pub tau: f32,
    /// Its bounce on its springs, how long that lasts and how far it goes (0 … 1).
    pub bounce_hz: f32,
    pub bounce_tau: f32,
    pub give: f32,
}

impl Feel {
    pub fn of(c: &Contraption) -> [Feel; BODIES] {
        c.bodies.map(|b| {
            // The pitch of its lowest shape goes as this does.
            let pitch = b.thickness / (b.size * b.size).max(1e-6) * (b.stuff.stiffness / b.stuff.density.max(1.0)).max(0.0).sqrt();
            let dead = along(b.stuff.loss, 0.000_5, 0.3).max(0.8 * along(c.air, 0.3, 40.0));
            Feel {
                kind: b.kind,
                hz: 1.8 + 3.4 * along(pitch, 1.0e-6, 1.0e-2),
                tau: 1.7 * 0.07f32.powf(dead),
                bounce_hz: 0.9 + 2.2 * along(b.springs.stiffness, 20.0, 200_000.0),
                bounce_tau: 1.6 * 0.1f32.powf(along(b.springs.loss, 0.001, 1.0)),
                give: 1.0 - 0.9 * along(b.springs.stiffness, 20.0, 200_000.0),
            }
        })
    }
}

/// One damped swing about its rest.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Swing {
    pub at: f32,
    pub speed: f32,
}

/// A swing's step of a set length: what a place and a speed are worth to the next ones.
#[derive(Clone, Copy, Debug, Default)]
struct Step {
    at: [f32; 2],
    speed: [f32; 2],
    /// The speed that is too small to see.
    still: f32,
}

impl Step {
    /// `dt` seconds of a swing at `hz` dying in `tau` seconds.
    fn of(hz: f32, tau: f32, dt: f32) -> Step {
        let w = TAU * hz.max(0.05);
        // Never more than nearly critical: it always swings back.
        let s = (1.0 / tau.max(0.01)).min(0.95 * w);
        let wd = (w * w - s * s).sqrt();
        let (sin, cos) = (wd * dt).sin_cos();
        let fall = (-s * dt).exp();
        Step { at: [fall * (cos + s / wd * sin), fall * sin / wd], speed: [-fall * w * w / wd * sin, fall * (cos - s / wd * sin)], still: STILL * w }
    }
}

impl Swing {
    fn step(&mut self, by: &Step) {
        let at = by.at[0] * self.at + by.at[1] * self.speed;
        let speed = by.speed[0] * self.at + by.speed[1] * self.speed;
        (self.at, self.speed) = if at.abs() < STILL && speed.abs() < by.still { (0.0, 0.0) } else { (at, speed) };
    }

    fn still(&self) -> bool {
        self.at == 0.0 && self.speed == 0.0
    }
}

/// One body's motion. A share of 1 is the farthest it is drawn.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Motion {
    pub lift: Swing,
    pub tilt: [Swing; 2],
    pub bumps: [Swing; BUMPS],
    /// A stick's tip, along and towards the eye.
    pub tip: [Swing; 2],
}

/// The swings of a body, in one order.
const SWINGS: usize = 3 + BUMPS + 2;

impl Motion {
    fn swings(&mut self) -> [&mut Swing; SWINGS] {
        let [t0, t1] = &mut self.tilt;
        let [b0, b1, b2, b3] = &mut self.bumps;
        let [p0, p1] = &mut self.tip;
        [&mut self.lift, t0, t1, b0, b1, b2, b3, p0, p1]
    }

    fn still(&self) -> bool {
        self.lift.still() && self.tilt.iter().chain(&self.bumps).chain(&self.tip).all(Swing::still)
    }

    /// What a sensor at `at` reads of a body of `kind`: each about −1 … 1 (more for the
    /// hardest strikes), 0 at rest. Up, the right side up and the far side up are more than 0;
    /// on a stick, how far the place is gone along and how the stick leans.
    pub fn read(&self, kind: Kind, at: [f32; 2]) -> [f32; READS] {
        let [x, y] = about(at.map(|v| v.clamp(0.0, 1.0)));
        let far = |s: &Swing| s.at.clamp(-1.0, 1.0);
        let rise = |x: f32, y: f32| (0..BUMPS).map(|k| far(&self.bumps[k]) * bump(kind, k, x, y)).sum::<f32>();
        // (The slope of the bumps, over a little way.)
        let e = 0.01;
        let read = match kind {
            Kind::None => [0.0; READS],
            Kind::Stick => [at[0].clamp(0.0, 1.0) * far(&self.tip[0]), far(&self.tip[0]), far(&self.tip[1])],
            Kind::String => [rise(x, 0.0), 0.3 * (rise(x + e, 0.0) - rise(x - e, 0.0)) / (2.0 * e), 0.0],
            Kind::Plate | Kind::Bar | Kind::Cymbal => {
                let (tilt, slope) = (self.tilt.map(|t| far(&t)), RIPPLE / TILT / (2.0 * e));
                [
                    far(&self.lift) + TILT * (y * tilt[1] - x * tilt[0]) + RIPPLE * rise(x, y),
                    -tilt[0] + slope * (rise(x + e, y) - rise(x - e, y)),
                    tilt[1] + slope * (rise(x, y + e) - rise(x, y - e)),
                ]
            }
        };
        read.map(|v| FULL * v)
    }
}

/// A contraption's motion, and what its sensors read of it.
pub struct Sway {
    feel: [Feel; BODIES],
    steps: [[Step; SWINGS]; BODIES],
    bodies: [Motion; BODIES],
    sensors: [Sensor; SENSORS],
    /// The sensors' readings smoothed, and how much nearer a stride brings each to what it reads.
    read: [[f32; READS]; SENSORS],
    nearer: [f32; SENSORS],
    dt: f32,
    /// Samples since the last stride, and since the sound last shivered it.
    owed: usize,
    shiver: f32,
    /// Which way the sound pushes next.
    turn: u32,
    moving: bool,
}

impl Default for Sway {
    fn default() -> Self {
        Self::new()
    }
}

impl Sway {
    pub fn new() -> Sway {
        let mut s = Sway {
            feel: Feel::of(&Contraption::EMPTY),
            steps: [[Step::default(); SWINGS]; BODIES],
            bodies: [Motion::default(); BODIES],
            sensors: [Sensor::NONE; SENSORS],
            read: [[0.0; READS]; SENSORS],
            nearer: [1.0; SENSORS],
            dt: 1.0 / 48_000.0,
            owed: 0,
            shiver: 0.0,
            turn: 0,
            moving: false,
        };
        s.set(&Contraption::EMPTY, 48_000.0);
        s
    }

    /// From now on it is `c` that moves, at `sr` samples a second.
    pub fn set(&mut self, c: &Contraption, sr: f32) {
        let feel = Feel::of(c);
        let dt = 1.0 / sr.max(1.0);
        if feel != self.feel || dt != self.dt || self.steps[0][0].still == 0.0 {
            (self.feel, self.dt) = (feel, dt);
            let stride = STRIDE as f32 * dt;
            for (steps, f) in self.steps.iter_mut().zip(&feel) {
                let swing = |rate: f32, tau: f32| Step::of(f.hz * rate, tau, stride);
                *steps = [
                    Step::of(f.bounce_hz, f.bounce_tau, stride),
                    Step::of(f.bounce_hz * TILT_RATES[0], f.bounce_tau, stride),
                    Step::of(f.bounce_hz * TILT_RATES[1], f.bounce_tau, stride),
                    swing(RATES[0], f.tau / RATES[0]),
                    swing(RATES[1], f.tau / RATES[1]),
                    swing(RATES[2], f.tau / RATES[2]),
                    swing(RATES[3], f.tau / RATES[3]),
                    swing(TIP_RATES[0], f.tau),
                    swing(TIP_RATES[1], f.tau),
                ];
            }
        }
        self.sensors = c.sensors.map(|s| if c.there(&s.at) { s } else { Sensor::NONE });
        for (nearer, s) in self.nearer.iter_mut().zip(&self.sensors) {
            let tau = smoothing(s.smooth);
            *nearer = if tau > 0.0 { 1.0 - (-(STRIDE as f32) * dt / tau).exp() } else { 1.0 };
        }
        if !self.watched() {
            self.clear();
        }
    }

    /// Whether a sensor is placed at all: without one nothing is kept moving.
    pub fn watched(&self) -> bool {
        self.sensors.iter().any(|s| s.at.body.is_some())
    }

    /// At rest.
    pub fn clear(&mut self) {
        self.bodies = [Motion::default(); BODIES];
        self.read = [[0.0; READS]; SENSORS];
        (self.owed, self.shiver, self.moving) = (0, 0.0, false);
    }

    /// Whether anything moves or a reading is still on its way to rest.
    pub fn moving(&self) -> bool {
        self.moving
    }

    /// How long it moves at the longest once left alone, seconds.
    pub fn lasts(&self) -> f32 {
        if !self.watched() {
            return 0.0;
        }
        let swings = self.feel.iter().filter(|f| f.kind != Kind::None).map(|f| f.tau.max(f.bounce_tau)).fold(0.0, f32::max);
        let smooth = self.sensors.iter().map(|s| smoothing(s.smooth)).fold(0.0, f32::max);
        // (Down to what is too small to see.)
        8.0 * (swings + smooth)
    }

    /// Body `b` struck at `at` (0 … 1 each way), `strength` 0 … 1.
    pub fn knock(&mut self, b: usize, at: [f32; 2], strength: f32) {
        if !self.watched() {
            return;
        }
        let Some((m, f)) = self.bodies.get_mut(b).zip(self.feel.get(b)) else { return };
        let push = strength.clamp(0.0, 1.0);
        let [x, y] = about(at);
        match f.kind {
            Kind::None => return,
            Kind::Stick => m.tip[0].speed += 0.35 * push * TAU * f.hz,
            Kind::String => {
                for (k, s) in m.bumps.iter_mut().enumerate() {
                    s.speed -= 0.4 * push * bump(f.kind, k, x, y) * TAU * f.hz * RATES[k];
                }
            }
            Kind::Plate | Kind::Bar | Kind::Cymbal => {
                let bounce = push * f.give * TAU * f.bounce_hz;
                m.lift.speed -= 0.35 * bounce;
                m.tilt[0].speed += 0.6 * bounce * x;
                if f.kind.is_wide() {
                    m.tilt[1].speed -= 0.6 * bounce * y;
                }
                for (k, s) in m.bumps.iter_mut().enumerate() {
                    s.speed -= 0.75 * push * bump(f.kind, k, x, y) * TAU * f.hz * RATES[k];
                }
            }
        }
        self.moving = true;
    }

    /// Body `b` pulled aside at `at` and let go.
    pub fn twang(&mut self, b: usize, at: [f32; 2], strength: f32) {
        if !self.watched() {
            return;
        }
        let Some((m, f)) = self.bodies.get_mut(b).zip(self.feel.get(b)) else { return };
        let (pull, [x, y]) = (strength.clamp(0.0, 1.0), about(at));
        match f.kind {
            Kind::None => return,
            Kind::Stick => {
                // (The way it is pulled, as the place across it says.)
                let (sin, cos) = ((at[1].clamp(0.0, 1.0) - 0.5) * PI).sin_cos();
                m.tip = [Swing { at: pull * cos, speed: 0.0 }, Swing { at: -pull * sin, speed: 0.0 }];
            }
            _ => {
                for (k, s) in m.bumps.iter_mut().enumerate() {
                    *s = Swing { at: 0.7 * pull * bump(f.kind, k, x, y) / (1.0 + k as f32), speed: 0.0 };
                }
            }
        }
        self.moving = true;
    }

    /// The sound shaking body `b` at `at`, `level` 0 … 1: a shiver, never the same way twice.
    fn shake(&mut self, b: usize, at: [f32; 2], level: f32) {
        self.turn = self.turn.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        let way = (self.turn >> 16) as f32 / 32_768.0 - 1.0;
        let Some((m, f)) = self.bodies.get_mut(b).zip(self.feel.get(b)) else { return };
        let [x, y] = about(at);
        for (k, s) in m.bumps.iter_mut().enumerate() {
            s.speed += 0.12 * level.clamp(0.0, 1.0) * way * (0.4 + bump(f.kind, k, x, y).abs()) * TAU * f.hz * RATES[k];
        }
        self.moving = true;
    }

    /// `n` samples on; `shaken`: the body the sound shakes, where, and the peak of that sound
    /// (as [`super::ContraptionReading::shake`] has it).
    pub fn run(&mut self, n: usize, shaken: Option<(usize, [f32; 2], f32)>) {
        if !self.watched() {
            return;
        }
        if let Some((b, at, peak)) = shaken {
            let level = peak / (peak + 0.25);
            self.shiver += n as f32 * self.dt * SHIVERS;
            if self.shiver >= 1.0 {
                self.shiver = self.shiver.fract();
                if level > LEAST_SHAKE {
                    self.shake(b, at, level);
                }
            }
        }
        if !self.moving {
            return;
        }
        self.owed += n;
        while self.moving && self.owed >= STRIDE {
            self.owed -= STRIDE;
            self.stride();
        }
        if !self.moving {
            // (What moves it next starts its strides anew, wherever the blocks end.)
            self.owed = 0;
        }
    }

    fn stride(&mut self) {
        let mut swinging = false;
        for (m, steps) in self.bodies.iter_mut().zip(&self.steps) {
            if !m.still() {
                m.swings().into_iter().zip(steps).for_each(|(s, by)| s.step(by));
                swinging |= !m.still();
            }
        }
        let mut settling = false;
        for (s, sensor) in self.sensors.iter().enumerate() {
            let Some(b) = sensor.at.body.filter(|b| *b < BODIES) else { continue };
            let now = self.bodies[b].read(self.feel[b].kind, [sensor.at.x, sensor.at.y]);
            for (read, now) in self.read[s].iter_mut().zip(now) {
                *read += self.nearer[s] * (now - *read);
                if !swinging && read.abs() < STILL {
                    *read = 0.0;
                }
                settling |= *read != 0.0;
            }
        }
        self.moving = swinging || settling;
    }

    /// The bodies' motion (tests, and whoever compares it with a picture's).
    pub fn bodies(&self) -> &[Motion; BODIES] {
        &self.bodies
    }

    /// What the sensors say: each reading 0 … 1, a half at rest, scaled as the sensor has it.
    pub fn sensed(&self) -> [[f32; READS]; SENSORS] {
        std::array::from_fn(|s| self.read[s].map(|v| 0.5 + 0.5 * (self.sensors[s].scale.clamp(0.0, SCALE_MAX) * v).clamp(-1.0, 1.0)))
    }
}
