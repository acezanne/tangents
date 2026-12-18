//! The piano room's geometry, built in code once (metres, y up, the floor at 0; the piano's
//! keys face +z, toward the eye on arrival). There are no walls: an open floor in dark space.
//!
//! - **lines** (glowing wireframe): the floor's old heavy planks ([`planks`]: long boards of
//!   varying widths, staggered end joints, a few nail ticks) running on past where the room's
//!   walls once stood and fading out there ([`floor_fade`]), and the upright's case, lid,
//!   fallboard, music desk, panels, legs and toe blocks;
//! - **solids** (lit by the candles): the 88 keys (ivory and ebony, each tagged with its key
//!   so it dips when played), the felt strip behind them, the pedals (brass, tagged), and dark
//!   **occluders** in the room's own colour where the piano's case is, so lines behind it are
//!   hidden as in the lobby; last the two candlesticks (brass) and their candles (wax), from
//!   [`Solids::candles_at`] on (left out when the candles are hidden). They stand on the floor
//!   and can be moved: each is built about the origin, its vertices tagged (key −2 the left,
//!   −3 the right), and the shader sets it where its flame is.
//!
//! Proportions are an ordinary upright's: 1.50 m wide, 0.60 m deep with its keys, 1.22 m
//! tall, the keys' tops at 0.74 m. That is the **sketch**; the mahogany upright (the `lines`
//! and `real` models) is built in [`super::upright`], and [`build`] makes both once, with the
//! ranges each model draws.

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
    /// The floor's board seams and end joints.
    Plank,
    /// Nail ticks.
    Nail,
    /// The piano.
    Piano,
    /// The mahogany upright's fine details: its brass strips, its pedal plate's scrollwork.
    Fine,
}

impl Kind {
    /// The line's strength (its glow's and core's).
    pub fn strength(self) -> f32 {
        match self {
            Kind::Plank => 0.09,
            Kind::Nail => 0.07,
            Kind::Piano => 0.55,
            Kind::Fine => 0.2,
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
    /// The mahogany upright's case (lit wood in the `real` model, the room's colour in
    /// `lines`), its grain along x, y or z.
    WoodX = 6,
    WoodY = 7,
    WoodZ = 8,
    /// Its brass strips and pedal plate (brass in `real`, the room's colour in `lines`).
    Hardware = 9,
    /// The plate's cut-out scrollwork (dark in `real`, the room's colour in `lines`).
    Opening = 10,
    /// The soft darkening on the floor under the case (`real` only).
    Shadow = 11,
}

/// Which piano stands in the room: today's wireframe sketch, or the mahogany upright drawn as
/// glowing lines or as lit, polished solids (one geometry for both, see [`super::upright`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Model {
    #[default]
    Sketch,
    Lines,
    Real,
}

impl Model {
    pub const ALL: [Model; 3] = [Model::Sketch, Model::Lines, Model::Real];

    pub fn label(self) -> &'static str {
        match self {
            Model::Sketch => "sketch",
            Model::Lines => "lines",
            Model::Real => "real",
        }
    }

    pub fn from_label(s: &str) -> Option<Model> {
        Model::ALL.into_iter().find(|m| m.label() == s)
    }

    /// The mahogany upright (lines or real).
    pub fn is_upright(self) -> bool {
        self != Model::Sketch
    }

    /// The shader's number for it.
    pub fn index(self) -> f32 {
        match self {
            Model::Sketch => 0.0,
            Model::Lines => 1.0,
            Model::Real => 2.0,
        }
    }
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
    /// Where the candlesticks' indices start (they are last).
    pub candles_at: usize,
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

// ---- the floor ----------------------------------------------------------------------------

/// How far past the old walls the floor fades out, as a share of the distance from the room's
/// middle to them (the floor is gone at 1 + this).
pub const FADE_BEYOND: f32 = 0.8;

/// How much of the floor shows at (`x`, `z`): all of it inside where the walls stood, then
/// fading smoothly to nothing [`FADE_BEYOND`] further out (measured in the room's own
/// proportions, so the fade's edge is a rounded rectangle, its corners round).
#[cfg(test)]
pub fn floor_fade(r: &super::camera::Room, x: f32, z: f32) -> f32 {
    floor_fade_of(r, FLOOR, x, z)
}

/// The floor's shape (the floor pad): where the fade begins, as a share of the old walls'
/// distance from the room's middle (`extent`), and how long it is, in the same measure (`fade`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FloorShape {
    pub extent: f32,
    pub fade: f32,
}

/// Today's floor: the fade from the old walls, [`FADE_BEYOND`] long.
pub const FLOOR: FloorShape = FloorShape { extent: 1.0, fade: FADE_BEYOND };
/// The pad's bounds: a small patch round the piano and the candles … well past the old walls;
/// an almost hard edge … a very long gentle fade.
pub const EXTENT: (f32, f32) = (0.25, 2.4);
pub const FADE: (f32, f32) = (0.03, 2.2);
/// The pad's place for today's floor (the default).
pub const FLOOR_PAD: (f32, f32) = (0.5, 0.5);

/// Piecewise linear through (0, lo), (`knee`, mid), (1, hi).
fn knee(t: f32, lo: f32, mid: f32, hi: f32, knee: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    if t <= knee { lo + (mid - lo) * t / knee } else { mid + (hi - mid) * (t - knee) / (1.0 - knee) }
}

impl FloorShape {
    /// The floor pad's puck (across: extent, up: fade length) as a shape; the default place
    /// is exactly today's floor.
    pub fn from_pad((x, y): (f32, f32)) -> FloorShape {
        FloorShape { extent: knee(x, EXTENT.0, FLOOR.extent, EXTENT.1, FLOOR_PAD.0), fade: knee(y, FADE.0, FLOOR.fade, FADE.1, FLOOR_PAD.1) }
    }
}

/// How much of the floor of shape `f` shows at (`x`, `z`) (as [`floor_fade`]).
pub fn floor_fade_of(r: &super::camera::Room, f: FloorShape, x: f32, z: f32) -> f32 {
    let (hd, zc) = (0.5 * (r.z1 - r.z0), 0.5 * (r.z0 + r.z1));
    let u = ((x.abs() - r.half_w * f.extent) / r.half_w).max(0.0);
    let v = (((z - zc).abs() - hd * f.extent) / hd).max(0.0);
    let d = (u * u + v * v).sqrt();
    let t = (d / f.fade.max(1e-4)).clamp(0.0, 1.0);
    1.0 - t * t * (3.0 - 2.0 * t)
}

/// The floor's extent: x `x0 … x1`, z `z0 … z1` (out to where the fade ends at the floor
/// pad's widest and longest: the planks are made once, for every shape).
pub fn floor_extent(r: &super::camera::Room) -> (f32, f32, f32, f32) {
    let (hd, zc) = (0.5 * (r.z1 - r.z0), 0.5 * (r.z0 + r.z1));
    let k = EXTENT.1 + FADE.1;
    (-r.half_w * k, r.half_w * k, zc - hd * k, zc + hd * k)
}

/// The floor's lines: the planks out to where the widest fade ends.
pub fn floor(r: &super::camera::Room) -> Vec<Seg> {
    let (x0, x1, z0, z1) = floor_extent(r);
    let widest = FloorShape { extent: EXTENT.1, fade: FADE.1 };
    let shows = |p: [f32; 3]| floor_fade_of(r, widest, p[0], p[2]) > 0.0;
    planks(x0, x1, z0, z1)
        .into_iter()
        .filter(|s| shows(s.a) || shows(s.b) || shows([0.5 * (s.a[0] + s.b[0]), 0.0, 0.5 * (s.a[2] + s.b[2])]))
        .collect()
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

/// A rectangle in the plane z = `z`, from (x0, y0) to (x1, y1).
fn rect_z(out: &mut Vec<Seg>, z: f32, x0: f32, x1: f32, y0: f32, y1: f32, kind: Kind) {
    let c = [[x0, y0, z], [x1, y0, z], [x1, y1, z], [x0, y1, z]];
    for i in 0..4 {
        line(out, c[i], c[(i + 1) % 4], kind);
    }
}

// ---- the piano ----------------------------------------------------------------------------

/// The case's half width, back, upper front and top.
const HALF_W: f32 = 0.75;
const BACK: f32 = -0.30;
const UPPER_FRONT: f32 = 0.06;
const TOP: f32 = 1.22;
/// The arms' (cheeks') inner edge.
const ARM_IN: f32 = BOARD_W / 2.0;
/// The candlesticks stand on the floor: their places at first (x, z: either side in front of
/// the piano's feet, about half a metre out), the wick tips' height.
pub const CANDLES_AT: [[f32; 2]; 2] = [[-0.95, 0.72], [0.95, 0.72]];
pub const WICK_TOP: f32 = 0.035 + 0.30 - 0.022;
/// A candlestick's reach about its upright (for picking and keeping it off the piano).
pub const CANDLE_R: f32 = 0.055;
/// The sketch's footprint on the floor (x half width, z back, z front), with the pedals and the
/// toe blocks; candles keep [`CANDLE_R`] and a little more out of it.
const FOOTPRINT: (f32, f32, f32) = (HALF_W, BACK, 0.33);

/// The footprint of the piano `m` (see [`FOOTPRINT`]; the upright's with its toe blocks).
pub fn footprint(m: Model) -> (f32, f32, f32) {
    if m.is_upright() { super::upright::FOOTPRINT } else { FOOTPRINT }
}
const CANDLE_GAP: f32 = 0.03;

/// The two wick tips for candles at `at` (x, z).
pub fn wicks(at: [[f32; 2]; 2]) -> [[f32; 3]; 2] {
    at.map(|[x, z]| [x, WICK_TOP, z])
}

/// A candle's place `p` (x, z) kept off the piano of footprint `fp` (see [`footprint`]; out by
/// the nearest side) and on the lit floor of shape `f` (inside where its fade begins, less a
/// margin).
pub fn candle_kept(r: &super::camera::Room, f: FloorShape, fp: (f32, f32, f32), p: [f32; 2]) -> [f32; 2] {
    let (hd, zc) = (0.5 * (r.z1 - r.z0), 0.5 * (r.z0 + r.z1));
    let m = CANDLE_R + 0.05;
    let (ax, az) = ((r.half_w * f.extent - m).max(1.0), (hd * f.extent - m).max(1.0));
    let mut q = [p[0].clamp(-ax, ax), p[1].clamp(zc - az, zc + az)];
    let (hx, back, front) = fp;
    let g = CANDLE_R + CANDLE_GAP;
    let (hx, back, front) = (hx + g, back - g, front + g);
    if q[0].abs() < hx && q[1] > back && q[1] < front {
        let outs = [(hx - q[0].abs(), 0), (q[1] - back, 1), (front - q[1], 2)];
        let (_, side) = outs.into_iter().min_by(|a, b| a.0.total_cmp(&b.0)).unwrap_or((0.0, 2));
        match side {
            0 => q[0] = hx.copysign(q[0]),
            1 => q[1] = back,
            _ => q[1] = front,
        }
    }
    q
}

/// The candle (0 left, 1 right) the ray from `o` along `d` meets, and how far along.
pub fn pick_candle(at: [[f32; 2]; 2], o: [f32; 3], d: [f32; 3]) -> Option<(usize, f32)> {
    (0..2)
        .filter_map(|i| {
            let [x, z] = at[i];
            hit_box(o, d, [x - CANDLE_R, 0.0, z - CANDLE_R], [x + CANDLE_R, WICK_TOP + 0.06, z + CANDLE_R]).map(|t| (i, t))
        })
        .min_by(|a, b| a.1.total_cmp(&b.1))
}

/// Where the ray from `o` along `d` meets the floor (x, z), if it goes down to it.
pub fn floor_hit(o: [f32; 3], d: [f32; 3]) -> Option<[f32; 2]> {
    (d[1] < -1e-4 && o[1] > 0.0).then(|| {
        let t = -o[1] / d[1];
        [o[0] + d[0] * t, o[2] + d[2] * t]
    })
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

/// A candlestick standing on the floor about the origin: a foot, a stem with a knop, a drip
/// pan, a cup, and its candle; its vertices tagged `tag` (the shader moves it to its place).
fn candlestick(s: &mut Solids, tag: f32) {
    let first = s.vertices.len();
    let (x, z, y) = (0.0, 0.0, 0.0);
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
    for v in &mut s.vertices[first..] {
        v.key = tag;
    }
}

/// The keys (white ones with a lip over their fronts, black ones with chamfered fronts) and the
/// felt strip behind them: the same in every model.
fn keys(s: &mut Solids) {
    for k in 0..KEYS as u8 {
        let p = LOWEST + k;
        let (lo, hi) = key_box(p);
        let key = f32::from(k);
        if is_black(p) {
            // The top stops short of the front; the front falls back to it.
            let (c, t) = (0.009, 0.004);
            let corners = [
                [lo[0], lo[1], lo[2]],
                [hi[0], lo[1], lo[2]],
                [lo[0] + t * 0.3, hi[1], lo[2]],
                [hi[0] - t * 0.3, hi[1], lo[2]],
                [lo[0], lo[1], hi[2]],
                [hi[0], lo[1], hi[2]],
                [lo[0] + t * 0.3, hi[1], hi[2] - c],
                [hi[0] - t * 0.3, hi[1], hi[2] - c],
            ];
            super::upright::hexa_solid(s, corners, Mat::Ebony, key);
        } else {
            s.cuboid(lo, hi, Mat::Ivory, key);
            // The lip: the top a hair proud of the front.
            s.cuboid([lo[0], hi[1] - 0.0032, hi[2] - 0.001], [hi[0], hi[1], hi[2] + 0.0012], Mat::Ivory, key);
        }
    }
    // The felt strip along the back of the keys.
    s.cuboid([-ARM_IN, KEY_TOP - 0.004, KEY_BACK - 0.006], [ARM_IN, KEY_TOP + 0.005, KEY_BACK], Mat::Felt, -1.0);
}

/// Everything the room draws, built once: the solids and the lines, and which runs of them are
/// whose (index ranges into `solids.indices`, instance ranges into `segs`).
pub struct Built {
    pub solids: Solids,
    pub segs: Vec<Seg>,
    /// The sketch's occluders and pedals; the upright's case, hardware and pedals; the keys and
    /// the felt (every model); the candlesticks (last).
    pub sketch: std::ops::Range<u32>,
    pub upright: std::ops::Range<u32>,
    pub keys: std::ops::Range<u32>,
    pub candles: std::ops::Range<u32>,
    /// The floor's lines, the sketch's, the upright's (drawn in `lines` only).
    pub floor_lines: std::ops::Range<u32>,
    pub sketch_lines: std::ops::Range<u32>,
    pub upright_lines: std::ops::Range<u32>,
}

impl Built {
    /// The solids' index ranges `m` draws (its piano, the keys), the candlesticks apart.
    pub fn solid_ranges(&self, m: Model) -> [std::ops::Range<u32>; 2] {
        [if m.is_upright() { self.upright.clone() } else { self.sketch.clone() }, self.keys.clone()]
    }

    /// The lines' instance ranges `m` draws (the floor's, then its piano's: none in `real`).
    pub fn line_ranges(&self, m: Model) -> [std::ops::Range<u32>; 2] {
        let piano = match m {
            Model::Sketch => self.sketch_lines.clone(),
            Model::Lines => self.upright_lines.clone(),
            Model::Real => self.upright_lines.start..self.upright_lines.start,
        };
        [self.floor_lines.clone(), piano]
    }
}

/// Builds it all.
pub fn build() -> Built {
    let mut s = Solids::default();
    let at = |s: &Solids| s.indices.len() as u32;
    occluders(&mut s);
    for (i, x) in PEDAL_X.into_iter().enumerate() {
        s.cuboid([x - 0.013, 0.05, 0.03], [x + 0.013, 0.062, 0.14], Mat::Brass, (KEYS + i) as f32);
    }
    let sketch = 0..at(&s);
    let mut up_lines = Vec::new();
    super::upright::build(&mut s, &mut up_lines);
    let upright = sketch.end..at(&s);
    keys(&mut s);
    let keys = upright.end..at(&s);
    s.candles_at = s.indices.len();
    candlestick(&mut s, -2.0);
    candlestick(&mut s, -3.0);
    let candles = keys.end..at(&s);
    let mut segs = floor(&super::camera::ROOM);
    let floor_lines = 0..segs.len() as u32;
    segs.extend(piano_lines());
    let sketch_lines = floor_lines.end..segs.len() as u32;
    segs.extend(up_lines);
    let upright_lines = sketch_lines.end..segs.len() as u32;
    Built { solids: s, segs, sketch, upright, keys, candles, floor_lines, sketch_lines, upright_lines }
}

/// Every solid (both pianos', the keys, the candlesticks: see [`build`]).
#[cfg(test)]
pub fn solids() -> Solids {
    build().solids
}

/// Every line: the floor's and both pianos'.
#[cfg(test)]
pub fn lines() -> Vec<Seg> {
    build().segs
}
