//! The performance panel's playing surfaces: an xy pad (across and up) and a slider (up), at any
//! size. A press puts the value where it is, a drag follows the pointer, a double-click puts it
//! back in the middle. Drawn as the other pads are: a thin outline, a faint fixed cross in the
//! pads' helper ink, the puck (see `puck`; or the slider's level) in the control's colour.

use crate::ui::theme::ink;
use crate::ui::xy_path::{Glide, Layer};
use iced::widget::canvas::{self, Action, Event, Frame, Geometry, LineDash, Path, Stroke};
use iced::{Color, Element, Point, Rectangle, Renderer, Size, Theme, mouse};
use std::time::{Duration, Instant};

const INSET: f32 = 8.0;
/// How near the puck the pointer shows its ring and the hand.
const HIT_R: f32 = 10.0;
const DOUBLE_CLICK: Duration = Duration::from_millis(350);

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum SurfaceInput {
    /// The value under the pointer (across, up; 0 … 1 each), pressed or dragged.
    Set([f32; 2]),
    End,
    /// Double-click: the middle.
    Reset,
    /// A right click: the control's automation menu.
    Context(crate::ui::knob::Spot),
}

pub struct Surface {
    /// An xy pad (else a slider: only `value[0]`, up).
    pub pad: bool,
    pub value: [f32; 2],
    pub color: Color,
    /// A pad's automation: its route, dot and the hand's trail (see `xy_path`).
    pub route: Glide,
}

#[derive(Default)]
pub struct State {
    pressed: bool,
    /// The pointer on the puck (a pad's): its ring shows.
    on_puck: bool,
    last_press: Option<Instant>,
    /// The route's drawings and the hand's trail (see `xy_path`).
    layer: Layer,
}

impl Surface {
    pub fn view<'a, M: 'a>(self, w: f32, h: f32, on: impl Fn(SurfaceInput) -> M + 'a) -> Element<'a, M> {
        let e: Element<'a, SurfaceInput> = canvas::Canvas::new(self).width(w).height(h).into();
        e.map(on)
    }
}

/// The field (where the value can be) within `size`.
fn field(size: Size) -> Rectangle {
    Rectangle::new(Point::new(INSET, INSET), Size::new((size.width - 2.0 * INSET).max(1.0), (size.height - 2.0 * INSET).max(1.0)))
}

/// The value at point `p` of a surface `size` big (a slider reads up only, into both).
pub fn value_at(pad: bool, p: Point, size: Size) -> [f32; 2] {
    let f = field(size);
    let x = ((p.x - f.x) / f.width).clamp(0.0, 1.0);
    let y = (1.0 - (p.y - f.y) / f.height).clamp(0.0, 1.0);
    if pad { [x, y] } else { [y, y] }
}

impl Surface {
    /// A pad's puck in a surface `size` big.
    fn puck(&self, size: Size) -> Point {
        let f = field(size);
        Point::new(f.x + self.value[0].clamp(0.0, 1.0) * f.width, f.y + (1.0 - self.value[1].clamp(0.0, 1.0)) * f.height)
    }

    /// The pointer on a pad's puck.
    fn on_puck(&self, bounds: Rectangle, cursor: mouse::Cursor) -> bool {
        self.pad && crate::ui::puck::over(cursor, bounds, self.puck(bounds.size()), HIT_R)
    }
}

impl canvas::Program<SurfaceInput> for Surface {
    type State = State;

    fn update(&self, state: &mut State, event: &Event, bounds: Rectangle, cursor: mouse::Cursor) -> Option<Action<SurfaceInput>> {
        let publish = |input| Some(Action::publish(input).and_capture());
        match event {
            // A fading trail's frames.
            Event::Window(_) => state.layer.frame(event),
            // A right click: its menu (automation), where it is.
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Right)) if cursor.is_over(bounds) => {
                let at = cursor.position()?;
                publish(SurfaceInput::Context(crate::ui::knob::Spot { at, bounds }))
            }
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)) => {
                let p = cursor.position_in(bounds)?;
                let now = Instant::now();
                if state.last_press.is_some_and(|t| now.duration_since(t) < DOUBLE_CLICK) {
                    state.last_press = None;
                    state.pressed = false;
                    return publish(SurfaceInput::Reset);
                }
                state.last_press = Some(now);
                state.pressed = true;
                let v = value_at(self.pad, p, bounds.size());
                if self.pad {
                    state.layer.begin((v[0], v[1]));
                }
                publish(SurfaceInput::Set(v))
            }
            Event::Mouse(mouse::Event::CursorMoved { .. }) if state.pressed => {
                let p = cursor.position_from(bounds.position())?;
                let v = value_at(self.pad, p, bounds.size());
                state.layer.to((v[0], v[1]));
                publish(SurfaceInput::Set(v))
            }
            Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)) if state.pressed => {
                state.pressed = false;
                state.on_puck = self.on_puck(bounds, cursor);
                state.layer.end();
                publish(SurfaceInput::End)
            }
            // Over the puck or off it: its ring.
            Event::Mouse(mouse::Event::CursorMoved { .. } | mouse::Event::CursorLeft) => {
                let on = self.on_puck(bounds, cursor);
                (on != state.on_puck).then(|| {
                    state.on_puck = on;
                    Action::request_redraw()
                })
            }
            _ => None,
        }
    }

    fn draw(&self, state: &State, renderer: &Renderer, _theme: &Theme, bounds: Rectangle, cursor: mouse::Cursor) -> Vec<Geometry> {
        let mut frame = Frame::new(renderer, bounds.size());
        let size = bounds.size();
        let f = field(size);
        let hot = state.pressed || cursor.is_over(bounds);
        let theme_lift = |hot: bool| crate::ui::theme::pad_face(hot)[1];
        // The secondary background, opaque (the performance view's pads float on the plain
        // background, not on a panel), lighter under the pointer.
        let face = Path::rounded_rectangle(Point::ORIGIN, size, 6.0.into());
        frame.fill(&face, crate::ui::theme::secondary_ground());
        frame.fill(&face, theme_lift(hot));
        frame.stroke(
            &Path::rounded_rectangle(Point::new(0.5, 0.5), Size::new(size.width - 1.0, size.height - 1.0), 6.0.into()),
            Stroke::default().with_width(1.0).with_color(ink(if hot { 102 } else { 56 })),
        );
        let faint = Stroke {
            line_dash: LineDash { segments: &[2.0, 4.0], offset: 0 },
            ..Stroke::default().with_width(1.0).with_color(crate::ui::theme::pad_helper_at(0.35))
        };
        let (cx, cy) = (f.x + f.width / 2.0, f.y + f.height / 2.0);
        frame.stroke(&Path::line(Point::new(f.x, cy), Point::new(f.x + f.width, cy)), faint);
        let y_of = |v: f32| f.y + (1.0 - v.clamp(0.0, 1.0)) * f.height;
        if self.pad {
            frame.stroke(&Path::line(Point::new(cx, f.y), Point::new(cx, f.y + f.height)), faint);
            let puck = self.puck(size);
            // The automation's route (cached), the trail, the puck, and the automation's dot on it.
            let mut out = vec![frame.into_geometry()];
            out.extend(state.layer.route(renderer, size, f, &self.route, self.color));
            let mut top = Frame::new(renderer, size);
            state.layer.marks(&mut top, f, &self.route, self.color, (self.value[0], self.value[1]));
            crate::ui::puck::draw(&mut top, puck, self.color, 1.0, crate::ui::puck::Ring::of(state.pressed, self.on_puck(bounds, cursor)));
            crate::ui::xy_path::dot(&mut top, f, &self.route, self.color);
            out.push(top.into_geometry());
            return out;
        } else {
            let y = y_of(self.value[0]);
            let w = (f.width * 0.5).max(6.0);
            let x = cx - w / 2.0;
            frame.fill(&Path::rectangle(Point::new(x, y), Size::new(w, f.y + f.height - y)), Color { a: 0.3, ..self.color });
            frame.fill(&Path::rectangle(Point::new(f.x, y - 1.5), Size::new(f.width, 3.0)), self.color);
        }
        vec![frame.into_geometry()]
    }

    fn mouse_interaction(&self, state: &State, bounds: Rectangle, cursor: mouse::Cursor) -> mouse::Interaction {
        // The drag's cursor here is the crosshair (a press anywhere sets the value), as before.
        if state.pressed {
            return mouse::Interaction::Crosshair;
        }
        crate::ui::puck::interaction(false, self.on_puck(bounds, cursor), cursor.is_over(bounds), mouse::Interaction::Crosshair)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn points_map_to_values() {
        let size = Size::new(116.0, 116.0);
        assert_eq!(value_at(true, Point::new(8.0, 108.0), size), [0.0, 0.0], "bottom left");
        assert_eq!(value_at(true, Point::new(58.0, 58.0), size), [0.5, 0.5]);
        assert_eq!(value_at(true, Point::new(500.0, -50.0), size), [1.0, 1.0], "clamped");
        assert_eq!(value_at(false, Point::new(0.0, 8.0), size), [1.0, 1.0], "a slider reads up");
    }
}
