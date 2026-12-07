//! A tiny pan control for a mixer strip: a short hairline with a centre notch and a tick where
//! the pan is. Drag it sideways (shift: finer), double-click to centre. A click without a drag
//! asks for the full-size control (the app opens it in a popover under the strip), and while it
//! is dragged the popover shows too, so the small one never has to be read precisely.
//!
//! It speaks the knob's language, sideways: right is up (`KnobInput::Drag { dy: -dx }`); a click
//! without a drag ends with `KnobInput::Lane` instead of `End` ("show me the big one").

use crate::ui::knob::KnobInput;
use crate::ui::theme::{self, white};
use iced::keyboard;
use iced::widget::canvas::{self, Action, Event, Frame, Geometry, LineCap, Path, Stroke};
use iced::{Element, Point, Rectangle, Renderer, Theme, mouse};
use std::time::{Duration, Instant};

pub const WIDTH: f32 = 26.0;
pub const HEIGHT: f32 = 12.0;
/// Points of sideways drag for the whole travel (left to right).
pub const DRAG_RANGE_PX: f32 = 120.0;
const DOUBLE_CLICK: Duration = Duration::from_millis(350);

pub struct Pan {
    /// -1 (left) .. 1 (right).
    pub value: f32,
    pub dim: bool,
}

#[derive(Default)]
pub struct State {
    pressed: bool,
    moved: bool,
    hovered: bool,
    last_x: f32,
    last_press: Option<Instant>,
    shift: bool,
}

pub fn view<'a, M: 'a>(p: Pan, on: impl Fn(KnobInput) -> M + 'a) -> Element<'a, M> {
    let e: Element<'a, KnobInput> = canvas::Canvas::new(p).width(WIDTH).height(HEIGHT).into();
    e.map(on)
}

/// The pan after a sideways drag of `dx` points.
pub fn dragged(pan: f32, dx: f32, fine: bool) -> f32 {
    (pan + 2.0 * dx / (DRAG_RANGE_PX * if fine { 10.0 } else { 1.0 })).clamp(-1.0, 1.0)
}

impl canvas::Program<KnobInput> for Pan {
    type State = State;

    fn update(&self, state: &mut State, event: &Event, bounds: Rectangle, cursor: mouse::Cursor) -> Option<Action<KnobInput>> {
        let publish = |input| Some(Action::publish(input).and_capture());
        match event {
            Event::Keyboard(keyboard::Event::ModifiersChanged(m)) => {
                state.shift = m.shift();
                None
            }
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)) if cursor.is_over(bounds) => {
                let now = Instant::now();
                if state.last_press.is_some_and(|t| now.duration_since(t) < DOUBLE_CLICK) {
                    state.last_press = None;
                    return publish(KnobInput::Reset);
                }
                state.last_press = Some(now);
                (state.pressed, state.moved) = (true, false);
                state.last_x = cursor.position().map_or(0.0, |p| p.x);
                publish(KnobInput::Begin)
            }
            Event::Mouse(mouse::Event::CursorMoved { position }) if state.pressed => {
                let dx = position.x - state.last_x;
                state.last_x = position.x;
                if dx == 0.0 {
                    return None;
                }
                state.moved = true;
                // Right is up.
                publish(KnobInput::Drag { dy: -dx, fine: state.shift })
            }
            Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)) if state.pressed => {
                state.pressed = false;
                publish(if state.moved { KnobInput::End } else { KnobInput::Lane })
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

    fn draw(&self, state: &State, renderer: &Renderer, _theme: &Theme, bounds: Rectangle, _cursor: mouse::Cursor) -> Vec<Geometry> {
        let mut f = Frame::new(renderer, bounds.size());
        let hot = state.hovered || state.pressed;
        let y = (HEIGHT / 2.0).round() + 0.5;
        let (x0, x1) = (3.0, WIDTH - 3.0);
        let mid = (WIDTH / 2.0).round() + 0.5;
        let line = |w: f32, c| Stroke { line_cap: LineCap::Round, ..Stroke::default().with_width(w).with_color(c) };
        f.stroke(&Path::line(Point::new(x0, y), Point::new(x1, y)), line(1.0, white(if hot { 60 } else { 36 })));
        f.stroke(&Path::line(Point::new(mid, y - 2.5), Point::new(mid, y + 2.5)), line(1.0, white(56)));
        let at = mid + self.value.clamp(-1.0, 1.0) * (x1 - mid);
        let a = if self.dim { 0.45 } else { 1.0 };
        if (at - mid).abs() > 0.5 {
            f.stroke(&Path::line(Point::new(mid, y), Point::new(at, y)), line(1.5, theme::fade(theme::ACCENT, 0.7 * a)));
        }
        f.stroke(&Path::line(Point::new(at, y - 3.5), Point::new(at, y + 3.5)), line(1.5, theme::fade(theme::TEXT, if hot { 1.0 } else { 0.8 * a })));
        vec![f.into_geometry()]
    }

    fn mouse_interaction(&self, state: &State, bounds: Rectangle, cursor: mouse::Cursor) -> mouse::Interaction {
        if state.pressed || cursor.is_over(bounds) { mouse::Interaction::ResizingHorizontally } else { mouse::Interaction::default() }
    }
}

#[cfg(test)]
mod tests {
    use super::{DRAG_RANGE_PX, dragged};

    #[test]
    fn a_drag_across_the_range_pans_fully_and_shift_is_finer() {
        assert_eq!(dragged(-1.0, DRAG_RANGE_PX, false), 1.0);
        assert!(dragged(0.0, 6.0, true) < dragged(0.0, 6.0, false));
        assert_eq!(dragged(0.5, -1000.0, false), -1.0);
    }
}
