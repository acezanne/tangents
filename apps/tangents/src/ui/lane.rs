//! The automation lane canvas: one instrument parameter over the shared time axis, under the
//! piano roll. The gutter names the parameter and its range; the body draws the grid, the curve
//! as the engine plays it (filled below the line), the points, the playhead, and while a point is
//! dragged its value in the parameter's unit.
//!
//! Like the other editors it only draws and reports the pointer ([`LaneInput`]); the app decides
//! (`app::lane`). Two cached layers (grid, curve with points and gutter) are redrawn only when
//! what they show changes.

use crate::model::automation::{self, LanePoint, LaneView};
use crate::model::viewport::GUTTER;
use crate::state::Tool;
use crate::ui::piano_roll::{Layer, label};
use crate::ui::synth_pane::readout;
use crate::ui::theme::{self, fade, ink};
use crate::ui::timeline::{self, Head, Time, hair_h, rounded, vline};
use iced::keyboard;
use iced::widget::canvas::{self, Action, Event, Frame, Geometry, LineCap, LineJoin, Path, Stroke};
use iced::widget::text::Alignment;
use iced::{Point, Rectangle, Renderer, Size, Theme, mouse};
use soundcraft_dsp::ParamInfo;
use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::time::{Duration, Instant};

const DOUBLE_CLICK: Duration = Duration::from_millis(350);
const POINT_R: f32 = 3.5;

/// What the pointer did; positions are canvas-local. `free`: alt/option held (no snapping).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum LaneInput {
    Press { at: Point, shift: bool, free: bool },
    Drag { at: Point, free: bool },
    Release { at: Point },
    DoubleClick { at: Point },
    Wheel { at: Point, dx: f32, dy: f32, zoom: bool, lines: bool },
    Resized(Size),
}

#[derive(Default)]
pub struct Caches {
    pub grid: Layer,
    pub curve: Layer,
}

pub struct Lane<'a> {
    pub points: &'a [LanePoint],
    pub selection: &'a [i64],
    /// The parameter's descriptor and short name; `None` when the lane cannot be used.
    pub param: Option<(&'static ParamInfo, &'a str)>,
    /// What the parameter is without automation (the knob), drawn while the lane is empty.
    pub stored: Option<f32>,
    pub time: Time,
    pub head: Head,
    pub tool: Tool,
    /// The keyboard acts on the lane's points.
    pub focused: bool,
    pub marquee: Option<Rectangle>,
    /// The wave being stamped, as it will be (screen points).
    pub draft: Vec<Point>,
    /// The point being dragged (by position), whose value is shown beside it.
    pub dragging: Option<i64>,
    /// Shown instead of the lane when it cannot be used.
    pub unavailable: Option<&'a str>,
    pub muted: bool,
    pub caches: &'a Caches,
}

#[derive(Default)]
pub struct Pointer {
    pressed: bool,
    hover: Option<usize>,
    shift: bool,
    alt: bool,
    zoom: bool,
    size: Size,
    last_press: Option<(Instant, Point)>,
}

fn hash_of(f: impl FnOnce(&mut DefaultHasher)) -> u64 {
    let mut h = DefaultHasher::new();
    f(&mut h);
    h.finish()
}

/// `s` cut to `max` characters with an ellipsis.
fn short(s: &str, max: usize) -> String {
    if s.chars().count() <= max { s.to_string() } else { format!("{}…", s.chars().take(max.saturating_sub(1)).collect::<String>()) }
}

impl Lane<'_> {
    fn view(&self, size: Size) -> LaneView {
        LaneView { vp: self.time.vp, height: size.height }
    }

    fn draw_grid(&self, f: &mut Frame, size: Size) {
        let area = timeline::body(size.width, 0.0, size.height);
        f.with_clip(area, |f| {
            let v = self.view(size);
            // The value range's quarters, as graph-paper rows; the middle one a rank up.
            for k in 0..=4 {
                hair_h(f, v.y_of(k as f32 / 4.0), GUTTER, size.width, if k == 2 { theme::grid_beat() } else { theme::grid_row() });
            }
            timeline::grid(f, &self.time, 0.0, size.height, size.width);
        });
    }

    /// The curve's points on screen, every two pixels from the gutter to the arrangement's end.
    fn curve(&self, size: Size, info: &ParamInfo) -> Vec<Point> {
        let v = self.view(size);
        let end = self.time.vp.x_of(self.time.total).min(timeline::right(size.width));
        let mut out = Vec::new();
        let mut x = GUTTER;
        while x <= end {
            let t = self.time.vp.ticks_at(x).max(0.0);
            if let Some(val) = automation::value_at(self.points, t) {
                out.push(Point::new(x, v.y_of(info.to_normalized(val))));
            }
            x += 2.0;
        }
        // Exact corners at the points themselves, so they sit on the line.
        for p in self.points {
            let at = v.pos(p, info);
            if (GUTTER..=end).contains(&at.x) {
                out.push(at);
            }
        }
        out.sort_by(|a, b| a.x.total_cmp(&b.x));
        out
    }

    fn draw_curve(&self, f: &mut Frame, size: Size) {
        let area = timeline::body(size.width, 0.0, size.height);
        let Some((info, name)) = self.param else {
            timeline::gutter(f, 0.0, size.height);
            return;
        };
        let v = self.view(size);
        let alpha = if self.muted { 0.5 } else { 1.0 };
        f.with_clip(area, |f| {
            if self.points.is_empty() {
                // The knob's value, dashed, and how to begin.
                if let Some(s) = self.stored {
                    let y = v.y_of(info.to_normalized(s)).round() + 0.5;
                    let end = self.time.vp.x_of(self.time.total).min(timeline::right(size.width));
                    let dash = canvas::LineDash { segments: &[3.0, 4.0], offset: 0 };
                    f.stroke(
                        &Path::line(Point::new(GUTTER, y), Point::new(end, y)),
                        Stroke { line_dash: dash, ..Stroke::default().with_width(1.0).with_color(fade(theme::accent(), 0.45)) },
                    );
                }
                let hint = if self.tool == Tool::Draw { "click to add points" } else { "press d to draw points" };
                label(f, hint, Point::new(GUTTER + 12.0, size.height / 2.0), theme::CAPTION, theme::text_faint(), Alignment::Left);
                return;
            }
            let line = self.curve(size, info);
            if let (Some(first), Some(last)) = (line.first(), line.last()) {
                let bottom = size.height;
                let fill = Path::new(|b| {
                    b.move_to(Point::new(first.x, bottom));
                    for p in &line {
                        b.line_to(*p);
                    }
                    b.line_to(Point::new(last.x, bottom));
                    b.close();
                });
                f.fill(&fill, fade(theme::accent(), 0.14 * alpha));
                let stroke = Path::new(|b| {
                    b.move_to(*first);
                    for p in &line[1..] {
                        b.line_to(*p);
                    }
                });
                let s = Stroke {
                    line_cap: LineCap::Round,
                    line_join: LineJoin::Round,
                    ..Stroke::default().with_width(1.6).with_color(fade(theme::accent(), alpha))
                };
                f.stroke(&stroke, s);
            }
            for p in self.points {
                let c = v.pos(p, info);
                if c.x < GUTTER - POINT_R || c.x > size.width + POINT_R {
                    continue;
                }
                let selected = self.selection.contains(&p.at);
                let disc = Path::circle(c, POINT_R + if selected { 0.5 } else { 0.0 });
                let (fill, edge) = match (selected, self.focused) {
                    (true, true) => (theme::text(), theme::accent()),
                    (true, false) => (ink(150), ink(150)),
                    _ => (theme::background(), fade(theme::accent(), alpha)),
                };
                f.fill(&disc, fill);
                f.stroke(&disc, Stroke::default().with_width(1.4).with_color(edge));
            }
        });
        // The gutter: the parameter's name and the values at the top and bottom of the lane.
        timeline::gutter(f, 0.0, size.height);
        let name_color = if self.focused { theme::accent() } else { theme::text_dim() };
        label(f, &short(name, 9), Point::new(10.0, size.height / 2.0), 10.5, name_color, Alignment::Left);
        label(f, &short(&readout(info, info.max), 9), Point::new(10.0, PAD_LABEL), 9.5, theme::text_faint(), Alignment::Left);
        label(f, &short(&readout(info, info.min), 9), Point::new(10.0, size.height - PAD_LABEL), 9.5, theme::text_faint(), Alignment::Left);
    }

    fn draw_live(&self, f: &mut Frame, size: Size, hover: Option<usize>) {
        let v = self.view(size);
        let area = timeline::body(size.width, 0.0, size.height);
        if let Some((info, _)) = self.param {
            f.with_clip(area, |f| {
                if let Some(p) = hover.and_then(|i| self.points.get(i)) {
                    f.stroke(&Path::circle(v.pos(p, info), POINT_R + 3.0), Stroke::default().with_width(1.0).with_color(ink(140)));
                }
                if let Some(p) = self.dragging.and_then(|at| self.points.iter().find(|p| p.at == at)) {
                    let c = v.pos(p, info);
                    let text = readout(info, p.value);
                    let w = 8.0 + 6.2 * text.chars().count() as f32;
                    // Beside the point, flipped to stay inside the lane.
                    let x = if c.x + 10.0 + w > timeline::right(size.width) { c.x - 10.0 - w } else { c.x + 10.0 };
                    let y = (c.y - 9.0).clamp(1.0, size.height - 19.0);
                    rounded(f, Rectangle { x, y, width: w, height: 18.0 }, 5.0, theme::secondary_ground());
                    label(f, &text, Point::new(x + w / 2.0, y + 9.0), theme::CAPTION, theme::text(), Alignment::Center);
                }
            });
        }
        if self.draft.len() > 1 {
            let path = Path::new(|b| {
                b.move_to(self.draft[0]);
                for p in &self.draft[1..] {
                    b.line_to(*p);
                }
            });
            f.stroke(&path, Stroke::default().with_width(1.5).with_color(theme::text()));
        }
        if let Some(r) = self.marquee {
            f.fill_rectangle(r.position(), r.size(), theme::fade(theme::accent(), 20.0 / 255.0));
            let dash = canvas::LineDash { segments: &[4.0, 3.0], offset: 0 };
            let rect = Path::rectangle(Point::new(r.x.round() + 0.5, r.y.round() + 0.5), Size::new(r.width.round(), r.height.round()));
            f.stroke(&rect, Stroke { line_dash: dash, ..Stroke::default().with_width(1.0).with_color(ink(140)) });
        }
        crate::ui::region::dim(f, &self.time, (0.0, size.height), size.width);
        timeline::playhead(f, &self.time, Head { marker: false, ..self.head }, (0.0, size.height), size.width);
        if let Some(msg) = self.unavailable {
            label(f, msg, Point::new(GUTTER + 12.0, size.height / 2.0), theme::TEXT_SM, theme::text_dim(), Alignment::Left);
        }
        // The keyboard acts here: an accent edge on the lane's left.
        if self.focused {
            vline(f, GUTTER - 1.0, 0.0, size.height, fade(theme::accent(), 0.8));
        }
    }
}

const PAD_LABEL: f32 = 9.0;

impl canvas::Program<LaneInput> for Lane<'_> {
    type State = Pointer;

    fn update(&self, state: &mut Pointer, event: &Event, bounds: Rectangle, cursor: mouse::Cursor) -> Option<Action<LaneInput>> {
        let size = bounds.size();
        if state.size != size {
            state.size = size;
            return Some(Action::publish(LaneInput::Resized(size)));
        }
        let at = cursor.position_in(bounds);
        let local = |p: Point| Point::new(p.x - bounds.x, p.y - bounds.y);
        match event {
            Event::Keyboard(keyboard::Event::ModifiersChanged(m)) => {
                state.shift = m.shift();
                state.alt = m.alt();
                state.zoom = m.command() || m.control();
                None
            }
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)) => {
                let at = at?;
                if at.x > timeline::right(size.width) {
                    return None;
                }
                if self.param.is_none() {
                    return Some(Action::capture());
                }
                let now = Instant::now();
                if state.last_press.is_some_and(|(t, p)| now.duration_since(t) < DOUBLE_CLICK && p.distance(at) < 5.0) {
                    state.last_press = None;
                    return Some(Action::publish(LaneInput::DoubleClick { at }).and_capture());
                }
                state.last_press = Some((now, at));
                state.pressed = true;
                Some(Action::publish(LaneInput::Press { at, shift: state.shift, free: state.alt }).and_capture())
            }
            Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)) if state.pressed => {
                state.pressed = false;
                let at = cursor.position().map_or(Point::ORIGIN, local);
                Some(Action::publish(LaneInput::Release { at }).and_capture())
            }
            Event::Mouse(mouse::Event::CursorMoved { .. }) if state.pressed => {
                let p = cursor.position()?;
                Some(Action::publish(LaneInput::Drag { at: local(p), free: state.alt }).and_capture())
            }
            Event::Mouse(mouse::Event::CursorMoved { .. } | mouse::Event::CursorLeft) => {
                let hover = match (at, self.param) {
                    (Some(p), Some((info, _))) => automation::hit(self.points, info, &self.view(size), p),
                    _ => None,
                };
                (hover != state.hover).then(|| {
                    state.hover = hover;
                    Action::request_redraw()
                })
            }
            Event::Mouse(mouse::Event::WheelScrolled { delta }) => {
                let at = at?;
                let (dx, dy) = match *delta {
                    mouse::ScrollDelta::Lines { x, y } => (-x * 16.0, -y * 16.0),
                    mouse::ScrollDelta::Pixels { x, y } => (-x, -y),
                };
                Some(Action::publish(LaneInput::Wheel { at, dx, dy, zoom: state.zoom, lines: matches!(delta, mouse::ScrollDelta::Lines { .. }) }).and_capture())
            }
            _ => None,
        }
    }

    fn draw(&self, state: &Pointer, renderer: &Renderer, _theme: &Theme, bounds: Rectangle, _cursor: mouse::Cursor) -> Vec<Geometry> {
        let size = bounds.size();
        let view_key = |h: &mut DefaultHasher| {
            size.width.to_bits().hash(h);
            size.height.to_bits().hash(h);
            self.time.hash_into(h);
        };
        let grid = self.caches.grid.draw(renderer, size, hash_of(view_key), |f| self.draw_grid(f, size));
        let curve_key = hash_of(|h| {
            view_key(h);
            for p in self.points {
                (p.at, p.ticks, p.value.to_bits()).hash(h);
            }
            (self.selection, self.focused, self.muted, self.tool == Tool::Draw).hash(h);
            self.param.map(|(i, n)| (i.id, n)).hash(h);
            self.stored.map(f32::to_bits).hash(h);
        });
        let curve = self.caches.curve.draw(renderer, size, curve_key, |f| self.draw_curve(f, size));
        let mut live = Frame::new(renderer, size);
        self.draw_live(&mut live, size, if state.pressed { None } else { state.hover });
        vec![grid, curve, live.into_geometry()]
    }

    fn mouse_interaction(&self, state: &Pointer, bounds: Rectangle, cursor: mouse::Cursor) -> mouse::Interaction {
        let Some(p) = cursor.position_in(bounds) else {
            return if state.pressed { mouse::Interaction::Grabbing } else { mouse::Interaction::default() };
        };
        if self.param.is_none() || p.x < GUTTER || p.x > timeline::right(bounds.width) {
            return mouse::Interaction::default();
        }
        match state.hover {
            Some(_) if state.pressed => mouse::Interaction::Grabbing,
            Some(_) => mouse::Interaction::Grab,
            None if self.tool == Tool::Draw => mouse::Interaction::Crosshair,
            None => mouse::Interaction::default(),
        }
    }
}
