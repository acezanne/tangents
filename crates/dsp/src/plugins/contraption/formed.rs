//! How a cymbal is formed from its middle to its rim, and what that makes of its modes.
//!
//! [`Formed`] says how high it stands and how thick it is at every distance from its middle. The table's
//! shapes ([`super::cymbal`]) are those of a flat, even plate; an arch and a thinner rim mix them, each only
//! with those of as many lines. How much is an eigenvalue problem for each number of lines (Rayleigh and
//! Ritz's way): what bending costs (`D·(…)²`, `D` going with the thickness cubed), what stretching
//! costs an arch that is bent (Marguerre's shallow shell, the stress in the sheet given by Airy's function,
//! nothing pulling at the rim), and what moves (the thickness). Nothing in it asks what the two curves look
//! like.
//!
//! What a mode gives to the air it loses: how much that is ([`Solver::sent`]) is found from the same shapes, by how
//! their crests add up in every direction. Those that move as one, as round the bell, send the most and are gone
//! first; those of many lines push the air from crest to crest and ring on.
//!
//! All of it takes some milliseconds, far too long for one go where sound is made. So a [`Solver`] does a
//! little of it at every step, and goes over evenly from what it had to what it found.

use super::super::pop::model::POISSON;
use super::cymbal::{HELD_AT, NODES, PER, TABLE, Table};
use super::mics::{over, small};
use std::sync::LazyLock;

/// How far out the points of the curves are at first: closer together where a bell bends.
pub const STATIONS: [f32; POINTS] = [0.0, 0.1, 0.18, 0.26, 0.38, 0.55, 0.72, 0.87, 1.0];
pub const POINTS: usize = 9;

/// Two points are at least this far from each other.
pub const APART: f32 = 0.02;

/// A cymbal's form: three curves from its middle to its rim, each by its values at the same points.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Formed {
    /// How far out the points are: the first is the middle, the last the rim, whatever is said of them.
    pub out: [f32; POINTS],
    /// How high it stands, hundredths of its radius. (Where its zero is says nothing.)
    pub shape: [f32; POINTS],
    /// How thick it is: shares of the body's thickness.
    pub thick: [f32; POINTS],
    /// How far over the shape's line the middle of the metal is, in thicknesses too: at 0 as much is over the
    /// line as under it.
    pub offset: [f32; POINTS],
    /// A hammered cymbal is never quite round: the two modes of a pair are this far apart at the most
    /// (hundredths of their frequency), so they beat.
    pub uneven: f32,
}

impl Formed {
    /// A bell a quarter as wide as it is, a low bow, and a rim near half as thick as its middle.
    pub const USUAL: Formed = Formed {
        out: STATIONS,
        shape: [19.0, 17.3, 11.1, 7.0, 6.4, 5.2, 3.6, 1.8, 0.0],
        thick: [1.25, 1.25, 1.25, 1.2, 1.1, 1.0, 0.9, 0.8, 0.7],
        offset: [0.0; POINTS],
        uneven: 0.2,
    };

    /// The shape's, the thickness' and the offset's.
    pub fn curves(&self) -> (Curve, Curve, Curve) {
        (Curve::of(&self.out, &self.shape), Curve::of(&self.out, &self.thick), Curve::of(&self.out, &self.offset))
    }

    /// One `share` (0 … 1) of the way from `self` to `to`.
    pub(super) fn towards(&self, to: &Formed, share: f32) -> Formed {
        let go = |a: f32, b: f32| if share >= 1.0 { b } else { a + (b - a) * share };
        let all = |a: &[f32; POINTS], b: &[f32; POINTS]| std::array::from_fn(|i| go(a[i], b[i]));
        Formed {
            out: all(&self.out, &to.out),
            shape: all(&self.shape, &to.shape),
            thick: all(&self.thick, &to.thick),
            offset: all(&self.offset, &to.offset),
            uneven: go(self.uneven, to.uneven),
        }
    }
}

/// `out` in order: none nearer than [`APART`] to the next, whatever drives them.
pub fn in_order(out: &[f32; POINTS]) -> [f32; POINTS] {
    let (mut r, last) = (*out, POINTS - 1);
    (r[0], r[last]) = (0.0, 1.0);
    for i in 1..last {
        r[i] = r[i].max(r[i - 1] + APART).min(1.0 - APART * (last - i) as f32);
    }
    r
}

/// The smoothest line through the values at a form's points (a cubic spline): level in the middle, where it goes
/// on into its own mirror image, and straight at the rim.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Curve {
    out: [f64; POINTS],
    at: [f64; POINTS],
    bends: [f64; POINTS],
}

impl Curve {
    pub fn of(out: &[f32; POINTS], points: &[f32; POINTS]) -> Curve {
        let (at, r) = (points.map(f64::from), in_order(out).map(f64::from));
        let slope = |i: usize| (at[i + 1] - at[i]) / (r[i + 1] - r[i]);
        // (Each point's bend from its neighbours', down the line and back up.)
        let (mut by, mut bends) = ([0.0; POINTS], [0.0; POINTS]);
        by[0] = 0.5;
        bends[0] = 3.0 * slope(0) / r[1];
        for i in 1..POINTS - 1 {
            let (a, b) = (r[i] - r[i - 1], r[i + 1] - r[i]);
            let all = 2.0 * (a + b) - a * by[i - 1];
            by[i] = b / all;
            bends[i] = (6.0 * (slope(i) - slope(i - 1)) - a * bends[i - 1]) / all;
        }
        bends[POINTS - 1] = 0.0;
        for i in (0..POINTS - 1).rev() {
            bends[i] -= by[i] * bends[i + 1];
        }
        Curve { out: r, at, bends }
    }

    /// Its value `r` (0 … 1) out, its slope and how that changes.
    pub fn read(&self, r: f64) -> [f64; 3] {
        let i = (1..POINTS - 1).find(|i| r < self.out[*i]).unwrap_or(POINTS - 1) - 1;
        let (from, to) = (self.out[i], self.out[i + 1]);
        let wide = to - from;
        let (a, b) = ((to - r) / wide, (r - from) / wide);
        let (ya, yb, ba, bb) = (self.at[i], self.at[i + 1], self.bends[i], self.bends[i + 1]);
        [
            a * ya + b * yb + ((a * a * a - a) * ba + (b * b * b - b) * bb) * wide * wide / 6.0,
            (yb - ya) / wide + ((3.0 * b * b - 1.0) * bb - (3.0 * a * a - 1.0) * ba) * wide / 6.0,
            a * ba + b * bb,
        ]
    }

    pub fn value(&self, r: f32) -> f32 {
        self.read(f64::from(r.clamp(0.0, 1.0)))[0] as f32
    }
}

/// The least a cymbal is as thick as anywhere, shares of its thickness.
pub const THINNEST: f64 = 0.05;

/// What is solved for: the form, the thickness over the radius, and how far up (`λ`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Ask {
    pub formed: Formed,
    pub thin: f64,
    pub to: f64,
    /// How many times as fast as in air sound runs in it.
    pub swift: f64,
}

/// What each of the table's shapes has become.
#[derive(Clone)]
struct Found {
    /// What bending and stretching hold it with: it rings at `c/R · √(thin² · bent + stretched)`.
    holds: Vec<[f64; 2]>,
    /// How much of each of the shapes with as many lines is in it.
    mix: Vec<[f32; PER]>,
    /// How far springs at its middle reach into it, for a mass of 1.
    held: Vec<f64>,
    /// How much of itself it sends into the air: 1 as a wall that moves as one does, each side of it.
    sent: Vec<f32>,
}

/// The curves at the table's nodes, each times the node's weight where it is integrated.
#[derive(Clone)]
struct Curves {
    /// What moves, what bends, what gives in the sheet.
    mass: [f32; NODES],
    bend: [f32; NODES],
    give: [f32; NODES],
    /// The arch's slope over the distance, and its bend, both weighted.
    about: [f32; NODES],
    along: [f32; NODES],
}

type Square = [[f64; PER]; PER];

/// Room to work in.
#[derive(Clone)]
struct Room {
    k: Square,
    m: Square,
    s: Square,
    /// What stretches, by what it stretches with: `s⁻½ G`.
    g: Square,
    v: Square,
}

/// How many steps a whole solution is spread over at least, and the work of one of them.
const SHARE: usize = 1100;

/// From so many of the air's waves in a turn round the rim on, a shape sends as a wall does.
const MOST_WAVES: f64 = 70.0;
/// The most a shape sends, of what a wall does.
const SENT_MOST: f32 = 2.0;

/// See the module's text.
#[derive(Clone)]
pub struct Solver {
    asked: Ask,
    /// What `now` is the answer to, and what is being solved.
    solved: Ask,
    doing: Option<Ask>,
    /// The number of lines that is next, and the steps taken so far.
    lines: usize,
    steps: usize,
    curves: Curves,
    room: Box<Room>,
    now: Found,
    next: Found,
    /// What holds each shape as it is shown, and the steps left until that is `now`'s.
    shown: Vec<[f64; 2]>,
    left: usize,
    /// Another number whenever the shapes are others.
    turn: u32,
}

/// A usual one, solved once: what every solver starts from.
static FIRST: LazyLock<Solver> = LazyLock::new(|| {
    let n = TABLE.shapes.len();
    let found = Found { holds: vec![[0.0; 2]; n], mix: vec![[0.0; PER]; n], held: vec![0.0; n], sent: vec![0.0; n] };
    let ask = Ask { formed: Formed::USUAL, thin: 0.005, to: f64::MAX, swift: 10.0 };
    let none = [0.0; NODES];
    let square = [[0.0; PER]; PER];
    let mut s = Solver {
        asked: ask,
        solved: Ask { thin: 0.0, ..ask },
        doing: None,
        lines: 0,
        steps: 0,
        curves: Curves { mass: none, bend: none, give: none, about: none, along: none },
        room: Box::new(Room { k: square, m: square, s: square, g: square, v: square }),
        shown: found.holds.clone(),
        now: found.clone(),
        next: found,
        left: 0,
        turn: 0,
    };
    s.finish();
    s
});

impl Default for Solver {
    fn default() -> Self {
        FIRST.clone()
    }
}

impl Solver {
    /// Has it solve `ask` in the steps to come.
    pub fn ask(&mut self, ask: Ask) {
        self.asked = ask;
    }

    /// Whether there is anything left to do.
    pub fn busy(&self) -> bool {
        self.left > 0 || self.doing.is_some() || self.asked != self.solved
    }

    /// Solves what was asked at once: not where sound is made.
    pub fn finish(&mut self) {
        while self.doing.is_some() || self.asked != self.solved {
            self.work();
        }
        self.shown.copy_from_slice(&self.now.holds);
        self.left = 0;
    }

    /// A step nearer.
    pub fn step(&mut self) {
        if self.left > 0 {
            let share = 1.0 / self.left as f64;
            for (at, to) in self.shown.iter_mut().zip(&self.now.holds) {
                at[0] += (to[0] - at[0]) * share;
                at[1] += (to[1] - at[1]) * share;
            }
            self.left -= 1;
        }
        self.work();
    }

    pub fn turn(&self) -> u32 {
        self.turn
    }

    /// Where shape `i` rings (rad/s) in a cymbal as thin as `thin`, sound running `speed` of its radii a second.
    pub fn omega(&self, i: usize, thin: f64, speed: f64) -> f64 {
        self.shown.get(i).map_or(0.0, |h| speed * (thin * thin * h[0] + h[1]).max(0.0).sqrt())
    }

    /// How far springs at its middle reach into shape `i`, for a mass of 1.
    pub fn held(&self, i: usize) -> f64 {
        self.now.held.get(i).copied().unwrap_or(0.0)
    }

    /// How much of itself shape `i` sends into the air: 1 as a wall that moves as one does, each side of it.
    pub fn sent(&self, i: usize) -> f64 {
        self.now.sent.get(i).copied().map_or(0.0, f64::from)
    }

    /// Makes of how much the table's shapes move a place how much this cymbal's do.
    pub fn mix(&self, of: &mut [f32]) {
        for ids in &TABLE.of {
            let mut was = [0.0f32; PER];
            for (w, i) in was.iter_mut().zip(ids) {
                *w = of[usize::from(*i)];
            }
            for i in ids {
                let i = usize::from(*i);
                of[i] = self.now.mix[i].iter().zip(&was).map(|(a, b)| a * b).sum();
            }
        }
    }

    /// How much shape `i` moves the place `at`.
    pub fn at(&self, i: usize, at: [f32; 2], second: bool) -> f32 {
        let Some(ids) = TABLE.shapes.get(i).and_then(|s| TABLE.of.get(s.lines)) else { return 0.0 };
        self.now.mix[i].iter().zip(ids).map(|(much, k)| much * TABLE.at(usize::from(*k), at, second)).sum()
    }

    /// Shape `i` at as many places out from the middle as `table` has every one of the table's shapes.
    pub fn over<const R: usize>(&self, i: usize, table: &[[f32; R]], out: &mut [f32; R]) {
        let Some(ids) = TABLE.shapes.get(i).and_then(|s| TABLE.of.get(s.lines)) else { return };
        for (much, across) in self.now.mix[i].iter().zip(ids).filter_map(|(much, k)| Some((much, table.get(usize::from(*k))?))) {
            out.iter_mut().zip(across).for_each(|(o, a)| *o += much * a);
        }
    }

    fn work(&mut self) {
        let t = &*TABLE;
        let ask = match self.doing {
            Some(ask) => ask,
            None if self.asked != self.solved => {
                self.doing = Some(self.asked);
                (self.lines, self.steps) = (0, 0);
                self.curves = curves(&self.asked.formed, self.asked.thin, t);
                self.asked
            }
            None => return,
        };
        self.steps += 1;
        let mut done = 0;
        while done < SHARE && self.lines < t.of.len() {
            done += self.solve(t, self.lines, &ask);
            self.lines += 1;
        }
        if self.lines == t.of.len() {
            self.doing = None;
            self.solved = ask;
            std::mem::swap(&mut self.now, &mut self.next);
            self.left = self.steps;
            self.turn = self.turn.wrapping_add(1);
        }
    }

    /// The shapes with `lines` lines. Says how much work it was.
    fn solve(&mut self, t: &Table, lines: usize, ask: &Ask) -> usize {
        let ids = &t.of[lines];
        // (Those further up are left as they are flat.)
        let n = ids.iter().take_while(|i| t.shapes[usize::from(**i)].lambda <= ask.to).count();
        let stiff = 1.0 / (12.0 * (1.0 - POISSON * POISSON));
        for (k, i) in ids.iter().enumerate().skip(n) {
            let i = usize::from(*i);
            self.next.holds[i] = [stiff * t.shapes[i].lambda.powi(4), 0.0];
            self.next.mix[i] = std::array::from_fn(|j| f32::from(u8::from(j == k)));
        }
        let (c, r) = (&self.curves, &mut *self.room);
        let p = POISSON as f32;
        for a in 0..n {
            let fa = &t.fields[usize::from(ids[a])];
            // (Each times its weight, so that what is left is a product.)
            let mut by = [[0.0f32; NODES]; 7];
            for x in 0..NODES {
                let [w, l, q, o, fl, fq, fo] = std::array::from_fn(|f| fa[f][x]);
                by[0][x] = c.mass[x] * w;
                by[1][x] = c.bend[x] * (l + p * q);
                by[2][x] = c.bend[x] * (q + p * l);
                by[3][x] = c.bend[x] * 2.0 * (1.0 - p) * o;
                by[4][x] = c.give[x] * (fl - p * fq);
                by[5][x] = c.give[x] * (fq - p * fl);
                by[6][x] = c.give[x] * 2.0 * (1.0 + p) * fo;
            }
            let mut pull = [0.0f32; NODES];
            for x in 0..NODES {
                pull[x] = c.about[x] * fa[1][x] + c.along[x] * fa[2][x];
            }
            for b in 0..n {
                let fb = &t.fields[usize::from(ids[b])];
                // (The stress of `b`, by what the arch makes of `a`.)
                r.g[b][a] = f64::from(dot(&pull, &fb[7]));
                if b > a {
                    continue;
                }
                r.m[a][b] = f64::from(dot(&by[0], &fb[0]));
                r.k[a][b] = stiff * ask.thin * ask.thin * f64::from(dot(&by[1], &fb[1]) + dot(&by[2], &fb[2]) + dot(&by[3], &fb[3]));
                r.s[a][b] = f64::from(dot(&by[4], &fb[4]) + dot(&by[5], &fb[5]) + dot(&by[6], &fb[6]));
            }
        }
        // What stretching adds: `Gᵀ S⁻¹ G`.
        root(&mut r.s, n);
        under(&r.s, &mut r.g, n);
        for a in 0..n {
            for b in 0..=a {
                r.k[a][b] += (0..n).map(|j| r.g[j][a] * r.g[j][b]).sum::<f64>();
                r.k[b][a] = r.k[a][b];
            }
        }
        // `K v = ω² M v`, made `A u = ω² u` with `A = L⁻¹ K L⁻ᵀ`, `v = L⁻ᵀ u`.
        root(&mut r.m, n);
        under(&r.m, &mut r.k, n);
        turn_over(&mut r.k, n);
        under(&r.m, &mut r.k, n);
        let turns = spin(&mut r.k, &mut r.v, n);
        let mut order: [usize; PER] = std::array::from_fn(|k| k);
        order[..n].sort_by(|a, b| r.k[*a][*a].total_cmp(&r.k[*b][*b]));
        for (k, from) in order[..n].iter().enumerate() {
            let mut v: [f64; PER] = std::array::from_fn(|j| if j < n { r.v[j][*from] } else { 0.0 });
            for j in (0..n).rev() {
                v[j] = (v[j] - (j + 1..n).map(|l| r.m[l][j] * v[l]).sum::<f64>()) / r.m[j][j];
            }
            let i = usize::from(ids[k]);
            // (Which way up it is says nothing: as it was last, or a jump would be heard.)
            let was: f64 = self.now.mix[i].iter().zip(&v).map(|(a, b)| f64::from(*a) * b).sum();
            let rim: f64 = v.iter().zip(ids).map(|(v, i)| v * f64::from(t.shapes[usize::from(*i)].rims)).sum();
            if if was == 0.0 { rim } else { was } < 0.0 {
                v.iter_mut().for_each(|v| *v = -*v);
            }
            let stretched: f64 = (0..n).map(|j| (0..n).map(|l| r.g[j][l] * v[l]).sum::<f64>().powi(2)).sum();
            let whole = r.k[*from][*from].max(stretched);
            // (A motion as a whole is held by nothing.)
            let moves = k == 0 && lines < 2;
            self.next.holds[i] = if moves { [0.0; 2] } else { [(whole - stretched) / (ask.thin * ask.thin), stretched] };
            self.next.mix[i] = v.map(|v| v as f32);
        }
        // (As four springs, as under a plate.)
        let halves = if lines == 0 { 1.0 } else { 0.5 };
        let near: [f32; PER] = std::array::from_fn(|j| ids.get(j).map_or(0.0, |i| t.across(&t.shapes[usize::from(*i)], HELD_AT as f32)));
        for i in ids {
            let i = usize::from(*i);
            self.next.held[i] = 4.0 * halves * f64::from(dot_any(&self.next.mix[i], &near)).powi(2);
        }
        let heard: usize = (0..ids.len()).map(|k| self.send(t, lines, k, ask)).sum();
        n * n + n * turns / 24 + 3 * heard + 8
    }

    /// How much the shape `k` of those with `lines` lines sends into the air. Says how many directions it took.
    fn send(&mut self, t: &Table, lines: usize, k: usize, ask: &Ask) -> usize {
        let i = usize::from(t.of[lines][k]);
        let [bent, stretched] = self.next.holds[i];
        // (Radii the crests of the air's waves are apart, in their way.)
        let far = ask.swift * (ask.thin * ask.thin * bent + stretched).max(0.0).sqrt();
        self.next.sent[i] = 0.0;
        // (Its crests are closer together than the air's: nothing of them gets away.)
        if far <= 0.0 || lines as f64 > far + 3.0 {
            return 0;
        }
        if far > MOST_WAVES {
            self.next.sent[i] = 1.0;
            return 0;
        }
        let mut moves = [0.0f32; NODES];
        for (much, j) in self.next.mix[i].iter().zip(&t.of[lines]).filter(|(much, _)| much.abs() > 1e-3) {
            moves.iter_mut().zip(&t.fields[usize::from(*j)][0]).for_each(|(o, w)| *o += much * w);
        }
        moves.iter_mut().zip(&t.nodes).for_each(|(o, [r, w])| *o *= (r * w) as f32);
        let ways = 6 + (0.3 * far) as usize;
        let all: f32 = (0..ways)
            .map(|n| {
                let up = (n as f32 + 0.5) / ways as f32;
                let along = far as f32 * (1.0 - up * up).sqrt();
                let sum: f32 = moves.iter().zip(&t.nodes).map(|(o, [r, _])| o * t.wave(lines, along * *r as f32)).sum();
                (over(up) * sum).powi(2)
            })
            .sum();
        let halves = if lines == 0 { 1.0 } else { 0.5 };
        let all = 2.0 * (far as f32).powi(2) * halves * all / ways as f32;
        self.next.sent[i] = (small(far as f32).powi(2) * all).min(SENT_MOST);
        ways
    }
}

/// The form at the nodes, as thick as `thin` over its radius.
fn curves(f: &Formed, thin: f64, t: &Table) -> Curves {
    let (shape, thick, offset) = f.curves();
    let none = [0.0; NODES];
    let mut c = Curves { mass: none, bend: none, give: none, about: none, along: none };
    for (x, [r, w]) in t.nodes.iter().enumerate() {
        let w = 2.0 * r * w;
        let h = thick.read(*r)[0].max(THINNEST);
        let ([_, d, dd], [_, od, odd]) = (shape.read(*r), offset.read(*r));
        c.mass[x] = (w * h) as f32;
        c.bend[x] = (w * h.powi(3)) as f32;
        c.give[x] = (w / h) as f32;
        c.about[x] = (w * (0.01 * d + thin * od) / r) as f32;
        c.along[x] = (w * (0.01 * dd + thin * odd)) as f32;
    }
    c
}

/// (In lanes of eight, which the compiler makes one instruction or two of.)
#[inline]
fn dot(a: &[f32; NODES], b: &[f32; NODES]) -> f32 {
    let mut sum = [0.0f32; 8];
    for (a, b) in a.as_chunks::<8>().0.iter().zip(b.as_chunks::<8>().0) {
        for (s, (a, b)) in sum.iter_mut().zip(a.iter().zip(b)) {
            *s += a * b;
        }
    }
    sum.iter().sum()
}

fn dot_any(a: &[f32], b: &[f32]) -> f32 {
    a.iter().zip(b).map(|(a, b)| a * b).sum()
}

/// Makes of `a`'s lower half `L` with `L·Lᵀ = a` (Cholesky's way).
fn root(a: &mut Square, n: usize) {
    for i in 0..n {
        for j in 0..=i {
            let sum = a[i][j] - (0..j).map(|k| a[i][k] * a[j][k]).sum::<f64>();
            // (Kept from nothing by a hair: what is so near the rest is not missed.)
            a[i][j] = if i == j { sum.max(1e-9 * a[i][i]).max(1e-30).sqrt() } else { sum / a[j][j] };
        }
    }
}

/// `b := L⁻¹ b`.
fn under(l: &Square, b: &mut Square, n: usize) {
    for (i, l) in l.iter().enumerate().take(n) {
        let (above, row) = b.split_at_mut(i);
        for (known, by) in above.iter().zip(l) {
            row[0][..n].iter_mut().zip(&known[..n]).for_each(|(x, k)| *x -= by * k);
        }
        row[0][..n].iter_mut().for_each(|x| *x /= l[i]);
    }
}

fn turn_over(a: &mut Square, n: usize) {
    for i in 0..n {
        for j in 0..i {
            (a[i][j], a[j][i]) = (a[j][i], a[i][j]);
        }
    }
}

/// Jacobi's way: turns `a` until only its diagonal is left, its eigenvalues; `v`'s columns are the
/// eigenvectors. Says how many turns that took.
fn spin(a: &mut Square, v: &mut Square, n: usize) -> usize {
    for (i, row) in v.iter_mut().enumerate() {
        *row = std::array::from_fn(|j| f64::from(u8::from(i == j)));
    }
    let mut turns = 0;
    for _ in 0..12 {
        let was = turns;
        for p in 0..n {
            for q in p + 1..n {
                let off = a[p][q];
                if off * off <= 1e-16 * (a[p][p] * a[q][q]).abs() + 1e-24 {
                    continue;
                }
                turns += 1;
                let half = (a[q][q] - a[p][p]) / (2.0 * off);
                let tan = half.signum() / (half.abs() + (half * half + 1.0).sqrt());
                let cos = 1.0 / (tan * tan + 1.0).sqrt();
                let sin = tan * cos;
                // (Rows, then columns.)
                let (top, low) = a.split_at_mut(q);
                for (x, y) in top[p][..n].iter_mut().zip(&mut low[0][..n]) {
                    (*x, *y) = (cos * *x - sin * *y, sin * *x + cos * *y);
                }
                for row in a[..n].iter_mut().chain(&mut v[..n]) {
                    (row[p], row[q]) = (cos * row[p] - sin * row[q], sin * row[p] + cos * row[q]);
                }
            }
        }
        if turns == was {
            break;
        }
    }
    turns
}

#[cfg(test)]
mod tests {
    use super::*;

    fn solved(formed: Formed, thin: f64) -> Solver {
        let mut s = Solver::default();
        s.ask(Ask { formed, thin, to: f64::MAX, swift: 10.0 });
        s.finish();
        s
    }

    /// The same sums done apart from this (another program, other functions, five times the nodes), from the
    /// middle up: with `lines` lines, every third of them, in radii a second of the speed of sound.
    #[test]
    fn it_finds_what_a_finer_sum_does() {
        let bent = Formed { offset: [0.0, 0.5, 1.0, 0.5, 0.0, -0.5, -1.0, -0.5, 0.0], ..other() };
        let usual = [(0, [0.0, 0.2175, 0.7431, 1.7227]), (2, [0.0118, 0.3359, 1.0019, 1.7549]), (5, [0.0431, 0.4742, 1.1325, 2.2246])];
        let thick = [(0, [0.0, 0.7162, 2.7315, 4.432]), (2, [0.0864, 0.8608, 2.758, 5.4057]), (20, [1.2898, 4.4377, 8.3295, 13.1515])];
        for (formed, thin, all) in [(Formed::USUAL, 1.2 / 255.0, usual), (bent, 0.02, thick)] {
            let s = solved(formed, thin);
            for (lines, want) in all {
                for (k, want) in want.into_iter().enumerate() {
                    let got = s.omega(usize::from(TABLE.of[lines][3 * k]), thin, 1.0);
                    assert!((got - want).abs() < 0.01 * want + 2e-4, "{lines} lines, {}: {got} for {want}", 3 * k);
                }
            }
        }
        // (Flat and even it is the plate of the table.)
        let s = solved(FLAT, 0.01);
        for (i, shape) in TABLE.shapes.iter().enumerate().take(400) {
            let (got, want) = (s.omega(i, 0.01, 1.0), 0.01 * shape.lambda.powi(2) / (12.0 * (1.0 - POISSON * POISSON)).sqrt());
            assert!((got - want).abs() < 2e-3 * want + 1e-6, "{i}: {got} for {want}");
        }
    }

    const FLAT: Formed = Formed { out: STATIONS, shape: [0.0; POINTS], thick: [1.0; POINTS], offset: [0.0; POINTS], uneven: 0.0 };

    /// A wider, higher bell and a thin rim.
    fn other() -> Formed {
        Formed { shape: [30.0, 28.0, 24.0, 18.0, 10.0, 7.0, 4.0, 2.0, 0.0], thick: [1.6, 1.5, 1.4, 1.2, 1.0, 0.8, 0.6, 0.5, 0.4], ..Formed::USUAL }
    }

    /// Step by step it comes to what it finds at once, and no step is a jump.
    #[test]
    fn it_gets_there_in_small_steps() {
        let (mut s, want) = (Solver::default(), solved(other(), 0.008));
        s.ask(Ask { formed: other(), thin: 0.008, to: f64::MAX, swift: 10.0 });
        let all = |s: &Solver| -> Vec<f64> { (2..300).map(|i| s.omega(i, 0.008, 1.0)).collect() };
        let (mut was, start, mut steps) = (all(&s), all(&s), 0);
        while s.busy() {
            s.step();
            steps += 1;
            let now = all(&s);
            for ((a, b), (from, to)) in was.iter().zip(&now).zip(start.iter().zip(all(&want))) {
                assert!((a - b).abs() <= 0.25 * (from - to).abs() + 1e-6, "{a} to {b} of {from} to {to}");
            }
            was = now;
        }
        assert!(steps > 10 && was.iter().zip(all(&want)).all(|(a, b)| (a / b - 1.0).abs() < 1e-6));
        // (Either way up: nothing tells them apart.)
        for i in 0..200 {
            let (a, b) = (s.at(i, [0.7, 0.1], false), want.at(i, [0.7, 0.1], false));
            assert!((a.abs() - b.abs()).abs() < 1e-3, "{i}: {a}, {b}");
        }
    }

    /// What moves as one is heard, and what has many lines is not until its crests are as far apart as the air's.
    #[test]
    fn the_air_takes_what_moves_as_one_first() {
        let s = solved(Formed::USUAL, 0.006);
        let at = |lines: usize, circles: usize| {
            let i = usize::from(TABLE.of[lines][circles]);
            (s.omega(i, 0.006, 1.0), s.sent(i))
        };
        let (few, many) = (at(0, 8), at(20, 3));
        assert!((few.0 / many.0 - 1.0).abs() < 0.5, "about as high: {few:?} {many:?}");
        assert!(few.1 > 10.0 * many.1, "{few:?} {many:?}");
        let high = (0..TABLE.shapes.len()).filter(|i| s.omega(*i, 0.006, 1.0) * 10.0 > 65.0).map(|i| s.sent(i));
        let (n, all) = high.fold((0.0, 0.0), |(n, all), v| (n + 1.0, all + v));
        assert!(n > 10.0 && (0.5..1.5).contains(&(all / n)), "as a wall: {}", all / n);
    }

    /// Whatever is drawn, it is a cymbal: nothing is out of its senses at the curves' ends.
    #[test]
    fn no_form_is_too_odd_for_it() {
        let teeth = |low: f32, high: f32| std::array::from_fn(|i| if i % 2 == 0 { low } else { high });
        for shape in [teeth(0.0, 40.0), [40.0; POINTS], FLAT.shape] {
            for thick in [teeth(3.0, 0.1), teeth(0.1, 3.0), FLAT.thick] {
                for (offset, thin) in [(teeth(-2.0, 2.0), 0.2), (teeth(2.0, -2.0), 1e-4)] {
                    // (And its points pushed together towards the rim, one over the other.)
                    let out = if thin > 0.1 { STATIONS } else { STATIONS.map(|r| 1.1 - 0.5 * r) };
                    let s = solved(Formed { out, shape, thick, offset, uneven: 3.0 }, thin);
                    for lines in &TABLE.of {
                        let all: Vec<f64> = lines.iter().map(|i| s.omega(usize::from(*i), thin, 1.0)).collect();
                        assert!(all.iter().all(|w| w.is_finite()) && all.is_sorted(), "{all:?}");
                    }
                    let most = (0..TABLE.shapes.len()).map(|i| s.at(i, [1.0, 0.0], false).abs()).fold(0.0, f32::max);
                    assert!(most.is_finite() && most < 100.0, "{most}");
                }
            }
        }
    }
}
