//! Wave shapes: a sine, cosine, triangle, inverted triangle, saw, inverted saw, pulse, random
//! (sample and hold) or perlin (smooth noise) drawn by the wave tool into a box.
//!
//! A wave is a *generator* kept on its shape (`Shape::wave`) beside the points it makes: the
//! points stay the truth for everything that reads shapes (notes, curves, the matrix), and the
//! generator makes them again when the box moves or stretches, or the frequency changes, so the
//! wave stays exact. Editing the points by hand turns the shape into a plain one (see
//! `Shape::plain`).
//!
//! A wave runs from `t0` to `t1` around the centre `mid`, `amp` above and below it (a negative
//! `amp` is upside down: mirrored in pitch). `cycles` is how many cycles fit the box (for random
//! the steps, for perlin the features). Each kind starts where it naturally does, at phase 0:
//! sine at the centre rising, cosine at the top, triangle and saw at the bottom, the inverted
//! ones at the top, pulse high. Saw, pulse and random jump: their points have two anchors at
//! the same time, so the jump is vertical, exactly.

use crate::model::shapes::{Anchor, Pt};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WaveKind {
    #[default]
    Sine,
    Cosine,
    Triangle,
    InvTriangle,
    Saw,
    InvSaw,
    Pulse,
    Random,
    Perlin,
}

impl WaveKind {
    pub const ALL: [WaveKind; 9] = [
        WaveKind::Sine,
        WaveKind::Cosine,
        WaveKind::Triangle,
        WaveKind::InvTriangle,
        WaveKind::Saw,
        WaveKind::InvSaw,
        WaveKind::Pulse,
        WaveKind::Random,
        WaveKind::Perlin,
    ];

    pub fn name(self) -> &'static str {
        match self {
            WaveKind::Sine => "sine",
            WaveKind::Cosine => "cosine",
            WaveKind::Triangle => "triangle",
            WaveKind::InvTriangle => "inverted triangle",
            WaveKind::Saw => "saw",
            WaveKind::InvSaw => "inverted saw",
            WaveKind::Pulse => "pulse",
            WaveKind::Random => "random",
            WaveKind::Perlin => "perlin",
        }
    }

    /// The next kind (`back`: the one before), round.
    pub fn cycled(self, back: bool) -> WaveKind {
        let n = WaveKind::ALL.len();
        let i = WaveKind::ALL.iter().position(|k| *k == self).unwrap_or(0);
        WaveKind::ALL[if back { (i + n - 1) % n } else { (i + 1) % n }]
    }

    /// Whether it is smooth (sampled finely) rather than straight pieces and jumps.
    fn smooth(self) -> bool {
        matches!(self, WaveKind::Sine | WaveKind::Cosine | WaveKind::Perlin)
    }

    /// What its cycles are called: cycles, steps (random) or features (perlin).
    pub fn unit(self) -> &'static str {
        match self {
            WaveKind::Random => "steps",
            WaveKind::Perlin => "features",
            _ => "cycles",
        }
    }
}

fn half() -> f64 {
    0.5
}

fn one() -> u8 {
    1
}

/// A wave's generator (see the module notes).
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Wave {
    pub kind: WaveKind,
    pub t0: f64,
    pub t1: f64,
    pub mid: f64,
    pub amp: f64,
    pub cycles: f64,
    /// Where in a cycle it starts (0…1).
    #[serde(default)]
    pub phase: f64,
    /// A pulse's high part of a cycle.
    #[serde(default = "half")]
    pub width: f64,
    /// Random and perlin: which variation.
    #[serde(default)]
    pub seed: u64,
    /// Perlin: octaves of finer noise added (1: plain).
    #[serde(default = "one")]
    pub octaves: u8,
}

/// The most cycles a wave may have.
pub const MAX_CYCLES: f64 = 512.0;
/// Points per cycle of a smooth wave, and the most points a wave makes.
const PER_CYCLE: f64 = 48.0;
const MAX_POINTS: usize = 8192;

impl Wave {
    /// A wave of `kind` in the box from `a` to `b` (corners in any order), one cycle across.
    pub fn in_box(kind: WaveKind, a: Pt, b: Pt, cycles: f64, seed: u64) -> Wave {
        let (t0, t1) = (a.t.min(b.t), a.t.max(b.t));
        let (lo, hi) = (a.d.min(b.d), a.d.max(b.d));
        Wave {
            kind,
            t0,
            t1,
            mid: (lo + hi) / 2.0,
            amp: (hi - lo) / 2.0,
            cycles: cycles.clamp(1e-3, MAX_CYCLES),
            phase: 0.0,
            width: 0.5,
            seed,
            octaves: 1,
        }
    }

    pub fn span(&self) -> f64 {
        (self.t1 - self.t0).max(1e-9)
    }

    /// One cycle's length (beats).
    pub fn period(&self) -> f64 {
        self.span() / self.cycles.max(1e-9)
    }

    /// The same wave with cycles `period` long.
    pub fn with_period(&self, period: f64) -> Wave {
        Wave { cycles: (self.span() / period.max(1e-9)).clamp(1e-3, MAX_CYCLES), ..*self }
    }

    /// Phase (in cycles) at time `t`.
    fn u_at(&self, t: f64) -> f64 {
        self.phase + self.cycles * (t - self.t0) / self.span()
    }

    fn t_of(&self, u: f64) -> f64 {
        self.t0 + (u - self.phase) / self.cycles * self.span()
    }

    /// The wave's shape at phase `u`, -1 … 1 (at a jump: the value after it).
    pub fn y(&self, u: f64) -> f64 {
        let f = u - u.floor();
        match self.kind {
            WaveKind::Sine => (std::f64::consts::TAU * u).sin(),
            WaveKind::Cosine => (std::f64::consts::TAU * u).cos(),
            WaveKind::Triangle => 1.0 - 4.0 * (f - 0.5).abs(),
            WaveKind::InvTriangle => 4.0 * (f - 0.5).abs() - 1.0,
            WaveKind::Saw => 2.0 * f - 1.0,
            WaveKind::InvSaw => 1.0 - 2.0 * f,
            WaveKind::Pulse => {
                if f < self.width.clamp(0.01, 0.99) {
                    1.0
                } else {
                    -1.0
                }
            }
            WaveKind::Random => 2.0 * unit(self.seed, u.floor() as i64) - 1.0,
            WaveKind::Perlin => {
                let mut v = 0.0;
                let mut norm = 0.0;
                for o in 0..self.octaves.clamp(1, 6) {
                    let k = f64::from(1u32 << o);
                    v += perlin(self.seed.wrapping_add(u64::from(o)), u * k) / k;
                    norm += 1.0 / k;
                }
                (2.0 * v / norm).clamp(-1.0, 1.0)
            }
        }
    }

    /// The wave's value (a degree) at time `t` inside its box (after a jump there).
    #[cfg(test)]
    pub fn value_at(&self, t: f64) -> f64 {
        self.mid + self.amp * self.y(self.u_at(t))
    }

    /// Where in a cycle it bends or jumps (0…1): the corners of its straight pieces.
    fn events(&self) -> Vec<f64> {
        match self.kind {
            WaveKind::Triangle | WaveKind::InvTriangle => vec![0.0, 0.5],
            WaveKind::Saw | WaveKind::InvSaw | WaveKind::Random => vec![0.0],
            WaveKind::Pulse => vec![0.0, self.width.clamp(0.01, 0.99)],
            _ => Vec::new(),
        }
    }

    /// The points that draw it: corner anchors, finely sampled where it is smooth; two at the
    /// same time where it jumps.
    pub fn anchors(&self) -> Vec<Anchor> {
        let at = |t: f64, y: f64| Anchor::corner(Pt::new(t, self.mid + self.amp * tidy(y)));
        let (u0, u1) = (self.phase, self.phase + self.cycles);
        if self.kind.smooth() {
            let n = ((self.cycles * PER_CYCLE).ceil() as usize).clamp(8, MAX_POINTS);
            return (0..=n)
                .map(|i| {
                    let t = self.t0 + self.span() * i as f64 / n as f64;
                    at(t, self.y(self.u_at(t)))
                })
                .collect();
        }
        let eps = 1e-9;
        let mut out = vec![at(self.t0, self.y(u0))];
        let offsets = self.events();
        let mut k = u0.floor();
        while k <= u1 && out.len() < MAX_POINTS {
            for o in &offsets {
                let u = k + o;
                if u <= u0 + eps || u >= u1 - eps {
                    continue;
                }
                let t = self.t_of(u);
                let (before, after) = (self.y(u - eps), self.y(u + eps));
                out.push(at(t, before));
                if (after - before).abs() > 1e-6 {
                    out.push(at(t, after));
                }
            }
            k += 1.0;
        }
        out.push(at(self.t1, self.y(u1 - eps)));
        out
    }

    /// Moved by `dt` beats and `dd` degrees.
    pub fn shifted(&self, dt: f64, dd: f64) -> Wave {
        Wave { t0: self.t0 + dt, t1: self.t1 + dt, mid: self.mid + dd, ..*self }
    }

    /// Through the map `t' = a·t + e`, `d' = d·d + f` (no turning): the box stretched or
    /// mirrored in pitch, the cycles kept. None when time would run backwards.
    pub fn mapped(&self, a: f64, e: f64, d: f64, f: f64) -> Option<Wave> {
        if a <= 0.0 {
            return None;
        }
        Some(Wave { t0: a * self.t0 + e, t1: a * self.t1 + e, mid: d * self.mid + f, amp: d * self.amp, ..*self })
    }

    /// Where the frequency handle sits: the end of the first cycle (or the box's end), on the
    /// centre line.
    pub fn freq_handle(&self) -> Pt {
        Pt::new(self.t0 + self.period().min(self.span()), self.mid)
    }

    /// Where a pulse's width handle sits: the first cycle's fall, on the top line.
    pub fn width_handle(&self) -> Option<Pt> {
        (self.kind == WaveKind::Pulse).then(|| Pt::new(self.t0 + self.period().min(self.span()) * self.width.clamp(0.01, 0.99), self.mid + self.amp))
    }
}

/// `y` with values a hair from ±1 or 0 made exact.
fn tidy(y: f64) -> f64 {
    for v in [-1.0, 0.0, 1.0] {
        if (y - v).abs() < 1e-7 {
            return v;
        }
    }
    y
}

/// A number 0…1 for `k` in variation `seed` (splitmix64).
fn unit(seed: u64, k: i64) -> f64 {
    let mut z = seed ^ (k as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15);
    z = z.wrapping_add(0x9E37_79B9_7F4A_7C15);
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^= z >> 31;
    (z >> 11) as f64 / (1u64 << 53) as f64
}

/// One-dimensional gradient noise: 0 on whole numbers, about -0.5 … 0.5 between.
fn perlin(seed: u64, x: f64) -> f64 {
    let k = x.floor();
    let f = x - k;
    let g0 = 2.0 * unit(seed, k as i64) - 1.0;
    let g1 = 2.0 * unit(seed, k as i64 + 1) - 1.0;
    let fade = f * f * f * (f * (f * 6.0 - 15.0) + 10.0);
    let (a, b) = (g0 * f, g1 * (f - 1.0));
    a + (b - a) * fade
}

/// Cycle lengths the wheel and the frequency handle step through: a bar times a power of two,
/// from 32 a bar to one in 8 bars.
const STEP_MIN: i32 = -5;
const STEP_MAX: i32 = 3;

/// The step of the bar-based ladder nearest `period` (beats, `bar` beats a bar).
fn step_of(period: f64, bar: f64) -> i32 {
    (period.max(1e-9) / bar.max(1e-9)).log2().round().clamp(f64::from(STEP_MIN), f64::from(STEP_MAX)) as i32
}

/// `period` stepped `by` steps faster (positive: shorter cycles) on the bar-based ladder; a
/// period off the ladder goes to the nearest step first.
pub fn stepped_period(period: f64, bar: f64, by: i32) -> f64 {
    let here = step_of(period, bar);
    let on = (period / (bar * 2f64.powi(here)) - 1.0).abs() < 1e-6;
    let k = if on { here - by } else { here };
    bar * 2f64.powi(k.clamp(STEP_MIN, STEP_MAX))
}

/// The cycle length nearest `period` on the ladder.
pub fn ladder_period(period: f64, bar: f64) -> f64 {
    bar * 2f64.powi(step_of(period, bar))
}

/// "4 per bar · 8 cycles", "1 per 2 bars · 1½ cycles": a wave's frequency in words.
pub fn freq_label(w: &Wave, bar: f64) -> String {
    let r = w.period() / bar.max(1e-9);
    let rate = if (r - 1.0).abs() < 1e-6 {
        "1 per bar".to_string()
    } else if r > 1.0 {
        format!("1 per {} bars", count(r))
    } else {
        format!("{} per bar", count(1.0 / r))
    };
    format!("{rate} · {} {}", count(w.cycles), w.kind.unit())
}

/// A count in words: whole numbers, halves as ½, else two decimals.
fn count(x: f64) -> String {
    let whole = x.round();
    if (x - whole).abs() < 1e-6 {
        return format!("{whole:.0}");
    }
    let half = (x * 2.0).round() / 2.0;
    if (x - half).abs() < 1e-6 {
        return if half < 1.0 { "½".into() } else { format!("{:.0}½", half.floor()) };
    }
    format!("{x:.2}")
}

#[cfg(test)]
mod tests;
