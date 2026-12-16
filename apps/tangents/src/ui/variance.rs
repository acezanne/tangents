//! A drum track's variance pad, in the tg- pads' family (the same plate, puck and mouse,
//! [`crate::ui::brick::interact`]): up intensity ("plain" to "busy"), across predictability
//! ("ruled" to "random"). Behind the puck, quietly in the pads' helper ink, the bands of
//! intensity: a faint line where fills begin (0.3) and where the anchors may go (0.8). Drawn
//! uncached, and not at all while the section is folded.

use crate::ui::brick::{State, draw_axes, draw_plate, field, finish, interact, pointer, puck_at};
use crate::ui::theme;
use crate::ui::xy::XyInput;
use iced::widget::canvas::{self, Action, Event, Frame, Geometry, Path, Stroke};
use iced::{Color, Element, Length, Point, Rectangle, Renderer, Theme, mouse};


pub struct Pad {
    pub predict: f32,
    pub intensity: f32,
    /// Variance is on (off: the pad still moves, faintly).
    pub on: bool,
    /// The drum track's colour (the puck's).
    pub ink: Color,
    /// Its automation's route, dot and the hand's trail (see `xy_path`), in the accent.
    pub route: crate::ui::xy_path::Glide,
}

impl Pad {
    /// What it reads (see `pads::cell`): across the predictability, up the intensity.
    pub fn values(&self) -> (String, String) {
        (format!("{:.0}% random", self.predict * 100.0), format!("{:.0}% busy", self.intensity * 100.0))
    }
}

pub fn view<'a, M: 'a>(pad: Pad, on: impl Fn(XyInput) -> M + 'a) -> Element<'a, M> {
    let e: Element<'a, XyInput> = canvas::Canvas::new(pad).width(Length::Fill).height(Length::Fill).into();
    e.map(on)
}

impl canvas::Program<XyInput> for Pad {
    type State = State;

    fn update(&self, state: &mut State, event: &Event, bounds: Rectangle, cursor: mouse::Cursor) -> Option<Action<XyInput>> {
        interact(state, event, bounds, cursor, puck_at(bounds.size(), (self.predict, self.intensity)))
    }

    fn draw(&self, state: &State, renderer: &Renderer, _theme: &Theme, bounds: Rectangle, cursor: mouse::Cursor) -> Vec<Geometry> {
        let size = bounds.size();
        let mut f = Frame::new(renderer, size);
        let hot = state.hot();
        let fl = field(size);
        draw_plate(&mut f, size, hot);
        // The bands: fills from 0.3, anchors may go from 0.8.
        for (y, a) in [(0.3, 0.2), (0.8, 0.26)] {
            let at = fl.y + (1.0 - y) * fl.height;
            let dash =
                Stroke { line_dash: canvas::LineDash { segments: &[2.0, 4.0], offset: 0 }, ..Stroke::default().with_width(1.0).with_color(theme::pad_helper_at(a)) };
            f.stroke(&Path::line(Point::new(fl.x, at), Point::new(fl.x + fl.width, at)), dash);
        }
        draw_axes(&mut f, size, ["busy", "plain", "ruled", "random"]);
        let p = puck_at(size, (self.predict, self.intensity));
        if self.on || hot {
            finish(f, renderer, cursor.position_in(bounds), fl, p, state, false, &self.route, self.ink)
        } else {
            // Off: the puck's place, a fainter dot of the same kind.
            crate::ui::puck::draw(&mut f, p, self.ink, 0.35, crate::ui::puck::Ring::None);
            vec![f.into_geometry()]
        }
    }

    fn mouse_interaction(&self, state: &State, bounds: Rectangle, cursor: mouse::Cursor) -> mouse::Interaction {
        pointer(state, bounds, cursor, puck_at(bounds.size(), (self.predict, self.intensity)))
    }
}
