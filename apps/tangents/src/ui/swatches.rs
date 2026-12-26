//! A choice of materials as swatches: a small chip each, coloured as the material is drawn in
//! the 3D views (`contraption3d`'s surfaces, by eye), the chosen one ringed and named beside
//! them; each says its name under the pointer.

use crate::ui::theme::{self, Typeset as _};
use iced::widget::canvas::{self, Frame, Path, Stroke, gradient};
use iced::widget::{Row, button, container, text, tooltip};
use iced::{Alignment, Color, Element, Point, Rectangle, Renderer, Size, Theme, mouse};

pub const CHIP: Size = Size::new(20.0, 14.0);

/// How a chip is marked.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ring {
    None,
    /// The one chosen (or the one something drives it to).
    Chosen,
    /// The one set, while something drives it to another.
    Own,
}

/// A material's colour and its gleam, by its name among the devices' choices (none: no such
/// material is drawn). Plastic takes the accent, as it takes its channel's colour in the app.
pub fn look(name: &str) -> Option<[Color; 2]> {
    let c = |a: u32, b: u32| {
        let of = |v: u32| Color::from_rgb8((v >> 16) as u8, (v >> 8) as u8, v as u8);
        Some([of(a), of(b)])
    };
    match name {
        "rubber" => c(0x2a2a2e, 0x4a4a50),
        "plastic" => Some([theme::accent(), theme::mix(theme::accent(), Color::WHITE, 0.45)]),
        "wood" => c(0xa26b3b, 0xcf9d66),
        "glass" => c(0x86bfb3, 0xdff3ee),
        "steel" => c(0x86878b, 0xd9dadd),
        "copper" => c(0xc4724b, 0xf6b594),
        "aluminum" => c(0xb4b7bc, 0xf0f1f3),
        "gold" => c(0xd39c38, 0xffe494),
        "cork" => c(0xa07a52, 0xc8a47a),
        "metal" => c(0x9fa1a5, 0xf2f2f4),
        "felt" => c(0xb7b1a2, 0xd9d4c8),
        _ => None,
    }
}

struct Chip {
    look: [Color; 2],
    ring: Ring,
}

impl<M> canvas::Program<M> for Chip {
    type State = ();

    fn draw(&self, _state: &(), renderer: &Renderer, _theme: &Theme, bounds: Rectangle, _cursor: mouse::Cursor) -> Vec<canvas::Geometry> {
        let mut f = Frame::new(renderer, bounds.size());
        let inset = 2.0;
        let (at, size) = (Point::new(inset, inset), Size::new(bounds.width - 2.0 * inset, bounds.height - 2.0 * inset));
        let body = Path::rounded_rectangle(at, size, 3.0.into());
        // Its gleam: a band across it, off the middle.
        let [base, gleam] = self.look;
        let band = gradient::Linear::new(at, Point::new(at.x + size.width, at.y + size.height))
            .add_stop(0.0, base)
            .add_stop(0.38, gleam)
            .add_stop(0.62, base)
            .add_stop(1.0, theme::mix(base, Color::BLACK, 0.25));
        f.fill(&body, band);
        let (width, ink) = match self.ring {
            Ring::Chosen => (1.5, theme::accent()),
            Ring::Own => (1.0, theme::text_dim()),
            Ring::None => (1.0, theme::fade(theme::text(), 0.18)),
        };
        let ring = if self.ring == Ring::None {
            body
        } else {
            Path::rounded_rectangle(Point::new(0.75, 0.75), Size::new(bounds.width - 1.5, bounds.height - 1.5), 4.5.into())
        };
        f.stroke(&ring, Stroke::default().with_width(width).with_color(ink));
        vec![f.into_geometry()]
    }
}

/// The materials `options` (name, mark, what choosing it says; none: it cannot be chosen) as
/// chips in a row, the chosen one's name after them. A name with no [`look`] is left out.
pub fn view<'a, M: Clone + 'a>(options: Vec<(&'static str, Ring, Option<M>)>) -> Element<'a, M> {
    let chosen = options.iter().find(|o| o.1 == Ring::Chosen).map(|o| o.0);
    let mut chips = Row::new().spacing(1).align_y(Alignment::Center);
    for (name, ring, on) in options {
        let Some(look) = look(name) else { continue };
        let chip = button(canvas::Canvas::new(Chip { look, ring }).width(CHIP.width).height(CHIP.height))
            .padding(0)
            .style(|_: &Theme, _| button::Style::default())
            .on_press_maybe(on);
        let says = container(text(name).type_size(theme::CAPTION)).padding([4, 8]).style(theme::popover);
        chips = chips.push(tooltip(chip, says, tooltip::Position::Top).gap(4));
    }
    let name = text(chosen.unwrap_or_default()).type_size(theme::CAPTION).color(theme::text_dim()).wrapping(text::Wrapping::None);
    Row::new().spacing(6).align_y(Alignment::Center).push(chips).push(name).into()
}
