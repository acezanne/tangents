//! A small drag handle in the arrangement's margins (see `app::edge_handles`): two thin short
//! parallel lines, upright (‖: drags across) or lying (=: drags up and down), in the faint text
//! colour, brighter under the pointer, on a comfortable invisible hit area. It reports a press,
//! the pointer's travel from it while held, the release, and a double-click; its hover is its own
//! state (a redraw, no message), so resting the pointer on it asks nothing of the app.

use crate::ui::theme;
use iced::widget::canvas::{self, Action, Event, Frame, Geometry, LineCap, Path, Stroke};
use iced::{Element, Length, Point, Rectangle, Renderer, Theme, Vector, mouse};
use std::time::{Duration, Instant};

/// The hit area across and up for an upright handle (a lying one: turned).
pub const HIT_W: f32 = 22.0;
pub const HIT_H: f32 = 32.0;
/// The lines' length and the space between them.
const LEN: f32 = 16.0;
const APART: f32 = 4.0;
/// Two presses this close are a double-click.
const DOUBLE: Duration = Duration::from_millis(350);

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum HandleInput {
    Press,
    /// The pointer's travel since the press (points).
    Drag(Vector),
    Release,
    Reset,
}

/// Whether the handle lies (=) or stands (‖).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Lie {
    Upright,
    Lying,
}

impl Lie {
    pub fn size(self) -> (f32, f32) {
        match self {
            Lie::Upright => (HIT_W, HIT_H),
            Lie::Lying => (HIT_H, HIT_W),
        }
    }
}

struct Handle {
    lie: Lie,
    shown: bool,
    /// Held by the app (a drag under way): drawn lit.
    held: bool,
    /// The lines this far right of the hit area's centre (points; negative: left).
    lean: f32,
}

#[derive(Default)]
pub struct State {
    hover: bool,
    press: Option<Point>,
    last: Option<Instant>,
}

/// The handle; `shown` false: nothing drawn and no presses taken (its place kept). `lean`: its
/// lines this far right of its hit area's centre (where the room to draw is narrower than the
/// room to take a press).
pub fn view<'a>(lie: Lie, shown: bool, held: bool, lean: f32) -> Element<'a, HandleInput> {
    let (w, h) = if shown { lie.size() } else { (0.0, 0.0) };
    canvas::Canvas::new(Handle { lie, shown, held, lean }).width(Length::Fixed(w)).height(Length::Fixed(h)).into()
}

impl canvas::Program<HandleInput> for Handle {
    type State = State;

    fn update(&self, state: &mut State, event: &Event, bounds: Rectangle, cursor: mouse::Cursor) -> Option<Action<HandleInput>> {
        if !self.shown {
            return None;
        }
        match event {
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)) => {
                let p = cursor.position_over(bounds)?;
                let now = Instant::now();
                if state.last.is_some_and(|t| now.duration_since(t) <= DOUBLE) {
                    state.last = None;
                    state.press = None;
                    return Some(Action::publish(HandleInput::Reset).and_capture());
                }
                state.last = Some(now);
                state.press = Some(p);
                Some(Action::publish(HandleInput::Press).and_capture())
            }
            Event::Mouse(mouse::Event::CursorMoved { position }) => {
                if let Some(from) = state.press {
                    return Some(Action::publish(HandleInput::Drag(*position - from)).and_capture());
                }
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
            Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)) if state.press.is_some() => {
                state.press = None;
                state.hover = cursor.is_over(bounds);
                Some(Action::publish(HandleInput::Release).and_capture())
            }
            _ => None,
        }
    }

    fn draw(&self, state: &State, renderer: &Renderer, _theme: &Theme, bounds: Rectangle, _cursor: mouse::Cursor) -> Vec<Geometry> {
        let mut f = Frame::new(renderer, bounds.size());
        if self.shown && bounds.width >= 1.0 {
            let lit = state.hover || state.press.is_some() || self.held;
            draw(&mut f, bounds.center() - Vector::new(bounds.x - self.lean, bounds.y), self.lie, lit);
        }
        vec![f.into_geometry()]
    }

    fn mouse_interaction(&self, state: &State, bounds: Rectangle, cursor: mouse::Cursor) -> mouse::Interaction {
        if !self.shown || (state.press.is_none() && !cursor.is_over(bounds)) {
            return mouse::Interaction::None;
        }
        match self.lie {
            Lie::Upright => mouse::Interaction::ResizingHorizontally,
            Lie::Lying => mouse::Interaction::ResizingVertically,
        }
    }
}

/// The two lines about `c`; `lit`: brighter, with a faint glow.
pub fn draw(f: &mut Frame, c: Point, lie: Lie, lit: bool) {
    let ink = if lit { theme::text() } else { theme::text_faint() };
    let line = |w: f32, col: iced::Color| Stroke { line_cap: LineCap::Round, ..Stroke::default().with_width(w).with_color(col) };
    for k in [-0.5f32, 0.5] {
        let (a, b) = match lie {
            Lie::Upright => {
                let x = (c.x + k * APART).round() + 0.5;
                (Point::new(x, c.y - LEN / 2.0), Point::new(x, c.y + LEN / 2.0))
            }
            Lie::Lying => {
                let y = (c.y + k * APART).round() + 0.5;
                (Point::new(c.x - LEN / 2.0, y), Point::new(c.x + LEN / 2.0, y))
            }
        };
        let path = Path::line(a, b);
        if lit {
            f.stroke(&path, line(4.0, theme::fade(ink, 0.12 * theme::glow().max(0.6))));
        }
        f.stroke(&path, line(1.0, ink));
    }
}
