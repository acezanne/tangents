//! The canvas editor: the alternative to the piano roll above the drums. Shapes are drawn as thin
//! glowing vector strokes in their instrument's colour on very quiet graph paper:
//!
//! - time: the shared grid lines (steps, beats, bars), as on the drum grid;
//! - pitch: one line per scale degree, but only the roots are drawn (a hint of colour, labelled
//!   in the gutter), the fifths and fourths fainter, the rest only under the pointer (with its
//!   note name);
//! - while playing, the notes sounding right now are drawn as soft blocks on their lines behind
//!   the shapes, and each shape glows where the playhead crosses it; stopped, there are no blocks.
//!
//! The glow is faked with layered translucent strokes (iced's canvas has no blur). Like the
//! piano roll it only draws and reports the pointer ([`CanvasInput`]); the app decides
//! (`app::canvas`). Layers: graph paper and the shapes are cached; the rest is drawn per frame.

use crate::model::canvas::{CanvasView, HIT_TOL, snapped};
use crate::model::notes::RULER_H;
use crate::model::render::{ScaleMap, line_of};
use crate::model::shapes::{self, Pt, Shape};
use crate::model::viewport::GUTTER;
use crate::state::CanvasTool;
use crate::ui::piano_roll::{Layer, draw_tail_buttons, label, ruler, tail_button_at};
use crate::ui::theme::{self, fade, white};
use crate::ui::timeline::{self, Head, Time, hair_h, rounded, vline};
use iced::keyboard;
use iced::widget::canvas::{self, Action, Event, Frame, Geometry, LineCap, LineJoin, Path, Stroke};
use iced::widget::text::Alignment;
use iced::{Color, Point, Rectangle, Renderer, Size, Theme, mouse};
use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::time::{Duration, Instant};

/// Two presses this close in time and space are a double click.
const DOUBLE_CLICK: Duration = Duration::from_millis(350);

/// What the pointer did; positions are canvas-local.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum CanvasInput {
    Press { at: Point, shift: bool, double: bool },
    Drag { at: Point },
    Release { at: Point },
    Wheel { at: Point, dx: f32, dy: f32, zoom: bool },
    AddBar,
    RemoveBar,
    Resized(Size),
}

/// A rendered note sounding now, in canvas terms.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Sounding {
    pub inst: usize,
    /// Start and end in beats.
    pub from: f64,
    pub to: f64,
    pub degree: i64,
}

#[derive(Default)]
pub struct Caches {
    pub paper: Layer,
    pub shapes: Layer,
}

pub struct Canvas<'a> {
    pub shapes: &'a [Shape],
    pub selected: Option<usize>,
    /// The shape being drawn, and whether a curve is open (a rubber band follows the pointer).
    pub draft: Option<Shape>,
    pub curve_open: bool,
    pub view: CanvasView,
    pub time: Time,
    pub bars: i64,
    pub scale: ScaleMap,
    pub head: Head,
    pub sounding: Vec<Sounding>,
    /// Per instrument: muted (its shapes drawn faded).
    pub muted: Vec<bool>,
    pub active: usize,
    pub tool: CanvasTool,
    /// The grid step in beats while snapping is on.
    pub snap: Option<f64>,
    pub caches: &'a Caches,
}

#[derive(Clone, Copy, Debug, PartialEq, Default)]
enum Hover {
    #[default]
    None,
    Ruler,
    Add,
    Remove,
    /// On the grid; the shape under the pointer, if any.
    Grid(Option<usize>),
}

#[derive(Default)]
pub struct Pointer {
    pressed: bool,
    hover: Hover,
    at: Option<Point>,
    shift: bool,
    zoom: bool,
    size: Size,
    last_press: Option<(Instant, Point)>,
}

fn hash_of(f: impl FnOnce(&mut DefaultHasher)) -> u64 {
    let mut h = DefaultHasher::new();
    f(&mut h);
    h.finish()
}

/// Hashes shapes by their numbers' bits (they hold floats).
pub fn hash_shapes(shapes: &[Shape], h: &mut impl Hasher) {
    for s in shapes {
        s.inst.hash(h);
        for a in &s.anchors {
            for p in [Some(a.at), a.h_in, a.h_out].into_iter().flatten() {
                (p.t.to_bits(), p.d.to_bits()).hash(h);
            }
            (a.h_in.is_some(), a.h_out.is_some()).hash(h);
        }
    }
}

/// The degree on the path at time `t`, reached latest along it (as the renderer reads it).
pub fn degree_on(shape: &Shape, t: f64) -> Option<f64> {
    let pts = shape.flatten();
    if let [only] = pts.as_slice() {
        return ((only.t - t).abs() < 1e-9).then_some(only.d);
    }
    pts.windows(2).rev().find(|w| w[0].t.min(w[1].t) <= t && t <= w[0].t.max(w[1].t)).map(|w| {
        let dt = w[1].t - w[0].t;
        if dt.abs() < 1e-12 { w[1].d } else { w[0].d + (w[1].d - w[0].d) * (t - w[0].t) / dt }
    })
}

fn polyline(pts: &[Point]) -> Path {
    Path::new(|b| {
        for (i, p) in pts.iter().enumerate() {
            if i == 0 {
                b.move_to(*p);
            } else {
                b.line_to(*p);
            }
        }
    })
}

/// A glowing vector stroke: wide faint strokes under a thin bright core. `level` 1 is the
/// resting look; more is brighter (selected, hovered, under the playhead).
fn glow(f: &mut Frame, pts: &[Point], color: Color, level: f32, alpha: f32) {
    let style = |w: f32, a: f32| Stroke {
        width: w,
        line_cap: LineCap::Round,
        line_join: LineJoin::Round,
        ..Stroke::default().with_color(fade(color, (a * alpha).min(1.0)))
    };
    if let [p] = pts {
        for (r, a) in [(6.0, 0.06), (3.8, 0.14 * level), (2.2, 0.9)] {
            f.fill(&Path::circle(*p, r), fade(color, (a * alpha).min(1.0)));
        }
        return;
    }
    let path = polyline(pts);
    for (w, a) in [(10.0, 0.035 * level), (5.5, 0.075 * level), (3.0, 0.16 * level), (1.4, 0.92)] {
        f.stroke(&path, style(w, a));
    }
    if level > 1.2 {
        f.stroke(&path, style(1.0, 0.5 * (level - 1.0)).with_color(fade(Color::WHITE, 0.5 * (level - 1.0) * alpha)));
    }
}

impl Canvas<'_> {
    fn screen(&self, shape: &Shape) -> Vec<Point> {
        shape.flatten().into_iter().map(|p| self.at(p)).collect()
    }

    fn at(&self, p: Pt) -> Point {
        let (x, y) = self.view.to_screen(p);
        Point::new(x, y)
    }

    fn hover_at(&self, p: Point, size: Size) -> Hover {
        match tail_button_at(self.bars, size, p) {
            Some(true) => return Hover::Add,
            Some(false) => return Hover::Remove,
            None => {}
        }
        if p.x > timeline::right(size.width) || p.x < GUTTER {
            return Hover::None;
        }
        if p.y < RULER_H {
            return Hover::Ruler;
        }
        let v = self.view;
        Hover::Grid(shapes::hit_test(self.shapes, (p.x, p.y), HIT_TOL, move |q| v.to_screen(q)))
    }

    fn alpha_of(&self, inst: usize) -> f32 {
        if self.muted.get(inst).copied().unwrap_or(false) { 0.45 } else { 1.0 }
    }

    fn visible_degrees(&self, height: f32) -> std::ops::RangeInclusive<i64> {
        let lo = (self.view.d_at(height).floor() as i64).max(self.view.bottom());
        let hi = (self.view.d_at(RULER_H).ceil() as i64).min(self.view.top());
        lo..=hi
    }

    fn name_of(&self, d: i64) -> Option<String> {
        self.scale.pitch(d).map(crate::model::scales::pitch_name)
    }

    /// The paper: the time grid, the root lines (labelled) and the fainter fifths and fourths,
    /// the gutter edge and the ruler.
    fn draw_paper(&self, f: &mut Frame, size: Size) {
        let area = timeline::body(size.width, RULER_H, size.height);
        f.with_clip(area, |f| {
            timeline::grid(f, &self.time, area.y, size.height, size.width);
            for d in self.visible_degrees(size.height) {
                let c = match self.scale.rank(d) {
                    (true, _) => theme::CANVAS_ROOT,
                    (_, true) => theme::CANVAS_FIFTH,
                    _ => continue,
                };
                hair_h(f, self.view.y_of(d as f64), GUTTER, timeline::right(size.width), c);
            }
        });
        let gutter = Rectangle { x: 0.0, y: RULER_H, width: GUTTER, height: size.height - RULER_H };
        f.with_clip(gutter, |f| {
            for d in self.visible_degrees(size.height).filter(|d| self.scale.rank(*d).0) {
                if let Some(name) = self.name_of(d) {
                    label(f, &name, Point::new(GUTTER - 10.0, self.view.y_of(d as f64)), 9.5, theme::TEXT_FAINT, Alignment::Right);
                }
            }
        });
        timeline::gutter(f, RULER_H, size.height);
        ruler(f, &self.time, self.bars, size);
    }

    fn draw_shapes(&self, f: &mut Frame, size: Size) {
        let area = timeline::body(size.width, RULER_H, size.height);
        f.with_clip(area, |f| {
            for (i, s) in self.shapes.iter().enumerate() {
                if Some(i) != self.selected {
                    glow(f, &self.screen(s), theme::instrument(s.inst), 1.0, self.alpha_of(s.inst));
                }
            }
            if let Some(s) = self.selected.and_then(|i| self.shapes.get(i)) {
                let alpha = self.alpha_of(s.inst);
                glow(f, &self.screen(s), theme::instrument(s.inst), 1.7, alpha);
                for a in &s.anchors {
                    let p = self.at(a.at);
                    f.fill(&Path::circle(p, 2.6), theme::BG_MID);
                    f.stroke(&Path::circle(p, 2.6), Stroke::default().with_width(1.0).with_color(fade(Color::WHITE, 0.85 * alpha)));
                }
            }
        });
    }

    /// The notes sounding now, as soft blocks on their lines (under the shapes).
    fn draw_sounding(&self, f: &mut Frame, size: Size) {
        let area = timeline::body(size.width, RULER_H, size.height);
        f.with_clip(area, |f| {
            let h = (self.view.row_h * 0.72).clamp(6.0, 14.0);
            for n in &self.sounding {
                let (x0, x1) = (self.view.x_of(n.from), self.view.x_of(n.to));
                let y = self.view.y_of(n.degree as f64);
                let r = Rectangle { x: x0 + 0.5, y: y - h / 2.0, width: (x1 - x0 - 1.0).max(3.0), height: h };
                let c = theme::instrument(n.inst);
                let a = self.alpha_of(n.inst);
                rounded(f, r, h / 2.0, fade(c, 0.22 * a));
                let edge = Path::rounded_rectangle(r.position(), r.size(), (h / 2.0).into());
                f.stroke(&edge, Stroke::default().with_width(1.0).with_color(fade(c, 0.45 * a)));
            }
        });
    }

    fn draw_over(&self, f: &mut Frame, size: Size, state: &Pointer) {
        let area = timeline::body(size.width, RULER_H, size.height);
        f.with_clip(area, |f| {
            self.draw_pointer_line(f, size, state);
            if self.head.playing {
                self.draw_head_glow(f);
            }
            if let (Hover::Grid(Some(i)), false) = (state.hover, state.pressed)
                && Some(i) != self.selected
                && self.tool == CanvasTool::Select
                && let Some(s) = self.shapes.get(i)
            {
                glow(f, &self.screen(s), theme::instrument(s.inst), 1.4, self.alpha_of(s.inst));
            }
            self.draw_draft(f, state);
        });
        let hot = match state.hover {
            Hover::Add => Some(true),
            Hover::Remove => Some(false),
            _ => None,
        };
        draw_tail_buttons(f, self.bars, size, hot);
        self.draw_playhead(f, size);
    }

    /// The pitch line under the pointer, its name in the gutter.
    fn draw_pointer_line(&self, f: &mut Frame, size: Size, state: &Pointer) {
        let Some(p) = state.at.filter(|p| p.y >= RULER_H && p.x >= GUTTER && p.x <= timeline::right(size.width)) else { return };
        let d = line_of(self.view.d_at(p.y)).clamp(self.view.bottom(), self.view.top());
        let y = self.view.y_of(d as f64);
        hair_h(f, y, GUTTER, timeline::right(size.width), theme::CANVAS_HOVER);
        if let Some(name) = self.name_of(d) {
            f.with_clip(Rectangle { x: 0.0, y: RULER_H, width: GUTTER, height: size.height }, |f| {
                // Over the root's own label when it is a root: clear it first.
                f.fill_rectangle(Point::new(GUTTER - 40.0, y - 7.0), Size::new(38.0, 14.0), theme::BG_MID);
                label(f, &name, Point::new(GUTTER - 10.0, y), 9.5, theme::TEXT, Alignment::Right);
            });
        }
    }

    /// Where the playhead crosses a shape: the stroke brightens around it and a point of light
    /// sits on the path.
    fn draw_head_glow(&self, f: &mut Frame) {
        let t = self.head.ticks as f64 / soundcraft_time::TICKS_PER_QUARTER as f64;
        let x = self.view.x_of(t);
        for s in self.shapes {
            let Some(d) = degree_on(s, t) else { continue };
            let c = theme::instrument(s.inst);
            let a = self.alpha_of(s.inst);
            let pts = self.screen(s);
            for (half, level) in [(26.0, 1.4), (12.0, 2.0)] {
                f.with_clip(Rectangle { x: x - half, y: 0.0, width: 2.0 * half, height: 1e5 }, |f| glow(f, &pts, c, level, a));
            }
            let p = Point::new(x, self.view.y_of(d));
            for (r, al) in [(9.0, 0.08), (5.0, 0.22), (2.4, 0.95)] {
                f.fill(&Path::circle(p, r), fade(if r < 3.0 { Color::WHITE } else { c }, al * a));
            }
        }
    }

    /// The shape being drawn, its anchors, and a curve's rubber band to the pointer.
    fn draw_draft(&self, f: &mut Frame, state: &Pointer) {
        let Some(d) = &self.draft else { return };
        let c = theme::instrument(self.active);
        let pts = self.screen(d);
        glow(f, &pts, c, 1.3, 1.0);
        if self.tool == CanvasTool::Curve {
            for a in &d.anchors {
                let p = self.at(a.at);
                f.stroke(&Path::circle(p, 2.6), Stroke::default().with_width(1.0).with_color(white(200)));
            }
        }
        if self.curve_open
            && !state.pressed
            && let (Some(last), Some(at)) = (d.anchors.last(), state.at)
        {
            let to = self.view.to_pt(at.x, at.y);
            let to = self.snap.map_or(to, |s| snapped(to, s));
            let dash = canvas::LineDash { segments: &[3.0, 4.0], offset: 0 };
            let path = Path::line(self.at(last.at), self.at(to));
            f.stroke(&path, Stroke { line_dash: dash, ..Stroke::default().with_width(1.0).with_color(fade(c, 0.6)) });
        }
    }

    /// The playhead: a faint line; the shapes' glow shows where it is.
    fn draw_playhead(&self, f: &mut Frame, size: Size) {
        let x = self.time.vp.x_of(self.head.ticks);
        if x < GUTTER - 0.5 || x > timeline::right(size.width) + 0.5 || self.head.ticks > self.time.total {
            return;
        }
        let c = white(if self.head.playing { 40 } else { 56 });
        vline(f, x, RULER_H, size.height, c);
        let x = x.round() + 0.5;
        let tri = Path::new(|b| {
            b.move_to(Point::new(x - 4.0, 0.0));
            b.line_to(Point::new(x + 4.0, 0.0));
            b.line_to(Point::new(x, 5.0));
            b.close();
        });
        f.fill(&tri, white(150));
    }
}

impl canvas::Program<CanvasInput> for Canvas<'_> {
    type State = Pointer;

    fn update(&self, state: &mut Pointer, event: &Event, bounds: Rectangle, cursor: mouse::Cursor) -> Option<Action<CanvasInput>> {
        let size = bounds.size();
        if state.size != size {
            state.size = size;
            return Some(Action::publish(CanvasInput::Resized(size)));
        }
        let at = cursor.position_in(bounds);
        let local = cursor.position().map(|p| Point::new(p.x - bounds.x, p.y - bounds.y));
        match event {
            Event::Keyboard(keyboard::Event::ModifiersChanged(m)) => {
                state.shift = m.shift();
                state.zoom = m.command() || m.control();
                None
            }
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)) => {
                let at = at?;
                match self.hover_at(at, size) {
                    Hover::Add => return Some(Action::publish(CanvasInput::AddBar).and_capture()),
                    Hover::Remove => return Some(Action::publish(CanvasInput::RemoveBar).and_capture()),
                    _ if at.x > timeline::right(size.width) => return None,
                    _ => {}
                }
                let now = Instant::now();
                let double = state.last_press.is_some_and(|(t, p)| now.duration_since(t) <= DOUBLE_CLICK && p.distance(at) <= 6.0);
                state.last_press = if double { None } else { Some((now, at)) };
                state.pressed = true;
                Some(Action::publish(CanvasInput::Press { at, shift: state.shift, double }).and_capture())
            }
            Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)) if state.pressed => {
                state.pressed = false;
                state.hover = at.map_or(Hover::None, |p| self.hover_at(p, size));
                Some(Action::publish(CanvasInput::Release { at: local.unwrap_or(Point::ORIGIN) }).and_capture())
            }
            Event::Mouse(mouse::Event::CursorMoved { .. }) if state.pressed => {
                state.at = local;
                Some(Action::publish(CanvasInput::Drag { at: local? }).and_capture())
            }
            Event::Mouse(mouse::Event::CursorMoved { .. } | mouse::Event::CursorLeft) => {
                state.at = at;
                state.hover = at.map_or(Hover::None, |p| self.hover_at(p, size));
                Some(Action::request_redraw())
            }
            Event::Mouse(mouse::Event::WheelScrolled { delta }) => {
                let at = at?;
                let (dx, dy) = match *delta {
                    mouse::ScrollDelta::Lines { x, y } => (-x * 16.0, -y * 16.0),
                    mouse::ScrollDelta::Pixels { x, y } => (-x, -y),
                };
                Some(Action::publish(CanvasInput::Wheel { at, dx, dy, zoom: state.zoom }).and_capture())
            }
            _ => None,
        }
    }

    fn draw(&self, state: &Pointer, renderer: &Renderer, _theme: &Theme, bounds: Rectangle, _cursor: mouse::Cursor) -> Vec<Geometry> {
        let size = bounds.size();
        let view_key = |h: &mut DefaultHasher| {
            size.width.to_bits().hash(h);
            size.height.to_bits().hash(h);
            self.view.scroll_y.to_bits().hash(h);
            self.view.row_h.to_bits().hash(h);
            self.view.degrees.hash(h);
            self.time.hash_into(h);
        };
        let paper_key = hash_of(|h| {
            view_key(h);
            (&self.scale, self.bars).hash(h);
        });
        let shapes_key = hash_of(|h| {
            view_key(h);
            hash_shapes(self.shapes, h);
            (self.selected, &self.muted).hash(h);
        });
        let paper = self.caches.paper.draw(renderer, size, paper_key, |f| self.draw_paper(f, size));
        let mut under = Frame::new(renderer, size);
        self.draw_sounding(&mut under, size);
        let shapes = self.caches.shapes.draw(renderer, size, shapes_key, |f| self.draw_shapes(f, size));
        let mut over = Frame::new(renderer, size);
        self.draw_over(&mut over, size, state);
        vec![paper, under.into_geometry(), shapes, over.into_geometry()]
    }

    fn mouse_interaction(&self, state: &Pointer, bounds: Rectangle, cursor: mouse::Cursor) -> mouse::Interaction {
        if cursor.position_in(bounds).is_none() && !state.pressed {
            return mouse::Interaction::default();
        }
        match state.hover {
            Hover::Add | Hover::Remove | Hover::Ruler => mouse::Interaction::Pointer,
            Hover::Grid(_) if self.tool != CanvasTool::Select => mouse::Interaction::Crosshair,
            Hover::Grid(Some(_)) if state.pressed => mouse::Interaction::Grabbing,
            Hover::Grid(Some(_)) => mouse::Interaction::Grab,
            _ => mouse::Interaction::default(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::degree_on;
    use crate::model::shapes::{Anchor, Pt, Shape};

    #[test]
    fn the_glow_sits_where_the_renderer_reads_the_path() {
        let s = Shape { inst: 0, anchors: [(0.0, 0.0), (2.0, 4.0), (2.0, 6.0)].iter().map(|&(t, d)| Anchor::corner(Pt::new(t, d))).collect() };
        assert_eq!(degree_on(&s, 1.0), Some(2.0));
        assert_eq!(degree_on(&s, 2.0), Some(6.0), "the latest point at that time");
        assert_eq!(degree_on(&s, 3.0), None);
    }
}
