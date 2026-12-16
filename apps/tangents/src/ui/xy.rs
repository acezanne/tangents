//! A small xy pad for a track's two aux sends: across is the send to aux 1, up the send to aux 2,
//! the bottom-left corner is both off. The track's colour dot is the puck (see `puck`: every pad's).
//!
//! A thin outline, a faint fixed cross through the middle and edge ticks (an oscilloscope's
//! graticule, Vectrex-like), in the pads' helper ink; no lines follow the puck. Press on the pad
//! to put the puck there (on the puck itself: pick it up where it is), drag to move it (shift:
//! ten times finer), double-click to send nothing. While hovered or dragged the two levels show
//! quietly at the top.

use crate::ui::knob::FINE;
use crate::ui::piano_roll::label;
use crate::ui::puck;
use crate::ui::theme::{self, ink};
use crate::ui::xy_path::{Glide, Layer};
use iced::keyboard;
use iced::widget::canvas::{self, Action, Event, Frame, Geometry, LineCap, LineDash, Path, Stroke};
use iced::widget::text::Alignment;
use iced::{Color, Element, Point, Rectangle, Renderer, Size, Theme, mouse};
use std::time::{Duration, Instant};

/// The pad's size: square, about four of the wave buttons' area (two by two).
pub const WIDTH: f32 = 52.0;
pub const HEIGHT: f32 = 52.0;
/// Inset of the field from the outline (the puck's room).
const INSET: f32 = 7.0;
/// How near the puck a press picks it up (and the pointer shows its ring and the hand).
const HIT_R: f32 = puck::DOT_R + 4.0;
const DOUBLE_CLICK: Duration = Duration::from_millis(350);

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum XyInput {
    /// Pressed: at this point of the field (0..1 each way), or on the puck (`None`).
    Begin(Option<(f32, f32)>),
    /// Moved by this much of the field (down positive) while held; shift held: `fine`.
    Drag {
        dx: f32,
        dy: f32,
        fine: bool,
    },
    End,
    Reset,
    /// A right click (it does not move the puck): the pad's automation menu.
    Context(crate::ui::knob::Spot),
}

pub struct Xy {
    /// The sends' travel, 0..1 each.
    pub x: f32,
    pub y: f32,
    pub color: Color,
    /// What the two axes read while hovered or held ("1 off", "2 -12 db"): across, up.
    pub readout: (String, String),
    pub dim: bool,
    /// On the mixer's lighter ground (the panel's sends), not the plain dark one.
    pub lift: bool,
    /// Its automation's route, dot and the hand's trail (see `xy_path`).
    pub route: Glide,
    /// A word drawn faintly in its middle, under the graticule's marks and the puck (the
    /// inspector's sends pad: "aux"). Drawn only: it takes no input and no room.
    pub watermark: Option<&'static str>,
}

#[derive(Default)]
pub struct State {
    pressed: bool,
    hovered: bool,
    /// The pointer on the puck: its ring shows.
    on_puck: bool,
    last: Point,
    last_press: Option<Instant>,
    shift: bool,
    /// The route's drawings and the hand's trail (see `xy_path`).
    layer: Layer,
}

pub fn view<'a, M: 'a>(xy: Xy, on: impl Fn(XyInput) -> M + 'a) -> Element<'a, M> {
    let e: Element<'a, XyInput> = canvas::Canvas::new(xy).width(WIDTH).height(HEIGHT).into();
    e.map(on)
}

/// The field (where the puck's centre can be) in the pad's own coordinates.
fn field() -> Rectangle {
    Rectangle::new(Point::new(INSET, INSET), Size::new(WIDTH - 2.0 * INSET, HEIGHT - 2.0 * INSET))
}

/// Travel (0..1 each, up positive) for a point of the pad.
pub fn travel_at(p: Point) -> (f32, f32) {
    let f = field();
    (((p.x - f.x) / f.width).clamp(0.0, 1.0), (1.0 - (p.y - f.y) / f.height).clamp(0.0, 1.0))
}

/// Travel after a drag of (`dx`, `dy`) of the field (screen direction: down positive).
pub fn dragged((x, y): (f32, f32), dx: f32, dy: f32, fine: bool) -> (f32, f32) {
    let k = if fine { 1.0 / FINE } else { 1.0 };
    ((x + dx * k).clamp(0.0, 1.0), (y - dy * k).clamp(0.0, 1.0))
}

impl Xy {
    fn puck(&self) -> Point {
        let f = field();
        Point::new(f.x + self.x.clamp(0.0, 1.0) * f.width, f.y + (1.0 - self.y.clamp(0.0, 1.0)) * f.height)
    }
}

impl canvas::Program<XyInput> for Xy {
    type State = State;

    fn update(&self, state: &mut State, event: &Event, bounds: Rectangle, cursor: mouse::Cursor) -> Option<Action<XyInput>> {
        let publish = |input| Some(Action::publish(input).and_capture());
        match event {
            // A fading trail's frames.
            Event::Window(_) => state.layer.frame(event),
            Event::Keyboard(keyboard::Event::ModifiersChanged(m)) => {
                state.shift = m.shift();
                None
            }
            // A right click: its menu (automation), where it is.
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Right)) if cursor.is_over(bounds) => {
                let at = cursor.position()?;
                publish(XyInput::Context(crate::ui::knob::Spot { at, bounds }))
            }
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)) => {
                let p = cursor.position_in(bounds)?;
                let now = Instant::now();
                if state.last_press.is_some_and(|t| now.duration_since(t) < DOUBLE_CLICK) {
                    state.last_press = None;
                    return publish(XyInput::Reset);
                }
                state.last_press = Some(now);
                state.pressed = true;
                state.last = p;
                let on_puck = p.distance(self.puck()) <= HIT_R;
                state.layer.begin(if on_puck { (self.x, self.y) } else { travel_at(p) });
                publish(XyInput::Begin((!on_puck).then(|| travel_at(p))))
            }
            Event::Mouse(mouse::Event::CursorMoved { .. }) if state.pressed => {
                let p = cursor.position_from(bounds.position())?;
                let (dx, dy) = (p.x - state.last.x, p.y - state.last.y);
                state.last = p;
                if dx == 0.0 && dy == 0.0 {
                    return None;
                }
                let f = field();
                let (dx, dy) = (dx / f.width, dy / f.height);
                state.layer.drag(dx, dy, state.shift);
                publish(XyInput::Drag { dx, dy, fine: state.shift })
            }
            Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)) if state.pressed => {
                state.pressed = false;
                state.on_puck = puck::over(cursor, bounds, self.puck(), HIT_R);
                state.layer.end();
                publish(XyInput::End)
            }
            Event::Mouse(mouse::Event::CursorMoved { .. } | mouse::Event::CursorLeft) => {
                let hovered = cursor.is_over(bounds);
                let on_puck = puck::over(cursor, bounds, self.puck(), HIT_R);
                (hovered != state.hovered || on_puck != state.on_puck).then(|| {
                    state.hovered = hovered;
                    state.on_puck = on_puck;
                    Action::request_redraw()
                })
            }
            _ => None,
        }
    }

    fn draw(&self, state: &State, renderer: &Renderer, _theme: &Theme, bounds: Rectangle, cursor: mouse::Cursor) -> Vec<Geometry> {
        let mut f = Frame::new(renderer, bounds.size());
        let hot = state.hovered || state.pressed;
        let line = |w: f32, c: Color| Stroke { line_cap: LineCap::Round, ..Stroke::default().with_width(w).with_color(c) };
        let fl = field();
        // The outline and graticule.
        let outline = Path::rounded_rectangle(Point::new(0.5, 0.5), Size::new(WIDTH - 1.0, HEIGHT - 1.0), 4.0.into());
        // Every pad on the secondary background (see `theme::pad_face`); the sends' pad, on the
        // mixer's own ground already, keeps a firmer edge so it still reads as a pad.
        for c in theme::pad_face(hot) {
            f.fill(&outline, c);
        }
        let edge = if self.lift { 18 } else { 0 };
        f.stroke(&outline, line(1.0, ink(if hot { 66 } else { 44 } + edge)));
        // Its word, faint in the middle, under the graticule, the lines and the puck.
        if let Some(w) = self.watermark {
            label(&mut f, w, Point::new(WIDTH / 2.0, HEIGHT / 2.0), theme::CAPTION - 1.5, theme::pad_helper(), Alignment::Center);
        }
        let (cx, cy) = ((fl.x + fl.width / 2.0).round() + 0.5, (fl.y + fl.height / 2.0).round() + 0.5);
        let dash = Stroke { line_dash: LineDash { segments: &[1.0, 3.0], offset: 0 }, ..line(1.0, theme::pad_helper_at(0.3)) };
        f.stroke(&Path::line(Point::new(cx, fl.y), Point::new(cx, fl.y + fl.height)), dash);
        f.stroke(&Path::line(Point::new(fl.x, cy), Point::new(fl.x + fl.width, cy)), dash);
        for i in 1..4 {
            let t = i as f32 / 4.0;
            let x = (fl.x + t * fl.width).round() + 0.5;
            let y = (fl.y + t * fl.height).round() + 0.5;
            f.stroke(&Path::line(Point::new(x, HEIGHT - 1.0), Point::new(x, HEIGHT - 3.5)), line(1.0, theme::pad_helper_at(0.5)));
            f.stroke(&Path::line(Point::new(1.0, y), Point::new(3.5, y)), line(1.0, theme::pad_helper_at(0.5)));
        }
        let p = self.puck();
        let a = if self.dim { 0.45 } else { 1.0 };
        // The automation's route (cached), then the trail, then the puck (the track's dot, with
        // a little glow; its ring under the pointer or held), and the automation's dot on it.
        let size = f.size();
        let mut out = vec![f.into_geometry()];
        out.extend(state.layer.route(renderer, size, fl, &self.route, self.color));
        let mut f = Frame::new(renderer, size);
        state.layer.marks(&mut f, fl, &self.route, self.color, (self.x, self.y));
        puck::draw(&mut f, p, self.color, a, puck::Ring::of(state.pressed, puck::over(cursor, bounds, p, HIT_R)));
        crate::ui::xy_path::dot(&mut f, fl, &self.route, self.color);
        if hot {
            let (one, two) = &self.readout;
            // Small: across along the bottom edge, up at the top left, inside the outline.
            label(&mut f, one, Point::new(WIDTH - 4.0, HEIGHT - 9.0), theme::CAPTION - 2.5, theme::text(), Alignment::Right);
            label(&mut f, two, Point::new(4.0, 8.0), theme::CAPTION - 2.5, theme::text(), Alignment::Left);
        }
        out.push(f.into_geometry());
        out
    }

    fn mouse_interaction(&self, state: &State, bounds: Rectangle, cursor: mouse::Cursor) -> mouse::Interaction {
        puck::interaction(state.pressed, puck::over(cursor, bounds, self.puck(), HIT_R), cursor.is_over(bounds), mouse::Interaction::Crosshair)
    }
}

#[cfg(test)]
mod tests {
    use super::{HEIGHT, INSET, WIDTH, dragged, travel_at};
    use iced::Point;

    #[test]
    fn the_bottom_left_is_off_and_up_is_aux_two() {
        assert_eq!(travel_at(Point::new(INSET, HEIGHT - INSET)), (0.0, 0.0));
        assert_eq!(travel_at(Point::new(WIDTH, 0.0)), (1.0, 1.0));
        assert_eq!(travel_at(Point::new(-5.0, HEIGHT + 5.0)), (0.0, 0.0), "clamped");
        let (x, y) = dragged((0.5, 0.5), 0.1, -0.2, false);
        assert!((x - 0.6).abs() < 1e-6 && (y - 0.7).abs() < 1e-6, "right and up");
        let (x, _) = dragged((0.5, 0.5), 0.1, 0.0, true);
        assert!((x - 0.51).abs() < 1e-6, "shift is finer");
    }
}
