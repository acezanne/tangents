//! Canvas geometry: where beats and scale degrees are on screen, and back.
//!
//! Time runs on the shared [`Viewport`] (so the canvas lines up with the drums and the lane);
//! pitch is one evenly spaced horizontal line per scale degree, higher degrees higher up. The
//! canvas spans [`OCTAVES_BELOW`] octaves under degree 0 (the root in octave 3) to
//! [`OCTAVES_ABOVE`] over it and scrolls vertically; the bar ruler sits on top as in the piano roll.
//!
//! [`pick`] says what the select tool would take hold of under the pointer (a handle, an
//! anchor, a box handle, a shape or nothing): the canvas uses it for hover feedback and the app for
//! presses, so both always agree.

use crate::model::notes::RULER_H;
use crate::model::note_grips::Handle;
use crate::model::shapes::{self, Pt, Shape, Side};
use crate::model::transform::{self, Affine, BoxHandle, Rect};
use crate::model::viewport::{GUTTER, Viewport};

pub const OCTAVES_BELOW: i64 = 3;
pub const OCTAVES_ABOVE: i64 = 4;
/// Room above the top line and below the bottom one.
pub const PAD: f32 = 10.0;
/// How near (points) the pointer must be to a shape's path to pick it.
pub const HIT_TOL: f32 = 6.0;
/// How near to an anchor, a handle or a box handle.
pub const GRIP_TOL: f32 = 7.0;
/// How near to a note handle (its ring, a little larger than an anchor's mark; it grew a point
/// with the ring, see `ui::note_mark::RING_R`; before: 8), and to the grip at the end of its
/// length line (a little dot now, taken as far off as the bar was).
pub const NOTE_TOL: f32 = 9.0;
pub const NOTE_END_TOL: f32 = 6.0;
/// The grip at the end of a note handle's length line is never nearer its ring than this (a
/// short note at a far zoom still has an end to take hold of).
pub const NOTE_END_MIN: f32 = 14.0;
/// A note handle's slide handles at rest (see `app::slides`): short arcs this far from the
/// ring's centre (clear of the ring's own reach, [`NOTE_TOL`]), centred this many degrees round
/// from straight down, either side; and how near to one the pointer must be.
pub const SLIDE_R: f32 = 12.0;
pub const SLIDE_DEG: f32 = 32.0;
pub const SLIDE_TOL: f32 = 4.5;
/// A slide's handle sits this far under its stretch's end.
pub const SLIDE_END_DROP: f32 = 14.0;
/// The rotate knob stays below this (clear of the ruler), else it goes under the box.
pub const KNOB_TOP: f32 = RULER_H + 6.0;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CanvasView {
    pub vp: Viewport,
    pub scroll_y: f32,
    /// Distance between pitch lines.
    pub row_h: f32,
    /// Degrees per octave of the current scale.
    pub degrees: i64,
    /// The arrangement's length (beats; 0: not known): a shape that goes round its end
    /// (`Shape::wrap`) shows again that much earlier.
    pub wrap: f64,
}

/// The shape of `shapes` under `p` that `usable` allows, the topmost: a shape that goes round
/// the arrangement's end is also taken by its part that shows at the start.
pub fn hit(v: CanvasView, shapes: &[Shape], p: (f32, f32), usable: impl Fn(&Shape) -> bool) -> Option<usize> {
    let to = move |q: Pt| v.to_screen(q);
    let echo = (v.wrap * f64::from(v.vp.px_per_beat)) as f32;
    let round = |s: &Shape| s.wrap && echo > 0.0 && shapes::hits(s, (p.0 + echo, p.1), HIT_TOL, to);
    shapes.iter().enumerate().rev().find(|(_, s)| usable(s) && (shapes::hits(s, p, HIT_TOL, to) || round(s))).map(|(i, _)| i)
}

impl CanvasView {
    pub fn top(&self) -> i64 {
        OCTAVES_ABOVE * self.degrees.max(1)
    }

    pub fn bottom(&self) -> i64 {
        -OCTAVES_BELOW * self.degrees.max(1)
    }

    pub fn y_of(&self, d: f64) -> f32 {
        RULER_H + PAD + (self.top() as f64 - d) as f32 * self.row_h - self.scroll_y
    }

    pub fn d_at(&self, y: f32) -> f64 {
        self.top() as f64 - f64::from((y - RULER_H - PAD + self.scroll_y) / self.row_h)
    }

    pub fn x_of(&self, t: f64) -> f32 {
        GUTTER + t as f32 * self.vp.px_per_beat - self.vp.scroll_x
    }

    pub fn t_at(&self, x: f32) -> f64 {
        f64::from((x - GUTTER + self.vp.scroll_x) / self.vp.px_per_beat)
    }

    pub fn to_screen(self, p: Pt) -> (f32, f32) {
        (self.x_of(p.t), self.y_of(p.d))
    }

    pub fn to_pt(self, x: f32, y: f32) -> Pt {
        Pt::new(self.t_at(x), self.d_at(y))
    }

    /// The canvas-to-screen map as an affine map (for transforms worked out on the screen).
    pub fn affine(self) -> Affine {
        let x0 = f64::from(GUTTER - self.vp.scroll_x);
        let y0 = f64::from(RULER_H + PAD - self.scroll_y) + self.top() as f64 * f64::from(self.row_h);
        Affine { a: f64::from(self.vp.px_per_beat), b: 0.0, c: 0.0, d: -f64::from(self.row_h), e: x0, f: y0 }
    }

    /// The screen box around the paths of the selected shapes. None with a shape among them
    /// that goes round the arrangement's end (it shows in two parts: no one box holds it; it
    /// is moved by its path and edited by its note handles).
    pub fn sel_rect(self, shapes: &[Shape], sel: &[usize]) -> Option<Rect> {
        if self.wrap > 0.0 && sel.iter().filter_map(|i| shapes.get(*i)).any(|s| s.wrap) {
            return None;
        }
        let (t0, t1, d0, d1) = transform::bounds(sel.iter().filter_map(|i| shapes.get(*i)))?;
        let (x0, y1) = self.to_screen(Pt::new(t0, d0));
        let (x1, y0) = self.to_screen(Pt::new(t1, d1));
        Some(Rect { x0: f64::from(x0), y0: f64::from(y0), x1: f64::from(x1), y1: f64::from(y1) })
    }

    fn content_h(&self) -> f32 {
        (self.top() - self.bottom()) as f32 * self.row_h + 2.0 * PAD
    }

    pub fn max_scroll_y(&self, view_h: f32) -> f32 {
        (self.content_h() - (view_h - RULER_H).max(0.0)).max(0.0)
    }

    /// The scroll that brings degrees `lo..=hi` into a canvas `view_h` tall, if they are not all
    /// in view (see [`crate::model::mix::scroll_to_show`]).
    pub fn showing(&self, lo: f64, hi: f64, view_h: f32) -> Option<f32> {
        let vis = (view_h - RULER_H).max(0.0);
        let y = |d: f64| (self.top() as f64 - d) as f32 * self.row_h + PAD;
        crate::model::mix::scroll_to_show(y(hi), y(lo), self.scroll_y, vis).map(|s| s.clamp(0.0, self.max_scroll_y(view_h)))
    }

    /// The scroll that centres degrees `lo..=hi` in a canvas `view_h` tall.
    pub fn centred_on(&self, lo: f64, hi: f64, view_h: f32) -> f32 {
        let vis = (view_h - RULER_H).max(0.0);
        let mid = (self.top() as f64 - (lo + hi) / 2.0) as f32 * self.row_h + PAD;
        (mid - vis / 2.0).clamp(0.0, self.max_scroll_y(view_h))
    }
}

/// What the select tool would take hold of.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub enum Pick {
    /// A handle of the selected anchor (of the one selected shape).
    Handle(usize, Side),
    /// An anchor of the one selected shape.
    Anchor(usize),
    /// A handle of the selection box.
    Box(BoxHandle),
    /// A shape's path.
    Shape(usize),
    /// The lone selected wave's frequency handle, its pulse width handle.
    Freq(usize),
    Width(usize),
    /// An inner voice of a block chord (shape, voice; see `model::block`): dragged up or down.
    Voice(usize, usize),
    /// An anchor of the open physics tangent's curve, or one of its handles (see
    /// `model::bend`).
    Bend(usize, Option<Side>),
    /// A note handle of the highlighted shapes (its place among those shown; see
    /// `model::note_grips`), and the grip at the end of its length line.
    Note(usize),
    NoteEnd(usize),
    /// A note handle's slide handle (into its note, or out of it; see `app::slides`).
    Slide(usize, crate::model::note_grips::slide::SlideSide),
    #[default]
    Empty,
}

impl Pick {
    /// A handle drawn for the selection (an anchor, its handles, the box's, a wave's): these
    /// are taken wherever they are drawn, over the ruler, the pitch gutter and the bar buttons
    /// too (a shape across the whole arrangement has its box's handles there).
    pub fn is_grip(self) -> bool {
        matches!(self, Pick::Handle(..) | Pick::Anchor(_) | Pick::Box(_) | Pick::Freq(_) | Pick::Width(_) | Pick::Bend(..) | Pick::Note(_) | Pick::NoteEnd(_) | Pick::Slide(..))
    }
}

/// What is under the pointer at `p`, nearest the user's attention first: the selected anchor's
/// handles, the selected shape's anchors, the box handles, then any shape (the topmost).
pub fn pick(v: CanvasView, shapes: &[Shape], sel: &[usize], anchor: Option<usize>, p: (f32, f32)) -> Pick {
    pick_masked(v, shapes, sel, anchor, p, |_| true)
}

/// [`pick`] passing over the shapes `usable` does not allow (locked or hidden).
pub fn pick_masked(v: CanvasView, shapes: &[Shape], sel: &[usize], anchor: Option<usize>, p: (f32, f32), usable: impl Fn(&Shape) -> bool) -> Pick {
    pick_notes(v, shapes, sel, anchor, p, usable, None)
}

/// [`pick_masked`] with the highlighted shapes' note handles shown (`notes`; see
/// `model::note_grips`): they come first, and a lone shape's anchors and their handles are not
/// taken (they are not drawn).
pub fn pick_notes(v: CanvasView, shapes: &[Shape], sel: &[usize], anchor: Option<usize>, p: (f32, f32), usable: impl Fn(&Shape) -> bool, notes: Option<&[Handle]>) -> Pick {
    // A slide handle (see `app::slides`) only where nothing else of the selection's is.
    let under = notes.and_then(|n| note_under(v, n, p));
    if let Some(k) = under.filter(|k| !matches!(k, Pick::Slide(..))) {
        return k;
    }
    let anchors = notes.is_none();
    match pick_inner(move |q: Pt| v.to_screen(q), v.sel_rect(shapes, sel), f64::from(KNOB_TOP), shapes, sel, anchor, p, anchors) {
        Pick::Shape(_) | Pick::Empty => under.or_else(|| hit(v, shapes, p, usable).map(Pick::Shape)).unwrap_or(Pick::Empty),
        other => other,
    }
}

/// [`pick`] on any view: `to` takes a point to the screen, `rect` is the selection's box there
/// and `top` the highest the rotate knob may be (see [`transform::box_handles`]).
pub fn pick_with(
    to: impl Fn(Pt) -> (f32, f32) + Copy,
    rect: Option<Rect>,
    top: f64,
    shapes: &[Shape],
    sel: &[usize],
    anchor: Option<usize>,
    p: (f32, f32),
) -> Pick {
    pick_inner(to, rect, top, shapes, sel, anchor, p, true)
}

/// Where the grip at the end of note handle `h`'s length line is on the screen.
pub fn note_end(v: CanvasView, h: &Handle) -> (f32, f32) {
    let (x, y) = v.to_screen(h.at);
    (v.x_of(h.end).max(x + NOTE_END_MIN), y)
}

/// Where note handle `h`'s slide handle on `side` is on the screen: just under its stretch's
/// far end on the path (clear of a ring there, another note's), else at rest by its ring (below
/// it, left before the note, right after).
pub fn slide_spot(v: CanvasView, h: &Handle, side: crate::model::note_grips::slide::SlideSide) -> (f32, f32) {
    let k = side.index();
    if let Some(p) = h.ends[k] {
        let (x, y) = v.to_screen(p);
        return (x, y + SLIDE_END_DROP);
    }
    let (x, y) = v.to_screen(h.at);
    let a = SLIDE_DEG.to_radians();
    let dx = SLIDE_R * a.sin() * if k == 0 { -1.0 } else { 1.0 };
    (x + dx, y + SLIDE_R * a.cos())
}

/// The note handle (of `notes`) under `p`: the nearest ring, else the nearest end grip, else
/// the nearest slide handle (the ring and the grip first where they overlap).
pub fn note_under(v: CanvasView, notes: &[Handle], p: (f32, f32)) -> Option<Pick> {
    let nearest = |at: &dyn Fn(&Handle) -> (f32, f32), tol: f32| {
        notes
            .iter()
            .enumerate()
            .map(|(k, h)| {
                let (x, y) = at(h);
                (k, (x - p.0).hypot(y - p.1))
            })
            .filter(|(_, d)| *d <= tol)
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .map(|(k, _)| k)
    };
    use crate::model::note_grips::slide::SlideSide;
    nearest(&|h| v.to_screen(h.at), NOTE_TOL)
        .map(Pick::Note)
        .or_else(|| nearest(&|h| note_end(v, h), NOTE_END_TOL).map(Pick::NoteEnd))
        .or_else(|| {
            let a = nearest(&|h| slide_spot(v, h, SlideSide::In), SLIDE_TOL).map(|k| (k, SlideSide::In));
            let b = nearest(&|h| slide_spot(v, h, SlideSide::Out), SLIDE_TOL).map(|k| (k, SlideSide::Out));
            let d = |(k, side): (usize, SlideSide)| {
                let (x, y) = notes.get(k).map_or((f32::MAX, f32::MAX), |h| slide_spot(v, h, side));
                (x - p.0).hypot(y - p.1)
            };
            match (a, b) {
                (Some(a), Some(b)) => Some(if d(a) <= d(b) { a } else { b }),
                (a, b) => a.or(b),
            }
            .map(|(k, side)| Pick::Slide(k, side))
        })
}

/// [`pick_with`]; `anchors`: the lone shape's anchors and handles may be taken.
#[allow(clippy::too_many_arguments)]
fn pick_inner(
    to: impl Fn(Pt) -> (f32, f32) + Copy,
    rect: Option<Rect>,
    top: f64,
    shapes: &[Shape],
    sel: &[usize],
    anchor: Option<usize>,
    p: (f32, f32),
    anchors: bool,
) -> Pick {
    if let [only] = sel
        && let Some(s) = shapes.get(*only)
    {
        // A wave's handles; a made shape's points are not edited by hand.
        if let Some(w) = &s.wave {
            let near = |q: Pt| {
                let (x, y) = to(s.shown(q));
                (x - p.0).hypot(y - p.1) <= GRIP_TOL
            };
            if w.width_handle().is_some_and(near) {
                return Pick::Width(*only);
            }
            if near(w.freq_handle()) {
                return Pick::Freq(*only);
            }
        }
        if anchors
            && !s.is_made()
            && let Some(a) = anchor
            && let Some(side) = shapes::hit_handle(s, a, p, GRIP_TOL, to)
        {
            return Pick::Handle(a, side);
        }
        if anchors
            && !s.is_made()
            && let Some(a) = shapes::hit_anchor(s, p, GRIP_TOL, to)
        {
            return Pick::Anchor(a);
        }
    }
    if let Some(r) = rect
        && let Some(h) = transform::hit_box(&r, (f64::from(p.0), f64::from(p.1)), f64::from(GRIP_TOL), top)
    {
        return Pick::Box(h);
    }
    shapes::hit_test(shapes, p, HIT_TOL, to).map_or(Pick::Empty, Pick::Shape)
}

/// The inner voice of a block chord under `p` (shape, voice), the nearest of those under it:
/// the voice's own row, short of the box's left and right edges (those move the block). Each
/// instrument's shapes in its scale (`scales`, else `fallback`); the roll on grid steps of `step`
/// beats.
#[allow(clippy::too_many_arguments)]
pub fn voice_under(
    v: CanvasView,
    shapes: &[Shape],
    scales: &[crate::model::render::ScaleMap],
    fallback: &crate::model::render::ScaleMap,
    step: f64,
    p: (f32, f32),
    usable: impl Fn(&Shape) -> bool,
) -> Option<(usize, usize)> {
    let row_h = (v.y_of(0.0) - v.y_of(1.0)).abs();
    let tol = (row_h * 0.45).clamp(2.0, HIT_TOL);
    let mut best: Option<(f32, usize, usize)> = None;
    for (i, s) in shapes.iter().enumerate().rev() {
        let Some(b) = s.block.as_deref().filter(|_| usable(s)) else { continue };
        let scale = scales.get(s.inst).unwrap_or(fallback);
        for (k, r) in b.voice_rows(scale, step) {
            let (x0, x1, y) = (v.x_of(r.from), v.x_of(r.to), v.y_of(r.degree));
            let inset = HIT_TOL.min((x1 - x0) / 4.0);
            let dy = (p.1 - y).abs();
            if dy <= tol && p.0 >= x0 + inset && p.0 <= x1 - inset && best.is_none_or(|b| dy < b.0) {
                best = Some((dy, i, k));
            }
        }
        if best.is_some() {
            break;
        }
    }
    best.map(|(_, i, k)| (i, k))
}

/// The line spacing: about three octaves of the scale in the visible height (only roots, fifths
/// and fourths are drawn, so lines can sit close), within comfortable limits.
pub fn row_h_for(view_h: f32, degrees: i64) -> f32 {
    let rows = 3.0 * degrees.max(1) as f32;
    ((view_h - RULER_H - 2.0 * PAD).max(1.0) / rows).clamp(6.0, 24.0)
}

/// `p` on the nearest grid line (`step` beats) and pitch line.
pub fn snapped(p: Pt, step: f64) -> Pt {
    let step = if step > 0.0 { step } else { 1.0 };
    Pt::new((p.t / step).round() * step, p.d.round())
}

#[cfg(test)]
mod tests {
    use super::{CanvasView, Pick, pick, row_h_for, snapped};
    use crate::model::shapes::{Anchor, Pt, Shape, Side, smooth};
    use crate::model::transform::BoxHandle;
    use crate::model::viewport::Viewport;

    fn view() -> CanvasView {
        CanvasView { vp: Viewport { px_per_beat: 128.0, scroll_x: 10.0 }, scroll_y: 40.0, row_h: 12.0, degrees: 7, wrap: 0.0 }
    }

    #[test]
    fn screen_and_canvas_space_are_inverse() {
        let v = view();
        for p in [Pt::new(0.0, 0.0), Pt::new(1.5, -3.25), Pt::new(7.0, 20.0)] {
            let (x, y) = v.to_screen(p);
            let q = v.to_pt(x, y);
            assert!((q.t - p.t).abs() < 1e-4 && (q.d - p.d).abs() < 1e-4);
        }
        assert!(v.y_of(1.0) < v.y_of(0.0), "higher degrees are higher up");
    }

    #[test]
    fn scrolling_and_centring_stay_inside() {
        let v = view();
        let max = v.max_scroll_y(200.0);
        assert!(max > 0.0);
        let c = v.centred_on(0.0, 7.0, 200.0);
        assert!((0.0..=max).contains(&c));
        let centred = CanvasView { scroll_y: c, ..v };
        assert!((centred.y_of(3.5) - (22.0 + (200.0 - 22.0) / 2.0)).abs() < 1.0);
        assert!(row_h_for(200.0, 7) >= 6.0 && row_h_for(2000.0, 5) <= 24.0);
    }

    #[test]
    fn the_affine_map_is_the_views_map() {
        let v = view();
        let m = v.affine();
        for p in [Pt::new(0.0, 0.0), Pt::new(1.5, -3.25), Pt::new(7.0, 20.0)] {
            let (x, y) = v.to_screen(p);
            let (ax, ay) = m.apply(p.t, p.d);
            assert!((f64::from(x) - ax).abs() < 1e-3 && (f64::from(y) - ay).abs() < 1e-3);
        }
    }

    #[test]
    fn picking_prefers_handles_then_anchors_then_the_box_then_shapes() {
        let v = view();
        let curve = Shape {
            nudge_ms: None, block: None, mod_curve: false, group: Vec::new(),
            tangents: Vec::new(),
            wave: None,
            env: None,
            velocity: None,
            tidy: None,
            ink: None,
            inst: 0,
            anchors: smooth(&[Pt::new(0.0, 0.0), Pt::new(1.0, 3.0), Pt::new(2.0, 0.0)]),
            ..Default::default()
        };
        let line = Shape {
            nudge_ms: None, block: None, mod_curve: false, group: Vec::new(),
            tangents: Vec::new(),
            wave: None,
            env: None,
            velocity: None,
            tidy: None,
            ink: None,
            inst: 0,
            anchors: vec![Anchor::corner(Pt::new(0.0, 6.0)), Anchor::corner(Pt::new(2.0, 6.0))],
            ..Default::default()
        };
        let shapes = [curve.clone(), line];
        let s = |p: Pt| v.to_screen(p);
        assert_eq!(pick(v, &shapes, &[], None, s(Pt::new(1.0, 6.0))), Pick::Shape(1));
        assert_eq!(pick(v, &shapes, &[], None, s(Pt::new(1.0, 5.0))), Pick::Empty);
        assert_eq!(pick(v, &shapes, &[0], None, s(Pt::new(1.0, 3.0))), Pick::Anchor(1));
        let h = curve.anchors[1].at.add(curve.anchors[1].h_out.unwrap_or_default());
        assert_eq!(pick(v, &shapes, &[0], Some(1), s(h)), Pick::Handle(1, Side::Out));
        // Box corner: the box stands off the shapes, up and left of their start.
        let r = v.sel_rect(&shapes, &[0, 1]).unwrap();
        let corner = ((r.x0 - 8.0) as f32, (r.y0 - 8.0) as f32);
        assert_eq!(pick(v, &shapes, &[0, 1], None, corner), Pick::Box(BoxHandle::Scale { x: -1, y: -1 }));
        assert_eq!(pick(v, &shapes, &[0, 1], None, s(Pt::new(1.0, 3.0))), Pick::Shape(0), "anchors only for one shape");
    }

    #[test]
    fn snapping_goes_to_the_nearest_grid_and_pitch_line() {
        assert_eq!(snapped(Pt::new(0.37, 2.6), 0.25), Pt::new(0.25, 3.0));
        assert_eq!(snapped(Pt::new(-0.1, -0.4), 0.25), Pt::new(-0.0, -0.0));
    }
}
