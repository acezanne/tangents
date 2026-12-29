//! A level as a thin line across a panel: its ground a hairline, lit from the left up to the
//! level in the channel's colour, orange from [`ORANGE_DB`] and red from [`RED_DB`] as the main
//! output's meter, a tick at the held peak. It parts one effect from the next, so at rest it is
//! only the hairline.

use crate::model::mix::{Meter, db_to_pos};
use crate::ui::fader::{METER_ORANGE, METER_RED, ORANGE_DB, RED_DB};
use crate::ui::theme;
use iced::advanced::Renderer as _;
use iced::advanced::layout::{self, Layout};
use iced::advanced::renderer::{self, Quad};
use iced::advanced::widget::{Tree, Widget};
use iced::{Color, Element, Length, Rectangle, Renderer, Size, Theme, mouse};

/// The line's box; the lit part's height in it (the hairline's is 1).
pub const HEIGHT: f32 = 5.0;
const LIT_H: f32 = 2.0;
const PEAK_W: f32 = 1.5;

struct LevelLine {
    meter: Meter,
    ink: Color,
}

/// `meter`'s level across the room there is, in `ink`.
pub fn view<'a, M: 'a>(meter: Meter, ink: Color) -> Element<'a, M> {
    Element::new(LevelLine { meter, ink })
}

/// The lit stretches of a line at travel `level`: from, to (0..1), whether orange or red.
fn stretches(level: f32) -> [(f32, f32, Option<Color>); 3] {
    let (orange, red) = (db_to_pos(ORANGE_DB), db_to_pos(RED_DB));
    [(0.0, level.min(orange), None), (orange, level.min(red), Some(METER_ORANGE)), (red, level.min(1.0), Some(METER_RED))]
}

impl<M> Widget<M, Theme, Renderer> for LevelLine {
    fn size(&self) -> Size<Length> {
        Size::new(Length::Fill, Length::Fixed(HEIGHT))
    }

    fn layout(&mut self, _tree: &mut Tree, _renderer: &Renderer, limits: &layout::Limits) -> layout::Node {
        layout::atomic(limits, Length::Fill, HEIGHT)
    }

    fn draw(
        &self,
        _tree: &Tree,
        renderer: &mut Renderer,
        _theme: &Theme,
        _style: &renderer::Style,
        layout: Layout<'_>,
        _cursor: mouse::Cursor,
        _viewport: &Rectangle,
    ) {
        let b = layout.bounds();
        let mut bar = |from: f32, to: f32, h: f32, color: Color| {
            if to > from {
                let bounds = Rectangle { x: b.x + from, y: b.y + ((b.height - h) / 2.0).floor(), width: to - from, height: h };
                renderer.fill_quad(Quad { bounds, ..Quad::default() }, color);
            }
        };
        bar(0.0, b.width, 1.0, theme::line());
        for (from, to, color) in stretches(self.meter.level) {
            bar(from * b.width, to * b.width, LIT_H, color.unwrap_or(self.ink));
        }
        if self.meter.peak > 0.0 {
            let at = (self.meter.peak.min(1.0) * b.width - PEAK_W).max(0.0);
            bar(at, at + PEAK_W, b.height - 1.0, theme::fade(self.ink, 0.9));
        }
    }
}
