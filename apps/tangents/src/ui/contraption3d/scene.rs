//! A contraption's shape, built from its config for each frame: every body in its own stuff, the
//! springs between them, and what is placed on them: the transducer a drum, the pickups steel pucks,
//! the exciters round heads on a steel rod with a spring round it, over the place they hit, the
//! dampers felt pads. Beside the mesh, a short list of the same for the light ([`lights`]), and the
//! same in lines ([`wires`]).
//!
//! **Where the bodies are** ([`Layout::of`]): the config says what is joined to what, not where in
//! the room it is. A stick stands where it stands; of two bodies a spring joins, the first hangs
//! over the second with the two places one above the other; bodies nothing joins lie side by
//! side. All of it is centred, and drawn smaller only when it would be too large to hold.
//!
//! Units and axes are `ui::pop3d::scene`'s: y is up, a plate's long side runs along x. A place's
//! second share grows away from the eye (z = −), as its pad's does up. Sizes are drawn on a log
//! scale, so a string is still a string beside a plate three metres long.

use super::gpu::Scene;
use super::mesh::{BRUSHED, CASE, CHIP, CHIP_2, CONE, FELT, Mesh, POLISHED, SHEET, TINTED, Vertex};
use super::sim::{BUMPS, Motion};
use crate::ui::object3d::mesh::{cross, dot, len};
use crate::ui::place_pad::Mark;
use crate::ui::pop3d::scene::{MAX_LIFT, MAX_TILT, Pose, Sight, V3, WIRE_R, WIRE_SIDES, add, bend, coil, scale, sub, unit};
use soundcraft_dsp::plugins::contraption::chain::{Chain, INNER};
use soundcraft_dsp::plugins::contraption::cymbal::on_it;
use soundcraft_dsp::plugins::contraption::formed::{Curve, Formed, THINNEST};
use soundcraft_dsp::plugins::contraption::{BODIES, Body, Contraption, Hold, Kind, MATERIALS, RESTS, Stuff, Way};
use std::f32::consts::TAU;

/// How far a spring to the ground reaches down, and the farthest a spring holds two bodies apart.
const DROP: f32 = 0.5;
/// Between two bodies nothing joins.
const APART: f32 = 0.3;
/// The largest a contraption is drawn (half its widest).
const LARGEST: f32 = 1.75;
/// The highest a sheet's surface is drawn above its rest by one of its bumps.
const RIPPLE: f32 = 0.055;
/// How far the tip of a stick is drawn pulled, and the middle of a string (shares of the length).
const STICK_REACH: f32 = 0.62;
const STRING_REACH: f32 = 0.12;
/// A beater: its rod's thickness, its spring's, how long that is at rest, and how far the rod goes on
/// over the collar the spring is held by (which stays where it is while the rest comes down).
const ROD_R: f32 = 0.0105;
const COIL_R: f32 = 0.030;
const COIL_LONG: f32 = 0.12;
const ROD_OVER: f32 = 0.05;
const COLLAR_H: f32 = 0.028;
/// How far up it is thrown, struck as hard as can be (as [`Beater::dip`] goes under 0).
const RECOIL: f32 = 0.07;
/// Sides round what is turned.
const ROUND: usize = 40;
const STICK_SIDES: usize = 20;

/// `v` between `lo` and `hi` on a log scale, 0 … 1.
pub fn along(v: f32, lo: f32, hi: f32) -> f32 {
    ((v.max(1e-9) / lo).ln() / (hi / lo).ln()).clamp(0.0, 1.0)
}

/// Which of `MATERIALS` a stuff looks like: the nearest by its stiffness and density (and, for
/// glass and aluminum are twins in both, a little by its loss).
pub fn looks_like(s: &Stuff) -> usize {
    let far = |a: f32, b: f32| (a.max(1e-6) / b.max(1e-6)).ln().abs();
    let off = |i: usize| {
        let m = &MATERIALS[i];
        far(s.stiffness, m.stiffness) + 1.5 * far(s.density, m.density) + 0.05 * far(s.loss, m.damping)
    };
    (0..MATERIALS.len()).min_by(|a, b| off(*a).total_cmp(&off(*b))).unwrap_or(0)
}

/// A cymbal's form as it is drawn, all in shares of its radius but `thick` (of its thickness): its top stands on 0 at
/// its lowest.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Profile {
    middle: Curve,
    thick: Curve,
    /// What the curve says at the lowest of the top, how much higher its highest is, and how far under 0 its under side
    /// goes.
    low: f32,
    arch: f32,
    under: f32,
}

impl Profile {
    /// `f` drawn on a cymbal whose thickness is `thin` of its radius.
    fn of(f: &Formed, thin: f32) -> Profile {
        let (_, thick, _) = f.curves();
        // (The offset counts in thicknesses, so it is drawn as much larger than it is as they are.)
        let middle = Curve::of(&f.out, &std::array::from_fn(|i| 0.01 * f.shape[i] + thin * f.offset[i]));
        let mut p = Profile { middle, thick, low: 0.0, arch: 0.0, under: 0.0 };
        let (mut low, mut high, mut under) = (f32::MAX, f32::MIN, f32::MAX);
        for k in 0..=100 {
            let r = k as f32 / 100.0;
            let (top, deep) = (p.top(r, thin), thin * p.thick(r));
            (low, high, under) = (low.min(top), high.max(top), under.min(top - deep));
        }
        (p.low, p.arch, p.under) = (low, high - low, low - under);
        p
    }

    fn thick(&self, r: f32) -> f32 {
        self.thick.value(r).max(THINNEST as f32)
    }

    fn top(&self, r: f32, thin: f32) -> f32 {
        self.middle.value(r) + 0.5 * thin * self.thick(r) - self.low
    }
}

/// One body as drawn at rest.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Shape {
    pub kind: Kind,
    /// Half its length, and half its width (a plate's or a bar's).
    pub half: [f32; 2],
    /// Its thickness; a stick's or a string's radius.
    pub thick: f32,
    /// Where its own origin is: the middle of the top of a plate or a bar, a stick's foot, a
    /// string's middle.
    pub at: V3,
    pub stuff: usize,
    /// How far in from the corners its springs stand.
    pub springs: f32,
    /// A cymbal's form.
    profile: Option<Profile>,
}

impl Shape {
    fn of(b: &Body) -> Option<Shape> {
        let half = 0.5 * (0.5 + 1.9 * along(b.size, 3.0, 300.0));
        let t = along(b.thickness, 0.1, 50.0);
        let (width, thick) = match b.kind {
            Kind::None => return None,
            Kind::Plate | Kind::Bar => (half / b.shape.max(1.0), 0.01 + 0.11 * t),
            Kind::Cymbal => (half, 0.006 + 0.07 * t),
            Kind::Stick => (0.0, 0.012 + 0.05 * t),
            Kind::String => (0.0, 0.006 + 0.03 * t),
        };
        Some(Shape {
            kind: b.kind,
            half: [half, width],
            thick,
            at: [0.0; 3],
            stuff: looks_like(&b.stuff),
            springs: b.springs.place.clamp(0.0, 0.45),
            profile: (b.kind == Kind::Cymbal).then(|| Profile::of(&b.formed, thick / half)),
        })
    }

    pub fn length(&self) -> f32 {
        2.0 * self.half[0]
    }

    /// The place (`x`, `y`) on it, in its own frame.
    pub fn local(&self, x: f32, y: f32) -> V3 {
        match self.kind {
            Kind::Stick => [0.0, x * self.length(), 0.0],
            Kind::String => [self.half[0] * (2.0 * x - 1.0), 0.0, 0.0],
            Kind::Cymbal => {
                let [x, y] = on_it(x, y);
                self.round(x, -y)
            }
            _ => [self.half[0] * (2.0 * x - 1.0), 0.0, self.half[1] * (1.0 - 2.0 * y)],
        }
    }

    /// How high its top is `r` (0 … 1) out from a cymbal's middle, shares of its radius.
    fn rise(&self, r: f32) -> f32 {
        self.profile.map_or(0.0, |p| p.top(r, self.thick / self.half[0]))
    }

    /// The place of a cymbal's top `x`, `z` from its middle (its radius is 1), in its own frame.
    fn round(&self, x: f32, z: f32) -> V3 {
        let r = self.half[0];
        [r * x, r * self.rise(x.hypot(z)), r * z]
    }

    /// How thick it is at the place (`x`, `y`); `r` (0 … 1) out from a cymbal's middle.
    fn depth(&self, x: f32, y: f32) -> f32 {
        let [x, y] = on_it(x, y);
        self.deep(x.hypot(y))
    }

    fn deep(&self, r: f32) -> f32 {
        self.thick * self.profile.map_or(1.0, |p| p.thick(r))
    }

    /// The highest of its top over the lowest.
    pub fn arch(&self) -> f32 {
        self.half[0] * self.profile.map_or(0.0, |p| p.arch)
    }

    /// Which way its top faces at the place `at`, at rest in its own frame.
    fn faces(&self, at: [f32; 2]) -> V3 {
        if self.kind != Kind::Cymbal {
            return [0.0, 1.0, 0.0];
        }
        let [x, y] = on_it(at[0], at[1]);
        let (r, e) = (x.hypot(y), 0.01);
        if r < e {
            return [0.0, 1.0, 0.0];
        }
        let slope = (self.rise(r - e) - self.rise((r + e).min(1.0))) / ((r + e).min(1.0) - r + e);
        unit([slope * x / r, 1.0, -slope * y / r])
    }

    /// Its box at rest, in its own frame.
    fn bounds(&self) -> (V3, V3) {
        let [hx, hz] = self.half;
        match self.kind {
            Kind::Stick => ([-self.thick, 0.0, -self.thick], [self.thick, self.length(), self.thick]),
            Kind::String => ([-hx, -self.thick, -self.thick], [hx, self.thick, self.thick]),
            _ => ([-hx, -self.profile.map_or(self.thick, |p| p.under * hx), -hz], [hx, self.arch(), hz]),
        }
    }

    /// How the place (`x`, `y`, its own frame's shares −1 … 1) of a sheet or a bar is lifted by
    /// its bumps.
    fn bumped(&self, m: &Motion, x: f32, y: f32) -> f32 {
        let give = RIPPLE * (self.half[0] / 0.98).min(1.2);
        (0..BUMPS).map(|k| m.bumps[k].at.clamp(-1.0, 1.0) * bump(self.kind, k, x, y)).sum::<f32>() * give
    }
}

// (A body's bumps and the place a motion takes for `at` are the device's own: see `sway`.)
pub use soundcraft_dsp::plugins::contraption::sway::{about, bump};

/// Where everything is at rest.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Layout {
    pub shapes: [Option<Shape>; BODIES],
    /// The body each one stands on, and where.
    pub stands: [Option<(usize, [f32; 2])>; BODIES],
    /// The springs between bodies: from where, to where (none: the ground).
    pub joints: Vec<(usize, [f32; 2], Option<(usize, [f32; 2])>)>,
    /// How much smaller than its measures it is drawn, and its box then.
    pub scale: f32,
    pub min: V3,
    pub max: V3,
}

impl Layout {
    pub fn of(c: &Contraption) -> Layout {
        let mut l = Layout { shapes: c.bodies.map(|b| Shape::of(&b)), scale: 1.0, ..Layout::default() };
        let mut links: Vec<(usize, [f32; 2], usize, [f32; 2], f32)> = Vec::new();
        for (j, joint) in c.joints.iter().enumerate() {
            let Some(from) = joint.from.body else { continue };
            let (a, b) = ([joint.from.x, joint.from.y], [joint.to.x, joint.to.y]);
            match (c.holds(j), joint.to.body) {
                (Hold::Stand, Some(to)) if from != to && l.stands[from].is_none() => {
                    l.stands[from] = Some((to, b));
                    links.push((from, [0.0, 0.5], to, b, 0.0));
                }
                (Hold::Spring, Some(to)) => {
                    l.joints.push((from, a, Some((to, b))));
                    // A stiff one is a bridge, a soft one a spring to see.
                    links.push((from, a, to, b, 0.5 - 0.32 * along(joint.stiffness, 20.0, 1.0e6)));
                }
                (Hold::Spring, None) => l.joints.push((from, a, None)),
                _ => {}
            }
        }
        l.place(&links);
        l.fit();
        l
    }

    /// Puts every body where its links have it (`links`: over which place of which body it is,
    /// and how far).
    fn place(&mut self, links: &[(usize, [f32; 2], usize, [f32; 2], f32)]) {
        let mut done = [false; BODIES];
        let mut front = f32::MIN;
        // What stands on something else starts nothing.
        let mut roots: Vec<usize> = (0..BODIES).filter(|i| self.shapes[*i].is_some()).collect();
        roots.sort_by_key(|i| self.stands[*i].is_some());
        for root in roots {
            if done[root] {
                continue;
            }
            let mut group = vec![root];
            done[root] = true;
            while let Some((known, new, at)) = links.iter().find_map(|(a, pa, b, pb, gap)| {
                let (sa, sb) = (self.shapes[*a]?, self.shapes[*b]?);
                let (qa, qb) = (sa.local(pa[0], pa[1]), sb.local(pb[0], pb[1]));
                let under = if sa.kind.lies() { sa.depth(pa[0], pa[1]) } else { 0.0 };
                match (done[*a], done[*b]) {
                    (true, false) => Some((*a, *b, sub(sub(add(sa.at, qa), [0.0, gap + under, 0.0]), qb))),
                    (false, true) => Some((*b, *a, sub(add(add(sb.at, qb), [0.0, gap + under, 0.0]), qa))),
                    _ => None,
                }
            }) {
                debug_assert!(done[known]);
                if let Some(s) = &mut self.shapes[new] {
                    s.at = at;
                }
                done[new] = true;
                group.push(new);
            }
            // Beside whatever is there already.
            let ends = |shapes: &[Option<Shape>; BODIES]| {
                let zs = group.iter().filter_map(|i| shapes[*i]).map(|s| (s.at[2] + s.bounds().0[2], s.at[2] + s.bounds().1[2]));
                zs.fold((f32::MAX, f32::MIN), |a, b| (a.0.min(b.0), a.1.max(b.1)))
            };
            let (back, near) = ends(&self.shapes);
            let shift = if front == f32::MIN { 0.0 } else { front + APART - back };
            for i in &group {
                if let Some(s) = &mut self.shapes[*i] {
                    s.at[2] += shift;
                }
            }
            front = near + shift;
        }
    }

    /// Centres it, and measures it.
    fn fit(&mut self) {
        let (mut min, mut max) = ([f32::MAX; 3], [f32::MIN; 3]);
        for s in self.shapes.iter().flatten() {
            let (lo, hi) = s.bounds();
            for a in 0..3 {
                min[a] = min[a].min(s.at[a] + lo[a]);
                max[a] = max[a].max(s.at[a] + hi[a]);
            }
        }
        if min[0] > max[0] {
            (self.min, self.max) = ([-0.5, -0.1, -0.5], [0.5, 0.1, 0.5]);
            return;
        }
        let mid = scale(add(min, max), 0.5);
        for s in self.shapes.iter_mut().flatten() {
            s.at = sub(s.at, mid);
        }
        let half = scale(sub(max, min), 0.5);
        self.scale = (LARGEST / len([half[0], half[1], half[2]]).max(1e-6)).min(1.0);
        self.min = scale(half, -self.scale);
        self.max = scale(half, self.scale);
    }

    /// The place `at` of body `b` at rest, as drawn (scaled).
    pub fn rest(&self, b: usize, at: [f32; 2]) -> Option<V3> {
        let s = self.shapes.get(b)?.as_ref()?;
        Some(scale(add(s.at, s.local(at[0], at[1])), self.scale))
    }

    /// The point `p` of body `b`'s own frame as it stands now, before the scale.
    fn placed(&self, poses: &[Motion; BODIES], b: usize, p: V3) -> V3 {
        let Some(s) = &self.shapes[b] else { return p };
        if let Some((under, at)) = self.stands[b]
            && let Some(base) = &self.shapes[under]
        {
            // Its foot goes with the place it stands on, and it leans with it.
            let foot = self.placed(poses, under, base.local(at[0], at[1]));
            return add(foot, poses[under].pose().turned(p));
        }
        let lifted = match s.kind {
            Kind::Plate | Kind::Bar | Kind::Cymbal => {
                [p[0], p[1] + s.bumped(&poses[b], p[0] / s.half[0].max(1e-6), -p[2] / s.half[1].max(1e-6)), p[2]]
            }
            Kind::String => {
                let x = p[0] / s.half[0].max(1e-6);
                let up = (0..BUMPS).map(|k| poses[b].bumps[k].at.clamp(-1.0, 1.0) * bump(s.kind, k, x, 0.0)).sum::<f32>();
                [p[0], p[1] + up * STRING_REACH * s.length(), p[2]]
            }
            _ => p,
        };
        add(s.at, poses[b].pose().placed(lifted))
    }

    /// `p` a little over (`up`) the place (`x`, `y`) of body `b`, as it stands now.
    fn over(&self, poses: &[Motion; BODIES], b: usize, at: [f32; 2], up: f32) -> Option<V3> {
        let s = self.shapes.get(b)?.as_ref()?;
        let p = match s.kind {
            Kind::Stick => return self.stick_at(poses, b, at[0]).map(|(p, _)| add(p, [0.0, up, 0.0])),
            Kind::String => add(s.local(at[0], at[1]), [0.0, s.thick, 0.0]),
            _ => s.local(at[0], at[1]),
        };
        Some(self.placed(poses, b, add(p, [0.0, up, 0.0])))
    }

    /// Where what is placed at `at` of body `b` stands now, and which way is up for it: away from the surface.
    /// (An exciter comes straight down whatever the slope: [`Layout::over`].)
    fn stands(&self, poses: &[Motion; BODIES], b: usize, at: [f32; 2]) -> Option<(V3, V3)> {
        let foot = self.over(poses, b, at, 0.0)?;
        let s = self.shapes.get(b)?.as_ref()?;
        if s.kind == Kind::Cymbal {
            return Some((foot, unit(poses[b].pose().turned(s.faces(at)))));
        }
        Some((foot, unit(sub(self.over(poses, b, at, 1.0)?, foot))))
    }

    /// A stick's centre line, foot to tip, bent as it is now.
    fn line(&self, poses: &[Motion; BODIES], b: usize) -> Vec<V3> {
        const RINGS: usize = 22;
        let Some(s) = &self.shapes[b] else { return Vec::new() };
        let m = &poses[b];
        let step = s.length() / (RINGS - 1) as f32;
        let tip = m.tip.map(|t| t.at * STICK_REACH);
        let mut at = [0.0; 3];
        let mut line = vec![self.placed(poses, b, at)];
        for k in 0..RINGS - 1 {
            let (_, slope) = bend((k as f32 + 0.5) / (RINGS - 1) as f32, m.held.map_or(1.0, |h| h.1));
            at = add(at, scale(unit([tip[0] * slope, 1.0, tip[1] * slope]), step));
            line.push(self.placed(poses, b, at));
        }
        line
    }

    /// The point of a stick `x` of the way up, and which way the stick runs there.
    fn stick_at(&self, poses: &[Motion; BODIES], b: usize, x: f32) -> Option<(V3, V3)> {
        let line = self.line(poses, b);
        let at = x.clamp(0.0, 1.0) * line.len().checked_sub(1)? as f32;
        let i = (at as usize).min(line.len().checked_sub(2)?);
        let run = sub(line[i + 1], line[i]);
        Some((add(line[i], scale(run, at - i as f32)), unit(run)))
    }
}

/// What is placed: what it is, on which body, where.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Handle {
    pub mark: Mark,
    pub body: usize,
    pub at: [f32; 2],
}

/// A sheet or a bar as it stands: a grid over its top, one under it, and its edges, broken a little
/// so that they catch the light.
fn sheet(m: &mut Mesh, l: &Layout, poses: &[Motion; BODIES], b: usize, s: &Shape) {
    let (nx, nz) = if s.kind == Kind::Plate { (20usize, 14usize) } else { (28, 2) };
    let part = SHEET + s.stuff as f32;
    let [hx, hz] = s.half;
    let bevel = (0.22 * s.thick).min(0.008);
    let along = poses[b].pose().turned([1.0, 0.0, 0.0]);
    let put = |p: V3| l.placed(poses, b, p);
    // The grid's place (`i`, `k`), `out` beyond the flat part of the top.
    let at = |i: usize, k: usize, out: f32, y: f32| {
        let (x, z) = (2.0 * i as f32 / nx as f32 - 1.0, 2.0 * k as f32 / nz as f32 - 1.0);
        [x * (hx - bevel + out), y, z * (hz - bevel + out)]
    };
    for (y, up) in [(0.0, 1.0), (-s.thick, -1.0)] {
        let first = m.vertices.len() as u32;
        for k in 0..=nz {
            for i in 0..=nx {
                let p = |i: usize, k: usize| put(at(i, k, 0.0, y));
                let dx = sub(p((i + 1).min(nx), k), p(i.saturating_sub(1), k));
                let dz = sub(p(i, (k + 1).min(nz)), p(i, k.saturating_sub(1)));
                let q = at(i, k, 0.0, y);
                m.vertices.push(Vertex { pos: put(q), normal: scale(unit(cross(dz, dx)), up), along: unit(dx), uv: [q[0], q[2]], part });
            }
        }
        let w = nx as u32 + 1;
        for k in 0..nz as u32 {
            m.strip(first + k * w, first + (k + 1) * w, w);
        }
    }
    let sides: [(Vec<(usize, usize)>, V3); 4] = [
        ((0..=nx).map(|i| (i, 0)).collect(), [0.0, 0.0, -1.0]),
        ((0..=nx).map(|i| (i, nz)).collect(), [0.0, 0.0, 1.0]),
        ((0..=nz).map(|k| (0, k)).collect(), [-1.0, 0.0, 0.0]),
        ((0..=nz).map(|k| (nx, k)).collect(), [1.0, 0.0, 0.0]),
    ];
    // Over the edge: how far out, how high, and how far the normal has turned from up to out.
    let round = [
        (0.0, 0.0, 0.0),
        (0.7 * bevel, -0.3 * bevel, 0.5),
        (bevel, -bevel, 1.0),
        (bevel, bevel - s.thick, 1.0),
        (0.7 * bevel, 0.3 * bevel - s.thick, 1.5),
        (0.0, -s.thick, 2.0),
    ];
    for (line, out) in sides {
        let n = line.len() as u32;
        let first = m.vertices.len() as u32;
        let along = if out[0] == 0.0 { along } else { poses[b].pose().turned([0.0, 0.0, 1.0]) };
        for (far, y, turn) in round {
            let (sin, cos) = (turn * std::f32::consts::FRAC_PI_2).sin_cos();
            let normal = poses[b].pose().turned(add(scale(out, sin), [0.0, cos, 0.0]));
            for (i, k) in &line {
                let q = at(*i, *k, far, y);
                let long = if out[0] == 0.0 { q[0] } else { q[2] };
                m.vertices.push(Vertex { pos: put(q), normal, along, uv: [long, y - far], part });
            }
        }
        for r in 0..round.len() as u32 - 1 {
            m.strip(first + r * n, first + (r + 1) * n, n);
        }
    }
}

/// A cymbal as it stands: rings of its top and of its under side round the hole in its middle, and its two
/// edges. What is brushed is turned on a lathe, so its lines run round it; anything else lies as it
/// does in a sheet.
fn cymbal(m: &mut Mesh, l: &Layout, poses: &[Motion; BODIES], b: usize, s: &Shape) {
    const SIDES: usize = 84;
    const HOLE: f32 = 0.022;
    // (Closer together where a bell bends.)
    let out: Vec<f32> = (0..=14).map(|k| HOLE + (0.30 - HOLE) * k as f32 / 14.0).chain((1..=20).map(|k| 0.30 + 0.035 * k as f32)).collect();
    let n = SIDES as u32 + 1;
    let (part, turned) = (SHEET + s.stuff as f32, matches!(s.stuff, 4..=7 | 9..=12));
    let way = |k: usize| (TAU * (k % SIDES) as f32 / SIDES as f32).sin_cos();
    // How far round, there and back: where the last side meets the first its lines go on.
    let seam = |k: usize| TAU * k.min(SIDES - k) as f32 / SIDES as f32;
    let straight = poses[b].pose().turned([1.0, 0.0, 0.0]);
    let round: Vec<V3> = (0..=SIDES).map(way).map(|(sin, cos)| poses[b].pose().turned([-cos, 0.0, sin])).collect();
    let vertex = |pos: V3, normal: V3, k: usize, r: f32, y: f32| {
        let ((sin, cos), at) = (way(k), s.half[0] * r);
        let (along, uv) = if turned { (round[k], [seam(k) * 0.6 * s.half[0], at + y]) } else { (straight, [-at * sin, at * cos - y]) };
        Vertex { pos, normal, along, uv, part }
    };
    for (down, up) in [(0.0, 1.0), (1.0, -1.0)] {
        let first = m.vertices.len() as u32;
        let at: Vec<Vec<V3>> = out
            .iter()
            .map(|r| {
                let place = |(sin, cos): (f32, f32)| l.placed(poses, b, sub(s.round(-r * sin, -r * cos), [0.0, down * s.deep(*r), 0.0]));
                (0..=SIDES).map(way).map(place).collect()
            })
            .collect();
        for (i, ring) in at.iter().enumerate() {
            let (inner, outer) = (&at[i.saturating_sub(1)], &at[(i + 1).min(at.len() - 1)]);
            for (k, p) in ring.iter().enumerate() {
                let across = sub(outer[k], inner[k]);
                let about = sub(ring[(k + 1) % SIDES], ring[(k + SIDES - 1) % SIDES]);
                let v = vertex(*p, scale(unit(cross(across, about)), up), k, out[i], 0.0);
                m.vertices.push(v);
            }
        }
        for i in 0..out.len() as u32 - 1 {
            m.strip(first + i * n, first + (i + 1) * n, n);
        }
    }
    // Its rim and the hole's, broken a little so that they catch the light.
    for (r, outward) in [(1.0, 1.0), (HOLE, -1.0)] {
        let first = m.vertices.len() as u32;
        for (down, lean) in [(0.0, 0.7), (0.5, 0.0), (1.0, -0.7)] {
            for k in 0..=SIDES {
                let (sin, cos) = way(k);
                let p = l.placed(poses, b, sub(s.round(-r * sin, -r * cos), [0.0, down * s.deep(r), 0.0]));
                let normal = poses[b].pose().turned(unit([-sin * outward, lean, -cos * outward]));
                m.vertices.push(vertex(p, normal, k, r, down * s.deep(r)));
            }
        }
        m.strip(first, first + n, n);
        m.strip(first + n, first + 2 * n, n);
    }
}

/// A coil of wire from `foot` to `top`.
fn spring(m: &mut Mesh, foot: V3, top: V3) {
    m.tube(&coil(foot, top), WIRE_R * 0.8, WIRE_SIDES + 3, unit(sub(top, foot)), POLISHED, true);
}

/// The springs a body rides on, each to a foot of its own on the ground.
fn ground_springs(m: &mut Mesh, l: &Layout, poses: &[Motion; BODIES], b: usize, s: &Shape) {
    let (x, z) = (s.springs, if s.kind == Kind::Plate { s.springs } else { 0.5 });
    let spots: &[[f32; 2]] = match s.kind {
        Kind::Plate => &[[x, z], [1.0 - x, z], [1.0 - x, 1.0 - z], [x, 1.0 - z]],
        Kind::Cymbal => &[[0.5, 0.5]],
        _ => &[[x, 0.5], [1.0 - x, 0.5]],
    };
    for spot in spots {
        let under = add(s.local(spot[0], spot[1]), [0.0, -s.depth(spot[0], spot[1]), 0.0]);
        let rest = add(s.at, under);
        foot(m, rest, l.placed(poses, b, under));
    }
}

/// A spring from `top` to the ground under where it is at rest.
fn foot(m: &mut Mesh, rest: V3, top: V3) {
    let ground = [rest[0], rest[1] - DROP, rest[2]];
    spring(m, ground, top);
    m.turned(add(ground, [0.0, -0.03, 0.0]), [0.0, 1.0, 0.0], &[[0.11, 0.0], [0.11, 0.024], [0.104, 0.03], [0.0, 0.03]], ROUND, CASE, false);
}

/// An exciter as it is just now: its head's surface and size, and how far down it is (0 poised …
/// 1 on the body).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Beater {
    /// Which of the contraption's exciters.
    pub exciter: usize,
    pub tip: f32,
    pub head: f32,
    pub dip: f32,
}

impl Beater {
    /// The exciters of `c` that are there, in order (as the handles have them).
    pub fn all(c: &Contraption, dips: [f32; 2]) -> impl Iterator<Item = Beater> {
        let there = c.exciters.into_iter().zip(dips).enumerate().filter(|(_, (e, _))| e.way != Way::None && c.there(&e.at));
        // Wood, metal, glass, felt, rubber, cork: `TIPS`' names among the surfaces.
        let tip = |t: usize| [2.0, POLISHED, 3.0, FELT, 0.0, 8.0].get(t).copied().unwrap_or(CASE);
        there.map(move |(exciter, (e, dip))| Beater {
            exciter,
            tip: tip(e.tip),
            head: 0.036 + 0.022 * e.weight.clamp(0.0, 1.0),
            dip: dip.clamp(-0.6, 1.0),
        })
    }

    /// How far over the place it hits it waits: a third of its head's diameter.
    pub fn poise(&self) -> f32 {
        2.0 * self.head / 3.0
    }

    /// Over the place it hits: its head's middle, its spring's two ends, the end of its rod.
    pub(super) fn heights(&self) -> [f32; 4] {
        let poise = self.poise();
        let up = if self.dip > 0.0 { poise * (1.0 - self.dip) } else { poise - RECOIL * self.dip };
        let top = poise + 2.0 * self.head + COIL_LONG;
        [up + self.head, up + 1.92 * self.head, top, top + COLLAR_H + ROD_OVER - (poise - up)]
    }
}

/// A sensor's chip: half its side, and how thick it is.
const CHIP_HALF: f32 = 0.052;
const CHIP_HIGH: f32 = 0.011;

/// How large what is placed is: how far out and how high.
fn size(mark: Mark) -> [f32; 2] {
    match mark {
        Mark::Transducer => [0.092, 0.062],
        Mark::Pickup => [0.050, 0.044],
        Mark::Damper => [0.09, 0.028],
        _ => [0.0; 2],
    }
}

/// What of what is placed moves by itself: how far down each exciter is, how far out the
/// transducer's cone (−1 … 1), and a chain's links.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Moves {
    pub dips: [f32; 2],
    pub cone: f32,
    /// How high a chain's links are thrown, from the middle out (metres).
    pub thrown: [f32; RESTS],
}

/// How far the transducer's cone goes each way.
const CONE_FAR: f32 = 0.006;

/// Where on the contraption's sheets the transducer among `handles` sits, and how far round.
pub fn transducer(l: &Layout, poses: &[Motion; BODIES], handles: &[Handle]) -> Option<(V3, f32)> {
    let h = handles.iter().find(|h| h.mark == Mark::Transducer)?;
    let s = l.shapes.get(h.body).copied().flatten()?;
    let at = s.kind.lies().then(|| l.over(poses, h.body, h.at, 0.0)).flatten()?;
    Some((scale(at, l.scale), size(Mark::Transducer)[0] * l.scale))
}

/// What is placed at `h` (an exciter: `beater`; a transducer, its cone that far out).
fn placed(m: &mut Mesh, l: &Layout, poses: &[Motion; BODIES], h: &Handle, beater: Option<Beater>, cone: f32) {
    let Some(s) = l.shapes.get(h.body).copied().flatten() else { return };
    let aside = [0.0, 0.0, 1.0];
    if s.kind == Kind::Stick {
        // A ring round it.
        let part = match h.mark {
            Mark::Pickup => BRUSHED,
            Mark::Exciter => POLISHED,
            _ => CASE,
        };
        if let Some((p, run)) = l.stick_at(poses, h.body, h.at[0].clamp(0.03, 1.0)) {
            m.tube(&[sub(p, scale(run, 0.03)), add(p, scale(run, 0.03))], s.thick * 1.4 + 0.014, STICK_SIDES, aside, part, false);
        }
        return;
    }
    let Some((foot, mut axis)) = l.stands(poses, h.body, h.at) else { return };
    if h.mark == Mark::Exciter {
        axis = poses[h.body].pose().turned([0.0, 1.0, 0.0]);
    }
    let up = |v: f32| add(foot, scale(axis, v));
    let mut turned = |profile: &[[f32; 2]], part: f32| m.turned(foot, axis, profile, ROUND, part, false);
    let [r, high] = size(h.mark);
    match h.mark {
        Mark::Transducer => {
            // A steel flange, the case, a steel ring over it, and the cone with its cap.
            turned(&[[r + 0.012, 0.0], [r + 0.012, 0.007], [r + 0.008, 0.011], [r - 0.004, 0.011]], BRUSHED);
            turned(&[[r - 0.004, 0.011], [r - 0.004, high - 0.012]], CASE);
            turned(&[[r, high - 0.012], [r, high - 0.003], [r - 0.004, high], [r - 0.018, high], [r - 0.021, high - 0.003]], BRUSHED);
            let out = high + CONE_FAR * cone;
            turned(&[[r - 0.021, high - 0.003], [0.5 * r, out - 0.014], [0.3 * r, out - 0.020]], CONE);
            m.turned(
                foot,
                axis,
                &[[0.34 * r, out - 0.021], [0.30 * r, out - 0.011], [0.2 * r, out - 0.004], [0.0, out - 0.001]],
                ROUND,
                TINTED,
                true,
            );
        }
        Mark::Pickup => {
            // A puck, its edges broken, a groove round its top.
            let c = 0.005;
            turned(
                &[
                    [r - 0.004, 0.0],
                    [r - 0.004, 0.005],
                    [r, 0.005],
                    [r, high - c],
                    [r - c, high],
                    [0.62 * r, high],
                    [0.60 * r, high - 0.003],
                    [0.54 * r, high - 0.003],
                    [0.52 * r, high],
                    [0.0, high],
                ],
                BRUSHED,
            );
        }
        Mark::Damper => turned(&[[r, 0.0], [r, high - 0.007], [r - 0.007, high], [0.0, high]], FELT),
        Mark::Exciter => {
            let Some(b) = beater else { return };
            let [head, low, top, end] = b.heights();
            m.ball(up(head), axis, b.head, b.tip);
            m.tube(&[up(head + 0.9 * b.head), up(end)], ROD_R, STICK_SIDES, aside, POLISHED, true);
            // The seat the spring stands on, the spring, and the collar it is held by.
            m.turned(up(low), axis, &[[0.0, -0.004], [COIL_R + 0.004, -0.004], [COIL_R + 0.004, 0.004], [0.0, 0.004]], ROUND, POLISHED, false);
            m.tube(&wound(up(low + 0.006), up(top), COIL_R), 0.0052, 8, axis, POLISHED, true);
            let c = COIL_R + 0.007;
            m.turned(
                up(top),
                axis,
                &[[0.0, 0.0], [c - 0.004, 0.0], [c, 0.004], [c, COLLAR_H - 0.004], [c - 0.004, COLLAR_H], [0.0, COLLAR_H]],
                ROUND,
                FELT,
                false,
            );
        }
        Mark::Joint => {}
        Mark::Sensor(n) => {
            // A flat chip of glass, lying square to the body's length.
            let e = if h.at[0] > 0.5 { -0.04 } else { 0.04 };
            let Some(beside) = l.over(poses, h.body, [h.at[0] + e, h.at[1]], 0.0) else { return };
            let way = scale(sub(beside, foot), e.signum());
            let flat = sub(way, scale(axis, dot(way, axis)));
            if len(flat) > 1e-6 {
                m.slab(foot, axis, unit(flat), [CHIP_HALF; 2], CHIP_HIGH, if n == 0 { CHIP } else { CHIP_2 });
            }
        }
    }
}

/// The wire of a beater's spring.
fn wound(foot: V3, top: V3, r: f32) -> Vec<V3> {
    const TURNS: usize = 5;
    const EACH: usize = 18;
    let axis = sub(top, foot);
    let u = unit(cross([0.0, 0.0, 1.0], unit(axis)));
    let w = cross(unit(axis), u);
    (0..=TURNS * EACH)
        .map(|k| {
            let t = k as f32 / (TURNS * EACH) as f32;
            let (s, c) = (TAU * k as f32 / EACH as f32).sin_cos();
            add(add(foot, scale(axis, t)), add(scale(u, r * c), scale(w, r * s)))
        })
        .collect()
}

/// `handles` with, each exciter's, the exciter.
fn with_beaters<'a>(c: &Contraption, handles: &'a [Handle], dips: [f32; 2]) -> impl Iterator<Item = (&'a Handle, Option<Beater>)> {
    let mut beaters = Beater::all(c, dips);
    handles.iter().map(move |h| (h, if h.mark == Mark::Exciter { beaters.next() } else { None }))
}

/// The chain on a cymbal: small balls on a wire, from its middle out, and what is longer than the cymbal hangs
/// over the rim.
struct Hung {
    chain: Chain,
    /// The cymbal's radius, a ball's, and how much a metre is.
    wide: f32,
    ball: f32,
    metre: f32,
}

/// Thrown links are drawn this much higher than they are, and no higher than that.
const THROWN: f32 = 5.0;
const THROWN_MOST: f32 = 0.05;
/// How far out from the rim what hangs over it hangs.
const CLEAR: f32 = 0.022;

impl Hung {
    fn of(c: &Contraption, l: &Layout) -> Option<Hung> {
        let (b, s) = (c.body(0)?, l.shapes[0]?);
        let ball = 0.0065 * 2f32.powf(c.chain.links.clamp(0.0, 1.0)) * 1.3f32.powf(c.chain.weight.clamp(0.0, 1.0));
        let metre = s.half[0] / (0.005 * b.size.max(0.1));
        (c.chain.on && b.kind == Kind::Cymbal).then_some(Hung { chain: c.chain, wide: s.half[0], ball, metre })
    }

    /// Where the balls are, its links `thrown` so high where it rests.
    fn beads(&self, l: &Layout, poses: &[Motion; BODIES], thrown: [f32; RESTS]) -> Vec<V3> {
        let (long, lies) = (self.chain.length, self.chain.lies());
        let many = ((long - INNER).max(0.0) / (2.6 * self.ball)) as usize;
        let spot = |share: f32| self.chain.along(share).map(|v| 0.5 + 0.5 * v);
        let bead = |k: usize| {
            let out = INNER + (long - INNER) * k as f32 / many.max(1) as f32;
            let share = ((out - INNER) / (lies - INNER)).min(1.0);
            // (Between two places it rests at as far as it is from them, and no two alike.)
            let at = (share * RESTS as f32 - 0.8).clamp(0.0, (RESTS - 1) as f32);
            let (i, part) = (at as usize, at.fract());
            let high = thrown[i] + part * (thrown[(i + 1).min(RESTS - 1)] - thrown[i]);
            let high = (THROWN * self.metre * high).min(THROWN_MOST) * (0.5 + 0.5 * (k as f32 * 2.4).sin());
            let p = l.over(poses, 0, spot(share), self.ball * self.wide + high)?;
            let over = (out - lies).max(0.0) * self.wide;
            if over == 0.0 {
                return Some(p);
            }
            let [x, y] = self.chain.along(1.0);
            let gone = CLEAR * (1.0 - (-over / CLEAR).exp());
            Some(add(p, [gone * x / lies, gone - over, -gone * y / lies]))
        };
        (0..=many).filter_map(bead).collect()
    }

    fn draw(&self, m: &mut Mesh, l: &Layout, poses: &[Motion; BODIES], thrown: [f32; RESTS]) {
        let beads = self.beads(l, poses, thrown);
        let r = self.ball * self.wide;
        m.tube(&beads, 0.3 * r, 5, [0.31, 0.11, 0.94], BRUSHED, false);
        let ball: Vec<[f32; 2]> = (0..=6).map(|k| (std::f32::consts::PI * k as f32 / 6.0).sin_cos()).map(|(s, c)| [r * s, -r * c]).collect();
        for p in &beads {
            m.turned(*p, [0.0, 1.0, 0.0], &ball, 10, POLISHED, true);
        }
    }
}

/// The contraption as `poses` have it, with what is placed on it. `moves`: what of
/// that moves; `springs`: whether what holds its bodies up is drawn.
pub fn build(c: &Contraption, l: &Layout, poses: &[Motion; BODIES], handles: &[Handle], moves: Moves, springs: bool) -> Mesh {
    let mut m = Mesh { vertices: Vec::with_capacity(12_000), indices: Vec::with_capacity(60_000) };
    for (b, s) in l.shapes.iter().enumerate() {
        let Some(s) = s else { continue };
        let part = s.stuff as f32;
        match s.kind {
            Kind::Plate | Kind::Bar => sheet(&mut m, l, poses, b, s),
            Kind::Cymbal => cymbal(&mut m, l, poses, b, s),
            Kind::Stick => m.tube(&l.line(poses, b), s.thick, STICK_SIDES, [0.0, 0.0, 1.0], part, true),
            Kind::String => {
                let line: Vec<V3> = (0..=32).map(|k| l.placed(poses, b, s.local(k as f32 / 32.0, 0.5))).collect();
                m.tube(&line, s.thick, 10, [0.0, 0.0, 1.0], part, false);
                for x in [0.0, 1.0] {
                    let p = add(s.at, s.local(x, 0.5));
                    m.tube(&[add(p, [0.0, -0.05, 0.0]), add(p, [0.0, 0.05, 0.0])], 0.03, STICK_SIDES, [0.0, 0.0, 1.0], BRUSHED, false);
                }
            }
            Kind::None => {}
        }
        if springs && s.kind.lies() {
            ground_springs(&mut m, l, poses, b, s);
        }
    }
    for (a, at, to) in &l.joints {
        let Some(s) = l.shapes[*a] else { continue };
        let under = if s.kind.lies() { -s.depth(at[0], at[1]) } else { 0.0 };
        let Some(top) = l.over(poses, *a, *at, under) else { continue };
        match to {
            Some((b, at)) => {
                if let Some(bottom) = l.over(poses, *b, *at, 0.0) {
                    spring(&mut m, bottom, top);
                }
            }
            None => foot(&mut m, add(s.at, add(s.local(at[0], at[1]), [0.0, under, 0.0])), top),
        }
    }
    if let Some(chain) = Hung::of(c, l) {
        chain.draw(&mut m, l, poses, moves.thrown);
    }
    for (h, beater) in with_beaters(c, handles, moves.dips) {
        placed(&mut m, l, poses, h, beater, moves.cone);
    }
    for v in &mut m.vertices {
        v.pos = scale(v.pos, l.scale);
    }
    m
}

/// What the light needs to know of it (see `gpu::Scene`): its sheets, and what stands on them.
pub fn lights(c: &Contraption, l: &Layout, poses: &[Motion; BODIES], handles: &[Handle], dips: [f32; 2], springs: bool) -> Scene {
    let k = l.scale;
    let mut out = Scene { ground: [l.min[1] - if springs { k * (DROP + 0.05) } else { 0.62 }, 0.42], ..Scene::default() };
    for (b, s) in l.shapes.iter().enumerate() {
        let Some(s) = s else { continue };
        match s.kind {
            Kind::Plate | Kind::Bar | Kind::Cymbal => {
                let at = scale(l.placed(poses, b, [0.0; 3]), k);
                out.sheets.push((at, [s.half[0] * k, s.half[1] * k, s.thick * k, s.arch() * k], s.stuff as f32));
            }
            Kind::Stick => {
                let line = l.line(poses, b);
                let half = line.len() / 2;
                for w in [(0, half), (half, line.len() - 1)] {
                    out.solids.push((scale(line[w.0], k), scale(line[w.1], k), s.thick * k, s.stuff as f32));
                }
            }
            _ => {}
        }
    }
    for (h, beater) in with_beaters(c, handles, dips) {
        let up = |v: f32| l.over(poses, h.body, h.at, v).map(|p| scale(p, k));
        if l.shapes.get(h.body).copied().flatten().is_none_or(|s| s.kind == Kind::Stick) {
            continue;
        }
        if let Some(b) = beater {
            let [head, low, top, end] = b.heights();
            if let (Some(a), Some(b0), Some(c), Some(d)) = (up(head), up(low), up(top), up(end)) {
                out.solids.push((a, add(a, [0.0, 1e-3, 0.0]), b.head * k, b.tip));
                out.solids.push((b0, c, 0.75 * COIL_R * k, POLISHED));
                out.solids.push((c, d, ROD_R * k, POLISHED));
            }
        } else {
            let [r, high] = size(h.mark);
            let part = match h.mark {
                Mark::Pickup => BRUSHED,
                Mark::Damper => FELT,
                _ => CASE,
            };
            // A ball sunk into the sheet as far as leaves the piece's height over it.
            let stands = l.stands(poses, h.body, h.at).map(|(foot, axis)| scale(add(foot, scale(axis, high - r)), k));
            if let (true, Some(p)) = (r > 0.0, stands) {
                out.solids.push((p, add(p, [0.0, 1e-3, 0.0]), r * k, part));
            }
        }
    }
    out
}

/// It in lines, at rest: its bodies' outlines with a grid over the sheets, and what is placed on
/// them.
pub fn wires(c: &Contraption, l: &Layout, handles: &[Handle]) -> Vec<Vec<V3>> {
    let still = [Motion::default(); BODIES];
    let mut out: Vec<Vec<V3>> = Vec::new();
    for s in l.shapes.iter().flatten() {
        let at = |x: f32, y: f32, down: f32| add(s.at, add(s.local(x, y), [0.0, -down, 0.0]));
        match s.kind {
            Kind::Plate | Kind::Bar => {
                let (nx, ny) = if s.kind == Kind::Plate { (12, 8) } else { (16, 2) };
                out.extend((0..=nx).map(|i| i as f32 / nx as f32).map(|x| vec![at(x, 0.0, 0.0), at(x, 1.0, 0.0)]));
                out.extend((0..=ny).map(|i| i as f32 / ny as f32).map(|y| vec![at(0.0, y, 0.0), at(1.0, y, 0.0)]));
                let corners = [[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0], [0.0, 0.0]];
                out.push(corners.iter().map(|c| at(c[0], c[1], s.thick)).collect());
                out.extend(corners[..4].iter().map(|c| vec![at(c[0], c[1], 0.0), at(c[0], c[1], s.thick)]));
            }
            Kind::Cymbal => {
                let way = |k: usize, of: usize| (TAU * k as f32 / of as f32).sin_cos();
                let place = |r: f32, (sin, cos): (f32, f32), down: f32| add(s.at, sub(s.round(r * cos, r * sin), [0.0, down, 0.0]));
                out.extend([1.0, 0.87, 0.75, 0.62, 0.5, 0.37, 0.24, 0.1].map(|r| (0..=48).map(|k| place(r, way(k, 48), 0.0)).collect()));
                out.push((0..=48).map(|k| place(1.0, way(k, 48), s.deep(1.0))).collect());
                out.extend((0..12).map(|k| (0..=20).map(|i| place(0.1 + 0.045 * i as f32, way(k, 12), 0.0)).collect()));
            }
            _ => out.push(vec![at(0.0, 0.5, 0.0), at(1.0, 0.5, 0.0)]),
        }
    }
    if let Some(chain) = Hung::of(c, l) {
        out.push(chain.beads(l, &still, [0.0; RESTS]));
    }
    for (h, beater) in with_beaters(c, handles, [0.0; 2]) {
        let Some(foot) = l.over(&still, h.body, h.at, 0.0) else { continue };
        let ring = |r: f32, up: f32| -> Vec<V3> {
            let turn = |k: usize| (TAU * k as f32 / 20.0).sin_cos();
            (0..=20).map(turn).map(|(s, c)| add(foot, [r * c, up, r * s])).collect()
        };
        if let Some(b) = beater {
            let [head, low, top, end] = b.heights();
            out.push(ring(b.head, head));
            let facing = |k: usize| (TAU * k as f32 / 20.0).sin_cos();
            out.push((0..=20).map(facing).map(|(s, c)| add(foot, [b.head * c, head + b.head * s, 0.0])).collect());
            out.push(vec![add(foot, [0.0, head + b.head, 0.0]), add(foot, [0.0, end, 0.0])]);
            out.push(wound(add(foot, [0.0, low, 0.0]), add(foot, [0.0, top, 0.0]), COIL_R).into_iter().step_by(3).collect());
        } else if let Mark::Sensor(_) = h.mark {
            // A chip: its outline and its die's.
            let square = |half: f32| -> Vec<V3> {
                [[-1.0, -1.0], [1.0, -1.0], [1.0, 1.0], [-1.0, 1.0], [-1.0, -1.0]]
                    .iter()
                    .map(|[x, z]| add(foot, [half * x, CHIP_HIGH, half * z]))
                    .collect()
            };
            out.extend([square(CHIP_HALF), square(0.3 * CHIP_HALF)]);
        } else {
            let [r, high] = size(h.mark);
            if r > 0.0 {
                out.extend([ring(r, 0.0), ring(r, high)]);
            }
        }
    }
    out.iter().map(|line| line.iter().map(|p| scale(*p, l.scale)).collect()).collect()
}

// ---- the hand: what the pointer is on -------------------------------------------------------------

/// Where on body `b` at rest the sight lands, its shares not held to 0 … 1, and how far from the
/// eye; none when it runs along it. On a stick or a string: the nearest place of its length, and
/// `off` how far the sight passes from it.
pub struct Landed {
    pub at: [f32; 2],
    pub far: f32,
    pub off: f32,
}

pub fn lands(l: &Layout, b: usize, sight: &Sight) -> Option<Landed> {
    let s = l.shapes.get(b)?.as_ref()?;
    let origin = scale(s.at, l.scale);
    match s.kind {
        Kind::None => None,
        Kind::Plate | Kind::Bar => {
            if sight.dir[1].abs() < 1e-4 {
                return None;
            }
            let t = (origin[1] - sight.from[1]) / sight.dir[1];
            let p = sub(add(sight.from, scale(sight.dir, t)), origin);
            let at = [0.5 + 0.5 * p[0] / (s.half[0] * l.scale), 0.5 - 0.5 * p[2] / (s.half[1] * l.scale)];
            (t > 0.0).then_some(Landed { at, far: t, off: 0.0 })
        }
        Kind::Cymbal => {
            let (at, far) = on_cymbal(s, l.scale, sub(sight.from, origin), sight.dir)?;
            Some(Landed { at, far, off: 0.0 })
        }
        Kind::Stick | Kind::String => {
            let long = s.length() * l.scale;
            let (from, axis) =
                if s.kind == Kind::Stick { (origin, [0.0, long, 0.0]) } else { (add(origin, [-0.5 * long, 0.0, 0.0]), [long, 0.0, 0.0]) };
            let (off, far, x) = beside(sight, from, add(from, axis))?;
            Some(Landed { at: [x, 0.5], far, off })
        }
    }
}

/// Where a sight from `from` along `dir` (a cymbal's own frame, drawn `k` of its size) first meets its top, and how
/// far off: past its rim it goes on flat, so that what is dragged over it is still followed.
fn on_cymbal(s: &Shape, k: f32, from: V3, dir: V3) -> Option<([f32; 2], f32)> {
    if dir[1].abs() < 1e-4 {
        return None;
    }
    let size = s.half[0] * k;
    let place = |t: f32| add(from, scale(dir, t));
    let over = |t: f32| {
        let p = place(t);
        p[1] - size * s.rise(p[0].hypot(p[2]) / size)
    };
    // (Between the heights of its highest point and its lowest.)
    let ends = [1.001 * s.arch() * k + 1e-4, 0.0].map(|y| (y - from[1]) / dir[1]);
    let (mut a, far) = (ends[0].min(ends[1]).max(0.0), ends[0].max(ends[1]));
    if far <= 0.0 {
        return None;
    }
    const STEPS: usize = 48;
    let (step, sign) = ((far - a) / STEPS as f32, over(a) >= 0.0);
    let mut b = far;
    for i in 1..=STEPS {
        let t = a + step;
        if i == STEPS || (over(t) >= 0.0) != sign {
            b = t;
            break;
        }
        a = t;
    }
    for _ in 0..16 {
        let t = 0.5 * (a + b);
        if (over(t) >= 0.0) == sign { a = t } else { b = t }
    }
    let p = place(b);
    Some(([0.5 + 0.5 * p[0] / size, 0.5 - 0.5 * p[2] / size], b))
}

/// The body under the sight and the place on it (0 … 1 each way): the nearest to the eye; a stick
/// or a string is taken within `near` of it.
pub fn under(l: &Layout, sight: &Sight, near: f32) -> Option<(usize, [f32; 2])> {
    let on = |b: usize| {
        let s = l.shapes[b]?;
        let hit = lands(l, b, sight)?;
        let inside = match s.kind {
            Kind::Stick | Kind::String => hit.off <= near.max(s.thick * l.scale),
            Kind::Cymbal => about(hit.at).iter().map(|v| v * v).sum::<f32>() <= 1.02,
            _ => hit.at.iter().all(|v| (0.0..=1.0).contains(v)),
        };
        // What is thin goes before the sheet it stands on.
        let far = hit.far - if matches!(s.kind, Kind::Stick | Kind::String) { 0.3 } else { 0.0 };
        inside.then_some((far, b, hit.at.map(|v| v.clamp(0.0, 1.0))))
    };
    (0..BODIES).filter_map(on).min_by(|a, b| a.0.total_cmp(&b.0)).map(|(_, b, at)| (b, at))
}

/// An exciter's axis at rest, over the place `h`: its head's middle, its spring's lower end and
/// upper end. None where it is drawn as a ring (on a stick).
pub fn beater_axis(l: &Layout, h: &Handle, b: &Beater) -> Option<[V3; 3]> {
    let s = l.shapes.get(h.body)?.filter(|s| s.kind != Kind::Stick)?;
    let foot = add(s.at, s.local(h.at[0], h.at[1]));
    let [head, low, top, _] = b.heights();
    Some([head, low, top + COLLAR_H].map(|v| scale(add(foot, [0.0, v, 0.0]), l.scale)))
}

/// Which exciter's spring is under the sight (`beaters`: each one's handle and itself), taken
/// within `near` of it: the nearest to the eye.
pub fn spring_under(l: &Layout, sight: &Sight, beaters: impl Iterator<Item = (Handle, Beater)>, near: f32) -> Option<usize> {
    let hit = |(h, b): (Handle, Beater)| {
        let [_, low, top] = beater_axis(l, &h, &b)?;
        let (off, far, x) = beside(sight, low, top)?;
        (off <= near.max(1.3 * COIL_R * l.scale) && (0.0..=1.0).contains(&x)).then_some((far, b.exciter))
    };
    beaters.filter_map(hit).min_by(|a, b| a.0.total_cmp(&b.0)).map(|(_, i)| i)
}

/// How near the sight passes the line from `a` to `b`, how far from the eye that is, and where
/// along the line (0 … 1, not held to it); none when it runs along it.
fn beside(sight: &Sight, a: V3, b: V3) -> Option<(f32, f32, f32)> {
    let long = len(sub(b, a)).max(1e-6);
    let axis = scale(sub(b, a), 1.0 / long);
    let w = sub(sight.from, a);
    let c = dot(sight.dir, axis);
    let (d, e) = (dot(sight.dir, w), dot(axis, w));
    let den = 1.0 - c * c;
    if den < 1e-6 {
        return None;
    }
    let t = (c * e - d) / den;
    let x = (e + c * t) / long;
    let q = sub(add(a, scale(axis, x.clamp(0.0, 1.0) * long)), sight.from);
    let far = dot(q, sight.dir);
    (t > 0.0).then_some((len(sub(q, scale(sight.dir, far))), t, x))
}

/// The pull (along and across, length 1 at most) of a hand holding stick `b` at `height` whose
/// sight is `sight` now: the held point follows the pointer in the plane facing the eye.
pub fn pull(l: &Layout, b: usize, sight: &Sight, height: f32) -> [f32; 2] {
    let (Some(held), Some(s)) = (l.rest(b, [height, 0.5]), l.shapes[b]) else { return [0.0; 2] };
    let facing = unit(sub(sight.from, held));
    let den = dot(sight.dir, facing);
    if den.abs() < 1e-5 {
        return [0.0; 2];
    }
    let t = dot(sub(held, sight.from), facing) / den;
    let off = sub(add(sight.from, scale(sight.dir, t)), held);
    let reach = bend(height, height).0.max(0.05) * STICK_REACH * s.length() * l.scale;
    let tip = [off[0] / reach, off[2] / reach];
    let far = (tip[0] * tip[0] + tip[1] * tip[1]).sqrt();
    if far > 1.0 { tip.map(|v| v / far) } else { tip }
}

/// How the pose of a body's motion is drawn: a tilt and a lift.
pub fn pose_of(tilt: [f32; 2], lift: f32) -> Pose {
    Pose { tilt: tilt.map(|t| t.clamp(-1.0, 1.0) * MAX_TILT), lift: lift.clamp(-1.0, 1.0) * MAX_LIFT, ..Pose::default() }
}
