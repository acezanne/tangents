//! A QR code on a white card (scanners want dark modules on light, with a quiet margin).

use crate::remote::qr::QrCode;
use iced::widget::canvas::{self, Frame, Geometry, Path};
use iced::{Color, Point, Rectangle, Renderer, Size, Theme, mouse};

/// Modules of light margin around the code.
const QUIET: usize = 3;

pub struct QrView<'a> {
    pub code: &'a QrCode,
}

impl<M> canvas::Program<M> for QrView<'_> {
    type State = ();

    fn draw(&self, _state: &(), renderer: &Renderer, _theme: &Theme, bounds: Rectangle, _cursor: mouse::Cursor) -> Vec<Geometry> {
        let mut f = Frame::new(renderer, bounds.size());
        let side = bounds.width.min(bounds.height);
        let n = self.code.size + 2 * QUIET;
        // Whole points per module, so every module is as wide as the next.
        let unit = (side / n as f32).floor().max(1.0);
        let card = unit * n as f32;
        let at = Point::new(((bounds.width - card) / 2.0).floor(), ((bounds.height - card) / 2.0).floor());
        f.fill(&Path::rounded_rectangle(at, Size::new(card, card), (unit * 1.5).into()), Color::WHITE);
        let ink = Color::from_rgb8(0x05, 0x06, 0x0f);
        for y in 0..self.code.size {
            for x in 0..self.code.size {
                if self.code.get(x, y) {
                    let p = Point::new(at.x + (x + QUIET) as f32 * unit, at.y + (y + QUIET) as f32 * unit);
                    f.fill_rectangle(p, Size::new(unit, unit), ink);
                }
            }
        }
        vec![f.into_geometry()]
    }
}
