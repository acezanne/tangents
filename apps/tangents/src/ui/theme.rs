//! tangents' look: its design tokens and the styles the stock iced widgets are dressed in.
//!
//! Calm by default: deep space behind (all but black, a breath of indigo/violet and a few faint
//! stars); the toolbar's controls and the editors' graph paper float straight on it, the tool
//! rail and synth pane as translucent panels (hairline edge, soft shadow); the editors drawn as
//! fine luminous graph paper only where the arrangement is. Colours, sizes, spacing and fonts come from here only, so the look can
//! be tuned in one place.

use iced::widget::{button, container, scrollable, slider, text_input};
use iced::{Background, Border, Color, Font, Shadow, Theme, Vector, font, theme};

// ---- colours -------------------------------------------------------------------------------

/// Deep space: the backdrop's gradient stops (top, bottom) and the window's clear colour.
/// The tone of the editors' former unused field (about #03030d): the space everything floats on.
pub const BG_TOP: Color = Color::from_rgb8(0x03, 0x03, 0x0d);
pub const BG_MID: Color = Color::from_rgb8(0x02, 0x02, 0x09);
pub const BG_BOTTOM: Color = Color::from_rgb8(0x03, 0x03, 0x0b);
/// The nebulae: barely-there glows of indigo, violet and a cold blue (centre colours; they fade
/// to nothing).
pub const NEBULA_INDIGO: Color = rgba(70, 52, 178, 16);
pub const NEBULA_VIOLET: Color = rgba(122, 58, 196, 11);
pub const NEBULA_BLUE: Color = rgba(36, 74, 168, 9);
/// Stars: a cool white, at most this alpha (most are far fainter).
pub const STAR: Color = rgba(214, 222, 255, 96);
/// Stars per million square points of window.
pub const STAR_DENSITY: f32 = 170.0;

pub const TEXT: Color = Color::WHITE;
/// Secondary text.
pub const TEXT_DIM: Color = white(166);
/// Captions, disabled.
pub const TEXT_FAINT: Color = white(112);

pub const SURFACE: Color = white(13);
pub const SURFACE_2: Color = white(23);
pub const SURFACE_3: Color = white(38);
/// The floating panels: a translucent dark surface (a hint of space shows through), a hairline
/// light edge, a soft shadow beneath.
pub const PANEL: Color = rgba(14, 11, 32, 188);
pub const PANEL_EDGE: Color = rgba(196, 204, 255, 30);
pub const PANEL_SHADOW: Color = rgba(0, 0, 4, 170);
/// The grid's own field, where the arrangement is: a faint lift off the background.
pub const GRID_FIELD: Color = rgba(130, 140, 255, 7);
pub const POPOVER: Color = rgba(18, 14, 40, 248);
pub const LINE: Color = white(18);
pub const LINE_STRONG: Color = white(41);

pub const ACCENT: Color = Color::from_rgb8(0xc9, 0xa2, 0xff);
pub const NOTE: Color = Color::from_rgb8(0xd2, 0xb0, 0xff);
pub const DRUM: Color = Color::from_rgb8(0xff, 0x9e, 0xd6);

/// The drum tracks' colours, by number (`drums 2` is 1): the default's pink, then the warm
/// columns of the palette (pinks, orchids, corals, ambers), in an order that keeps neighbours
/// apart. Sixteen, one for each track there can be (`studio::MAX_TRACKS`).
pub const DRUMS: [Color; 16] = [
    DRUM,
    Color::from_rgb8(0xff, 0x7a, 0xa8),
    Color::from_rgb8(0xe2, 0x9a, 0xff),
    Color::from_rgb8(0xff, 0xae, 0x9a),
    Color::from_rgb8(0xff, 0xa9, 0x4d),
    NOTE,
    Color::from_rgb8(0xff, 0xc8, 0xe8),
    Color::from_rgb8(0xe0, 0x62, 0x5a),
    Color::from_rgb8(0xa7, 0x7b, 0xff),
    Color::from_rgb8(0xff, 0xc4, 0x7a),
    Color::from_rgb8(0xff, 0x8f, 0xd8),
    Color::from_rgb8(0xff, 0x8a, 0x78),
    Color::from_rgb8(0xff, 0xe1, 0xb8),
    Color::from_rgb8(0xdb, 0x8b, 0x3c),
    Color::from_rgb8(0xff, 0xc9, 0xc0),
    Color::from_rgb8(0xe6, 0xd4, 0xff),
];

pub fn drum(n: usize) -> Color {
    DRUMS[n % DRUMS.len()]
}

/// The audio tracks' colours, by number (the first added is 0): sea-glass inks, quieter than the
/// instruments' and apart from the drums' pinks; then the cool columns of the palette (mints,
/// cyans, blues, limes).
pub const AUDIO: [Color; 16] = [
    Color::from_rgb8(0x86, 0xe8, 0xd2),
    Color::from_rgb8(0x9c, 0xcf, 0xe6),
    Color::from_rgb8(0xb6, 0xdc, 0xb4),
    Color::from_rgb8(0xa8, 0xc4, 0xd8),
    Color::from_rgb8(0x45, 0xcd, 0xf5),
    Color::from_rgb8(0xe6, 0xef, 0x7a),
    Color::from_rgb8(0x5f, 0xe3, 0x9b),
    Color::from_rgb8(0x7f, 0x9b, 0xff),
    Color::from_rgb8(0xc0, 0xf2, 0xff),
    Color::from_rgb8(0x3d, 0xbf, 0x7a),
    Color::from_rgb8(0xd4, 0xe0, 0xff),
    Color::from_rgb8(0xa3, 0xc0, 0x40),
    Color::from_rgb8(0x2e, 0xa6, 0xd6),
    Color::from_rgb8(0xc4, 0xf7, 0xd6),
    Color::from_rgb8(0x5f, 0x78, 0xe8),
    Color::from_rgb8(0xf2, 0xf5, 0xb4),
];

pub fn audio(n: usize) -> Color {
    AUDIO[n % AUDIO.len()]
}

/// Graph paper: thin luminous lines in a cool cyan-violet, by rank. Bars and octave (C)
/// boundaries are the brightest; grid steps and pitch rows barely there.
pub const GRID_STEP: Color = rgba(150, 180, 255, 26);
pub const GRID_BEAT: Color = rgba(150, 180, 255, 52);
pub const GRID_BAR: Color = rgba(170, 196, 255, 120);
pub const GRID_ROW: Color = rgba(150, 180, 255, 22);
pub const GRID_OCTAVE: Color = rgba(170, 196, 255, 80);
/// Pitch rows in the scale, and the root's: a faint tint of the same ink.
pub const SCALE_LANE: Color = rgba(150, 180, 255, 9);
pub const ROOT_LANE: Color = rgba(160, 170, 255, 20);
/// The instruments' colours, in order: vector-display inks that sit calmly on deep space. The
/// first is the piano roll's own violet; the first six are the old ones, then ten more from the
/// palette, a hue or a tint apart from their neighbours. Sixteen, one for each track there can
/// be (`studio::MAX_TRACKS`).
pub const INSTRUMENTS: [Color; 16] = [
    NOTE,
    Color::from_rgb8(0x7f, 0xe3, 0xff),
    Color::from_rgb8(0xff, 0xc4, 0x7a),
    Color::from_rgb8(0xff, 0x8f, 0xd8),
    Color::from_rgb8(0x93, 0xef, 0xb2),
    Color::from_rgb8(0xd4, 0xe0, 0xff),
    Color::from_rgb8(0xff, 0xae, 0x9a),
    Color::from_rgb8(0xe6, 0xef, 0x7a),
    Color::from_rgb8(0x7f, 0x9b, 0xff),
    Color::from_rgb8(0xdb, 0x8b, 0x3c),
    Color::from_rgb8(0x2e, 0xa6, 0xd6),
    Color::from_rgb8(0xe2, 0x9a, 0xff),
    Color::from_rgb8(0x3d, 0xbf, 0x7a),
    Color::from_rgb8(0xe0, 0x62, 0x5a),
    Color::from_rgb8(0xc0, 0xf2, 0xff),
    Color::from_rgb8(0xa7, 0x7b, 0xff),
];

/// The colour of instrument `i`.
pub fn instrument(i: usize) -> Color {
    INSTRUMENTS[i % INSTRUMENTS.len()]
}

/// The canvas' pitch lines: roots with a hint of colour, fifths and fourths fainter, the line
/// under the pointer.
pub const CANVAS_ROOT: Color = rgba(150, 196, 255, 64);
pub const CANVAS_FIFTH: Color = rgba(150, 180, 255, 28);
pub const CANVAS_HOVER: Color = white(46);
/// The grid's line width: half a point, one physical pixel on a 2× screen.
pub const HAIR: f32 = 0.5;
/// The main channel's colour in the mixer: a cold white.
pub const MAIN: Color = rgba(214, 222, 255, 230);
/// A mute's colour (a warm, quiet red-pink) and a solo's (a pale yellow).
pub const MUTE: Color = Color::from_rgb8(0xff, 0x8a, 0xa8);
pub const SOLO: Color = Color::from_rgb8(0xf2, 0xe0, 0x8a);
/// The spectrum's trace: a cold phosphor white (drawn faint, see `spectrum`).
pub const SPECTRUM: Color = Color::from_rgb8(0xc8, 0xd4, 0xff);
/// Engine errors.
pub const ERROR: Color = Color::from_rgb8(0xff, 0xb4, 0xd2);

/// The scrollbar under the editors: its strip's height, the thumb's thickness (thicker while
/// hovered or dragged) and colours.
pub const SCROLLBAR_H: f32 = 12.0;
pub const THUMB_H: f32 = 4.0;
pub const THUMB_H_HOT: f32 = 6.0;
pub const THUMB: Color = white(40);
pub const THUMB_HOT: Color = white(80);

// ---- sizes -----------------------------------------------------------------------------------

pub const TOOLBAR_H: f32 = 54.0;
pub const PANE_W: f32 = 320.0;
pub const PANE_HANDLE_W: f32 = 24.0;
/// The tool rail: its buttons and its width (buttons plus its padding).
pub const RAIL_BUTTON: f32 = 34.0;
pub const RAIL_W: f32 = RAIL_BUTTON + 2.0 * 6.0;
pub const RADIUS: f32 = 12.0;
pub const RADIUS_SM: f32 = 6.0;
/// The floating panels' corners.
pub const RADIUS_PANEL: f32 = 16.0;

// ---- spacing -----------------------------------------------------------------------------------

/// Space around the whole window content.
pub const OUTER: f32 = 18.0;
/// The toolbar row's top: its tallest control (the play button) then starts `OUTER` from the
/// window's top, as the rail does from its left. On macOS the row sits in the (transparent) title
/// bar, beside the traffic lights.
pub const TOOLBAR_TOP: f32 = OUTER - (TOOLBAR_H - 42.0) / 2.0;
/// Room kept left of the toolbar for the macOS traffic lights (none elsewhere).
pub const TRAFFIC_LIGHTS_W: f32 = if cfg!(target_os = "macos") { 62.0 } else { 0.0 };
/// Space between the panels.
pub const GAP: f32 = 12.0;
/// Space inside a panel (synth pane).
pub const PANEL_PAD: f32 = 16.0;
/// The toolbar's ends: its first and last controls' distance from the window's margin.
pub const TOOLBAR_PAD: f32 = 4.0;
/// From the bottom of the editors (drums) to the window's bottom edge: four times the former
/// 24 (outer margin 18 + sheet inset 6). The scrollbar sits at its top.
pub const BOTTOM_SPACE: f32 = 96.0;
/// Space inside popovers.
pub const POPOVER_PAD: f32 = 10.0;
/// Between groups of toolbar controls, and between controls within one.
pub const GROUP_GAP: f32 = 16.0;
pub const ITEM_GAP: f32 = 8.0;
/// Between the synth pane's cards, and inside them.
pub const CARD_GAP: f32 = 12.0;
pub const CARD_PAD: f32 = 12.0;

/// Text sizes: body, small, caption.
pub const TEXT_MD: f32 = 13.0;
pub const TEXT_SM: f32 = 12.0;
pub const CAPTION: f32 = 10.5;

/// The section titles' and light text's weights.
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

/// The session record while it runs: a restrained red, the one recording colour.
pub const REC: Color = Color::from_rgb8(0xff, 0x8a, 0x94);

/// The session record's toggle: quiet, lit in [`REC`] while it captures.
pub fn session_button(on: bool) -> impl Fn(&Theme, button::Status) -> button::Style {
    move |_, status| {
        if on {
            plain(Some(fade(REC, 0.16)), TEXT, Some(fade(REC, 0.55)), 999.0)
        } else if hot(status) {
            plain(Some(SURFACE_2), TEXT, None, 999.0)
        } else {
            plain(None, TEXT_DIM, None, 999.0)
        }
    }
}

/// A chord field button: a thin outline, lit in the accent when chosen (`glow`, 0 to 1, its
/// strength: it pulses while the chord waits to come in).
pub fn chord_cell(on: bool, glow: f32) -> impl Fn(&Theme, button::Status) -> button::Style {
    move |_, status| {
        if on {
            let mut s = plain(Some(fade(ACCENT, 0.22 * glow)), TEXT, Some(fade(ACCENT, 0.75 * glow)), RADIUS_SM);
            s.shadow = Shadow { color: fade(ACCENT, 0.4 * glow), offset: Vector::ZERO, blur_radius: 6.0 };
            s
        } else if hot(status) {
            plain(Some(SURFACE), TEXT, Some(LINE_STRONG), RADIUS_SM)
        } else {
            plain(None, TEXT_DIM, Some(white(30)), RADIUS_SM)
        }
    }
}

/// A thin slider: a hairline rail lit up to the value, a small round handle.
pub fn thin_slider(_theme: &Theme, status: slider::Status) -> slider::Style {
    let hot = !matches!(status, slider::Status::Active);
    slider::Style {
        rail: slider::Rail {
            backgrounds: (Background::Color(fade(ACCENT, if hot { 0.9 } else { 0.7 })), Background::Color(LINE_STRONG)),
            width: 2.0,
            border: border(Color::TRANSPARENT, 0.0, 1.0),
        },
        handle: slider::Handle {
            shape: slider::HandleShape::Circle { radius: if hot { 6.0 } else { 5.0 } },
            background: Background::Color(if hot { TEXT } else { TEXT_DIM }),
            border_width: 0.0,
            border_color: Color::TRANSPARENT,
        },
    }
}

/// A tiny text toggle (a mixer strip's mute and solo): a letter, lit in `color` when on.
pub fn tiny_toggle(on: bool, color: Color) -> impl Fn(&Theme, button::Status) -> button::Style {
    move |_, status| {
        let text = if on { TEXT } else if hot(status) { TEXT_DIM } else { TEXT_FAINT };
        button::Style {
            background: Some(Background::Color(if on { fade(color, 0.28) } else if hot(status) { white(14) } else { Color::TRANSPARENT })),
            text_color: text,
            border: border(if on { fade(color, 0.7) } else { white(if hot(status) { 40 } else { 20 }) }, 1.0, 3.0),
            shadow: if on { Shadow { color: fade(color, 0.45), offset: Vector::ZERO, blur_radius: 6.0 } } else { Shadow::default() },
            snap: true,
        }
    }
}

/// The track of a segmented control.
pub fn segments(_theme: &Theme) -> container::Style {
    container::Style { background: Some(Background::Color(rgba(0, 0, 0, 41))), border: border(LINE, 1.0, RADIUS_SM), ..container::Style::default() }
}

/// A floating panel (synth pane, closed pane handle).
pub fn panel(_theme: &Theme) -> container::Style {
    floating(PANEL, RADIUS_PANEL)
}

fn floating(fill: Color, radius: f32) -> container::Style {
    container::Style {
        text_color: Some(TEXT),
        background: Some(Background::Color(fill)),
        border: border(PANEL_EDGE, 1.0, radius),
        shadow: Shadow { color: PANEL_SHADOW, offset: Vector::new(0.0, 10.0), blur_radius: 34.0 },
        snap: true,
    }
}

/// A small round colour dot (an instrument's colour).
pub fn dot<'a, M: 'a>(color: Color, d: f32) -> iced::Element<'a, M> {
    container(iced::widget::space())
        .width(d)
        .height(d)
        .style(move |_| container::Style {
            background: Some(Background::Color(color)),
            border: border(Color::TRANSPARENT, 0.0, 999.0),
            shadow: Shadow { color: fade(color, 0.7), offset: Vector::ZERO, blur_radius: 6.0 },
            ..container::Style::default()
        })
        .into()
}

/// An instrument swatch in the rail: a dot in its colour, ringed when it is the active one.
pub fn swatch(color: Color, on: bool) -> impl Fn(&Theme, button::Status) -> button::Style {
    move |_, status| {
        let edge = if on { fade(color, 0.85) } else if hot(status) { fade(color, 0.45) } else { Color::TRANSPARENT };
        button::Style {
            background: Some(Background::Color(if on { fade(color, 0.16) } else { Color::TRANSPARENT })),
            text_color: TEXT,
            border: border(edge, 1.0, 999.0),
            shadow: Shadow::default(),
            snap: true,
        }
    }
}

/// A hairline (a 1 px container).
pub fn hairline(color: Color) -> impl Fn(&Theme) -> container::Style {
    move |_| container::Style { background: Some(Background::Color(color)), ..container::Style::default() }
}

/// The tool rail: a floating pill.
pub fn rail(_theme: &Theme) -> container::Style {
    floating(PANEL, 999.0)
}

/// A popover's surface.
pub fn popover(_theme: &Theme) -> container::Style {
    container::Style {
        text_color: Some(TEXT),
        background: Some(Background::Color(POPOVER)),
        border: border(PANEL_EDGE, 1.0, RADIUS),
        shadow: Shadow { color: PANEL_SHADOW, offset: Vector::new(0.0, 18.0), blur_radius: 48.0 },
        snap: true,
    }
}

/// A module card in the synth pane: barely there, a hairline grouping.
pub fn card(_theme: &Theme) -> container::Style {
    container::Style { background: Some(Background::Color(white(6))), border: border(LINE, 1.0, RADIUS), ..container::Style::default() }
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
