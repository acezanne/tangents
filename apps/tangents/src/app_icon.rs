//! The app icon, drawn from the welcome wordmark's own line (`ui::wordmark`): a square excerpt
//! of its "ng" (the n's last arch and the g's bowl in pink and lilac, the g's descender sweeping
//! down and out, the next upstroke in cyan) as a neon tube with a white-hot core, a few glints
//! where it crosses and turns, on a deep-space ground lit by it, with faint grid lines. No
//! picture and no font: the wordmark's strokes and inks, and a little arithmetic.
//!
//! Each size is drawn for itself rather than shrunk from the largest: the smaller the icon, the
//! thicker the tube in proportion, the closer the crop and the simpler the glow, so the mark
//! still reads at 16 pixels.
//!
//! Regenerate (writes `assets/icon.png`, the 1024 master; `assets/tangents.icns`, through macOS's
//! `iconutil`; `assets/tangents.ico`; `assets/icon-window.png`, the window's icon):
//!
//! ```text
//! cargo test --release --offline -p tangents -- --ignored make_app_icon
//! ```
//!
//! `TANGENTS_ICON_PREVIEW=<folder>` also writes every size there and a contact sheet, with
//! `<folder>/old.png` (when there) beside the new one.

use crate::ui::wordmark::{self, Pt};
use image::{Rgba, RgbaImage};
use std::path::Path;

/// Linear RGB.
type Rgb = [f32; 3];

/// Where the excerpt's colour runs from and to along the line (design units): the n's last
/// arch, then the e after the upstroke.
const INK_FROM: Pt = (500.0, 105.0);
const INK_TO: Pt = (760.0, 126.0);
/// The inks there (positions on the wordmark's cycle): pink, through lilac, violet and
/// periwinkle, to cyan.
const CYCLE_FROM: f32 = 0.86;
const CYCLE_TO: f32 = 0.02;

#[derive(Clone, Copy, PartialEq, Debug)]
enum Shape {
    /// macOS: a rounded square on the 824 of 1024 grid, with its shadow.
    Mac,
    /// Windows and the window: a rounded square to the edges.
    Full,
}

fn lin(c: f32) -> f32 {
    if c <= 0.04045 { c / 12.92 } else { ((c + 0.055) / 1.055).powf(2.4) }
}

fn srgb(c: f32) -> f32 {
    let c = c.clamp(0.0, 1.0);
    if c <= 0.003_130_8 { c * 12.92 } else { 1.055 * c.powf(1.0 / 2.4) - 0.055 }
}

fn hex(r: u8, g: u8, b: u8) -> Rgb {
    [lin(r as f32 / 255.0), lin(g as f32 / 255.0), lin(b as f32 / 255.0)]
}

fn ink(t: f32) -> Rgb {
    let c = wordmark::ink(CYCLE_FROM + (CYCLE_TO - CYCLE_FROM) * t.clamp(0.0, 1.0));
    [lin(c.r), lin(c.g), lin(c.b)]
}

fn mix(a: Rgb, b: Rgb, t: f32) -> Rgb {
    [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t, a[2] + (b[2] - a[2]) * t]
}

fn smoothstep(a: f32, b: f32, x: f32) -> f32 {
    let t = ((x - a) / (b - a)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// A value for content `side` (pixels), between the table's (side, value) rows on a log scale.
fn by_side(side: f32, table: &[(f32, f32)]) -> f32 {
    let x = side.max(1.0).ln();
    let first = table[0];
    if x <= first.0.ln() {
        return first.1;
    }
    for w in table.windows(2) {
        let (a, b) = (w[0], w[1]);
        if x <= b.0.ln() {
            let t = (x - a.0.ln()) / (b.0.ln() - a.0.ln());
            return a.1 + (b.1 - a.1) * t;
        }
    }
    table[table.len() - 1].1
}

/// How one size is drawn, in its final pixels.
struct Look {
    /// The excerpt: centre and side (design units).
    centre: Pt,
    span: f32,
    /// The white-hot core's and the coloured tube's widths.
    core: f32,
    tube: f32,
    /// How white-hot the core is (small sizes keep their colour).
    hot: f32,
    /// How far apart the inks run (1: as along the line).
    contrast: f32,
    /// How many glints (the brightest first).
    glints: usize,
    /// Glow layers: (deviation, gain).
    glow: Vec<(f32, f32)>,
    /// The light pool on the ground: (deviation, gain).
    pool: (f32, f32),
    /// Grid strength (0: none) and cells across.
    grid: f32,
    cells: f32,
    /// A glint's reach.
    glint: f32,
}

impl Look {
    /// For content `side` pixels across.
    fn for_side(side: f32) -> Look {
        let core = by_side(side, &[(12.0, 0.85), (26.0, 1.2), (52.0, 1.9), (105.0, 2.7), (210.0, 3.6), (420.0, 5.0), (824.0, 7.2)]);
        let small = side < 40.0;
        // Closer in as the icon shrinks: two or three bold curves.
        let span = by_side(side, &[(12.0, 140.0), (26.0, 170.0), (52.0, 215.0), (105.0, 250.0), (824.0, 280.0)]);
        let centre = (
            by_side(side, &[(12.0, 588.0), (26.0, 593.0), (52.0, 596.0), (105.0, 596.0), (824.0, 597.0)]),
            by_side(side, &[(12.0, 226.0), (26.0, 210.0), (52.0, 196.0), (105.0, 188.0), (824.0, 176.0)]),
        );
        let glow = if small {
            vec![(0.8_f32.max(side * 0.04), 0.35)]
        } else {
            vec![((side * 0.010).max(1.1), 0.9), ((side * 0.028).max(2.2), 0.3), ((side * 0.07).max(4.0), 0.08)]
        };
        Look {
            centre,
            span,
            core,
            tube: core * if small { 1.5 } else { 2.3 },
            hot: by_side(side, &[(12.0, 0.5), (26.0, 1.0), (52.0, 1.9), (105.0, 2.6)]),
            glints: if small { 1 } else { 3 },
            contrast: by_side(side, &[(12.0, 2.4), (26.0, 2.0), (52.0, 1.5), (105.0, 1.2), (210.0, 1.1)]),
            glow,
            pool: (side * 0.14, if small { 0.02 } else { 0.03 }),
            grid: smoothstep(60.0, 200.0, side),
            cells: 7.0,
            glint: by_side(side, &[(12.0, 2.6), (26.0, 4.6), (52.0, 8.0), (105.0, 14.0), (210.0, 26.0), (420.0, 48.0), (824.0, 92.0)]),
        }
    }
}

/// The line in the excerpt: flattened points with their place along the colour run (0 to 1).
fn line() -> Vec<(Pt, f32)> {
    let s = &wordmark::rest()[2];
    let mut along = vec![0.0];
    for w in s.windows(2) {
        let d = ((w[1].0 - w[0].0).powi(2) + (w[1].1 - w[0].1).powi(2)).sqrt();
        along.push(along[along.len() - 1] + d);
    }
    let near = |q: Pt| {
        let mut best = 0;
        for (i, p) in s.iter().enumerate() {
            if (p.0 - q.0).powi(2) + (p.1 - q.1).powi(2) < (s[best].0 - q.0).powi(2) + (s[best].1 - q.1).powi(2) {
                best = i;
            }
        }
        along[best]
    };
    let (a, b) = (near(INK_FROM), near(INK_TO));
    s.iter().zip(&along).map(|(p, l)| (*p, (l - a) / (b - a))).collect()
}

/// Where the line crosses itself (design units), with its place along the colour run.
fn crossings(pts: &[(Pt, f32)]) -> Vec<(Pt, f32)> {
    let mut out: Vec<(Pt, f32)> = Vec::new();
    for i in 0..pts.len() - 1 {
        for j in i + 8..pts.len() - 1 {
            let (p, r) = (pts[i].0, (pts[i + 1].0.0 - pts[i].0.0, pts[i + 1].0.1 - pts[i].0.1));
            let (q, s) = (pts[j].0, (pts[j + 1].0.0 - pts[j].0.0, pts[j + 1].0.1 - pts[j].0.1));
            let den = r.0 * s.1 - r.1 * s.0;
            if den.abs() < 1e-6 {
                continue;
            }
            let t = ((q.0 - p.0) * s.1 - (q.1 - p.1) * s.0) / den;
            let u = ((q.0 - p.0) * r.1 - (q.1 - p.1) * r.0) / den;
            if (0.0..1.0).contains(&t) && (0.0..1.0).contains(&u) {
                let at = (p.0 + t * r.0, p.1 + t * r.1);
                if out.iter().all(|(o, _)| (o.0 - at.0).powi(2) + (o.1 - at.1).powi(2) > 400.0) {
                    out.push((at, (pts[i].1 + pts[j].1) / 2.0));
                }
            }
        }
    }
    out
}

/// One size drawn: `n` pixels square, straight (not premultiplied) sRGB RGBA.
fn draw(n: u32, shape: Shape) -> RgbaImage {
    // Supersampled: small sizes most.
    let ss: usize = if n <= 64 {
        4
    } else if n <= 256 {
        2
    } else {
        1
    };
    let r = n as usize * ss;
    let k = ss as f32;
    let (origin, side, radius) = match shape {
        Shape::Mac => (100.0 / 1024.0 * n as f32, 824.0 / 1024.0 * n as f32, 185.0 / 1024.0 * n as f32),
        Shape::Full => (0.0, n as f32, 0.2 * n as f32),
    };
    let look = Look::for_side(side);
    // Small sizes pull the inks apart: pink in, cyan out.
    let tint = |t: f32| ink(0.5 + (t - 0.5) * look.contrast);
    let (o, w) = (origin * k, side * k);
    let left = (look.centre.0 - look.span / 2.0, look.centre.1 - look.span / 2.0);
    let to_px = |p: Pt| (o + (p.0 - left.0) / look.span * w, o + (p.1 - left.1) / look.span * w);
    let all = line();
    // Only what is near the excerpt.
    let margin = look.span * 0.6;
    let inside = |p: Pt| p.0 > left.0 - margin && p.0 < left.0 + look.span + margin && p.1 > left.1 - margin && p.1 < left.1 + look.span + margin;
    let pts: Vec<((f32, f32), f32)> = all.iter().filter(|(p, _)| inside(*p)).map(|(p, t)| (to_px(*p), *t)).collect();
    // `filter` may join pieces that were apart: a step longer than the flattening's is a gap.
    let joined = |a: (f32, f32), b: (f32, f32)| ((b.0 - a.0).powi(2) + (b.1 - a.1).powi(2)).sqrt() < 40.0 / look.span * w;

    let mut light = vec![[0.0f32; 3]; r * r];
    let mut pool = vec![[0.0f32; 3]; r * r];
    let splat = |buf: &mut Vec<Rgb>, c: (f32, f32), reach: f32, f: &dyn Fn(f32, f32) -> f32, col: Rgb| {
        let (x0, x1) = (((c.0 - reach).floor().max(0.0)) as usize, ((c.0 + reach).ceil().max(0.0) as usize).min(r));
        let (y0, y1) = (((c.1 - reach).floor().max(0.0)) as usize, ((c.1 + reach).ceil().max(0.0) as usize).min(r));
        for y in y0..y1 {
            for x in x0..x1 {
                let v = f(x as f32 + 0.5 - c.0, y as f32 + 0.5 - c.1);
                if v > 0.0 {
                    let px = &mut buf[y * r + x];
                    px[0] += col[0] * v;
                    px[1] += col[1] * v;
                    px[2] += col[2] * v;
                }
            }
        }
    };
    // The line resampled evenly at `step`: (point, colour place).
    let resample = |step: f32| {
        let mut out = Vec::new();
        for win in pts.windows(2) {
            let ((a, ta), (b, tb)) = (win[0], win[1]);
            if !joined(a, b) {
                continue;
            }
            let len = ((b.0 - a.0).powi(2) + (b.1 - a.1).powi(2)).sqrt();
            let m = (len / step).ceil().max(1.0) as usize;
            for i in 0..m {
                let u = (i as f32 + 0.5) / m as f32;
                out.push(((a.0 + (b.0 - a.0) * u, a.1 + (b.1 - a.1) * u), ta + (tb - ta) * u, len / m as f32));
            }
        }
        out
    };
    // Glow: the line blurred (each piece a Gaussian along its length).
    let mut layers: Vec<(f32, f32, bool)> = look.glow.iter().map(|(s, g)| (s * k, *g, false)).collect();
    layers.push((look.pool.0 * k, look.pool.1, true));
    for (sigma, gain, is_pool) in layers {
        let f = |dx: f32, dy: f32| (-(dx * dx + dy * dy) / (2.0 * sigma * sigma)).exp();
        for (c, t, len) in resample((sigma / 3.0).max(0.5)) {
            let col = tint(t);
            let g = gain * len / ((2.0 * std::f32::consts::PI).sqrt() * sigma);
            let buf = if is_pool { &mut pool } else { &mut light };
            splat(buf, c, sigma * 3.0, &f, [col[0] * g, col[1] * g, col[2] * g]);
        }
    }
    // The tube: distance to the line, and the colour place there.
    let mut near = vec![(f32::MAX, 0.0f32); r * r];
    let reach = look.tube * k / 2.0 + 2.0 * k;
    for win in pts.windows(2) {
        let ((a, ta), (b, tb)) = (win[0], win[1]);
        if !joined(a, b) {
            continue;
        }
        let (x0, x1) = ((a.0.min(b.0) - reach).floor().max(0.0) as usize, ((a.0.max(b.0) + reach).ceil().max(0.0) as usize).min(r));
        let (y0, y1) = ((a.1.min(b.1) - reach).floor().max(0.0) as usize, ((a.1.max(b.1) + reach).ceil().max(0.0) as usize).min(r));
        let (dx, dy) = (b.0 - a.0, b.1 - a.1);
        let l2 = (dx * dx + dy * dy).max(1e-9);
        for y in y0..y1 {
            for x in x0..x1 {
                let (px, py) = (x as f32 + 0.5, y as f32 + 0.5);
                let u = (((px - a.0) * dx + (py - a.1) * dy) / l2).clamp(0.0, 1.0);
                let d = ((px - a.0 - u * dx).powi(2) + (py - a.1 - u * dy).powi(2)).sqrt();
                let cell = &mut near[y * r + x];
                if d < cell.0 {
                    *cell = (d, ta + (tb - ta) * u);
                }
            }
        }
    }
    // Glints where the line crosses itself (the bowl's close, the descender over the upstroke,
    // the upstroke's turn), the lowest (the descender's) the brightest.
    let mut crossed = crossings(&all);
    crossed.sort_by(|a, b| b.0.1.total_cmp(&a.0.1));
    let mut glints: Vec<((f32, f32), f32, f32)> =
        crossed.into_iter().enumerate().map(|(i, (p, t))| (to_px(p), t, if i == 0 { 1.0 } else { 0.6 })).collect();
    glints.retain(|(c, _, _)| c.0 > o && c.0 < o + w && c.1 > o && c.1 < o + w);
    glints.truncate(look.glints);
    // A few faint far stars on the ground (large sizes only), where the line is not.
    if side >= 200.0 {
        for (sx, sy, b) in [(0.13, 0.12, 1.0), (0.83, 0.2, 0.7), (0.62, 0.88, 0.8), (0.91, 0.74, 0.5), (0.3, 0.7, 0.45), (0.47, 0.07, 0.4)] {
            let c = (o + sx * w, o + sy * w);
            let sigma = (w * 0.0016).max(0.6 * k);
            let f = |dx: f32, dy: f32| 0.5 * b * (-(dx * dx + dy * dy) / (2.0 * sigma * sigma)).exp();
            splat(&mut light, c, sigma * 4.0, &f, hex(0xdd, 0xe2, 0xff));
        }
    }
    let gr = look.glint * k;
    let thin = (gr * 0.035).max(0.42 * k);
    for &(c, t, size) in &glints {
        let col = mix(tint(t), [1.0, 1.0, 1.0], 0.55);
        let s = gr * size;
        let thin = (thin * size.sqrt()).max(0.42 * k);
        let f = |dx: f32, dy: f32| {
            let ray = |along: f32, across: f32, len: f32| (-along.abs() / len).exp() * (-(across * across) / (2.0 * thin * thin)).exp();
            let (u, v) = ((dx + dy) * std::f32::consts::FRAC_1_SQRT_2, (dx - dy) * std::f32::consts::FRAC_1_SQRT_2);
            let star = ray(dx, dy, s * 0.42) + ray(dy, dx, s * 0.42) + 0.3 * (ray(u, v, s * 0.16) + ray(v, u, s * 0.16));
            let dot = (-(dx * dx + dy * dy) / (2.0 * (s * 0.09).max(0.5 * k).powi(2))).exp();
            let halo = (-(dx * dx + dy * dy) / (2.0 * (s * 0.4).powi(2))).exp();
            1.3 * star + 2.2 * dot + 0.28 * halo
        };
        splat(&mut light, c, s * 3.0, &f, col);
    }

    // The ground, the line on it, the shape.
    let (top, bottom) = (hex(0x1a, 0x12, 0x44), hex(0x03, 0x03, 0x09));
    let grid_ink = hex(0x9a, 0xa4, 0xff);
    let cell = w / look.cells;
    let grid_w = (side / 824.0 * 2.2).max(0.9) * k;
    let shadow = (n as f32 * 0.012 * k, n as f32 * 0.016 * k);
    let rr = |px: f32, py: f32| {
        // Signed distance to the rounded square (render pixels).
        let (cx, cy) = (px - (o + w / 2.0), py - (o + w / 2.0));
        let (hx, hy) = (cx.abs() - (w / 2.0 - radius * k), cy.abs() - (w / 2.0 - radius * k));
        (hx.max(0.0).powi(2) + hy.max(0.0).powi(2)).sqrt() + hx.max(hy).min(0.0) - radius * k
    };
    let mut big = vec![[0.0f32; 4]; r * r];
    for y in 0..r {
        for x in 0..r {
            let i = y * r + x;
            let (px, py) = (x as f32 + 0.5, y as f32 + 0.5);
            let (ux, uy) = ((px - o) / w, (py - o) / w);
            // A gentle diagonal, indigo to near black, and a vignette.
            let mut c = mix(top, bottom, smoothstep(-0.1, 1.15, (ux + uy) / 2.0));
            let rad = ((ux - 0.5).powi(2) + (uy - 0.5).powi(2)).sqrt();
            let vig = 1.0 - 0.5 * smoothstep(0.3, 0.75, rad);
            let p = pool[i];
            let lum = 0.2126 * p[0] + 0.7152 * p[1] + 0.0722 * p[2];
            // Faint grid lines, lit where the line lights the ground, fading to the edges.
            if look.grid > 0.0 {
                let gx = (px - o).rem_euclid(cell);
                let gy = (py - o).rem_euclid(cell);
                let d = gx.min(cell - gx).min(gy.min(cell - gy));
                let on = (grid_w / 2.0 + 0.5 * k - d).clamp(0.0, k) / k;
                let fade = 1.0 - smoothstep(0.22, 0.62, rad);
                let g = look.grid * on * fade * (0.010 + 0.55 * lum);
                c = [c[0] + grid_ink[0] * g, c[1] + grid_ink[1] * g, c[2] + grid_ink[2] * g];
            }
            for ch in 0..3 {
                c[ch] = c[ch] * vig + p[ch] * (0.55 + 0.45 * vig) + light[i][ch];
            }
            // The tube: coloured, white-hot inside.
            let (d, t) = near[i];
            if d < f32::MAX {
                let tube = ((look.tube * k / 2.0 - d) / k + 0.5).clamp(0.0, 1.0);
                let core = ((look.core * k / 2.0 - d) / k + 0.5).clamp(0.0, 1.0);
                let col = tint(t);
                for ch in 0..3 {
                    c[ch] += col[ch] * 1.3 * tube + (0.6 + 0.4 * col[ch]) * look.hot * core;
                }
            }
            // Tone: bright light runs to white, gently.
            let mut out = c.map(|v| 1.0 - (-v).exp());
            // The shape, a thin light rim at its edge, and (macOS) its shadow.
            let sd = rr(px, py);
            let cover = (0.5 - sd / k).clamp(0.0, 1.0);
            let rim = (1.0 - (sd / k + 1.6).abs() / 1.0).clamp(0.0, 1.0) * (0.16 - 0.12 * uy.clamp(0.0, 1.0)) * smoothstep(40.0, 160.0, n as f32);
            out = out.map(|v| v + (1.0 - v) * rim);
            let mut shade = 0.0;
            if shape == Shape::Mac {
                let s = rr(px, py - shadow.0);
                shade = 0.4 / (1.0 + (1.7 * s / shadow.1).exp());
            }
            let a = cover + (1.0 - cover) * shade;
            big[i] = [out[0] * cover, out[1] * cover, out[2] * cover, a];
        }
    }
    // Down to size, premultiplied, then straight sRGB.
    let mut img = RgbaImage::new(n, n);
    for y in 0..n as usize {
        for x in 0..n as usize {
            let mut s = [0.0f32; 4];
            for sy in 0..ss {
                for sx in 0..ss {
                    let p = big[(y * ss + sy) * r + x * ss + sx];
                    for ch in 0..4 {
                        s[ch] += p[ch];
                    }
                }
            }
            let a = s[3] / (ss * ss) as f32;
            let c = |v: f32| if a > 1e-6 { (srgb(v / (ss * ss) as f32 / a) * 255.0).round() as u8 } else { 0 };
            img.put_pixel(x as u32, y as u32, Rgba([c(s[0]), c(s[1]), c(s[2]), (a * 255.0).round() as u8]));
        }
    }
    img
}

fn png_bytes(img: &RgbaImage) -> Vec<u8> {
    let mut out = std::io::Cursor::new(Vec::new());
    img.write_to(&mut out, image::ImageFormat::Png).expect("png");
    out.into_inner()
}

/// A Windows icon file: 32-bit bitmaps below 256 pixels, PNG at 256.
fn ico(images: &[RgbaImage]) -> Vec<u8> {
    let entries: Vec<Vec<u8>> = images
        .iter()
        .map(|img| {
            let (w, h) = img.dimensions();
            if w >= 256 {
                return png_bytes(img);
            }
            let mask_row = w.div_ceil(32) * 4;
            let mut b = Vec::new();
            for v in [40u32, w, h * 2] {
                b.extend(v.to_le_bytes());
            }
            b.extend(1u16.to_le_bytes());
            b.extend(32u16.to_le_bytes());
            for v in [0u32, w * h * 4 + mask_row * h, 0, 0, 0, 0] {
                b.extend(v.to_le_bytes());
            }
            for y in (0..h).rev() {
                for x in 0..w {
                    let p = img.get_pixel(x, y).0;
                    b.extend([p[2], p[1], p[0], p[3]]);
                }
            }
            b.extend(std::iter::repeat_n(0u8, (mask_row * h) as usize));
            b
        })
        .collect();
    let mut out = Vec::new();
    out.extend(0u16.to_le_bytes());
    out.extend(1u16.to_le_bytes());
    out.extend((images.len() as u16).to_le_bytes());
    let mut offset = 6 + 16 * images.len() as u32;
    for (img, data) in images.iter().zip(&entries) {
        let side = |v: u32| if v >= 256 { 0 } else { v as u8 };
        out.extend([side(img.width()), side(img.height()), 0, 0]);
        out.extend(1u16.to_le_bytes());
        out.extend(32u16.to_le_bytes());
        out.extend((data.len() as u32).to_le_bytes());
        out.extend(offset.to_le_bytes());
        offset += data.len() as u32;
    }
    for data in entries {
        out.extend(data);
    }
    out
}

/// The sizes side by side, on dark and on light, and the old icon beside the new.
fn contact_sheet(dir: &Path, mac: &[(u32, RgbaImage)], full: &[(u32, RgbaImage)]) -> RgbaImage {
    let old = image::open(dir.join("old.png")).ok().map(|i| i.into_rgba8());
    let (w, h) = (1400u32, 1240u32);
    let mut sheet = RgbaImage::from_pixel(w, h, Rgba([20, 20, 24, 255]));
    for y in h / 2..h {
        for x in 0..w {
            sheet.put_pixel(x, y, Rgba([236, 236, 240, 255]));
        }
    }
    let over = |sheet: &mut RgbaImage, img: &RgbaImage, x0: u32, y0: u32| {
        for (x, y, p) in img.enumerate_pixels() {
            let (sx, sy) = (x0 + x, y0 + y);
            if sx >= w || sy >= h {
                continue;
            }
            let a = p.0[3] as f32 / 255.0;
            let q = sheet.get_pixel(sx, sy).0;
            let m = |s: u8, d: u8| (s as f32 * a + d as f32 * (1.0 - a)).round() as u8;
            sheet.put_pixel(sx, sy, Rgba([m(p.0[0], q[0]), m(p.0[1], q[1]), m(p.0[2], q[2]), 255]));
        }
    };
    let zoom = |img: &RgbaImage, f: u32| image::imageops::resize(img, img.width() * f, img.height() * f, image::imageops::FilterType::Nearest);
    let shrink = |img: &RgbaImage, s: u32| image::imageops::resize(img, s, s, image::imageops::FilterType::Lanczos3);
    for half in 0..2u32 {
        let y0 = half * h / 2 + 20;
        // Row 1: the macOS sizes at their own size, then the Windows ones.
        let mut x = 20;
        for (s, img) in mac.iter().filter(|(s, _)| *s <= 256) {
            over(&mut sheet, img, x, y0 + 256 - s);
            x += s + 16;
        }
        x += 24;
        for (s, img) in full.iter().filter(|(s, _)| *s <= 128) {
            over(&mut sheet, img, x, y0 + 256 - s);
            x += s + 12;
        }
        // Row 2: old and new at 256, 32, 16, and 16 and 32 magnified.
        let y1 = y0 + 280;
        let mut x = 20;
        let pick = |list: &[(u32, RgbaImage)], s: u32| list.iter().find(|(q, _)| *q == s).map(|(_, i)| i.clone());
        if let Some(old) = &old {
            for s in [256u32, 32, 16] {
                over(&mut sheet, &shrink(old, s), x, y1 + 256 - s);
                x += s + 16;
            }
            over(&mut sheet, &zoom(&shrink(old, 16), 8), x, y1 + 128);
            x += 128 + 40;
        }
        for s in [256u32, 32, 16] {
            if let Some(img) = pick(mac, s) {
                over(&mut sheet, &img, x, y1 + 256 - s);
                x += s + 16;
            }
        }
        for (s, f) in [(16u32, 8u32), (32, 4)] {
            if let Some(img) = pick(mac, s) {
                over(&mut sheet, &zoom(&img, f), x, y1 + 128);
                x += 128 + 16;
            }
        }
        if let Some(img) = pick(full, 16) {
            over(&mut sheet, &zoom(&img, 8), x, y1 + 128);
        }
    }
    sheet
}

#[test]
fn the_excerpt_crosses_itself_three_times_in_frame() {
    // The g's bowl closes over itself, its descender crosses the upstroke that follows (the big
    // glint sits there), and the upstroke turns over in a narrow loop: a glint at each. At 16
    // pixels the descender's crossing is in frame.
    let all = line();
    let look = Look::for_side(824.0);
    let inside = crossings(&all)
        .into_iter()
        .filter(|((x, y), _)| (x - look.centre.0).abs() < look.span / 2.0 && (y - look.centre.1).abs() < look.span / 2.0)
        .collect::<Vec<_>>();
    assert_eq!(inside.len(), 3, "{inside:?}");
    let small = Look::for_side(12.0);
    let lowest = inside.iter().map(|(p, _)| *p).max_by(|a, b| a.1.total_cmp(&b.1)).expect("a crossing");
    assert!((lowest.0 - small.centre.0).abs() < small.span / 2.0 && (lowest.1 - small.centre.1).abs() < small.span / 2.0);
    // The colour runs pink to cyan through the excerpt.
    assert!(all.iter().any(|(_, t)| *t <= 0.0) && all.iter().any(|(_, t)| *t >= 1.0));
}

#[test]
fn an_ico_lists_its_images() {
    let imgs = [RgbaImage::new(16, 16), RgbaImage::new(256, 256)];
    let f = ico(&imgs);
    assert_eq!(&f[..6], &[0, 0, 1, 0, 2, 0]);
    assert_eq!((f[6], f[22]), (16, 0), "256 is written as 0");
    let first = u32::from_le_bytes([f[18], f[19], f[20], f[21]]) as usize;
    assert_eq!(first, 6 + 32);
    assert_eq!(&f[first..first + 4], &40u32.to_le_bytes(), "a bitmap header");
    let second = u32::from_le_bytes([f[34], f[35], f[36], f[37]]) as usize;
    assert_eq!(&f[second + 1..second + 4], b"PNG");
}

#[test]
#[ignore = "draws the app icon into assets/ (see the module's notes)"]
fn make_app_icon() {
    let assets = Path::new(env!("CARGO_MANIFEST_DIR")).join("assets");
    let mac: Vec<(u32, RgbaImage)> = [16u32, 32, 64, 128, 256, 512, 1024].iter().map(|s| (*s, draw(*s, Shape::Mac))).collect();
    let full: Vec<(u32, RgbaImage)> = [16u32, 24, 32, 48, 64, 128, 256].iter().map(|s| (*s, draw(*s, Shape::Full))).collect();
    let get = |list: &[(u32, RgbaImage)], s: u32| list.iter().find(|(q, _)| *q == s).map(|(_, i)| i.clone()).expect("size");
    get(&mac, 1024).save(assets.join("icon.png")).expect("icon.png");
    get(&full, 64).save(assets.join("icon-window.png")).expect("icon-window.png");
    let images: Vec<RgbaImage> = full.iter().map(|(_, i)| i.clone()).collect();
    std::fs::write(assets.join("tangents.ico"), ico(&images)).expect("tangents.ico");
    // macOS: an iconset (each name at its own pixels), packed by iconutil.
    let tmp = crate::tempdir::TempDir::new("tangents-iconset");
    let set = tmp.join("tangents.iconset");
    std::fs::create_dir_all(&set).expect("iconset");
    for s in [16u32, 32, 128, 256, 512] {
        get(&mac, s).save(set.join(format!("icon_{s}x{s}.png"))).expect("iconset png");
        get(&mac, s * 2).save(set.join(format!("icon_{s}x{s}@2x.png"))).expect("iconset png");
    }
    let packed = std::process::Command::new("iconutil").arg("-c").arg("icns").arg(&set).arg("-o").arg(assets.join("tangents.icns")).status();
    assert!(packed.is_ok_and(|s| s.success()), "iconutil (macOS) packs tangents.icns");
    if let Some(dir) = std::env::var_os("TANGENTS_ICON_PREVIEW") {
        let dir = Path::new(&dir);
        std::fs::create_dir_all(dir).expect("preview folder");
        for (s, img) in &mac {
            img.save(dir.join(format!("mac-{s}.png"))).expect("preview");
        }
        for (s, img) in &full {
            img.save(dir.join(format!("win-{s}.png"))).expect("preview");
        }
        contact_sheet(dir, &mac, &full).save(dir.join("contact-sheet.png")).expect("sheet");
    }
}
