//! The matrix window's drawn pieces, all oscilloscope-quiet: a thin trace on a faint field.
//!
//! - [`Trace`]: a signal across its box (a source's miniature, a row's scope), with a dot where
//!   it is read now. The scope shows its rails: what the gain clips sits flat on them.
//! - [`RangeBar`]: a target's range, two handles (min, max) on a bar of the parameter's travel,
//!   with the value the row drives it to now. Press near a handle (or anywhere: the nearer one
//!   jumps there) and drag; double-click for the whole travel. Min past max maps upside down.
//! - [`CurveCanvas`]: a curve's own rectangle to draw in, the arrangement's bars faint behind it
//!   and the playhead. It only reports the pointer ([`CurveInput`]); the app decides.
//!
//! Nothing here keeps a cache: each window draws its own frames, so nothing is shared between
//! the windows' renderers.

use crate::model::canvas::{GRIP_TOL, Pick, pick_with};
use crate::model::grid::Steps;
use crate::model::shapes::{Pt, Shape};
use crate::model::transform::{self, Affine, BOX_PAD, Mods, Rect};
use crate::state::CanvasTool;
use crate::ui::piano_roll::label;
use crate::ui::theme::{self, fade, ink};
use iced::widget::canvas::{self, Action, Event, Frame, Geometry, LineCap, LineDash, LineJoin, Path, Stroke};
use iced::widget::text::Alignment;
use iced::{Color, Element, Point, Rectangle, Renderer, Size, Theme, keyboard, mouse};
use std::time::{Duration, Instant};

const DOUBLE_CLICK: Duration = Duration::from_millis(350);

fn line(w: f32, c: Color) -> Stroke<'static> {
    Stroke { line_cap: LineCap::Round, line_join: LineJoin::Round, ..Stroke::default().with_width(w).with_color(c) }
}

fn field(f: &mut Frame, size: Size, hot: bool) {
    let outline = Path::rounded_rectangle(Point::new(0.5, 0.5), Size::new(size.width - 1.0, size.height - 1.0), 4.0.into());
    f.fill(&outline, ink(if hot { 8 } else { 4 }));
    f.stroke(&outline, line(1.0, ink(if hot { 46 } else { 26 })));
}

/// A signal drawn across its box: `values` evenly across (0 bottom … 1 top), a dot at `dot`
/// (across, value) where it is read now.
pub struct Trace {
    pub values: Vec<f32>,
    pub dot: Option<(f32, f32)>,
    pub color: Color,
    /// The scope's rails (top and bottom, dashed) and its middle.
    pub rails: bool,
    pub dim: bool,
}

/// Room above and below the trace, so a value on a rail is not under the outline.
const TRACE_PAD: f32 = 5.0;

impl Trace {
    pub fn view<'a, M: 'a>(self, w: f32, h: f32) -> Element<'a, M> {
        canvas::Canvas::new(self).width(w).height(h).into()
    }

    fn y(&self, v: f32, h: f32) -> f32 {
        TRACE_PAD + (1.0 - v.clamp(0.0, 1.0)) * (h - 2.0 * TRACE_PAD)
    }
}

impl<M> canvas::Program<M> for Trace {
    type State = ();

    fn draw(&self, _: &(), renderer: &Renderer, _theme: &Theme, bounds: Rectangle, _cursor: mouse::Cursor) -> Vec<Geometry> {
        let mut f = Frame::new(renderer, bounds.size());
        let (w, h) = (bounds.width, bounds.height);
        field(&mut f, bounds.size(), false);
        let a = if self.dim { 0.4 } else { 1.0 };
        if self.rails {
            let dash = Stroke { line_dash: LineDash { segments: &[2.0, 3.0], offset: 0 }, ..line(1.0, ink(40)) };
            for v in [0.0, 1.0] {
                let y = self.y(v, h).round() + 0.5;
                f.stroke(&Path::line(Point::new(3.0, y), Point::new(w - 3.0, y)), dash);
            }
        }
        let mid = self.y(0.5, h).round() + 0.5;
        f.stroke(&Path::line(Point::new(3.0, mid), Point::new(w - 3.0, mid)), line(1.0, ink(14)));
        let n = self.values.len();
        if n >= 2 {
            let path = Path::new(|b| {
                for (i, v) in self.values.iter().enumerate() {
                    let p = Point::new(3.0 + (w - 6.0) * i as f32 / (n - 1) as f32, self.y(*v, h));
                    if i == 0 { b.move_to(p) } else { b.line_to(p) }
                }
            });
            f.stroke(&path, line(3.0, fade(self.color, 0.16 * a)));
            f.stroke(&path, line(1.25, fade(self.color, 0.9 * a)));
        }
        if let Some((x, v)) = self.dot {
            let p = Point::new(3.0 + (w - 6.0) * x.clamp(0.0, 1.0), self.y(v, h));
            f.fill(&Path::circle(p, 5.5), fade(self.color, 0.2 * a));
            f.fill(&Path::circle(p, 2.75), fade(theme::text(), a));
        }
        vec![f.into_geometry()]
    }
}

/// One of a range's two ends.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum End {
    Min,
    Max,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum RangeInput {
    /// An end at this travel (0 … 1), pressed or dragged.
    Set(End, f32),
    /// Let go.
    Done,
    /// Double-click: the whole travel.
    Reset,
}

/// A target's range on the parameter's travel, and its value now.
pub struct RangeBar {
    pub min: f32,
    pub max: f32,
    /// What the row drives it to now (travel), if it plays.
    pub value: Option<f32>,
    pub color: Color,
    pub dim: bool,
}

#[derive(Default)]
pub struct RangeState {
    held: Option<End>,
    hovered: bool,
    last_press: Option<Instant>,
}

/// The ends' room at the sides (a handle at 0 or 1 stays whole).
const RANGE_INSET: f32 = 5.0;

/// The travel at `x` across a bar `w` wide.
pub fn travel_at(x: f32, w: f32) -> f32 {
    ((x - RANGE_INSET) / (w - 2.0 * RANGE_INSET).max(1.0)).clamp(0.0, 1.0)
}

/// The end a press at travel `v` takes: the nearer one (min when they meet and the press is
/// below them, max above).
pub fn nearer_end(min: f32, max: f32, v: f32) -> End {
    let (dmin, dmax) = ((v - min).abs(), (v - max).abs());
    if (dmin - dmax).abs() < 1e-6 {
        if v <= min.min(max) {
            if min <= max { End::Min } else { End::Max }
        } else if min <= max {
            End::Max
        } else {
            End::Min
        }
    } else if dmin < dmax {
        End::Min
    } else {
        End::Max
    }
}

impl RangeBar {
    pub fn view<'a, M: 'a>(self, w: f32, h: f32, on: impl Fn(RangeInput) -> M + 'a) -> Element<'a, M> {
        let e: Element<'a, RangeInput> = canvas::Canvas::new(self).width(w).height(h).into();
        e.map(on)
    }
}

impl canvas::Program<RangeInput> for RangeBar {
    type State = RangeState;

    fn update(&self, state: &mut RangeState, event: &Event, bounds: Rectangle, cursor: mouse::Cursor) -> Option<Action<RangeInput>> {
        match event {
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)) => {
                let p = cursor.position_in(bounds)?;
                let now = Instant::now();
                if state.last_press.is_some_and(|t| now.duration_since(t) < DOUBLE_CLICK) {
                    state.last_press = None;
                    state.held = None;
                    return Some(Action::publish(RangeInput::Reset).and_capture());
                }
                state.last_press = Some(now);
                let v = travel_at(p.x, bounds.width);
                let end = nearer_end(self.min, self.max, v);
                state.held = Some(end);
                Some(Action::publish(RangeInput::Set(end, v)).and_capture())
            }
            Event::Mouse(mouse::Event::CursorMoved { .. }) if state.held.is_some() => {
                let p = cursor.position_from(bounds.position())?;
                Some(Action::publish(RangeInput::Set(state.held?, travel_at(p.x, bounds.width))).and_capture())
            }
            Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)) if state.held.is_some() => {
                state.held = None;
                Some(Action::publish(RangeInput::Done).and_capture())
            }
            Event::Mouse(mouse::Event::CursorMoved { .. } | mouse::Event::CursorLeft) => {
                let hovered = cursor.is_over(bounds);
                (hovered != state.hovered).then(|| {
                    state.hovered = hovered;
                    Action::request_redraw()
                })
            }
            _ => None,
        }
    }

    fn draw(&self, state: &RangeState, renderer: &Renderer, _theme: &Theme, bounds: Rectangle, _cursor: mouse::Cursor) -> Vec<Geometry> {
        let mut f = Frame::new(renderer, bounds.size());
        let (w, h) = (bounds.width, bounds.height);
        let hot = state.hovered || state.held.is_some();
        let a = if self.dim { 0.4 } else { 1.0 };
        let x = |v: f32| RANGE_INSET + v.clamp(0.0, 1.0) * (w - 2.0 * RANGE_INSET);
        let cy = h / 2.0;
        // The travel: a hairline track.
        f.stroke(&Path::line(Point::new(x(0.0), cy), Point::new(x(1.0), cy)), line(2.0, ink(if hot { 40 } else { 26 })));
        // The range: brighter between its ends; upside down (min past max) dashed.
        let (lo, hi) = (self.min.min(self.max), self.min.max(self.max));
        let span = if self.min <= self.max {
            line(3.0, fade(self.color, 0.55 * a))
        } else {
            Stroke { line_dash: LineDash { segments: &[3.0, 2.0], offset: 0 }, ..line(3.0, fade(self.color, 0.55 * a)) }
        };
        f.stroke(&Path::line(Point::new(x(lo), cy), Point::new(x(hi), cy)), span);
        // The value now: a bright tick across.
        if let Some(v) = self.value {
            let vx = x(v);
            f.fill(&Path::circle(Point::new(vx, cy), 5.0), fade(self.color, 0.25 * a));
            f.stroke(&Path::line(Point::new(vx, cy - 5.0), Point::new(vx, cy + 5.0)), line(2.0, fade(theme::text(), a)));
        }
        // The ends: min a hollow ring, max a filled dot.
        let ring = |f: &mut Frame, v: f32, filled: bool, held: bool| {
            let p = Point::new(x(v), cy);
            let r = if held { 4.5 } else { 3.75 };
            if filled {
                f.fill(&Path::circle(p, r), fade(theme::text(), a));
            } else {
                f.fill(&Path::circle(p, r), theme::background());
                f.stroke(&Path::circle(p, r), line(1.25, fade(theme::text(), a)));
            }
        };
        ring(&mut f, self.min, false, state.held == Some(End::Min));
        ring(&mut f, self.max, true, state.held == Some(End::Max));
        if hot {
            let pct = |v: f32| format!("{:.0}", v * 100.0);
            label(&mut f, &pct(self.min), Point::new(x(self.min), 3.5), theme::CAPTION - 2.5, theme::text_dim(), Alignment::Center);
            label(&mut f, &pct(self.max), Point::new(x(self.max), h - 3.5), theme::CAPTION - 2.5, theme::text_dim(), Alignment::Center);
        }
        vec![f.into_geometry()]
    }

    fn mouse_interaction(&self, state: &RangeState, bounds: Rectangle, cursor: mouse::Cursor) -> mouse::Interaction {
        if state.held.is_some() || cursor.is_over(bounds) { mouse::Interaction::ResizingHorizontally } else { mouse::Interaction::default() }
    }
}

/// What the pointer did on a curve's rectangle: positions in its own pixels, with its size
/// and the modifier keys held.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum CurveInput {
    Press {
        at: Point,
        size: Size,
        double: bool,
        mods: Mods,
    },
    Drag {
        at: Point,
        size: Size,
        mods: Mods,
    },
    Release {
        at: Point,
        size: Size,
    },
    /// The wheel while a press is held (a wave being drawn), or with alt over the rectangle
    /// (the selected wave's frequency): `lines` a mouse wheel's notches.
    Wheel {
        at: Point,
        size: Size,
        dy: f32,
        lines: bool,
        mods: Mods,
    },
    /// A right click: the stroke under it selected.
    Context {
        at: Point,
        size: Size,
    },
}

/// Where a curve's space lies on a canvas: t 0…1 from `x` on, `w` wide; d 1…0 from `y` down, `h`
/// tall. A rectangle of its own (`Plot::from(size)`, the matrix window's and the movement
/// panel's) or a stretch of the arrangement (the strips under the tracks, see `app::auto_strip`).
#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub struct Plot {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
    /// The rectangle is the canvas: a stroke's box is kept inside it, its handles with it.
    pub whole: bool,
    /// What points land on (none: nothing).
    pub snap: Option<PlotSnap>,
    /// A bar in curve space (none: as the arrangement has it).
    pub bar: Option<f64>,
}

/// What points land on: the grid's steps across (t 0 is `from`, the whole `ticks` long) and, for
/// a parameter in steps, its values (`levels` of them; 0: any) up.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PlotSnap {
    pub from: f64,
    pub ticks: f64,
    pub steps: Steps,
    pub levels: usize,
}

impl PlotSnap {
    fn t(&self, t: f64) -> f64 {
        let at = (self.from + t * self.ticks).round() as i64;
        (self.steps.snap(at) as f64 - self.from) / self.ticks.max(1.0)
    }
}

impl From<Size> for Plot {
    fn from(s: Size) -> Plot {
        Plot { w: s.width, h: s.height, whole: true, ..Plot::default() }
    }
}

impl Plot {
    /// Curve space at `at`, on the snap's steps (`free`: where it is).
    pub fn snapped(&self, at: Point, free: bool) -> Pt {
        let p = curve_pt(at, *self);
        let Some(s) = self.snap.filter(|_| !free) else { return p };
        let n = s.levels.saturating_sub(1) as f64;
        let d = if n > 0.0 { (p.d * n).round() / n } else { p.d };
        Pt::new(s.t(p.t).clamp(0.0, 1.0), d)
    }

    /// A point of the canvas moved across onto the snap's steps.
    pub fn snapped_at(&self, at: (f64, f64), free: bool) -> (f64, f64) {
        let Some(s) = self.snap.filter(|_| !free) else { return at };
        let (x, w) = (f64::from(self.x), f64::from(self.w.max(1.0)));
        (x + s.t((at.0 - x) / w) * w, at.1)
    }
}

/// Curve space (t 0…1 across, d 0 bottom … 1 top) at a point of a plot (or a rectangle's size).
pub fn curve_pt(at: Point, plot: impl Into<Plot>) -> Pt {
    let p = curve_pt_free(at, plot);
    Pt::new(p.t.clamp(0.0, 1.0), p.d.clamp(0.0, 1.0))
}

/// Curve space at a point, not held to the plot (for drags whose distance matters).
pub fn curve_pt_free(at: Point, plot: impl Into<Plot>) -> Pt {
    let p = plot.into();
    Pt::new(f64::from((at.x - p.x) / p.w.max(1.0)), f64::from(1.0 - (at.y - p.y) / p.h.max(1.0)))
}

/// Curve space to a plot as an affine map (for transforms worked out on the screen).
pub fn curve_affine(plot: impl Into<Plot>) -> Affine {
    let p = plot.into();
    let (w, h) = (f64::from(p.w), f64::from(p.h));
    Affine { a: w, b: 0.0, c: 0.0, d: -h, e: f64::from(p.x), f: f64::from(p.y) + h }
}

/// The box around stroke `sel` in a plot, kept in (its height; a rectangle's width too) so its
/// handles (standing [`BOX_PAD`] off) stay inside.
pub fn curve_rect(strokes: &[Shape], sel: Option<usize>, plot: impl Into<Plot>) -> Option<Rect> {
    let p = plot.into();
    let (t0, t1, d0, d1) = transform::bounds(sel.and_then(|i| strokes.get(i)).into_iter())?;
    let (x0, y1) = curve_xy(Pt::new(t0, d0), p);
    let (x1, y0) = curve_xy(Pt::new(t1, d1), p);
    let (w, h) = (f64::from(p.w), f64::from(p.h + 2.0 * p.y));
    let lo = |v: f64, max: f64| v.clamp(BOX_PAD, (max - BOX_PAD).max(BOX_PAD));
    let across = |v: f32| if p.whole { lo(f64::from(v), w) } else { f64::from(v) };
    let (x0, x1) = (across(x0), across(x1));
    let (y0, y1) = (lo(f64::from(y0), h), lo(f64::from(y1), h));
    Some(Rect { x0, y0, x1: x1.max(x0), y1: y1.max(y0) })
}

/// How near the pointer takes a curve's handle.
const HANDLE_TOL: f32 = 8.0;
/// Rings nearer each other than this are dots (until the pointer is on one).
const RINGS_APART: f32 = 14.0;

/// The handle (anchor, see `model::curve_handles`) of the selected stroke `sel` under `p`: the
/// nearest; a made stroke (a wave, or distorted) has none.
pub fn handle_under(strokes: &[Shape], sel: Option<usize>, plot: impl Into<Plot>, p: Point) -> Option<usize> {
    let plot = plot.into();
    let s = strokes.get(sel?).filter(|s| !s.is_made())?;
    let far = |a: &crate::model::shapes::Anchor| {
        let (x, y) = curve_xy(a.at, plot);
        (x - p.x).hypot(y - p.y)
    };
    s.anchors.iter().map(far).enumerate().filter(|x| x.1 <= HANDLE_TOL).min_by(|a, b| a.1.total_cmp(&b.1)).map(|x| x.0)
}

/// What the select tool would take hold of at `p` on a curve's plot, stroke `sel`
/// selected: its handles (anchors), its wave's, its box's, a stroke (where a handle and one of
/// the box's are both near, the nearer; a stroke's end at the plot's edge sits on the box's, which
/// wins there).
pub fn curve_pick(strokes: &[Shape], sel: Option<usize>, plot: impl Into<Plot>, p: Point) -> Pick {
    let size = plot.into();
    let list: Vec<usize> = sel.into_iter().collect();
    let rect = curve_rect(strokes, sel, size);
    if let (Some(k), Some(s)) = (handle_under(strokes, sel, size, p), sel.and_then(|i| strokes.get(i))) {
        let (x, y) = curve_xy(s.anchors[k].at, size);
        let far = |x: f64, y: f64| (x - f64::from(p.x)).hypot(y - f64::from(p.y));
        let boxed = rect.map(|r| transform::box_handles(&r, 0.0)).unwrap_or_default().into_iter().map(|(_, (x, y))| far(x, y)).fold(f64::INFINITY, f64::min);
        if far(f64::from(x), f64::from(y)) + 1.0 < boxed {
            return Pick::Anchor(k);
        }
    }
    match pick_with(move |q| curve_xy(q, size), rect, 0.0, strokes, &list, None, (p.x, p.y)) {
        // (Not one of its own handles, those are above: the box's, else the stroke.)
        Pick::Anchor(_) | Pick::Handle(..) => rect
            .and_then(|r| transform::hit_box(&r, (f64::from(p.x), f64::from(p.y)), f64::from(GRIP_TOL), 0.0))
            .map_or_else(|| sel.map_or(Pick::Empty, Pick::Shape), Pick::Box),
        other => other,
    }
}

/// Where a point of curve space is in a plot.
pub fn curve_xy(p: Pt, plot: impl Into<Plot>) -> (f32, f32) {
    let r = plot.into();
    (r.x + (p.t * f64::from(r.w)) as f32, r.y + (1.0 - p.d as f32) * r.h)
}

/// A curve's rectangle: its strokes, what is being drawn, the selection, the arrangement's bars
/// and the playhead.
pub struct CurveCanvas<'a> {
    pub strokes: &'a [Shape],
    pub draft: Option<Shape>,
    pub selected: Option<usize>,
    /// The arrangement's bars (a faint line at each).
    pub bars: usize,
    /// The playhead, across (0 … 1), while it means something.
    pub head: Option<f32>,
    pub color: Color,
    pub tool: CanvasTool,
}

#[derive(Default)]
pub struct CurveState {
    pressed: bool,
    last_press: Option<(Instant, Point)>,
    mods: Mods,
}

impl CurveState {
    /// Whether the left button is held from a press here.
    pub fn pressed(&self) -> bool {
        self.pressed
    }
}

impl<'a> CurveCanvas<'a> {
    pub fn view<M: 'a>(self, h: f32, on: impl Fn(CurveInput) -> M + 'a) -> Element<'a, M> {
        let e: Element<'a, CurveInput> = canvas::Canvas::new(self).width(iced::Length::Fill).height(h).into();
        e.map(on)
    }
}

pub fn stroke_path(s: &Shape, plot: impl Into<Plot>) -> Path {
    let size = plot.into();
    let pts = s.flatten();
    Path::new(|b| {
        for (i, p) in pts.iter().enumerate() {
            let (x, y) = curve_xy(*p, size);
            if i == 0 { b.move_to(Point::new(x, y)) } else { b.line_to(Point::new(x, y)) }
        }
        if let [only] = pts.as_slice() {
            let (x, y) = curve_xy(*only, size);
            b.circle(Point::new(x, y), 1.5);
        }
    })
}

/// What the pointer says over a curve (every canvas curves are drawn on).
pub fn curve_events<M>(
    state: &mut CurveState,
    event: &Event,
    bounds: Rectangle,
    cursor: mouse::Cursor,
    crosshair: bool,
    on: impl Fn(CurveInput) -> M,
) -> Option<Action<M>> {
    let size = bounds.size();
    match event {
        Event::Keyboard(keyboard::Event::ModifiersChanged(m)) => {
            state.mods = Mods { shift: m.shift(), alt: m.alt(), cmd: m.command(), ctrl: m.control() };
            None
        }
        Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)) => {
            let at = cursor.position_in(bounds)?;
            let now = Instant::now();
            let double = state.last_press.is_some_and(|(t, p)| now.duration_since(t) < DOUBLE_CLICK && p.distance(at) < 6.0);
            state.last_press = Some((now, at));
            state.pressed = true;
            Some(Action::publish(on(CurveInput::Press { at, size, double, mods: state.mods })).and_capture())
        }
        Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Right)) => {
            let at = cursor.position_in(bounds)?;
            Some(Action::publish(on(CurveInput::Context { at, size })).and_capture())
        }
        Event::Mouse(mouse::Event::CursorMoved { .. }) if state.pressed => {
            let at = cursor.position_from(bounds.position())?;
            Some(Action::publish(on(CurveInput::Drag { at, size, mods: state.mods })).and_capture())
        }
        Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)) if state.pressed => {
            state.pressed = false;
            let at = cursor.position_from(bounds.position()).unwrap_or_default();
            Some(Action::publish(on(CurveInput::Release { at, size })).and_capture())
        }
        Event::Mouse(mouse::Event::WheelScrolled { delta }) if state.pressed || (state.mods.alt && !crosshair) => {
            let at = cursor.position_in(bounds)?;
            let (dy, lines) = match *delta {
                mouse::ScrollDelta::Lines { y, .. } => (-y * 16.0, true),
                mouse::ScrollDelta::Pixels { y, .. } => (-y, false),
            };
            Some(Action::publish(on(CurveInput::Wheel { at, size, dy, lines, mods: state.mods })).and_capture())
        }
        _ => None,
    }
}

/// What the tool in hand takes hold of on a curve.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Grabs {
    Nothing,
    /// The brush: the selected stroke's handles.
    Handles,
    /// The select tool: those, its box and its wave's.
    All,
}

impl Grabs {
    pub fn of(tool: CanvasTool) -> Grabs {
        match tool {
            CanvasTool::Select => Grabs::All,
            CanvasTool::Brush => Grabs::Handles,
            _ => Grabs::Nothing,
        }
    }

    /// The handle the pointer at `p` would take.
    pub fn handle(self, strokes: &[Shape], sel: Option<usize>, plot: Plot, p: Point) -> Option<usize> {
        match self {
            Grabs::Nothing => None,
            Grabs::Handles => handle_under(strokes, sel, plot, p),
            Grabs::All => match curve_pick(strokes, sel, plot, p) {
                Pick::Anchor(k) => Some(k),
                _ => None,
            },
        }
    }
}

/// The handles of stroke `s`: rings with a dot in them, as the canvas' note handles; dots where
/// rings would crowd each other, and while the tool takes none. `hot`: the one to take, `held`.
fn draw_handles(f: &mut Frame, plot: Plot, s: &Shape, rings: bool, hot: Option<usize>, held: bool) {
    let mut last: Option<Point> = None;
    for (k, a) in s.anchors.iter().enumerate() {
        let (x, y) = curve_xy(a.at, plot);
        let p = Point::new(x, y);
        let on = hot == Some(k);
        if on || (rings && last.is_none_or(|q| q.distance(p) >= RINGS_APART)) {
            last = Some(p);
            crate::ui::ring::draw(f, p, crate::ui::ring::R, crate::ui::ring::Ring { hot: on, held: on && held, dim: false });
            crate::ui::note_mark::glyph(f, crate::ui::note_mark::Glyph::Dot, p, fade(theme::text(), if on { 1.0 } else { 0.8 }));
        } else {
            f.fill(&Path::circle(p, 2.0), fade(theme::text(), 0.8));
        }
    }
}

/// A curve's strokes, the selected one brighter with its handles; its box too with the select
/// tool, what the pointer (`at`; `held`: the button down) would take brightened.
pub fn draw_strokes(f: &mut Frame, plot: Plot, strokes: &[Shape], selected: Option<usize>, color: Color, grabs: Grabs, (at, held): (Option<Point>, bool)) {
    for (i, s) in strokes.iter().enumerate() {
        let path = stroke_path(s, plot);
        let sel = selected == Some(i);
        f.stroke(&path, line(4.0, fade(color, if sel { 0.3 } else { 0.14 })));
        f.stroke(&path, line(if sel { 2.0 } else { 1.5 }, fade(color, if sel { 1.0 } else { 0.85 })));
    }
    // The selected stroke's box and, if it is made, its envelope and wave handles (select
    // tool), what the pointer would take brightened.
    if grabs == Grabs::All
        && let Some(i) = selected
        && let Some(s) = strokes.get(i)
    {
        let hot = at.map_or(Pick::Empty, |p| curve_pick(strokes, selected, plot, p));
        if let Some(r) = curve_rect(strokes, selected, plot) {
            let h = if let Pick::Box(h) = hot { Some(h) } else { None };
            crate::ui::canvas::box_marks(f, &r, h, 0.0, theme::text());
        }
        let to = |p: Pt| {
            let (x, y) = curve_xy(p, plot);
            Point::new(x, y)
        };
        crate::ui::canvas::made_marks(f, s, to, hot == Pick::Freq(i), hot == Pick::Width(i));
    }
    if let Some(s) = selected.and_then(|i| strokes.get(i)).filter(|s| !s.is_made()) {
        let hot = at.and_then(|p| grabs.handle(strokes, selected, plot, p));
        draw_handles(f, plot, s, grabs != Grabs::Nothing, hot, held);
    }
}

/// The stroke being drawn, over the others.
pub fn draw_draft(f: &mut Frame, plot: Plot, draft: Option<&Shape>) {
    if let Some(d) = draft {
        f.stroke(&stroke_path(d, plot), line(1.5, theme::text()));
        for a in &d.anchors {
            let (x, y) = curve_xy(a.at, plot);
            f.fill(&Path::circle(Point::new(x, y), 2.5), theme::text());
        }
    }
}

impl canvas::Program<CurveInput> for CurveCanvas<'_> {
    type State = CurveState;

    fn update(&self, state: &mut CurveState, event: &Event, bounds: Rectangle, cursor: mouse::Cursor) -> Option<Action<CurveInput>> {
        curve_events(state, event, bounds, cursor, self.tool != CanvasTool::Select, |i| i)
    }

    fn draw(&self, state: &CurveState, renderer: &Renderer, _theme: &Theme, bounds: Rectangle, cursor: mouse::Cursor) -> Vec<Geometry> {
        let mut f = Frame::new(renderer, bounds.size());
        let size = bounds.size();
        field(&mut f, size, true);
        // The bars, faint; the middle and quarters of the height fainter still.
        for i in 1..self.bars {
            let x = (size.width * i as f32 / self.bars as f32).round() + 0.5;
            f.stroke(&Path::line(Point::new(x, 2.0), Point::new(x, size.height - 2.0)), line(1.0, theme::fade(theme::grid_bar(), 0.35)));
        }
        for q in [0.25, 0.5, 0.75] {
            let y = (size.height * q).round() + 0.5;
            f.stroke(&Path::line(Point::new(2.0, y), Point::new(size.width - 2.0, y)), line(1.0, ink(if q == 0.5 { 16 } else { 8 })));
        }
        draw_strokes(&mut f, size.into(), self.strokes, self.selected, self.color, Grabs::of(self.tool), (cursor.position_in(bounds), state.pressed));
        draw_draft(&mut f, size.into(), self.draft.as_ref());
        if let Some(h) = self.head {
            let x = (size.width * h.clamp(0.0, 1.0)).round() + 0.5;
            f.stroke(&Path::line(Point::new(x, 1.0), Point::new(x, size.height - 1.0)), line(1.0, ink(150)));
        }
        vec![f.into_geometry()]
    }

    fn mouse_interaction(&self, state: &CurveState, bounds: Rectangle, cursor: mouse::Cursor) -> mouse::Interaction {
        let handle = cursor.position_in(bounds).and_then(|p| Grabs::of(self.tool).handle(self.strokes, self.selected, bounds.size().into(), p));
        if !cursor.is_over(bounds) && !state.pressed {
            mouse::Interaction::default()
        } else if handle.is_some() {
            if state.pressed { mouse::Interaction::Grabbing } else { mouse::Interaction::Grab }
        } else if self.tool != CanvasTool::Select {
            mouse::Interaction::Crosshair
        } else if state.pressed {
            mouse::Interaction::Grabbing
        } else {
            mouse::Interaction::Pointer
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{End, curve_pt, curve_xy, nearer_end, travel_at};
    use iced::{Point, Size};

    #[test]
    fn a_press_takes_the_nearer_end_and_points_map_both_ways() {
        assert_eq!(nearer_end(0.2, 0.8, 0.1), End::Min);
        assert_eq!(nearer_end(0.2, 0.8, 0.6), End::Max);
        // Met: below them the min, above the max; upside down the other way round.
        assert_eq!(nearer_end(0.5, 0.5, 0.3), End::Min);
        assert_eq!(nearer_end(0.5, 0.5, 0.7), End::Max);
        assert_eq!(nearer_end(0.9, 0.1, 0.05), End::Max);
        assert_eq!(travel_at(-10.0, 100.0), 0.0);
        assert_eq!(travel_at(500.0, 100.0), 1.0);
        assert!((travel_at(50.0, 100.0) - 0.5).abs() < 1e-6);
        let size = Size::new(200.0, 100.0);
        let p = curve_pt(Point::new(50.0, 25.0), size);
        assert!((p.t - 0.25).abs() < 1e-9 && (p.d - 0.75).abs() < 1e-9, "up is up");
        assert_eq!(curve_xy(p, size), (50.0, 25.0));
        assert_eq!(curve_pt(Point::new(-5.0, 300.0), size).d, 0.0, "clamped");
    }
}
