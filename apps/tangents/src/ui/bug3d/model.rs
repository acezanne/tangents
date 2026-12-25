//! The bug's shape and how it stands: a port of the owner's own bug (built in code there too):
//! a domed shell and a smaller domed head, a flat belly, two antennae of stepped cubes, six thin legs of two segments, the
//! knee found from the hip and the foot.
//!
//! The mesh is made once; each vertex belongs to one of [`BONES`] parts, and a pose is a matrix
//! per part. [`pose`] is the dance: a function of the beat alone, so it is in time at any tempo.
//! Model space: +z the head, +y up, the ground at y 0.

use crate::ui::object3d::camera::{apply, identity, mul, rot_x, rot_y, translate};
use std::f32::consts::{PI, TAU};
use std::sync::OnceLock;

type V3 = [f32; 3];
type Mat = [f32; 16];

/// The parts: the body, the head, two antennae, six legs' thighs and shins.
pub const BONES: usize = 16;
pub const HEAD: usize = 1;
const ANTENNAE: usize = 2;
const LEGS: usize = 4;

/// The shell's half axes, its rim's height over the ground, and how far back it sits.
pub const SHELL: V3 = [0.75, 0.589, 0.792];
const SHELL_Y: f32 = 0.42;
const SHELL_Z: f32 = -0.12;
pub const SHELL_AT: V3 = [0.0, SHELL_Y, SHELL_Z];
/// The neck (the head turns about it), the head's half axes, its middle from the neck.
const NECK_Z: f32 = 0.592;
pub const SKULL: V3 = [0.405, 0.342, 0.374];
const SKULL_Z: f32 = 0.18;
pub const SKULL_AT: V3 = [0.0, 0.0, SKULL_Z];
/// The antennae: their roots from the neck, their splay, their cubes' size and places (along, up).
const ANT_ROOT: V3 = [0.12, 0.22, 0.48];
const SPLAY: f32 = 0.5;
const VOXEL: f32 = 0.06;
const STAIRS: [(f32, f32); 14] = [
    (0.0, 0.0),
    (1.0, 0.0),
    (1.0, 1.0),
    (2.0, 1.0),
    (2.0, 2.0),
    (3.0, 2.0),
    (3.0, 3.0),
    (4.0, 3.0),
    (4.0, 4.0),
    (5.0, 4.0),
    (5.0, 5.0),
    (6.0, 5.0),
    (5.0, 6.0),
    (6.0, 6.0),
];
/// The hips (x, z) and their height; which three legs step together; a leg's half width.
const HIPS: [(f32, f32); 6] = [(-0.5, 0.42), (0.5, 0.42), (-0.56, 0.0), (0.56, 0.0), (-0.5, -0.42), (0.5, -0.42)];
const HIP_Y: f32 = 0.36;
const TRIPOD: [i64; 6] = [0, 1, 1, 0, 0, 1];
const LEG_R: f32 = 0.017;

/// What the bug turns about, over the ground; how far any part of it gets from there.
pub const PIVOT_Y: f32 = 0.45;
pub const RADIUS: f32 = 2.05;
/// How wide it stands (foot to foot).
pub const SPAN: f32 = 2.82;

/// One vertex: position, normal, its part.
#[derive(Clone, Copy, Debug)]
pub struct Vertex {
    pub pos: V3,
    pub normal: V3,
    pub bone: usize,
}

/// Bytes per vertex on the GPU (seven 32-bit floats).
pub const STRIDE: u64 = 28;

#[derive(Default)]
pub struct Mesh {
    pub vertices: Vec<Vertex>,
    pub indices: Vec<u32>,
}

impl Mesh {
    pub fn vertex_bytes(&self) -> Vec<u8> {
        self.vertices
            .iter()
            .flat_map(|v| v.pos.into_iter().chain(v.normal).chain([v.bone as f32]))
            .flat_map(f32::to_le_bytes)
            .collect()
    }

    pub fn index_bytes(&self) -> Vec<u8> {
        self.indices.iter().flat_map(|i| i.to_le_bytes()).collect()
    }

    /// The upper half of an ellipsoid about `at`, closed by a flat belly.
    fn dome(&mut self, bone: usize, half: V3, at: V3) {
        const AROUND: u32 = 48;
        const UP: u32 = 16;
        let base = self.vertices.len() as u32;
        for i in 0..=UP {
            let (sy, r) = (0.5 * PI * i as f32 / UP as f32).sin_cos();
            for j in 0..=AROUND {
                let (s, c) = (TAU * j as f32 / AROUND as f32).sin_cos();
                let q = [c * r, sy, s * r];
                self.vertices.push(Vertex {
                    pos: [at[0] + q[0] * half[0], at[1] + q[1] * half[1], at[2] + q[2] * half[2]],
                    normal: norm([q[0] / half[0], q[1] / half[1], q[2] / half[2]]),
                    bone,
                });
            }
        }
        let row = AROUND + 1;
        for (i, j) in (0..UP).flat_map(|i| (0..AROUND).map(move |j| (i, j))) {
            let a = base + i * row + j;
            self.indices.extend([a, a + row, a + 1, a + 1, a + row, a + row + 1]);
        }
        let ring: Vec<V3> = (0..AROUND)
            .map(|j| {
                let (s, c) = (TAU * j as f32 / AROUND as f32).sin_cos();
                [at[0] + c * half[0], at[1], at[2] + s * half[2]]
            })
            .collect();
        self.fan(bone, &ring, [0.0, -1.0, 0.0]);
    }

    /// A flat polygon, counter-clockwise seen from where `normal` points.
    fn fan(&mut self, bone: usize, ring: &[V3], normal: V3) {
        let base = self.vertices.len() as u32;
        self.vertices.extend(ring.iter().map(|&pos| Vertex { pos, normal, bone }));
        for k in 1..ring.len() as u32 - 1 {
            self.indices.extend([base, base + k, base + k + 1]);
        }
    }

    fn cube(&mut self, bone: usize, at: V3) {
        let h = 0.5 * VOXEL;
        for axis in 0..3 {
            for side in [-1.0, 1.0] {
                let (u, v) = ((axis + 1) % 3, (axis + 2) % 3);
                let mut normal = [0.0; 3];
                normal[axis] = side;
                let ring = [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)].map(|(a, b): (f32, f32)| {
                    let mut p = at;
                    p[axis] += side * h;
                    p[u] += a * side * h;
                    p[v] += b * h;
                    p
                });
                let base = self.vertices.len();
                self.fan(bone, &ring, normal);
                // Its faces bulge a little, or each would mirror one flat grey.
                for v in &mut self.vertices[base..] {
                    v.normal = norm(along(normal, sub(v.pos, at), 0.35 / h));
                }
            }
        }
    }

    /// A rod of radius 1 from z 0 to 1 (its part's matrix gives it its place and size).
    fn rod(&mut self, bone: usize) {
        const SIDES: usize = 8;
        let at = |k: usize, z: f32| {
            let (s, c) = (TAU * k as f32 / SIDES as f32).sin_cos();
            [c, s, z]
        };
        for k in 0..SIDES {
            let base = self.vertices.len() as u32;
            for (j, z) in [(k, 0.0), (k + 1, 0.0), (k + 1, 1.0), (k, 1.0)] {
                let n = at(j, 0.0);
                self.vertices.push(Vertex { pos: at(j, z), normal: n, bone });
            }
            self.indices.extend([base, base + 1, base + 2, base, base + 2, base + 3]);
        }
        let near: Vec<V3> = (0..SIDES).rev().map(|k| at(k, 0.0)).collect();
        let far: Vec<V3> = (0..SIDES).map(|k| at(k, 1.0)).collect();
        self.fan(bone, &near, [0.0, 0.0, -1.0]);
        self.fan(bone, &far, [0.0, 0.0, 1.0]);
    }
}

/// The bug's mesh (made once).
pub fn mesh() -> &'static Mesh {
    static M: OnceLock<Mesh> = OnceLock::new();
    M.get_or_init(|| {
        let mut m = Mesh::default();
        m.dome(0, SHELL, SHELL_AT);
        m.dome(HEAD, SKULL, SKULL_AT);
        for side in 0..2 {
            for (along, up) in STAIRS {
                m.cube(ANTENNAE + side, [0.0, up * VOXEL, along * VOXEL]);
            }
        }
        for bone in LEGS..BONES {
            m.rod(bone);
        }
        m
    })
}

/// How it stands: each part's matrix, and its thin parts as lines (legs, antennae: what the
/// pointer may miss by a little).
#[derive(Clone, Debug, PartialEq)]
pub struct Pose {
    pub bones: [Mat; BONES],
    pub lines: Vec<(V3, V3)>,
}

/// What the dance does to the body at a moment (all 0 at rest).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Moves {
    /// Up (down on each beat), to the side, over the side, nose down.
    pub bob: f32,
    pub sway: f32,
    pub roll: f32,
    pub pitch: f32,
    /// The body turned over its feet; the whole bug spun, off the ground.
    pub twist: f32,
    pub spin: f32,
    pub hop: f32,
    /// The head's nod and turn; each antenna's swing and splay; each foot off the ground.
    pub nod: f32,
    pub look: f32,
    pub antennae: [(f32, f32); 2],
    pub feet: [f32; 6],
}

/// How high the spin leaves the ground; how far a weak dance's swing goes instead, radians.
const HOP: f32 = 0.22;
const SWING: f32 = 1.6;

fn smooth(u: f32) -> f32 {
    let u = u.clamp(0.0, 1.0);
    u * u * (3.0 - 2.0 * u)
}

/// The dance at `beat` (beats from the arrangement's start), `bar` beats to a bar, `amount` of it
/// (0: at rest). It dips and nods on each beat, leaning to one side, then the other; three feet
/// step between one beat and the next, the other three between the next two; the body twists left
/// through one bar and right through the next; and every fourth bar ends in a spin.
pub fn moves(beat: f64, bar: f32, amount: f32) -> Moves {
    if amount <= 0.0 {
        return Moves::default();
    }
    let f = beat.rem_euclid(1.0) as f32;
    let n = beat.floor() as i64;
    // 1 on the beat, 0 between two.
    let on = 0.5 + 0.5 * (TAU * f).cos();
    let hit = on * on;
    // 1 on the even beats, -1 on the odd ones.
    let side = (PI * beat.rem_euclid(2.0) as f32).cos();
    // Bars into the round of four.
    let bars = (beat / f64::from(bar.max(1.0))).rem_euclid(4.0) as f32;
    let turn = smooth((bars - 3.5) * 2.0);
    let step = (PI * f).sin();
    let k = amount;
    let antenna = |s: f32| (k * 0.38 * (TAU * (f - 0.15)).sin(), k * 0.2 * s * (2.0 * TAU * f).sin());
    Moves {
        bob: k * (0.05 - 0.17 * hit),
        sway: k * 0.09 * side,
        roll: -k * 0.11 * side,
        pitch: k * 0.07 * (TAU * f).sin(),
        twist: k * 0.3 * (PI * bars).sin(),
        spin: k * TAU * turn,
        hop: k * HOP * (PI * turn).sin(),
        nod: k * 0.3 * hit,
        look: k * 0.25 * side,
        antennae: [antenna(-1.0), antenna(1.0)],
        feet: std::array::from_fn(|i| if n.rem_euclid(2) == TRIPOD[i] { k * step * if i < 2 { 0.34 } else { 0.2 } } else { 0.0 }),
    }
}

/// Alive but calm, `t` seconds in: it breathes, its weight shifting a little, its antennae and
/// head wandering; its feet stay where they are.
pub fn idle(t: f32) -> Moves {
    // Each on its own slow round (seconds), so the whole does not repeat at a glance.
    let at = |every: f32, from: f32| (TAU * (t / every + from)).sin();
    Moves {
        bob: 0.022 * at(4.2, 0.0),
        sway: 0.02 * at(9.1, 0.1),
        roll: -0.022 * at(9.1, 0.1),
        pitch: 0.018 * at(6.3, 0.4),
        twist: 0.05 * at(13.0, 0.0),
        nod: 0.05 * at(5.3, 0.2),
        look: 0.09 * at(11.0, 0.6),
        antennae: [(0.1 * at(3.7, 0.0), 0.05 * at(5.9, 0.3)), (0.1 * at(4.3, 0.5), 0.05 * at(5.1, 0.8))],
        ..Moves::default()
    }
}

/// The dance at `strength` (1: [`moves`] itself, 0: [`idle`] alone, `t` seconds in; between, some
/// of each). The spin has to end where it began, so it cannot be a part of a turn: from half
/// strength up it is the whole turn, below that a swing round and back.
pub fn moves_at(strength: f32, beat: f64, bar: f32, amount: f32, t: f32) -> Moves {
    if strength >= 1.0 {
        return moves(beat, bar, amount);
    }
    let k = strength.max(0.0);
    let (d, i, w) = (moves(beat, bar, amount * k), idle(t), 1.0 - k);
    let spin = if k >= 0.5 { moves(beat, bar, amount).spin } else { amount * 2.0 * k * SWING * moves(beat, bar, 1.0).hop / HOP };
    let part = |a: (f32, f32), b: (f32, f32)| (a.0 + w * b.0, a.1 + w * b.1);
    Moves {
        bob: d.bob + w * i.bob,
        sway: d.sway + w * i.sway,
        roll: d.roll + w * i.roll,
        pitch: d.pitch + w * i.pitch,
        twist: d.twist + w * i.twist,
        spin,
        hop: d.hop,
        nod: d.nod + w * i.nod,
        look: d.look + w * i.look,
        antennae: [part(d.antennae[0], i.antennae[0]), part(d.antennae[1], i.antennae[1])],
        feet: d.feet,
    }
}

fn norm(a: V3) -> V3 {
    let l = dot(a, a).sqrt().max(1e-9);
    a.map(|x| x / l)
}
fn dot(a: V3, b: V3) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}
fn sub(a: V3, b: V3) -> V3 {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}
/// `a` + `b` × `k`.
fn along(a: V3, b: V3, k: f32) -> V3 {
    [a[0] + b[0] * k, a[1] + b[1] * k, a[2] + b[2] * k]
}
fn cross(a: V3, b: V3) -> V3 {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}

fn rot_z(a: f32) -> Mat {
    let (s, c) = a.sin_cos();
    let mut m = identity();
    m[0] = c;
    m[1] = s;
    m[4] = -s;
    m[5] = c;
    m
}

/// A leg at rest: hip, knee, foot (the knee up and out, the foot on the ground).
fn rest_leg(i: usize) -> [V3; 3] {
    let (x, z) = HIPS[i];
    let s = x.signum();
    let spread = [0.25, 0.25, 0.0, 0.0, -0.25, -0.25][i];
    [[x, HIP_Y, z], [x + s * 0.55, HIP_Y + 0.42, z + spread], [x + s * 0.85, 0.0, z + spread * 1.6]]
}

/// The knee between `hip` and `foot` for a thigh and a shin so long, bent upward; the foot, pulled
/// in to where the leg reaches.
fn bend(hip: V3, foot: V3, thigh: f32, shin: f32) -> (V3, V3) {
    let d = sub(foot, hip);
    let len = dot(d, d).sqrt().max(1e-6);
    let dir = norm(d);
    let reach = len.min((thigh + shin) * 0.98);
    let a = (thigh * thigh - shin * shin + reach * reach) / (2.0 * reach);
    let h = (thigh * thigh - a * a).max(0.0).sqrt();
    let up = norm([-dir[0] * dir[1], 1.0 - dir[1] * dir[1], -dir[2] * dir[1]]);
    (along(along(hip, dir, a), up, h), along(hip, dir, reach))
}

/// The matrix that lays a unit rod from `a` to `b`.
fn rod(a: V3, b: V3) -> Mat {
    let d = sub(b, a);
    let z = norm(d);
    let x = norm(cross(if z[1].abs() < 0.9 { [0.0, 1.0, 0.0] } else { [1.0, 0.0, 0.0] }, z));
    let y = cross(z, x);
    let r = LEG_R;
    [x[0] * r, x[1] * r, x[2] * r, 0.0, y[0] * r, y[1] * r, y[2] * r, 0.0, d[0], d[1], d[2], 0.0, a[0], a[1], a[2], 1.0]
}

/// The bug standing as `m` says, its pivot at the origin.
pub fn pose(m: &Moves) -> Pose {
    let whole = mul(&translate(0.0, m.hop, 0.0), &mul(&rot_y(m.spin), &translate(0.0, -PIVOT_Y, 0.0)));
    let turned = mul(&rot_y(m.twist), &mul(&rot_x(m.pitch), &rot_z(m.roll)));
    let body = mul(&whole, &mul(&translate(m.sway, SHELL_Y + m.bob, 0.0), &mul(&turned, &translate(0.0, -SHELL_Y, 0.0))));
    let head = mul(&body, &mul(&translate(0.0, SHELL_Y, NECK_Z), &mul(&rot_y(m.look), &rot_x(m.nod))));
    let mut bones = [body; BONES];
    bones[HEAD] = head;
    let mut lines = Vec::with_capacity(BONES - ANTENNAE);
    for (k, side) in [(0, -1.0), (1, 1.0)] {
        let (swing, splay) = m.antennae[k];
        let turn = mul(&rot_y(side * SPLAY + splay), &rot_x(swing));
        let bone = mul(&head, &mul(&translate(side * ANT_ROOT[0], ANT_ROOT[1], ANT_ROOT[2]), &turn));
        bones[ANTENNAE + k] = bone;
        lines.push((apply(&bone, [0.0; 3]), apply(&bone, [0.0, 6.0 * VOXEL, 6.0 * VOXEL])));
    }
    for i in 0..6 {
        let [hip, knee, foot] = rest_leg(i);
        let long = |a: V3, b: V3| dot(sub(b, a), sub(b, a)).sqrt();
        let (thigh, shin) = (long(hip, knee), long(knee, foot));
        let hip = apply(&body, hip);
        let foot = apply(&whole, [foot[0], foot[1] + m.feet[i], foot[2]]);
        let (knee, foot) = bend(hip, foot, thigh, shin);
        bones[LEGS + 2 * i] = rod(hip, knee);
        bones[LEGS + 2 * i + 1] = rod(knee, foot);
        lines.extend([(hip, knee), (knee, foot)]);
    }
    Pose { bones, lines }
}
