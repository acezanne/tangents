//! The panel's left edge: dragged out by [`SNAP`] it asks for two columns, back in by as much for
//! one. The panel snaps between the two, it is not sized freely. A thin strip in the panel's
//! margin (no control of the panel is under it), a faint line in it under the pointer.

use crate::ui::theme;
use iced::widget::canvas::{self, Action, Event, Frame, Geometry};
use iced::{Element, Length, Point, Rectangle, Renderer, Size, Theme, mouse};

/// The strip's width.
pub const WIDTH: f32 = 6.0;
/// How far the edge is dragged before the panel snaps.
pub const SNAP: f32 = 32.0;

struct Edge<M> {
    /// Two columns show; two would fit.
    two: bool,
    fits: bool,
    on: fn(bool) -> M,
}

#[derive(Default)]
pub struct State {
    /// While held: where the drag counts from (moved along with a pointer going the way there
    /// is nothing more to snap).
    from: Option<f32>,
    hover: bool,
}

/// The strip, full height: `on(true)` asks for two columns, `on(false)` for one. Nothing to
/// drag where two do not fit.
pub fn view<'a, M: 'a>(two: bool, fits: bool, on: fn(bool) -> M) -> Element<'a, M> {
    canvas::Canvas::new(Edge { two, fits, on }).width(WIDTH).height(Length::Fill).into()
}

impl<M> Edge<M> {
    fn live(&self) -> bool {
        self.two || self.fits
    }
}

impl<M> canvas::Program<M> for Edge<M> {
    type State = State;

    fn update(&self, state: &mut State, event: &Event, bounds: Rectangle, cursor: mouse::Cursor) -> Option<Action<M>> {
        match event {
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)) if self.live() => {
                state.from = Some(cursor.position_over(bounds)?.x);
                Some(Action::request_redraw().and_capture())
            }
            Event::Mouse(mouse::Event::CursorMoved { position }) => {
                if let Some(from) = &mut state.from {
                    // (The pointer as the press read it: in a plugin's window the event's own
                    // place is counted in pixels, the pointer's in points.)
                    let x = cursor.position().map_or(position.x, |p| p.x);
                    *from = if self.two { from.min(x) } else { from.max(x) };
                    if (x - *from).abs() < SNAP {
                        return Some(Action::capture());
                    }
                    // (Where two do not fit, there is nothing to ask for.)
                    *from = x;
                    return (self.two || self.fits).then(|| Action::publish((self.on)(!self.two)).and_capture());
                }
                let hover = self.live() && cursor.is_over(bounds);
                (hover != state.hover).then(|| {
                    state.hover = hover;
                    Action::request_redraw()
                })
            }
            Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)) => {
                state.from.take()?;
                state.hover = cursor.is_over(bounds);
                Some(Action::request_redraw().and_capture())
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
        if state.hover || state.from.is_some() {
            // Inside the panel's rounded corners.
            let r = theme::RADIUS;
            f.fill_rectangle(Point::new(0.0, r), Size::new(2.0, (bounds.height - 2.0 * r).max(0.0)), theme::line_strong());
        }
        vec![f.into_geometry()]
    }

    fn mouse_interaction(&self, state: &State, bounds: Rectangle, cursor: mouse::Cursor) -> mouse::Interaction {
        if state.from.is_some() || (self.live() && cursor.is_over(bounds)) {
            mouse::Interaction::ResizingHorizontally
        } else {
            mouse::Interaction::None
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{Edge, SNAP, State};
    use iced::widget::canvas::{Event, Program};
    use iced::{Point, Rectangle, Size, mouse};

    /// The strip at x 500 pressed, moved through `xs` and let go: whether each move asked.
    fn drag(two: bool, fits: bool, xs: &[f32]) -> Vec<bool> {
        let edge = Edge { two, fits, on: |two| if two { "two" } else { "one" } };
        let bounds = Rectangle::new(Point::new(500.0, 0.0), Size::new(super::WIDTH, 400.0));
        let at = |x: f32| mouse::Cursor::Available(Point::new(x, 200.0));
        let mut st = State::default();
        let _ = edge.update(&mut st, &Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)), bounds, at(503.0));
        let ask = if two { "\"one\"" } else { "\"two\"" };
        let asked = |x: &f32| {
            format!("{:?}", edge.update(&mut st, &Event::Mouse(mouse::Event::CursorMoved { position: Point::new(*x, 200.0) }), bounds, at(*x)))
                .contains(ask)
        };
        xs.iter().map(asked).collect()
    }

    #[test]
    fn the_edge_asks_past_the_threshold_its_own_way_only() {
        assert_eq!(drag(false, true, &[503.0 - SNAP + 1.0, 503.0 - SNAP]), [false, true], "out: two");
        assert_eq!(drag(true, true, &[503.0 + SNAP - 1.0, 503.0 + SNAP]), [false, true], "in: one");
        assert_eq!(drag(false, true, &[600.0]), [false], "one column: nothing further in");
        assert_eq!(drag(true, true, &[400.0]), [false], "two: nothing further out");
        assert_eq!(drag(false, false, &[400.0]), [false], "two do not fit: nothing");
    }
}
