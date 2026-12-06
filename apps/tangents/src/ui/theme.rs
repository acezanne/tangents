//! tangents' look: the design tokens of the web prototype (`tokens.css`) and the styles the stock
//! iced widgets are dressed in. Everything translucent is white at some alpha over the purple
//! backdrop, so surfaces read as frosted glass. Colours, sizes and fonts come from here only.

use iced::widget::{button, container, scrollable, text_input};
use iced::{Background, Border, Color, Font, Shadow, Theme, Vector, font, theme};

// ---- colours -------------------------------------------------------------------------------

/// Backdrop gradient stops (top-left to bottom-right).
pub const BG_TOP: Color = Color::from_rgb8(0x15, 0x0a, 0x33);
pub const BG_MID: Color = Color::from_rgb8(0x0d, 0x06, 0x20);
pub const BG_BOTTOM: Color = Color::from_rgb8(0x12, 0x07, 0x2b);

pub const TEXT: Color = Color::WHITE;
/// `--tg-text-dim`: secondary text.
pub const TEXT_DIM: Color = white(158);
/// `--tg-text-faint`: captions, disabled.
pub const TEXT_FAINT: Color = white(100);

pub const SURFACE: Color = white(13);
pub const SURFACE_2: Color = white(23);
pub const SURFACE_3: Color = white(38);
/// Opaque-ish panels (synth pane, popovers).
pub const PANEL: Color = rgba(22, 12, 44, 158);
pub const POPOVER: Color = rgba(30, 18, 58, 250);
pub const LINE: Color = white(18);
pub const LINE_STRONG: Color = white(41);

pub const ACCENT: Color = Color::from_rgb8(0xc9, 0xa2, 0xff);
pub const NOTE: Color = Color::from_rgb8(0xd2, 0xb0, 0xff);
pub const DRUM: Color = Color::from_rgb8(0xff, 0x9e, 0xd6);
pub const ROOT_LANE: Color = rgba(201, 162, 255, 28);
pub const SCALE_LANE: Color = white(7);
/// Engine errors.
pub const ERROR: Color = Color::from_rgb8(0xff, 0xb4, 0xd2);

/// The gutter (piano keys, drum names) and ruler backgrounds.
pub const GUTTER_BG: Color = rgba(14, 7, 32, 184);
pub const RULER_BG: Color = rgba(14, 7, 32, 153);
/// Dims everything after the arrangement's end.
pub const TAIL_SHADE: Color = rgba(8, 3, 20, 87);

// ---- sizes -----------------------------------------------------------------------------------

pub const TOOLBAR_H: f32 = 56.0;
pub const PANE_W: f32 = 320.0;
pub const PANE_HANDLE_W: f32 = 18.0;
pub const RAIL_W: f32 = 54.0;
pub const RADIUS: f32 = 10.0;
pub const RADIUS_SM: f32 = 6.0;

/// Text sizes: body, small, caption.
pub const TEXT_MD: f32 = 13.0;
pub const TEXT_SM: f32 = 12.0;
pub const CAPTION: f32 = 10.5;

/// The wordmark's and light text's weights.
pub const WORDMARK: Font = Font { weight: font::Weight::Semibold, ..Font::DEFAULT };
pub const LIGHT: Font = Font { weight: font::Weight::Light, ..Font::DEFAULT };

/// White at `alpha` (0–255), the one ingredient of every surface and secondary text.
pub const fn white(alpha: u8) -> Color {
    Color::from_rgba8(255, 255, 255, alpha as f32 / 255.0)
}

/// An arbitrary colour at `alpha` (0–255).
pub const fn rgba(r: u8, g: u8, b: u8, alpha: u8) -> Color {
    Color::from_rgba8(r, g, b, alpha as f32 / 255.0)
}

/// `color` at `alpha` (0..1) times its own.
pub fn fade(color: Color, alpha: f32) -> Color {
    Color { a: color.a * alpha, ..color }
}

// ---- iced theme -------------------------------------------------------------------------------

/// The iced theme: only its palette matters for the few places that read it; every widget
/// tangents shows gets an explicit style below.
pub fn theme() -> Theme {
    Theme::custom("tangents", theme::Palette { background: BG_MID, text: TEXT, primary: ACCENT, success: ACCENT, warning: ERROR, danger: ERROR })
}

/// Window clear colour and default text colour.
pub fn base(_theme: &Theme) -> theme::Style {
    theme::Style { background_color: BG_MID, text_color: TEXT }
}

fn border(color: Color, width: f32, radius: f32) -> Border {
    Border { color, width, radius: radius.into() }
}

fn plain(background: Option<Color>, text: Color, edge: Option<Color>, radius: f32) -> button::Style {
    button::Style {
        background: background.map(Background::Color),
        text_color: text,
        border: border(edge.unwrap_or(Color::TRANSPARENT), if edge.is_some() { 1.0 } else { 0.0 }, radius),
        shadow: Shadow::default(),
        snap: true,
    }
}

fn hot(status: button::Status) -> bool {
    matches!(status, button::Status::Hovered | button::Status::Pressed)
}

/// The round, quiet icon button (`.tg-ibtn`). `on`: pressed/expanded.
pub fn icon_button(on: bool) -> impl Fn(&Theme, button::Status) -> button::Style {
    move |_, status| match status {
        button::Status::Disabled => plain(None, TEXT_FAINT, None, 999.0),
        button::Status::Pressed => plain(Some(SURFACE_3), TEXT, None, 999.0),
        _ if on => plain(Some(SURFACE_2), TEXT, Some(LINE_STRONG), 999.0),
        button::Status::Hovered => plain(Some(SURFACE_2), TEXT, None, 999.0),
        button::Status::Active => plain(None, TEXT_DIM, None, 999.0),
    }
}

/// A tool in the rail: lit with the accent when chosen.
pub fn tool_button(on: bool) -> impl Fn(&Theme, button::Status) -> button::Style {
    move |_, status| {
        if on {
            plain(Some(fade(ACCENT, 0.28)), TEXT, Some(fade(ACCENT, 0.55)), 999.0)
        } else if hot(status) {
            plain(Some(SURFACE_2), TEXT, None, 999.0)
        } else {
            plain(None, TEXT_DIM, None, 999.0)
        }
    }
}

/// The play button: a glass disc that glows with the accent while playing.
pub fn play_button(playing: bool) -> impl Fn(&Theme, button::Status) -> button::Style {
    move |_, status| {
        let fill = if playing {
            fade(ACCENT, 0.30)
        } else if hot(status) {
            SURFACE_3
        } else {
            SURFACE_2
        };
        let edge = if playing { fade(ACCENT, 0.7) } else { LINE_STRONG };
        button::Style {
            background: Some(Background::Color(fill)),
            text_color: TEXT,
            border: border(edge, 1.0, 999.0),
            shadow: if playing { Shadow { color: fade(ACCENT, 0.6), offset: Vector::ZERO, blur_radius: 18.0 } } else { Shadow::default() },
            snap: true,
        }
    }
}

/// A quiet text trigger (dropdowns, tempo, the project name): `.tg-dd`.
pub fn trigger(open: bool) -> impl Fn(&Theme, button::Status) -> button::Style {
    move |_, status| {
        if open {
            plain(Some(SURFACE_2), TEXT, Some(LINE_STRONG), RADIUS_SM)
        } else if hot(status) {
            plain(Some(SURFACE), TEXT, None, RADIUS_SM)
        } else if matches!(status, button::Status::Disabled) {
            plain(None, TEXT_FAINT, None, RADIUS_SM)
        } else {
            plain(None, TEXT, None, RADIUS_SM)
        }
    }
}

/// A row in a popover list (`.tg-menu-item`); `selected` in the accent.
pub fn menu_item(selected: bool) -> impl Fn(&Theme, button::Status) -> button::Style {
    move |_, status| {
        let text = if selected {
            ACCENT
        } else if hot(status) {
            TEXT
        } else {
            TEXT_DIM
        };
        plain(hot(status).then_some(SURFACE_2), text, None, RADIUS_SM)
    }
}

/// A small pill button ("editor", "delete?").
pub fn pill(_theme: &Theme, status: button::Status) -> button::Style {
    match status {
        button::Status::Disabled => plain(Some(white(8)), TEXT_FAINT, Some(white(30)), 999.0),
        button::Status::Hovered => plain(Some(SURFACE_3), TEXT, Some(LINE_STRONG), 999.0),
        button::Status::Pressed => plain(Some(white(48)), TEXT, Some(LINE_STRONG), 999.0),
        button::Status::Active => plain(Some(SURFACE), TEXT_DIM, Some(LINE_STRONG), 999.0),
    }
}

/// A segment of a segmented control; `on` is the chosen one.
pub fn segment(on: bool) -> impl Fn(&Theme, button::Status) -> button::Style {
    move |_, status| {
        let mut s = plain(on.then_some(SURFACE_3), if on || hot(status) { TEXT } else { TEXT_FAINT }, None, 4.0);
        if on {
            s.shadow = Shadow { color: fade(ACCENT, 0.5), offset: Vector::ZERO, blur_radius: 8.0 };
        }
        s
    }
}

/// The track of a segmented control.
pub fn segments(_theme: &Theme) -> container::Style {
    container::Style { background: Some(Background::Color(rgba(0, 0, 0, 41))), border: border(LINE, 1.0, RADIUS_SM), ..container::Style::default() }
}

/// The toolbar: a faint frosted band.
pub fn toolbar(_theme: &Theme) -> container::Style {
    container::Style { background: Some(Background::Color(white(6))), ..container::Style::default() }
}

/// A hairline (a 1 px container).
pub fn hairline(color: Color) -> impl Fn(&Theme) -> container::Style {
    move |_| container::Style { background: Some(Background::Color(color)), ..container::Style::default() }
}

/// The tool rail's pill.
pub fn rail(_theme: &Theme) -> container::Style {
    container::Style {
        background: Some(Background::Color(rgba(30, 18, 58, 128))),
        border: border(LINE_STRONG, 1.0, 999.0),
        shadow: Shadow { color: rgba(5, 0, 20, 140), offset: Vector::new(0.0, 10.0), blur_radius: 30.0 },
        ..container::Style::default()
    }
}

/// A popover's surface.
pub fn popover(_theme: &Theme) -> container::Style {
    container::Style {
        text_color: Some(TEXT),
        background: Some(Background::Color(POPOVER)),
        border: border(LINE_STRONG, 1.0, RADIUS),
        shadow: Shadow { color: rgba(5, 0, 20, 180), offset: Vector::new(0.0, 18.0), blur_radius: 48.0 },
        snap: true,
    }
}

/// The synth pane.
pub fn pane(open: bool) -> impl Fn(&Theme) -> container::Style {
    move |_| container::Style { background: Some(Background::Color(if open { PANEL } else { rgba(22, 12, 44, 77) })), ..container::Style::default() }
}

/// A module card in the synth pane.
pub fn card(_theme: &Theme) -> container::Style {
    container::Style { background: Some(Background::Color(SURFACE)), border: border(LINE, 1.0, RADIUS), ..container::Style::default() }
}

/// The drum area's band.
pub fn drum_area(_theme: &Theme) -> container::Style {
    container::Style { background: Some(Background::Color(rgba(14, 7, 32, 97))), ..container::Style::default() }
}

/// The status toast.
pub fn toast(_theme: &Theme) -> container::Style {
    container::Style {
        text_color: Some(ERROR),
        background: Some(Background::Color(POPOVER)),
        border: border(fade(ERROR, 0.4), 1.0, 999.0),
        ..container::Style::default()
    }
}

/// A text field (tempo, name, filter): quiet, accent edge when focused.
pub fn field(_theme: &Theme, status: text_input::Status) -> text_input::Style {
    let edge = if matches!(status, text_input::Status::Focused { .. }) { ACCENT } else { LINE_STRONG };
    text_input::Style {
        background: Background::Color(SURFACE_2),
        border: border(edge, 1.0, RADIUS_SM),
        icon: TEXT_DIM,
        placeholder: TEXT_FAINT,
        value: TEXT,
        selection: fade(ACCENT, 0.45),
    }
}

/// Thin, quiet scrollbars.
pub fn scroller(_theme: &Theme, status: scrollable::Status) -> scrollable::Style {
    let hovered = matches!(status, scrollable::Status::Hovered { .. } | scrollable::Status::Dragged { .. });
    let rail = scrollable::Rail {
        background: None,
        border: Border::default(),
        scroller: scrollable::Scroller {
            background: Background::Color(white(if hovered { 70 } else { 40 })),
            border: border(Color::TRANSPARENT, 0.0, 3.0),
        },
    };
    scrollable::Style {
        container: container::Style::default(),
        vertical_rail: rail,
        horizontal_rail: rail,
        gap: None,
        auto_scroll: scrollable::AutoScroll {
            background: Background::Color(POPOVER),
            border: Border::default(),
            shadow: Shadow::default(),
            icon: TEXT,
        },
    }
}
