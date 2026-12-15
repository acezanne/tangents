//! The welcome screen's glow pad: a small outlined square with a dot, beside the wordmark. Its
//! position sets the wordmark's glow onto the background (see `ui::glow`): the centre none,
//! the edges the most, each corner its own colours and grain. A press anywhere on it takes the
//! dot there and drags it; a double click sends it back to the centre.

use crate::model::theme::GlowPos;
use crate::ui::theme;
use iced::widget::canvas::{self, Action, Event, Frame, Geometry, Path, Stroke};
use iced::{Element, Length, Point, Rectangle, Renderer, Size, Theme, mouse};
use std::time::{Duration, Instant};

/// The pad's side (points).
pub const SIDE: f32 = 64.0;
/// The dot's travel stops this far inside the outline (points).
const INSET: f32 = 6.0;
/// The dot's radius.
const DOT: f32 = 3.0;
const DOUBLE: Duration = Duration::from_millis(350);

/// What the pad says: the dot moved (live, through a drag), let go, or sent back home.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum PadInput {
    Move(GlowPos),
    Release,
    Reset,
}

struct Pad {
    at: GlowPos,
}

#[derive(Default)]
pub struct State {
    hover: bool,
    held: bool,
    last: Option<Instant>,
}

/// The pad with its dot at `at`.
pub fn view<'a>(at: GlowPos) -> Element<'a, PadInput> {
    canvas::Canvas::new(Pad { at }).width(Length::Fixed(SIDE)).height(Length::Fixed(SIDE)).into()
}

/// The dot's centre in a pad of `size`.
pub fn dot_at(size: Size, at: GlowPos) -> Point {
    let (x, y) = at.xy();
    let (hx, hy) = (size.width / 2.0 - INSET, size.height / 2.0 - INSET);
    Point::new(size.width / 2.0 + x * hx, size.height / 2.0 + y * hy)
}

/// The position for a point `p` on a pad of `size` (kept on it, the centre snapping).
pub fn pos_at(size: Size, p: Point) -> GlowPos {
    let (hx, hy) = ((size.width / 2.0 - INSET).max(1.0), (size.height / 2.0 - INSET).max(1.0));
    GlowPos::of((p.x - size.width / 2.0) / hx, (p.y - size.height / 2.0) / hy)
}

impl canvas::Program<PadInput> for Pad {
    type State = State;

    fn update(&self, state: &mut State, event: &Event, bounds: Rectangle, cursor: mouse::Cursor) -> Option<Action<PadInput>> {
        let size = bounds.size();
        match event {
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)) => {
                let p = cursor.position_in(bounds)?;
                let now = Instant::now();
                if state.last.is_some_and(|t| now.duration_since(t) <= DOUBLE) {
                    state.last = None;
                    state.held = false;
                    return Some(Action::publish(PadInput::Reset).and_capture());
                }
                state.last = Some(now);
                state.held = true;
                Some(Action::publish(PadInput::Move(pos_at(size, p))).and_capture())
            }
            Event::Mouse(mouse::Event::CursorMoved { .. }) if state.held => {
                let p = cursor.position_from(bounds.position())?;
                Some(Action::publish(PadInput::Move(pos_at(size, p))).and_capture())
            }
            Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)) if state.held => {
                state.held = false;
                Some(Action::publish(PadInput::Release).and_capture())
            }
            Event::Mouse(mouse::Event::CursorMoved { .. } | mouse::Event::CursorLeft) => {
                let hover = cursor.is_over(bounds);
                (hover != state.hover).then(|| {
                    state.hover = hover;
                    Action::request_redraw()
                })
            }
            _ => None,
        }
    }

    fn draw(&self, state: &State, renderer: &Renderer, _theme: &Theme, bounds: Rectangle, _cursor: mouse::Cursor) -> Vec<Geometry> {
        let size = bounds.size();
        let mut f = Frame::new(renderer, size);
        let lit = state.hover || state.held;
        let edge = if lit { theme::text_dim() } else { theme::text_faint() };
        let outline = Path::rounded_rectangle(Point::new(0.5, 0.5), Size::new(size.width - 1.0, size.height - 1.0), 6.0.into());
        f.stroke(&outline, Stroke::default().with_width(1.0).with_color(edge));
        // The centre: a faint cross's middle, so home can be found.
        let c = Point::new(size.width / 2.0, size.height / 2.0);
        f.fill_rectangle(Point::new(c.x - 0.5, c.y - 0.5), Size::new(1.0, 1.0), theme::text_faint());
        let d = dot_at(size, self.at);
        if lit {
            f.fill(&Path::circle(d, DOT + 3.0), theme::fade(theme::text(), 0.12));
        }
        f.fill(&Path::circle(d, DOT), if lit { theme::text() } else { theme::text_dim() });
        vec![f.into_geometry()]
    }

    fn mouse_interaction(&self, state: &State, bounds: Rectangle, cursor: mouse::Cursor) -> mouse::Interaction {
        if state.held {
            mouse::Interaction::Grabbing
        } else if cursor.is_over(bounds) {
            mouse::Interaction::Grab
        } else {
            mouse::Interaction::None
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_dot_and_the_position_agree_and_the_middle_is_home() {
        let s = Size::new(SIDE, SIDE);
        assert_eq!(pos_at(s, Point::new(SIDE / 2.0, SIDE / 2.0)), GlowPos::default());
        assert_eq!(pos_at(s, Point::new(SIDE / 2.0 + 1.0, SIDE / 2.0 - 0.5)), GlowPos::default(), "near the middle snaps home");
        assert_eq!(pos_at(s, Point::new(-20.0, SIDE + 20.0)), GlowPos { x: -1000, y: 1000 }, "kept on the pad");
        for at in [GlowPos { x: 400, y: -700 }, GlowPos { x: -1000, y: 1000 }] {
            assert_eq!(pos_at(s, dot_at(s, at)), at);
        }
    }
}
