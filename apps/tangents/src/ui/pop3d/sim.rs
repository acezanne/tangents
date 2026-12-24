//! What the contraption is seen to do: a slowed-down likeness of the sound's own low modes, so
//! the eye can follow it. The stick's tip swings back from where it was let go, each way it
//! bends; the plate bounces and tilts on its springs when it is knocked, and leans with a pull
//! while the stick is held. Each is one damped swing, stepped exactly, at rates made from the
//! instrument's own (a stiffer stick swings faster, a lossier one dies sooner, softer springs
//! give more), but in the range an eye follows.
//!
//! It rests: once every swing is too small to see it is exactly still, and
//! [`Sim::moving`] is false.

use std::f32::consts::TAU;
use std::time::Instant;

/// One damped swing about a place it is drawn to.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Swing {
    pub at: f32,
    pub speed: f32,
}

/// Too small to see: a place, and a speed (a second).
const STILL: f32 = 4.0e-4;

impl Swing {
    /// `dt` seconds on, about `home`, at `hz` with the swing dying in `tau` seconds.
    pub fn step(&mut self, home: f32, hz: f32, tau: f32, dt: f32) {
        let w = TAU * hz.max(0.05);
        // Never more than nearly critical: it always swings back.
        let s = (1.0 / tau.max(0.01)).min(0.95 * w);
        let wd = (w * w - s * s).sqrt();
        let y = self.at - home;
        let (sin, cos) = (wd * dt).sin_cos();
        let fall = (-s * dt).exp();
        let at = fall * (y * cos + (self.speed + s * y) / wd * sin);
        let speed = fall * (self.speed * cos - (w * w * y + s * self.speed) / wd * sin);
        (self.at, self.speed) = (home + at, speed);
        if at.abs() < STILL && speed.abs() < STILL * w {
            (self.at, self.speed) = (home, 0.0);
        }
    }

    fn still(&self, home: f32) -> bool {
        self.at == home && self.speed == 0.0
    }
}

/// How it moves: made from the instrument's settings (see [`Feel::of`]).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Feel {
    /// The stick's swing: a second, and how long it lasts.
    pub stick_hz: f32,
    pub stick_tau: f32,
    /// The plate's on its springs.
    pub plate_hz: f32,
    pub plate_tau: f32,
    /// How far the springs let the plate go, 0 … 1.
    pub give: f32,
}

/// `v` between `lo` and `hi` on a log scale, 0 … 1.
fn along(v: f32, lo: f32, hi: f32) -> f32 {
    ((v.max(1e-9) / lo).ln() / (hi / lo).ln()).clamp(0.0, 1.0)
}

impl Feel {
    /// From the sound's own: the stick's fundamental (Hz) and loss factor, the plate's bounce
    /// (Hz), the springs' damping ratio and stiffness (N/m).
    pub fn of(stick_hz: f32, stick_loss: f32, bounce_hz: f32, spring_ratio: f32, spring: f32) -> Feel {
        Feel {
            stick_hz: 2.5 + 6.0 * along(stick_hz, 20.0, 2000.0),
            stick_tau: 2.4 * (0.05f32).powf(along(stick_loss, 0.0005, 0.3)),
            plate_hz: 1.4 + 3.2 * along(bounce_hz, 2.0, 200.0),
            plate_tau: 2.0 * (0.06f32).powf(along(spring_ratio, 0.001, 1.0)),
            give: 1.0 - 0.85 * along(spring, 20.0, 200_000.0),
        }
    }
}

/// The contraption's motion (see the module text). Lengths are shares of the fullest: a tip
/// at 1 is a full pull, a tilt of 1 the steepest the plate is drawn.
#[derive(Clone, Copy, Debug, Default)]
pub struct Sim {
    /// The stick's tip, along and across the plate.
    pub tip: [Swing; 2],
    /// The plate: up and down, and its tilt each way.
    pub lift: Swing,
    pub tilt: [Swing; 2],
    /// The hand holding the stick: where it has the tip, and how high it holds (0 … 1).
    pub held: Option<([f32; 2], f32)>,
    last: Option<Instant>,
}

/// How much of a pull the plate leans with, at the softest springs.
const LEAN: f32 = 0.55;
/// The longest step taken at once, seconds (a frame after a pause is not a leap).
const MAX_STEP: f32 = 0.05;

impl Sim {
    /// The hand has the tip at `pull` (length 1 at most), holding at `height`.
    pub fn hold(&mut self, pull: [f32; 2], height: f32) {
        self.held = Some((pull, height));
        for (t, p) in self.tip.iter_mut().zip(pull) {
            *t = Swing { at: p, speed: 0.0 };
        }
    }

    /// The hand lets go: the stick swings back from where it was.
    pub fn release(&mut self) {
        self.held = None;
        self.last = None;
    }

    /// A pluck not by this hand (a note's): the tip starts from `pull`.
    pub fn pluck(&mut self, pull: [f32; 2]) {
        for (t, p) in self.tip.iter_mut().zip(pull) {
            *t = Swing { at: p, speed: 0.0 };
        }
        self.held = None;
        self.last = None;
    }

    /// A knock on the plate at `at` (0 … 1 along each side), `strength` 0 … 1: it dips there.
    pub fn knock(&mut self, at: [f32; 2], strength: f32, feel: &Feel) {
        let w = TAU * feel.plate_hz;
        let push = strength.clamp(0.0, 1.0) * (0.35 + 0.65 * feel.give) * w;
        self.lift.speed -= 0.6 * push;
        for (t, a) in self.tilt.iter_mut().zip(at) {
            t.speed += 1.2 * push * (a - 0.5) * 2.0;
        }
        self.last = None;
    }

    /// Where the plate leans to while the stick is held.
    fn lean(&self, feel: &Feel) -> [f32; 2] {
        self.held.map_or([0.0; 2], |(p, _)| [p[0] * LEAN * feel.give, p[1] * LEAN * feel.give])
    }

    /// Whether anything still moves (a held stick is still: the hand's moves draw it).
    pub fn moving(&self, feel: &Feel) -> bool {
        let lean = self.lean(feel);
        let tip = self.held.is_none() && self.tip.iter().any(|t| !t.still(0.0));
        tip || !self.lift.still(0.0) || self.tilt.iter().zip(lean).any(|(t, l)| !t.still(l))
    }

    /// On to `now`.
    pub fn step(&mut self, now: Instant, feel: &Feel) {
        let dt = self.last.map_or(1.0 / 60.0, |t| now.saturating_duration_since(t).as_secs_f32()).min(MAX_STEP);
        self.last = Some(now);
        self.advance(dt, feel);
    }

    /// `dt` seconds on.
    pub fn advance(&mut self, dt: f32, feel: &Feel) {
        if self.held.is_none() {
            // The two ways it bends are never quite alike: across swings a touch slower.
            self.tip[0].step(0.0, feel.stick_hz, feel.stick_tau, dt);
            self.tip[1].step(0.0, feel.stick_hz * 0.94, feel.stick_tau, dt);
        }
        let lean = self.lean(feel);
        self.lift.step(0.0, feel.plate_hz, feel.plate_tau, dt);
        for (t, l) in self.tilt.iter_mut().zip(lean) {
            t.step(l, feel.plate_hz * 1.3, feel.plate_tau, dt);
        }
    }

    /// The share of its fullest the plate is tilted and lifted, kept drawable.
    pub fn plate(&self) -> ([f32; 2], f32) {
        ([self.tilt[0].at.clamp(-1.0, 1.0), self.tilt[1].at.clamp(-1.0, 1.0)], self.lift.at.clamp(-1.0, 1.0))
    }
}
