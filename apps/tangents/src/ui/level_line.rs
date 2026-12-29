//! A level as a thin line across a panel, quiet enough to sit between the controls: its ground a
//! hairline, over it a soft light in the channel's colour that swells and ebbs with the sound
//! (`model::mix::SoftMeter`), dimmer the lower it is and fading out at its end, a fainter
//! afterglow behind it. Toward full scale the light turns orange (from [`ORANGE_DB`]) and red (at
//! [`RED_DB`]), as the main output's meter. It parts one effect from the next, so at rest it is
//! only the hairline.

use crate::model::mix::{SoftMeter, db_to_pos};
use crate::ui::fader::{METER_ORANGE, METER_RED, ORANGE_DB, RED_DB};
use crate::ui::theme;
use iced::advanced::Renderer as _;
use iced::advanced::layout::{self, Layout};
use iced::advanced::renderer::{self, Quad};
use iced::advanced::widget::{Tree, Widget};
use iced::gradient::Linear;
use iced::{Background, Color, Element, Length, Radians, Rectangle, Renderer, Size, Theme, mouse};

/// The line's box; the light's height in it (the hairline's is 1).
pub const HEIGHT: f32 = 5.0;
const LIT_H: f32 = 2.0;
/// The light's strength at the bottom of the travel and what the top adds; the afterglow's share.
const DIM: f32 = 0.12;
const BRIGHT: f32 = 0.5;
const GLOW: f32 = 0.35;
/// The stretch of the lit part, up to its end, over which it fades out.
const FADE: f32 = 0.3;

struct LevelLine {
    meter: SoftMeter,
    ink: Color,
}

/// `meter`'s level across the room there is, in `ink`.
pub fn view<'a, M: 'a>(meter: SoftMeter, ink: Color) -> Element<'a, M> {
    Element::new(LevelLine { meter, ink })
}

/// The light from the left up to travel `to`, `strength` strong.
fn light(to: f32, ink: Color, strength: f32) -> Linear {
    let at = |db: f32| (db_to_pos(db) / to).min(1.0);
    let tint = |x: f32| {
        if x * to >= db_to_pos(RED_DB) {
            METER_RED
        } else if x * to >= db_to_pos(ORANGE_DB) {
            METER_ORANGE
        } else {
            ink
        }
    };
    // Strong up to the fade, then out; each colour's own stretch between.
    let strong = |x: f32| strength * ((1.0 - x) / FADE).min(1.0);
    let mut stops = vec![0.0, 1.0 - FADE, 1.0];
    stops.extend([ORANGE_DB, RED_DB].into_iter().flat_map(|db| [at(db) - 0.02, at(db)]).filter(|x| *x > 0.0 && *x < 1.0));
    stops.sort_by(f32::total_cmp);
    stops.into_iter().fold(Linear::new(Radians(std::f32::consts::FRAC_PI_2)), |g, x| g.add_stop(x, theme::fade(tint(x), strong(x))))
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
        let mut bar = |width: f32, h: f32, fill: Background| {
            let bounds = Rectangle { y: b.y + ((b.height - h) / 2.0).floor(), width, height: h, ..b };
            renderer.fill_quad(Quad { bounds, ..Quad::default() }, fill);
        };
        bar(b.width, 1.0, theme::line().into());
        let SoftMeter { level, glow } = self.meter;
        for (to, share) in [(glow, GLOW), (level, 1.0)] {
            let to = to.min(1.0);
            if to * b.width >= 1.0 {
                bar(to * b.width, LIT_H, light(to, self.ink, share * (DIM + BRIGHT * to)).into());
            }
        }
    }
}
