//! What a contraption is seen to do when it is struck, pulled or shaken: a slowed-down likeness of
//! its low shapes, so the eye can follow it (as tg-pop's, `ui::pop3d::sim`, whose swings these
//! are). Each body lifts and tilts on its springs and ripples in a few shapes of its own; a stick's
//! tip swings; the beaters come down. Rates and losses follow the config: a large thin sheet
//! moves slower than a small thick one, a dead material stops sooner, stiff springs give less.
//!
//! It rests: once every swing is too small to see it is exactly still ([`Sim::moving`] is false).

use super::scene::{about, along, bump, pose_of};
use crate::ui::pop3d::scene::Pose;
use crate::ui::pop3d::sim::Swing;
use soundcraft_dsp::plugins::contraption::{BODIES, Contraption, EXCITER_NOTE, EXCITERS, Kind, Notes, SPLIT, Way, place_of};
use std::f32::consts::TAU;
use std::time::Instant;

/// The shapes a body ripples in.
pub const BUMPS: usize = 4;
/// Their rates against the first's.
const RATES: [f32; BUMPS] = [1.0, 1.42, 1.9, 2.6];
/// The longest step taken at once, seconds.
const MAX_STEP: f32 = 0.05;
/// A beater's way back up.
const BACK_HZ: f32 = 3.2;
const BACK_TAU: f32 = 0.09;

/// One body's motion. A share of 1 is the farthest it is drawn.
#[derive(Clone, Copy, Debug, Default)]
pub struct Motion {
    pub lift: Swing,
    pub tilt: [Swing; 2],
    pub bumps: [Swing; BUMPS],
    /// A stick's tip, along and towards the eye.
    pub tip: [Swing; 2],
    /// The hand holding the stick: where it has the tip, and how high it holds.
    pub held: Option<([f32; 2], f32)>,
}

impl Motion {
    pub fn pose(&self) -> Pose {
        pose_of(self.tilt.map(|t| t.at), self.lift.at)
    }

    fn swings(&self) -> impl Iterator<Item = &Swing> {
        [&self.lift].into_iter().chain(&self.tilt).chain(&self.bumps).chain(&self.tip)
    }

    fn still(&self) -> bool {
        self.held.is_some() || self.swings().all(|s| s.at == 0.0 && s.speed == 0.0)
    }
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

/// The contraption's motion.
#[derive(Clone, Copy, Debug, Default)]
pub struct Sim {
    pub bodies: [Motion; BODIES],
    /// The beaters: 1 on the body, 0 where they wait.
    pub dips: [Swing; EXCITERS],
    last: Option<Instant>,
    /// Which way the sound pushes next, and which of the exciters in turn is next.
    turn: u32,
    next: usize,
}

impl Sim {
    /// Body `b` struck at `at` (0 … 1 each way), `strength` 0 … 1.
    pub fn knock(&mut self, feel: &[Feel; BODIES], b: usize, at: [f32; 2], strength: f32) {
        let Some((m, f)) = self.bodies.get_mut(b).zip(feel.get(b)) else { return };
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
            Kind::Plate | Kind::Bar => {
                let bounce = push * f.give * TAU * f.bounce_hz;
                m.lift.speed -= 0.35 * bounce;
                m.tilt[0].speed += 0.6 * bounce * x;
                if f.kind == Kind::Plate {
                    m.tilt[1].speed -= 0.6 * bounce * y;
                }
                for (k, s) in m.bumps.iter_mut().enumerate() {
                    s.speed -= 0.75 * push * bump(f.kind, k, x, y) * TAU * f.hz * RATES[k];
                }
            }
        }
        self.settle();
    }

    /// Body `b` pulled aside at `at` and let go.
    pub fn twang(&mut self, feel: &[Feel; BODIES], b: usize, at: [f32; 2], strength: f32) {
        let Some((m, f)) = self.bodies.get_mut(b).zip(feel.get(b)) else { return };
        let [x, y] = about(at);
        match f.kind {
            Kind::Stick => m.tip[0] = Swing { at: strength.clamp(0.0, 1.0), speed: 0.0 },
            _ => {
                for (k, s) in m.bumps.iter_mut().enumerate() {
                    *s = Swing { at: 0.7 * strength.clamp(0.0, 1.0) * bump(f.kind, k, x, y) / (1.0 + k as f32), speed: 0.0 };
                }
            }
        }
        self.settle();
    }

    /// The hand has stick `b`'s tip at `pull`, held at `height`; let go, it swings from there.
    pub fn hold(&mut self, b: usize, pull: [f32; 2], height: f32) {
        if let Some(m) = self.bodies.get_mut(b) {
            m.held = Some((pull, height));
            m.tip = pull.map(|p| Swing { at: p, speed: 0.0 });
        }
    }

    pub fn release(&mut self, b: usize) {
        if let Some(m) = self.bodies.get_mut(b) {
            m.held = None;
        }
        self.settle();
    }

    /// The note `note` of `velocity` 0 … 1: the exciters it is for come down, or the place it
    /// has is struck.
    pub fn note(&mut self, c: &Contraption, feel: &[Feel; BODIES], note: u8, velocity: f32) {
        if let (Notes::Place, Some(at)) = (c.notes, place_of(note)) {
            if let Some(b) = c.exciters[0].at.body {
                self.knock(feel, b, at, velocity);
            }
            return;
        }
        let two = c.exciters[1].way != Way::None && c.there(&c.exciters[1].at);
        let turn = self.next;
        self.next = (turn + 1) % EXCITERS;
        for e in 0..EXCITERS {
            let its = match c.notes {
                Notes::Both => true,
                Notes::First => e == 0,
                Notes::Turns => !two || e == turn,
                Notes::Split => e == usize::from(two && note >= SPLIT),
                Notes::Place => note == EXCITER_NOTE + u8::try_from(e).unwrap_or(0),
            };
            if its {
                self.trigger(c, feel, e, velocity);
            }
        }
    }

    /// Exciter `e` comes down as hard as `velocity` has it.
    pub fn trigger(&mut self, c: &Contraption, feel: &[Feel; BODIES], e: usize, velocity: f32) {
        let Some(x) = c.exciters.get(e).filter(|x| x.way != Way::None && c.there(&x.at)) else { return };
        let (Some(b), at) = (x.at.body, [x.at.x, x.at.y]) else { return };
        self.dips[e] = Swing { at: 1.0, speed: 0.0 };
        if x.way == Way::Strike {
            self.knock(feel, b, at, velocity * (0.4 + 0.6 * x.force))
        } else {
            self.twang(feel, b, at, velocity * x.force)
        }
        self.settle();
    }

    /// The sound shaking body `b` at `at`, `level` 0 … 1: a shiver, never the same way twice.
    pub fn shake(&mut self, feel: &[Feel; BODIES], b: usize, at: [f32; 2], level: f32) {
        self.turn = self.turn.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        let way = (self.turn >> 16) as f32 / 32_768.0 - 1.0;
        let Some((m, f)) = self.bodies.get_mut(b).zip(feel.get(b)) else { return };
        let [x, y] = about(at);
        for (k, s) in m.bumps.iter_mut().enumerate() {
            s.speed += 0.12 * level.clamp(0.0, 1.0) * way * (0.4 + bump(f.kind, k, x, y).abs()) * TAU * f.hz * RATES[k];
        }
    }

    /// A move begun: a frame since the last one long ago is not a leap.
    fn settle(&mut self) {
        if !self.moving() {
            self.last = None;
        }
    }

    pub fn moving(&self) -> bool {
        self.bodies.iter().any(|m| !m.still()) || self.dips.iter().any(|d| d.at != 0.0 || d.speed != 0.0)
    }

    /// On to `now`.
    pub fn step(&mut self, now: Instant, feel: &[Feel; BODIES]) {
        let dt = self.last.map_or(1.0 / 60.0, |t| now.saturating_duration_since(t).as_secs_f32()).min(MAX_STEP);
        self.last = Some(now);
        self.advance(dt, feel);
    }

    /// `dt` seconds on.
    pub fn advance(&mut self, dt: f32, feel: &[Feel; BODIES]) {
        for (m, f) in self.bodies.iter_mut().zip(feel) {
            m.lift.step(0.0, f.bounce_hz, f.bounce_tau, dt);
            for (t, rate) in m.tilt.iter_mut().zip([1.3, 1.45]) {
                t.step(0.0, f.bounce_hz * rate, f.bounce_tau, dt);
            }
            for (s, rate) in m.bumps.iter_mut().zip(RATES) {
                s.step(0.0, f.hz * rate, f.tau / rate, dt);
            }
            if m.held.is_none() {
                for (t, rate) in m.tip.iter_mut().zip([1.0, 0.94]) {
                    t.step(0.0, f.hz * rate, f.tau, dt);
                }
            }
        }
        for d in &mut self.dips {
            d.step(0.0, BACK_HZ, BACK_TAU, dt);
        }
    }
}
