//! The welcome screen's wordmark: "tangents" in the owner's hand, as a neon tube on a vector
//! display. A thin bright core under soft halos (layered translucent strokes, as the canvas
//! shapes glow), its colour a gradient along the line that drifts slowly through the
//! instruments' cool inks, brighter at the line's ends.
//!
//! **The line** is hand-traced from a photo of the handwriting: a few strokes, each a list of
//! points the pen passed through, joined by cubic Béziers (Catmull-Rom: each point's tangent
//! runs from the point before to the point after). Design units are the photo's pixels, y down.
//! No font and no picture: only these points.
//!
//! **Bending.** A few handles sit on the line at irregular spots. Each carries an offset; every
//! point of the line moves by the sum of the offsets, each weighed by a Gaussian of the point's
//! distance from that handle (at rest), so the word bends like a heated tube rather than a
//! vertex moving alone. A handle follows the pointer exactly ([`bend_to`]). The offsets are the
//! app's (see `GalleryState`), for this run only.

use crate::ui::canvas::{ANCHOR_A, ANCHOR_R, ANCHOR_W};
use crate::ui::controls::{BEAD, BEAD_RING, BEAD_RING_W};
use crate::ui::theme::{self, fade};
use iced::widget::canvas::{self, Action, Event, Frame, Geometry, LineCap, LineJoin, Path, Stroke};
use iced::{Color, Point, Rectangle, Renderer, Size, Theme, mouse};
use std::cell::Cell;
use std::sync::OnceLock;

/// A point in design units.
pub type Pt = (f32, f32);

/// The strokes, as the pen went: points it passed through.
const STROKES: [&[Pt]; 4] = [
    // The first t's long crossbar, from its little hook on the left.
    &[
        (34.0, 108.0),
        (15.0, 116.0),
        (2.0, 134.0),
        (8.0, 156.0),
        (28.0, 168.0),
        (70.0, 169.0),
        (102.0, 160.0),
        (140.0, 151.0),
        (180.0, 142.0),
        (222.0, 134.0),
    ],
    // The first t's stem.
    &[(146.0, 4.0), (133.0, 55.0), (118.0, 110.0), (104.0, 165.0), (101.0, 205.0), (105.0, 246.0)],
    // One line: a, n, g (its deep loop), e, n, the second t's loop running into its bar, which
    // sweeps up into the s and its flourish.
    &[
        (354.0, 83.0),
        (332.0, 84.0),
        (298.0, 110.0),
        (262.0, 154.0),
        (232.0, 200.0),
        (228.0, 218.0),
        (244.0, 220.0),
        (274.0, 188.0),
        (310.0, 132.0),
        (334.0, 90.0),
        (326.0, 120.0),
        (316.0, 170.0),
        (310.0, 200.0),
        (316.0, 216.0),
        (332.0, 208.0),
        (362.0, 175.0),
        (400.0, 126.0),
        (426.0, 102.0),
        (420.0, 126.0),
        (408.0, 166.0),
        (398.0, 196.0),
        (410.0, 198.0),
        (440.0, 162.0),
        (475.0, 124.0),
        (500.0, 105.0),
        (496.0, 132.0),
        (490.0, 166.0),
        (492.0, 188.0),
        (508.0, 182.0),
        (540.0, 154.0),
        (575.0, 125.0),
        (607.0, 102.0),
        (585.0, 110.0),
        (562.0, 138.0),
        (554.0, 162.0),
        (566.0, 172.0),
        (588.0, 160.0),
        (608.0, 134.0),
        (606.0, 170.0),
        (592.0, 235.0),
        (565.0, 300.0),
        (536.0, 350.0),
        (516.0, 382.0),
        (510.0, 386.0),
        (518.0, 370.0),
        (538.0, 320.0),
        (570.0, 260.0),
        (605.0, 215.0),
        (640.0, 180.0),
        (665.0, 150.0),
        (688.0, 118.0),
        (694.0, 110.0),
        (686.0, 120.0),
        (670.0, 150.0),
        (656.0, 180.0),
        (655.0, 196.0),
        (670.0, 188.0),
        (710.0, 158.0),
        (745.0, 134.0),
        (760.0, 126.0),
        (756.0, 146.0),
        (750.0, 175.0),
        (746.0, 196.0),
        (760.0, 188.0),
        (790.0, 162.0),
        (820.0, 142.0),
        (828.0, 150.0),
        (830.0, 190.0),
        (832.0, 232.0),
        (842.0, 228.0),
        (870.0, 195.0),
        (900.0, 155.0),
        (904.0, 120.0),
        (902.0, 92.0),
        (910.0, 68.0),
        (932.0, 53.0),
        (954.0, 62.0),
        (962.0, 90.0),
        (961.0, 118.0),
        (970.0, 126.0),
        (1000.0, 122.0),
        (1040.0, 115.0),
        (1075.0, 100.0),
        (1102.0, 75.0),
        (1115.0, 55.0),
        (1120.0, 42.0),
        (1110.0, 36.0),
        (1103.0, 46.0),
        (1112.0, 62.0),
        (1140.0, 90.0),
        (1175.0, 132.0),
        (1205.0, 165.0),
        (1220.0, 192.0),
        (1215.0, 206.0),
        (1180.0, 211.0),
        (1140.0, 203.0),
        (1108.0, 188.0),
        (1086.0, 165.0),
        (1082.0, 145.0),
        (1095.0, 128.0),
        (1112.0, 120.0),
    ],
    // The second t's stem.
    &[(992.0, 7.0), (982.0, 50.0), (970.0, 110.0), (960.0, 160.0), (956.0, 186.0)],
];

/// The handles: (stroke, point) of [`STROKES`]. The crossbar's hook (the line's first end), the
/// a's foot, the bottom of the g's loop, the last n's shoulder, the second t's top, the s's far
/// curl, the s's tail (the free end of its inner curl: the long line's last point).
pub const HANDLES: [(usize, usize); 7] = [(0, 0), (2, 5), (2, 43), (2, 59), (3, 0), (2, 92), (2, STROKES[2].len() - 1)];

/// The handles' offsets (design units).
pub type Bend = [Pt; HANDLES.len()];

/// How far a handle's pull reaches (the Gaussian's deviation, design units).
pub const REACH: f32 = 110.0;
/// Points per Bézier segment when the line is flattened.
const STEPS: usize = 10;
/// The empty room around the word (design units).
const MARGIN: f32 = 24.0;
/// A handle's radius at rest, and how near the pointer takes it (pixels).
/// (How one looks: see [`RestRing`].) The pointer takes it this far from its centre.
const HANDLE_HIT: f32 = 10.0;
const _: () = assert!(HANDLE_HIT >= BEAD / 2.0 + 3.0, "the ring and a few points round it");
/// The gradient: how much of the colour cycle the line spans, and the cycle's length (s).
const SPAN: f32 = 0.55;
pub const CYCLE_S: f32 = 48.0;

/// The inks the gradient drifts through (a cycle): cyan, periwinkle, violet, lilac, pink.
const INKS: [Color; 5] = [
    Color::from_rgb8(0x7f, 0xe3, 0xff),
    Color::from_rgb8(0x7f, 0x9b, 0xff),
    Color::from_rgb8(0xa7, 0x7b, 0xff),
    Color::from_rgb8(0xc9, 0xa2, 0xff),
    Color::from_rgb8(0xff, 0x8f, 0xd8),
];

/// Stroke `s` as cubic Béziers through its points.
fn segments(points: &[Pt]) -> Vec<[Pt; 4]> {
    let at = |i: usize| points[i.min(points.len() - 1)];
    (0..points.len().saturating_sub(1))
        .map(|i| {
            let (a, b, c, d) = (at(i.saturating_sub(1)), at(i), at(i + 1), at(i + 2));
            [b, (b.0 + (c.0 - a.0) / 6.0, b.1 + (c.1 - a.1) / 6.0), (c.0 - (d.0 - b.0) / 6.0, c.1 - (d.1 - b.1) / 6.0), c]
        })
        .collect()
}

fn cubic([p0, p1, p2, p3]: [Pt; 4], t: f32) -> Pt {
    let u = 1.0 - t;
    let (a, b, c, d) = (u * u * u, 3.0 * u * u * t, 3.0 * u * t * t, t * t * t);
    (a * p0.0 + b * p1.0 + c * p2.0 + d * p3.0, a * p0.1 + b * p1.1 + c * p2.1 + d * p3.1)
}

/// The line at rest, flattened: each stroke's points.
pub fn rest() -> &'static [Vec<Pt>] {
    static REST: OnceLock<Vec<Vec<Pt>>> = OnceLock::new();
    REST.get_or_init(|| {
        STROKES
            .iter()
            .map(|s| {
                let mut out = vec![s[0]];
                for seg in segments(s) {
                    out.extend((1..=STEPS).map(|k| cubic(seg, k as f32 / STEPS as f32)));
                }
                out
            })
            .collect()
    })
}

/// The line at rest as an SVG path (design units, whole ones), for the phone's page.
pub fn svg_path() -> String {
    let mut out = String::new();
    for s in STROKES {
        out += &format!("M{:.0} {:.0}", s[0].0, s[0].1);
        for [_, b, c, d] in segments(s) {
            out += &format!("C{:.0} {:.0} {:.0} {:.0} {:.0} {:.0}", b.0, b.1, c.0, c.1, d.0, d.1);
        }
    }
    out
}

/// The word's box at rest: (left top, right bottom).
pub fn extent() -> (Pt, Pt) {
    rest()
        .iter()
        .flatten()
        .fold(((f32::MAX, f32::MAX), (f32::MIN, f32::MIN)), |(lo, hi), p| ((lo.0.min(p.0), lo.1.min(p.1)), (hi.0.max(p.0), hi.1.max(p.1))))
}

/// How far along the whole line (0 to 1, at rest) handle `i` sits.
fn handle_along(i: usize) -> f32 {
    let len = |s: &[Pt]| s.windows(2).map(|w| ((w[1].0 - w[0].0).powi(2) + (w[1].1 - w[0].1).powi(2)).sqrt()).sum::<f32>();
    let line = rest();
    let total = line.iter().map(|s| len(s)).sum::<f32>().max(1.0);
    let (s, k) = HANDLES[i];
    let before: f32 = line[..s].iter().map(|s| len(s)).sum();
    (before + len(&line[s][..=k * STEPS])) / total
}

/// Handle `i` at rest.
pub fn handle_rest(i: usize) -> Pt {
    let (s, k) = HANDLES[i];
    STROKES[s][k]
}

/// Handle `j`'s pull on a point at `p` (at rest): 1 at the handle, fading with distance.
fn weight(j: usize, p: Pt) -> f32 {
    let h = handle_rest(j);
    let d2 = (p.0 - h.0).powi(2) + (p.1 - h.1).powi(2);
    (-d2 / (2.0 * REACH * REACH)).exp()
}

/// Where the point at rest `p` is with `bend`.
pub fn moved(bend: &Bend, p: Pt) -> Pt {
    bend.iter().enumerate().fold(p, |q, (j, o)| {
        let w = weight(j, p);
        (q.0 + w * o.0, q.1 + w * o.1)
    })
}

/// The line with `bend`.
pub fn bent(bend: &Bend) -> Vec<Vec<Pt>> {
    rest().iter().map(|s| s.iter().map(|p| moved(bend, *p)).collect()).collect()
}

/// Handle `i` with `bend` (on the line, as it moved).
pub fn handle_at(bend: &Bend, i: usize) -> Pt {
    moved(bend, handle_rest(i))
}

/// Moves handle `i` to `to` (the others' offsets kept): its offset is what is left once theirs
/// pull it.
pub fn bend_to(bend: &mut Bend, i: usize, to: Pt) {
    let h = handle_rest(i);
    let others = bend.iter().enumerate().filter(|(j, _)| *j != i).fold((0.0, 0.0), |a, (j, o)| {
        let w = weight(j, h);
        (a.0 + w * o.0, a.1 + w * o.1)
    });
    bend[i] = (to.0 - h.0 - others.0, to.1 - h.1 - others.1);
}

/// The ink at `x` along the cycle (wraps).
pub fn ink(x: f32) -> Color {
    let x = x.rem_euclid(1.0) * INKS.len() as f32;
    let i = x.floor() as usize % INKS.len();
    let (a, b, t) = (INKS[i], INKS[(i + 1) % INKS.len()], x.fract());
    // Smoothstep between inks: no visible kinks where one gives way to the next.
    let t = t * t * (3.0 - 2.0 * t);
    Color::from_rgb(a.r + (b.r - a.r) * t, a.g + (b.g - a.g) * t, a.b + (b.b - a.b) * t)
}

/// What a drag on a handle says: handle `i` to `to` (design units).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Moved {
    pub handle: usize,
    pub to: Pt,
}

/// What the wordmark says: a handle moved, or a double click on the line or a handle (the
/// shape back to rest).
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum MarkInput {
    Moved(Moved),
    Reset,
}

/// Two presses within this make a double click.
const DOUBLE: std::time::Duration = std::time::Duration::from_millis(350);
/// How near the line a double click counts as on it (canvas pixels).
const LINE_HIT: f32 = 18.0;

/// The wordmark: the line with `bend`, its gradient at `phase` (seconds). `handles`: its handles
/// shown and draggable (the welcome screen's); without, a still picture (the credits' small
/// logo). `weight` scales the tube's strokes and glows (1: the welcome screen's).
pub struct Wordmark<'a> {
    pub bend: &'a Bend,
    pub phase: f32,
    pub handles: bool,
    pub weight: f32,
    /// Its glow onto the background (the welcome screen's glow pad; see `ui::glow`).
    pub glow: Option<crate::ui::glow::Glow>,
    /// The window's size (zero: unknown). A handle may be dragged anywhere in the window (only
    /// kept inside it, so it can always be grabbed again), and the glow's reach scales with
    /// its height (see `ui::glow::far_for`).
    pub window: Size,
    /// Told where the canvas was last drawn (its bounds in the window), if given.
    pub seen: Option<&'a std::cell::Cell<Rectangle>>,
    /// The line and its handles are away: a screen change's lead draws them over the screens
    /// (see `app::lead`); only the glow stays.
    pub away: bool,
}

/// The outer handles: the crossbar's hook on the left (the first stroke's free end), the s's far
/// curl on the right (mid-stroke), the s's tail (the long line's free end, inside the s).
pub const LEFT_HANDLE: usize = 0;
#[cfg(test)]
pub const RIGHT_HANDLE: usize = 5;
pub const TAIL_HANDLE: usize = 6;

/// Design units to the window, for a wordmark canvas at `bounds` (in the window).
pub fn window_of(bounds: Rectangle, p: Pt) -> Point {
    let q = Wordmark::screen(bounds.size(), p);
    Point::new(bounds.x + q.x, bounds.y + q.y)
}

/// The window to design units, for a wordmark canvas at `bounds`.
pub fn design_of(bounds: Rectangle, p: Point) -> Pt {
    Wordmark::design(bounds.size(), Point::new(p.x - bounds.x, p.y - bounds.y))
}

/// Handle `i`'s ink at `phase` (its place along the line's gradient).
pub fn handle_ink(phase: f32, i: usize) -> Color {
    ink(phase / CYCLE_S + SPAN * handle_along(i))
}

/// A handle at rest: a ring; on paper filled with the ground, in the dark open (the line and the
/// page show through it).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RestRing {
    /// The radius of the ring's line (its middle), and the line's width.
    pub r: f32,
    pub w: f32,
    pub ink: Color,
    pub fill: Option<Color>,
}

/// In the dark the ring of a canvas shape's handle (see `canvas::ANCHOR_R`), nothing in it; on paper the
/// mixer's bead (`controls::bead`).
pub fn rest_ring() -> RestRing {
    if theme::is_dark() {
        RestRing { r: ANCHOR_R, w: ANCHOR_W, ink: fade(theme::text(), ANCHOR_A), fill: None }
    } else {
        RestRing { r: (BEAD - BEAD_RING_W) / 2.0, w: BEAD_RING_W, ink: theme::ink(BEAD_RING as u8), fill: Some(theme::background()) }
    }
}

impl RestRing {
    /// Draws it round `p`, `k` strong (0 … 1).
    pub fn draw(self, f: &mut Frame, p: Point, k: f32) {
        if let Some(c) = self.fill {
            f.fill(&Path::circle(p, self.r), fade(c, k));
        }
        f.stroke(&Path::circle(p, self.r), Stroke { width: self.w, ..Stroke::default().with_color(fade(self.ink, self.ink.a * k)) });
    }
}

/// The handles at rest (see [`rest_ring`]), but `skip`, on a canvas `size` big.
pub fn draw_beads(f: &mut Frame, size: Size, bend: &Bend, skip: Option<usize>) {
    let ring = rest_ring();
    for i in (0..HANDLES.len()).filter(|i| Some(*i) != skip) {
        let p = Wordmark::screen(size, handle_at(bend, i));
        ring.draw(f, p, 1.0);
    }
}

/// Where handle `i` of `bend` is in the window, for a wordmark drawn at `bounds`.
#[cfg(test)]
pub fn handle_in_window(bend: &Bend, i: usize, bounds: Rectangle) -> Point {
    let p = Wordmark::screen(bounds.size(), handle_at(bend, i));
    Point::new(bounds.x + p.x, bounds.y + p.y)
}

#[derive(Default)]
pub struct State {
    hover: Option<usize>,
    drag: Option<usize>,
    /// The last press on the line or a handle (for a double click).
    pressed: Option<std::time::Instant>,
    line: canvas::Cache,
    bloom: canvas::Cache,
    /// What the cached bloom was drawn for: the glow, the offsets, the theme's generation.
    bloomed: std::cell::RefCell<Option<(crate::ui::glow::Glow, Bend, u64)>>,
    /// What the cached line was drawn for: the phase, the offsets, the theme's generation.
    drawn: Cell<Option<(f32, Bend, u64)>>,
}

/// Design units to the canvas: (scale, offset), the word centred.
fn fit(size: Size) -> (f32, Pt) {
    let ((x0, y0), (x1, y1)) = extent();
    let (w, h) = (x1 - x0 + 2.0 * MARGIN, y1 - y0 + 2.0 * MARGIN);
    let k = (size.width / w).min(size.height / h).max(1e-3);
    (k, ((size.width - k * (x1 - x0)) / 2.0 - k * x0, (size.height - k * (y1 - y0)) / 2.0 - k * y0))
}

impl Wordmark<'_> {
    fn screen(size: Size, p: Pt) -> Point {
        let (k, o) = fit(size);
        Point::new(o.0 + k * p.0, o.1 + k * p.1)
    }

    fn design(size: Size, p: Point) -> Pt {
        let (k, o) = fit(size);
        ((p.x - o.0) / k, (p.y - o.1) / k)
    }

    /// Where a handle may go, in canvas pixels for a canvas at `bounds`: the window (less half a
    /// bead, so it stays whole and grabbable), or the canvas when the window is not known.
    fn room(&self, bounds: Rectangle) -> Rectangle {
        let r = BEAD / 2.0;
        if self.window.width <= 0.0 || self.window.height <= 0.0 {
            return Rectangle::new(Point::ORIGIN, bounds.size());
        }
        Rectangle {
            x: r - bounds.x,
            y: r - bounds.y,
            width: (self.window.width - 2.0 * r).max(0.0),
            height: (self.window.height - 2.0 * r).max(0.0),
        }
    }

    /// The window as the canvas sees it (what is drawn may reach anywhere in it).
    fn drawable(&self, bounds: Rectangle) -> Rectangle {
        if self.window.width <= 0.0 || self.window.height <= 0.0 {
            return Rectangle::new(Point::ORIGIN, bounds.size());
        }
        Rectangle { x: -bounds.x, y: -bounds.y, width: self.window.width.max(bounds.x + bounds.width), height: self.window.height.max(bounds.y + bounds.height) }
    }

    /// Whether `p` (canvas pixels) is on the line.
    fn on_line(&self, size: Size, p: Point) -> bool {
        bent(self.bend).iter().flatten().any(|q| Self::screen(size, *q).distance(p) <= LINE_HIT)
    }

    /// The handle under `p` (canvas pixels), the nearest.
    fn handle_under(&self, size: Size, p: Point) -> Option<usize> {
        (0..HANDLES.len())
            .map(|i| (i, Self::screen(size, handle_at(self.bend, i)).distance(p)))
            .filter(|(_, d)| *d <= HANDLE_HIT)
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .map(|(i, _)| i)
    }

    fn draw_line(&self, f: &mut Frame, size: Size) {
        draw_tube(f, size, self.bend, self.phase, self.weight);
    }
}

/// The line with `bend`, its gradient at `phase`, its strokes and glows scaled by `wt`, on a
/// canvas `size` big (the welcome screen's wordmark, and the lead's and the way-back dot's
/// share of it: see `app::lead`).
pub fn draw_tube(f: &mut Frame, size: Size, bend: &Bend, phase: f32, wt: f32) {
    let line = bent(bend);
    let (runs, total) = runs(&line);
    draw_strokes(f, size, &line, &runs, total, phase, wt);
}

/// A polyline's length (design units).
pub fn length(s: &[Pt]) -> f32 {
    s.windows(2).map(|w| ((w[1].0 - w[0].0).powi(2) + (w[1].1 - w[0].1).powi(2)).sqrt()).sum()
}

/// Where along the whole line each stroke starts, and the line's length: the gradient's span.
pub fn runs(line: &[Vec<Pt>]) -> (Vec<f32>, f32) {
    let mut run = 0.0;
    let starts = line
        .iter()
        .map(|s| {
            let at = run;
            run += length(s);
            at
        })
        .collect();
    (starts, run.max(1.0))
}

/// The ink `along` the line (of `total`) at `phase`: the gradient, also past the word's ends.
pub fn ink_along(phase: f32, along: f32, total: f32) -> Color {
    ink(phase / CYCLE_S + SPAN * along / total.max(1.0))
}

/// The tube through `line`'s strokes (design units), each stroke's gradient starting `runs` along
/// a line `total` long (a line grown out past an end carries the gradient on: see `app::lead`).
pub fn draw_strokes(f: &mut Frame, size: Size, line: &[Vec<Pt>], runs: &[f32], total: f32, phase: f32, wt: f32) {
    {
        let shift = phase / CYCLE_S;
        let style = |w: f32, c: Color| Stroke { width: w * wt, line_cap: LineCap::Butt, line_join: LineJoin::Round, ..Stroke::default().with_color(c) };
        for (stroke, start) in line.iter().zip(runs) {
            if stroke.len() < 2 {
                continue;
            }
            let mut run = *start;
            let pts: Vec<Point> = stroke.iter().map(|p| Wordmark::screen(size, *p)).collect();
            let mut along = vec![run];
            for w in stroke.windows(2) {
                run += ((w[1].0 - w[0].0).powi(2) + (w[1].1 - w[0].1).powi(2)).sqrt();
                along.push(run);
            }
            // In short runs, each in its own ink (the halos and the core alike).
            let mut i = 0;
            while i + 1 < pts.len() {
                let j = (i + 6).min(pts.len() - 1);
                let c = ink(shift + SPAN * along[(i + j) / 2] / total);
                let light = !crate::ui::theme::is_dark();
                let path = Path::new(|b| {
                    b.move_to(pts[i]);
                    for p in &pts[i + 1..=j] {
                        b.line_to(*p);
                    }
                });
                if light {
                    // On paper: a saturated ink line with a gentle shadow of its colour.
                    let d = crate::ui::theme::deepen(c);
                    for (w, a) in [(9.0, 0.06), (4.6, 0.12)] {
                        f.stroke(&path, style(w, fade(d, a)));
                    }
                    f.stroke(&path, style(2.0, d));
                    i = j;
                    continue;
                }
                for (w, a) in [(11.0, 0.04), (6.0, 0.08), (3.2, 0.2)] {
                    f.stroke(&path, style(w, fade(c, a)));
                }
                f.stroke(&path, style(1.6, mix(c, Color::WHITE, 0.35)));
                i = j;
            }
            // The tube's ends glow a little brighter.
            for (k, p) in [(0, pts[0]), (pts.len() - 1, pts[pts.len() - 1])] {
                let c = ink(shift + SPAN * along[k] / total);
                let (c, core) = if crate::ui::theme::is_dark() {
                    (c, mix(c, Color::WHITE, 0.6))
                } else {
                    let d = crate::ui::theme::deepen(c);
                    (d, crate::ui::theme::flash(d, 0.5))
                };
                f.fill(&Path::circle(p, 5.0 * wt), fade(c, 0.12));
                f.fill(&Path::circle(p, 1.6 * wt), core);
            }
        }
    }
}

fn mix(a: Color, b: Color, t: f32) -> Color {
    Color::from_rgb(a.r + (b.r - a.r) * t, a.g + (b.g - a.g) * t, a.b + (b.b - a.b) * t)
}

impl canvas::Program<MarkInput> for Wordmark<'_> {
    type State = State;

    fn update(&self, state: &mut State, event: &Event, bounds: Rectangle, cursor: mouse::Cursor) -> Option<Action<MarkInput>> {
        if !self.handles || self.away {
            return None;
        }
        let size = bounds.size();
        match event {
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)) => {
                // A drag whose release was lost (outside the window) ends here.
                state.drag = None;
                // Only a handle (or the line, for a double click) takes the press: elsewhere it
                // moves the window (beneath). Handles may lie outside the canvas.
                let p = cursor.position_from(bounds.position()).filter(|_| cursor.position().is_some())?;
                let handle = self.handle_under(size, p);
                let on_line = handle.is_none() && cursor.position_in(bounds).is_some() && self.on_line(size, p);
                if handle.is_none() && !on_line {
                    state.pressed = None;
                    return None;
                }
                let now = std::time::Instant::now();
                if state.pressed.is_some_and(|t| now.saturating_duration_since(t) <= DOUBLE) {
                    state.pressed = None;
                    return Some(Action::publish(MarkInput::Reset).and_capture());
                }
                state.pressed = Some(now);
                // A single press on the line still moves the window (not taken).
                let i = handle?;
                state.drag = Some(i);
                Some(Action::request_redraw().and_capture())
            }
            Event::Mouse(mouse::Event::CursorMoved { .. }) if state.drag.is_some() => {
                let i = state.drag?;
                // Held on over the tiles (a layer above, see `app::gallery`): the drag goes on.
                let p = cursor.land().position_from(bounds.position())?;
                // Anywhere in the window (kept inside it, see `room`).
                let room = self.room(bounds);
                let p = Point::new(p.x.clamp(room.x, room.x + room.width), p.y.clamp(room.y, room.y + room.height));
                Some(Action::publish(MarkInput::Moved(Moved { handle: i, to: Self::design(size, p) })).and_capture())
            }
            Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)) if state.drag.is_some() => {
                state.drag = None;
                Some(Action::request_redraw().and_capture())
            }
            Event::Mouse(mouse::Event::CursorMoved { .. } | mouse::Event::CursorLeft) => {
                let hover = cursor.position_from(bounds.position()).filter(|_| cursor.position().is_some()).and_then(|p| self.handle_under(size, p));
                (hover != state.hover).then(|| {
                    state.hover = hover;
                    Action::request_redraw()
                })
            }
            _ => None,
        }
    }

    fn draw(&self, state: &State, renderer: &Renderer, _theme: &Theme, bounds: Rectangle, _cursor: mouse::Cursor) -> Vec<Geometry> {
        if let Some(c) = self.seen {
            c.set(bounds);
        }
        let size = bounds.size();
        let key = (self.phase, *self.bend, theme::generation());
        if state.drawn.get() != Some(key) {
            state.line.clear();
            state.drawn.set(Some(key));
        }
        // Drawn over the whole window: a handle may have taken the line outside the canvas.
        let room = self.drawable(bounds);
        let line = state.line.draw_with_bounds(renderer, room, |f| self.draw_line(f, size));
        // The glow under the line (static: drawn again only when it, the bend or the theme
        // changes). Not clipped to the canvas: it spreads onto the screen round it.
        let bloom = self.glow.map(|g| {
            let strokes: Vec<Vec<Point>> = bent(self.bend).iter().map(|s| s.iter().map(|p| Self::screen(size, *p)).collect()).collect();
            // At the pad's edge it reaches about two thirds down the window (see `glow::far_for`).
            let bottom = bounds.y + strokes.iter().flatten().map(|p| p.y).fold(0.0, f32::max);
            let g = g.with_far(crate::ui::glow::far_for(self.window.height, bottom));
            let key = Some((g, *self.bend, theme::generation()));
            if *state.bloomed.borrow() != key {
                state.bloom.clear();
                *state.bloomed.borrow_mut() = key;
            }
            state.bloom.draw_with_bounds(renderer, crate::ui::glow::reach_of(&strokes, &g), |f| crate::ui::glow::bloom(f, &strokes, &g))
        });
        let mut out: Vec<Geometry> = bloom.into_iter().collect();
        if self.away {
            return out;
        }
        out.push(line);
        if !self.handles {
            return out;
        }
        let mut f = Frame::with_bounds(renderer, room);
        // The handles: at rest a ring (see `rest_ring`); under the pointer or held, lit in the line's ink there, glowing.
        let r = BEAD / 2.0;
        let lit = state.hover.or(state.drag);
        draw_beads(&mut f, size, self.bend, lit);
        if let Some(i) = lit {
            let p = Self::screen(size, handle_at(self.bend, i));
            let c = handle_ink(self.phase, i);
            f.fill(&Path::circle(p, r + 5.0), fade(c, 0.12));
            f.fill(&Path::circle(p, r + 2.5), fade(c, 0.3));
            f.fill(&Path::circle(p, r), c);
        }
        out.push(f.into_geometry());
        out
    }

    fn mouse_interaction(&self, state: &State, bounds: Rectangle, cursor: mouse::Cursor) -> mouse::Interaction {
        if !self.handles {
            mouse::Interaction::default()
        } else if state.drag.is_some() {
            mouse::Interaction::Grabbing
        } else if cursor.position_from(bounds.position()).filter(|_| cursor.position().is_some()).and_then(|p| self.handle_under(bounds.size(), p)).is_some() {
            mouse::Interaction::Grab
        } else {
            mouse::Interaction::default()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_handle_at_rest_is_an_open_white_ring_in_the_dark_and_the_mixers_bead_on_paper() {
        theme::install(theme::Palette::DARK);
        assert_eq!(rest_ring(), RestRing { r: ANCHOR_R, w: ANCHOR_W, ink: fade(theme::text(), ANCHOR_A), fill: None });
        theme::install(theme::Palette::LIGHT);
        assert_eq!((rest_ring().r + rest_ring().w / 2.0, rest_ring().fill), (BEAD / 2.0, Some(theme::background())));
        theme::install(theme::Palette::DARK);
    }

    fn dist(a: Pt, b: Pt) -> f32 {
        ((a.0 - b.0).powi(2) + (a.1 - b.1).powi(2)).sqrt()
    }

    #[test]
    fn handles_know_their_place_along_the_line() {
        // Their place along the line (for their ink when lit): in order along the one long line.
        let along: Vec<f32> = [1, 2, 3, 5, 6].iter().map(|i| handle_along(*i)).collect();
        assert!(along.windows(2).all(|w| w[0] < w[1]) && along.iter().all(|a| (0.0..=1.0).contains(a)), "{along:?}");
        assert!(handle_along(0) < 0.01, "the hook starts the line");
        // The outer handles that lead (see `app::lead`) are free ends of strokes: the hook is the
        // crossbar's first point, the tail the long line's last (the s's inner curl).
        assert_eq!(HANDLES[LEFT_HANDLE], (0, 0));
        assert_eq!(HANDLES[TAIL_HANDLE], (2, STROKES[2].len() - 1));
        assert_eq!(handle_rest(TAIL_HANDLE), (1112.0, 120.0));
        let line = rest();
        assert_eq!(*line[2].last().unwrap(), handle_rest(TAIL_HANDLE));
        assert_eq!(line[0][0], handle_rest(LEFT_HANDLE));
    }

    #[test]
    fn the_line_is_a_few_connected_strokes_inside_its_box() {
        let line = rest();
        assert_eq!(line.len(), STROKES.len());
        let ((x0, y0), (x1, y1)) = extent();
        assert!(x1 - x0 > 3.0 * (y1 - y0) * 0.9 && y1 - y0 > 300.0, "a word's proportions: {x0} {y0} {x1} {y1}");
        for s in line {
            assert!(s.len() > STEPS, "a stroke, not a dot");
            // Connected: no jump between neighbours longer than a short step.
            assert!(s.windows(2).all(|w| dist(w[0], w[1]) < 30.0), "connected");
            assert!(s.iter().all(|p| p.0.is_finite() && p.1.is_finite()));
        }
        // Each handle sits on the line.
        for i in 0..HANDLES.len() {
            let h = handle_rest(i);
            assert!(line.iter().flatten().any(|p| dist(*p, h) < 0.01), "handle {i} on the line");
        }
    }

    #[test]
    fn a_dragged_handle_moves_near_points_more_than_far_ones() {
        let mut bend = Bend::default();
        let h = handle_rest(2);
        bend_to(&mut bend, 2, (h.0 + 40.0, h.1 - 60.0));
        let at = handle_at(&bend, 2);
        assert!(dist(at, (h.0 + 40.0, h.1 - 60.0)) < 1e-3, "the handle follows the pointer");
        let shifts: Vec<(f32, f32)> = rest().iter().flatten().map(|p| (dist(*p, h), dist(*p, moved(&bend, *p)))).collect();
        let near = shifts.iter().filter(|(d, _)| *d < 30.0).map(|s| s.1).fold(f32::MAX, f32::min);
        let mid = shifts.iter().filter(|(d, _)| (150.0..200.0).contains(d)).map(|s| s.1).fold(0.0, f32::max);
        let far = shifts.iter().filter(|(d, _)| *d > 500.0).map(|s| s.1).fold(0.0, f32::max);
        assert!(near > 50.0 && mid < near && mid > 5.0 && far < 0.01, "{near} {mid} {far}");
        // A second handle, the first kept where it was put.
        let h4 = handle_rest(4);
        bend_to(&mut bend, 4, (h4.0 - 30.0, h4.1 + 20.0));
        assert!(dist(handle_at(&bend, 4), (h4.0 - 30.0, h4.1 + 20.0)) < 1e-3);
        assert!(dist(handle_at(&bend, 2), at) < 1e-3, "far apart: the first does not move");
    }

    #[test]
    fn the_gradient_wraps_and_stays_in_the_inks() {
        for k in 0..100 {
            let x = k as f32 / 37.0 - 1.0;
            let c = ink(x);
            assert!(c.r >= 0.49 && c.b >= 0.84, "cool inks only: {c:?}");
        }
        let (a, b) = (ink(0.0), ink(1.0));
        assert!((a.r - b.r).abs() < 1e-5 && (a.g - b.g).abs() < 1e-5);
    }

    #[test]
    fn a_handle_may_go_anywhere_in_the_window_but_not_out_of_it() {
        let bend = Bend::default();
        let mark = Wordmark { bend: &bend, phase: 0.0, handles: true, weight: 1.0, glow: None, window: Size::new(1200.0, 800.0), seen: None, away: false };
        // The canvas: the window's top third, inset.
        let canvas = Rectangle { x: 100.0, y: 40.0, width: 1000.0, height: 220.0 };
        let room = mark.room(canvas);
        // Canvas pixels: the window's corners (less half a bead), far outside the canvas.
        assert!((room.x - (BEAD / 2.0 - 100.0)).abs() < 1e-3 && (room.y - (BEAD / 2.0 - 40.0)).abs() < 1e-3);
        assert!((room.x + room.width + canvas.x - (1200.0 - BEAD / 2.0)).abs() < 1e-3);
        assert!((room.y + room.height + canvas.y - (800.0 - BEAD / 2.0)).abs() < 1e-3, "down to the window's bottom");
        assert!(room.y + room.height > canvas.height * 2.0, "well below the canvas");
        // What is drawn may reach the whole window.
        let d = mark.drawable(canvas);
        assert_eq!((d.x, d.y), (-100.0, -40.0));
        assert!(d.width >= 1200.0 && d.height >= 800.0);
        // The window not known: the canvas, as before.
        let lost = Wordmark { window: Size::ZERO, ..mark };
        assert_eq!(lost.room(canvas), Rectangle::new(Point::ORIGIN, canvas.size()));
    }

    #[test]
    fn it_fits_any_size_centred() {
        for size in [Size::new(900.0, 260.0), Size::new(300.0, 300.0)] {
            let ((x0, y0), (x1, y1)) = extent();
            let (a, b) = (Wordmark::screen(size, (x0, y0)), Wordmark::screen(size, (x1, y1)));
            assert!(a.x >= 0.0 && a.y >= 0.0 && b.x <= size.width && b.y <= size.height);
            assert!(((a.x + b.x) / 2.0 - size.width / 2.0).abs() < 0.5 && ((a.y + b.y) / 2.0 - size.height / 2.0).abs() < 0.5);
        }
    }
}
