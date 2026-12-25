//! What the bug's chrome reflects: a picture of the project's content, never shown itself. The
//! shapes, the notes and the drum hits as glowing marks on black in their own colours, on two
//! wide sheets hung about the bug, one before it and one behind, as the app shows them: across,
//! the arrangement; the shapes over the notes over the drum hits. Between the sheets there is
//! nothing, so the marks read as things mirrored and not as a pattern the bug wears. Rows run
//! over all heights, columns once round; how the whole hangs (tilted, off the bug's own axis)
//! and the dim studio under it are the shader's (`bug.wgsl`).
//!
//! Drawn on the CPU with its smaller levels, so far or steep reflections stay calm. Made only
//! when the marks change: see `app::bug`.

use std::hash::{DefaultHasher, Hash, Hasher};

pub const WIDTH: usize = 512;
pub const HEIGHT: usize = 256;
/// The levels kept: down to 16 × 8.
pub const LEVELS: usize = 6;

/// Where each kind lies, of the height, from the top.
const SHAPES: [f32; 2] = [0.20, 0.40];
const NOTES: [f32; 2] = [0.45, 0.58];
const HITS: [f32; 2] = [0.65, 0.76];
/// The sheets, and how much of the width between two middles each takes.
const SHEETS: usize = 2;
const WIDE: f32 = 0.76;
/// The marks' cores (pixels from the middle), and their glow's reach and strength.
const CORE: f32 = 1.5;
const GLOW: f32 = 4.5;
const GLOW_K: f32 = 0.2;
/// Two hits of a row nearer than this are one mark.
const NEAR: f32 = 5.0;

/// A mark's place: across the arrangement and up its kind's band, 0 … 1; its colour, linear.
type At = [f32; 2];
type Ink = [f32; 3];

/// The marks to draw.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Marks {
    /// Lines through points.
    pub shapes: Vec<(Vec<At>, Ink)>,
    /// From, to and the height.
    pub notes: Vec<(f32, f32, f32, Ink)>,
    pub hits: Vec<(At, Ink)>,
}

impl Marks {
    /// The same for the same marks.
    pub fn id(&self) -> u64 {
        let mut h = DefaultHasher::new();
        let mut put = |v: &[f32]| v.iter().for_each(|x| x.to_bits().hash(&mut h));
        for (line, ink) in &self.shapes {
            put(&[line.len() as f32]);
            line.iter().for_each(|p| put(p));
            put(ink);
        }
        for (a, b, y, ink) in &self.notes {
            put(&[*a, *b, *y]);
            put(ink);
        }
        for (at, ink) in &self.hits {
            put(at);
            put(ink);
        }
        (self.shapes.len(), self.notes.len(), self.hits.len()).hash(&mut h);
        h.finish()
    }
}

/// The picture: its levels, largest first, RGBA (sRGB encoded).
#[derive(Debug)]
pub struct Picture {
    pub id: u64,
    pub levels: Vec<Vec<u8>>,
}

struct Page(Vec<Ink>);

impl Page {
    /// A glowing line from `a` to `b` (pixels), the brighter of it and what is there; round the
    /// sides.
    fn line(&mut self, a: At, b: At, ink: Ink) {
        let reach = GLOW * 2.2;
        let rows = ((a[1].min(b[1]) - reach).floor().max(0.0) as usize)..=((a[1].max(b[1]) + reach).ceil() as usize).min(HEIGHT - 1);
        let (left, right) = ((a[0].min(b[0]) - reach).floor() as i64, (a[0].max(b[0]) + reach).ceil() as i64);
        let d = [b[0] - a[0], b[1] - a[1]];
        let long = (d[0] * d[0] + d[1] * d[1]).max(1e-6);
        for y in rows {
            for x in left..=right {
                let p = [x as f32 + 0.5 - a[0], y as f32 + 0.5 - a[1]];
                let t = ((p[0] * d[0] + p[1] * d[1]) / long).clamp(0.0, 1.0);
                let off = (p[0] - d[0] * t).powi(2) + (p[1] - d[1] * t).powi(2);
                let k = (-(off / (CORE * CORE)).powi(2)).exp().max(GLOW_K * (-off / (GLOW * GLOW)).exp());
                let at = &mut self.0[y * WIDTH + x.rem_euclid(WIDTH as i64) as usize];
                for (v, c) in at.iter_mut().zip(ink) {
                    *v = v.max(c * k);
                }
            }
        }
    }
}

/// `y` (0 low … 1 high) in `band`, pixels.
fn row(band: [f32; 2], y: f32) -> f32 {
    (band[1] + (band[0] - band[1]) * y.clamp(0.0, 1.0)) * HEIGHT as f32
}

/// Draws `marks`.
pub fn draw(marks: &Marks) -> Picture {
    let mut page = Page(vec![[0.0; 3]; WIDTH * HEIGHT]);
    let share = WIDTH as f32 / SHEETS as f32;
    for k in 0..SHEETS {
        let x = |t: f32| (k as f32 + 0.5 + WIDE * (t.clamp(0.0, 1.0) - 0.5)) * share;
        for (line, ink) in &marks.shapes {
            let at: Vec<At> = line.iter().map(|p| [x(p[0]), row(SHAPES, p[1])]).collect();
            at.windows(2).for_each(|w| page.line(w[0], w[1], *ink));
        }
        for (a, b, y, ink) in &marks.notes {
            let y = row(NOTES, *y);
            page.line([x(*a) + CORE, y], [(x(*b) - CORE).max(x(*a) + CORE), y], *ink);
        }
        let mut seen = std::collections::HashSet::new();
        for (at, ink) in &marks.hits {
            let (x, y) = (x(at[0]), row(HITS, at[1]));
            if seen.insert(((x / NEAR) as i32, y as i32)) {
                // A short upright stroke: a dot from below, where the picture is squeezed across.
                page.line([x, y - 1.5], [x, y + 1.5], *ink);
            }
        }
    }
    Picture { id: marks.id(), levels: levels(page.0) }
}

/// The page and its halves, encoded.
fn levels(mut page: Vec<Ink>) -> Vec<Vec<u8>> {
    let (mut w, mut h) = (WIDTH, HEIGHT);
    let mut out = Vec::with_capacity(LEVELS);
    loop {
        out.push(page.iter().flat_map(|c| [encode(c[0]), encode(c[1]), encode(c[2]), 255]).collect());
        if out.len() == LEVELS {
            return out;
        }
        let (hw, hh) = (w / 2, h / 2);
        page = (0..hw * hh)
            .map(|i| {
                let at = 2 * (i / hw) * w + 2 * (i % hw);
                std::array::from_fn(|c| 0.25 * (page[at][c] + page[at + 1][c] + page[at + w][c] + page[at + w + 1][c]))
            })
            .collect();
        (w, h) = (hw, hh);
    }
}

/// A linear value as an sRGB byte.
fn encode(v: f32) -> u8 {
    let v = v.clamp(0.0, 1.0);
    let s = if v <= 0.003_130_8 { v * 12.92 } else { 1.055 * v.powf(1.0 / 2.4) - 0.055 };
    (s * 255.0 + 0.5) as u8
}
