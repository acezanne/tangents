//! A compact rotary knob for one instrument parameter: drag up/down to turn (shift for fine),
//! scroll to step, double-click to reset; a click on its label shows the parameter in the
//! automation lane, and a small dot marks a parameter that has automation. It works in normalised 0..1 travel (so log parameters
//! feel even); the app maps that through the parameter's descriptor.

use crate::ui::piano_roll::label;
use crate::ui::theme::{self, white};
use iced::keyboard;
use iced::widget::canvas::{self, Action, Event, Frame, Geometry, LineCap, Path, Stroke};
use iced::widget::text::Alignment;
use iced::{Element, Point, Radians, Rectangle, Renderer, Theme, mouse};
use std::time::{Duration, Instant};

/// Sweep of the knob in degrees, centred on 12 o'clock.
pub const SWEEP: f32 = 270.0;
/// Pixels of vertical drag for the whole range; shift is ten times finer.
pub const DRAG_RANGE_PX: f32 = 180.0;
pub const FINE: f32 = 10.0;
pub const WIDTH: f32 = 54.0;
pub const HEIGHT: f32 = 58.0;
const DIAL: f32 = 38.0;
const R: f32 = 13.0;
const DOUBLE_CLICK: Duration = Duration::from_millis(350);

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum KnobInput {
    Begin,
    /// Moved by `dy` pixels (down is positive) while held.
    Drag {
        dy: f32,
        fine: bool,
    },
    End,
    Reset,
    /// One wheel step up (+1) or down (-1).
    Step {
        dir: i8,
        fine: bool,
    },
    /// The label was clicked: show the parameter in the automation lane.
    Lane,
}

/// A knob event for parameter `id`.
#[derive(Clone, Debug, PartialEq)]
pub struct KnobEvent {
    pub id: &'static str,
    pub input: KnobInput,
}

/// New normalised value after a drag of `dy` pixels.
pub fn dragged(n: f32, dy: f32, fine: bool) -> f32 {
    (n - dy / (DRAG_RANGE_PX * if fine { FINE } else { 1.0 })).clamp(0.0, 1.0)
}

/// Normalised 0..1 to degrees, 0 = up, clockwise.
pub fn angle(n: f32) -> f32 {
    -SWEEP / 2.0 + SWEEP * n.clamp(0.0, 1.0)
}

pub struct Knob {
    pub id: &'static str,
    pub label: String,
    /// The value as normalised travel, and where its arc starts (the zero of a bipolar range).
    pub value: f32,
    pub origin: f32,
    pub readout: String,
    /// The parameter has automation (its value follows the lane), and it is the lane's.
    pub automated: bool,
    pub in_lane: bool,
}

#[derive(Default)]
pub struct State {
    pressed: bool,
    hovered: bool,
    last_y: f32,
    last_press: Option<Instant>,
    shift: bool,
}

pub fn view<'a>(k: Knob) -> Element<'a, KnobEvent> {
    canvas::Canvas::new(k).width(WIDTH).height(HEIGHT).into()
}

fn ray(c: Point, r: f32, deg: f32) -> Point {
    let (s, co) = (deg - 90.0).to_radians().sin_cos();
    Point::new(c.x + r * co, c.y + r * s)
}

fn arc(c: Point, r: f32, a0: f32, a1: f32) -> Path {
    let (from, to) = if a0 < a1 { (a0, a1) } else { (a1, a0) };
    Path::new(|b| {
        b.move_to(ray(c, r, from));
        b.arc(canvas::path::Arc {
            center: c,
            radius: r,
            start_angle: Radians((from - 90.0).to_radians()),
            end_angle: Radians((to - 90.0).to_radians()),
        });
    })
}

impl canvas::Program<KnobEvent> for Knob {
    type State = State;

    fn update(&self, state: &mut State, event: &Event, bounds: Rectangle, cursor: mouse::Cursor) -> Option<Action<KnobEvent>> {
        let publish = |input| Some(Action::publish(KnobEvent { id: self.id, input }).and_capture());
        let dial = Rectangle { x: bounds.x + (WIDTH - DIAL) / 2.0, y: bounds.y, width: DIAL, height: DIAL };
        match event {
            Event::Keyboard(keyboard::Event::ModifiersChanged(m)) => {
                state.shift = m.shift();
                None
            }
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left))
                if cursor.is_over(Rectangle { y: bounds.y + DIAL, height: HEIGHT - DIAL, ..bounds }) =>
            {
                publish(KnobInput::Lane)
            }
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)) if cursor.is_over(dial) => {
                let now = Instant::now();
                if state.last_press.is_some_and(|t| now.duration_since(t) < DOUBLE_CLICK) {
                    state.last_press = None;
                    return publish(KnobInput::Reset);
                }
                state.last_press = Some(now);
                state.pressed = true;
                state.last_y = cursor.position().map_or(0.0, |p| p.y);
                publish(KnobInput::Begin)
            }
            Event::Mouse(mouse::Event::CursorMoved { position }) if state.pressed => {
                let dy = position.y - state.last_y;
                state.last_y = position.y;
                if dy == 0.0 {
                    return None;
                }
                publish(KnobInput::Drag { dy, fine: state.shift })
            }
            Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)) if state.pressed => {
                state.pressed = false;
                publish(KnobInput::End)
            }
            Event::Mouse(mouse::Event::CursorMoved { .. } | mouse::Event::CursorLeft) => {
                let hovered = cursor.is_over(bounds);
                (hovered != state.hovered).then(|| {
                    state.hovered = hovered;
                    Action::request_redraw()
                })
            }
            Event::Mouse(mouse::Event::WheelScrolled { delta }) if cursor.is_over(dial) => {
                let d = match *delta {
                    mouse::ScrollDelta::Lines { y, .. } => y,
                    mouse::ScrollDelta::Pixels { y, .. } => y / 16.0,
                };
                if d.abs() < 0.2 {
                    return Some(Action::capture());
                }
                publish(KnobInput::Step { dir: if d > 0.0 { 1 } else { -1 }, fine: state.shift })
            }
            _ => None,
        }
    }

    fn draw(&self, state: &State, renderer: &Renderer, _theme: &Theme, bounds: Rectangle, _cursor: mouse::Cursor) -> Vec<Geometry> {
        let mut f = Frame::new(renderer, bounds.size());
        let c = Point::new(WIDTH / 2.0, DIAL / 2.0);
        let hot = state.hovered || state.pressed;
        let round = |w: f32, color| Stroke { line_cap: LineCap::Round, ..Stroke::default().with_width(w).with_color(color) };
        f.stroke(&arc(c, R, -SWEEP / 2.0, SWEEP / 2.0), round(2.5, white(31)));
        let body = Path::circle(c, R - 4.0 + if state.pressed { 0.6 } else { 0.0 });
        f.fill(&body, if hot { theme::SURFACE_3 } else { theme::SURFACE_2 });
        f.stroke(&body, Stroke::default().with_width(1.0).with_color(theme::LINE_STRONG));
        let (a0, a1) = (angle(self.origin), angle(self.value));
        if (a1 - a0).abs() > 0.5 {
            f.stroke(&arc(c, R, a0, a1), round(4.5, theme::fade(theme::ACCENT, 0.25)));
            f.stroke(&arc(c, R, a0, a1), round(2.5, theme::ACCENT));
        }
        f.stroke(&Path::line(ray(c, 3.0, a1), ray(c, R - 5.0, a1)), round(1.5, theme::TEXT));
        let color = if hot {
            theme::TEXT
        } else if self.in_lane {
            theme::ACCENT
        } else {
            theme::TEXT_DIM
        };
        let text = if hot { self.readout.as_str() } else { self.label.as_str() };
        label(&mut f, text, Point::new(WIDTH / 2.0, DIAL + 3.0 + 7.0), theme::CAPTION, color, Alignment::Center);
        if self.automated {
            // Automated: a small accent dot at the dial's shoulder.
            f.fill(&Path::circle(Point::new(c.x + R + 3.0, c.y - R + 1.0), 2.2), theme::ACCENT);
        }
        vec![f.into_geometry()]
    }

    fn mouse_interaction(&self, state: &State, bounds: Rectangle, cursor: mouse::Cursor) -> mouse::Interaction {
        if state.pressed || cursor.is_over(bounds) { mouse::Interaction::ResizingVertically } else { mouse::Interaction::default() }
    }
}

#[cfg(test)]
mod tests {
    use super::{DRAG_RANGE_PX, SWEEP, angle, dragged};

    #[test]
    fn dragging_up_turns_up_and_fine_is_finer() {
        assert!(dragged(0.5, -10.0, false) > 0.5);
        assert!(dragged(0.5, 10.0, false) < 0.5);
        let coarse = dragged(0.5, -10.0, false) - 0.5;
        let fine = dragged(0.5, -10.0, true) - 0.5;
        assert!(fine > 0.0 && fine < coarse);
        assert_eq!(dragged(0.5, -DRAG_RANGE_PX, false), 1.0, "the full range in one sweep, clamped");
        assert_eq!(angle(0.0), -SWEEP / 2.0);
        assert_eq!(angle(0.5), 0.0);
    }
}
