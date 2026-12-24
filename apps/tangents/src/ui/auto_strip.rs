//! The canvas of an automation strip (see `app::auto_strip`): the curves of a track's automated
//! parameters on the time axis of the editor above, each as it is heard, one over the other
//! ("all"), or one alone with its strokes to draw on: the tools' marks and what they report are
//! the matrix's own (see `ui::matrix`), only where the curve lies differs ([`Plot`]).

use crate::model::matrix::Standard;
use crate::model::shapes::Shape;
use crate::model::viewport::GUTTER;
use crate::state::CanvasTool;
use crate::ui::matrix::{CurveInput, CurveState, Grabs, Plot, curve_events, draw_draft, draw_strokes};
use crate::ui::piano_roll::{Layer, label};
use crate::ui::theme::{self, fade};
use crate::ui::timeline::{self, Head, Time, hair_h, rounded, vline};
use iced::widget::canvas::{self, Action, Event, Frame, Geometry, LineCap, LineJoin, Path, Stroke};
use iced::widget::text::Alignment;
use iced::{Color, Point, Rectangle, Renderer, Size, Theme, mouse};
use std::borrow::Cow;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::rc::Rc;

/// The room over and under the curves (a selected stroke's box's handles fit in it).
pub const PAD: f32 = 9.0;

/// What the pointer says.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum StripInput {
    Curve(CurveInput),
    /// The wheel across, or zooming: as every lane's.
    Wheel {
        at: Point,
        dx: f32,
        dy: f32,
        zoom: bool,
        lines: bool,
    },
}

/// A curve as it is heard: `signal` over a pass of `unit` ticks, one starting at `start`, over
/// and over.
#[derive(Clone, Debug)]
pub struct Heard {
    /// Changes with the signal (what the cached layer goes by).
    pub id: u64,
    pub signal: Rc<Vec<f32>>,
    pub start: f64,
    pub unit: f64,
    /// Mapped onto the parameter's travel: the row's transformer and the target's range (none:
    /// as drawn).
    pub map: Option<(Standard, f32, f32)>,
    /// The parameter's values if it moves in steps (0: it does not).
    pub levels: usize,
    pub color: Color,
    pub on: bool,
}

impl Heard {
    /// Its value (0…1) at `ticks`.
    pub fn at(&self, ticks: f64) -> f32 {
        let n = self.signal.len();
        if n == 0 {
            return 0.5;
        }
        let x = ((ticks - self.start) / self.unit.max(1.0)).rem_euclid(1.0) * n as f64;
        let i = (x as usize).min(n - 1);
        let next = self.signal[(i + 1).min(n - 1)];
        let v = self.signal[i] + (next - self.signal[i]) * x.fract() as f32;
        let v = self.map.map_or(v, |(st, lo, hi)| lo + st.apply(v) * (hi - lo));
        stepped(v.clamp(0.0, 1.0), self.levels)
    }
}

/// `v` on the nearest of `levels` even steps (fewer than two: as it is).
pub fn stepped(v: f32, levels: usize) -> f32 {
    let n = levels.saturating_sub(1) as f32;
    if n > 0.0 { (v * n).round() / n } else { v }
}

/// The curve being drawn on.
pub struct Edited<'a> {
    pub strokes: Cow<'a, [Shape]>,
    pub plot: Plot,
    pub selected: Option<usize>,
    pub draft: Option<Shape>,
    pub color: Color,
    /// The tool in hand: what of the selection it takes hold of.
    pub tool: CanvasTool,
    /// The value at a height (0…1 up), in the parameter's units.
    pub text: Box<dyn Fn(f32) -> String + 'a>,
    /// Shown by the pointer instead of the value (a wave's cycles).
    pub label: Option<String>,
}

pub struct AutoStrip<'a> {
    pub time: Time,
    pub head: Head,
    pub heard: Vec<Heard>,
    pub edited: Option<Edited<'a>>,
    /// The span of time selected (ticks).
    pub span: Option<(f64, f64)>,
    /// What the gutter says at the top and at the bottom.
    pub ends: (String, String),
    pub hint: Option<&'static str>,
    pub focused: bool,
    pub muted: bool,
    pub layer: Option<&'a Layer>,
}

#[derive(Default)]
pub struct StripState {
    curve: CurveState,
    zoom: bool,
    over: bool,
}

/// A label cut to the gutter.
fn short(s: &str) -> String {
    if s.chars().count() <= 9 { s.to_string() } else { format!("{}…", s.chars().take(8).collect::<String>()) }
}

impl AutoStrip<'_> {
    fn y_of(v: f32, h: f32) -> f32 {
        PAD + (1.0 - v) * (h - 2.0 * PAD)
    }

    fn end(&self, width: f32) -> f32 {
        self.time.vp.x_of(self.time.total).min(timeline::right(width))
    }

    /// The curve heard nearest `at` (within `reach` points up or down).
    pub fn nearest(time: &Time, heard: &[Heard], at: Point, h: f32, reach: f32) -> Option<usize> {
        let t = time.vp.ticks_at(at.x);
        let far = |x: &Heard| (Self::y_of(x.at(t), h) - at.y).abs();
        heard.iter().enumerate().map(|(i, x)| (i, far(x))).filter(|x| x.1 <= reach).min_by(|a, b| a.1.total_cmp(&b.1)).map(|x| x.0)
    }

    fn draw_still(&self, f: &mut Frame, size: Size) {
        let area = timeline::body(size.width, 0.0, size.height);
        f.with_clip(area, |f| {
            for k in 0..=4 {
                let y = Self::y_of(k as f32 / 4.0, size.height);
                hair_h(f, y, GUTTER, size.width, if k == 2 { theme::grid_beat() } else { theme::grid_row() });
            }
            timeline::grid(f, &self.time, 0.0, size.height, size.width);
            let end = self.end(size.width);
            for c in &self.heard {
                let path = Path::new(|b| {
                    let mut x = GUTTER;
                    let mut last = None;
                    while x <= end {
                        // (The end itself is the next pass's start.)
                        let v = c.at(self.time.vp.ticks_at(x).clamp(0.0, (self.time.total - 1).max(0) as f64));
                        let y = Self::y_of(v, size.height);
                        match last {
                            None => b.move_to(Point::new(x, y)),
                            // Steps up and down stand straight.
                            Some(was) if c.levels > 1 && was != y => {
                                b.line_to(Point::new(x, was));
                                b.line_to(Point::new(x, y));
                            }
                            Some(_) => b.line_to(Point::new(x, y)),
                        }
                        last = Some(y);
                        x += 1.0;
                    }
                });
                let a = if c.on { 1.0 } else { 0.35 } * if self.muted { 0.5 } else { 1.0 };
                let line = |w: f32, c: Color| Stroke {
                    line_cap: LineCap::Round,
                    line_join: LineJoin::Round,
                    ..Stroke::default().with_width(w).with_color(c)
                };
                f.stroke(&path, line(4.0, fade(c.color, 0.12 * a)));
                f.stroke(&path, line(1.25, fade(c.color, 0.9 * a)));
            }
        });
        timeline::gutter(f, 0.0, size.height);
        for (s, y) in [(&self.ends.0, PAD + 1.0), (&self.ends.1, size.height - PAD - 1.0)] {
            label(f, &short(s), Point::new(GUTTER - 6.0, y), theme::CAPTION - 1.5, theme::text_faint(), Alignment::Right);
        }
    }

    fn draw_live(&self, f: &mut Frame, size: Size, at: Option<Point>, pressed: bool) {
        let area = timeline::body(size.width, 0.0, size.height);
        f.with_clip(area, |f| {
            if let Some((a, b)) = self.span {
                let x = |t: f64| self.time.vp.x_of(t.round() as i64);
                let (x0, x1) = (x(a.min(b)), x(a.max(b)));
                f.fill_rectangle(Point::new(x0, 0.0), Size::new(x1 - x0, size.height), fade(theme::accent(), 0.12));
                for x in [x0, x1] {
                    vline(f, x, 0.0, size.height, fade(theme::accent(), 0.6));
                }
            }
            if let Some(e) = &self.edited {
                draw_strokes(f, e.plot, &e.strokes, e.selected, e.color, Grabs::of(e.tool), (at, pressed));
                draw_draft(f, e.plot, e.draft.as_ref());
            }
            if let Some(h) = self.hint {
                label(f, h, Point::new(GUTTER + 12.0, size.height / 2.0), theme::CAPTION, theme::text_faint(), Alignment::Left);
            }
        });
        crate::ui::region::dim(f, &self.time, (0.0, size.height), size.width);
        timeline::playhead(f, &self.time, Head { marker: false, ..self.head }, (0.0, size.height), size.width);
        if self.focused {
            vline(f, GUTTER - 1.0, 0.0, size.height, fade(theme::accent(), 0.8));
        }
        // The value under the pointer, where it is or will be drawn.
        if let (Some(e), Some(p)) = (&self.edited, at)
            && (pressed || area.contains(p))
        {
            let d = e.plot.snapped(p, false).d as f32;
            let text = e.label.clone().unwrap_or_else(|| (e.text)(d));
            let w = 10.0 + theme::text_w(&text, theme::CAPTION);
            let right = timeline::right(size.width);
            let px = p.x.clamp(GUTTER, right);
            let x = if px + 14.0 + w > right { px - 14.0 - w } else { px + 14.0 };
            let y = (p.y - 22.0).clamp(1.0, (size.height - 19.0).max(1.0));
            rounded(f, Rectangle { x, y, width: w, height: 18.0 }, 5.0, theme::secondary_ground());
            label(f, &text, Point::new(x + w / 2.0, y + 9.0), theme::CAPTION, theme::text(), Alignment::Center);
        }
    }

    fn key(&self, size: Size) -> u64 {
        let mut h = DefaultHasher::new();
        (size.width.to_bits(), size.height.to_bits(), self.muted).hash(&mut h);
        self.time.hash_into(&mut h);
        self.ends.hash(&mut h);
        for c in &self.heard {
            (c.id, c.on, c.levels, c.start.to_bits(), c.unit.to_bits()).hash(&mut h);
            [c.color.r, c.color.g, c.color.b, c.color.a].map(f32::to_bits).hash(&mut h);
            if let Some((st, lo, hi)) = c.map {
                [st.apply(0.0), st.apply(0.5), st.apply(1.0), lo, hi].map(f32::to_bits).hash(&mut h);
            }
        }
        h.finish()
    }
}

impl canvas::Program<StripInput> for AutoStrip<'_> {
    type State = StripState;

    fn update(&self, state: &mut StripState, event: &Event, bounds: Rectangle, cursor: mouse::Cursor) -> Option<Action<StripInput>> {
        let at = cursor.position_in(bounds);
        // Nothing to press over the gutter's left or the tail; a drag may go there.
        if let (Event::Mouse(mouse::Event::ButtonPressed(_)), Some(p)) = (event, at)
            && p.x > timeline::right(bounds.width) + PAD
        {
            return None;
        }
        if let Event::Keyboard(iced::keyboard::Event::ModifiersChanged(m)) = event {
            state.zoom = m.command() || m.control();
        }
        let crosshair = self.edited.as_ref().is_none_or(|e| e.tool != CanvasTool::Select);
        if let Some(a) = curve_events(&mut state.curve, event, bounds, cursor, crosshair, StripInput::Curve) {
            return Some(a);
        }
        match event {
            Event::Mouse(mouse::Event::WheelScrolled { delta }) => {
                let at = at?;
                let (dx, dy, lines) = match *delta {
                    mouse::ScrollDelta::Lines { x, y } => (-x * 16.0, -y * 16.0, true),
                    mouse::ScrollDelta::Pixels { x, y } => (-x, -y, false),
                };
                // Up and down it is the tracks' area's.
                (state.zoom || dx.abs() > dy.abs()).then(|| Action::publish(StripInput::Wheel { at, dx, dy, zoom: state.zoom, lines }).and_capture())
            }
            // The value under the pointer follows it.
            Event::Mouse(mouse::Event::CursorMoved { .. } | mouse::Event::CursorLeft) if self.edited.is_some() => {
                let was = std::mem::replace(&mut state.over, at.is_some());
                (was || state.over).then(Action::request_redraw)
            }
            _ => None,
        }
    }

    fn draw(&self, state: &StripState, renderer: &Renderer, _theme: &Theme, bounds: Rectangle, cursor: mouse::Cursor) -> Vec<Geometry> {
        let size = bounds.size();
        let still = match self.layer {
            Some(l) => l.draw(renderer, size, self.key(size), |f| self.draw_still(f, size)),
            None => {
                let mut f = Frame::new(renderer, size);
                self.draw_still(&mut f, size);
                f.into_geometry()
            }
        };
        let mut f = Frame::new(renderer, size);
        let pressed = state.curve.pressed();
        let at = if pressed { cursor.position_from(bounds.position()) } else { cursor.position_in(bounds) };
        self.draw_live(&mut f, size, at, pressed);
        vec![still, f.into_geometry()]
    }

    fn mouse_interaction(&self, state: &StripState, bounds: Rectangle, cursor: mouse::Cursor) -> mouse::Interaction {
        let Some(p) = cursor.position_in(bounds).filter(|p| state.curve.pressed() || (GUTTER..=timeline::right(bounds.width)).contains(&p.x)) else {
            return mouse::Interaction::default();
        };
        match &self.edited {
            Some(e) if Grabs::of(e.tool).handle(&e.strokes, e.selected, e.plot, p).is_some() => {
                if state.curve.pressed() { mouse::Interaction::Grabbing } else { mouse::Interaction::Grab }
            }
            Some(e) if e.tool != CanvasTool::Select => mouse::Interaction::Crosshair,
            Some(_) if state.curve.pressed() => mouse::Interaction::Grabbing,
            Some(_) => mouse::Interaction::default(),
            None if Self::nearest(&self.time, &self.heard, p, bounds.height, 8.0).is_some() => mouse::Interaction::Pointer,
            None => mouse::Interaction::default(),
        }
    }
}

/// A curve's miniature: how wide, and the room between two.
pub const MINI_W: f32 = 18.0;
pub const MINI_GAP: f32 = 6.0;
/// Points it is drawn through.
const MINI_STEPS: usize = 24;

/// A curve in miniature: its shape as drawn, over one pass.
#[derive(Clone, Debug)]
pub struct Mini {
    pub id: u64,
    pub signal: Rc<Vec<f32>>,
    pub levels: usize,
    pub color: Color,
}

/// Curves in miniature side by side, drawn once and again only when one of them changes.
pub struct Minis {
    pub curves: Vec<Mini>,
    pub height: f32,
}

impl Minis {
    pub fn width(&self) -> f32 {
        (self.curves.len() as f32 * (MINI_W + MINI_GAP) - MINI_GAP).max(0.0)
    }

    pub fn view<'a, M: 'a>(self) -> iced::Element<'a, M> {
        let (w, h) = (self.width(), self.height);
        canvas::Canvas::new(self).width(w).height(h).into()
    }

    fn key(&self, size: Size) -> u64 {
        let mut h = DefaultHasher::new();
        (size.width.to_bits(), size.height.to_bits()).hash(&mut h);
        for c in &self.curves {
            (c.id, c.levels).hash(&mut h);
            [c.color.r, c.color.g, c.color.b, c.color.a].map(f32::to_bits).hash(&mut h);
        }
        h.finish()
    }

    fn draw_all(&self, f: &mut Frame, h: f32) {
        let tall = (h - 5.0).clamp(4.0, 9.0);
        for (k, c) in self.curves.iter().enumerate() {
            let x0 = k as f32 * (MINI_W + MINI_GAP) + 1.0;
            let y_of = |v: f32| (h - tall) / 2.0 + (1.0 - v) * tall;
            let path = Path::new(|b| {
                let mut last = None;
                for i in 0..=MINI_STEPS {
                    let u = i as f32 / MINI_STEPS as f32;
                    let at = (u * c.signal.len().saturating_sub(1) as f32).round() as usize;
                    let y = y_of(stepped(c.signal.get(at).copied().unwrap_or(0.5).clamp(0.0, 1.0), c.levels));
                    let x = x0 + u * (MINI_W - 2.0);
                    match last {
                        None => b.move_to(Point::new(x, y)),
                        Some(was) => {
                            if c.levels > 1 && was != y {
                                b.line_to(Point::new(x, was));
                            }
                            b.line_to(Point::new(x, y));
                        }
                    }
                    last = Some(y);
                }
            });
            let line = Stroke { line_cap: LineCap::Round, line_join: LineJoin::Round, ..Stroke::default().with_width(1.2).with_color(c.color) };
            f.stroke(&path, line);
        }
    }
}

impl<M> canvas::Program<M> for Minis {
    type State = Layer;

    fn draw(&self, layer: &Layer, renderer: &Renderer, _theme: &Theme, bounds: Rectangle, _cursor: mouse::Cursor) -> Vec<Geometry> {
        let size = bounds.size();
        vec![layer.draw(renderer, size, self.key(size), |f| self.draw_all(f, size.height))]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_curve_heard_repeats_from_its_start_and_steps_stand() {
        let h = Heard {
            id: 0,
            signal: Rc::new((0..100).map(|k| k as f32 / 99.0).collect()),
            start: 100.0,
            unit: 200.0,
            map: None,
            levels: 0,
            color: Color::WHITE,
            on: true,
        };
        assert!(h.at(100.0) < 0.01 && (h.at(200.0) - 0.505).abs() < 0.01 && h.at(301.0) < 0.02);
        assert!((h.at(0.0) - 0.505).abs() < 0.01, "the pass before");
        let s = Heard { levels: 2, ..h.clone() };
        assert_eq!((s.at(150.0), s.at(250.0)), (0.0, 1.0));
        let half = Heard { map: Some((Standard::default(), 0.25, 0.75)), ..h };
        assert!((half.at(100.0) - 0.25).abs() < 0.01);
    }
}
