//! The tied modes: those that push and pull each other through the joints.
//!
//! Every joint is a row over the modes. A spring's row `B` says how much each mode lengthens it;
//! it pulls the modes back with `λ = K e + C e'`. A standing stick's row says how much each mode
//! of what it stands on turns its foot: with `g` how much each of the stick's own modes turns
//! with the foot and `J` its inertia about it,
//!
//! ```text
//! stick:    q'' + c q' + k q = f - g θ''              θ = Σ B p
//! carrier:  p'' + c p' + k p = f - B (Σ g q'' + J θ'')
//! ```
//!
//! which is tg-pop's tie (see [`super::super::pop`]). `J` is never less than `Σ g²`, so the masses
//! stay positive and the whole can only lose energy.
//!
//! **The step** is the trapezoid rule on all of it at once: stable at any stiffness and sample
//! rate, and it loses exactly what the dampers take. The rule is implicit, but only through the
//! joints' forces, of which there are at most [`ROWS`]: a sample is one pass over the modes, one
//! product with a small matrix inverted beforehand, and a second pass. Frequencies are warped the
//! other way first, so every mode rings where it should.
//!
//! State is `f64`: a few hertz at 96 kHz are far below what `f32` can step.

use super::super::pop::model::{prewarp, stick_ratio, stick_turn};
use super::bank::SOURCES;
use super::mics::{EARS, WEIGHED};
use super::{BODIES, JOINTS, PICKUPS, Sense};
use std::f64::consts::TAU;

/// The most tied modes of a body.
pub const EACH: usize = 36;
pub const N: usize = EACH * BODIES;
/// A standing stick swings two ways: two rows.
pub const ROWS: usize = 2 * JOINTS;
/// Below this much energy a voice is at rest, and the samples between looks at it.
const REST: f64 = 1.0e-13;
const LOOK: u32 = 64;

type Square = [[f64; ROWS]; ROWS];
const ZERO: Square = [[0.0; ROWS]; ROWS];

#[derive(Clone)]
pub struct Row {
    /// How much each mode moves it.
    pub b: [f64; N],
    pub hold: Tie,
    /// The bodies it moves, and those (a stick) that stand by it: the others are passed over.
    moves: [bool; BODIES],
    stands: [bool; BODIES],
}

/// Which bodies `weights` say anything about.
fn bodies_in(weights: &[f64; N]) -> [bool; BODIES] {
    std::array::from_fn(|b| weights[b * EACH..(b + 1) * EACH].iter().any(|w| *w != 0.0))
}

impl Row {
    pub fn new(b: [f64; N], hold: Tie) -> Row {
        let stands = if let Tie::Stand { g, .. } = &hold { bodies_in(g) } else { [false; BODIES] };
        Row { moves: bodies_in(&b), stands, b, hold }
    }
}

/// What a row does.
#[derive(Clone)]
pub enum Tie {
    /// Stiffness and loss, over the root of the masses.
    Spring { k: f64, c: f64 },
    /// The stick's modes' turning with the foot (over all modes) and its inertia.
    Stand { g: Box<[f64; N]>, j: f64 },
}

/// What every voice shares: the modes as the bodies have them, the joints, who pushes and who
/// hears.
pub struct Frame {
    /// The modes in use of each body (body `b`'s start at `b · EACH`).
    pub n: [usize; BODIES],
    pub modes: [super::bodies::Mode; N],
    /// The springs' stiffness under each body and its loss factor.
    pub springs: [f64; BODIES],
    pub loss: [f64; BODIES],
    /// The loss a second of each mode beside that.
    pub drag: [f64; N],
    pub rows: Vec<Row>,
    pub push: [[f64; N]; SOURCES],
    pub hear: [[f64; N]; PICKUPS],
    pub was: [[f64; N]; PICKUPS],
    pub sense: [Sense; PICKUPS],
    /// The bodies each pickup is on or has just been on.
    heard_on: [[bool; BODIES]; PICKUPS],
    /// What the microphones and the room hear of each (by its place times its frequency, by its speed), and where
    /// that goes.
    ears: [[f64; N]; WEIGHED],
    pub ears_to: [[f64; N]; WEIGHED],
    /// What brings places and accelerations to a speed's loudness, where no body is tuned.
    pub reference: [f64; PICKUPS],
    /// The tuned body, if any, and its lowest mode (rad/s).
    pub tuned: Option<(usize, f64)>,
    pub dt: f64,
    pub top: f64,
}

impl Frame {
    pub fn new() -> Frame {
        Frame {
            n: [0; BODIES],
            modes: [super::bodies::Mode::default(); N],
            springs: [0.0; BODIES],
            loss: [0.0; BODIES],
            drag: [0.0; N],
            rows: Vec::with_capacity(ROWS),
            push: [[0.0; N]; SOURCES],
            hear: [[0.0; N]; PICKUPS],
            was: [[0.0; N]; PICKUPS],
            sense: [Sense::Velocity; PICKUPS],
            heard_on: [[false; BODIES]; PICKUPS],
            ears: [[0.0; N]; WEIGHED],
            ears_to: [[0.0; N]; WEIGHED],
            reference: [1.0; PICKUPS],
            tuned: None,
            dt: 1.0 / 48_000.0,
            top: 1.0,
        }
    }

    /// What the microphones hear goes a little of the way to where it is to be.
    pub fn nearer(&mut self) {
        for (now, to) in self.ears.iter_mut().flatten().zip(self.ears_to.iter().flatten()) {
            *now += 0.25 * (to - *now);
        }
    }

    /// Call when `hear` and `was` are set: what the pickups need not look at.
    pub fn heard(&mut self) {
        for (p, on) in self.heard_on.iter_mut().enumerate() {
            let (now, was) = (bodies_in(&self.hear[p]), bodies_in(&self.was[p]));
            *on = std::array::from_fn(|b| now[b] || was[b]);
        }
    }

    /// The tied modes' numbers.
    pub fn used(&self) -> impl Iterator<Item = usize> + '_ {
        self.n.iter().enumerate().flat_map(|(b, n)| b * EACH..b * EACH + n)
    }

    pub fn is_empty(&self) -> bool {
        self.n.iter().all(|n| *n == 0)
    }

    /// The stiffness (as the clamped stick's lowest mode, rad/s) at which the tuned stick, on what
    /// it stands on, rings at `target` when pulled the way `pull`: tg-pop's own search (see
    /// `Pop::kappa_for`), on the rows. What does not stand rings where it is put.
    fn stiffened(&self, target: f64, pull: [f64; 2]) -> f64 {
        let Some((body, _)) = self.tuned else { return target };
        let target = target.clamp(TAU, 0.95 * self.top);
        let from = body * EACH;
        let stands: Vec2<'_> = self.standing(from);
        let [Some(along), across] = stands else { return target };
        let wc = prewarp(target, self.dt);
        let w2 = wc * wc;
        let mut give = [[0.0; 2]; 2];
        for m in self.used().filter(|m| m / EACH != body) {
            let own = prewarp(self.modes[m].rings(self.springs[m / EACH], 1.0), self.dt);
            let den = own * own - w2;
            let den = if den.abs() < 1e-9 * w2 { (1e-9 * w2).copysign(den) } else { den };
            let h = [along.0[m], across.map_or(0.0, |r| r.0[m])];
            for (a, row) in give.iter_mut().enumerate() {
                for (b, give) in row.iter_mut().enumerate() {
                    *give += h[a] * h[b] / den;
                }
            }
        }
        let x = w2 * give_along(give, pull);
        if x.abs() < 1e-12 {
            return target;
        }
        let wanted = (1.0 / x - along.2) / w2;
        // The stick's own modes that swing along: every other one.
        let q = |kappa: f64| -> f64 {
            let mut sum = 0.0;
            for m in (from..from + self.n[body]).filter(|m| self.modes[*m].j == 0) {
                let w = kappa * stick_ratio(usize::from(self.modes[m].i));
                if w < self.top {
                    let k = prewarp(w, self.dt);
                    sum += along.1[m] * along.1[m] / (k * k - w2);
                }
            }
            sum - wanted
        };
        bisect(q, wanted, target, self.top)
    }

    /// The rows by which the tuned stick (its modes from `from`) stands: each one's `b`, `g`, `j`.
    fn standing(&self, from: usize) -> Vec2<'_> {
        let mut found = [None, None];
        for r in &self.rows {
            if let Tie::Stand { g, j } = &r.hold
                && g[from..from + EACH].iter().any(|g| *g != 0.0)
                && let Some(free) = found.iter_mut().find(|f| f.is_none())
            {
                *free = Some((&r.b, &**g, *j));
            }
        }
        found
    }
}

type Vec2<'a> = [Option<(&'a [f64; N], &'a [f64; N], f64)>; 2];

/// Where `q` (falling, with a pole at the target) is 0, on the side of `target` the sign of
/// `wanted` asks for.
fn bisect(q: impl Fn(f64) -> f64, wanted: f64, target: f64, top: f64) -> f64 {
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
    let v = if a >= d { [a - d + 2.0 * half, 2.0 * b] } else { [2.0 * b, d - a + 2.0 * half] };
    let len = (v[0] * v[0] + v[1] * v[1]).sqrt().max(1e-300);
    let along = (v[0] * pull[0] + v[1] * pull[1]) / len;
    let all = pull[0] * pull[0] + pull[1] * pull[1];
    if along * along >= 0.5 * all { mean + half } else { mean - half }
}

/// The joints' forces from the modes' free accelerations: `λ = m · (p + zq · b)`, and then what
/// the feet turn with: `y = q · (b − w λ)` (see [`Solve::of`]).
#[derive(Clone)]
struct Solve {
    m: Square,
    zq: Square,
    q: Square,
    w: Square,
}

impl Solve {
    const NONE: Solve = Solve { m: ZERO, zq: ZERO, q: ZERO, w: ZERO };

    /// With `d` how much each mode's acceleration answers a push, and `half`, `quarter` the
    /// step's shares (0 for the equations as they stand, without a step).
    ///
    /// The unknown forces `λ` and the rows' accelerations `y` hold each other: `y = b − W λ`,
    /// less, for a spring on a stick, what the stick's turning foot takes (`T y`); `λ = p + Z y`,
    /// less, for a stand, what the springs on its stick take (`U λ`).
    fn of(f: &Frame, d: &[f64; N], half: f64, quarter: f64) -> Solve {
        let r = f.rows.len().min(ROWS);
        let mut s = Solve::NONE;
        let mut u = ZERO;
        let mut z = [0.0; ROWS];
        for i in 0..r {
            for k in 0..r {
                s.w[i][k] = f.used().map(|m| f.rows[i].b[m] * d[m] * f.rows[k].b[m]).sum();
                if let (Tie::Stand { g, .. }, Tie::Spring { .. }) = (&f.rows[i].hold, &f.rows[k].hold) {
                    u[i][k] = f.used().map(|m| g[m] * d[m] * f.rows[k].b[m]).sum();
                }
            }
            z[i] = match &f.rows[i].hold {
                Tie::Spring { k, c } => k * quarter + c * half,
                Tie::Stand { g, j } => (j - f.used().map(|m| g[m] * g[m] * d[m]).sum::<f64>()).max(0.0),
            };
        }
        let mut a = ZERO;
        for i in 0..ROWS {
            for k in 0..ROWS {
                s.q[i][k] = f64::from(u8::from(i == k)) - u[k][i];
                s.zq[i][k] = z[i] * s.q[i][k];
            }
        }
        for i in 0..ROWS {
            for k in 0..ROWS {
                a[i][k] = f64::from(u8::from(i == k)) + u[i][k] + (0..ROWS).map(|l| s.zq[i][l] * s.w[l][k]).sum::<f64>();
            }
        }
        s.m = inverse(a);
        s
    }

    #[inline]
    fn forces(&self, r: usize, p: &[f64; ROWS], b: &[f64; ROWS]) -> ([f64; ROWS], [f64; ROWS]) {
        let times = |m: &Square, v: &[f64; ROWS]| {
            let mut out = [0.0; ROWS];
            for (out, row) in out.iter_mut().zip(m).take(r) {
                *out = row.iter().zip(v).take(r).map(|(a, b)| a * b).sum();
            }
            out
        };
        let mut rhs = times(&self.zq, b);
        rhs.iter_mut().zip(p).for_each(|(a, p)| *a += p);
        let force = times(&self.m, &rhs);
        let mut left = times(&self.w, &force);
        left.iter_mut().zip(b).for_each(|(l, b)| *l = b - *l);
        (force, times(&self.q, &left))
    }
}

/// The inverse (Gauss–Jordan, the largest pivot first); a matrix that has none gives the
/// identity, so a contraption nobody can build is only not tied.
fn inverse(mut a: Square) -> Square {
    let mut out = ZERO;
    (0..ROWS).for_each(|i| out[i][i] = 1.0);
    let same = out;
    for c in 0..ROWS {
        let p = (c..ROWS).max_by(|x, y| a[*x][c].abs().total_cmp(&a[*y][c].abs())).unwrap_or(c);
        if a[p][c].abs() < 1e-300 || !a[p][c].is_finite() {
            return same;
        }
        a.swap(c, p);
        out.swap(c, p);
        let by = 1.0 / a[c][c];
        a[c].iter_mut().chain(&mut out[c]).for_each(|v| *v *= by);
        let (row, inv) = (a[c], out[c]);
        for i in (0..ROWS).filter(|i| *i != c) {
            let f = a[i][c];
            a[i].iter_mut().zip(&row).for_each(|(v, r)| *v -= f * r);
            out[i].iter_mut().zip(&inv).for_each(|(v, r)| *v -= f * r);
        }
    }
    out
}

/// One contraption's tied modes, sounding.
#[derive(Clone)]
pub struct Voice {
    pub active: bool,
    /// The note it plays (none: the hand's, or every note's where no body is tuned).
    pub note: Option<u8>,
    pub held: bool,
    /// When it was last struck.
    pub age: u64,
    /// The pitch its body is tuned to (none: as it is) and the way that was pulled.
    pub hz: Option<f64>,
    pub pulled: [f64; 2],
    /// More loss a second on the tuned body (a hand on it, a note let go).
    pub damp: f64,
    x: [f64; N],
    v: [f64; N],
    a: [f64; N],
    k: [f64; N],
    c: [f64; N],
    d: [f64; N],
    /// How fast each rings.
    w: [f64; N],
    solve: Solve,
    reference: [f64; PICKUPS],
    look: u32,
}

impl Default for Voice {
    fn default() -> Self {
        Voice {
            active: false,
            note: None,
            held: false,
            age: 0,
            hz: None,
            pulled: [1.0, 0.0],
            damp: 0.0,
            x: [0.0; N],
            v: [0.0; N],
            a: [0.0; N],
            k: [0.0; N],
            c: [0.0; N],
            d: [0.0; N],
            w: [0.0; N],
            solve: Solve::NONE,
            reference: [1.0; PICKUPS],
            look: 0,
        }
    }
}

impl Voice {
    /// Everything still.
    pub fn clear(&mut self) {
        (self.x, self.v, self.a) = ([0.0; N], [0.0; N], [0.0; N]);
        self.active = false;
        self.held = false;
        self.look = 0;
    }

    /// The step's numbers against the frame as it is, `semitones` over the note it plays.
    pub fn retune(&mut self, f: &Frame, semitones: f64) {
        let kappa = match (f.tuned, self.hz) {
            (Some(_), Some(hz)) => Some(f.stiffened(TAU * hz * 2f64.powf(semitones / 12.0), self.pulled)),
            _ => None,
        };
        (self.k, self.c, self.d) = ([0.0; N], [0.0; N], [0.0; N]);
        for m in f.used() {
            let b = m / EACH;
            let own = f.tuned.filter(|t| t.0 == b);
            let stiffer = own.zip(kappa).map_or(1.0, |(t, k)| k / t.1.max(1e-9));
            let omega = f.modes[m].rings(f.springs[b], stiffer);
            if omega >= f.top || !omega.is_finite() {
                // (What the sample rate cannot carry stands still.)
                (self.x[m], self.v[m], self.a[m]) = (0.0, 0.0, 0.0);
                continue;
            }
            let w = prewarp(omega, f.dt);
            let c = f.loss[b] * w + f.drag[m] + if own.is_some() { 2.0 * self.damp } else { 0.0 };
            self.k[m] = w * w;
            self.w[m] = w;
            self.c[m] = c;
            self.d[m] = 1.0 / (1.0 + 0.5 * f.dt * c + 0.25 * f.dt * f.dt * w * w);
        }
        self.solve = Solve::of(f, &self.d, 0.5 * f.dt, 0.25 * f.dt * f.dt);
        self.reference = match (f.tuned, kappa) {
            (Some((_, low)), k) => [k.unwrap_or(low).max(1.0); PICKUPS],
            _ => f.reference,
        };
    }

    /// Mode `m`'s stiffness and loss (0: it stands still).
    pub fn stiffness(&self, m: usize) -> f64 {
        self.k[m]
    }

    /// Body `b` pulled aside by `x` (its modes', from its first) and let go: from rest, or
    /// (`on_top`) from where it swings.
    pub fn let_go(&mut self, f: &Frame, b: usize, x: &[f64; EACH], on_top: bool) {
        let from = b * EACH;
        for (i, x) in x.iter().enumerate() {
            let on = i < f.n[b] && self.k[from + i] > 0.0;
            let was = if on_top { self.x[from + i] } else { 0.0 };
            self.x[from + i] = if on { was + *x } else { 0.0 };
            if !on_top {
                self.v[from + i] = 0.0;
            }
        }
        self.settle(f);
        self.active = true;
        self.look = 0;
    }

    /// The accelerations that go with the places and speeds as they stand: the equations
    /// themselves, without a step.
    fn settle(&mut self, f: &Frame) {
        let mut d = [0.0; N];
        for m in f.used().filter(|m| self.k[*m] > 0.0) {
            d[m] = 1.0;
            self.a[m] = -self.c[m] * self.v[m] - self.k[m] * self.x[m];
        }
        let solve = Solve::of(f, &d, 0.0, 0.0);
        let (p, b) = self.rows(f);
        let forces = solve.forces(f.rows.len(), &p, &b);
        hold(f, &mut self.a, &d, &forces);
    }

    /// Each row's force as the modes stand (`p`) and its acceleration were it not there (`b`).
    #[inline]
    fn rows(&self, f: &Frame) -> ([f64; ROWS], [f64; ROWS]) {
        let (mut p, mut b) = ([0.0; ROWS], [0.0; ROWS]);
        for (r, row) in f.rows.iter().enumerate().take(ROWS) {
            let over = |bodies: &[bool; BODIES], weights: &[f64; N], read: &[f64; N]| -> f64 {
                let mut sum = 0.0;
                for (body, _) in bodies.iter().enumerate().filter(|(_, on)| **on) {
                    let span = body * EACH..body * EACH + f.n[body];
                    sum += weights[span.clone()].iter().zip(&read[span]).map(|(w, v)| w * v).sum::<f64>();
                }
                sum
            };
            b[r] = over(&row.moves, &row.b, &self.a);
            p[r] = match &row.hold {
                Tie::Spring { k, c } => k * over(&row.moves, &row.b, &self.x) + c * over(&row.moves, &row.b, &self.v),
                Tie::Stand { g, .. } => over(&row.stands, g, &self.a),
            };
        }
        (p, b)
    }

    /// One sample, pushed by `push` (a sample's worth of push from each source); what each pickup
    /// hears, `now` of it at the new places and the rest at the old.
    #[inline]
    pub fn tick(&mut self, f: &Frame, push: &[f64; SOURCES], now: f64) -> [f64; PICKUPS] {
        let dt = f.dt;
        let (half, quarter, over) = (0.5 * dt, 0.25 * dt * dt, 1.0 / dt);
        let pushed = push.iter().any(|p| *p != 0.0);
        for (body, n) in f.n.iter().enumerate() {
            for m in body * EACH..body * EACH + n {
                let x = self.x[m] + dt * self.v[m] + quarter * self.a[m];
                let v = self.v[m] + half * self.a[m];
                let by = if pushed { over * (0..SOURCES).map(|s| push[s] * f.push[s][m]).sum::<f64>() } else { 0.0 };
                self.a[m] = (by - self.c[m] * v - self.k[m] * x) * self.d[m];
                self.x[m] = x;
                self.v[m] = v;
            }
        }
        if !f.rows.is_empty() {
            let (p, b) = self.rows(f);
            let forces = self.solve.forces(f.rows.len(), &p, &b);
            hold(f, &mut self.a, &self.d, &forces);
        }
        for (body, n) in f.n.iter().enumerate() {
            for m in body * EACH..body * EACH + n {
                self.v[m] += half * self.a[m];
                self.x[m] += quarter * self.a[m];
            }
        }
        self.look += 1;
        if self.look >= LOOK {
            self.look = 0;
            let e = self.energy(f);
            if !pushed && (e.is_nan() || e < REST) {
                self.clear();
            }
        }
        self.heard(f, now)
    }

    #[inline]
    fn heard(&self, f: &Frame, now: f64) -> [f64; PICKUPS] {
        let mut out = [0.0; PICKUPS];
        for (p, out) in out.iter_mut().enumerate() {
            let (read, scale) = match f.sense[p] {
                Sense::Position => (&self.x, self.reference[p]),
                Sense::Velocity => (&self.v, 1.0),
                Sense::Air => (&self.a, 1.0 / self.reference[p]),
            };
            let over = |by: &[f64; N]| -> f64 {
                // (A pickup is on one body, and has just been at most on one other.)
                let on = |b: &usize| f.heard_on[p][*b];
                (0..BODIES)
                    .filter(on)
                    .map(|b| by[b * EACH..b * EACH + f.n[b]].iter().zip(&read[b * EACH..b * EACH + f.n[b]]).map(|(h, r)| h * r).sum::<f64>())
                    .sum()
            };
            let new = over(&f.hear[p]);
            *out = scale * if now < 1.0 { now * new + (1.0 - now) * over(&f.was[p]) } else { new };
        }
        out
    }

    /// What the microphones and the room hear of it now.
    pub fn in_air(&self, f: &Frame) -> [f64; EARS] {
        let mut out = [0.0; EARS];
        for (out, by) in out.iter_mut().zip(f.ears.chunks(2)) {
            *out = f.used().map(|m| by[0][m] * self.w[m] * self.x[m] + by.get(1).map_or(0.0, |by| by[m] * self.v[m])).sum();
        }
        out
    }

    /// The energy in its modes and joints.
    pub fn energy(&self, f: &Frame) -> f64 {
        let mut e: f64 = f.used().map(|m| self.v[m] * self.v[m] + self.k[m] * self.x[m] * self.x[m]).sum();
        for row in &f.rows {
            let over = |w: &[f64; N], read: &[f64; N]| -> f64 { f.used().map(|m| w[m] * read[m]).sum() };
            e += match &row.hold {
                Tie::Spring { k, .. } => k * over(&row.b, &self.x).powi(2),
                Tie::Stand { g, j } => {
                    let turning = over(&row.b, &self.v);
                    2.0 * turning * over(g, &self.v) + j * turning * turning
                }
            };
        }
        0.5 * e
    }
}

/// The joints' forces (and how the feet turn) on the modes' accelerations `a`, each answering by
/// its `d`.
#[inline]
fn hold(f: &Frame, a: &mut [f64; N], d: &[f64; N], (force, turn): &([f64; ROWS], [f64; ROWS])) {
    for (r, row) in f.rows.iter().enumerate().take(ROWS) {
        for (body, n) in f.n.iter().enumerate() {
            let span = body * EACH..body * EACH + n;
            if row.moves[body] {
                for ((a, d), b) in a[span.clone()].iter_mut().zip(&d[span.clone()]).zip(&row.b[span.clone()]) {
                    *a -= d * b * force[r];
                }
            }
            if let (Tie::Stand { g, .. }, true) = (&row.hold, row.stands[body]) {
                for ((a, d), g) in a[span.clone()].iter_mut().zip(&d[span.clone()]).zip(&g[span]) {
                    *a -= d * g * turn[r];
                }
            }
        }
    }
}

/// A standing stick's `g` for its mode with shape `i`, of mass and length (kg, m).
pub fn turning(i: usize, mass: f64, length: f64) -> f64 {
    mass.sqrt() * length * stick_turn(i)
}
