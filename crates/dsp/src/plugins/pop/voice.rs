//! One sounding contraption: the stick's bending modes (two ways: along the plate's long side
//! and across it), the plate's modes, and what ties them, stepped a sample at a time.
//!
//! **The tie.** The stick stands on the plate, so its foot turns with the plate's slope there,
//! and the stick's swing turns the plate back: an inertial coupling. With the stick's modes
//! `q_n` taken about its foot and the plate's `p_m`, both scaled by their masses:
//!
//! ```text
//! q_n'' + c_n q_n' + k_n q_n = -g_n θ''                θ = Σ h_m p_m   (the slope at the foot)
//! p_m'' + c_m p_m' + k_m p_m = f_m - h_m (Σ g_n q_n'' + J θ'')
//! ```
//!
//! `g_n` is how much mode `n` turns with the foot, `J` the stick's inertia about its foot (never
//! less than `Σ g_n²`, so the masses stay positive and the whole can only lose energy). Once for
//! each way the stick bends; the plate is the same one in both.
//!
//! **The step** is the trapezoid rule on all of it at once: stable at any stiffness and any
//! sample rate, and it loses exactly what the dampers take. The rule is implicit, but the tie
//! has rank two (the two slopes), so a step is one pass over the modes and a 2×2 solve. The
//! rule bends frequencies toward Nyquist; every mode is given its frequency warped the other
//! way first (see [`super::model::prewarp`]), and the tuning is done in the same warped terms.
//!
//! All state is `f64`: the springs' few hertz at 96 kHz are far below what `f32` can step.

use super::model::{PLATE_MODES as NP, STICK_MODES as NS};

/// The energy a full pull or a full knock puts in (the modes are scaled by mass, so this is in
/// the output's own units squared).
pub const ENERGY: f64 = 0.5;
/// A voice below this much energy is at rest.
const REST: f64 = 1.0e-13;
/// Samples between looks at a voice's energy.
const LOOK: u32 = 64;

/// What the pickup reads.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sense {
    Position,
    Velocity,
    Air,
}

/// The plate as every voice steps it (the bodies are the same for all voices; only the stick's
/// stiffness is a voice's own).
#[derive(Clone, Debug)]
pub struct Plate {
    /// Modes in use (those the sample rate can carry).
    pub n: usize,
    pub k: [f64; NP],
    pub c: [f64; NP],
    pub dinv: [f64; NP],
    /// The slope at the stick's foot, each way.
    pub h: [[f64; NP]; 2],
    /// `Σ h h / d` and `Σ h h`.
    pub w: [[f64; 2]; 2],
    pub w0: [[f64; 2]; 2],
    /// The shapes along each side (for a knock's place).
    pub ij: [(u8, u8); NP],
    /// What the pickup hears of each mode, left and right.
    pub out: [[f64; NP]; 2],
}

impl Default for Plate {
    fn default() -> Self {
        Plate {
            n: 0,
            k: [0.0; NP],
            c: [0.0; NP],
            dinv: [1.0; NP],
            h: [[0.0; NP]; 2],
            w: [[0.0; 2]; 2],
            w0: [[0.0; 2]; 2],
            ij: [(0, 0); NP],
            out: [[0.0; NP]; 2],
        }
    }
}

/// The stick as every voice has it.
#[derive(Clone, Debug, Default)]
pub struct Stick {
    pub g: [f64; NS],
    pub j: f64,
    /// Loss factor, and the loss a second every mode has anyway.
    pub loss: f64,
    pub air: f64,
    /// What the pickup hears of each mode (the shape at its height), and of each way of bending,
    /// left and right.
    pub out: [f64; NS],
    pub lean: [[f64; 2]; 2],
}

/// What a step needs beside the voice.
pub struct Ctx<'a> {
    pub dt: f64,
    pub plate: &'a Plate,
    pub stick: &'a Stick,
    pub on_stick: bool,
    pub sense: Sense,
}

#[derive(Clone, Debug)]
pub struct Voice {
    pub active: bool,
    /// The note it plays (none: the hand's).
    pub note: Option<u8>,
    pub held: bool,
    /// When it was last struck (the device's count).
    pub age: u64,
    /// The stick's fundamental as tuned (rad/s), the note's pitch it was tuned for (none: the
    /// stick as its sliders say) and the way it was pulled then.
    pub kappa: f64,
    pub pulled: [f64; 2],
    pub hz: Option<f64>,
    /// More loss on the stick, a second: a hand on it, a note let go.
    pub damp: f64,
    ns: usize,
    sx: [[f64; NS]; 2],
    sv: [[f64; NS]; 2],
    sa: [[f64; NS]; 2],
    sk: [[f64; NS]; 2],
    sc: [[f64; NS]; 2],
    sdinv: [[f64; NS]; 2],
    px: [f64; NP],
    pv: [f64; NP],
    pa: [f64; NP],
    jr: [f64; 2],
    minv: [[f64; 2]; 2],
    /// A knock under way: each mode's share, the samples done and in all.
    fk: [f64; NP],
    pulse: (u32, u32),
    /// The pickup's scale for positions and accelerations (the stick's fundamental).
    reference: f64,
    look: u32,
}

impl Default for Voice {
    fn default() -> Self {
        Voice {
            active: false,
            note: None,
            held: false,
            age: 0,
            kappa: 1.0,
            pulled: [1.0, 0.0],
            hz: None,
            damp: 0.0,
            ns: 0,
            sx: [[0.0; NS]; 2],
            sv: [[0.0; NS]; 2],
            sa: [[0.0; NS]; 2],
            sk: [[0.0; NS]; 2],
            sc: [[0.0; NS]; 2],
            sdinv: [[1.0; NS]; 2],
            px: [0.0; NP],
            pv: [0.0; NP],
            pa: [0.0; NP],
            jr: [0.0; 2],
            minv: [[1.0, 0.0], [0.0, 1.0]],
            fk: [0.0; NP],
            pulse: (0, 0),
            reference: 1.0,
            look: 0,
        }
    }
}

fn inverse(m: [[f64; 2]; 2]) -> [[f64; 2]; 2] {
    let det = m[0][0] * m[1][1] - m[0][1] * m[1][0];
    if det.abs() < 1e-300 {
        return [[1.0, 0.0], [0.0, 1.0]];
    }
    [[m[1][1] / det, -m[0][1] / det], [-m[1][0] / det, m[0][0] / det]]
}

/// The highest frequency a mode may have at the step `dt` (rad/s): a little under Nyquist.
pub fn ceiling(dt: f64) -> f64 {
    0.9 * std::f64::consts::PI / dt
}

impl Voice {
    /// Everything still.
    pub fn clear(&mut self) {
        self.sx = [[0.0; NS]; 2];
        self.sv = [[0.0; NS]; 2];
        self.sa = [[0.0; NS]; 2];
        self.px = [0.0; NP];
        self.pv = [0.0; NP];
        self.pa = [0.0; NP];
        self.pulse = (0, 0);
        self.look = 0;
    }

    /// The step's coefficients for the stick tuned to `self.kappa`, against the plate as it is.
    pub fn retune(&mut self, ctx: &Ctx) {
        let (dt, top) = (ctx.dt, ceiling(ctx.dt));
        self.ns = (0..NS).take_while(|n| self.kappa * super::model::stick_ratio(*n) < top).count();
        for a in 0..2 {
            let mut g2 = 0.0;
            for n in 0..self.ns {
                let w = super::model::prewarp(self.kappa * super::model::stick_ratio(n), dt);
                let c = ctx.stick.loss * w + 2.0 * (ctx.stick.air + self.damp);
                let d = 1.0 / (1.0 + 0.5 * dt * c + 0.25 * dt * dt * w * w);
                self.sk[a][n] = w * w;
                self.sc[a][n] = c;
                self.sdinv[a][n] = d;
                g2 += ctx.stick.g[n] * ctx.stick.g[n] * d;
            }
            self.jr[a] = (ctx.stick.j - g2).max(0.0);
        }
        let w = &ctx.plate.w;
        self.minv = inverse([[1.0 + w[0][0] * self.jr[0], w[0][1] * self.jr[1]], [w[1][0] * self.jr[0], 1.0 + w[1][1] * self.jr[1]]]);
        self.reference = self.kappa.max(1.0);
    }

    /// The stick pulled to `pull` (along and across the plate; length 1 a full pull) by a hand
    /// at `height` (0 the foot … 1 the tip), and let go from rest there.
    pub fn pluck(&mut self, pull: [f64; 2], height: f64, ctx: &Ctx) {
        let mut shape = [0.0; NS];
        let mut stored = 0.0;
        for (n, s) in shape.iter_mut().enumerate().take(self.ns) {
            *s = super::model::stick_pull(n, height);
            stored += self.sk[0][n] * *s * *s;
        }
        let scale = if stored > 0.0 { (2.0 * ENERGY / stored).sqrt() } else { 0.0 };
        for (a, pulled) in pull.iter().enumerate() {
            for (n, shape) in shape.iter().enumerate() {
                self.sx[a][n] = if n < self.ns { pulled * scale * shape } else { 0.0 };
                self.sv[a][n] = 0.0;
            }
        }
        self.settle(ctx);
        self.active = true;
        self.look = 0;
    }

    /// A knock on the plate at `at` (0 … 1 along each side), `strength` 0 … 1, lasting `samples`.
    pub fn knock(&mut self, at: [f64; 2], strength: f64, samples: u32, ctx: &Ctx) {
        let p = ctx.plate;
        let len = samples.max(2);
        let cycles = |k: f64| k.sqrt() * ctx.dt * f64::from(len) / std::f64::consts::TAU;
        let mut given = 0.0;
        for m in 0..p.n {
            let (i, j) = p.ij[m];
            let u = super::model::side_shape(usize::from(i), at[0]).0 * super::model::side_shape(usize::from(j), at[1]).0;
            self.fk[m] = u;
            given += u * u * pulse_share(cycles(p.k[m]));
        }
        let scale = if given > 0.0 { strength * (2.0 * ENERGY / given).sqrt() } else { 0.0 };
        for f in self.fk.iter_mut().take(p.n) {
            *f *= scale;
        }
        self.pulse = (0, len);
        self.active = true;
        self.look = 0;
    }

    /// The accelerations that go with the positions and velocities as they stand (after a
    /// pluck set them): the equations above, solved as they are.
    fn settle(&mut self, ctx: &Ctx) {
        let (p, s) = (ctx.plate, ctx.stick);
        let mut b = [0.0; 2];
        let mut g2 = 0.0;
        for n in 0..self.ns {
            g2 += s.g[n] * s.g[n];
        }
        for (a, b) in b.iter_mut().enumerate() {
            for n in 0..self.ns {
                let r = -self.sc[a][n] * self.sv[a][n] - self.sk[a][n] * self.sx[a][n];
                self.sa[a][n] = r;
                *b += s.g[n] * r;
            }
        }
        let mut t = [0.0; 2];
        for m in 0..p.n {
            let r = -p.c[m] * self.pv[m] - p.k[m] * self.px[m];
            self.pa[m] = r;
            t[0] += p.h[0][m] * r;
            t[1] += p.h[1][m] * r;
        }
        let jr = (s.j - g2).max(0.0);
        let w = &p.w0;
        let inv = inverse([[1.0 + w[0][0] * jr, w[0][1] * jr], [w[1][0] * jr, 1.0 + w[1][1] * jr]]);
        let r = [t[0] - (w[0][0] * b[0] + w[0][1] * b[1]), t[1] - (w[1][0] * b[0] + w[1][1] * b[1])];
        let th = [inv[0][0] * r[0] + inv[0][1] * r[1], inv[1][0] * r[0] + inv[1][1] * r[1]];
        for (a, th) in th.iter().enumerate() {
            for n in 0..self.ns {
                self.sa[a][n] -= s.g[n] * th;
            }
        }
        let u = [b[0] + jr * th[0], b[1] + jr * th[1]];
        for m in 0..p.n {
            self.pa[m] -= p.h[0][m] * u[0] + p.h[1][m] * u[1];
        }
    }

    /// The knock's push this sample (a raised cosine whose samples add up to one push).
    #[inline]
    fn push(&mut self, dt: f64) -> f64 {
        let (at, len) = self.pulse;
        if at >= len {
            return 0.0;
        }
        self.pulse.0 += 1;
        let phase = (f64::from(at) + 0.5) / f64::from(len);
        (1.0 - (std::f64::consts::TAU * phase).cos()) / (f64::from(len) * dt)
    }

    /// One sample: the pickup's left and right.
    #[inline]
    pub fn tick(&mut self, ctx: &Ctx) -> [f64; 2] {
        let (p, s, dt) = (ctx.plate, ctx.stick, ctx.dt);
        let (half, quarter) = (0.5 * dt, 0.25 * dt * dt);
        let mut b = [0.0; 2];
        for (a, b) in b.iter_mut().enumerate() {
            for n in 0..self.ns {
                let xp = self.sx[a][n] + dt * self.sv[a][n] + quarter * self.sa[a][n];
                let vp = self.sv[a][n] + half * self.sa[a][n];
                let r = (-self.sc[a][n] * vp - self.sk[a][n] * xp) * self.sdinv[a][n];
                *b += s.g[n] * r;
                self.sx[a][n] = xp;
                self.sv[a][n] = vp;
                self.sa[a][n] = r;
            }
        }
        let f = self.push(dt);
        let mut t = [0.0; 2];
        for m in 0..p.n {
            let xp = self.px[m] + dt * self.pv[m] + quarter * self.pa[m];
            let vp = self.pv[m] + half * self.pa[m];
            let r = (self.fk[m] * f - p.c[m] * vp - p.k[m] * xp) * p.dinv[m];
            t[0] += p.h[0][m] * r;
            t[1] += p.h[1][m] * r;
            self.px[m] = xp;
            self.pv[m] = vp;
            self.pa[m] = r;
        }
        let r = [t[0] - (p.w[0][0] * b[0] + p.w[0][1] * b[1]), t[1] - (p.w[1][0] * b[0] + p.w[1][1] * b[1])];
        let th = [self.minv[0][0] * r[0] + self.minv[0][1] * r[1], self.minv[1][0] * r[0] + self.minv[1][1] * r[1]];
        for (a, th) in th.iter().enumerate() {
            for n in 0..self.ns {
                let acc = self.sa[a][n] - s.g[n] * self.sdinv[a][n] * th;
                self.sa[a][n] = acc;
                self.sv[a][n] += half * acc;
                self.sx[a][n] += quarter * acc;
            }
        }
        let u = [b[0] + self.jr[0] * th[0], b[1] + self.jr[1] * th[1]];
        for m in 0..p.n {
            let acc = self.pa[m] - p.dinv[m] * (p.h[0][m] * u[0] + p.h[1][m] * u[1]);
            self.pa[m] = acc;
            self.pv[m] += half * acc;
            self.px[m] += quarter * acc;
        }
        self.look += 1;
        if self.look >= LOOK {
            self.look = 0;
            self.rest_if_still(p, s);
        }
        self.heard(ctx)
    }

    /// What the pickup reads now.
    #[inline]
    fn heard(&self, ctx: &Ctx) -> [f64; 2] {
        let (p, s) = (ctx.plate, ctx.stick);
        // (A stick's modes all leave a pull with the same acceleration: its "air" is scaled
        // down to sit with the others.)
        let scale = match ctx.sense {
            Sense::Position => self.reference,
            Sense::Velocity => 1.0,
            Sense::Air if ctx.on_stick => 0.15 / self.reference,
            Sense::Air => 1.0 / self.reference,
        };
        let mut out = [0.0; 2];
        if ctx.on_stick {
            let read = match ctx.sense {
                Sense::Position => &self.sx,
                Sense::Velocity => &self.sv,
                Sense::Air => &self.sa,
            };
            let mut way = [0.0; 2];
            for (way, read) in way.iter_mut().zip(read) {
                *way = s.out.iter().zip(read).take(self.ns).map(|(o, r)| o * r).sum();
            }
            for (c, o) in out.iter_mut().enumerate() {
                *o = scale * (s.lean[c][0] * way[0] + s.lean[c][1] * way[1]);
            }
        } else {
            let read = match ctx.sense {
                Sense::Position => &self.px,
                Sense::Velocity => &self.pv,
                Sense::Air => &self.pa,
            };
            for (out, heard) in out.iter_mut().zip(&p.out) {
                *out = scale * heard.iter().zip(read).take(p.n).map(|(o, r)| o * r).sum::<f64>();
            }
        }
        out
    }

    /// The energy in it: the modes' own, and the stick's as it turns with the plate.
    pub fn energy(&self, plate: &Plate, stick: &Stick) -> f64 {
        let mut e = 0.0;
        let mut turning = [0.0; 2];
        for m in 0..plate.n {
            e += self.pv[m] * self.pv[m] + plate.k[m] * self.px[m] * self.px[m];
            turning[0] += plate.h[0][m] * self.pv[m];
            turning[1] += plate.h[1][m] * self.pv[m];
        }
        for (a, turning) in turning.iter().enumerate() {
            let mut swing = 0.0;
            for n in 0..self.ns {
                e += self.sv[a][n] * self.sv[a][n] + self.sk[a][n] * self.sx[a][n] * self.sx[a][n];
                swing += stick.g[n] * self.sv[a][n];
            }
            e += 2.0 * turning * swing + stick.j * turning * turning;
        }
        0.5 * e
    }

    /// At rest once nearly nothing moves and no knock is under way.
    fn rest_if_still(&mut self, plate: &Plate, stick: &Stick) {
        if self.pulse.0 < self.pulse.1 {
            return;
        }
        let e = self.energy(plate, stick);
        if e.is_nan() || e < REST {
            self.clear();
            self.active = false;
            self.held = false;
        }
    }
}

/// How much of a push `cycles` of a mode long reaches that mode (1 for a push much shorter than
/// the mode's period, falling away as it gets longer): the raised cosine's spectrum, squared.
pub fn pulse_share(cycles: f64) -> f64 {
    let x = cycles.abs();
    if x < 1e-6 {
        return 1.0;
    }
    let lobe = if (x - 1.0).abs() < 1e-6 { 0.5 } else { (std::f64::consts::PI * x).sin() / (std::f64::consts::PI * x) / (1.0 - x * x) };
    lobe * lobe
}
