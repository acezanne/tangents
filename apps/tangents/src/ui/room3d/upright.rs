//! The mahogany upright: a 1981 Japanese upright with cabriole ("cat") legs, built in code from
//! its measures (metres, y up, the floor at 0, the keys facing +z; the same keys, pedal places
//! and floor anchor as `scene` has). Its feature edges are drawn as glowing lines, its surfaces
//! between the room's own colour and lit wood and brass, each as far as the piano's two sliders
//! say (the shader tells the parts apart by their materials, see `room.wgsl`).
//!
//! - **Case**: 151 cm wide, 125 cm tall, 61 cm deep from the key slip to the back. A tall plain
//!   upper panel, leaning back a little, between the two side panels; a flat lid with a small
//!   overhang and a rounded front edge; a narrow music ledge under the panel; the fallboard,
//!   open, sloping down to the keys in two leaves with a brass hinge strip at its foot and a slim
//!   brass strip at its fold; the key bed (its underside 62 cm up), the key slip, and the cheek
//!   blocks either end, their front corners rounded; the plain lower panel set back under the
//!   key bed, on a plinth; the side panels full depth at the bottom, following the case above.
//! - **Legs**: one under each cheek block, a lofted, swept profile (a rounded square section,
//!   broad at the knee, which bulges forward and out under the key bed, tapering through an S to
//!   a slim ankle on its toe block); the toe blocks run forward along the floor from the side
//!   panels' feet.
//! - **Pedals**: three brass levers close together, each widening to a rounded spoon and curving
//!   down to the floor, through a wide brass plate (tilted a little) with cut-out scrollwork of
//!   our own simple design (a few mirrored curls).
//!
//! Lines are authored with the parts (board edges, the legs' corner curves, the strips, the
//! plate and its curls), never from the triangles.

use super::scene::{BOARD_W, KEY_BACK, KEY_TOP, KEYS, Kind, Mat, PEDAL_X, Seg, Solids, Vertex};
use std::f32::consts::{FRAC_PI_2, PI, TAU};

type V = [f32; 3];

/// The case's measures: half width, height (the lid's top), the back, the key slip's front.
pub const HALF_W: f32 = 0.755;
pub const HEIGHT: f32 = 1.25;
pub const BACK: f32 = -0.345;
pub const SLIP_FRONT: f32 = 0.264;
/// The key bed's underside.
pub const KEY_BED: f32 = 0.62;
/// The toe blocks' front, top and inner edge.
pub const TOE_FRONT: f32 = 0.32;
pub const TOE_TOP: f32 = 0.08;
const TOE_IN: f32 = 0.635;
/// The footprint on the floor (x half width, z back, z front), toe blocks included.
pub const FOOTPRINT: (f32, f32, f32) = (HALF_W, BACK, TOE_FRONT);
/// The cheek blocks' inner edge and front.
const CHEEK_IN: f32 = BOARD_W / 2.0 + 0.002;
const CHEEK_FRONT: f32 = 0.268;
const CHEEK_TOP: f32 = 0.80;
/// The side panels' inner face.
const SIDE_IN: f32 = 0.730;
/// The lower panel's front, the plinth's top.
const LOWER_FRONT: f32 = 0.02;
const PLINTH: f32 = 0.10;
/// The music ledge's underside and top; the upper panel's front at its foot and under the lid.
const LEDGE: (f32, f32) = (0.862, 0.882);
const PANEL_FRONT: (f32, f32) = (0.014, -0.012);
const LID: f32 = 1.225;
/// The upper panel's front at its foot and at its top, each (y, z) (it leans back a little).
pub const PANEL_FOOT: [f32; 2] = [LEDGE.1, PANEL_FRONT.0];
pub const PANEL_TOP: [f32; 2] = [LID, PANEL_FRONT.1];
const PANEL_T: f32 = 0.02;
/// The fallboard: its foot (just over the keys' backs), its fold, its top (under the ledge),
/// each (y, z) of its front.
const FALL: [[f32; 2]; 3] = [[KEY_TOP + 0.016, KEY_BACK - 0.002], [0.805, 0.074], [LEDGE.0, 0.044]];

// ---- vectors ------------------------------------------------------------------------------

fn sub(a: V, b: V) -> V {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

fn add(a: V, b: V) -> V {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}

fn mul(a: V, k: f32) -> V {
    [a[0] * k, a[1] * k, a[2] * k]
}

fn dot(a: V, b: V) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn cross(a: V, b: V) -> V {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}

fn unit(a: V) -> V {
    let n = dot(a, a).sqrt().max(1e-9);
    mul(a, 1.0 / n)
}

fn centroid(p: &[V]) -> V {
    let s = p.iter().fold([0.0; 3], |a, b| add(a, *b));
    mul(s, 1.0 / p.len().max(1) as f32)
}

fn smooth(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// A hump over `a … b`: 0 at both ends, 1 in the middle.
fn bump(t: f32, a: f32, b: f32) -> f32 {
    (PI * ((t - a) / (b - a)).clamp(0.0, 1.0)).sin()
}

// ---- solids -------------------------------------------------------------------------------

fn push(s: &mut Solids, p: V, n: V, mat: Mat, key: f32) -> u32 {
    s.vertices.push(Vertex { pos: p, normal: n, mat: f32::from(mat as u8), key });
    (s.vertices.len() - 1) as u32
}

/// A flat convex polygon (its corners in order), its normal turned away from `inside`.
fn face(s: &mut Solids, pts: &[V], inside: V, mat: Mat, key: f32) {
    // Newell's normal (robust for any convex polygon).
    let mut n = [0.0; 3];
    for i in 0..pts.len() {
        let (a, b) = (pts[i], pts[(i + 1) % pts.len()]);
        n[0] += (a[1] - b[1]) * (a[2] + b[2]);
        n[1] += (a[2] - b[2]) * (a[0] + b[0]);
        n[2] += (a[0] - b[0]) * (a[1] + b[1]);
    }
    let mut n = unit(n);
    if dot(n, sub(centroid(pts), inside)) < 0.0 {
        n = mul(n, -1.0);
    }
    let base = s.vertices.len() as u32;
    for p in pts {
        push(s, *p, n, mat, key);
    }
    for i in 1..pts.len() as u32 - 1 {
        s.indices.extend([base, base + i, base + i + 1]);
    }
}

/// The hexahedron's faces (corners as a box's: bit 0 x, bit 1 y, bit 2 z).
const HEXA_FACES: [[usize; 4]; 6] = [[0, 2, 6, 4], [1, 3, 7, 5], [0, 1, 5, 4], [2, 3, 7, 6], [0, 1, 3, 2], [4, 5, 7, 6]];
pub const HEXA_EDGES: [(usize, usize); 12] = [(0, 1), (2, 3), (4, 5), (6, 7), (0, 2), (1, 3), (4, 6), (5, 7), (0, 4), (1, 5), (2, 6), (3, 7)];

/// A six-sided solid from its eight corners (as a box's), flat faces.
pub fn hexa_solid(s: &mut Solids, c: [V; 8], mat: Mat, key: f32) {
    let inside = centroid(&c);
    for f in HEXA_FACES {
        face(s, &f.map(|i| c[i]), inside, mat, key);
    }
}

/// The builder: the solids and the lines together.
struct B<'a> {
    s: &'a mut Solids,
    l: &'a mut Vec<Seg>,
}

impl B<'_> {
    fn line(&mut self, a: V, b: V, kind: Kind) {
        self.l.push(Seg { a, b, kind });
    }

    fn polyline(&mut self, p: &[V], closed: bool, kind: Kind) {
        for w in p.windows(2) {
            self.line(w[0], w[1], kind);
        }
        if closed && p.len() > 2 {
            self.line(p[p.len() - 1], p[0], kind);
        }
    }

    /// A hexahedron with its twelve edges as lines (none: `kind` None).
    fn hexa(&mut self, c: [V; 8], mat: Mat, kind: Option<Kind>) {
        hexa_solid(self.s, c, mat, -1.0);
        if let Some(k) = kind {
            for (a, b) in HEXA_EDGES {
                self.line(c[a], c[b], k);
            }
        }
    }

    fn cube(&mut self, lo: V, hi: V, mat: Mat, kind: Option<Kind>) {
        self.hexa(box_corners(lo, hi), mat, kind);
    }

    /// A prism: the convex profile `prof` (u, v) swept from `w0` to `w1`, `map` placing (w, u,
    /// v) in the room. Its sides are shaded smooth where they turn gently; its ends' outlines
    /// and long lines at `creases` (profile corners) are drawn.
    #[allow(clippy::too_many_arguments)]
    fn prism(&mut self, w0: f32, w1: f32, prof: &[[f32; 2]], creases: &[usize], mat: Mat, map: fn(f32, [f32; 2]) -> V, lines: bool) {
        let n = prof.len();
        let mid = centroid(&[map(w0, centroid2(prof)), map(w1, centroid2(prof))]);
        let edge_n: Vec<V> = (0..n)
            .map(|i| {
                let (a, b) = (map(w0, prof[i]), map(w0, prof[(i + 1) % n]));
                let along = sub(map(w1, prof[i]), a);
                let mut e = unit(cross(along, sub(b, a)));
                if dot(e, sub(mul(add(a, b), 0.5), mid)) < 0.0 {
                    e = mul(e, -1.0);
                }
                // Measured from the axis, not the centre (long prisms).
                let axis = sub(map(w1, prof[i]), map(w0, prof[i]));
                let off = sub(mul(add(a, b), 0.5), map(w0, centroid2(prof)));
                let off = sub(off, mul(unit(axis), dot(off, unit(axis))));
                if dot(e, off) < 0.0 { mul(e, -1.0) } else { e }
            })
            .collect();
        let vn = |i: usize, own: usize| {
            let other = if i == own { (own + n - 1) % n } else { (own + 1) % n };
            if dot(edge_n[own], edge_n[other]) > 0.6 { unit(add(edge_n[own], edge_n[other])) } else { edge_n[own] }
        };
        for i in 0..n {
            let j = (i + 1) % n;
            let base = self.s.vertices.len() as u32;
            for (p, w) in [(i, w0), (j, w0), (j, w1), (i, w1)] {
                push(self.s, map(w, prof[p]), vn(p, i), mat, -1.0);
            }
            self.s.indices.extend([base, base + 1, base + 2, base, base + 2, base + 3]);
        }
        for w in [w0, w1] {
            let cap: Vec<V> = prof.iter().map(|p| map(w, *p)).collect();
            let other = map(if w == w0 { w1 } else { w0 }, centroid2(prof));
            face(self.s, &cap, other, mat, -1.0);
            if lines {
                self.polyline(&cap, true, Kind::Piano);
            }
        }
        if lines {
            for &c in creases {
                self.line(map(w0, prof[c]), map(w1, prof[c]), Kind::Piano);
            }
        }
    }

    /// A lofted solid through `rings` (each a closed ring of the same count), smooth shaded,
    /// open at its ends.
    fn loft(&mut self, rings: &[Vec<V>], mat: Mat, key: f32) {
        let (m, n) = (rings.len(), rings[0].len());
        let base = self.s.vertices.len() as u32;
        for j in 0..m {
            let c = centroid(&rings[j]);
            for k in 0..n {
                let du = sub(rings[j][(k + 1) % n], rings[j][(k + n - 1) % n]);
                let dv = sub(rings[(j + 1).min(m - 1)][k], rings[j.saturating_sub(1)][k]);
                let mut nr = unit(cross(du, dv));
                if dot(nr, sub(rings[j][k], c)) < 0.0 {
                    nr = mul(nr, -1.0);
                }
                push(self.s, rings[j][k], nr, mat, key);
            }
        }
        for j in 0..m as u32 - 1 {
            for k in 0..n as u32 {
                let k1 = (k + 1) % n as u32;
                let (a, b, c, d) = (base + j * n as u32 + k, base + j * n as u32 + k1, base + (j + 1) * n as u32 + k1, base + (j + 1) * n as u32 + k);
                self.s.indices.extend([a, b, c, a, c, d]);
            }
        }
    }
}

fn centroid2(p: &[[f32; 2]]) -> [f32; 2] {
    let s = p.iter().fold([0.0, 0.0], |a, b| [a[0] + b[0], a[1] + b[1]]);
    [s[0] / p.len() as f32, s[1] / p.len() as f32]
}

fn box_corners(lo: V, hi: V) -> [V; 8] {
    std::array::from_fn(|i| [if i & 1 == 0 { lo[0] } else { hi[0] }, if i & 2 == 0 { lo[1] } else { hi[1] }, if i & 4 == 0 { lo[2] } else { hi[2] }])
}

/// A rectangle `u0 … u1` × `v0 … v1` with its corners rounded (radii for (u0, v0), (u1, v0),
/// (u1, v1), (u0, v1); 0 sharp), counter-clockwise; and its creases (the sharp corners and each
/// round's middle).
fn rounded(u0: f32, u1: f32, v0: f32, v1: f32, r: [f32; 4], steps: usize) -> (Vec<[f32; 2]>, Vec<usize>) {
    let corners = [[u0, v0, -1.0, -1.0, PI], [u1, v0, 1.0, -1.0, 1.5 * PI], [u1, v1, 1.0, 1.0, 0.0], [u0, v1, -1.0, 1.0, FRAC_PI_2]];
    let (mut out, mut creases) = (Vec::new(), Vec::new());
    for (i, [u, v, su, sv, a0]) in corners.into_iter().enumerate() {
        let rr = r[i];
        if rr <= 0.0 {
            creases.push(out.len());
            out.push([u, v]);
            continue;
        }
        let c = [u - su * rr, v - sv * rr];
        for k in 0..=steps {
            if k == steps / 2 {
                creases.push(out.len());
            }
            let a = a0 + FRAC_PI_2 * k as f32 / steps as f32;
            out.push([c[0] + rr * a.cos(), c[1] + rr * a.sin()]);
        }
    }
    (out, creases)
}

// ---- the legs -----------------------------------------------------------------------------

/// The leg's profile at `t` (0 its top under the cheek block … 1 its foot on the toe block):
/// its height, its section's side, how far forward its middle is, how far out.
pub fn leg_at(t: f32) -> (f32, f32, f32, f32) {
    let y = KEY_BED - (KEY_BED - TOE_TOP) * t;
    let side = if t <= LEG_KNEE {
        0.084 + 0.006 * smooth(t / LEG_KNEE)
    } else if t <= LEG_ANKLE {
        0.045 + 0.045 * (1.0 - smooth((t - LEG_KNEE) / (LEG_ANKLE - LEG_KNEE)))
    } else {
        0.045 + 0.012 * smooth((t - LEG_ANKLE) / (1.0 - LEG_ANKLE))
    };
    // The knee forward, then back through an S, the foot forward again onto its block.
    let z = 0.212 + 0.034 * bump(t, 0.0, 0.46) - 0.02 * bump(t, 0.44, 0.92) + 0.022 * smooth((t - 0.8) / 0.2);
    let x = 0.684 + 0.012 * bump(t, 0.0, 0.46);
    (y, side, z, x)
}

/// The knee (the leg broadest) and the ankle (slimmest), as shares of its length.
pub const LEG_KNEE: f32 = 0.16;
pub const LEG_ANKLE: f32 = 0.86;
const LEG_RINGS: usize = 40;
const LEG_SIDES: usize = 24;

/// A rounded square's point at angle `a` (a superellipse).
fn squircle(a: f32) -> [f32; 2] {
    let (s, c) = a.sin_cos();
    let f = |x: f32| x.signum() * x.abs().powf(0.5);
    [f(c), f(s)]
}

fn leg(b: &mut B, sx: f32) {
    let rings: Vec<Vec<V>> = (0..=LEG_RINGS)
        .map(|j| {
            let (y, side, z, x) = leg_at(j as f32 / LEG_RINGS as f32);
            (0..LEG_SIDES)
                .map(|k| {
                    let q = squircle(k as f32 / LEG_SIDES as f32 * TAU);
                    [sx * (x + 0.5 * side * q[0]), y, z + 0.5 * side * q[1]]
                })
                .collect()
        })
        .collect();
    b.loft(&rings, Mat::WoodY, -1.0);
    // Its lines: the four rounded corners top to foot, and where it meets its block.
    for k in [LEG_SIDES / 8, 3 * LEG_SIDES / 8, 5 * LEG_SIDES / 8, 7 * LEG_SIDES / 8] {
        let p: Vec<V> = rings.iter().map(|r| r[k]).collect();
        b.polyline(&p, false, Kind::Piano);
    }
    b.polyline(&rings[LEG_RINGS], true, Kind::Piano);
}

// ---- the pedals and their plate ----------------------------------------------------------

/// The plate: its half width, its bottom and top, its front's z at its bottom and top (it leans
/// out a little at its foot).
const PLATE: (f32, f32, f32, f32, f32) = (0.19, 0.035, 0.125, 0.031, 0.024);

fn plate_at(u: f32, v: f32, lift: f32) -> V {
    let (_, y0, y1, z0, z1) = PLATE;
    let y = 0.5 * (y0 + y1) + v;
    [u, y, z0 + (z1 - z0) * (y - y0) / (y1 - y0) + lift]
}

/// One curl of the scrollwork about (`u`, `v`): a spiral and its tail, `dir` its turn.
fn curl(u: f32, v: f32, size: f32, phase: f32, dir: f32) -> Vec<[f32; 2]> {
    let n = 22;
    let mut p: Vec<[f32; 2]> = (0..=n)
        .map(|i| {
            let t = i as f32 / n as f32;
            let a = phase + dir * t * 1.7 * PI;
            let r = size * (1.0 - 0.72 * t);
            [u + r * a.cos(), v + r * a.sin()]
        })
        .collect();
    // The tail sweeps out from the spiral's start.
    let a = phase - dir * 0.6;
    let tail = [u + size * 1.9 * a.cos(), v + size * 1.4 * a.sin()];
    p.insert(0, tail);
    p
}

/// The scrollwork: mirrored curls between and above the pedals.
fn scrolls() -> Vec<Vec<[f32; 2]>> {
    let mut out = Vec::new();
    for s in [-1.0f32, 1.0] {
        for (u, v, size, phase) in [
            (0.035, 0.028, 0.011, 0.3),
            (0.11, 0.026, 0.012, 2.4),
            (0.158, 0.012, 0.010, 1.2),
            (0.118, -0.026, 0.009, 4.0),
            (0.162, -0.03, 0.007, 3.0),
        ] {
            out.push(curl(s * u, v, size, if s > 0.0 { phase } else { PI - phase }, -s));
        }
    }
    out
}

fn plate(b: &mut B) {
    let (hw, y0, y1, z0, z1) = PLATE;
    let back = 0.003;
    let c = [
        [-hw, y0, z0 - back],
        [hw, y0, z0 - back],
        [-hw, y1, z1 - back],
        [hw, y1, z1 - back],
        [-hw, y0, z0],
        [hw, y0, z0],
        [-hw, y1, z1],
        [hw, y1, z1],
    ];
    b.hexa(c, Mat::Hardware, None);
    let half = 0.5 * (y1 - y0);
    let outline = [plate_at(-hw, -half, 0.0), plate_at(hw, -half, 0.0), plate_at(hw, half, 0.0), plate_at(-hw, half, 0.0)];
    b.polyline(&outline, true, Kind::Piano);
    // The cut-outs: dark strokes on the plate (`real`), fine lines (`lines`).
    for c in scrolls() {
        let p: Vec<V> = c.iter().map(|q| plate_at(q[0], q[1], 0.0006)).collect();
        b.polyline(&p, false, Kind::Fine);
        for w in c.windows(2) {
            stroke(b.s, w[0], w[1], 0.0022);
        }
    }
    // The pedals' slots.
    for x in PEDAL_X {
        let slot = [
            plate_at(x - 0.011, -0.014, 0.0006),
            plate_at(x + 0.011, -0.014, 0.0006),
            plate_at(x + 0.011, 0.016, 0.0006),
            plate_at(x - 0.011, 0.016, 0.0006),
        ];
        face(b.s, &slot, [x, 0.08, -0.1], Mat::Opening, -1.0);
        b.polyline(&slot, true, Kind::Fine);
    }
}

/// A cut-out stroke on the plate from `a` to `b` (plate u, v), `hw` its half width.
fn stroke(s: &mut Solids, a: [f32; 2], b: [f32; 2], hw: f32) {
    let d = [b[0] - a[0], b[1] - a[1]];
    let n = (d[0] * d[0] + d[1] * d[1]).sqrt().max(1e-6);
    let o = [-d[1] / n * hw, d[0] / n * hw];
    let q = [
        plate_at(a[0] - o[0], a[1] - o[1], 0.0006),
        plate_at(b[0] - o[0], b[1] - o[1], 0.0006),
        plate_at(b[0] + o[0], b[1] + o[1], 0.0006),
        plate_at(a[0] + o[0], a[1] + o[1], 0.0006),
    ];
    face(s, &q, [0.0, 0.08, -0.1], Mat::Opening, -1.0);
}

/// The pedals' path: (y, z) of a lever's middle and its width and thickness at `s` (0 inside
/// the plate … 1 the spoon's tip).
pub fn pedal_at(s: f32) -> (f32, f32, f32, f32) {
    let z = 0.012 + 0.16 * s;
    let y = 0.079 - 0.012 * s - 0.03 * s.powi(4);
    let mut w = 0.013 + 0.019 * smooth((s - 0.35) / 0.45);
    if s > 0.86 {
        let k = (s - 0.86) / 0.14;
        w *= (1.0 - k * k).max(0.0).sqrt().max(0.08);
    }
    (y, z, w, 0.0105 - 0.0035 * s)
}

fn pedals(b: &mut B) {
    for (i, x) in PEDAL_X.into_iter().enumerate() {
        let rings: Vec<Vec<V>> = (0..=28)
            .map(|j| {
                let (y, z, w, t) = pedal_at(j as f32 / 28.0);
                (0..14)
                    .map(|k| {
                        let q = squircle(k as f32 / 14.0 * TAU);
                        [x + 0.5 * w * q[0], y + 0.5 * t * q[1], z]
                    })
                    .collect()
            })
            .collect();
        b.loft(&rings, Mat::Brass, (KEYS + i) as f32);
    }
}

// ---- the case -----------------------------------------------------------------------------

fn at_x(w: f32, p: [f32; 2]) -> V {
    [w, p[0], p[1]]
}

fn at_y(w: f32, p: [f32; 2]) -> V {
    [p[0], w, p[1]]
}

/// The board's corners (as a box's) for [`board`].
fn board_corners(x0: f32, x1: f32, a: [f32; 2], e: [f32; 2], t: f32) -> [V; 8] {
    let d = [e[0] - a[0], e[1] - a[1]];
    let n = (d[0] * d[0] + d[1] * d[1]).sqrt().max(1e-6);
    // Behind: away from the player (−z), square to the board.
    let mut back = [-d[1] / n * t, d[0] / n * t];
    if back[1] > 0.0 {
        back = [-back[0], -back[1]];
    }
    let p = |x: f32, q: [f32; 2], behind: bool| if behind { [x, q[0] + back[0], q[1] + back[1]] } else { [x, q[0], q[1]] };
    [p(x0, a, true), p(x1, a, true), p(x0, e, true), p(x1, e, true), p(x0, a, false), p(x1, a, false), p(x0, e, false), p(x1, e, false)]
}

/// The upper panel: one plain board across, leaning back toward the top (solids into `s`,
/// lines into `l`).
pub fn upper_panel(s: &mut Solids, l: &mut Vec<Seg>) {
    let mut b = B { s, l };
    board(&mut b, -SIDE_IN, SIDE_IN, PANEL_FOOT, PANEL_TOP, PANEL_T, Mat::WoodX, Some(Kind::Piano));
}

/// The upper panel with an opening `-hw … hw` across and `y0 … y1` up (on its front): four
/// boards round it, drawn as the one board with the opening's edges.
pub fn upper_panel_open(s: &mut Solids, l: &mut Vec<Seg>, hw: f32, y0: f32, y1: f32) {
    let z = |y: f32| PANEL_FOOT[1] + (y - PANEL_FOOT[0]) * (PANEL_TOP[1] - PANEL_FOOT[1]) / (PANEL_TOP[0] - PANEL_FOOT[0]);
    let mut b = B { s, l };
    let (foot, top) = ([y0, z(y0)], [y1, z(y1)]);
    board(&mut b, -SIDE_IN, SIDE_IN, PANEL_FOOT, foot, PANEL_T, Mat::WoodX, None);
    board(&mut b, -SIDE_IN, SIDE_IN, top, PANEL_TOP, PANEL_T, Mat::WoodX, None);
    board(&mut b, -SIDE_IN, -hw, foot, top, PANEL_T, Mat::WoodX, None);
    board(&mut b, hw, SIDE_IN, foot, top, PANEL_T, Mat::WoodX, None);
    let c = board_corners(-SIDE_IN, SIDE_IN, PANEL_FOOT, PANEL_TOP, PANEL_T);
    for (i, j) in HEXA_EDGES {
        b.line(c[i], c[j], Kind::Piano);
    }
    // The opening's edges through the board.
    let o = board_corners(-hw, hw, foot, top, PANEL_T);
    for (i, j) in HEXA_EDGES {
        b.line(o[i], o[j], Kind::Piano);
    }
}

/// A board leaning in the y–z plane: its front from (y, z) `a` to `b`, `x0 … x1` across,
/// `t` thick (behind its front).
#[allow(clippy::too_many_arguments)]
fn board(b: &mut B, x0: f32, x1: f32, a: [f32; 2], e: [f32; 2], t: f32, mat: Mat, kind: Option<Kind>) {
    b.hexa(board_corners(x0, x1, a, e, t), mat, kind);
}

fn case(b: &mut B) {
    let k = Some(Kind::Piano);
    // The lid: flat, a small overhang at the front, its front edge rounded.
    let (lid, creases) = rounded(LID, HEIGHT, BACK - 0.01, 0.012, [0.0, 0.0, 0.012, 0.006], 4);
    b.prism(-HALF_W, HALF_W, &lid, &creases, Mat::WoodX, at_x, true);
    // The music ledge under it.
    let (ledge, lc) = rounded(LEDGE.0, LEDGE.1, PANEL_FRONT.0 - 0.02, 0.052, [0.0, 0.0, 0.006, 0.004], 3);
    b.prism(-SIDE_IN, SIDE_IN, &ledge, &lc, Mat::WoodX, at_x, true);
    // The fallboard, open: two leaves sloping down to the keys, brass at its foot and fold.
    board(b, -CHEEK_IN, CHEEK_IN, FALL[0], FALL[1], 0.014, Mat::WoodX, k);
    board(b, -CHEEK_IN, CHEEK_IN, FALL[1], FALL[2], 0.016, Mat::WoodX, k);
    let strip = |b: &mut B, at: [f32; 2], to: [f32; 2], h: f32| {
        let d = [to[0] - at[0], to[1] - at[1]];
        let n = (d[0] * d[0] + d[1] * d[1]).sqrt();
        let e = [at[0] + d[0] / n * h, at[1] + d[1] / n * h];
        let (x0, x1) = (-CHEEK_IN + 0.004, CHEEK_IN - 0.004);
        board(b, x0, x1, [at[0], at[1] + 0.0015], [e[0], e[1] + 0.0015], 0.002, Mat::Hardware, None);
        for q in [[at[0], at[1] + 0.0016], [e[0], e[1] + 0.0016]] {
            b.line([x0, q[0], q[1]], [x1, q[0], q[1]], Kind::Fine);
        }
    };
    strip(b, FALL[0], FALL[1], 0.007);
    strip(b, FALL[1], FALL[2], 0.005);
    // Behind the fallboard, the case closed (never seen; it hides what is behind).
    b.cube([-SIDE_IN, KEY_TOP - 0.025, BACK + 0.02], [SIDE_IN, LEDGE.0, PANEL_FRONT.0 - 0.02], Mat::WoodX, None);
    // The key bed and the key slip.
    b.cube([-CHEEK_IN, KEY_BED, BACK + 0.02], [CHEEK_IN, 0.668, SLIP_FRONT - 0.007], Mat::WoodX, k);
    b.cube([-CHEEK_IN, 0.668, 0.247], [CHEEK_IN, KEY_TOP - 0.024, SLIP_FRONT], Mat::WoodX, k);
    for s in [-1.0f32, 1.0] {
        side(b, s);
        // The cheek block: its front corners rounded in plan.
        let (u0, u1) = if s > 0.0 { (CHEEK_IN, HALF_W) } else { (-HALF_W, -CHEEK_IN) };
        let r = if s > 0.0 { [0.0, 0.0, 0.034, 0.008] } else { [0.0, 0.0, 0.008, 0.034] };
        let (p, c) = rounded(u0, u1, -0.02, CHEEK_FRONT, r, 5);
        b.prism(KEY_BED, CHEEK_TOP, &p, &c, Mat::WoodZ, at_y, true);
        // Over it, the fallboard's end block up to the ledge.
        let (x0, x1) = if s > 0.0 { (CHEEK_IN, SIDE_IN) } else { (-SIDE_IN, -CHEEK_IN) };
        b.cube([x0, CHEEK_TOP, -0.02], [x1, LEDGE.1, 0.075], Mat::WoodZ, k);
        // The toe block, its top front edge rounded.
        let (t, tc) = rounded(0.0, TOE_TOP, -0.02, TOE_FRONT, [0.0, 0.0, 0.02, 0.0], 4);
        let (x0, x1) = if s > 0.0 { (TOE_IN, HALF_W) } else { (-HALF_W, -TOE_IN) };
        b.prism(x0, x1, &t, &tc, Mat::WoodZ, at_x, true);
        leg(b, s);
    }
    // The lower panel, plain, set back under the key bed, on its plinth.
    b.cube([-SIDE_IN, PLINTH, 0.0], [SIDE_IN, KEY_BED, LOWER_FRONT], Mat::WoodX, k);
    b.cube([-TOE_IN, 0.0, -0.005], [TOE_IN, PLINTH, LOWER_FRONT - 0.005], Mat::WoodX, k);
    // The back.
    b.cube([-SIDE_IN, 0.0, BACK], [SIDE_IN, LID, BACK + 0.02], Mat::WoodY, k);
}

/// A side panel (`s` −1 left, 1 right): full depth at the bottom, following the case above.
fn side(b: &mut B, s: f32) {
    let outline: [[f32; 2]; 10] = [
        [0.0, BACK],
        [0.0, LOWER_FRONT],
        [KEY_BED, LOWER_FRONT],
        [KEY_BED, -0.02],
        [CHEEK_TOP, -0.02],
        [CHEEK_TOP, 0.075],
        [LEDGE.1, 0.075],
        [LEDGE.1, PANEL_FRONT.0 + 0.002],
        [LID, PANEL_FRONT.1 + 0.002],
        [LID, BACK],
    ];
    let (x0, x1) = if s > 0.0 { (SIDE_IN, HALF_W) } else { (-HALF_W, -SIDE_IN) };
    // Solid in convex pieces; the outline drawn whole.
    let pieces: [[f32; 4]; 3] = [[0.0, KEY_BED, BACK, LOWER_FRONT], [KEY_BED, CHEEK_TOP, BACK, -0.02], [CHEEK_TOP, LEDGE.1, BACK, 0.075]];
    for [y0, y1, z0, z1] in pieces {
        b.cube([x0, y0, z0], [x1, y1, z1], Mat::WoodY, None);
    }
    let top = [
        [x0, LEDGE.1, BACK],
        [x1, LEDGE.1, BACK],
        [x0, LID, BACK],
        [x1, LID, BACK],
        [x0, LEDGE.1, PANEL_FRONT.0 + 0.002],
        [x1, LEDGE.1, PANEL_FRONT.0 + 0.002],
        [x0, LID, PANEL_FRONT.1 + 0.002],
        [x1, LID, PANEL_FRONT.1 + 0.002],
    ];
    b.hexa(top, Mat::WoodY, None);
    for x in [x0, x1] {
        let p: Vec<V> = outline.iter().map(|q| [x, q[0], q[1]]).collect();
        b.polyline(&p, true, Kind::Piano);
    }
    for q in outline {
        b.line([x0, q[0], q[1]], [x1, q[0], q[1]], Kind::Piano);
    }
}

/// The quad over the whole floor that carries the piano's shadows and their hatching (see
/// `floor_shade` in the shader; it draws nothing where the floor is in the light).
pub fn floor_quad(s: &mut Solids) {
    let y = 0.0008;
    let (x0, x1, z0, z1) = super::scene::floor_extent(&super::camera::ROOM);
    let q = [[x0, y, z0], [x1, y, z0], [x1, y, z1], [x0, y, z1]];
    face(s, &q, [0.0, -1.0, 0.0], Mat::Shadow, -1.0);
}

/// The mahogany upright's solids (into `s`) and lines (into `l`).
pub fn build(s: &mut Solids, l: &mut Vec<Seg>) {
    let mut b = B { s, l };
    case(&mut b);
    plate(&mut b);
    pedals(&mut b);
}
