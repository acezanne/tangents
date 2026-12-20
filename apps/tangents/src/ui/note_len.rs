//! A note handle's length menu (see `app::note_len`): "note length" and the chosen value's
//! name, a stepped slider (the ring), and under each of its stops the note value written as on
//! a staff: a dash for the length the path gives, then a whole note down to a thirty-second,
//! longest first. A drag along the slider or a click on a symbol chooses.
//!
//! The symbols are drawn here, of lines and ellipses in the palette's ink (no music font).

use crate::model::note_len::{VALUES, Value};
use crate::ui::key_panel::text;
use crate::ui::ring::{self, Ring};
use crate::ui::theme::{self, fade};
use iced::widget::canvas::{self, Action, Event, Frame, Geometry, LineCap, Path, Stroke, path::arc::Elliptical};
use iced::widget::text::Alignment;
use iced::{Color, Element, Point, Radians, Rectangle, Renderer, Theme, Vector, mouse};

pub const WIDTH: f32 = 348.0;
pub const HEIGHT: f32 = 92.0;
/// Room either side of the first and the last stop.
const INSET: f32 = 14.0;
const RAIL_Y: f32 = 36.0;
/// Where the note heads sit.
const HEAD_Y: f32 = 76.0;

/// The stops: the path's own length, then the values.
pub const STOPS: usize = VALUES.len() + 1;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Input {
    /// This stop (0: the length the path gives; then the values, longest first).
    Set(usize),
    /// The press that chose is over.
    End,
}

pub struct NoteLen {
    /// The stop chosen; none when the note's length is none of the values.
    pub stop: Option<usize>,
    /// The length's name, shown on the right.
    pub name: String,
}

#[derive(Default)]
pub struct State {
    pressed: bool,
    hover: Option<usize>,
}

/// Where stop `i` is across the panel.
pub fn stop_x(i: usize) -> f32 {
    INSET + (WIDTH - 2.0 * INSET) * i as f32 / (STOPS - 1) as f32
}

/// The stop nearest `x`.
pub fn stop_at(x: f32) -> usize {
    let k = (x - INSET) / (WIDTH - 2.0 * INSET) * (STOPS - 1) as f32;
    (k.round().max(0.0) as usize).min(STOPS - 1)
}

pub fn view<'a, M: 'a>(n: NoteLen, on: impl Fn(Input) -> M + 'a) -> Element<'a, M> {
    let e: Element<'a, Input> = canvas::Canvas::new(n).width(WIDTH).height(HEIGHT).into();
    e.map(on)
}

fn hair(width: f32, color: Color) -> Stroke<'static> {
    Stroke { line_cap: LineCap::Round, ..Stroke::default().with_width(width).with_color(color) }
}

/// Note value `v` written with its head centred on `at`.
fn draw_value(f: &mut Frame, v: &Value, at: Point, ink: Color) {
    let head = Path::new(|b| {
        b.ellipse(Elliptical { center: at, radii: Vector::new(4.3, 3.0), rotation: Radians(-0.38), start_angle: Radians(0.0), end_angle: Radians(std::f32::consts::TAU) });
    });
    if v.open {
        f.stroke(&head, hair(1.3, ink));
    } else {
        f.fill(&head, ink);
    }
    let top = Point::new(at.x + 3.9, at.y - 19.0);
    if v.stem {
        f.stroke(&Path::line(Point::new(at.x + 3.9, at.y - 1.2), top), hair(1.1, ink));
    }
    for k in 0..v.flags {
        let y = top.y + 4.2 * f32::from(k);
        let flag = Path::new(|b| {
            b.move_to(Point::new(top.x, y));
            b.quadratic_curve_to(Point::new(top.x + 1.2, y + 4.4), Point::new(top.x + 5.2, y + 6.8));
        });
        f.stroke(&flag, hair(1.3, ink));
    }
    if v.dotted {
        f.fill(&Path::circle(Point::new(at.x + 8.2, at.y + 1.2), 1.15), ink);
    }
    if v.triplet {
        text(f, "3", Point::new(at.x - 0.5, at.y - 26.0), 8.5, ink, Alignment::Center);
    }
}

impl canvas::Program<Input> for NoteLen {
    type State = State;

    fn update(&self, state: &mut State, event: &Event, bounds: Rectangle, cursor: mouse::Cursor) -> Option<Action<Input>> {
        let publish = |input| Some(Action::publish(input).and_capture());
        match event {
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)) => {
                let p = cursor.position_in(bounds)?;
                state.pressed = true;
                publish(Input::Set(stop_at(p.x)))
            }
            Event::Mouse(mouse::Event::CursorMoved { position }) if state.pressed => {
                let stop = stop_at(position.x - bounds.x);
                (Some(stop) != self.stop).then(|| Action::publish(Input::Set(stop)).and_capture())
            }
            Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)) if state.pressed => {
                state.pressed = false;
                publish(Input::End)
            }
            Event::Mouse(mouse::Event::CursorMoved { .. } | mouse::Event::CursorLeft) => {
                let hover = cursor.position_in(bounds).map(|p| stop_at(p.x));
                (hover != state.hover).then(|| {
                    state.hover = hover;
                    Action::request_redraw()
                })
            }
            _ => None,
        }
    }

    fn draw(&self, state: &State, renderer: &Renderer, _theme: &Theme, bounds: Rectangle, _cursor: mouse::Cursor) -> Vec<Geometry> {
        let mut f = Frame::new(renderer, bounds.size());
        text(&mut f, "note length", Point::new(INSET - 6.0, 10.0), theme::TEXT_SM, theme::text_dim(), Alignment::Left);
        text(&mut f, &self.name, Point::new(WIDTH - INSET + 6.0, 10.0), theme::TEXT_SM, theme::text(), Alignment::Right);
        // The rail, a tick at each stop, and the ring on the chosen one.
        let (x0, x1) = (stop_x(0), stop_x(STOPS - 1));
        f.stroke(&Path::line(Point::new(x0, RAIL_Y), Point::new(x1, RAIL_Y)), hair(1.0, fade(theme::text(), 0.22)));
        for i in 0..STOPS {
            let x = stop_x(i);
            f.stroke(&Path::line(Point::new(x, RAIL_Y - 2.0), Point::new(x, RAIL_Y + 2.0)), hair(1.0, fade(theme::text(), 0.3)));
        }
        if let Some(i) = self.stop {
            f.stroke(&Path::line(Point::new(x0, RAIL_Y), Point::new(stop_x(i), RAIL_Y)), hair(1.5, fade(theme::text(), 0.7)));
            ring::draw(&mut f, Point::new(stop_x(i), RAIL_Y), ring::R, Ring { hot: state.hover.is_some(), held: state.pressed, dim: false });
        }
        for i in 0..STOPS {
            let chosen = self.stop == Some(i);
            let ink = if chosen {
                theme::accent()
            } else {
                fade(theme::text(), if state.hover == Some(i) { 0.95 } else { 0.6 })
            };
            let at = Point::new(stop_x(i), HEAD_Y);
            match i.checked_sub(1).and_then(|k| VALUES.get(k)) {
                Some(v) => draw_value(&mut f, v, Point::new(at.x - 1.5, at.y), ink),
                None => f.stroke(&Path::line(Point::new(at.x - 4.0, at.y), Point::new(at.x + 4.0, at.y)), hair(1.3, ink)),
            }
        }
        vec![f.into_geometry()]
    }

    fn mouse_interaction(&self, state: &State, bounds: Rectangle, cursor: mouse::Cursor) -> mouse::Interaction {
        if state.pressed || cursor.is_over(bounds) { mouse::Interaction::Pointer } else { mouse::Interaction::default() }
    }
}

/// The name of stop `i`.
#[cfg(test)]
pub fn stop_name(i: usize) -> &'static str {
    i.checked_sub(1).and_then(|k| VALUES.get(k)).map_or(crate::model::note_len::AUTO, |v| v.name)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_stop_is_under_the_pointer_where_it_is_drawn() {
        for i in 0..STOPS {
            assert_eq!(stop_at(stop_x(i)), i);
            assert_eq!(stop_at(stop_x(i) + 9.0), i, "and a little beside it");
        }
        assert_eq!((stop_at(-50.0), stop_at(WIDTH + 50.0)), (0, STOPS - 1));
        assert_eq!((stop_name(0), stop_name(1), stop_name(STOPS - 1)), (crate::model::note_len::AUTO, "whole", "32nd"));
    }
}
