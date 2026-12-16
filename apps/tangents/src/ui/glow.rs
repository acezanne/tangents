//! The wordmark's glow onto the background: the welcome screen's small xy pad sets it (see
//! `ui::glow_pad`, kept as a look pref: `model::theme::GlowPos`). At the pad's centre there is
//! none (the screen as it always was). Away from the centre the glow spreads and strengthens
//! (eased); which way sets its character: each corner a hue pair (an inner colour along the
//! strokes, an outer one where it fades) and a grain, every place between a bilinear mix:
//!
//! - top left, **nebula**: violet into periwinkle, smooth;
//! - top right, **vector rings**: cyan into violet, banded (the bloom in a few hard steps, as a
//!   vector monitor's phosphor rings);
//! - bottom left, **aurora**: mint into cyan, fine film grain;
//! - bottom right, **solar wind**: amber into pink, coarse scanlines.
//!
//! The hues are the palette's inks as the theme shows them ([`hue`]: on the dark ground the inks,
//! light; on paper their pale twins washed towards white, a light on the page). The glow is a bloom of the wordmark itself (its strokes drawn
//! again, wide and faint, widest first), drawn under it; the tiles are drawn over it on their
//! own grounds. The grain is a fixed pattern (hashed, never animated), the scanlines lines of the
//! ground's own colour (they only show where there is glow).
//!
//! When set, the main screen carries the same glow (same hues and grain), weaker: a wide, flat
//! bloom from the window's top edge behind the toolbar, over the transport ([`field`]). It fades
//! out before the panels (they keep their grounds exactly), and it is capped so the faintest
//! text over it keeps at least the contrast it has on the panels today ([`main_strength`]).

use crate::model::theme::GlowPos;
use crate::ui::palette::PALETTE;
use crate::ui::theme;
use iced::widget::canvas::{self, Frame, Geometry, Path};
use iced::{Color, Element, Length, Point, Rectangle, Renderer, Size, Theme, mouse};

/// A corner's character: the inner and outer hues (palette indices) and its grain.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Corner {
    pub name: &'static str,
    pub inner: usize,
    pub outer: usize,
    /// The bloom in hard steps (0 … 1), fine specks (0 … 1), coarse scanlines (0 … 1).
    pub bands: f32,
    pub grain: f32,
    pub scan: f32,
}

/// Top left, top right, bottom left, bottom right (see the module notes).
pub const CORNERS: [Corner; 4] = [
    Corner { name: "nebula", inner: 14, outer: 13, bands: 0.0, grain: 0.0, scan: 0.0 },
    Corner { name: "vector rings", inner: 12, outer: 14, bands: 1.0, grain: 0.0, scan: 0.0 },
    Corner { name: "aurora", inner: 11, outer: 12, bands: 0.0, grain: 1.0, scan: 0.0 },
    Corner { name: "solar wind", inner: 9, outer: 15, bands: 0.0, grain: 0.0, scan: 1.0 },
];

/// The glow's strength on the main screen, of the welcome screen's (see [`field`]): as much as
/// keeps the faintest text over it reading as it does on a panel (on paper the glow is lighter
/// than the paper: it only adds to the contrast).
pub fn main_strength() -> f32 {
    if theme::is_dark() { 0.28 } else { 1.0 }
}

/// The glow at a pad position: how far it reaches (0 … 1, eased), its colours and grain.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Glow {
    pub reach: f32,
    /// How far the bloom spreads at the pad's edge (points): at least [`FAR_MIN`], further in a
    /// tall window (see [`far_for`]).
    pub far: f32,
    pub inner: Color,
    pub outer: Color,
    pub bands: f32,
    pub grain: f32,
    pub scan: f32,
}

/// The corners' weights at `(x, y)` (-1 … 1 each way, y down): bilinear, summing to 1.
pub fn weights(x: f32, y: f32) -> [f32; 4] {
    let u = (x.clamp(-1.0, 1.0) + 1.0) / 2.0;
    let v = (y.clamp(-1.0, 1.0) + 1.0) / 2.0;
    [(1.0 - u) * (1.0 - v), u * (1.0 - v), (1.0 - u) * v, u * v]
}

fn mix(cs: [Color; 4], w: [f32; 4]) -> Color {
    let ch = |f: fn(&Color) -> f32| cs.iter().zip(w).map(|(c, w)| f(c) * w).sum::<f32>();
    Color::from_rgb(ch(|c| c.r), ch(|c| c.g), ch(|c| c.b))
}

/// A corner's hue (an index into the palette's ink row) as the theme shows it: on the dark
/// ground the ink itself, light; on paper its pale twin washed towards white, so the glow is a
/// light on the page (lighter than the paper: the ink over it only reads the better).
pub fn hue(k: usize) -> Color {
    if theme::is_dark() {
        theme::track_ink(PALETTE[k])
    } else {
        let p = PALETTE[k - 8];
        Color::from_rgb(p.r + (1.0 - p.r) * 0.35, p.g + (1.0 - p.g) * 0.35, p.b + (1.0 - p.b) * 0.35)
    }
}

/// The glow for `pos` in the theme now; none at the centre.
pub fn at(pos: GlowPos) -> Option<Glow> {
    if pos.is_centre() {
        return None;
    }
    let (x, y) = pos.xy();
    let d = x.abs().max(y.abs()).clamp(0.0, 1.0);
    let w = weights(x, y);
    let ink = |k: usize| hue(k);
    let sum = |f: fn(&Corner) -> f32| CORNERS.iter().zip(w).map(|(c, w)| f(c) * w).sum::<f32>();
    Some(Glow {
        reach: 1.0 - (1.0 - d) * (1.0 - d),
        far: FAR_MIN,
        inner: mix(CORNERS.map(|c| ink(c.inner)), w),
        outer: mix(CORNERS.map(|c| ink(c.outer)), w),
        bands: sum(|c| c.bands),
        grain: sum(|c| c.grain),
        scan: sum(|c| c.scan),
    })
}

/// The bloom's spread near the pad's centre, and at its edge at the least (points).
pub const NEAR: f32 = 16.0;
pub const FAR_MIN: f32 = 186.0;
/// At the pad's edge the bloom reaches down to this share of the window's height (from the
/// wordmark's lowest stroke), so it covers about two thirds of the screen: its last soft
/// layers are faint, so the edge sits a little lower than the two thirds it is seen to cover.
pub const FAR_SHARE: f32 = 0.74;

/// How far the bloom spreads at the pad's edge in a window `window_h` tall whose wordmark's
/// lowest stroke is at `bottom` (both from the window's top): [`FAR_REACH`] times the way down
/// to [`FAR_SHARE`] of the height (never less than [`FAR_REACH`] times [`FAR_MIN`]).
pub fn far_for(window_h: f32, bottom: f32) -> f32 {
    if window_h <= 0.0 {
        return FAR_MIN;
    }
    FAR_REACH * (FAR_SHARE * window_h - bottom).max(FAR_MIN)
}

/// How far past the old edge the pad's maximum reaches: twice as far as it once did, so it runs
/// well past the window's edges; the pad's midpoint lands about where the maximum used to.
pub const FAR_REACH: f32 = 2.0;

impl Glow {
    /// How far the bloom spreads from the strokes (points): from [`NEAR`] by the centre to
    /// `far` at the edge, smoothly. Up to [`FAR_MIN`] as it always grew (the reach is eased);
    /// what a tall window adds beyond comes in late (cubed), so near the centre the glow is
    /// the small one it was.
    pub fn radius(&self) -> f32 {
        NEAR + (FAR_MIN - NEAR) * self.reach + (self.far - FAR_MIN).max(0.0) * self.reach.powi(3)
    }

    /// The glow reaching `far` at the edge.
    pub fn with_far(self, far: f32) -> Self {
        Self { far: far.max(FAR_MIN), ..self }
    }

    /// Its strength where it is strongest (alpha, along the strokes): gentler on paper.
    pub fn strength(&self) -> f32 {
        let a = 0.05 + 0.26 * self.reach;
        if theme::is_dark() { a } else { a * 0.9 }
    }
}

/// Layers of a bloom: (how far out 0 … 1, alpha, colour), widest first: smooth, or in hard
/// steps as `bands` grows (both drawn, each its share).
fn layers(g: &Glow, strength: f32) -> Vec<(f32, f32, Color)> {
    const SMOOTH: usize = 8;
    const STEPS: usize = 5;
    let mut out = Vec::new();
    let colour = |t: f32| {
        let t = t.clamp(0.0, 1.0);
        Color::from_rgb(g.inner.r + (g.outer.r - g.inner.r) * t, g.inner.g + (g.outer.g - g.inner.g) * t, g.inner.b + (g.outer.b - g.inner.b) * t)
    };
    let smooth = 1.0 - g.bands;
    if smooth > 0.01 {
        for i in (1..=SMOOTH).rev() {
            let t = i as f32 / SMOOTH as f32;
            out.push((t, strength * smooth / SMOOTH as f32, colour(t)));
        }
    }
    if g.bands > 0.01 {
        for i in (1..=STEPS).rev() {
            let t = i as f32 / STEPS as f32;
            out.push((t, strength * g.bands / STEPS as f32, colour(t)));
        }
    }
    out
}

/// A fixed pseudo-random number 0 … 1 for `i` and `salt` (the grain's pattern: the same every
/// time it is drawn).
pub fn hash(i: u32, salt: u32) -> f32 {
    let mut h = i.wrapping_mul(0x9e37_79b9) ^ salt.wrapping_mul(0x85eb_ca6b);
    h ^= h >> 15;
    h = h.wrapping_mul(0x2c1b_3c6d);
    h ^= h >> 12;
    h = h.wrapping_mul(0x297a_2d39);
    h ^= h >> 15;
    (h & 0x00ff_ffff) as f32 / 0x0100_0000 as f32
}

/// Points along `strokes` every `step` (each stroke's ends included).
fn along(strokes: &[Vec<Point>], step: f32) -> Vec<Point> {
    let mut out = Vec::new();
    for s in strokes.iter().filter(|s| !s.is_empty()) {
        out.push(s[0]);
        let mut left = step;
        for w in s.windows(2) {
            let (a, b) = (w[0], w[1]);
            let len = a.distance(b);
            let mut at = left;
            while at <= len {
                let t = at / len;
                out.push(Point::new(a.x + (b.x - a.x) * t, a.y + (b.y - a.y) * t));
                at += step;
            }
            left = at - len;
        }
        out.push(s[s.len() - 1]);
    }
    out
}

/// The room the bloom of `strokes` takes (their bounds and its radius round them).
pub fn reach_of(strokes: &[Vec<Point>], g: &Glow) -> Rectangle {
    let pts: Vec<Point> = strokes.iter().flatten().copied().collect();
    let b = extent(&pts).unwrap_or_default();
    let r = g.radius() + 2.0;
    Rectangle { x: b.x - r, y: b.y - r, width: b.width + 2.0 * r, height: b.height + 2.0 * r }
}

/// The bloom of `strokes` (canvas points): a soft round light at points along them, the lights
/// overlapping into a blur of the word's shape (each faint, so where strokes crowd it is
/// brighter, as a bloom is); then its grain and scanlines over it.
pub fn bloom(f: &mut Frame, strokes: &[Vec<Point>], g: &Glow) {
    let r = g.radius();
    let step = (r / 3.0).max(6.0);
    let pts = along(strokes, step);
    // Each point's share: a point's light is crossed by about 2r / step others'.
    let share = 2.0 * step / (2.0 * r);
    let layers = layers(g, g.strength());
    for p in &pts {
        for (t, a, c) in &layers {
            f.fill(&Path::circle(*p, r * t), theme::fade(*c, a * share));
        }
    }
    let line: Vec<Point> = strokes.iter().flatten().copied().collect();
    let Some(bounds) = extent(&line) else { return };
    texture(f, g, r, &line, Rectangle { x: bounds.x - r, y: bounds.y - r, width: bounds.width + 2.0 * r, height: bounds.height + 2.0 * r });
}

/// The bounds of `pts`.
fn extent(pts: &[Point]) -> Option<Rectangle> {
    let first = pts.first()?;
    let (mut lo, mut hi) = (*first, *first);
    for p in pts {
        lo = Point::new(lo.x.min(p.x), lo.y.min(p.y));
        hi = Point::new(hi.x.max(p.x), hi.y.max(p.y));
    }
    Some(Rectangle { x: lo.x, y: lo.y, width: hi.x - lo.x, height: hi.y - lo.y })
}

/// The grain about `pts` (specks within `r` of them, denser near) and the scanlines over `area`.
fn texture(f: &mut Frame, g: &Glow, r: f32, pts: &[Point], area: Rectangle) {
    let ground = theme::background();
    if g.grain > 0.01 && !pts.is_empty() {
        let n = (2600.0 * g.grain * (0.4 + 0.6 * g.reach)) as u32;
        for i in 0..n {
            let p = pts[(hash(i, 1) * pts.len() as f32) as usize % pts.len()];
            let d = r * hash(i, 2).sqrt() * 0.9;
            let a = std::f32::consts::TAU * hash(i, 3);
            let at = Point::new(p.x + d * a.cos(), p.y + d * a.sin());
            let near = 1.0 - d / r;
            // Half lit specks of the inner hue, half of the ground (only seen on the glow).
            let (c, alpha) = if i % 2 == 0 { (g.inner, 0.30 * near) } else { (ground, 0.55) };
            f.fill_rectangle(at, Size::new(1.0, 1.0), theme::fade(c, alpha * g.grain));
        }
    }
    if g.scan > 0.01 {
        let mut y = (area.y / 4.0).floor() * 4.0;
        while y < area.y + area.height {
            f.fill_rectangle(Point::new(area.x, y), Size::new(area.width, 1.6), theme::fade(ground, 0.5 * g.scan));
            y += 4.0;
        }
    }
}

/// The main screen's glow: a wide, flat bloom from the window's top edge over its middle (the
/// transport's line), [`main_strength`] of the welcome screen's, with the same grain; it fades
/// out above [`MAIN_BAND`], so it lies behind the toolbar only and every panel keeps its ground.
pub fn field(f: &mut Frame, width: f32, g: &Glow) {
    let rx = width * (0.22 + 0.30 * g.reach);
    let ry = MAIN_BAND - MAIN_TOP;
    let anchor = Point::new(width / 2.0, MAIN_TOP);
    f.with_save(|f| {
        f.translate(iced::Vector::new(anchor.x, anchor.y));
        f.scale_nonuniform(iced::Vector::new(rx / ry, 1.0));
        for (t, a, c) in layers(g, g.strength() * main_strength()) {
            f.fill(&Path::circle(Point::ORIGIN, ry * t), theme::fade(c, a));
        }
    });
    let ground = theme::background();
    if g.grain > 0.01 {
        let n = (1800.0 * g.grain * (0.4 + 0.6 * g.reach)) as u32;
        for i in 0..n {
            let (d, a) = (hash(i, 2).sqrt() * 0.95, std::f32::consts::PI * hash(i, 3));
            let at = Point::new(anchor.x + rx * d * a.cos(), anchor.y + ry * d * a.sin());
            let (c, alpha) = if i % 2 == 0 { (g.inner, 0.30 * (1.0 - d)) } else { (ground, 0.55) };
            f.fill_rectangle(at, Size::new(1.0, 1.0), theme::fade(c, alpha * g.grain * main_strength() * 2.0));
        }
    }
    if g.scan > 0.01 {
        let mut y = 0.0;
        while y < MAIN_BAND {
            f.fill_rectangle(Point::new(anchor.x - rx, y), Size::new(2.0 * rx, 1.6), theme::fade(ground, 0.5 * g.scan));
            y += 4.0;
        }
    }
}

/// The main screen's glow's centre (above the window's top edge) and how far down it reaches:
/// short of the panels (the toolbar's band and half the gap under it).
pub const MAIN_TOP: f32 = -12.0;
pub const MAIN_BAND: f32 = theme::TOOLBAR_TOP + theme::TOOLBAR_H + theme::GAP / 2.0;

/// The brightest the main screen's glow makes the ground: the ground with its inner colour at
/// the strength it reaches at its centre (every layer over it).
#[cfg(test)]
pub fn main_peak(g: &Glow) -> Color {
    let a: f32 = layers(g, g.strength() * main_strength()).iter().map(|l| l.1).sum();
    let bg = theme::background();
    Color::from_rgb(bg.r + (g.inner.r - bg.r) * a, bg.g + (g.inner.g - bg.g) * a, bg.b + (g.inner.b - bg.b) * a)
}

/// The main screen's glow as a layer over the backdrop: nothing at all when there is none.
pub fn layer<'a, M: 'a>(g: Option<Glow>) -> Element<'a, M> {
    canvas::Canvas::new(Field { g }).width(Length::Fill).height(Length::Fill).into()
}

struct Field {
    g: Option<Glow>,
}

#[derive(Default)]
pub struct FieldState {
    cache: canvas::Cache,
    drawn: std::cell::Cell<Option<(u64, [u32; 3])>>,
}

impl<M> canvas::Program<M> for Field {
    type State = FieldState;

    fn draw(&self, state: &FieldState, renderer: &Renderer, _theme: &Theme, bounds: Rectangle, _cursor: mouse::Cursor) -> Vec<Geometry> {
        let Some(g) = self.g else { return Vec::new() };
        let key =
            (theme::generation(), [g.reach.to_bits(), g.inner.r.to_bits() ^ g.outer.b.to_bits(), (g.grain + 2.0 * g.scan + 4.0 * g.bands).to_bits()]);
        if state.drawn.get() != Some(key) {
            state.cache.clear();
            state.drawn.set(Some(key));
        }
        vec![state.cache.draw(renderer, bounds.size(), |f| field(f, bounds.width, &g))]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_centre_is_no_glow_and_the_edge_the_most() {
        assert_eq!(at(GlowPos::default()), None);
        assert_eq!(GlowPos::of(0.02, -0.01), GlowPos::default(), "near the centre snaps to it");
        let half = at(GlowPos::of(0.5, 0.0)).unwrap();
        let edge = at(GlowPos::of(1.0, 0.0)).unwrap();
        assert!(half.reach > 0.5 && half.reach < edge.reach && (edge.reach - 1.0).abs() < 1e-6);
        assert!(half.radius() < edge.radius() && half.strength() < edge.strength());
    }

    #[test]
    fn every_corner_has_its_own_character_and_between_them_a_smooth_mix() {
        let corner = |x: f32, y: f32| at(GlowPos::of(x, y)).unwrap();
        let (tl, tr, bl, br) = (corner(-1.0, -1.0), corner(1.0, -1.0), corner(-1.0, 1.0), corner(1.0, 1.0));
        assert_eq!((tl.bands, tl.grain, tl.scan), (0.0, 0.0, 0.0), "nebula: smooth");
        assert_eq!(tr.bands, 1.0, "vector rings: banded");
        assert_eq!(bl.grain, 1.0, "aurora: grain");
        assert_eq!(br.scan, 1.0, "solar wind: scanlines");
        let inks = [tl.inner, tr.inner, bl.inner, br.inner];
        for (i, a) in inks.iter().enumerate() {
            for b in &inks[i + 1..] {
                assert_ne!(a, b, "a distinct hue at each corner");
            }
        }
        // Weights: bilinear, summing to one, the same at the edges' middles from either side.
        for (x, y) in [(-1.0, -1.0), (0.3, -0.7), (1.0, 0.2), (0.0, 0.0)] {
            assert!((weights(x, y).iter().sum::<f32>() - 1.0).abs() < 1e-6);
        }
        let top = corner(0.0, -1.0);
        assert!((top.bands - 0.5).abs() < 1e-6 && top.grain == 0.0, "half way along the top: half banded");
        // Small moves, small changes.
        let (a, b) = (corner(0.40, 0.90), corner(0.41, 0.90));
        assert!((a.inner.r - b.inner.r).abs() < 0.02 && (a.scan - b.scan).abs() < 0.02);
    }

    #[test]
    fn the_grain_is_a_fixed_pattern() {
        assert_eq!(hash(7, 1), hash(7, 1));
        assert_ne!(hash(7, 1), hash(8, 1));
        let mean = (0..10_000).map(|i| hash(i, 3)).sum::<f32>() / 10_000.0;
        assert!((mean - 0.5).abs() < 0.02, "spread evenly: {mean}");
    }

    /// WCAG's contrast ratio of text `a` (its alpha laid over `b`) on `b`.
    fn contrast(a: Color, b: Color) -> f32 {
        let a = Color::from_rgb(b.r + (a.r - b.r) * a.a, b.g + (a.g - b.g) * a.a, b.b + (a.b - b.b) * a.a);
        let lin = |c: f32| if c <= 0.04045 { c / 12.92 } else { ((c + 0.055) / 1.055).powf(2.4) };
        let l = |c: Color| 0.2126 * lin(c.r) + 0.7152 * lin(c.g) + 0.0722 * lin(c.b);
        let (x, y) = (l(a) + 0.05, l(b) + 0.05);
        x.max(y) / x.min(y)
    }

    #[test]
    fn at_the_edge_the_bloom_reaches_two_thirds_down_a_window_of_any_height_and_grows_smoothly() {
        // The wordmark's lowest stroke about a fifth of the way down.
        for h in [640.0, 900.0, 1400.0] {
            let bottom = h * 0.2;
            let far = far_for(h, bottom);
            assert!(far >= FAR_MIN);
            assert!(bottom + far >= h * 2.0 / 3.0, "{h}: reaches {} of {h}", bottom + far);
            assert!((far - FAR_REACH * (FAR_SHARE * h - bottom).max(FAR_MIN)).abs() < 1e-3, "twice the old reach");
            let g = at(GlowPos::of(1.0, 1.0)).unwrap().with_far(far);
            assert!((g.radius() - far).abs() < 1e-3, "the edge: all of it");
        }
        // Unknown window: as before.
        assert_eq!(far_for(0.0, 100.0), FAR_MIN);
        // Near the centre the small radius of before; between, it grows steadily.
        let far = far_for(1000.0, 200.0);
        let r = |d: f32| at(GlowPos::of(d, 0.0)).map_or(0.0, |g| g.with_far(far).radius());
        assert!(r(0.06) < 40.0, "near the centre: small ({})", r(0.06));
        let steps: Vec<f32> = (1..=20).map(|i| r(i as f32 / 20.0)).collect();
        // The midpoint lands near where the maximum used to (this window's old far: 540).
        let old_far = FAR_SHARE * 1000.0 - 200.0;
        assert!((r(0.5) / old_far - 1.0).abs() < 0.15, "midpoint {} vs old max {old_far}", r(0.5));
        assert!(steps.windows(2).all(|w| w[1] >= w[0] && w[1] - w[0] < 0.15 * far), "smooth: {steps:?}");
    }

    #[test]
    fn on_the_welcome_screen_the_text_over_the_strongest_glow_reads() {
        // The bloom's brightest (all its layers over the ground): the quote (dim text) and the
        // section labels (faint) over it.
        for dark in [true, false] {
            theme::install(if dark { theme::Palette::DARK } else { theme::Palette::LIGHT });
            for (x, y) in [(-1.0, -1.0), (1.0, -1.0), (-1.0, 1.0), (1.0, 1.0)] {
                let g = at(GlowPos::of(x, y)).unwrap();
                let a: f32 = layers(&g, g.strength()).iter().map(|l| l.1).sum();
                let bg = theme::background();
                let lit = Color::from_rgb(bg.r + (g.inner.r - bg.r) * a, bg.g + (g.inner.g - bg.g) * a, bg.b + (g.inner.b - bg.b) * a);
                let dim = contrast(theme::text_dim(), lit);
                let faint = contrast(theme::text_faint(), lit);
                eprintln!("{} ({x},{y}): dim {dim:.2} faint {faint:.2} (on the ground {:.2} {:.2})", if dark { "dark" } else { "light" }, contrast(theme::text_dim(), bg), contrast(theme::text_faint(), bg));
                assert!(dim >= 4.5, "the quote reads: {dim:.2}");
                assert!(faint >= 3.0, "the labels read: {faint:.2}");
            }
        }
        theme::install(theme::Palette::DARK);
    }

    #[test]
    fn on_the_main_screen_the_faintest_text_over_the_glow_reads_as_well_as_on_a_panel_today() {
        for dark in [true, false] {
            let p = if dark { theme::Palette::DARK } else { theme::Palette::LIGHT };
            theme::install(p);
            // The lowest contrast the faintest text has today: on the panels' ground (over the
            // background, translucent in dark mode).
            let (pf, bg) = (theme::panel_fill(), theme::background());
            let panel = Color::from_rgb(bg.r + (pf.r - bg.r) * pf.a, bg.g + (pf.g - bg.g) * pf.a, bg.b + (pf.b - bg.b) * pf.a);
            let today = contrast(theme::text_faint(), panel).min(contrast(theme::text_faint(), bg));
            for (x, y) in [(-1.0, -1.0), (1.0, -1.0), (-1.0, 1.0), (1.0, 1.0), (0.0, 1.0), (0.6, -0.2)] {
                let g = at(GlowPos::of(x, y)).unwrap();
                let over = contrast(theme::text_faint(), main_peak(&g));
                assert!(over >= today, "{} at ({x}, {y}): {over:.2} against {today:.2} on a panel", if dark { "dark" } else { "light" });
                let text = contrast(theme::text(), main_peak(&g));
                assert!(text >= 4.5, "the text itself reads: {text:.2}");
            }
        }
        theme::install(theme::Palette::DARK);
    }
}
