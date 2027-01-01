//! The bodies' modes: which there are, where they ring, and how much a place moves in each.
//!
//! The plate and the stick are tg-pop's (see [`super::super::pop::model`] for their physics); a
//! bar is one side of that plate, a string is stiff and under tension, a cymbal is its own ([`super::cymbal`]). Two things are added for
//! large plates, which have thousands of modes below the top of hearing:
//! - the free-free beam's shapes go on past the sixth with their large-order form (exact to a
//!   few parts in ten thousand there);
//! - where there are more modes than the budget allows, the low ones are all kept and the high
//!   ones thinned, evenly in pitch and in direction, each kept one made as much louder as what
//!   it stands for (see [`Modes::list`]). A room's reverb does the same to the ear: above a few
//!   per critical band, more cannot be told from fewer.
//!
//! Shapes have a mean square of 1 over the body, so a place's loudness does not hang on size.

use super::super::pop::model::{self, POISSON, PlateSpec};
use super::cymbal::{self, SHAPES, TABLE, on_it};
use super::formed::{Ask, Solver};
use super::mics::SOUND;
use super::{Body, Kind};
use std::f64::consts::{PI, TAU};

/// The most shapes along one side.
pub const ALONG: usize = 256;
/// The most modes of a body looked at before the budget is kept.
const LOOKED_AT: usize = 4096;
/// Where a plate's thinned modes end (rad/s): what is above is hardly heard and soon gone.
const HIGHEST: f64 = TAU * 16_000.0;
/// The shapes along a side the springs are reckoned into: past these the stiffest are nothing
/// against the body itself.
const HELD: usize = 32;
/// The shapes of a body at most: a plate's along a side, or a cymbal's.
const ROOM: usize = if SHAPES > ALONG { SHAPES } else { ALONG };
/// The seats kept empty between a body's low modes and its thinned ones, whose numbers go up and
/// down with its size: none is handed from one kind to the other while it still sounds.
pub const GAP: usize = 64;
/// How far a string is stretched, as a share of its length (what sets its tension).
const STRETCH: f64 = 0.003;
/// A microphone's patch: how far from its middle it still hears, as a share of the side.
pub const PATCH: f64 = 0.18;
/// How far up (`λ`) a cymbal's shapes are mixed where only its lowest modes are asked for.
const FEW: f64 = 26.0;
/// The same on a cymbal: places about its middle, and how much each counts.
const ROUND_PATCH: [(f32, f32, f32); 5] = {
    let p = PATCH as f32;
    [(0.0, 0.0, 0.4), (p, 0.0, 0.15), (-p, 0.0, 0.15), (0.0, p, 0.15), (0.0, -p, 0.15)]
};

/// One mode: the frequency it has of its own (rad/s), its shapes along the two sides (a cymbal's: its shape
/// of the table, and which of the pair it is), how far
/// the springs under the body reach into it (the sum over them of its shape squared, over the
/// mass), how many modes it stands for, and its seat: the number it keeps while the body changes a
/// little at a time (below its body's budget and [`GAP`]).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Mode {
    pub omega: f64,
    pub i: u16,
    pub j: u16,
    pub held: f64,
    pub stands_for: f32,
    pub seat: u16,
}

impl Mode {
    /// Where it rings (rad/s) on springs of `stiffness` (N/m) with the body stiffened to
    /// `stiffer` times its own frequencies.
    pub fn rings(&self, stiffness: f64, stiffer: f64) -> f64 {
        let own = self.omega * stiffer;
        (own * own + stiffness * self.held).sqrt()
    }
}

/// A body's sizes in metres and its elastic numbers.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Form {
    pub kind: Kind,
    pub spec: PlateSpec,
    pub mass: f64,
    /// The lowest mode that is not a motion as a whole, rad/s.
    pub low: f64,
}

/// What air sets against what moves it, kg / (m² s).
const AIRS: f64 = 413.0;
/// What a cymbal's felts set against it at each of the four places, N s / m, and how far up (rad/s).
const FELT: f64 = 12.0;
const SQUEEZED: f64 = TAU * 2000.0;

impl Form {
    pub fn of(b: &Body) -> Form {
        let a = f64::from(b.size.max(0.1)) * 0.01;
        // (A round one: as wide as has its area.)
        let wide = if b.kind == Kind::Cymbal { a * PI / 4.0 } else { a / f64::from(b.shape.max(0.05)) };
        let spec = PlateSpec {
            a,
            b: wide,
            h: f64::from(b.thickness.max(0.001)) * 0.001,
            e: f64::from(b.stuff.stiffness.max(1e-4)) * 1e9,
            rho: f64::from(b.stuff.density.max(1.0)),
        };
        let mass = match b.kind {
            Kind::Stick | Kind::String => model::stick_mass(spec.rho, spec.a, spec.h),
            _ => spec.mass(),
        }
        .max(1e-9);
        let mut f = Form { kind: b.kind, spec, mass, low: TAU };
        f.low = match b.kind {
            Kind::Plate => [(1, 1), (2, 0), (0, 2)].into_iter().map(|(i, j)| f.omega(i, j)).fold(f64::MAX, f64::min),
            Kind::Bar => f.omega(2, 0),
            Kind::Cymbal => f.omega(cymbal::LOWEST, 0),
            _ => f.omega(0, 0),
        };
        f
    }

    /// The frequency of the mode with shapes `i` and `j`, rad/s (for a stick and a string `j` is
    /// the way it swings, and changes nothing).
    pub fn omega(&self, i: usize, j: usize) -> f64 {
        let s = &self.spec;
        match self.kind {
            Kind::None => 0.0,
            Kind::Plate => s.omega(i, j),
            // (As it would be flat and even: what its form makes of that is for its `Modes` to say.)
            Kind::Cymbal => TABLE.shapes.get(i).map_or(0.0, |shape| self.bends() * (2.0 * shape.lambda / s.a).powi(2)),
            Kind::Bar => {
                let b = beta(i);
                b * b / (s.a * s.a) * s.h / 12f64.sqrt() * (s.e / s.rho).sqrt()
            }
            Kind::Stick => {
                let w = model::stick_omega(s.e, s.rho, s.a, s.h);
                if i < model::STICK_MODES { w * model::stick_ratio(i) } else { 0.0 }
            }
            Kind::String => {
                let n = (i + 1) as f64;
                let stiff = PI * PI * s.h * s.h / (16.0 * STRETCH * s.a * s.a);
                n * PI / s.a * (s.e * STRETCH / s.rho).sqrt() * (1.0 + stiff * n * n).sqrt()
            }
        }
    }

    /// A plate's `ω / k²` (k the wave number of what runs over it).
    fn bends(&self) -> f64 {
        let s = &self.spec;
        let d = s.e * s.h.powi(3) / (12.0 * (1.0 - POISSON * POISSON));
        (d / (s.rho * s.h)).sqrt().max(1e-12)
    }

    /// A cymbal's thickness over its radius, and how many of its radii sound runs in a second.
    fn round(&self) -> (f64, f64) {
        let radius = 0.5 * self.spec.a;
        (self.spec.h / radius, (self.spec.e / self.spec.rho).sqrt() / radius)
    }

    /// What the air takes of a cymbal's shape a second, which `sent` is how much it sends of (see [`Solver::sent`]),
    /// and the felts it is held between in its middle, which reach into it by `held`, at `w` (rad/s).
    pub fn takes(&self, w: f64, sent: f64, held: f64) -> f64 {
        if self.kind != Kind::Cymbal {
            return 0.0;
        }
        // (Felt is a brake only as far up as it is squeezed: above that it is a weight that stays where it is.)
        2.0 * AIRS * self.spec.a * self.spec.b / self.mass * sent + FELT * held / (1.0 + (w / SQUEEZED).powi(4))
    }

    /// How far the springs in from the ends by `place` reach into each shape along a side: the sum
    /// over them of the shape squared.
    fn held(&self, place: f64) -> [f64; HELD] {
        std::array::from_fn(|i| match self.kind {
            Kind::Plate | Kind::Bar => side(i, place).powi(2) + side(i, 1.0 - place).powi(2),
            _ => 0.0,
        })
    }
}

/// `β` of a free-free side's shape `i` (0 for the two rigid ones).
fn beta(i: usize) -> f64 {
    match i {
        0 | 1 => 0.0,
        2 => 4.730_040_744_862_704,
        _ => (i as f64 - 0.5) * PI,
    }
}

/// A free-free side's shape `i` at `xi`, of mean square 1.
pub fn side(i: usize, xi: f64) -> f64 {
    let xi = xi.clamp(0.0, 1.0);
    if i < model::SIDE {
        return model::side_shape(i, xi).0;
    }
    // Far from the other end only this end's bulge is left; the shape is even or odd about the
    // middle.
    let (near, odd) = if xi <= 0.5 { (xi, false) } else { (1.0 - xi, i % 2 == 1) };
    let x = beta(i) * near;
    let v = x.cos() - x.sin() + (-x).exp();
    if odd { -v } else { v }
}

/// How much a body moves at a place in each shape: along it (`x`) and across it (`y`). On a cymbal (`round`)
/// a shape is not one of each: the first of each pair is in `x`, the second in `y`.
#[derive(Clone)]
pub struct Reach {
    pub x: Vec<f32>,
    pub y: Vec<f32>,
    round: bool,
}

impl Default for Reach {
    fn default() -> Self {
        Reach { x: vec![0.0; ROOM], y: vec![0.0; ROOM], round: false }
    }
}

impl Reach {
    /// Reads the shapes at `(x, y)` of a body of `kind`, up to `n` along each side; `patch`: over
    /// one about it (a microphone's), not at the point; `formed`: how it is formed, if it is a cymbal.
    pub fn read(&mut self, kind: Kind, (x, y): (f32, f32), n: usize, patch: bool, formed: &Solver) {
        self.round = kind == Kind::Cymbal;
        if self.round {
            // (All of them: each is mixed of those with as many lines.)
            let n = TABLE.shapes.len().min(ROOM);
            let (first, second) = (&mut self.x[..n], &mut self.y[..n]);
            first.fill(0.0);
            second.fill(0.0);
            let spots: &[(f32, f32, f32)] = if patch { &ROUND_PATCH } else { &[(0.0, 0.0, 1.0)] };
            for (dx, dy, by) in spots {
                TABLE.read(on_it(x + dx, y + dy), *by, first, second);
            }
            formed.mix(first);
            formed.mix(second);
            return;
        }
        let (x, y) = (f64::from(x), f64::from(y));
        let over = |shape: &dyn Fn(f64) -> f64, at: f64| {
            if patch { 0.25 * (shape((at - PATCH).max(0.0)) + shape((at + PATCH).min(1.0))) + 0.5 * shape(at) } else { shape(at) }
        };
        let n = n.min(ALONG);
        for (i, v) in self.x.iter_mut().enumerate().take(n) {
            *v = match kind {
                Kind::Plate | Kind::Bar => over(&|at| side(i, at), x) as f32,
                Kind::Stick if i < model::STICK_MODES => model::stick_shape(i, x) as f32,
                Kind::String => over(&|at| 2f64.sqrt() * ((i + 1) as f64 * PI * at.clamp(0.0, 1.0)).sin(), x) as f32,
                _ => 0.0,
            };
        }
        let lean = (y.clamp(0.0, 1.0) - 0.5) * PI;
        for (j, v) in self.y.iter_mut().enumerate().take(n) {
            *v = match (kind, j) {
                (Kind::Plate, _) => over(&|at| side(j, at), y) as f32,
                (Kind::Stick, 0) => lean.cos() as f32,
                (Kind::Stick, 1) => lean.sin() as f32,
                (Kind::Bar | Kind::String, 0) => 1.0,
                _ => 0.0,
            };
        }
    }

    #[inline]
    pub fn at(&self, m: &Mode) -> f32 {
        let get = |v: &[f32], i: u16| v.get(usize::from(i)).copied().unwrap_or(0.0);
        if self.round {
            return get(if m.j == 0 { &self.x } else { &self.y }, m.i);
        }
        get(&self.x, m.i) * get(&self.y, m.j)
    }
}

/// How far up (rad/s) all of a sheet's modes are kept, `dense` in every rad/s, so that as many in every octave
/// from there to `top` come to no more than `budget`.
fn knee(dense: f64, top: f64, budget: usize) -> f64 {
    if dense * top <= 0.8 * budget as f64 {
        return top;
    }
    let (mut lo, mut hi) = (1e-3 * top, top);
    for _ in 0..40 {
        let mid = 0.5 * (lo + hi);
        if dense * mid * (1.0 + (top / mid).ln()) > budget as f64 { hi = mid } else { lo = mid }
    }
    lo
}

/// A body's modes, low to high, the room for them made once.
pub struct Modes {
    pub list: Vec<Mode>,
    /// What a cymbal's form makes of its modes.
    pub formed: Solver,
}

impl Default for Modes {
    fn default() -> Self {
        Modes { list: Vec::with_capacity(LOOKED_AT), formed: Solver::default() }
    }
}

impl Modes {
    /// Goes on working out what `b`'s form makes of it, if it is a cymbal: a step of it, or all (`whole`).
    /// Says whether anything may be other than it was. `lowest`: only a few modes are asked for.
    pub fn form(&mut self, b: &Body, lowest: bool, whole: bool) -> bool {
        if b.kind != Kind::Cymbal {
            return false;
        }
        let f = Form::of(b);
        let swift = (f.spec.e / f.spec.rho).sqrt() / f64::from(SOUND);
        self.formed.ask(Ask { formed: b.formed, thin: f.round().0, to: if lowest { FEW } else { f64::MAX }, swift });
        let busy = self.formed.busy();
        if whole {
            self.formed.finish();
        } else if busy {
            self.formed.step();
        }
        busy
    }

    /// The lowest tone of the body whose form is `f`, rad/s.
    pub fn low(&self, f: &Form) -> f64 {
        if f.kind != Kind::Cymbal {
            return f.low;
        }
        let (thin, speed) = f.round();
        self.formed.omega(cymbal::LOWEST, thin, speed)
    }

    /// The modes of `b` below `top` (rad/s), at most `budget`: every one while they fit, else
    /// the low ones and a thinned share of the high ones. With `lowest` only the low ones.
    pub fn fill(&mut self, b: &Body, top: f64, budget: usize, lowest: bool) {
        self.list.clear();
        let f = Form::of(b);
        let budget = budget.clamp(1, LOOKED_AT / 2);
        match b.kind {
            Kind::None => {}
            Kind::Plate => self.plate(&f, top, budget, lowest),
            Kind::Cymbal => self.cymbal(&f, top, budget, lowest, 0.01 * f64::from(b.formed.uneven)),
            Kind::Bar | Kind::String => {
                for i in 0..budget.min(ALONG) {
                    let omega = f.omega(i, 0);
                    if omega >= top {
                        break;
                    }
                    self.push(omega, i, 0, 1.0);
                }
            }
            Kind::Stick => {
                for i in 0..model::STICK_MODES {
                    for j in 0..2 {
                        let omega = f.omega(i, j);
                        if omega < top && self.list.len() < budget {
                            self.push(omega, i, j, 1.0);
                        }
                    }
                }
            }
        }
        if b.kind == Kind::Cymbal {
            let formed = &self.formed;
            self.list.iter_mut().for_each(|m| m.held = formed.held(usize::from(m.i)) / f.mass);
            return;
        }
        // The springs under it hold every mode by how far it moves them, the motions as a whole
        // by nothing else.
        let held = f.held(f64::from(b.springs.place));
        for m in &mut self.list {
            if let (Some(x), Some(y)) = (held.get(usize::from(m.i)), held.get(usize::from(m.j))) {
                m.held = x * if b.kind == Kind::Plate { *y } else { 1.0 } / f.mass;
            }
        }
    }

    /// One more than the highest shape in use along either side.
    pub fn along(&self) -> usize {
        self.list.iter().map(|m| usize::from(m.i.max(m.j)) + 1).max().unwrap_or(0)
    }

    fn push(&mut self, omega: f64, i: usize, j: usize, stands_for: f32) {
        if self.list.len() < self.list.capacity() && omega.is_finite() {
            self.list.push(Mode { omega, i: i.min(ROOM - 1) as u16, j: j.min(ROOM - 1) as u16, held: 0.0, stands_for, seat: self.list.len() as u16 });
        }
    }

    fn plate(&mut self, f: &Form, top: f64, budget: usize, lowest: bool) {
        let top = if lowest { top } else { top.min(HIGHEST) };
        let s = &f.spec;
        // `ω = stiff · k²`; a plate has `dense` modes in every rad/s, however high.
        let stiff = f.bends();
        let dense = s.a * s.b / (4.0 * PI * stiff);
        let knee = if lowest { top } else { knee(dense, top, budget) };
        let look_to = if lowest { (2.0 * budget as f64 / dense + 4.0 * f.low).min(top) } else { knee };
        for i in 0..ALONG {
            if i > 1 && f.omega(i, 0) >= look_to {
                break;
            }
            for j in 0..ALONG {
                let omega = f.omega(i, j);
                if omega >= look_to && j > 1 {
                    break;
                }
                if omega < look_to {
                    self.push(omega, i, j, 1.0);
                }
            }
        }
        // (Those as good as alike, as the motions as a whole or a square's two ways round, always the same way
        // round: what is computed of them differs by a hair from size to size, and each keeps its seat.)
        let place = |m: &Mode| ((m.omega / f.low * 1e6).round() as u64, m.i, m.j);
        self.list.sort_unstable_by_key(place);
        self.list.truncate(budget);
        self.list.iter_mut().enumerate().for_each(|(i, m)| m.seat = i as u16);
        // (No more than there are up there.)
        let left = (budget - self.list.len()).min((dense * (top - knee)) as usize);
        if knee >= top || left == 0 {
            return;
        }
        // The rest: evenly in pitch from the knee to the top, the direction by the golden ratio. They sit
        // from the last seat down: when there is one more or less of them, it is the highest.
        let span = (top / knee).ln();
        for n in 0..left {
            let want = knee * (span * (n as f64 + 0.5) / left as f64).exp();
            let k = (want / stiff).sqrt();
            let way = 0.5 * PI * (0.5 + n as f64 * 0.618_033_988_749_895).fract();
            let nearest = |k: f64, side: f64| ((k * side / PI + 0.5).round().max(0.0) as usize).min(ALONG - 1);
            let (i, j) = (nearest(k * way.cos(), s.a), nearest(k * way.sin(), s.b));
            let omega = f.omega(i, j);
            if omega < top && omega > 0.5 * knee {
                self.push(omega, i, j, (dense * want * span / left as f64).max(1.0) as f32);
                if let Some(m) = self.list.last_mut() {
                    m.seat = (budget + GAP - 1 - n) as u16;
                }
            }
        }
    }

    /// A cymbal's: as a plate's, but that its shapes come from a table, low to high as they would be flat. That
    /// order, and so each one's seat, no size changes.
    fn cymbal(&mut self, f: &Form, top: f64, budget: usize, lowest: bool, uneven: f64) {
        let top = if lowest { top } else { top.min(HIGHEST) };
        let ((thin, speed), table) = (f.round(), &TABLE.shapes);
        let dense = f.spec.a * f.spec.b / (4.0 * PI * f.bends());
        let knee = if lowest { top } else { knee(dense, top, budget) };
        let mut seat = 0;
        'all: for (i, s) in table.iter().enumerate() {
            if f.omega(i, 0) >= knee {
                break;
            }
            let omega = self.formed.omega(i, thin, speed);
            for way in 0..if s.lines == 0 { 1 } else { 2 } {
                if seat == budget {
                    break 'all;
                }
                let omega = omega * s.apart(way == 1, uneven);
                if omega < top {
                    self.push(omega, i, way, 1.0);
                    if let Some(m) = self.list.last_mut() {
                        m.seat = seat as u16;
                    }
                }
                seat += 1;
            }
        }
        let left = (budget - seat).min((dense * (top - knee)) as usize);
        if knee >= top || left == 0 {
            return;
        }
        // The rest as a plate's, each with the look of one of the table's finer shapes: up here it
        // only matters that no two are alike.
        let span = (top / knee).ln();
        let fine = table.len() / 2;
        for n in 0..left {
            let omega = knee * (span * (n as f64 + 0.5) / left as f64).exp();
            let i = fine + ((n as f64 * 0.618_033_988_749_895).fract() * (table.len() - fine) as f64) as usize;
            let way = if table[i].lines == 0 { 0 } else { n % 2 };
            self.push(omega, i, way, (dense * omega * span / left as f64).max(1.0) as f32);
            if let Some(m) = self.list.last_mut() {
                m.seat = (budget + GAP - 1 - n) as u16;
            }
        }
    }
}
