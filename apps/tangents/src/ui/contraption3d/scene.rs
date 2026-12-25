//! A contraption's shape, built from its config for each frame: every body in its own stuff, the
//! springs between them, and what is placed on them (the transducer a drum, the pickups studs, the
//! exciters beaters over the place they hit, the dampers felt pads).
//!
//! **Where the bodies are** ([`Layout::of`]): the config says what is joined to what, not where in
//! the room it is. A stick stands where it stands; of two bodies a spring joins, the first hangs
//! over the second with the two places one above the other; bodies nothing joins lie side by
//! side. All of it is centred, and drawn smaller only when it would be too large to hold.
//!
//! Units and axes are `ui::pop3d::scene`'s: y is up, a plate's long side runs along x. A place's
//! second share grows away from the eye (z = −), as its pad's does up. Sizes are drawn on a log
//! scale, so a string is still a string beside a plate three metres long.

use super::sim::{BUMPS, Motion};
use crate::ui::object3d::mesh::{Vertex, cross, dot, len};
use crate::ui::place_pad::Mark;
use crate::ui::pop3d::scene::{
    BASE, MARK, MAX_LIFT, MAX_TILT, Mesh, Pose, SPRING, STICK_SIDES, STUFF, Sight, V3, WIRE_R, WIRE_SIDES, add, bend, coil, scale, sub, unit,
};
use soundcraft_dsp::plugins::contraption::{BODIES, Body, Contraption, Hold, Kind, MATERIALS, Stuff, Way};

/// How far a spring to the ground reaches down, and the farthest a spring holds two bodies apart.
const DROP: f32 = 0.5;
/// Felt, after the bodies' own surfaces.
const FELT: f32 = STUFF + 5.0;
/// Between two bodies nothing joins.
const APART: f32 = 0.3;
/// The largest a contraption is drawn (half its widest).
const LARGEST: f32 = 1.75;
/// The highest a sheet's surface is drawn above its rest by one of its bumps.
const RIPPLE: f32 = 0.055;
/// How far the tip of a stick is drawn pulled, and the middle of a string (shares of the length).
const STICK_REACH: f32 = 0.62;
const STRING_REACH: f32 = 0.12;
/// How far over the place it hits a beater waits.
pub const POISE: f32 = 0.16;

/// `v` between `lo` and `hi` on a log scale, 0 … 1.
pub fn along(v: f32, lo: f32, hi: f32) -> f32 {
    ((v.max(1e-9) / lo).ln() / (hi / lo).ln()).clamp(0.0, 1.0)
}

/// Which of `MATERIALS` a stuff looks like: the nearest by its stiffness and density.
pub fn looks_like(s: &Stuff) -> usize {
    let far = |a: f32, b: f32| (a.max(1e-6) / b.max(1e-6)).ln().abs();
    let off = |i: usize| far(s.stiffness, MATERIALS[i].stiffness) + 1.5 * far(s.density, MATERIALS[i].density);
    (0..MATERIALS.len()).min_by(|a, b| off(*a).total_cmp(&off(*b))).unwrap_or(0)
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
}

impl Shape {
    fn of(b: &Body) -> Option<Shape> {
        let half = 0.5 * (0.5 + 1.9 * along(b.size, 3.0, 300.0));
        let t = along(b.thickness, 0.1, 50.0);
        let (width, thick) = match b.kind {
            Kind::None => return None,
            Kind::Plate | Kind::Bar => (half / b.shape.max(1.0), 0.01 + 0.11 * t),
            Kind::Stick => (0.0, 0.012 + 0.05 * t),
            Kind::String => (0.0, 0.006 + 0.03 * t),
        };
        Some(Shape { kind: b.kind, half: [half, width], thick, at: [0.0; 3], stuff: looks_like(&b.stuff), springs: b.springs.place.clamp(0.0, 0.45) })
    }

    pub fn length(&self) -> f32 {
        2.0 * self.half[0]
    }

    /// The place (`x`, `y`) on it, in its own frame.
    pub fn local(&self, x: f32, y: f32) -> V3 {
        match self.kind {
            Kind::Stick => [0.0, x * self.length(), 0.0],
            Kind::String => [self.half[0] * (2.0 * x - 1.0), 0.0, 0.0],
            _ => [self.half[0] * (2.0 * x - 1.0), 0.0, self.half[1] * (1.0 - 2.0 * y)],
        }
    }

    /// Its box at rest, in its own frame.
    fn bounds(&self) -> (V3, V3) {
        let [hx, hz] = self.half;
        match self.kind {
            Kind::Stick => ([-self.thick, 0.0, -self.thick], [self.thick, self.length(), self.thick]),
            Kind::String => ([-hx, -self.thick, -self.thick], [hx, self.thick, self.thick]),
            _ => ([-hx, -self.thick, -hz], [hx, 0.0, hz]),
        }
    }

    /// How the place (`x`, `y`, its own frame's shares −1 … 1) of a sheet or a bar is lifted by
    /// its bumps.
    fn bumped(&self, m: &Motion, x: f32, y: f32) -> f32 {
        let give = RIPPLE * (self.half[0] / 0.98).min(1.2);
        (0..BUMPS).map(|k| m.bumps[k].at.clamp(-1.0, 1.0) * bump(self.kind, k, x, y)).sum::<f32>() * give
    }
}

/// The bump `k` of a body of `kind` at (`x`, `y`), −1 … 1 each way: the likes of its lowest
/// shapes (a free sheet's twist, saddle and rings; a free bar's bends; a string's halves).
pub fn bump(kind: Kind, k: usize, x: f32, y: f32) -> f32 {
    use std::f32::consts::PI;
    match (kind, k) {
        (Kind::String, k) => ((k as f32 + 1.0) * PI * 0.5 * (x + 1.0)).sin(),
        (Kind::Stick | Kind::None, _) => 0.0,
        (Kind::Bar, 0) => 1.5 * x * x - 0.6,
        (Kind::Bar, 1) => 1.6 * x * x * x - x,
        (Kind::Bar, 2) => (2.0 * PI * x).cos() * 0.7,
        (Kind::Bar, _) => (2.5 * PI * x).sin() * 0.5,
        (Kind::Plate, 0) => x * y,
        (Kind::Plate, 1) => 0.8 * (x * x - y * y),
        (Kind::Plate, 2) => 0.8 * (0.5 - (x * x + y * y)).clamp(-1.2, 0.5),
        (Kind::Plate, _) => 0.6 * (PI * 1.5 * x).sin() * (PI * y).cos(),
    }
}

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
                let under = if matches!(sa.kind, Kind::Plate | Kind::Bar) { sa.thick } else { 0.0 };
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
            Kind::Plate | Kind::Bar => [p[0], p[1] + s.bumped(&poses[b], p[0] / s.half[0].max(1e-6), -p[2] / s.half[1].max(1e-6)), p[2]],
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

/// A sheet or a bar as it stands: a grid over its top, one under it, and the sides.
fn sheet(m: &mut Mesh, l: &Layout, poses: &[Motion; BODIES], b: usize, s: &Shape) {
    let (nx, nz) = if s.kind == Kind::Plate { (20usize, 14usize) } else { (28, 2) };
    let part = STUFF + s.stuff as f32;
    let at = |i: usize, k: usize, y: f32| {
        let (x, z) = (i as f32 / nx as f32, k as f32 / nz as f32);
        [s.half[0] * (2.0 * x - 1.0), y, s.half[1] * (2.0 * z - 1.0)]
    };
    let put = |i: usize, k: usize, y: f32| l.placed(poses, b, at(i, k, y));
    let side = |i: usize, k: usize| [part, at(i, k, 0.0)[2]];
    for (y, out) in [(0.0, 1.0), (-s.thick, -1.0)] {
        let first = m.vertices.len() as u32;
        for k in 0..=nz {
            for i in 0..=nx {
                let dx = sub(put((i + 1).min(nx), k, y), put(i.saturating_sub(1), k, y));
                let dz = sub(put(i, (k + 1).min(nz), y), put(i, k.saturating_sub(1), y));
                m.vertices.push(Vertex { pos: put(i, k, y), normal: scale(unit(cross(dz, dx)), out), side: side(i, k) });
            }
        }
        let w = nx as u32 + 1;
        for k in 0..nz as u32 {
            for i in 0..nx as u32 {
                let a = first + k * w + i;
                m.indices.extend([a, a + 1, a + w, a + 1, a + w + 1, a + w]);
            }
        }
    }
    let rim: [(Vec<(usize, usize)>, V3); 4] = [
        ((0..=nx).map(|i| (i, 0)).collect(), [0.0, 0.0, -1.0]),
        ((0..=nx).map(|i| (i, nz)).collect(), [0.0, 0.0, 1.0]),
        ((0..=nz).map(|k| (0, k)).collect(), [-1.0, 0.0, 0.0]),
        ((0..=nz).map(|k| (nx, k)).collect(), [1.0, 0.0, 0.0]),
    ];
    for (line, normal) in rim {
        let first = m.vertices.len() as u32;
        let normal = poses[b].pose().turned(normal);
        for (i, k) in &line {
            for y in [0.0, -s.thick] {
                m.vertices.push(Vertex { pos: put(*i, *k, y), normal, side: side(*i, *k) });
            }
        }
        for q in 0..line.len() as u32 - 1 {
            let a = first + 2 * q;
            m.indices.extend([a, a + 1, a + 2, a + 1, a + 3, a + 2]);
        }
    }
}

/// A coil of wire from `foot` to `top`.
fn spring(m: &mut Mesh, foot: V3, top: V3) {
    m.tube(&coil(foot, top), WIRE_R * 0.8, WIRE_SIDES, unit(sub(top, foot)), SPRING, false);
}

/// The springs a body rides on, each to a foot of its own on the ground.
fn ground_springs(m: &mut Mesh, l: &Layout, poses: &[Motion; BODIES], b: usize, s: &Shape) {
    let (x, z) = (s.springs, if s.kind == Kind::Plate { s.springs } else { 0.5 });
    let spots: &[[f32; 2]] =
        if s.kind == Kind::Plate { &[[x, z], [1.0 - x, z], [1.0 - x, 1.0 - z], [x, 1.0 - z]] } else { &[[x, 0.5], [1.0 - x, 0.5]] };
    for spot in spots {
        let under = add(s.local(spot[0], spot[1]), [0.0, -s.thick, 0.0]);
        let rest = add(s.at, under);
        foot(m, rest, l.placed(poses, b, under));
    }
}

/// A spring from `top` to the ground under where it is at rest.
fn foot(m: &mut Mesh, rest: V3, top: V3) {
    let ground = [rest[0], rest[1] - DROP, rest[2]];
    spring(m, ground, top);
    m.tube(&[add(ground, [0.0, -0.03, 0.0]), ground], 0.11, STICK_SIDES, [0.0, 0.0, 1.0], BASE, false);
}

/// What is placed at `h`: `dip` is how far down an exciter is just now (0 poised … 1 on the body)
/// and `tip` the surface of its head.
fn placed(m: &mut Mesh, l: &Layout, poses: &[Motion; BODIES], h: &Handle, dip: f32, tip: f32) {
    let Some(s) = l.shapes.get(h.body).copied().flatten() else { return };
    let aside = [0.0, 0.0, 1.0];
    let mut post = |from: f32, to: f32, r: f32, part: f32, dome: bool| {
        if let (Some(a), Some(b)) = (l.over(poses, h.body, h.at, from), l.over(poses, h.body, h.at, to)) {
            m.tube(&[a, b], r, STICK_SIDES, aside, part, dome);
        }
    };
    if s.kind == Kind::Stick {
        // A ring round it.
        let part = match h.mark {
            Mark::Pickup => MARK,
            Mark::Exciter => SPRING,
            _ => BASE,
        };
        if let Some((p, run)) = l.stick_at(poses, h.body, h.at[0].clamp(0.03, 1.0)) {
            m.tube(&[sub(p, scale(run, 0.03)), add(p, scale(run, 0.03))], s.thick * 1.4 + 0.014, STICK_SIDES, aside, part, false);
        }
        return;
    }
    match h.mark {
        Mark::Transducer => {
            post(0.0, 0.055, 0.085, BASE, false);
            post(0.055, 0.075, 0.045, SPRING, false);
        }
        Mark::Pickup => post(0.0, 0.05, 0.042, MARK, false),
        Mark::Damper => post(0.0, 0.025, 0.09, FELT, false),
        Mark::Exciter => {
            let up = POISE * (1.0 - dip.clamp(-0.6, 1.0));
            post(up, up + 0.075, 0.034, tip, false);
            // (Its shaft in the channel's colour: to be found at a glance.)
            post(up + 0.075, up + 0.46, 0.011, STUFF + 1.0, true);
        }
        Mark::Joint => {}
    }
}

/// A tip's surface: `TIPS`' names among the parts (wood, metal, glass, felt, rubber).
fn tip_part(tip: usize) -> f32 {
    [STUFF + 2.0, STUFF + 4.0, STUFF + 3.0, FELT, STUFF].get(tip).copied().unwrap_or(BASE)
}

/// The contraption as `poses` have it, with what is placed on it. `dips`: the exciters', each how
/// far down it is; `springs`: whether what holds its bodies up is drawn.
pub fn build(c: &Contraption, l: &Layout, poses: &[Motion; BODIES], handles: &[Handle], dips: [f32; 2], springs: bool) -> Mesh {
    let mut m = Mesh { vertices: Vec::with_capacity(4096), indices: Vec::with_capacity(20_000) };
    for (b, s) in l.shapes.iter().enumerate() {
        let Some(s) = s else { continue };
        let part = STUFF + s.stuff as f32;
        match s.kind {
            Kind::Plate | Kind::Bar => sheet(&mut m, l, poses, b, s),
            Kind::Stick => m.tube(&l.line(poses, b), s.thick, STICK_SIDES, [0.0, 0.0, 1.0], part, true),
            Kind::String => {
                let line: Vec<V3> = (0..=32).map(|k| l.placed(poses, b, s.local(k as f32 / 32.0, 0.5))).collect();
                m.tube(&line, s.thick, 6, [0.0, 0.0, 1.0], part, false);
                for x in [0.0, 1.0] {
                    let p = add(s.at, s.local(x, 0.5));
                    m.tube(&[add(p, [0.0, -0.05, 0.0]), add(p, [0.0, 0.05, 0.0])], 0.03, STICK_SIDES, [0.0, 0.0, 1.0], BASE, false);
                }
            }
            Kind::None => {}
        }
        if springs && matches!(s.kind, Kind::Plate | Kind::Bar) {
            ground_springs(&mut m, l, poses, b, s);
        }
    }
    for (a, at, to) in &l.joints {
        let Some(s) = l.shapes[*a] else { continue };
        let under = if matches!(s.kind, Kind::Plate | Kind::Bar) { -s.thick } else { 0.0 };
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
    let mut exciters = c.exciters.iter().zip(dips).filter(|(e, _)| e.way != Way::None && c.there(&e.at));
    for h in handles {
        let (tip, dip) = if h.mark == Mark::Exciter { exciters.next().map_or((BASE, 0.0), |(e, d)| (tip_part(e.tip), d)) } else { (BASE, 0.0) };
        placed(&mut m, l, poses, h, dip, tip);
    }
    for v in &mut m.vertices {
        v.pos = scale(v.pos, l.scale);
    }
    m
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
        Kind::Stick | Kind::String => {
            // The nearest points of two lines: the sight, and the body's own.
            let (from, axis) =
                if s.kind == Kind::Stick { (origin, [0.0, 1.0, 0.0]) } else { (add(origin, [-s.half[0] * l.scale, 0.0, 0.0]), [1.0, 0.0, 0.0]) };
            let w = sub(sight.from, from);
            let b = dot(sight.dir, axis);
            let (d, e) = (dot(sight.dir, w), dot(axis, w));
            let den = 1.0 - b * b;
            if den < 1e-6 {
                return None;
            }
            let t = (b * e - d) / den;
            let long = s.length() * l.scale;
            let x = (e + b * t) / long;
            let near = add(from, scale(axis, x.clamp(0.0, 1.0) * long));
            let q = sub(near, sight.from);
            let far = dot(q, sight.dir);
            let off = len(sub(q, scale(sight.dir, far)));
            (t > 0.0).then_some(Landed { at: [x, 0.5], far: t, off })
        }
    }
}

/// The body under the sight and the place on it (0 … 1 each way): the nearest to the eye; a stick
/// or a string is taken within `near` of it.
pub fn under(l: &Layout, sight: &Sight, near: f32) -> Option<(usize, [f32; 2])> {
    let on = |b: usize| {
        let s = l.shapes[b]?;
        let hit = lands(l, b, sight)?;
        let inside = match s.kind {
            Kind::Stick | Kind::String => hit.off <= near.max(s.thick * l.scale),
            _ => hit.at.iter().all(|v| (0.0..=1.0).contains(v)),
        };
        // What is thin goes before the sheet it stands on.
        let far = hit.far - if matches!(s.kind, Kind::Stick | Kind::String) { 0.3 } else { 0.0 };
        inside.then_some((far, b, hit.at.map(|v| v.clamp(0.0, 1.0))))
    };
    (0..BODIES).filter_map(on).min_by(|a, b| a.0.total_cmp(&b.0)).map(|(_, b, at)| (b, at))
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

/// The place of `at` as a body's motion takes it: −1 … 1 along and away from the eye.
pub fn about(at: [f32; 2]) -> [f32; 2] {
    at.map(|v| 2.0 * v - 1.0)
}
