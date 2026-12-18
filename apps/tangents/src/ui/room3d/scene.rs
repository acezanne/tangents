//! The piano room's geometry, built in code once (metres, y up, the floor at 0; the piano's
//! keys face +z, toward the eye on arrival). There are no walls: an open floor in dark space.
//!
//! - **lines** (glowing wireframe): the floor's old heavy planks ([`planks`]: long boards of
//!   varying widths, staggered end joints, a few nail ticks) running on past where the room's
//!   walls once stood and fading out there ([`floor_fade`]), and the upright's feature edges;
//! - **solids**: the upright's case (lit wood, or the room's own colour so lines behind it are
//!   hidden, or a mix: the piano's two sliders, see `room.wgsl`), the 88 keys (ivory and ebony,
//!   each tagged with its key so it dips when played), the felt strip behind them, the pedals
//!   (brass, tagged); last the two candlesticks (brass) and their candles (wax), from
//!   [`Solids::candles_at`] on (left out when the candles are hidden). They stand on the floor
//!   and can be moved: each is built about the origin, its vertices tagged (key −2 the left,
//!   −3 the right), and the shader sets it where its flame is. First, a quad over the floor
//!   that carries the piano's shadows (and their hatching).
//!
//! The upright is built in [`super::upright`] (1.51 m wide, 0.61 m deep, 1.25 m tall, the keys'
//! tops at 0.74 m); [`build`] makes it all once, with the ranges drawn.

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
    /// A spoke of the roll mechanism's spool or wheel `0` (the supply's) or `1` (the take-up's):
    /// it turns with them (see `vs_line`).
    Spoke(u8),
    /// The metronome on the floor: its case (`false`, moved to its place) and its pendulum
    /// (`true`, swinging too; see `vs_line`).
    Metronome(bool),
}

impl Kind {
    /// The line's strength (its glow's and core's).
    pub fn strength(self) -> f32 {
        match self {
            Kind::Plank => 0.09,
            Kind::Nail => 0.07,
            Kind::Piano => 0.55,
            Kind::Fine => 0.2,
            Kind::Spoke(_) => 0.35,
            Kind::Metronome(_) => 0.5,
        }
    }

    /// Its tag for the shader (0 the floor, 1 the piano, 2 its fine details, 3 and 4 the
    /// spokes turning with the supply spool and the take-up spool, 5 the metronome's case, 6
    /// its pendulum).
    pub fn tag(self) -> f32 {
        match self {
            Kind::Plank | Kind::Nail => 0.0,
            Kind::Piano => 1.0,
            Kind::Fine => 2.0,
            Kind::Spoke(i) => 3.0 + f32::from(i.min(1)),
            Kind::Metronome(arm) => if arm { 6.0 } else { 5.0 },
        }
    }

    /// What the shader gets: the strength, plus ten times the tag.
    pub fn code(self) -> f32 {
        self.strength() + 10.0 * self.tag()
    }
}

/// What a solid is made of.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Mat {
    Ivory = 1,
    Ebony = 2,
    Brass = 3,
    Wax = 4,
    Felt = 5,
    /// The upright's case (lit wood as far as the textures slider goes, else the room's
    /// colour), its grain along x, y or z.
    WoodX = 6,
    WoodY = 7,
    WoodZ = 8,
    /// Its brass strips and pedal plate (brass by the textures slider).
    Hardware = 9,
    /// The plate's cut-out scrollwork (dark by the textures slider).
    Opening = 10,
    /// The floor round the piano: its contact and cast shadows (see `floor_shade` in the shader).
    Shadow = 11,
    /// The roll mechanism's (see [`super::mechanism`]): its spool box (dark wood), its spools'
    /// flanges and the drive's wheels (turning), the paper wound on a spool, the paper's run
    /// (with its perforations), the tracker bar (brass, its holes). The paper is lit in every mix
    /// of the piano's sliders; the rest goes with the textures as the case does.
    Recess = 12,
    Spool = 13,
    PaperRoll = 14,
    Paper = 15,
    Tracker = 16,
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

/// The lines' bytes for the GPU (a, b, code: see [`Kind::code`]).
pub fn seg_bytes(segs: &[Seg]) -> Vec<u8> {
    segs.iter().flat_map(|s| s.a.into_iter().chain(s.b).chain([s.kind.code()])).flat_map(f32::to_le_bytes).collect()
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

// ---- the piano ----------------------------------------------------------------------------

/// The candlesticks stand on the floor: their places at first (x, z: either side in front of
/// the piano's feet, about half a metre out), the wick tips' height.
pub const CANDLES_AT: [[f32; 2]; 2] = [[-0.95, 0.72], [0.95, 0.72]];
pub const WICK_TOP: f32 = 0.035 + 0.30 - 0.022;
/// A candlestick's reach about its upright (for picking and keeping it off the piano).
pub const CANDLE_R: f32 = 0.055;
/// The piano's footprint on the floor (x half width, z back, z front; see
/// [`super::upright::FOOTPRINT`]); candles keep [`CANDLE_R`] and a little more out of it.
pub use super::upright::FOOTPRINT;
const CANDLE_GAP: f32 = 0.03;

/// The two wick tips for candles at `at` (x, z).
pub fn wicks(at: [[f32; 2]; 2]) -> [[f32; 3]; 2] {
    at.map(|[x, z]| [x, WICK_TOP, z])
}

/// A candle's place `p` (x, z) kept off the piano (its [`FOOTPRINT`]; out by the nearest side) and on the lit floor of shape `f` (inside where its fade begins, less a
/// margin).
pub fn candle_kept(r: &super::camera::Room, f: FloorShape, p: [f32; 2]) -> [f32; 2] {
    kept(r, f, p, CANDLE_R)
}

/// A thing `reach` about its upright standing at `p` (x, z), kept off the piano and on the lit
/// floor (as a candle is).
pub fn kept(r: &super::camera::Room, f: FloorShape, p: [f32; 2], reach: f32) -> [f32; 2] {
    let (hd, zc) = (0.5 * (r.z1 - r.z0), 0.5 * (r.z0 + r.z1));
    let m = reach + 0.05;
    let (ax, az) = ((r.half_w * f.extent - m).max(1.0), (hd * f.extent - m).max(1.0));
    let mut q = [p[0].clamp(-ax, ax), p[1].clamp(zc - az, zc + az)];
    let (hx, back, front) = FOOTPRINT;
    let g = reach + CANDLE_GAP;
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

/// The metronome: a classic pyramid of wood on a plinth, its pendulum (a brass rod and a
/// sliding weight) hung from a pivot low on its front face, swinging across it. Its case's
/// vertices tagged −4 (moved to its place), its pendulum's −5 (swung about [`PIVOT`], then
/// moved; see `vs_solid`); its lines likewise ([`Kind::Metronome`]).
pub const METRONOME_W: f32 = 0.065;
pub const METRONOME_D: f32 = 0.055;
pub const METRONOME_H: f32 = 0.245;
/// The pendulum's pivot (y, z) about the metronome's foot.
pub const PIVOT: [f32; 2] = [0.06, 0.05];

fn metronome(s: &mut Solids, l: &mut Vec<Seg>) {
    use super::upright::{HEXA_EDGES, hexa_solid};
    let (w, d, h) = (METRONOME_W, METRONOME_D, METRONOME_H);
    let plinth = 0.02;
    // The plinth, then the pyramid on it (its sides leaning in to a small flat top).
    let pl: [[f32; 3]; 8] = std::array::from_fn(|i| {
        let (x, y, z) = (i & 1 == 1, i & 2 == 2, i & 4 == 4);
        [if x { w } else { -w }, if y { plinth } else { 0.0 }, if z { d } else { -d }]
    });
    let (bw, bd, tw, td) = (w - 0.006, d - 0.006, 0.016, 0.013);
    let py: [[f32; 3]; 8] = std::array::from_fn(|i| {
        let (x, y, z) = (i & 1 == 1, i & 2 == 2, i & 4 == 4);
        let (hw, hd) = if y { (tw, td) } else { (bw, bd) };
        [if x { hw } else { -hw }, if y { h } else { plinth }, if z { hd } else { -hd }]
    });
    hexa_solid(s, pl, Mat::WoodX, -4.0);
    hexa_solid(s, py, Mat::WoodY, -4.0);
    for c in [pl, py] {
        l.extend(HEXA_EDGES.iter().map(|&(a, b)| Seg { a: c[a], b: c[b], kind: Kind::Metronome(false) }));
    }
    // The pendulum: a rod up from the pivot, its weight two thirds up; a small boss at the pivot
    // on the case.
    let [py0, pz] = PIVOT;
    let top = h - 0.02;
    s.cuboid([-0.0018, py0 - 0.01, pz - 0.002], [0.0018, top, pz + 0.0016], Mat::Hardware, -5.0);
    let wy = py0 + 0.62 * (top - py0);
    s.cuboid([-0.011, wy, pz - 0.006], [0.011, wy + 0.018, pz + 0.006], Mat::Hardware, -5.0);
    s.cuboid([-0.006, py0 - 0.006, pz - 0.006], [0.006, py0 + 0.006, pz - 0.001], Mat::Hardware, -4.0);
    let arm = |a: [f32; 3], b: [f32; 3]| Seg { a, b, kind: Kind::Metronome(true) };
    l.push(arm([0.0, py0 - 0.01, pz + 0.002], [0.0, top, pz + 0.002]));
    let (x0, x1, y0, y1, z) = (-0.011, 0.011, wy, wy + 0.018, pz + 0.0065);
    l.extend([arm([x0, y0, z], [x1, y0, z]), arm([x1, y0, z], [x1, y1, z]), arm([x1, y1, z], [x0, y1, z]), arm([x0, y1, z], [x0, y0, z])]);
}

/// Whether the ray from `o` along `d` meets the metronome standing at `at` (x, z), and how far
/// along.
pub fn pick_metronome(at: [f32; 2], o: [f32; 3], d: [f32; 3]) -> Option<f32> {
    let [x, z] = at;
    hit_box(o, d, [x - METRONOME_W, 0.0, z - METRONOME_D], [x + METRONOME_W, METRONOME_H, z + METRONOME_D + 0.01])
}

/// The metronome's reach about its upright (to keep it off the piano).
pub const METRONOME_R: f32 = 0.085;

/// Where the ray from `o` along `d` meets the floor (x, z), if it goes down to it.
pub fn floor_hit(o: [f32; 3], d: [f32; 3]) -> Option<[f32; 2]> {
    (d[1] < -1e-4 && o[1] > 0.0).then(|| {
        let t = -o[1] / d[1];
        [o[0] + d[0] * t, o[2] + d[2] * t]
    })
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
    let f = super::holo::FELT;
    s.cuboid([-BOARD_W / 2.0, f[0], f[2]], [BOARD_W / 2.0, f[1], f[3]], Mat::Felt, -1.0);
}

/// Everything the room draws, built once: the solids and the lines, and which runs of them are
/// whose (index ranges into `solids.indices`, instance ranges into `segs`).
pub struct Built {
    pub solids: Solids,
    pub segs: Vec<Seg>,
    /// The floor's shading quad (its shadows and hatching), the upright's case, hardware and
    /// pedals, the keys and the felt, the candlesticks (last).
    pub shade: std::ops::Range<u32>,
    pub upright: std::ops::Range<u32>,
    pub keys: std::ops::Range<u32>,
    pub candles: std::ops::Range<u32>,
    /// The metronome's solids and lines.
    pub metronome: std::ops::Range<u32>,
    pub metronome_lines: std::ops::Range<u32>,
    /// The floor's lines, the upright's.
    pub floor_lines: std::ops::Range<u32>,
    pub upright_lines: std::ops::Range<u32>,
    /// The upper panel, plain (the roll mod off), or cut open round the roll mechanism: their
    /// solids and lines.
    pub panel: std::ops::Range<u32>,
    pub mech: std::ops::Range<u32>,
    pub panel_lines: std::ops::Range<u32>,
    pub mech_lines: std::ops::Range<u32>,
}

/// Builds it all.
pub fn build() -> Built {
    let mut s = Solids::default();
    let at = |s: &Solids| s.indices.len() as u32;
    super::upright::floor_quad(&mut s);
    let shade = 0..at(&s);
    let mut up_lines = Vec::new();
    super::upright::build(&mut s, &mut up_lines);
    let upright = shade.end..at(&s);
    let mut panel_lines = Vec::new();
    super::upright::upper_panel(&mut s, &mut panel_lines);
    let panel = upright.end..at(&s);
    let mut mech_lines = Vec::new();
    super::mechanism::build(&mut s, &mut mech_lines);
    let mech = panel.end..at(&s);
    keys(&mut s);
    let keys = mech.end..at(&s);
    let mut met_lines = Vec::new();
    metronome(&mut s, &mut met_lines);
    let metronome = keys.end..at(&s);
    s.candles_at = s.indices.len();
    candlestick(&mut s, -2.0);
    candlestick(&mut s, -3.0);
    let candles = metronome.end..at(&s);
    let mut segs = floor(&super::camera::ROOM);
    let floor_lines = 0..segs.len() as u32;
    segs.extend(up_lines);
    let upright_lines = floor_lines.end..segs.len() as u32;
    segs.extend(panel_lines);
    let panel_lines = upright_lines.end..segs.len() as u32;
    segs.extend(mech_lines);
    let mech_lines = panel_lines.end..segs.len() as u32;
    segs.extend(met_lines);
    let metronome_lines = mech_lines.end..segs.len() as u32;
    Built { solids: s, segs, shade, upright, keys, candles, metronome, metronome_lines, floor_lines, upright_lines, panel, mech, panel_lines, mech_lines }
}

/// Every solid (the piano's, the keys, the candlesticks: see [`build`]).
#[cfg(test)]
pub fn solids() -> Solids {
    build().solids
}

/// Every line: the floor's and the piano's.
#[cfg(test)]
pub fn lines() -> Vec<Seg> {
    build().segs
}
