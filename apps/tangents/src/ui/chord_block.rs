//! A chord block drawn on a canvas, the same as the chord lane's and the chord panel's widget
//! blocks (`app::chords::block`): its wash, edge and glow from `theme::chord_block`, its colour
//! bar from `theme::chord_bar_stops`, its words centred over the bar. The piano roll's
//! recognised chords are drawn with it (see `app::roll_tracks`), scaled to their strip.

use crate::ui::theme;
use iced::widget::button;
use iced::widget::canvas::{self, Frame, Path, Stroke, Text};
use iced::{Color, Pixels, Point, Rectangle, Size, Theme};

/// What a block shows: its words (none when they do not fit), its wash (none: the accent), its
/// colour bar's inks (none: the tint), lit when `on`, brighter when `hot` (hovered).
pub struct Block<'a> {
    pub words: Option<&'a str>,
    pub tint: Option<Color>,
    pub inks: &'a [Color],
    pub on: bool,
    pub hot: bool,
}

/// Block `b` at `r`.
pub fn draw(f: &mut Frame, theme_: &Theme, r: Rectangle, b: &Block<'_>) {
    let Block { words, tint, inks, on, hot } = *b;
    let status = if hot { button::Status::Hovered } else { button::Status::Active };
    let st = theme::chord_block(on, 1.0, tint)(theme_, status);
    let radius = theme::BLOCK_RADIUS.min(r.height / 3.0);
    let shape = Path::rounded_rectangle(r.position(), r.size(), radius.into());
    if let Some(iced::Background::Color(c)) = st.background {
        f.fill(&shape, c);
    }
    if st.border.width > 0.0 {
        f.stroke(&shape, Stroke::default().with_width(st.border.width).with_color(st.border.color));
    }
    // The colour bar along the foot, inset as the widget's.
    let inks: Vec<Color> = if inks.is_empty() { vec![tint.unwrap_or_else(theme::accent)] } else { inks.to_vec() };
    let alpha = if on { 0.95 } else { 0.5 };
    let bar_h = if r.height >= 16.0 { 2.5 } else { 2.0 };
    let bar = Rectangle::new(Point::new(r.x + 2.5, r.y + r.height - bar_h - 2.0), Size::new((r.width - 5.0).max(0.0), bar_h));
    let stops = theme::chord_bar_stops(&inks);
    let fill: canvas::Fill = match stops.as_slice() {
        [] => Color::TRANSPARENT.into(),
        [(_, c)] => theme::fade(*c, alpha).into(),
        _ => {
            let g = stops.iter().fold(canvas::gradient::Linear::new(Point::new(bar.x, 0.0), Point::new(bar.x + bar.width, 0.0)), |g, (at, c)| {
                g.add_stop(*at, theme::fade(*c, alpha))
            });
            canvas::Fill { style: canvas::Style::Gradient(canvas::Gradient::Linear(g)), ..canvas::Fill::default() }
        }
    };
    f.fill_rectangle(bar.position(), bar.size(), fill);
    if let Some(w) = words {
        f.fill_text(Text {
            content: w.to_string(),
            position: Point::new(r.x + r.width / 2.0, r.y + (r.height - bar_h - 2.0) / 2.0 + 0.5),
            color: st.text_color,
            size: Pixels(theme::sz(theme::CAPTION)),
            font: theme::body(),
            shaping: theme::shaping(),
            align_x: iced::widget::text::Alignment::Center,
            align_y: iced::alignment::Vertical::Center,
            ..Text::default()
        });
    }
}

/// About how wide a block's words are at the caption size.
pub fn words_w(s: &str) -> f32 {
    s.chars().count() as f32 * 5.6
}
