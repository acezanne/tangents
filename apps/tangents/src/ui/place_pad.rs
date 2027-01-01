//! A place on a contraption's body as an xy pad: the body seen from above (its far side up, as the
//! 3D view has it from home), what is placed the puck, and whatever else is on that body marked
//! where it is, so a pickup can be kept clear of an exciter. In the tg- pads' family: their
//! plate, puck and mouse ([`crate::ui::brick::interact`]).

use crate::ui::brick::{State, draw_axes, draw_plate, field, finish, interact, pointer, puck_at};
use crate::ui::theme::{self, ink};
use crate::ui::xy::XyInput;
use iced::widget::canvas::{self, Action, Event, Frame, Geometry, LineDash, Path, Stroke};
use iced::{Color, Element, Length, Point, Rectangle, Renderer, Size, Theme, mouse};

/// What can be placed on a body.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mark {
    Transducer,
    Pickup,
    Exciter,
    Damper,
    Joint,
    /// A sensor, the first or the second.
    Sensor(u8),
}

pub struct Pad {
    /// Along and across the body, 0 … 1.
    pub x: f32,
    pub y: f32,
    pub what: Mark,
    /// Whether the body is round (what is off it in a corner is on its rim).
    pub round: bool,
    /// What else is on it, and where.
    pub others: Vec<(Mark, [f32; 2])>,
    /// Whether what is placed is there at all (one pickup of two: its place is kept, faint).
    pub there: bool,
    pub ink: Color,
    pub automated: bool,
    /// Its automation's route, dot and the hand's trail (see `xy_path`).
    pub route: crate::ui::xy_path::Glide,
}

/// A pad filling what it is given (a square, see `pads::cell`).
pub fn view<'a, M: 'a>(pad: Pad, on: impl Fn(XyInput) -> M + 'a) -> Element<'a, M> {
    let e: Element<'a, XyInput> = canvas::Canvas::new(pad).width(Length::Fill).height(Length::Fill).into();
    e.map(on)
}

/// `mark` drawn at `p`, `r` large: a square for the transducer, a ring for a pickup, a filled dot
/// for an exciter, a dashed ring for a damper, a cross for a joint, a chip (a small square, its
/// die a dot in it) for a sensor.
fn draw(f: &mut Frame, mark: Mark, p: Point, r: f32, c: Color) {
    let line = Stroke::default().with_width(1.25).with_color(c);
    match mark {
        Mark::Transducer => f.stroke(&Path::rectangle(Point::new(p.x - r, p.y - r), Size::new(2.0 * r, 2.0 * r)), line),
        Mark::Pickup => f.stroke(&Path::circle(p, r), line),
        Mark::Exciter => f.fill(&Path::circle(p, r * 0.8), c),
        Mark::Damper => {
            f.stroke(&Path::circle(p, r * 1.3), Stroke { line_dash: LineDash { segments: &[2.0, 2.0], offset: 0 }, ..line });
        }
        Mark::Joint => {
            for (dx, dy) in [(r, r), (r, -r)] {
                f.stroke(&Path::line(Point::new(p.x - dx, p.y - dy), Point::new(p.x + dx, p.y + dy)), line);
            }
        }
        Mark::Sensor(_) => {
            let half = 0.72 * r;
            f.stroke(&Path::rectangle(Point::new(p.x - half, p.y - half), Size::new(2.0 * half, 2.0 * half)), line);
            let die = 0.3 * r;
            f.fill_rectangle(Point::new(p.x - die, p.y - die), Size::new(2.0 * die, 2.0 * die), c);
        }
    }
}

impl canvas::Program<XyInput> for Pad {
    type State = State;

    fn update(&self, state: &mut State, event: &Event, bounds: Rectangle, cursor: mouse::Cursor) -> Option<Action<XyInput>> {
        interact(state, event, bounds, cursor, puck_at(bounds.size(), (self.x, self.y)))
    }

    fn draw(&self, state: &State, renderer: &Renderer, _theme: &Theme, bounds: Rectangle, cursor: mouse::Cursor) -> Vec<Geometry> {
        let size = bounds.size();
        let mut f = Frame::new(renderer, size);
        let fl = field(size);
        draw_plate(&mut f, size, state.hot());
        // The body, and its middle lines: where many of its shapes stand still.
        let edge = if self.round { Path::circle(fl.center(), 0.5 * fl.width.min(fl.height)) } else { Path::rectangle(fl.position(), fl.size()) };
        f.stroke(&edge, Stroke::default().with_width(1.0).with_color(theme::pad_helper()));
        let middle = fl.center();
        let dash = Stroke { line_dash: LineDash { segments: &[1.0, 3.0], offset: 0 }, ..Stroke::default().with_width(1.0).with_color(ink(26)) };
        f.stroke(&Path::line(Point::new(fl.x, middle.y), Point::new(fl.x + fl.width, middle.y)), dash);
        f.stroke(&Path::line(Point::new(middle.x, fl.y), Point::new(middle.x, fl.y + fl.height)), dash);
        for (mark, [x, y]) in &self.others {
            draw(&mut f, *mark, puck_at(size, (*x, *y)), 3.5, theme::pad_helper());
        }
        draw_axes(&mut f, size, ["far", "near", "left", "right"]);
        let p = puck_at(size, (self.x, self.y));
        let ink = if self.there { self.ink } else { theme::fade(self.ink, 0.4) };
        draw(&mut f, self.what, p, 10.0, theme::fade(ink, ink.a * 0.7));
        finish(f, renderer, cursor.position_in(bounds), fl, p, state, self.automated, &self.route, ink)
    }

    fn mouse_interaction(&self, state: &State, bounds: Rectangle, cursor: mouse::Cursor) -> mouse::Interaction {
        pointer(state, bounds, cursor, puck_at(bounds.size(), (self.x, self.y)))
    }
}
