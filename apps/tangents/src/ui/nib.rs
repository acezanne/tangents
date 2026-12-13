//! The brush's tips as a group (one of a few, see `controls`): a round tip (a dot) and flat
//! nibs at a few angles (a short line at that slope), drawn, not named.

use crate::ui::controls::{capsule, option_style_in};
use crate::ui::theme::{self, line_strong};
use iced::widget::canvas::{self, Frame, Geometry, LineCap, Path, Stroke};
use iced::widget::{Column, Row, button, container, space};
use iced::{Alignment, Color, Element, Point, Rectangle, Renderer, Theme, mouse};

/// A glyph's side.
const SIDE: f32 = 14.0;

struct Glyph {
    nib: Option<f32>,
    color: Color,
}

impl<M> canvas::Program<M> for Glyph {
    type State = ();

    fn draw(&self, _state: &(), renderer: &Renderer, _theme: &Theme, bounds: Rectangle, _cursor: mouse::Cursor) -> Vec<Geometry> {
        let mut f = Frame::new(renderer, bounds.size());
        let c = Point::new(bounds.width / 2.0, bounds.height / 2.0);
        match self.nib {
            None => f.fill(&Path::circle(c, 2.4), self.color),
            Some(deg) => {
                // Up the screen is up the canvas: the slope's y turned over.
                let (s, co) = deg.to_radians().sin_cos();
                let r = SIDE * 0.36;
                let path = Path::line(Point::new(c.x - co * r, c.y + s * r), Point::new(c.x + co * r, c.y - s * r));
                f.stroke(&path, Stroke { width: 2.0, line_cap: LineCap::Round, ..Stroke::default() }.with_color(self.color));
            }
        }
        vec![f.into_geometry()]
    }
}

/// The tips `nibs` in one capsule, `now` lit; `press` makes a choice's message; `quiet`: drawn
/// faint (choosable, but it shows nothing yet); `upright`: one under the other.
pub fn picker<'a, M: Clone + 'a>(
    nibs: &[Option<f32>],
    now: Option<f32>,
    quiet: bool,
    upright: bool,
    press: impl Fn(Option<f32>) -> M,
) -> Element<'a, M> {
    let n = nibs.len();
    let mut items: Vec<Element<'a, M>> = Vec::new();
    for (i, nib) in nibs.iter().enumerate() {
        let on = same(*nib, now);
        let color = match (quiet, on) {
            (true, true) => theme::text_dim(),
            (true, false) => theme::text_faint(),
            (false, true) => theme::text(),
            (false, false) => theme::text_dim(),
        };
        let glyph = canvas::Canvas::new(Glyph { nib: *nib, color }).width(SIDE).height(SIDE);
        let b = button(glyph).padding(if upright { [3, 3] } else { [2, 4] }).style(option_style_in(on, true)).on_press(press(*nib));
        items.push(b.into());
        if i + 1 < n {
            let (w, h) = if upright { (10, 1) } else { (1, 10) };
            items.push(container(space()).width(w).height(h).style(theme::hairline(line_strong())).into());
        }
    }
    let inner: Element<'a, M> =
        if upright { Column::from_vec(items).align_x(Alignment::Center).into() } else { Row::from_vec(items).align_y(Alignment::Center).into() };
    container(inner).padding(1).style(capsule).into()
}

/// Whether two tips are the same (angles within half a degree, either way round).
pub fn same(a: Option<f32>, b: Option<f32>) -> bool {
    match (a, b) {
        (None, None) => true,
        (Some(x), Some(y)) => {
            let d = (x - y).rem_euclid(180.0);
            d < 0.5 || d > 179.5
        }
        _ => false,
    }
}
