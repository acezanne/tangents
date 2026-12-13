//! A small on/off switch for a sound parameter: a hairline pill, its dot left when off and right
//! when on (then lit in the accent, softly glowing). It shows the parameter as it sounds (driven
//! by the matrix or a lane, held by a key), not only as set. A press switches it, its release
//! ends the gesture, a right click is its automation menu.

use crate::ui::knob::Spot;
use crate::ui::theme::{self, fade};
use iced::widget::canvas::{self, Action, Event, Frame, Geometry, Path, Stroke};
use iced::{Point, Rectangle, Renderer, Size, Theme, mouse};

pub const WIDTH: f32 = 24.0;
pub const HEIGHT: f32 = 14.0;

/// What a switch publishes (and the hold key sends: `Hold`, see `app::aux_solo`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum SwitchInput {
    Press,
    Release,
    /// Held on by a key (true) or let go (false): on while held, as it was after.
    Hold(bool),
    Context(Spot),
}

pub struct Switch {
    /// As it sounds now.
    pub on: bool,
    /// Something else decides it (the matrix, a lane): a faint accent ring says so.
    pub driven: bool,
}

#[derive(Default)]
pub struct State {
    pressed: bool,
}

impl canvas::Program<SwitchInput> for Switch {
    type State = State;

    fn update(&self, state: &mut State, event: &Event, bounds: Rectangle, cursor: mouse::Cursor) -> Option<Action<SwitchInput>> {
        let publish = |i| Some(Action::publish(i).and_capture());
        match event {
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Right)) if cursor.is_over(bounds) => {
                let at = cursor.position()?;
                publish(SwitchInput::Context(Spot { at, bounds }))
            }
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)) if cursor.is_over(bounds) => {
                state.pressed = true;
                publish(SwitchInput::Press)
            }
            Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)) if state.pressed => {
                state.pressed = false;
                publish(SwitchInput::Release)
            }
            _ => None,
        }
    }

    fn draw(&self, state: &State, renderer: &Renderer, _theme: &Theme, bounds: Rectangle, cursor: mouse::Cursor) -> Vec<Geometry> {
        let mut f = Frame::new(renderer, bounds.size());
        let hot = state.pressed || cursor.is_over(bounds);
        let r = (HEIGHT - 2.0) / 2.0;
        let pill = Path::rounded_rectangle(Point::new(1.0, 1.0), Size::new(WIDTH - 2.0, HEIGHT - 2.0), r.into());
        let edge = match (self.on, self.driven) {
            (true, _) => fade(theme::accent(), 0.9),
            (false, true) => fade(theme::accent(), 0.5),
            (false, false) if hot => theme::text_dim(),
            (false, false) => theme::line_strong(),
        };
        if self.on {
            f.fill(&pill, fade(theme::accent(), 0.18));
        }
        f.stroke(&pill, Stroke::default().with_width(1.0).with_color(edge));
        let x = if self.on { WIDTH - 1.0 - r } else { 1.0 + r };
        let c = Point::new(x, HEIGHT / 2.0);
        if self.on {
            f.fill(&Path::circle(c, r + 1.5), fade(theme::accent(), 0.25 * theme::glow().max(0.4)));
            f.fill(&Path::circle(c, r - 2.0), theme::glow_core(theme::accent()));
        } else {
            f.stroke(&Path::circle(c, r - 2.5), Stroke::default().with_width(1.25).with_color(if hot { theme::text() } else { theme::text_faint() }));
        }
        vec![f.into_geometry()]
    }

    fn mouse_interaction(&self, _state: &State, bounds: Rectangle, cursor: mouse::Cursor) -> mouse::Interaction {
        if cursor.is_over(bounds) { mouse::Interaction::Pointer } else { mouse::Interaction::default() }
    }
}
