//! A cymbal's modes: a round shallow shell with a free rim, arched, with a bell in its middle.
//!
//! **Flat first.** A round plate with a free rim has modes of `m` lines through its middle and `n`
//! circles round it, each of those with lines twice (turned by half a line). Across it they go as
//! `J_m(λr) + C·I_m(λr)`, with `λ` and `C` from the rim being free (no bending moment, no force: Kirchhoff's
//! conditions, see Leissa, *Vibration of Plates*, 1969). None of that hangs on size, stuff or thickness, so
//! it is worked out once ([`Table`]) and a place is read from it.
//!
//! **Then formed.** An arch has to be stretched before it bends, which lifts the modes with circles; a thin rim
//! bends and moves more than a thick middle. Both mix these shapes with each other: [`super::formed`] says how,
//! from what is kept of each shape here ([`Table::fields`]).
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
/// The most shapes kept.
pub const SHAPES: usize = 1024;

/// How far from the middle it is held.
pub const HELD_AT: f64 = 0.08;
/// The most shapes with as many lines, and the places from middle to rim that they are integrated by.
pub const PER: usize = 27;
pub const NODES: usize = 112;

/// Which of the table's shapes is a cymbal's lowest tone: two lines and no circle, after the motions as a whole.
pub const LOWEST: usize = 2;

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
    pub lambda: f64,
    /// Its size, and how much of it is the rim's own.
    size: f32,
    rim: f32,
    /// How much it moves the rim, along a crest.
    pub rims: f32,
}

impl Shape {
    /// How far the first (or `second`) of the pair is from where the two ring on average, `uneven` at the most
    /// between them.
    pub fn apart(&self, second: bool, uneven: f64) -> f64 {
        if self.lines == 0 || self.lambda == 0.0 {
            return 1.0;
        }
        let some = (self.lines as f64 * 0.618_034 + self.circles as f64 * 0.414_214).fract();
        let by = 0.5 * uneven * (0.3 + 0.7 * some);
        if second { 1.0 + by } else { 1.0 - by }
    }
}

/// What every cymbal has in common.
pub struct Table {
    /// Low to high as they would be flat: an order that no size changes.
    pub shapes: Vec<Shape>,
    /// The numbers of those with 0, 1, 2 … lines, fewest circles first.
    pub of: Vec<Vec<u16>>,
    /// The places they are integrated by: how far out, and how much each counts (Gauss's).
    pub nodes: [[f64; 2]; NODES],
    /// Each shape at the nodes: how far it moves; how it bends outwards, round, and askew; those three of the
    /// stress that goes with it (the shape times `(1 − r²)²`, so that nothing pulls at the rim), and the stress.
    pub fields: Vec<[[f32; NODES]; 8]>,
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
        let mut t = Table {
            shapes: Vec::new(),
            of: Vec::new(),
            nodes: nodes(),
            fields: Vec::new(),
            j: Vec::with_capacity(ROWS * ORDERS),
            i: Vec::with_capacity(ROWS * ORDERS),
        };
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
                t.shapes.push(Shape { lines: m, circles: 0, lambda: 0.0, size: 1.0 + m as f32, rim: 0.0, rims: 0.0 });
            }
            for (n, lambda) in roots.iter().enumerate() {
                bessels(*lambda, &mut j, &mut i);
                let at = rim(m, *lambda, &j, &i);
                let circles = n + usize::from(m < 2);
                t.shapes.push(Shape { lines: m, circles, lambda: *lambda, size: 1.0, rim: (-at[0] / at[1]) as f32, rims: 0.0 });
            }
        }
        t.shapes.sort_by(|a, b| a.lambda.total_cmp(&b.lambda).then(a.lines.cmp(&b.lines)));
        t.shapes.truncate(SHAPES);
        for k in 0..t.shapes.len() {
            t.measure(k);
            let fields = t.fields_of(&t.shapes[k]);
            t.fields.push(fields);
        }
        let most = t.shapes.iter().map(|s| s.lines).max().unwrap_or(0);
        // (By `λ`, and so by their circles.)
        let with = |lines: usize| t.shapes.iter().enumerate().filter(|(_, s)| s.lines == lines).map(|(i, _)| i as u16).take(PER).collect();
        t.of = (0..=most).map(with).collect();
        t
    }

    /// Brings shape `k` to a mean square of 1 over the cymbal.
    fn measure(&mut self, k: usize) {
        let s = self.shapes[k];
        let all: f64 = self.nodes.iter().map(|[r, w]| f64::from(self.across(&s, *r as f32)).powi(2) * 2.0 * r * w).sum();
        let halves = if s.lines == 0 { 1.0 } else { 0.5 };
        let size = (f64::from(s.size) / (halves * all).sqrt()) as f32;
        self.shapes[k] = Shape { size, rims: self.across(&Shape { size, ..s }, 1.0), ..s };
    }

    /// `J_m` and `J_m+1` at `x`, and `I_m·e^−x` and `I_m+1·e^−x`: as near as the table's numbers go (cubics between
    /// its steps, the slopes known).
    fn bessels(&self, m: usize, x: f64) -> [f64; 4] {
        let at = x * STEPS as f64;
        let row = (at as usize).min(ROWS - 2);
        let u = at - row as f64;
        let read = |of: &[f32], m: usize, sign: f64| {
            let end = |row: usize| {
                let get = |m: usize| f64::from(of[row * ORDERS + m]);
                let slope = if m == 0 { sign * get(1) } else { 0.5 * (get(m - 1) + sign * get(m + 1)) };
                // (`I`'s has the e^−x in it.)
                (get(m), (slope - if sign > 0.0 { get(m) } else { 0.0 }) / STEPS as f64)
            };
            let ((a, da), (b, db)) = (end(row), end(row + 1));
            let (c, d) = (3.0 * (b - a) - 2.0 * da - db, 2.0 * (a - b) + da + db);
            a + u * (da + u * (c + u * d))
        };
        [read(&self.j, m, -1.0), read(&self.j, m + 1, -1.0), read(&self.i, m, 1.0), read(&self.i, m + 1, 1.0)]
    }

    /// See [`Table::fields`].
    fn fields_of(&self, s: &Shape) -> [[f32; NODES]; 8] {
        let mut out = [[0.0; NODES]; 8];
        let (m, l) = (s.lines as f64, s.lambda);
        for (x, [r, _]) in self.nodes.iter().enumerate() {
            let r = *r;
            // (Itself, its slope and how that changes, outwards.)
            let (w, d, dd) = if l == 0.0 {
                if s.lines == 0 { (1.0, 0.0, 0.0) } else { (r, 1.0, 0.0) }
            } else {
                let z = l * r;
                let [j, jj, i, ii] = self.bessels(s.lines, z);
                let much = f64::from(s.rim) * (z - l).exp();
                let (jd, id) = (m / z * j - jj, m / z * i + ii);
                let (jdd, idd) = (-jd / z - (1.0 - m * m / (z * z)) * j, -id / z + (1.0 + m * m / (z * z)) * i);
                (j + much * i, l * (jd + much * id), l * l * (jdd + much * idd))
            };
            let bends = |w: f64, d: f64, dd: f64| [dd, d / r - m * m * w / (r * r), m * d / r - m * w / (r * r)];
            let (g, h) = (1.0 - r * r, -4.0 * r);
            let (f, fd) = (g * g * w, g * g * d + h * g * w);
            let fdd = g * g * dd + 2.0 * h * g * d + (8.0 * r * r - 4.0 * g) * w;
            let ([a, b, c], [fa, fb, fc]) = (bends(w, d, dd), bends(f, fd, fdd));
            for (out, v) in out.iter_mut().zip([w, a, b, c, fa, fb, fc, f]) {
                out[x] = (f64::from(s.size) * v) as f32;
            }
        }
        out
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

    /// `J_m(x)`, `x` no farther than the table goes.
    pub(super) fn wave(&self, m: usize, x: f32) -> f32 {
        let at = x * STEPS as f32;
        let (row, between) = ((at as usize).min(ROWS - 2), at.fract());
        let k = row * ORDERS + m;
        self.j[k] + between * (self.j[k + ORDERS] - self.j[k])
    }

    /// How much shape `k` moves the place `at` (see [`on_it`]), its first way round or its `second`.
    pub fn at(&self, k: usize, at: [f32; 2], second: bool) -> f32 {
        let Some(s) = self.shapes.get(k) else { return 0.0 };
        let (sin, cos) = (s.lines as f32 * at[1].atan2(at[0])).sin_cos();
        self.across(s, at[0].hypot(at[1]).min(1.0)) * if second { sin } else { cos }
    }

    /// Adds how much each shape moves the place `at` (see [`on_it`]), `by` times: its
    /// first way round to `first`, its second to `second`.
    pub fn read(&self, at: [f32; 2], by: f32, first: &mut [f32], second: &mut [f32]) {
        let r = at[0].hypot(at[1]).min(1.0);
        let turn = f64::from(at[1]).atan2(f64::from(at[0]));
        let ways: [[f32; 2]; ORDERS] = std::array::from_fn(|m| {
            let (sin, cos) = ((m as f64 * turn) % TAU).sin_cos();
            [cos as f32, sin as f32]
        });
        for ((s, a), b) in self.shapes.iter().zip(first).zip(second) {
            let much = by * self.across(s, r);
            let [cos, sin] = ways[s.lines];
            *a += much * cos;
            *b += much * sin;
        }
    }
}

/// The nodes between 0 and 1 by which a smooth curve is integrated best: the zeros of Legendre's polynomial.
fn nodes() -> [[f64; 2]; NODES] {
    let n = NODES as f64;
    std::array::from_fn(|k| {
        let mut x = -(PI * (k as f64 + 0.75) / (n + 0.5)).cos();
        let mut slope = 1.0;
        for _ in 0..6 {
            let (mut a, mut b) = (1.0, x);
            for m in 2..=NODES {
                let m = m as f64;
                (a, b) = (b, ((2.0 * m - 1.0) * x * b - (m - 1.0) * a) / m);
            }
            slope = n * (x * b - a) / (x * x - 1.0);
            x -= b / slope;
        }
        [0.5 * (1.0 + x), 1.0 / ((1.0 - x * x) * slope * slope)]
    })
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
