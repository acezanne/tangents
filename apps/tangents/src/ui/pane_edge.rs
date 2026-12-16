//! The window's margin right of the panel: the panel's fold. A press anywhere in it folds the
//! panel away (or, folded, shows it again); a small chevron in its middle points the way the
//! panel will go, faint at rest and brighter under the pointer, over a very faint tint. Its hover
//! is its own state (a redraw, no message), so resting the pointer on it asks nothing of the app.
//! A wheel or trackpad turn in it (the panel open) is passed on (the inspector scrolls by it).

use crate::ui::theme;
use iced::widget::canvas::{self, Action, Event, Frame, Geometry, LineCap, Path, Stroke};
use iced::{Element, Length, Point, Rectangle, Renderer, Theme, mouse};

/// The chevron's half height and its depth across.
const HALF: f32 = 4.5;
const DEPTH: f32 = 3.0;

struct Edge<M> {
    folded: bool,
    /// The chevron's centre this far from the area's right edge (the margin's middle).
    from_right: f32,
    on_press: M,
    on_wheel: Option<fn(mouse::ScrollDelta) -> M>,
}

#[derive(Default)]
pub struct State {
    hover: bool,
}

/// The margin `w` wide (the chevron in its middle) as the fold's hit area, full height; `lead`
/// more on its left (the folded panel's ground, under it) takes presses too; a turn of the wheel
/// over it, `on_wheel` (none: it passes by).
pub fn view<'a, M: Clone + 'a>(folded: bool, lead: f32, w: f32, on_press: M, on_wheel: Option<fn(mouse::ScrollDelta) -> M>) -> Element<'a, M> {
    canvas::Canvas::new(Edge { folded, from_right: w / 2.0, on_press, on_wheel }).width(Length::Fixed(lead + w)).height(Length::Fill).into()
}

impl<M: Clone> canvas::Program<M> for Edge<M> {
    type State = State;

    fn update(&self, state: &mut State, event: &Event, bounds: Rectangle, cursor: mouse::Cursor) -> Option<Action<M>> {
        match event {
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)) => {
                cursor.position_over(bounds)?;
                Some(Action::publish(self.on_press.clone()).and_capture())
            }
            Event::Mouse(mouse::Event::WheelScrolled { delta }) => {
                let f = self.on_wheel?;
                cursor.position_over(bounds)?;
                Some(Action::publish(f(*delta)).and_capture())
            }
            Event::Mouse(mouse::Event::CursorMoved { .. }) => {
                let hover = cursor.is_over(bounds);
                (hover != state.hover).then(|| {
                    state.hover = hover;
                    Action::request_redraw()
                })
            }
            Event::Mouse(mouse::Event::CursorLeft) if state.hover => {
                state.hover = false;
                Some(Action::request_redraw())
            }
            _ => None,
        }
    }

    fn draw(&self, state: &State, renderer: &Renderer, _theme: &Theme, bounds: Rectangle, _cursor: mouse::Cursor) -> Vec<Geometry> {
        let mut f = Frame::new(renderer, bounds.size());
        if state.hover {
            f.fill_rectangle(Point::ORIGIN, bounds.size(), theme::fade(theme::text(), 0.035));
        }
        let c = Point::new((bounds.width - self.from_right).round() + 0.5, (bounds.height / 2.0).round());
        // Open, it points right (the panel goes that way); folded, left.
        let d = if self.folded { -DEPTH } else { DEPTH };
        let path = Path::new(|b| {
            b.move_to(Point::new(c.x - d / 2.0, c.y - HALF));
            b.line_to(Point::new(c.x + d / 2.0, c.y));
            b.line_to(Point::new(c.x - d / 2.0, c.y + HALF));
        });
        let ink = if state.hover { theme::text() } else { theme::text_faint() };
        f.stroke(&path, Stroke { line_cap: LineCap::Round, ..Stroke::default().with_width(1.3).with_color(ink) });
        vec![f.into_geometry()]
    }

    fn mouse_interaction(&self, _state: &State, bounds: Rectangle, cursor: mouse::Cursor) -> mouse::Interaction {
        if cursor.is_over(bounds) { mouse::Interaction::Pointer } else { mouse::Interaction::None }
    }
}
