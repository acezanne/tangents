//! A cymbal's modes: a round shallow shell with a free rim, arched, with a bell in its middle.
//!
//! **Flat first.** A round plate with a free rim has modes of `m` lines through its middle and `n`
//! circles round it, each of those with lines twice (turned by half a line). Across it they go as
//! `J_m(λr) + C·I_m(λr)`, with `λ` and `C` from the rim being free (no bending moment, no force: Kirchhoff's
//! conditions, see Leissa, *Vibration of Plates*, 1969). None of that hangs on size, stuff or thickness, so
//! it is worked out once ([`Table`]) and a place is read from it.
//!
//! **Then arched.** An arch has to be stretched before it bends: a mode with circles is lifted by the ring
//! frequency of the sphere it is a piece of, squares added (`ω² = ω_flat² + c²/R²`, Reissner's shallow
//! shell). A mode with lines only bends without being stretched, bell and all, and stays. The bell is a far
//! tighter arch, so it lifts a mode by the share of it that is in the bell, and never as far as
//! its next: a stiff middle can only hold it still there. That is an estimate (Rayleigh's), the
//! flat shapes kept: a real bell also changes the shapes round it.
//!
//! What moves the bell are the few modes with hardly any lines, far apart in pitch, so a strike there
//! pings where one on the bow washes. Nothing was made for that: it is where the shapes are large.
//!
//! Linear like everything here: the slow bloom of a hard hit (the low modes feeding the high ones) is not
//! in it.

use super::super::pop::model::POISSON;
use std::f64::consts::{PI, TAU};
use std::sync::LazyLock;

/// The highest `λ` worked out: more modes under it than a contraption may have.
const FAR: f64 = 80.0;
/// The Bessel functions' orders kept, and how finely they are.
const ORDERS: usize = 84;
const STEPS: usize = 20;
const ROWS: usize = FAR as usize * STEPS + 2;
/// The steps across the cymbal that its shapes are measured by.
const RADII: usize = 160;
/// The most shapes kept.
pub const SHAPES: usize = 1024;

/// How high its bow rises from the rim to the middle, and its bell over that, and how wide the bell is: shares
/// of its radius.
const BOW: f64 = 0.075;
const BELL: f64 = 0.115;
const BELL_WIDE: f64 = 0.24;
/// How far from the middle it is held.
const HELD_AT: f64 = 0.08;
/// A hammered cymbal is never quite round: the two of a pair are this far apart at the most (a share
/// of their frequency), so they beat.
const UNEVEN: f64 = 0.002;

/// Which of the table's shapes is a cymbal's lowest tone: two lines and no circle, after the motions as a whole.
pub const LOWEST: usize = 2;

/// How high it stands `r` (0 … 1) out from its middle, over its rim: a share of its radius.
pub fn rise(r: f32) -> f32 {
    let r = r.clamp(0.0, 1.0);
    // (A round top, its foot running out into the bow.)
    let bell = (1.0 - (r / BELL_WIDE as f32).powi(3)).max(0.0);
    BOW as f32 * (1.0 - r * r) + BELL as f32 * bell * bell
}

/// A place given by two shares of the square round it, on it: the middle 0, −1 … 1 each way. What is off
/// it in a corner is on its rim.
pub fn on_it(x: f32, y: f32) -> [f32; 2] {
    let (x, y) = (2.0 * x - 1.0, 2.0 * y - 1.0);
    let far = x.hypot(y).max(1.0);
    [x / far, y / far]
}

/// The modes with `lines` lines and `circles` circles: one of them without lines, else two.
#[derive(Clone, Copy, Debug)]
pub struct Shape {
    pub lines: usize,
    pub circles: usize,
    /// (0: a motion as a whole.)
    lambda: f64,
    /// That of the same lines and one more circle.
    next: f64,
    /// Its size, and how much of it is the rim's own.
    size: f32,
    rim: f32,
    /// The share of it that is in the bell, and how much it moves where the cymbal is held.
    bell: f64,
    held: f64,
}

/// A cymbal's numbers: its radius (m), `ω = bends · (λ / radius)²` flat, the speed of sound in it (m/s).
#[derive(Clone, Copy, Debug)]
pub struct Make {
    pub radius: f64,
    pub bends: f64,
    pub speed: f64,
}

impl Shape {
    /// Where it would ring flat, rad/s.
    pub fn flat(&self, c: &Make) -> f64 {
        c.bends * (self.lambda / c.radius).powi(2)
    }

    /// Where it rings, rad/s, as the two of a pair have it on average.
    pub fn omega(&self, c: &Make) -> f64 {
        if self.lambda == 0.0 {
            return 0.0;
        }
        let own = self.flat(c).powi(2);
        if self.circles == 0 {
            return own.sqrt();
        }
        let room = Shape { lambda: self.next, ..*self }.flat(c).powi(2) - own;
        // (A sphere's radius from a cap's height `h` and half width `w`: w² / 2h.)
        let arch = |high: f64, wide: f64| (c.speed * 2.0 * high / (wide * wide * c.radius)).powi(2);
        let (bow, bell) = ((1.0 - self.bell) * arch(BOW, 1.0), self.bell * arch(BELL, BELL_WIDE));
        (own + bow + bell * room / (bell + room).max(1e-12)).sqrt()
    }

    /// How far the first (or `second`) of the pair is from that.
    pub fn apart(&self, second: bool) -> f64 {
        if self.lines == 0 || self.lambda == 0.0 {
            return 1.0;
        }
        let some = (self.lines as f64 * 0.618_034 + self.circles as f64 * 0.414_214).fract();
        let by = 0.5 * UNEVEN * (0.3 + 0.7 * some);
        if second { 1.0 + by } else { 1.0 - by }
    }

    /// How far springs at its middle reach into it, as [`super::bodies::Mode::held`] has it, for a mass of 1.
    pub fn held(&self) -> f64 {
        self.held
    }
}

/// What every cymbal has in common.
pub struct Table {
    /// Low to high as they would be flat: an order that no size changes.
    pub shapes: Vec<Shape>,
    /// `J_m(x)` and `I_m(x)·e^−x`, every order at a step.
    j: Vec<f32>,
    i: Vec<f32>,
}

/// Worked out once, by whoever makes the first [`super::Machine`]: never where sound is made.
pub static TABLE: LazyLock<Table> = LazyLock::new(Table::new);

/// `J_m(x)` and `I_m(x)·e^−x` for the orders up to [`ORDERS`] (Miller's way: down from far above).
fn bessels(x: f64, j: &mut [f64; ORDERS], i: &mut [f64; ORDERS]) {
    (*j, *i) = ([0.0; ORDERS], [0.0; ORDERS]);
    if x < 1e-9 {
        (j[0], i[0]) = (1.0, 1.0);
        return;
    }
    let top = (ORDERS.max(x as usize) + 40) & !1;
    let ((mut ja, mut jb), (mut ia, mut ib)) = ((0.0f64, 1e-200f64), (0.0f64, 1e-200f64));
    let (mut all_j, mut all_i) = (0.0, 0.0);
    for m in (0..=top).rev() {
        // (`…b` is the order `m` now.)
        if m < ORDERS {
            (j[m], i[m]) = (jb, ib);
        }
        let twice = if m == 0 { 1.0 } else { 2.0 };
        all_i += twice * ib;
        if m % 2 == 0 {
            all_j += twice * jb;
        }
        let by = 2.0 * m as f64 / x;
        (ja, jb) = (jb, by * jb - ja);
        (ia, ib) = (ib, by * ib + ia);
        // (Kept within what a number can be.)
        if jb.abs() > 1e200 {
            (ja, jb, all_j) = (ja * 1e-200, jb * 1e-200, all_j * 1e-200);
            j.iter_mut().for_each(|v| *v *= 1e-200);
        }
        if ib > 1e200 {
            (ia, ib, all_i) = (ia * 1e-200, ib * 1e-200, all_i * 1e-200);
            i.iter_mut().for_each(|v| *v *= 1e-200);
        }
    }
    j.iter_mut().for_each(|v| *v /= all_j);
    i.iter_mut().for_each(|v| *v /= all_i);
}

/// The rim's two conditions at `λ` for `m` lines: the moment and the force of `J_m` and of `I_m`.
fn rim(m: usize, l: f64, j: &[f64; ORDERS], i: &[f64; ORDERS]) -> [f64; 4] {
    let (mm, free) = ((m * m) as f64, 1.0 - POISSON);
    let (jm, im) = (j[m], i[m]);
    // (λ times their slopes.)
    let (js, is) = (m as f64 * jm - l * j[m + 1], m as f64 * im + l * i[m + 1]);
    [
        (free * mm - l * l) * jm - free * js,
        (free * mm + l * l) * im - free * is,
        -l * l * js - free * mm * (js - jm),
        l * l * is - free * mm * (is - im),
    ]
}

fn off(at: [f64; 4]) -> f64 {
    at[0] * at[3] - at[1] * at[2]
}

impl Table {
    fn new() -> Table {
        let mut t = Table { shapes: Vec::new(), j: Vec::with_capacity(ROWS * ORDERS), i: Vec::with_capacity(ROWS * ORDERS) };
        let (mut j, mut i) = ([0.0; ORDERS], [0.0; ORDERS]);
        let mut was = [0.0f64; ORDERS];
        let mut roots: Vec<Vec<f64>> = vec![Vec::new(); ORDERS - 1];
        for row in 0..ROWS {
            let l = row as f64 / STEPS as f64;
            bessels(l, &mut j, &mut i);
            t.j.extend(j.iter().map(|v| *v as f32));
            t.i.extend(i.iter().map(|v| *v as f32));
            for (m, roots) in roots.iter_mut().enumerate() {
                // (There is none lower, and nothing to tell a sign by.)
                if l < 0.8 * m as f64 + 0.5 {
                    continue;
                }
                let now = off(rim(m, l, &j, &i));
                if was[m] * now < 0.0 {
                    roots.push(root(m, l - 1.0 / STEPS as f64, l, was[m]));
                }
                was[m] = now;
            }
        }
        for (m, roots) in roots.iter().enumerate() {
            // (Up or down as a whole, and the two tilts.)
            if m < 2 {
                t.shapes.push(Shape { lines: m, circles: 0, lambda: 0.0, next: roots[0], size: 1.0 + m as f32, rim: 0.0, bell: 0.0, held: 0.0 });
            }
            for (n, lambda) in roots.iter().enumerate() {
                bessels(*lambda, &mut j, &mut i);
                let at = rim(m, *lambda, &j, &i);
                let next = roots.get(n + 1).copied().unwrap_or(lambda + PI);
                let circles = n + usize::from(m < 2);
                t.shapes.push(Shape { lines: m, circles, lambda: *lambda, next, size: 1.0, rim: (-at[0] / at[1]) as f32, bell: 0.0, held: 0.0 });
            }
        }
        t.shapes.sort_by(|a, b| a.lambda.total_cmp(&b.lambda).then(a.lines.cmp(&b.lines)));
        t.shapes.truncate(SHAPES);
        for k in 0..t.shapes.len() {
            t.measure(k);
        }
        t
    }

    /// Brings shape `k` to a mean square of 1 over the cymbal, and says how much of it is in the bell.
    fn measure(&mut self, k: usize) {
        let s = self.shapes[k];
        let (mut all, mut bell) = (0.0, 0.0);
        for n in 0..RADII {
            let r = (n as f64 + 0.5) / RADII as f64;
            let v = f64::from(self.across(&s, r as f32)).powi(2) * 2.0 * r / RADII as f64;
            all += v;
            if r < BELL_WIDE {
                bell += v;
            }
        }
        let halves = if s.lines == 0 { 1.0 } else { 0.5 };
        let size = f64::from(s.size) / (halves * all).sqrt();
        let held = Shape { size: size as f32, ..s };
        let held = f64::from(self.across(&held, HELD_AT as f32)).powi(2) * halves;
        // (As four springs, as under a plate.)
        self.shapes[k] = Shape { size: size as f32, bell: bell / all, held: 4.0 * held, ..s };
    }

    /// How much `s` moves `r` (0 … 1) out from the middle, along one of its crests.
    pub fn across(&self, s: &Shape, r: f32) -> f32 {
        if s.lambda == 0.0 {
            return if s.lines == 0 { s.size } else { s.size * r };
        }
        let l = s.lambda as f32;
        let at = l * r * STEPS as f32;
        let (row, between) = ((at as usize).min(ROWS - 2), at.fract());
        let read = |of: &[f32]| {
            let k = row * ORDERS + s.lines;
            of[k] + between * (of[k + ORDERS] - of[k])
        };
        s.size * (read(&self.j) + s.rim * read(&self.i) * (l * (r - 1.0)).exp())
    }

    /// How much shape `k` moves the place `at` (see [`on_it`]), its first way round or its `second`.
    pub fn at(&self, k: usize, at: [f32; 2], second: bool) -> f32 {
        let Some(s) = self.shapes.get(k) else { return 0.0 };
        let (sin, cos) = (s.lines as f32 * at[1].atan2(at[0])).sin_cos();
        self.across(s, at[0].hypot(at[1]).min(1.0)) * if second { sin } else { cos }
    }

    /// Adds how much each of the first `n` shapes moves the place `at` (see [`on_it`]), `by` times: its
    /// first way round to `first`, its second to `second`.
    pub fn read(&self, at: [f32; 2], n: usize, by: f32, first: &mut [f32], second: &mut [f32]) {
        let r = at[0].hypot(at[1]).min(1.0);
        let turn = f64::from(at[1]).atan2(f64::from(at[0]));
        let ways: [[f32; 2]; ORDERS] = std::array::from_fn(|m| {
            let (sin, cos) = ((m as f64 * turn) % TAU).sin_cos();
            [cos as f32, sin as f32]
        });
        for ((s, a), b) in self.shapes.iter().zip(first).zip(second).take(n) {
            let much = by * self.across(s, r);
            let [cos, sin] = ways[s.lines];
            *a += much * cos;
            *b += much * sin;
        }
    }
}

/// Where the rim is free between `lo` and `hi`; `at_lo`: how far off it is at `lo`.
fn root(m: usize, mut lo: f64, mut hi: f64, at_lo: f64) -> f64 {
    let (mut j, mut i) = ([0.0; ORDERS], [0.0; ORDERS]);
    for _ in 0..24 {
        let mid = 0.5 * (lo + hi);
        bessels(mid, &mut j, &mut i);
        if off(rim(m, mid, &j, &i)) * at_lo > 0.0 { lo = mid } else { hi = mid }
    }
    0.5 * (lo + hi)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Leissa's values for a free round plate (a Poisson's ratio of 0.33 there, 0.3 here: a percent or two).
    #[test]
    fn flat_its_modes_are_a_free_round_plates() {
        let of = |lines: usize, circles: usize| TABLE.shapes.iter().find(|s| (s.lines, s.circles) == (lines, circles)).unwrap().lambda.powi(2);
        for (lines, circles, want) in [(2, 0, 5.253), (0, 1, 9.084), (3, 0, 12.23), (1, 1, 20.52), (4, 0, 21.6), (2, 1, 35.25), (0, 2, 38.55)] {
            let got = of(lines, circles);
            assert!((got / want - 1.0).abs() < 0.03, "{lines} lines, {circles} circles: {got} for {want}");
        }
    }

    /// Any two shapes of as many lines are square to each other, each of mean square 1; and there are as many
    /// under a pitch as a plate of its area has (Weyl).
    #[test]
    fn its_shapes_are_square_to_each_other_and_none_is_missing() {
        let t = &*TABLE;
        let over = |a: &Shape, b: &Shape| {
            let n = 2000;
            let sum: f32 = (0..n).map(|k| (k as f32 + 0.5) / n as f32).map(|r| t.across(a, r) * t.across(b, r) * 2.0 * r / n as f32).sum();
            sum * if a.lines == 0 { 1.0 } else { 0.5 }
        };
        for lines in [0, 1, 2, 7, 30] {
            let some: Vec<&Shape> = t.shapes.iter().filter(|s| s.lines == lines).take(6).collect();
            for (i, a) in some.iter().enumerate() {
                for (k, b) in some.iter().enumerate() {
                    let want = if i == k { 1.0 } else { 0.0 };
                    assert!((over(a, b) - want).abs() < 0.03, "{lines} lines, {i} and {k}: {}", over(a, b));
                }
            }
        }
        let modes = |to: f64| t.shapes.iter().filter(|s| s.lambda < to).map(|s| if s.lines == 0 { 1 } else { 2 }).sum::<usize>() as f64;
        for to in [20.0, 50.0, 79.0] {
            // (A free rim adds about `λ / 2` and a little.)
            let want = to * to / 4.0 + 0.55 * to;
            assert!((modes(to) / want - 1.0).abs() < 0.08, "{} under {to}, about {want}", modes(to));
        }
        assert!(modes(FAR) as usize >= super::super::DETAIL_MAX && t.shapes.len() < SHAPES);
    }
}
