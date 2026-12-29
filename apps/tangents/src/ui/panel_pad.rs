//! A control panel's xy pad (see `app::control_panel`), in tg-brick's family: the same plate, puck
//! and mouse ([`crate::ui::brick::interact`]); on it a faint cross through its middle and the
//! names of the parameters it moves, across along the bottom, up at the top.

use crate::ui::brick::{State, draw_plate, field, finish, interact, pointer, puck_at};
use crate::ui::piano_roll::label;
use crate::ui::theme::{self, ink};
use crate::ui::xy::XyInput;
use iced::widget::canvas::{self, Action, Event, Frame, Geometry, Path, Stroke};
use iced::widget::text::Alignment;
use iced::{Color, Element, Length, Point, Rectangle, Renderer, Theme, mouse};

pub struct PanelPad {
    /// Travel across and up (0 … 1).
    pub at: (f32, f32),
    pub ink: Color,
    /// What it moves: across, up (empty: nothing).
    pub names: [String; 2],
    pub automated: bool,
    pub route: crate::ui::xy_path::Glide,
}

/// The pad, filling what it is given (a square, see `pads::cell`).
pub fn view<'a, M: 'a>(pad: PanelPad, on: impl Fn(XyInput) -> M + 'a) -> Element<'a, M> {
    let e: Element<'a, XyInput> = canvas::Canvas::new(pad).width(Length::Fill).height(Length::Fill).into();
    e.map(on)
}

impl canvas::Program<XyInput> for PanelPad {
    type State = State;

    fn update(&self, state: &mut State, event: &Event, bounds: Rectangle, cursor: mouse::Cursor) -> Option<Action<XyInput>> {
        interact(state, event, bounds, cursor, puck_at(bounds.size(), self.at))
    }

    fn draw(&self, state: &State, renderer: &Renderer, _theme: &Theme, bounds: Rectangle, cursor: mouse::Cursor) -> Vec<Geometry> {
        let size = bounds.size();
        let mut f = Frame::new(renderer, size);
        let fl = field(size);
        draw_plate(&mut f, size, state.hot());
        let (cx, cy) = ((fl.x + fl.width / 2.0).round() + 0.5, (fl.y + fl.height / 2.0).round() + 0.5);
        let faint = Stroke::default().with_width(1.0).with_color(ink(16));
        f.stroke(&Path::line(Point::new(cx, fl.y), Point::new(cx, fl.y + fl.height)), faint);
        f.stroke(&Path::line(Point::new(fl.x, cy), Point::new(fl.x + fl.width, cy)), faint);
        let px = theme::CAPTION - 2.0;
        let word = |f: &mut Frame, name: &str, arrow: &str, y: f32| {
            if name.is_empty() {
                return;
            }
            let room = fl.width - theme::text_w(arrow, px) - 6.0;
            let s = crate::ui::toolbar::cut_in(name, room, |s| theme::text_w(s, px));
            label(f, &format!("{s} {arrow}"), Point::new(size.width / 2.0, y), px, theme::pad_helper(), Alignment::Center);
        };
        word(&mut f, &self.names[1], "↑", fl.y / 2.0);
        word(&mut f, &self.names[0], "→", (fl.y + fl.height + size.height) / 2.0);
        let puck = puck_at(size, self.at);
        finish(f, renderer, cursor.position_in(bounds), fl, puck, state, self.automated, &self.route, self.ink)
    }

    fn mouse_interaction(&self, state: &State, bounds: Rectangle, cursor: mouse::Cursor) -> mouse::Interaction {
        pointer(state, bounds, cursor, puck_at(bounds.size(), self.at))
    }
}
