//! Tangential physics (tangents fork; not upstream): an imaginary ball that follows a curve.
//!
//! While a curve plays, a ball moves along it. It lives in the curve's VALUE axis only (a
//! pitch, a modulation's 0…1) and marches with musical time, so its path is again a function
//! of time: position `y`, velocity `v`, the curve `c(t)`. With every setting at its default it
//! is the curve, bit for bit ([`Physics::is_default`]: the caller does not run the ball at all).
//!
//! **Units.** Time is in beats (quarter notes): the feel scales with the tempo, so an overshoot
//! lasts the same part of a bar at any tempo, a bounce renders what playback plays without a
//! tempo in sight, and a tempo change does not re-solve anything. Values are in *extents*: 1 is
//! the source's own vertical extent (a modulation signal's 0…1; a canvas shape's height, at
//! least [`MIN_EXTENT`] scale degrees, see the app). The ball may leave the curve by half an
//! extent either way (`lo`, `hi`: the range edges, where it bounces softly).
//!
//! **The model**, each sub-step of [`SUBSTEP`] beats (`s = y − c`, the distance from the curve):
//!
//! ```text
//! m·y'' = k(s)·(c − y) + b_rel·(c' − y') − b·y' + f_g
//! k(s)  = A·κ·(1 − |G| + |G|·(FAR + (1 − FAR) / (1 + (s / REACH)²)))
//!                                             a magnet: under gravity strong near the curve
//!                                             and weak away (so the ball can fall off and be
//!                                             caught again); without gravity a plain spring
//! m     = κ·(P / 2π)²,  P = PERIOD_MAX · I²     the swing's period at attraction 1, in beats
//! b     = 2·ζ(F)·√(m·κ),  ζ(F) = ZETA_LO · (ZETA_HI / ZETA_LO)^F   drag, against the value axis
//! b_rel = κ·TAU0·(1 − I)⁸                       a little grip on the curve (only felt near I = 0)
//! f_g   = G · SAG · ((1 − A) + A · I)            gravity: none on a rigid ball (I = 0, A = 1)
//! ```
//!
//! integrated semi-implicitly (backward Euler with the magnet's secant stiffness and the drag
//! taken at the start of the step), which is stable for every setting and step: the step's
//! denominator `m + h·(b + b_rel) + h²·k` is always above 0. Then the edges: past `lo` or `hi`
//! the ball is reflected back by half the overshoot and its velocity reversed and halved.
//!
//! **The four settings** (each 0…1 but gravity, −1…1):
//! - *inertia* `I` (default 0): the ball's mass. At 0 it rides the curve exactly. Raised, it
//!   lags, cuts corners and overshoots: at a bend it carries on along the curve's old tangent
//!   and swings back (period up to [`PERIOD_MAX`] beats at 1; a beat at 0.5, a sixteenth at
//!   0.25).
//! - *friction* `F` (default [`DEFAULT_FRICTION`], a damping ratio of about 0.35: one
//!   clear overshoot): low rings on (many swings), high is a slow, smooth glide (a lag on slopes).
//!   Inert at inertia 0 (nothing moves on its own to damp).
//! - *gravity* `G` (default 0): a steady pull, down below 0, up above. The magnet holds the
//!   ball under it, sagging below (floating above) the curve; a strong pull or a weak magnet
//!   lets it fall away and be caught again where the curve comes back. Inert at inertia 0 with
//!   attraction 1 (a rigid ball: the defaults).
//! - *attraction* `A` (default 1): the magnet's strength. Lower, gravity and the swing carry the
//!   ball further and it comes back more slowly; at 0 nothing pulls it back: it is free (gravity
//!   drops it to an edge, where it settles; without gravity it keeps where it got to). At
//!   inertia 0 it only matters with gravity (a massless ball has nothing else to resist).
//!
//! **Determinism.** A path is a pure function of the curve sampled on a fixed grid and the
//! settings: [`Ball::advance`] splits every interval into the same sub-steps whoever calls it,
//! so a path rendered whole, point by point or in blocks of any size is the same, bit for bit.
//! Settings may change between intervals (automation, modulation): the state (y, v) carries
//! on, so the path stays continuous.
//!
//! **Start.** A ball starts on the curve, moving with it ([`Ball::riding`]); [`periodic_path`]
//! renders a looping curve with the state carried across its wrap (it plays the loop
//! [`WARM_PASSES`] times first and keeps the last pass, so the wrap is seamless once the
//! motion has settled within a pass).
//!
//! Everything here is allocation-free and `f64` inside.

/// The integration step, in beats (a 96th of a quarter's quarter: 384 a beat).
pub const SUBSTEP: f64 = 1.0 / 384.0;
/// The swing's period at inertia 1 and attraction 1, in beats.
pub const PERIOD_MAX: f64 = 4.0;
/// Gravity's pull at 1, in the magnet's units (κ = 1): sags of about a tenth of an extent at
/// half gravity and half attraction, and a fall when the pull beats the magnet's hold (at most
/// about `A · REACH / 2`).
pub const SAG: f64 = 0.2;
/// Where the magnet's near pull is strongest, in extents.
pub const REACH: f64 = 0.35;
/// The share of the magnet's stiffness that is left far from the curve (so a lost ball always
/// comes back, slowly).
pub const FAR: f64 = 0.02;
/// The grip on the curve at inertia 0 (a time constant in beats: how fast a massless ball
/// under gravity settles).
pub const TAU0: f64 = 1.0 / 16.0;
/// The damping ratio at friction 0 and at 1.
pub const ZETA_LO: f64 = 0.03;
pub const ZETA_HI: f64 = 4.0;
/// Friction's default: a damping ratio of about 0.35 (one clear overshoot, a small second).
pub const DEFAULT_FRICTION: f32 = 0.5;
/// How much of its speed a ball keeps at an edge.
pub const BOUNCE: f64 = 0.5;
/// How far past the curve's extent the ball may go, each way (extents).
pub const MARGIN: f64 = 0.5;
/// The loop plays this many times before [`periodic_path`] keeps one.
pub const WARM_PASSES: usize = 2;
/// … and for at least this many beats: a short loop (a bar) has settled too, and plays as the same
/// loop laid out several times over.
pub const WARM_BEATS: f64 = 24.0;
/// The most sub-steps one interval of [`Ball::advance`] takes (a longer one takes longer steps:
/// still stable, only coarser).
pub const MAX_SUBSTEPS: usize = 4096;

/// One of the four settings.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Param {
    Gravity,
    Inertia,
    Friction,
    Attraction,
}

impl Param {
    pub const ALL: [Param; 4] = [Param::Gravity, Param::Inertia, Param::Friction, Param::Attraction];

    pub fn name(self) -> &'static str {
        match self {
            Param::Gravity => "gravity",
            Param::Inertia => "inertia",
            Param::Friction => "friction",
            Param::Attraction => "attraction",
        }
    }

    /// Its range (gravity is bipolar).
    pub fn range(self) -> (f32, f32) {
        match self {
            Param::Gravity => (-1.0, 1.0),
            _ => (0.0, 1.0),
        }
    }

    pub fn default_value(self) -> f32 {
        Physics::default().get(self)
    }

    /// Its index (0…3), for stable ids.
    pub fn index(self) -> u8 {
        match self {
            Param::Gravity => 0,
            Param::Inertia => 1,
            Param::Friction => 2,
            Param::Attraction => 3,
        }
    }

    pub fn from_index(i: u8) -> Option<Param> {
        Param::ALL.get(usize::from(i)).copied()
    }
}

/// The ball's settings (see the module notes).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Physics {
    /// −1 (down) … 1 (up); 0 off.
    pub gravity: f32,
    pub inertia: f32,
    pub friction: f32,
    pub attraction: f32,
}

impl Default for Physics {
    fn default() -> Physics {
        Physics { gravity: 0.0, inertia: 0.0, friction: DEFAULT_FRICTION, attraction: 1.0 }
    }
}

impl Physics {
    /// Every setting at its default: the ball is the curve (do not run it).
    pub fn is_default(&self) -> bool {
        *self == Physics::default()
    }

    pub fn get(&self, p: Param) -> f32 {
        match p {
            Param::Gravity => self.gravity,
            Param::Inertia => self.inertia,
            Param::Friction => self.friction,
            Param::Attraction => self.attraction,
        }
    }

    /// The same with `p` at `v` (clamped to its range).
    pub fn with(mut self, p: Param, v: f32) -> Physics {
        let (lo, hi) = p.range();
        let v = if v.is_finite() { v.clamp(lo, hi) } else { p.default_value() };
        match p {
            Param::Gravity => self.gravity = v,
            Param::Inertia => self.inertia = v,
            Param::Friction => self.friction = v,
            Param::Attraction => self.attraction = v,
        }
        self
    }

    /// Within range, a number where there was none.
    pub fn sane(&self) -> Physics {
        Param::ALL.iter().fold(Physics::default(), |p, &k| p.with(k, self.get(k)))
    }
}

/// The damping ratio at friction `f`.
pub fn zeta(f: f32) -> f64 {
    ZETA_LO * (ZETA_HI / ZETA_LO).powf(f64::from(f.clamp(0.0, 1.0)))
}

/// The swing's period at inertia `i` (beats; 0 at 0).
pub fn period(i: f32) -> f64 {
    let i = f64::from(i.clamp(0.0, 1.0));
    PERIOD_MAX * i * i
}

/// The model's coefficients for one setting (see the module notes).
#[derive(Clone, Copy, Debug)]
struct Coef {
    m: f64,
    /// The magnet's stiffness near the curve (A·κ).
    k: f64,
    b: f64,
    b_rel: f64,
    fg: f64,
    /// How much the magnet weakens away from the curve: gravity's strength (0…1).
    pull: f64,
}

fn coef(p: &Physics) -> Coef {
    let p = p.sane();
    let (i, a, g) = (f64::from(p.inertia), f64::from(p.attraction), f64::from(p.gravity));
    let w = period(p.inertia) / std::f64::consts::TAU;
    let m = w * w;
    let b = 2.0 * zeta(p.friction) * m.sqrt();
    let b_rel = TAU0 * (1.0 - i).powi(8);
    let fg = g * SAG * ((1.0 - a) + a * i);
    Coef { m, k: a, b, b_rel, fg, pull: g.abs() }
}

/// The ball: where it is, how fast it moves (extents a beat), and the curve where it is.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Ball {
    pub y: f64,
    pub v: f64,
    /// The source at the ball's time (the start of the next interval).
    pub c: f64,
}

impl Ball {
    /// On the curve at `c`, moving with it (`slope`: the curve's, extents a beat).
    pub fn riding(c: f64, slope: f64) -> Ball {
        let c = if c.is_finite() { c } else { 0.0 };
        Ball { y: c, v: if slope.is_finite() { slope } else { 0.0 }, c }
    }

    /// One sub-step of `h` beats to where the curve is `c1`, within `lo … hi`.
    fn step(&mut self, c1: f64, h: f64, q: &Coef, lo: f64, hi: f64) {
        let cv = (c1 - self.c) / h;
        // A massless ball on the curve with nothing pulling it off rides it exactly.
        if q.m == 0.0 && q.fg == 0.0 && self.y == self.c {
            *self = Ball { y: c1, v: cv, c: c1 };
            return;
        }
        let s = self.y - self.c;
        let near = FAR + (1.0 - FAR) / (1.0 + (s / REACH) * (s / REACH));
        let k = q.k * (1.0 - q.pull + q.pull * near);
        let den = q.m + h * (q.b + q.b_rel) + h * h * k;
        let mut v = (q.m * self.v + h * (k * (c1 - self.y) + q.b_rel * cv + q.fg)) / den;
        let mut y = self.y + h * v;
        if y < lo {
            y = lo + (lo - y) * BOUNCE;
            v = v.abs() * BOUNCE;
        } else if y > hi {
            y = hi - (y - hi) * BOUNCE;
            v = -v.abs() * BOUNCE;
        }
        y = y.clamp(lo, hi);
        if !y.is_finite() || !v.is_finite() {
            y = c1.clamp(lo, hi);
            v = 0.0;
        }
        *self = Ball { y, v, c: c1 };
    }

    /// Moves on `dt` beats to where the curve is `c1` (linear from where it was), in sub-steps
    /// of at most [`SUBSTEP`] (the same split for the same `dt`, whoever calls), under `p`,
    /// within `lo … hi`: where the ball is then.
    pub fn advance(&mut self, c1: f64, dt: f64, p: &Physics, lo: f64, hi: f64) -> f64 {
        let c1 = if c1.is_finite() { c1 } else { self.c };
        if dt.is_nan() || dt <= 0.0 || !dt.is_finite() {
            self.c = c1;
            return self.y;
        }
        let n = ((dt / SUBSTEP).ceil() as usize).clamp(1, MAX_SUBSTEPS);
        let h = dt / n as f64;
        let q = coef(p);
        let c0 = self.c;
        for j in 1..=n {
            let c = if j == n { c1 } else { c0 + (c1 - c0) * j as f64 / n as f64 };
            self.step(c, h, &q, lo, hi);
        }
        self.y
    }
}

/// The ball's path along `src` (points `beats_per_point` apart), under the settings `at(k)`
/// for the interval ending at point `k`, into `out` (as long as `src`; values in `src`'s
/// units, between `src`'s extent widened by [`MARGIN`] each way: `lo … hi` given). Starts on
/// the curve, moving with it. All defaults throughout: `src` itself, untouched.
pub fn path_with(src: &[f32], beats_per_point: f64, at: impl Fn(usize) -> Physics, lo: f64, hi: f64, out: &mut [f32]) {
    let n = src.len().min(out.len());
    if n == 0 {
        return;
    }
    if (0..n).all(|k| at(k).is_default()) {
        out[..n].copy_from_slice(&src[..n]);
        return;
    }
    let slope = if n > 1 { f64::from(src[1] - src[0]) / beats_per_point } else { 0.0 };
    let mut ball = Ball::riding(f64::from(src[0]), slope);
    out[0] = src[0];
    for k in 1..n {
        out[k] = ball.advance(f64::from(src[k]), beats_per_point, &at(k), lo, hi) as f32;
    }
}

/// [`path_with`] under fixed settings.
pub fn path(src: &[f32], beats_per_point: f64, p: &Physics, lo: f64, hi: f64, out: &mut [f32]) {
    path_with(src, beats_per_point, |_| *p, lo, hi, out);
}

/// The ball's path along a looping `src` (one cycle, points `beats_per_point` apart, the last
/// point followed by the first): the loop played [`WARM_PASSES`] times first (and [`WARM_BEATS`]) so the
/// state is carried across the wrap; the settings `at(k)` for the interval ending at point `k`. All
/// defaults: `src` itself.
pub fn periodic_path(src: &[f32], beats_per_point: f64, at: impl Fn(usize) -> Physics, lo: f64, hi: f64, out: &mut [f32]) {
    let n = src.len().min(out.len());
    if n == 0 {
        return;
    }
    if (0..n).all(|k| at(k).is_default()) {
        out[..n].copy_from_slice(&src[..n]);
        return;
    }
    let slope = if n > 1 { f64::from(src[1] - src[0]) / beats_per_point } else { 0.0 };
    let mut ball = Ball::riding(f64::from(src[0]), slope);
    let warm = WARM_PASSES.max((WARM_BEATS / (n as f64 * beats_per_point).max(1e-3)).ceil().min(1000.0) as usize);
    for pass in 0..=warm {
        for k in 0..n {
            // Point 0 of a pass follows the previous pass's last point.
            let first = pass == 0 && k == 0;
            let y = if first { ball.y } else { ball.advance(f64::from(src[k]), beats_per_point, &at(k), lo, hi) };
            if pass == warm {
                out[k] = y as f32;
            }
        }
    }
}

#[cfg(test)]
#[path = "physics_tests.rs"]
mod tests;
