//! The sample object's shape, built in code: a long ribbon that undulates along its length (a
//! slide's body), its cross-section a rounded slab with three shallow channels along the top.
//! The middle channel is the inlay (a second material, chosen per pixel in the shader from the
//! lateral coordinate each vertex carries). The ends close in rounded noses.
//!
//! A grid: `RINGS` cross-sections along the path, each the same closed profile of `PROFILE`
//! points, placed in a moving frame (tangent, side, up) that also banks (rolls) along the way.
//! Normals are smooth: central differences on the grid, pointing out of the body.

/// One vertex: position, unit normal, and `(u, top)`: the lateral coordinate across the
/// profile (0 on the centre line) and 1 on the top face (0 elsewhere).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Vertex {
    pub pos: [f32; 3],
    pub normal: [f32; 3],
    pub side: [f32; 2],
}

/// Bytes per vertex on the GPU (eight 32-bit floats).
pub const STRIDE: u64 = 32;

pub struct Mesh {
    pub vertices: Vec<Vertex>,
    pub indices: Vec<u32>,
}

/// Cross-sections along the path.
pub const RINGS: usize = 84;
/// The ribbon's half width and half height, and its edges' radius.
pub const HALF_W: f32 = 0.5;
pub const HALF_H: f32 = 0.085;
const RADIUS: f32 = 0.075;
/// The channels: centres, half width, depth. The middle one is the inlay.
const CHANNELS: [f32; 3] = [-0.245, 0.0, 0.245];
pub const CHANNEL_HW: f32 = 0.1;
const CHANNEL_DEPTH: f32 = 0.032;
/// Length along x, and how far the ends round off (shares of the length at each end): across,
/// a half circle in plan; up and down, a shorter roll.
pub const LENGTH: f32 = 3.2;
const NOSE_W: f32 = HALF_W / LENGTH;
const NOSE_H: f32 = 0.09;

fn sub(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}
fn add(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}
fn scale(a: [f32; 3], k: f32) -> [f32; 3] {
    [a[0] * k, a[1] * k, a[2] * k]
}
pub fn dot(a: [f32; 3], b: [f32; 3]) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}
pub fn cross(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}
pub fn len(a: [f32; 3]) -> f32 {
    dot(a, a).sqrt()
}
fn norm(a: [f32; 3]) -> [f32; 3] {
    let l = len(a);
    if l > 1e-12 { scale(a, 1.0 / l) } else { a }
}

/// How deep the top face dips at `u` (the three channels: rounded troughs).
fn dent(u: f32) -> f32 {
    CHANNELS
        .iter()
        .map(|c| {
            let d = (u - c).abs();
            if d < CHANNEL_HW { CHANNEL_DEPTH * (0.5 + 0.5 * (std::f32::consts::PI * d / CHANNEL_HW).cos()) } else { 0.0 }
        })
        .sum()
}

/// The closed profile, counter-clockwise in (u right, v up), starting at the top face's right
/// end: `(u, v, top)`.
pub fn profile() -> Vec<(f32, f32, f32)> {
    use std::f32::consts::{FRAC_PI_2, PI};
    let (w, h, r) = (HALF_W, HALF_H, RADIUS);
    let mut out = Vec::new();
    const TOP: usize = 25;
    for k in 0..TOP {
        let u = (w - r) - 2.0 * (w - r) * k as f32 / (TOP - 1) as f32;
        out.push((u, h - dent(u), 1.0));
    }
    let arc = |out: &mut Vec<(f32, f32, f32)>, cx: f32, cy: f32, a0: f32, n: usize, last: bool| {
        let upto = if last { n - 1 } else { n };
        for k in 1..=upto {
            let a = a0 + FRAC_PI_2 * k as f32 / n as f32;
            out.push((cx + r * a.cos(), cy + r * a.sin(), 0.0));
        }
    };
    let line = |out: &mut Vec<(f32, f32, f32)>, to: (f32, f32), n: usize| {
        let from = out.last().map(|p| (p.0, p.1)).unwrap_or(to);
        for k in 1..=n {
            let t = k as f32 / n as f32;
            out.push((from.0 + (to.0 - from.0) * t, from.1 + (to.1 - from.1) * t, 0.0));
        }
    };
    arc(&mut out, -(w - r), h - r, FRAC_PI_2, 4, false);
    line(&mut out, (-w, -(h - r)), 2);
    arc(&mut out, -(w - r), -(h - r), PI, 4, false);
    line(&mut out, (w - r, -h), 6);
    arc(&mut out, w - r, -(h - r), 1.5 * PI, 4, false);
    line(&mut out, (w, h - r), 2);
    arc(&mut out, w - r, h - r, 0.0, 4, true);
    out
}

/// The path at `t` (0..1): a long gentle wave in height and depth, stepping down a little.
fn path(t: f32) -> [f32; 3] {
    use std::f32::consts::TAU;
    let x = LENGTH * (t - 0.5);
    let y = 0.3 * (TAU * 1.15 * t + 0.4).sin() - 0.22 * (t - 0.5);
    let z = 0.42 * (TAU * 0.8 * t - 0.6).sin();
    [x, y, z]
}

/// The bank (roll) angle at `t`, radians.
fn roll(t: f32) -> f32 {
    0.62 * (std::f32::consts::TAU * 1.05 * t + 1.1).sin()
}

/// The cross-section's scale at `t`, across and up: 1 along the body, closing to 0 in a round
/// nose at each end.
fn taper(t: f32) -> (f32, f32) {
    let round = |nose: f32| {
        let e = (t.min(1.0 - t) / nose).min(1.0);
        (1.0 - (1.0 - e) * (1.0 - e)).max(0.0).sqrt()
    };
    (round(NOSE_W), round(NOSE_H))
}

/// Ring `i`'s place along the path: denser toward the ends, where the noses curve.
fn ring_t(i: usize) -> f32 {
    let s = i as f32 / (RINGS - 1) as f32;
    let eased = 0.5 - 0.5 * (std::f32::consts::PI * s).cos();
    s + (eased - s) * 0.5
}

/// The ring frame at `t`: tangent, side, up (banked).
fn frame(t: f32) -> ([f32; 3], [f32; 3], [f32; 3]) {
    let d = 1e-3;
    let tan = norm(sub(path((t + d).min(1.0)), path((t - d).max(0.0))));
    let side0 = norm(cross(tan, [0.0, 1.0, 0.0]));
    let up0 = cross(side0, tan);
    let (s, c) = roll(t).sin_cos();
    let side = add(scale(side0, c), scale(up0, s));
    let up = add(scale(up0, c), scale(side0, -s));
    (tan, side, up)
}

/// Builds the object.
pub fn ribbon() -> Mesh {
    let prof = profile();
    let m = prof.len();
    let mut grid: Vec<[f32; 3]> = Vec::with_capacity(RINGS * m);
    let mut centres = Vec::with_capacity(RINGS);
    let mut tangents = Vec::with_capacity(RINGS);
    for i in 0..RINGS {
        let t = ring_t(i);
        let (tan, side, up) = frame(t);
        let (kw, kh) = taper(t);
        let c = path(t);
        centres.push(c);
        tangents.push(tan);
        for &(u, v, _) in &prof {
            grid.push(add(c, add(scale(side, u * kw), scale(up, v * kh))));
        }
    }
    let at = |i: usize, j: usize| grid[i * m + (j % m)];
    // The grid is regular, so one orientation holds everywhere: taken where the body is plain
    // (the middle ring's first top point, whose outside is away from the ring's centre).
    let outward = {
        let (i, j) = (RINGS / 2, 0);
        let n = cross(sub(at(i, j + 1), at(i, j + m - 1)), sub(at(i + 1, j), at(i - 1, j)));
        if dot(n, sub(at(i, j), centres[i])) < 0.0 { -1.0 } else { 1.0 }
    };
    let mut vertices = Vec::with_capacity(RINGS * m);
    for (i, &tan) in tangents.iter().enumerate() {
        for (j, &(u, _, top)) in prof.iter().enumerate() {
            let p = at(i, j);
            let dt = sub(at((i + 1).min(RINGS - 1), j), at(i.saturating_sub(1), j));
            let ds = sub(at(i, j + 1), at(i, j + m - 1));
            let mut n = scale(cross(ds, dt), outward);
            if len(n) < 1e-9 || i == 0 || i == RINGS - 1 {
                // A nose's tip: the ring is a point; its normal is along the path.
                n = if i < RINGS / 2 { scale(tan, -1.0) } else { tan };
            }
            vertices.push(Vertex { pos: p, normal: norm(n), side: [u, top] });
        }
    }
    let mut indices = Vec::with_capacity((RINGS - 1) * m * 6);
    for i in 0..RINGS - 1 {
        for j in 0..m {
            let a = (i * m + j) as u32;
            let b = ((i + 1) * m + j) as u32;
            let c = (i * m + (j + 1) % m) as u32;
            let d = ((i + 1) * m + (j + 1) % m) as u32;
            // The first and last bands meet a point: one triangle per quad there.
            if i != 0 {
                indices.extend([a, c, b]);
            }
            if i != RINGS - 2 {
                indices.extend([c, d, b]);
            }
        }
    }
    // Wound so each triangle faces out (counter-clockwise seen from outside).
    let flip = {
        // Band `i`'s first triangle (band 0 has one triangle a quad, the others two).
        let start = 3 * m + (RINGS / 2 - 1) * 6 * m;
        let tri = &indices[start..start + 3];
        let [a, b, c] = [tri[0], tri[1], tri[2]].map(|k| vertices[k as usize]);
        dot(cross(sub(b.pos, a.pos), sub(c.pos, a.pos)), a.normal) < 0.0
    };
    if flip {
        for t in indices.chunks_mut(3) {
            t.swap(1, 2);
        }
    }
    // Centred on the origin.
    let (lo, hi) = bounds(&vertices);
    let mid = scale(add(lo, hi), 0.5);
    for v in &mut vertices {
        v.pos = sub(v.pos, mid);
    }
    Mesh { vertices, indices }
}

/// The smallest box around `vertices`: (min, max).
pub fn bounds(vertices: &[Vertex]) -> ([f32; 3], [f32; 3]) {
    let mut lo = [f32::MAX; 3];
    let mut hi = [f32::MIN; 3];
    for v in vertices {
        for k in 0..3 {
            lo[k] = lo[k].min(v.pos[k]);
            hi[k] = hi[k].max(v.pos[k]);
        }
    }
    (lo, hi)
}

impl Mesh {
    #[cfg(test)]
    pub fn triangles(&self) -> usize {
        self.indices.len() / 3
    }

    /// The vertices as the GPU reads them (little-endian floats, [`STRIDE`] bytes each).
    pub fn vertex_bytes(&self) -> Vec<u8> {
        self.vertices.iter().flat_map(|v| v.pos.into_iter().chain(v.normal).chain(v.side)).flat_map(f32::to_le_bytes).collect()
    }

    pub fn index_bytes(&self) -> Vec<u8> {
        self.indices.iter().flat_map(|i| i.to_le_bytes()).collect()
    }
}
