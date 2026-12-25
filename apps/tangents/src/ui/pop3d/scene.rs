//! The contraption's shape, built in code for each frame: a base, four springs standing on it,
//! the plate on the springs, the stick standing on the plate (a collar at its foot), and a
//! mark where the pickup is. The plate is drawn as it bounces and tilts, the springs between
//! the base and wherever the plate has their tops, and the stick bent as a clamped rod bends
//! (its length kept).
//!
//! Units: the plate's long side is [`PLATE_LONG`]; y is up; the plate's top is at y = 0 at rest.
//! Places on the plate are 0 … 1 along its long side (x) and its short side (z).

use crate::ui::object3d::mesh::{STRIDE, Vertex, cross, dot, len};

/// The plate's long side, and how far under its top the base lies.
pub const PLATE_LONG: f32 = 2.3;
pub const DROP: f32 = 0.6;
/// The base's thickness.
const BASE_T: f32 = 0.05;
/// The steepest the plate is drawn tilted (radians) and the farthest it is lifted.
pub const MAX_TILT: f32 = 0.2;
pub const MAX_LIFT: f32 = 0.16;
/// Rings along the stick, and sides round it.
const STICK_RINGS: usize = 22;
pub const STICK_SIDES: usize = 12;
/// A spring: turns, points a turn, sides of its wire, the coil's and the wire's radius.
const TURNS: f32 = 4.0;
const PER_TURN: usize = 12;
pub const WIRE_SIDES: usize = 5;
const COIL_R: f32 = 0.085;
pub const WIRE_R: f32 = 0.017;

/// The parts' materials (a vertex's first `side` value; see `pop.wgsl`).
pub const PLATE: f32 = 0.0;
pub const STICK: f32 = 1.0;
pub const SPRING: f32 = 2.0;
pub const BASE: f32 = 3.0;
pub const MARK: f32 = 4.0;
/// `MATERIALS`' surfaces, from this one on (what `ui::contraption3d` draws its bodies in).
pub const STUFF: f32 = 5.0;

pub type V3 = [f32; 3];

pub fn add(a: V3, b: V3) -> V3 {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}
pub fn sub(a: V3, b: V3) -> V3 {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}
pub fn scale(a: V3, k: f32) -> V3 {
    [a[0] * k, a[1] * k, a[2] * k]
}
pub fn unit(a: V3) -> V3 {
    let l = len(a);
    if l > 1e-9 { scale(a, 1.0 / l) } else { [0.0, 1.0, 0.0] }
}

/// What it looks like at rest: from the instrument's settings (see [`Look::of`]).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Look {
    /// The plate's half sides (x, z) and thickness.
    pub half: [f32; 2],
    pub thick: f32,
    /// The stick's length and radius.
    pub length: f32,
    pub radius: f32,
    /// Where the stick stands and where the pickup is (0 … 1 each way; on the stick, the
    /// pickup's first value is its height).
    pub mount: [f32; 2],
    pub pickup: [f32; 2],
    pub on_stick: bool,
    /// How far in from the corners the springs stand (0 … 0.45 of a side).
    pub springs: f32,
}

/// `v` between `lo` and `hi` on a log scale, 0 … 1.
fn along(v: f32, lo: f32, hi: f32) -> f32 {
    ((v.max(1e-9) / lo).ln() / (hi / lo).ln()).clamp(0.0, 1.0)
}

impl Look {
    /// From the sliders: the stick's length (cm) and thickness (mm), the plate's shape (long
    /// side over short) and thickness (mm), and the places. Sizes are drawn on a log scale, so
    /// the smallest stick is still a stick and the largest still fits.
    pub fn of(stick: [f32; 2], plate: [f32; 2], mount: [f32; 2], pickup: [f32; 2], on_stick: bool, springs: f32) -> Look {
        Look {
            half: [0.5 * PLATE_LONG, 0.5 * PLATE_LONG / plate[0].clamp(1.0, 3.0)],
            thick: 0.03 + 0.09 * along(plate[1], 0.2, 10.0),
            length: 0.6 + 1.3 * along(stick[0], 3.0, 40.0),
            radius: 0.022 + 0.07 * along(stick[1], 1.0, 20.0),
            mount: [mount[0].clamp(0.0, 1.0), mount[1].clamp(0.0, 1.0)],
            pickup: [pickup[0].clamp(0.0, 1.0), pickup[1].clamp(0.0, 1.0)],
            on_stick,
            springs: springs.clamp(0.0, 0.45),
        }
    }

    /// The point of the plate's top at `at` (0 … 1 each way), at rest.
    pub fn on_plate(&self, at: [f32; 2]) -> V3 {
        [self.half[0] * (2.0 * at[0] - 1.0), 0.0, self.half[1] * (2.0 * at[1] - 1.0)]
    }

    /// The stick's foot, at rest.
    pub fn foot(&self) -> V3 {
        // Kept on the plate: a stick at the very edge stands just inside it.
        let inset = |v: f32, half: f32| (half * (2.0 * v - 1.0)).clamp(-(half - self.radius * 1.8).max(0.0), (half - self.radius * 1.8).max(0.0));
        [inset(self.mount[0], self.half[0]), 0.0, inset(self.mount[1], self.half[1])]
    }

    /// The farthest the tip is drawn pulled.
    pub fn reach(&self) -> f32 {
        0.62 * self.length
    }

    /// The box everything stays in, however it moves: (min, max).
    #[cfg(test)]
    pub fn bounds(&self) -> (V3, V3) {
        let r = self.reach();
        let (hx, hz) = (self.half[0].max(self.foot()[0].abs() + r), self.half[1].max(self.foot()[2].abs() + r));
        ([-hx, -DROP - BASE_T, -hz], [hx, self.length + MAX_LIFT, hz])
    }
}

/// How it stands now: the tip from its rest place (along and across the plate, in units), the
/// height the hand holds at (1 when let go), the plate's tilt each way (radians) and lift.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pose {
    pub tip: [f32; 2],
    pub grab: f32,
    pub tilt: [f32; 2],
    pub lift: f32,
}

impl Default for Pose {
    fn default() -> Self {
        Pose { tip: [0.0; 2], grab: 1.0, tilt: [0.0; 2], lift: 0.0 }
    }
}

impl Pose {
    /// A point of the plate's own frame as the plate has it now: tilted about its middle (a
    /// pull along x dips the plate's +x side), then lifted.
    pub fn placed(&self, p: V3) -> V3 {
        let q = self.turned(p);
        [q[0], q[1] + self.lift, q[2]]
    }

    /// A direction of the plate's frame, turned with it.
    pub fn turned(&self, p: V3) -> V3 {
        // About z (the x side down for a positive tilt), then about x (the z side down).
        let (s, c) = self.tilt[0].sin_cos();
        let q = [c * p[0] + s * p[1], -s * p[0] + c * p[1], p[2]];
        let (s, c) = self.tilt[1].sin_cos();
        [q[0], c * q[1] - s * q[2], s * q[1] + c * q[2]]
    }
}

/// A clamped rod's sideways give at `xi` (0 … 1) when it is pushed at `a` and held, as a share
/// of the tip's: `(give, slope)`.
pub fn bend(xi: f32, a: f32) -> (f32, f32) {
    let a = a.clamp(0.15, 1.0);
    let tip = a * a * (3.0 - a);
    if xi <= a { (xi * xi * (3.0 * a - xi) / tip, (6.0 * a * xi - 3.0 * xi * xi) / tip) } else { (a * a * (3.0 * xi - a) / tip, 3.0 * a * a / tip) }
}

/// The stick's centre line in the plate's frame, foot to tip: bent by `pose.tip`, as long as
/// ever.
pub fn centre_line(look: &Look, pose: &Pose) -> Vec<V3> {
    let n = STICK_RINGS - 1;
    let step = look.length / n as f32;
    let mut at = look.foot();
    let mut line = Vec::with_capacity(STICK_RINGS);
    line.push(at);
    for k in 0..n {
        let xi = (k as f32 + 0.5) / n as f32;
        let (_, slope) = bend(xi, pose.grab);
        let dir = unit([pose.tip[0] * slope / look.length, 1.0, pose.tip[1] * slope / look.length]);
        at = add(at, scale(dir, step));
        line.push(at);
    }
    line
}

pub struct Mesh {
    pub vertices: Vec<Vertex>,
    pub indices: Vec<u32>,
}

impl Mesh {
    pub fn push(&mut self, pos: V3, normal: V3, part: f32) -> u32 {
        self.vertices.push(Vertex { pos, normal, side: [part, 0.0] });
        (self.vertices.len() - 1) as u32
    }

    /// A tube along `line`, `radius` thick with `sides` sides; `aside` is a direction the line
    /// never runs along (the frame is set against it); the ends are closed, the last one domed
    /// when `dome`.
    pub fn tube(&mut self, line: &[V3], radius: f32, sides: usize, aside: V3, part: f32, dome: bool) {
        if line.len() < 2 {
            return;
        }
        let first = self.vertices.len() as u32;
        let last = line.len() - 1;
        for (i, p) in line.iter().enumerate() {
            let t = unit(sub(line[(i + 1).min(last)], line[i.saturating_sub(1)]));
            let u = unit(cross(aside, t));
            let w = cross(t, u);
            for k in 0..sides {
                let (s, c) = (std::f32::consts::TAU * k as f32 / sides as f32).sin_cos();
                let n = add(scale(u, c), scale(w, s));
                self.push(add(*p, scale(n, radius)), n, part);
            }
        }
        let n = sides as u32;
        for i in 0..last as u32 {
            for k in 0..n {
                let (a, b) = (first + i * n + k, first + i * n + (k + 1) % n);
                let (c, d) = (a + n, b + n);
                self.indices.extend([a, b, c, b, d, c]);
            }
        }
        for (end, ring, out) in [(0, first, -1.0), (last, first + last as u32 * n, 1.0)] {
            let t = scale(unit(sub(line[(end + 1).min(last)], line[end.saturating_sub(1)])), out);
            let rise = if dome && end == last { radius * 0.7 } else { 0.0 };
            let centre = self.push(add(line[end], scale(t, rise)), t, part);
            for k in 0..n {
                self.indices.extend([centre, ring + k, ring + (k + 1) % n]);
            }
        }
    }

    /// A box about `centre` with the half sizes `half`, each face flat; `place` puts a point of
    /// it where it goes and `turn` a direction.
    pub fn slab(&mut self, centre: V3, half: V3, part: f32, place: &dyn Fn(V3) -> V3, turn: &dyn Fn(V3) -> V3) {
        for axis in 0..3 {
            for sign in [-1.0f32, 1.0] {
                let (u, v) = ((axis + 1) % 3, (axis + 2) % 3);
                let mut normal = [0.0; 3];
                normal[axis] = sign;
                let first = self.vertices.len() as u32;
                for (a, b) in [(-1.0f32, -1.0f32), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)] {
                    let mut p = centre;
                    p[axis] += sign * half[axis];
                    p[u] += a * half[u];
                    p[v] += b * half[v];
                    self.push(place(p), turn(normal), part);
                }
                self.indices.extend([first, first + 1, first + 2, first, first + 2, first + 3]);
            }
        }
    }
}

/// Where the four springs stand under the plate (its frame, at the plate's underside).
pub fn spring_tops(look: &Look) -> [V3; 4] {
    let (x, z) = (look.half[0] * (1.0 - 2.0 * look.springs), look.half[1] * (1.0 - 2.0 * look.springs));
    [[-x, -look.thick, -z], [x, -look.thick, -z], [x, -look.thick, z], [-x, -look.thick, z]]
}

/// A spring's wire from `foot` up to `top`: a coil, however long it has to be.
pub fn coil(foot: V3, top: V3) -> Vec<V3> {
    let axis = sub(top, foot);
    let up = unit(axis);
    let u = unit(cross([0.0, 0.0, 1.0], up));
    let w = cross(up, u);
    let n = (TURNS * PER_TURN as f32) as usize;
    (0..=n)
        .map(|k| {
            let t = k as f32 / n as f32;
            let (s, c) = (std::f32::consts::TAU * TURNS * t).sin_cos();
            add(add(foot, scale(axis, t)), add(scale(u, COIL_R * c), scale(w, COIL_R * s)))
        })
        .collect()
}

/// The contraption as `pose` has it.
pub fn build(look: &Look, pose: &Pose) -> Mesh {
    let mut m = Mesh { vertices: Vec::with_capacity(2600), indices: Vec::with_capacity(13_000) };
    let still = |p: V3| p;
    let placed = |p: V3| pose.placed(p);
    let turned = |p: V3| pose.turned(p);
    // The base, a little larger than the plate.
    m.slab([0.0, -DROP - 0.5 * BASE_T, 0.0], [look.half[0] + 0.06, 0.5 * BASE_T, look.half[1] + 0.06], BASE, &still, &still);
    for top in spring_tops(look) {
        let foot = [top[0], -DROP, top[2]];
        let top = pose.placed(top);
        let up = unit(sub(top, foot));
        m.tube(&coil(foot, top), WIRE_R, WIRE_SIDES, up, SPRING, false);
    }
    m.slab([0.0, -0.5 * look.thick, 0.0], [look.half[0], 0.5 * look.thick, look.half[1]], PLATE, &placed, &turned);
    let line: Vec<V3> = centre_line(look, pose).into_iter().map(placed).collect();
    let aside = turned([0.0, 0.0, 1.0]);
    m.tube(&line, look.radius, STICK_SIDES, aside, STICK, true);
    // The collar at its foot.
    let foot = look.foot();
    let collar = [placed(foot), placed(add(foot, [0.0, 0.07, 0.0]))];
    m.tube(&collar, look.radius * 1.9 + 0.012, STICK_SIDES, aside, SPRING, false);
    // The pickup: a ring on the stick at its height, or a stud on the plate.
    if look.on_stick {
        let at = look.pickup[0].clamp(0.05, 1.0) * (line.len() - 1) as f32;
        let i = (at as usize).min(line.len() - 2);
        let p = add(line[i], scale(sub(line[i + 1], line[i]), at - i as f32));
        let t = unit(sub(line[i + 1], line[i]));
        m.tube(&[sub(p, scale(t, 0.03)), add(p, scale(t, 0.03))], look.radius * 1.5 + 0.012, STICK_SIDES, aside, MARK, false);
    } else {
        let p = look.on_plate(look.pickup);
        m.tube(&[placed(p), placed(add(p, [0.0, 0.035, 0.0]))], 0.07, STICK_SIDES, aside, MARK, false);
    }
    m
}

impl Mesh {
    /// The vertices as the GPU reads them (little-endian floats, [`STRIDE`] bytes each).
    pub fn vertex_bytes(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(self.vertices.len() * STRIDE as usize);
        for v in &self.vertices {
            for f in v.pos.into_iter().chain(v.normal).chain(v.side) {
                out.extend_from_slice(&f.to_le_bytes());
            }
        }
        out
    }

    pub fn index_bytes(&self) -> Vec<u8> {
        self.indices.iter().flat_map(|i| i.to_le_bytes()).collect()
    }
}

// ---- the hand: what the pointer is on -------------------------------------------------------------

/// A line of sight in the contraption's own space: from `from`, along `dir` (unit).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Sight {
    pub from: V3,
    pub dir: V3,
}

/// The height on the stick (0 … 1) the sight passes within `near` of, at rest: none when it
/// passes farther off.
pub fn on_stick(sight: &Sight, look: &Look, near: f32) -> Option<f32> {
    // The nearest points of the sight and the stick's axis (a line straight up from its foot).
    let foot = look.foot();
    let axis = [0.0, 1.0, 0.0];
    let w = sub(sight.from, foot);
    let b = dot(sight.dir, axis);
    let (d, e) = (dot(sight.dir, w), dot(axis, w));
    let den = 1.0 - b * b;
    let on_sight = if den > 1e-6 { (b * e - d) / den } else { 0.0 };
    let height = (e + b * on_sight).clamp(0.0, look.length);
    // Behind the eye is not seen.
    if on_sight <= 0.0 {
        return None;
    }
    let p = add(foot, scale(axis, height));
    let q = sub(p, sight.from);
    let off = len(sub(q, scale(sight.dir, dot(q, sight.dir))));
    (off <= near.max(look.radius)).then_some((height / look.length).clamp(0.0, 1.0))
}

/// Where on the plate's top (0 … 1 each way) the sight lands, at rest: none when it misses.
pub fn on_plate(sight: &Sight, look: &Look) -> Option<[f32; 2]> {
    if sight.dir[1].abs() < 1e-4 {
        return None;
    }
    let t = -sight.from[1] / sight.dir[1];
    if t <= 0.0 {
        return None;
    }
    let p = add(sight.from, scale(sight.dir, t));
    let at = [0.5 + 0.5 * p[0] / look.half[0], 0.5 + 0.5 * p[2] / look.half[1]];
    at.iter().all(|v| (0.0..=1.0).contains(v)).then_some(at)
}

/// The pull (along and across the plate; length 1 at most) of a hand holding the stick at
/// `height` whose pointer's sight is `sight` now: the held point follows the pointer in the
/// plane facing the eye through it, and only what of that lies along the plate counts.
pub fn pull(sight: &Sight, look: &Look, height: f32) -> [f32; 2] {
    let held = add(look.foot(), [0.0, height * look.length, 0.0]);
    // The plane through the held point, facing the eye.
    let facing = unit(sub(sight.from, held));
    let den = dot(sight.dir, facing);
    if den.abs() < 1e-5 {
        return [0.0; 2];
    }
    let t = dot(sub(held, sight.from), facing) / den;
    let p = add(sight.from, scale(sight.dir, t));
    let off = sub(p, held);
    // The held point's give is a share of the tip's: the tip goes as far as it takes.
    let share = bend(height, height).0.max(0.05);
    let tip = [off[0] / share / look.reach(), off[2] / share / look.reach()];
    let l = (tip[0] * tip[0] + tip[1] * tip[1]).sqrt();
    if l > 1.0 { [tip[0] / l, tip[1] / l] } else { tip }
}
