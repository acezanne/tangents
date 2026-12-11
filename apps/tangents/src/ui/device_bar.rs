//! A device parameter's bar: a hairline rail, lit from its rest (the start, or the middle for a
//! parameter that rests there) to the value, a round handle; hollow and unlit while the value is
//! unset. A stepped parameter shows a tick per setting and moves between them. Dragging
//! anywhere on it sets the value there; a right click is its automation menu.

use crate::ui::knob::Spot;
use crate::ui::theme::{self, fade};
use iced::widget::canvas::{self, Action, Event, Frame, Geometry, Path, Stroke};
use iced::{Point, Rectangle, Renderer, Theme, mouse};

pub const HEIGHT: f32 = 16.0;
const R: f32 = 4.5;

/// What the bar publishes: a press and the drag (travel 0…1, snapped to a step when stepped),
/// the let-go, a right click.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum BarInput {
    Begin(f32),
    Move(f32),
    End,
    Context(Spot),
}

pub struct Bar {
    /// Where the value is, 0…1.
    pub at: f32,
    pub set: bool,
    /// Settings it steps between (0: continuous).
    pub steps: usize,
    pub centred: bool,
}

#[derive(Default)]
pub struct State {
    pressed: bool,
}

impl Bar {
    fn travel(&self, x: f32, b: Rectangle) -> f32 {
        let t = ((x - b.x - R) / (b.width - 2.0 * R).max(1.0)).clamp(0.0, 1.0);
        if self.steps >= 2 {
            let n = (self.steps - 1) as f32;
            (t * n).round() / n
        } else {
            t
        }
    }
}

impl canvas::Program<BarInput> for Bar {
    type State = State;

    fn update(&self, state: &mut State, event: &Event, bounds: Rectangle, cursor: mouse::Cursor) -> Option<Action<BarInput>> {
        let publish = |i| Some(Action::publish(i).and_capture());
        match event {
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Right)) if cursor.is_over(bounds) => {
                let at = cursor.position()?;
                publish(BarInput::Context(Spot { at, bounds }))
            }
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)) if cursor.is_over(bounds) => {
                state.pressed = true;
                publish(BarInput::Begin(self.travel(cursor.position()?.x, bounds)))
            }
            Event::Mouse(mouse::Event::CursorMoved { position }) if state.pressed => publish(BarInput::Move(self.travel(position.x, bounds))),
            Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)) if state.pressed => {
                state.pressed = false;
                publish(BarInput::End)
            }
            _ => None,
        }
    }

    fn draw(&self, state: &State, renderer: &Renderer, _theme: &Theme, bounds: Rectangle, cursor: mouse::Cursor) -> Vec<Geometry> {
        let mut f = Frame::new(renderer, bounds.size());
        let hot = state.pressed || cursor.is_over(bounds);
        let (x0, x1) = (R, bounds.width - R);
        let y = bounds.height / 2.0;
        let x_of = |t: f32| x0 + (x1 - x0) * t.clamp(0.0, 1.0);
        f.stroke(&Path::line(Point::new(x0, y), Point::new(x1, y)), Stroke::default().with_width(1.0).with_color(theme::line_strong()));
        if self.steps >= 2 {
            for k in 0..self.steps {
                let x = x_of(k as f32 / (self.steps - 1) as f32).round() + 0.5;
                f.stroke(
                    &Path::line(Point::new(x, y - 3.0), Point::new(x, y + 3.0)),
                    Stroke::default().with_width(1.0).with_color(theme::line_strong()),
                );
            }
        }
        let x = x_of(self.at);
        if self.set {
            let from = if self.centred { x_of(0.5) } else { x0 };
            f.stroke(
                &Path::line(Point::new(from, y), Point::new(x, y)),
                Stroke::default().with_width(2.0).with_color(fade(theme::accent(), if hot { 0.9 } else { 0.7 })),
            );
            f.fill(&Path::circle(Point::new(x, y), if hot { R + 0.5 } else { R }), if hot { theme::text() } else { theme::text_dim() });
        } else {
            f.stroke(
                &Path::circle(Point::new(x, y), R - 0.5),
                Stroke::default().with_width(1.25).with_color(if hot { theme::text() } else { theme::text_faint() }),
            );
        }
        vec![f.into_geometry()]
    }

    fn mouse_interaction(&self, state: &State, bounds: Rectangle, cursor: mouse::Cursor) -> mouse::Interaction {
        if state.pressed {
            mouse::Interaction::Grabbing
        } else if cursor.is_over(bounds) {
            mouse::Interaction::Pointer
        } else {
            mouse::Interaction::default()
        }
    }
}
