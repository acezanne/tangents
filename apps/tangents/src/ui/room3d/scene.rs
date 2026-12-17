//! The piano room's geometry, built in code once (metres, y up, the floor at 0; the piano's
//! keys face +z, toward the eye on arrival):
//!
//! - **lines** (glowing wireframe): the room's edges and rails, a window on the back wall, a
//!   door on the left, the ceiling's beams, the floor's old heavy planks ([`planks`]: long
//!   boards of varying widths along the room, staggered end joints, a few nail ticks), and the
//!   upright's case, lid, fallboard, music desk, panels, legs and toe blocks;
//! - **solids** (lit by the candles): the 88 keys (ivory and ebony, each tagged with its key
//!   so it dips when played), the felt strip behind them, the pedals (brass, tagged), the two
//!   candlesticks (brass) and their candles (wax); and dark **occluders** in the room's own
//!   colour where the piano's case is, so lines behind it are hidden as in the lobby.
//!
//! Proportions are an ordinary upright's: 1.50 m wide, 0.60 m deep with its keys, 1.22 m
//! tall, the keys' tops at 0.74 m.

/// A line segment and what it is (its glow).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Seg {
    pub a: [f32; 3],
    pub b: [f32; 3],
    pub kind: Kind,
}

/// What a line is: its ink's strength.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// The room's edges and base rail.
    Edge,
    /// Chair and picture rails, the ceiling's beams.
    Rail,
    /// The floor's board seams and end joints.
    Plank,
    /// Nail ticks.
    Nail,
    /// The window and the door.
    Opening,
    /// The piano.
    Piano,
}

impl Kind {
    /// The line's strength (its glow's and core's).
    pub fn strength(self) -> f32 {
        match self {
            Kind::Edge => 0.42,
            Kind::Rail => 0.16,
            Kind::Plank => 0.09,
            Kind::Nail => 0.07,
            Kind::Opening => 0.28,
            Kind::Piano => 0.55,
        }
    }
}

/// What a solid is made of.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Mat {
    /// The room's own colour (hides lines behind it).
    Occluder = 0,
    Ivory = 1,
    Ebony = 2,
    Brass = 3,
    Wax = 4,
    Felt = 5,
}

/// A solid's vertex: position, normal, material, key (−1: none; 0 … 87 the keys from A0, 88 …
/// 90 the pedals left to right).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Vertex {
    pub pos: [f32; 3],
    pub normal: [f32; 3],
    pub mat: f32,
    pub key: f32,
}

pub const VERTEX_BYTES: u64 = 32;
pub const SEG_BYTES: u64 = 28;

#[derive(Default)]
pub struct Solids {
    pub vertices: Vec<Vertex>,
    pub indices: Vec<u32>,
}

impl Solids {
    /// A box from `lo` to `hi`.
    pub fn cuboid(&mut self, lo: [f32; 3], hi: [f32; 3], mat: Mat, key: f32) {
        let faces: [([f32; 3], [[f32; 3]; 4]); 6] = [
            ([1.0, 0.0, 0.0], [[hi[0], lo[1], hi[2]], [hi[0], lo[1], lo[2]], [hi[0], hi[1], lo[2]], [hi[0], hi[1], hi[2]]]),
            ([-1.0, 0.0, 0.0], [[lo[0], lo[1], lo[2]], [lo[0], lo[1], hi[2]], [lo[0], hi[1], hi[2]], [lo[0], hi[1], lo[2]]]),
            ([0.0, 1.0, 0.0], [[lo[0], hi[1], hi[2]], [hi[0], hi[1], hi[2]], [hi[0], hi[1], lo[2]], [lo[0], hi[1], lo[2]]]),
            ([0.0, -1.0, 0.0], [[lo[0], lo[1], lo[2]], [hi[0], lo[1], lo[2]], [hi[0], lo[1], hi[2]], [lo[0], lo[1], hi[2]]]),
            ([0.0, 0.0, 1.0], [[lo[0], lo[1], hi[2]], [hi[0], lo[1], hi[2]], [hi[0], hi[1], hi[2]], [lo[0], hi[1], hi[2]]]),
            ([0.0, 0.0, -1.0], [[hi[0], lo[1], lo[2]], [lo[0], lo[1], lo[2]], [lo[0], hi[1], lo[2]], [hi[0], hi[1], lo[2]]]),
        ];
        for (n, quad) in faces {
            self.quad(quad, n, mat, key);
        }
    }

    fn quad(&mut self, q: [[f32; 3]; 4], n: [f32; 3], mat: Mat, key: f32) {
        let base = self.vertices.len() as u32;
        for p in q {
            self.vertices.push(Vertex { pos: p, normal: n, mat: f32::from(mat as u8), key });
        }
        self.indices.extend([base, base + 1, base + 2, base, base + 2, base + 3]);
    }

    /// A round solid about the upright axis at (`x`, `z`): rings of (y, radius), bottom to top,
    /// capped at both ends, `n` sides.
    pub fn lathe(&mut self, x: f32, z: f32, rings: &[(f32, f32)], n: usize, mat: Mat) {
        let m = f32::from(mat as u8);
        let at = |k: usize, r: f32, y: f32| {
            let a = k as f32 / n as f32 * std::f32::consts::TAU;
            ([x + r * a.cos(), y, z + r * a.sin()], [a.cos(), a.sin()])
        };
        for w in rings.windows(2) {
            let ((y0, r0), (y1, r1)) = (w[0], w[1]);
            // The side's slope tilts its normals.
            let (dy, dr) = (y1 - y0, r1 - r0);
            let len = (dy * dy + dr * dr).sqrt().max(1e-6);
            let (ny, nr) = (-dr / len, dy / len);
            let base = self.vertices.len() as u32;
            for k in 0..=n {
                for (y, r) in [(y0, r0), (y1, r1)] {
                    let (p, c) = at(k % n, r, y);
                    self.vertices.push(Vertex { pos: p, normal: [c[0] * nr, ny, c[1] * nr], mat: m, key: -1.0 });
                }
            }
            for k in 0..n as u32 {
                let (a, b, c, d) = (base + 2 * k, base + 2 * k + 1, base + 2 * k + 2, base + 2 * k + 3);
                self.indices.extend([a, b, d, a, d, c]);
            }
        }
        for (i, &(y, r)) in [rings[0], rings[rings.len() - 1]].iter().enumerate() {
            let ny = if i == 0 { -1.0 } else { 1.0 };
            let centre = self.vertices.len() as u32;
            self.vertices.push(Vertex { pos: [x, y, z], normal: [0.0, ny, 0.0], mat: m, key: -1.0 });
            for k in 0..n {
                let (p, _) = at(k, r, y);
                self.vertices.push(Vertex { pos: p, normal: [0.0, ny, 0.0], mat: m, key: -1.0 });
            }
            for k in 0..n as u32 {
                let (a, b) = (centre + 1 + k, centre + 1 + (k + 1) % n as u32);
                if i == 0 { self.indices.extend([centre, a, b]) } else { self.indices.extend([centre, b, a]) }
            }
        }
    }

    pub fn vertex_bytes(&self) -> Vec<u8> {
        self.vertices
            .iter()
            .flat_map(|v| v.pos.into_iter().chain(v.normal).chain([v.mat, v.key]))
            .flat_map(f32::to_le_bytes)
            .collect()
    }

    pub fn index_bytes(&self) -> Vec<u8> {
        self.indices.iter().flat_map(|i| i.to_le_bytes()).collect()
    }
}

/// The lines' bytes for the GPU (a, b, strength).
pub fn seg_bytes(segs: &[Seg]) -> Vec<u8> {
    segs.iter().flat_map(|s| s.a.into_iter().chain(s.b).chain([s.kind.strength()])).flat_map(f32::to_le_bytes).collect()
}

// ---- the keyboard -------------------------------------------------------------------------

/// The lowest key (A0) and how many.
pub const LOWEST: u8 = 21;
pub const KEYS: usize = 88;
/// A white key's pitch (its width, gap included), and the keyboard's width.
pub const WHITE_W: f32 = 0.0235;
pub const BOARD_W: f32 = WHITE_W * 52.0;
/// The keys' top, their front and the fallboard's front (where they disappear).
pub const KEY_TOP: f32 = 0.74;
pub const KEY_FRONT: f32 = 0.25;
pub const KEY_BACK: f32 = 0.10;
const WHITE_H: f32 = 0.022;
const BLACK_W: f32 = 0.0128;
const BLACK_LEN: f32 = 0.095;
const BLACK_RISE: f32 = 0.0125;
const GAP: f32 = 0.0011;
/// (A key turns about a pivot far back inside the case, its front falling about 11 mm fully
/// down; a pedal about its back end: see `vs_solid` in `room.wgsl`.)
/// The pedals' x (soft, middle, sustain).
pub const PEDAL_X: [f32; 3] = [-0.075, 0.0, 0.075];

pub fn is_black(pitch: u8) -> bool {
    matches!(pitch % 12, 1 | 3 | 6 | 8 | 10)
}

/// A key's box at rest: (lo, hi).
pub fn key_box(pitch: u8) -> ([f32; 3], [f32; 3]) {
    let whites_below = (LOWEST..pitch).filter(|p| !is_black(*p)).count() as f32;
    let left = -BOARD_W / 2.0;
    if is_black(pitch) {
        // A black key sits on the line between two white keys, nudged as on a real keyboard.
        let nudge = match pitch % 12 {
            1 => -0.18,
            3 => 0.18,
            6 => -0.22,
            8 => 0.0,
            _ => 0.22,
        } * BLACK_W;
        let cx = left + whites_below * WHITE_W + nudge;
        ([cx - BLACK_W / 2.0, KEY_TOP - 0.006, KEY_BACK], [cx + BLACK_W / 2.0, KEY_TOP + BLACK_RISE, KEY_BACK + BLACK_LEN])
    } else {
        let x0 = left + whites_below * WHITE_W + GAP / 2.0;
        ([x0, KEY_TOP - WHITE_H, KEY_BACK], [x0 + WHITE_W - GAP, KEY_TOP, KEY_FRONT])
    }
}

/// The ray from `o` along `d` against the box: the distance where it enters, if it does.
pub fn hit_box(o: [f32; 3], d: [f32; 3], lo: [f32; 3], hi: [f32; 3]) -> Option<f32> {
    let (mut t0, mut t1) = (0.0f32, f32::MAX);
    for i in 0..3 {
        if d[i].abs() < 1e-9 {
            if o[i] < lo[i] || o[i] > hi[i] {
                return None;
            }
            continue;
        }
        let (a, b) = ((lo[i] - o[i]) / d[i], (hi[i] - o[i]) / d[i]);
        t0 = t0.max(a.min(b));
        t1 = t1.min(a.max(b));
    }
    (t0 <= t1).then_some(t0)
}

/// The key the ray from `o` along `d` meets first (a black key wins a tie: it stands on top).
pub fn pick_key(o: [f32; 3], d: [f32; 3]) -> Option<u8> {
    let mut best: Option<(f32, bool, u8)> = None;
    for k in 0..KEYS as u8 {
        let p = LOWEST + k;
        let (lo, hi) = key_box(p);
        let Some(t) = hit_box(o, d, lo, hi) else { continue };
        let black = is_black(p);
        let better = match best {
            None => true,
            Some((bt, bb, _)) => t < bt - 1e-5 || ((t - bt).abs() <= 1e-5 && black && !bb),
        };
        if better {
            best = Some((t, black, p));
        }
    }
    best.map(|b| b.2)
}

// ---- the floor's planks -------------------------------------------------------------------

/// A small deterministic generator (xorshift).
struct Rng(u32);

impl Rng {
    fn next(&mut self) -> f32 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        self.0 = x;
        (x >> 8) as f32 / (1u32 << 24) as f32
    }

    fn range(&mut self, lo: f32, hi: f32) -> f32 {
        lo + (hi - lo) * self.next()
    }
}

/// The boards' widths' range and lengths' range, metres; the lines' height over the floor.
pub const BOARD_WIDE: (f32, f32) = (0.13, 0.24);
pub const BOARD_LONG: (f32, f32) = (1.2, 3.1);
const FLOOR_Y: f32 = 0.002;

/// The floor's planks over x `x0 … x1`, z `z0 … z1`: the seams between boards (long lines along
/// z), each board's end joints (staggered from its neighbours'), two nail ticks at each end of
/// every board piece and now and then along it. The same every time.
pub fn planks(x0: f32, x1: f32, z0: f32, z1: f32) -> Vec<Seg> {
    let mut r = Rng(0x9e37_79b9);
    let mut out = Vec::new();
    let seg = |a: [f32; 3], b: [f32; 3], kind| Seg { a, b, kind };
    let mut x = x0;
    let mut last_offset = -1.0f32;
    while x < x1 - 0.05 {
        let w = r.range(BOARD_WIDE.0, BOARD_WIDE.1).min(x1 - x);
        let right = x + w;
        if right < x1 - 0.02 {
            out.push(seg([right, FLOOR_Y, z0], [right, FLOOR_Y, z1], Kind::Plank));
        }
        // The first joint's place: away from the last board's.
        let mut offset = r.range(0.2, BOARD_LONG.0);
        if (offset - last_offset).abs() < 0.3 {
            offset = (offset + 0.55).rem_euclid(BOARD_LONG.0) + 0.2;
        }
        last_offset = offset;
        let mut z = z0 + offset;
        let mut piece_start = z0;
        let nail = |out: &mut Vec<Seg>, zn: f32| {
            for xn in [x + 0.028, right - 0.028] {
                out.push(seg([xn - 0.008, FLOOR_Y, zn], [xn + 0.008, FLOOR_Y, zn], Kind::Nail));
            }
        };
        while z < z1 - 0.15 {
            out.push(seg([x, FLOOR_Y, z], [right, FLOOR_Y, z], Kind::Plank));
            nail(&mut out, z - 0.04);
            nail(&mut out, z + 0.04);
            // Now and then a pair along the piece (where it crosses a joist).
            if z - piece_start > 2.0 && r.next() < 0.5 {
                nail(&mut out, 0.5 * (z + piece_start));
            }
            piece_start = z;
            z += r.range(BOARD_LONG.0, BOARD_LONG.1);
        }
        x = right;
    }
    out
}

// ---- the room -----------------------------------------------------------------------------

fn rect_y(out: &mut Vec<Seg>, x: f32, z0: f32, z1: f32, y: f32, kind: Kind) {
    let c = [[-x, y, z0], [x, y, z0], [x, y, z1], [-x, y, z1]];
    for i in 0..4 {
        out.push(Seg { a: c[i], b: c[(i + 1) % 4], kind });
    }
}

/// The edges of the box `lo … hi`.
pub fn box_edges(out: &mut Vec<Seg>, lo: [f32; 3], hi: [f32; 3], kind: Kind) {
    let p = |i: usize| [if i & 1 == 0 { lo[0] } else { hi[0] }, if i & 2 == 0 { lo[1] } else { hi[1] }, if i & 4 == 0 { lo[2] } else { hi[2] }];
    for (a, b) in [(0, 1), (2, 3), (4, 5), (6, 7), (0, 2), (1, 3), (4, 6), (5, 7), (0, 4), (1, 5), (2, 6), (3, 7)] {
        out.push(Seg { a: p(a), b: p(b), kind });
    }
}

fn line(out: &mut Vec<Seg>, a: [f32; 3], b: [f32; 3], kind: Kind) {
    out.push(Seg { a, b, kind });
}

/// A rectangle in the plane x = `x` (a wall's), from (y0, z0) to (y1, z1).
fn rect_x(out: &mut Vec<Seg>, x: f32, y0: f32, y1: f32, z0: f32, z1: f32, kind: Kind) {
    let c = [[x, y0, z0], [x, y0, z1], [x, y1, z1], [x, y1, z0]];
    for i in 0..4 {
        line(out, c[i], c[(i + 1) % 4], kind);
    }
}

/// A rectangle in the plane z = `z`, from (x0, y0) to (x1, y1).
fn rect_z(out: &mut Vec<Seg>, z: f32, x0: f32, x1: f32, y0: f32, y1: f32, kind: Kind) {
    let c = [[x0, y0, z], [x1, y0, z], [x1, y1, z], [x0, y1, z]];
    for i in 0..4 {
        line(out, c[i], c[(i + 1) % 4], kind);
    }
}

/// The room's lines (its edges, rails, beams, window, door and planks).
pub fn room(r: &super::camera::Room) -> Vec<Seg> {
    let e = 0.03;
    let (x, z0, z1, h) = (r.half_w - e, r.z0 + e, r.z1 - e, r.h - e);
    let mut out = Vec::new();
    rect_y(&mut out, x, z0, z1, e, Kind::Edge);
    rect_y(&mut out, x, z0, z1, h, Kind::Edge);
    for (cx, cz) in [(-x, z0), (x, z0), (x, z1), (-x, z1)] {
        line(&mut out, [cx, e, cz], [cx, h, cz], Kind::Edge);
    }
    rect_y(&mut out, x, z0, z1, 0.14, Kind::Edge);
    rect_y(&mut out, x, z0, z1, 0.95, Kind::Rail);
    rect_y(&mut out, x, z0, z1, 2.65, Kind::Rail);
    // The ceiling's beams across the room, two edges each.
    let mut bz = z0 + 0.9;
    while bz < z1 - 0.5 {
        for dz in [-0.07, 0.07] {
            line(&mut out, [-x, h, bz + dz], [x, h, bz + dz], Kind::Rail);
        }
        bz += 1.4;
    }
    // The back wall's tall window: frame, sill, mullion and transom.
    let wz = z0;
    rect_z(&mut out, wz, -1.05, 1.05, 0.95, 2.55, Kind::Opening);
    rect_z(&mut out, wz, -0.98, 0.98, 1.02, 2.48, Kind::Opening);
    line(&mut out, [-1.15, 0.93, wz + 0.02], [1.15, 0.93, wz + 0.02], Kind::Opening);
    line(&mut out, [0.0, 1.02, wz], [0.0, 2.48, wz], Kind::Opening);
    line(&mut out, [-0.98, 1.85, wz], [0.98, 1.85, wz], Kind::Opening);
    // The left wall's door: frame, two panels.
    let dx = -x;
    rect_x(&mut out, dx, 0.0, 2.2, 1.6, 2.55, Kind::Opening);
    rect_x(&mut out, dx, 0.0, 2.28, 1.52, 2.63, Kind::Opening);
    rect_x(&mut out, dx, 1.25, 2.02, 1.72, 2.43, Kind::Rail);
    rect_x(&mut out, dx, 0.18, 1.05, 1.72, 2.43, Kind::Rail);
    line(&mut out, [dx, 1.05, 2.36], [dx, 1.05, 2.44], Kind::Opening);
    out.extend(planks(-x, x, z0, z1));
    out
}

// ---- the piano ----------------------------------------------------------------------------

/// The case's half width, back, upper front and top.
const HALF_W: f32 = 0.75;
const BACK: f32 = -0.30;
const UPPER_FRONT: f32 = 0.06;
const TOP: f32 = 1.22;
/// The arms' (cheeks') inner edge.
const ARM_IN: f32 = BOARD_W / 2.0;
/// The candles' places on the lid (x either side, z) and the wick tips' height.
pub const CANDLE_X: f32 = 0.47;
pub const CANDLE_Z: f32 = -0.11;
pub const WICK_TOP: f32 = TOP + 0.035 + 0.30;

/// The two wick tips.
pub fn wicks() -> [[f32; 3]; 2] {
    [[-CANDLE_X, WICK_TOP, CANDLE_Z], [CANDLE_X, WICK_TOP, CANDLE_Z]]
}

/// The piano's parts as boxes: each drawn as an occluder with its edges as lines.
fn case_boxes() -> Vec<([f32; 3], [f32; 3])> {
    vec![
        // The upper case.
        ([-HALF_W, 0.80, BACK], [HALF_W, TOP, UPPER_FRONT]),
        // The lid, a little proud of the case.
        ([-HALF_W - 0.012, TOP, BACK - 0.012], [HALF_W + 0.012, TOP + 0.022, UPPER_FRONT + 0.018]),
        // The arms either side of the keys.
        ([-HALF_W, 0.62, BACK], [-ARM_IN - 0.004, 0.80, 0.29]),
        ([ARM_IN + 0.004, 0.62, BACK], [HALF_W, 0.80, 0.29]),
        // The key bed under the keys, and its front (the key slip).
        ([-ARM_IN, 0.62, BACK], [ARM_IN, KEY_TOP - 0.024, 0.27]),
        // The lower case (the knee board) and the bottom board.
        ([-HALF_W, 0.10, BACK], [HALF_W, 0.62, 0.02]),
        // The toe blocks under the legs.
        ([-HALF_W, 0.0, BACK], [-0.62, 0.10, 0.33]),
        ([0.62, 0.0, BACK], [HALF_W, 0.10, 0.33]),
        // The legs under the arms.
        ([-0.73, 0.10, 0.20], [-0.66, 0.62, 0.27]),
        ([0.66, 0.10, 0.20], [0.73, 0.62, 0.27]),
        // The fallboard, open, standing behind the keys.
        ([-ARM_IN, KEY_TOP - 0.004, UPPER_FRONT], [ARM_IN, 0.80, KEY_BACK]),
        // The music desk's rail.
        ([-0.48, 0.93, UPPER_FRONT], [0.48, 0.955, 0.115]),
        // The pedal box.
        ([-0.13, 0.03, 0.02], [0.13, 0.10, 0.045]),
    ]
}

/// The piano's lines: its boxes' edges and its details (the panels, the music desk, the
/// fallboard's lip, the lid's hinge).
pub fn piano_lines() -> Vec<Seg> {
    let mut out = Vec::new();
    for (lo, hi) in case_boxes() {
        box_edges(&mut out, lo, hi, Kind::Piano);
    }
    let k = Kind::Piano;
    let f = UPPER_FRONT + 0.0015;
    // The upper front's two panels either side of the desk, and a long one over it.
    rect_z(&mut out, f, -0.68, -0.52, 0.86, 1.16, k);
    rect_z(&mut out, f, 0.52, 0.68, 0.86, 1.16, k);
    rect_z(&mut out, f, -0.46, 0.46, 1.06, 1.17, k);
    // The music desk, leaning back.
    let desk = |out: &mut Vec<Seg>, x: f32| line(out, [x, 0.955, 0.105], [x, 1.14, 0.074], k);
    desk(&mut out, -0.44);
    desk(&mut out, 0.44);
    line(&mut out, [-0.44, 1.14, 0.074], [0.44, 1.14, 0.074], k);
    line(&mut out, [-0.44, 1.05, 0.089], [0.44, 1.05, 0.089], k);
    // The fallboard's lip.
    line(&mut out, [-ARM_IN, 0.80, KEY_BACK + 0.004], [ARM_IN, 0.80, KEY_BACK + 0.004], k);
    // The knee board's panels.
    let kf = 0.0215;
    rect_z(&mut out, kf, -0.56, -0.03, 0.18, 0.56, k);
    rect_z(&mut out, kf, 0.03, 0.56, 0.18, 0.56, k);
    // The lid's hinge line.
    line(&mut out, [-HALF_W, TOP + 0.022, -0.12], [HALF_W, TOP + 0.022, -0.12], k);
    // The arms' rounded fronts (a few steps of the curve).
    for sx in [-1.0f32, 1.0] {
        let (xi, xo) = (sx * (ARM_IN + 0.004), sx * HALF_W);
        for (y0, y1, dz) in [(0.62, 0.80, 0.0)] {
            let z = 0.29 + dz;
            let steps = 6;
            for i in 0..steps {
                let a = |j: usize| (j as f32 / steps as f32) * std::f32::consts::PI;
                let p = |j: usize| [0.5 * (xi + xo), y1 - (y1 - y0) * 0.5 * (1.0 - a(j).cos()), z + 0.02 * a(j).sin()];
                line(&mut out, p(i), p(i + 1), k);
            }
        }
    }
    out
}

/// The piano's occluders.
fn occluders(s: &mut Solids) {
    for (lo, hi) in case_boxes() {
        s.cuboid(lo, hi, Mat::Occluder, -1.0);
    }
}

/// A candlestick on the lid at (`x`, `z`): a foot, a stem with a knop, a drip pan, a cup, and
/// its candle.
fn candlestick(s: &mut Solids, x: f32, z: f32) {
    let y = TOP + 0.022;
    let brass = [
        (y, 0.052),
        (y + 0.006, 0.054),
        (y + 0.014, 0.046),
        (y + 0.026, 0.022),
        (y + 0.040, 0.012),
        (y + 0.085, 0.010),
        (y + 0.095, 0.017),
        (y + 0.105, 0.010),
        (y + 0.150, 0.010),
        (y + 0.158, 0.036),
        (y + 0.164, 0.038),
        (y + 0.168, 0.016),
        (y + 0.190, 0.017),
    ];
    s.lathe(x, z, &brass, 28, Mat::Brass);
    let c = y + 0.185;
    s.lathe(x, z, &[(c, 0.0115), (WICK_TOP - 0.014, 0.0115), (WICK_TOP - 0.008, 0.009)], 22, Mat::Wax);
    s.lathe(x, z, &[(WICK_TOP - 0.009, 0.0012), (WICK_TOP, 0.0010)], 6, Mat::Ebony);
}

/// The solids: the keys, the felt, the pedals, the candlesticks, and the case's occluders.
pub fn solids() -> Solids {
    let mut s = Solids::default();
    occluders(&mut s);
    for k in 0..KEYS as u8 {
        let p = LOWEST + k;
        let (lo, hi) = key_box(p);
        s.cuboid(lo, hi, if is_black(p) { Mat::Ebony } else { Mat::Ivory }, f32::from(k));
    }
    // The felt strip along the back of the keys.
    s.cuboid([-ARM_IN, KEY_TOP - 0.004, KEY_BACK - 0.006], [ARM_IN, KEY_TOP + 0.005, KEY_BACK], Mat::Felt, -1.0);
    for (i, x) in PEDAL_X.into_iter().enumerate() {
        s.cuboid([x - 0.013, 0.05, 0.03], [x + 0.013, 0.062, 0.14], Mat::Brass, (KEYS + i) as f32);
    }
    for x in [-CANDLE_X, CANDLE_X] {
        candlestick(&mut s, x, CANDLE_Z);
    }
    s
}

/// Every line in the room.
pub fn lines() -> Vec<Seg> {
    let mut out = room(&super::camera::ROOM);
    out.extend(piano_lines());
    out
}
