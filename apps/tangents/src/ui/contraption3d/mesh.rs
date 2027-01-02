//! The parts a contraption is drawn from: sheets, tubes, turned pieces and balls, each vertex with
//! what `contraption.wgsl` needs to make a surface of it: which way the surface is brushed (or its
//! grain runs), where on it it is (along that way, and across it), and what it is made of.

use crate::ui::object3d::mesh::cross;
use crate::ui::pop3d::scene::{V3, add, scale, sub, unit};
use std::f32::consts::TAU;

/// The surfaces (a vertex's `part`): `MATERIALS`' by their numbers, then these.
pub const FELT: f32 = 13.0;
/// Brushed steel, polished steel, a matt dark case, the channel's colour under a clear coat, and
/// the dark of a cone.
pub const BRUSHED: f32 = 14.0;
pub const POLISHED: f32 = 15.0;
pub const CASE: f32 = 16.0;
pub const TINTED: f32 = 17.0;
pub const CONE: f32 = 18.0;
/// A sensor's chip, the first's and the second's: clear glass, its circuit inside.
pub const CHIP: f32 = 19.0;
pub const CHIP_2: f32 = 20.0;
/// What the second of a chip's side's `uv` is: an edge of the glass (its top's run −1 … 1).
pub const CHIP_EDGE: f32 = 3.0;
/// Added to the surface of a sheet or a bar: what is placed on it throws its shadow there and is
/// mirrored in it.
pub const SHEET: f32 = 32.0;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Vertex {
    pub pos: V3,
    pub normal: V3,
    /// The way it is brushed.
    pub along: V3,
    /// Along that way and across it.
    pub uv: [f32; 2],
    pub part: f32,
}

/// Bytes per vertex on the GPU (twelve 32-bit floats).
pub const STRIDE: u64 = 48;

#[derive(Default)]
pub struct Mesh {
    pub vertices: Vec<Vertex>,
    pub indices: Vec<u32>,
}

fn bytes(floats: impl Iterator<Item = f32>) -> Vec<u8> {
    floats.flat_map(f32::to_le_bytes).collect()
}

impl Mesh {
    pub fn vertex_bytes(&self) -> Vec<u8> {
        bytes(self.vertices.iter().flat_map(|v| {
            let [p, n, a] = [v.pos, v.normal, v.along];
            [p[0], p[1], p[2], n[0], n[1], n[2], a[0], a[1], a[2], v.uv[0], v.uv[1], v.part]
        }))
    }

    pub fn index_bytes(&self) -> Vec<u8> {
        self.indices.iter().flat_map(|i| i.to_le_bytes()).collect()
    }

    /// The faces between two rows of `n` vertices each, the first at `a` and `b`.
    pub fn strip(&mut self, a: u32, b: u32, n: u32) {
        for k in 0..n.saturating_sub(1) {
            self.indices.extend([a + k, a + k + 1, b + k, a + k + 1, b + k + 1, b + k]);
        }
    }

    /// A tube along `line`, `radius` thick with `sides` sides; `aside` is a direction the line
    /// never runs along (the frame is set against it); its ends are rounded when `round`.
    pub fn tube(&mut self, line: &[V3], radius: f32, sides: usize, aside: V3, part: f32, round: bool) {
        let Some(last) = line.len().checked_sub(1).filter(|l| *l > 0) else { return };
        let (n, first) = (sides as u32 + 1, self.vertices.len() as u32);
        let mut far = 0.0;
        for (i, p) in line.iter().enumerate() {
            let t = unit(sub(line[(i + 1).min(last)], line[i.saturating_sub(1)]));
            let u = unit(cross(aside, t));
            let w = cross(t, u);
            if i > 0 {
                far += crate::ui::object3d::mesh::len(sub(*p, line[i - 1]));
            }
            for k in 0..=sides {
                let a = TAU * k as f32 / sides as f32;
                let normal = add(scale(u, a.cos()), scale(w, a.sin()));
                self.vertices.push(Vertex { pos: add(*p, scale(normal, radius)), normal, along: t, uv: [far, a * radius], part });
            }
        }
        for i in 0..last as u32 {
            self.strip(first + i * n, first + (i + 1) * n, n);
        }
        for (end, next) in [(0, 1), (last, last - 1)] {
            let out = unit(sub(line[end], line[next]));
            let profile: &[[f32; 2]] =
                if round { &[[1.0, 0.0], [0.924, 0.383], [0.707, 0.707], [0.383, 0.924], [0.0, 1.0]] } else { &[[1.0, 0.0], [0.0, 0.0]] };
            self.turned(line[end], out, &profile.iter().map(|p| p.map(|v| v * radius)).collect::<Vec<_>>(), sides, part, round);
        }
    }

    /// A turned piece: `profile` (how far out, how far up) carried round `axis` (unit) from
    /// `foot`, brushed round it. Its corners are edges, or, when `smooth`, none are.
    pub fn turned(&mut self, foot: V3, axis: V3, profile: &[[f32; 2]], sides: usize, part: f32, smooth: bool) {
        let aside = if axis[2].abs() < 0.9 { [0.0, 0.0, 1.0] } else { [1.0, 0.0, 0.0] };
        let u = unit(cross(aside, axis));
        let w = cross(axis, u);
        let n = sides as u32 + 1;
        // A segment's own way out: a quarter turn from the way it runs.
        let out = |i: usize| {
            let (a, b) = (profile[i], profile[i + 1]);
            let (dr, dh) = (b[0] - a[0], b[1] - a[1]);
            let l = dr.hypot(dh).max(1e-9);
            [dh / l, -dr / l]
        };
        let mut far = 0.0;
        for i in 0..profile.len().saturating_sub(1) {
            let first = self.vertices.len() as u32;
            let long = (profile[i + 1][0] - profile[i][0]).hypot(profile[i + 1][1] - profile[i][1]);
            for (j, [r, h]) in [profile[i], profile[i + 1]].into_iter().enumerate() {
                let next = if j == 0 { i.saturating_sub(1) } else { (i + 1).min(profile.len() - 2) };
                let (a, b) = (out(i), out(if smooth { next } else { i }));
                let [nr, nh] = [a[0] + b[0], a[1] + b[1]];
                for k in 0..=sides {
                    let a = TAU * k as f32 / sides as f32;
                    let ray = add(scale(u, a.cos()), scale(w, a.sin()));
                    self.vertices.push(Vertex {
                        pos: add(foot, add(scale(ray, r), scale(axis, h))),
                        normal: unit(add(scale(ray, nr), scale(axis, nh))),
                        along: add(scale(u, -a.sin()), scale(w, a.cos())),
                        uv: [a, far + long * j as f32],
                        part,
                    });
                }
            }
            far += long;
            self.strip(first, first + n, n);
        }
    }

    /// A flat block standing on `foot`: `axis` (unit) up from it, `along` (unit, square to the
    /// axis) the way of its length, `half` how far out along and across, `high` how far up. Its
    /// top's `uv` runs −1 … 1 along and across; its sides' second is [`CHIP_EDGE`].
    pub fn slab(&mut self, foot: V3, axis: V3, along: V3, half: [f32; 2], high: f32, part: f32) {
        let across = cross(axis, along);
        let corner = |[x, z]: [f32; 2], up: f32| add(foot, add(add(scale(along, x * half[0]), scale(across, z * half[1])), scale(axis, up)));
        let ring = [[-1.0, -1.0], [1.0, -1.0], [1.0, 1.0], [-1.0, 1.0]];
        let face = |m: &mut Mesh, four: [Vertex; 4]| {
            let first = m.vertices.len() as u32;
            m.vertices.extend(four);
            m.indices.extend([first, first + 1, first + 2, first, first + 2, first + 3]);
        };
        face(self, ring.map(|c| Vertex { pos: corner(c, high), normal: axis, along, uv: c, part }));
        for k in 0..4 {
            let (a, b) = (ring[k], ring[(k + 1) % 4]);
            let out = unit(add(scale(along, a[0] + b[0]), scale(across, a[1] + b[1])));
            let side = [(a, 0.0), (b, 0.0), (b, high), (a, high)];
            face(self, side.map(|(c, up)| Vertex { pos: corner(c, up), normal: out, along: axis, uv: [c[0] + c[1], CHIP_EDGE], part }));
        }
    }

    /// A ball about `centre`.
    pub fn ball(&mut self, centre: V3, axis: V3, r: f32, part: f32) {
        const RINGS: usize = 14;
        let profile: Vec<[f32; 2]> = (0..=RINGS)
            .map(|k| {
                let (s, c) = (std::f32::consts::PI * k as f32 / RINGS as f32).sin_cos();
                [r * s, -r * c]
            })
            .collect();
        self.turned(centre, axis, &profile, 24, part, true);
    }
}
