//! tangents' look: the palette and the styles the stock iced widgets are dressed in. Everything
//! translucent is white at some alpha over the purple backdrop, so surfaces read as frosted glass.

use iced::widget::{button, container};
use iced::{Background, Border, Color, Font, Shadow, Theme, Vector, font, theme};

/// Backdrop gradient, top to bottom.
pub const TOP: Color = Color::from_rgb8(0x15, 0x0a, 0x33);
pub const BOTTOM: Color = Color::from_rgb8(0x0d, 0x06, 0x20);
/// The accent: selected things, focus, the glow behind the play button.
pub const ACCENT: Color = Color::from_rgb8(0xc9, 0xa2, 0xff);
/// Note pills.
pub const NOTE: Color = Color::from_rgb8(0xcf, 0xbd, 0xff);
/// Engine errors in the status line.
pub const ERROR: Color = Color::from_rgb8(0xff, 0xb4, 0xd2);

/// White at `alpha` (0–255), the one ingredient of every surface and secondary text.
pub const fn white(alpha: u8) -> Color {
    Color::from_rgba8(255, 255, 255, alpha as f32 / 255.0)
}

/// An arbitrary colour at `alpha` (0–255).
pub const fn rgba(r: u8, g: u8, b: u8, alpha: u8) -> Color {
    Color::from_rgba8(r, g, b, alpha as f32 / 255.0)
}

/// The wordmark's weight.
pub const WORDMARK: Font = Font { weight: font::Weight::Semibold, ..Font::DEFAULT };

/// The iced theme: only its palette matters for the few places that read it; every widget tangents
/// shows gets an explicit style below.
pub fn theme() -> Theme {
    Theme::custom(
        "tangents",
        theme::Palette { background: BOTTOM, text: Color::WHITE, primary: ACCENT, success: ACCENT, warning: ERROR, danger: ERROR },
    )
}

/// Window clear colour and default text colour.
pub fn base(_theme: &Theme) -> theme::Style {
    theme::Style { background_color: BOTTOM, text_color: Color::WHITE }
}

/// A frosted surface: translucent fill, hairline edge, fully rounded ends at `radius`.
fn frosted(fill: u8, edge: u8, radius: f32) -> (Option<Background>, Border) {
    (Some(Background::Color(white(fill))), Border { color: white(edge), width: 1.0, radius: radius.into() })
}

/// The round play/pause button: a glass disc with a violet halo that grows on hover.
pub fn play_button(_theme: &Theme, status: button::Status) -> button::Style {
    let hot = matches!(status, button::Status::Hovered | button::Status::Pressed);
    let fill = match status {
        button::Status::Pressed => 60,
        button::Status::Hovered => 46,
        _ => 28,
    };
    let (background, border) = frosted(fill, 110, 22.0);
    button::Style {
        background,
        text_color: Color::WHITE,
        border,
        shadow: Shadow { color: rgba(168, 85, 247, if hot { 150 } else { 90 }), offset: Vector::ZERO, blur_radius: if hot { 22.0 } else { 16.0 } },
        snap: true,
    }
}

/// A pill button (the "editor" button). Dimmed when disabled.
pub fn pill_button(_theme: &Theme, status: button::Status) -> button::Style {
    let (fill, edge, text) = match status {
        button::Status::Disabled => (8, 30, white(90)),
        button::Status::Hovered => (34, 90, Color::WHITE),
        button::Status::Pressed => (48, 110, Color::WHITE),
        button::Status::Active => (14, 70, Color::WHITE),
    };
    let (background, border) = frosted(fill, edge, 16.0);
    button::Style { background, text_color: text, border, shadow: Shadow::default(), snap: true }
}

/// The track a segmented switch sits in.
pub fn segmented_track(_theme: &Theme) -> container::Style {
    let (background, border) = frosted(12, 50, 18.0);
    container::Style { text_color: None, background, border, shadow: Shadow::default(), snap: true }
}

/// One segment of a segmented switch; `on` is the selected one.
pub fn segment(on: bool) -> impl Fn(&Theme, button::Status) -> button::Style {
    move |_theme, status| {
        let hot = matches!(status, button::Status::Hovered | button::Status::Pressed);
        let fill = if on {
            Some(Background::Color(white(48)))
        } else if hot {
            Some(Background::Color(white(18)))
        } else {
            None
        };
        button::Style {
            background: fill,
            text_color: if on || hot { Color::WHITE } else { white(170) },
            border: Border { color: Color::TRANSPARENT, width: 0.0, radius: 14.0.into() },
            shadow: Shadow::default(),
            snap: true,
        }
    }
}
