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
/// The upper part of the right panel (the connected devices, the strips, the tabs): a light
/// wash over the panel's ground, down to the inspected channel's line.
pub const MIXER_LIFT: Color = rgba(82, 79, 128, 51);
pub const PANEL_SHADOW: Color = rgba(0, 0, 4, 170);
/// The grid's own field, where the arrangement is: a faint lift off the background.
pub const GRID_FIELD: Color = rgba(130, 140, 255, 7);
/// Popovers, menus, dropdowns and dialog panels: one deep, opaque surface, so nothing behind
/// shows through their text (even 97 % let bright text behind read as ghosts).
pub const POPOVER: Color = rgba(18, 14, 40, 255);
pub const LINE: Color = white(18);
pub const LINE_STRONG: Color = white(41);

pub const ACCENT: Color = Color::from_rgb8(0xc9, 0xa2, 0xff);
pub const NOTE: Color = Color::from_rgb8(0xd2, 0xb0, 0xff);
pub const DRUM: Color = Color::from_rgb8(0xe6, 0xd4, 0xff);

/// The drum tracks' colours, by number (`drums 2` is 1): the default's pale lilac, then the warm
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
    Color::from_rgb8(0xff, 0x9e, 0xd6),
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
/// The tangents signature colour, a deep brick red: the first instrument's ("the synth") and so
/// its canvas curve's, and the first of the colour picker's signature row.
pub const SIGNATURE: Color = Color::from_rgb8(0xb8, 0x4e, 0x4d);
/// What the first instrument was before `SIGNATURE`: projects made then keep it (see
/// `app::projects::pin_old_default`).
pub const OLD_FIRST: Color = NOTE;

/// The instruments' colours, in order: vector-display inks that sit calmly on deep space. The
/// first is the signature red; then five old ones, then ten more from the palette, a hue or a
/// tint apart from their neighbours. Sixteen, one for each track there can be
/// (`studio::MAX_TRACKS`).
pub const INSTRUMENTS: [Color; 16] = [
    SIGNATURE,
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
/// How far down the window's own controls reach: on macOS the content runs under the
/// (transparent) title bar, whose traffic lights take its top 28 points; elsewhere the system
/// draws its title bar above the content and nothing overlaps.
pub const TITLEBAR_CLEAR: f32 = if cfg!(target_os = "macos") { 28.0 } else { 0.0 };
/// The left end's controls (the project trigger, 30 high, centred in the row) keep this much
/// room under the window's controls.
const UNDER_TITLEBAR: f32 = 4.0;
/// The toolbar row's top: its tallest control (the play button) starts `OUTER` from the window's
/// top, as the rail does from its left, unless the window's own controls (macOS) need it lower:
/// then the project trigger starts `UNDER_TITLEBAR` under them.
pub const TOOLBAR_TOP: f32 = {
    let plain = OUTER - (TOOLBAR_H - 42.0) / 2.0;
    let clear = TITLEBAR_CLEAR + UNDER_TITLEBAR - (TOOLBAR_H - 30.0) / 2.0;
    if TITLEBAR_CLEAR > 0.0 && clear > plain { clear } else { plain }
};
/// The project trigger's own padding left of its folder icon.
pub const PROJECT_PAD_X: f32 = 10.0;
/// The folder icon's box (in the project trigger), points.
pub const FOLDER_BOX: f32 = 16.0;
/// The toolbar's left inset: the folder icon (its ink centred in its box) then sits on the tool
/// rail's centre line, `OUTER + RAIL_W / 2` from the window's left, at every size.
pub const TOOLBAR_LEFT: f32 = OUTER + RAIL_W / 2.0 - PROJECT_PAD_X - FOLDER_BOX / 2.0;
/// Space between the panels.
pub const GAP: f32 = 12.0;
/// Space inside a panel (synth pane).
pub const PANEL_PAD: f32 = 16.0;
/// The toolbar's ends: its first and last controls' distance from the window's margin.
pub const TOOLBAR_PAD: f32 = 4.0;
/// The bottom-left corner's row (fit, the horizontal zoom, the picture's button): as tall as
/// its round button.
pub const ZOOM_ROW_H: f32 = 29.0;
/// Between the scrollbar's strip and that row.
const ZOOM_ROW_CLEAR: f32 = 5.0;
/// From the bottom of the editors (the drums, always the last lane) to the window's bottom
/// edge: the scrollbar, then the corner's row clear of it, in the outer margin. As little as
/// lets nothing there touch the drums (it was 96: the owner asked for about half).
pub const BOTTOM_SPACE: f32 = SCROLLBAR_H + ZOOM_ROW_CLEAR + ZOOM_ROW_H + OUTER;
// The corner's row stays clear under the scrollbar, in about half the old 96.
const _: () = assert!(BOTTOM_SPACE - SCROLLBAR_H - (OUTER + ZOOM_ROW_H) >= 4.0 && BOTTOM_SPACE <= 64.0);
/// Space inside popovers.
pub const POPOVER_PAD: f32 = 10.0;
/// Between groups of toolbar controls, and between controls within one.
pub const GROUP_GAP: f32 = 16.0;
pub const ITEM_GAP: f32 = 8.0;
/// Between the inspector's sections.
pub const CARD_GAP: f32 = 12.0;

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

/// A track header's row: its side padding, and its fold chevron's (a button, the icon this size).
/// The drum grid's row LEDs sit under the chevron's centre ([`CHEVRON_X`]).
pub const HEADER_PAD_X: f32 = 8.0;
pub const CHEVRON_PAD_X: f32 = 8.0;
pub const CHEVRON: f32 = 13.0;
/// Where a track header's fold chevron is centred, from the header's left.
pub const CHEVRON_X: f32 = HEADER_PAD_X + CHEVRON_PAD_X + CHEVRON / 2.0;

/// A colour's relative luminance (WCAG, from its sRGB channels).
pub fn luminance(c: Color) -> f32 {
    let lin = |v: f32| if v <= 0.040_45 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) };
    0.2126 * lin(c.r) + 0.7152 * lin(c.g) + 0.0722 * lin(c.b)
}

/// The contrast ratio of two opaque colours (1 to 21).
pub fn contrast(a: Color, b: Color) -> f32 {
    let (la, lb) = (luminance(a), luminance(b));
    (la.max(lb) + 0.05) / (la.min(lb) + 0.05)
}

/// `a` blended towards `b` by `t` (0: `a`), as an alpha of `t` paints `b` over `a`.
pub fn mix(a: Color, b: Color, t: f32) -> Color {
    let t = t.clamp(0.0, 1.0);
    Color::from_rgb(a.r + (b.r - a.r) * t, a.g + (b.g - a.g) * t, a.b + (b.b - a.b) * t)
}

/// A faint mark of `ink` on `bg`, opaque, with contrast `ratio` against `bg` whatever the ink:
/// the least of the ink over the background that reaches it. An ink too dark to reach it is
/// lifted towards white first (a dark red keeps its hue, lighter). A floor of legibility in
/// place of a fixed alpha, which leaves dark inks all but invisible.
pub fn faint(ink: Color, bg: Color, ratio: f32) -> Color {
    // Contrast grows with each step: bisect for the least step that reaches the ratio.
    let least = |reach: &dyn Fn(f32) -> bool| {
        let (mut lo, mut hi) = (0.0f32, 1.0f32);
        for _ in 0..16 {
            let m = (lo + hi) / 2.0;
            if reach(m) {
                hi = m;
            } else {
                lo = m;
            }
        }
        hi
    };
    let ink = Color { a: 1.0, ..ink };
    let ink = if contrast(ink, bg) >= ratio { ink } else { mix(ink, Color::WHITE, least(&|s| contrast(mix(ink, Color::WHITE, s), bg) >= ratio)) };
    mix(bg, ink, least(&|t| contrast(mix(bg, ink, t), bg) >= ratio))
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
        button::Status::Disabled => plain(None, fade(TEXT_DIM, crate::ui::controls::DISABLED), None, 999.0),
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
            plain(None, fade(TEXT, crate::ui::controls::DISABLED), None, RADIUS_SM)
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

/// An action's pill ("editor", "delete?", "apply"): see `controls` (outlined, brighter on
/// hover, a flash on press).
pub fn pill(theme: &Theme, status: button::Status) -> button::Style {
    crate::ui::controls::action_style(false)(theme, status)
}

/// A panel's main action: the pill in the accent outline.
pub fn pill_primary(theme: &Theme, status: button::Status) -> button::Style {
    crate::ui::controls::action_style(true)(theme, status)
}

/// The session record while it runs: a restrained red, the one recording colour.
pub const REC: Color = Color::from_rgb8(0xff, 0x8a, 0x94);

/// The session record button's dot: the saturated signal red of a tape deck's record lamp.
pub const REC_LAMP: Color = Color::from_rgb8(0xf2, 0x2a, 0x1f);

/// A chord field button: a thin outline, lit in the accent when chosen (`glow`, 0 to 1, its
/// strength: it pulses while the chord waits to come in).
pub fn chord_cell(on: bool, glow: f32) -> impl Fn(&Theme, button::Status) -> button::Style {
    move |_, status| {
        // An option of the chord group (see `controls`): no frame of its own, the group's frame
        // around all of them; the chosen one lit in the accent.
        if on {
            let mut s = plain(Some(fade(ACCENT, 0.24 * glow)), TEXT, Some(fade(ACCENT, 0.6 * glow)), 999.0);
            s.shadow = Shadow { color: fade(ACCENT, 0.4 * glow), offset: Vector::ZERO, blur_radius: 6.0 };
            s
        } else if hot(status) {
            plain(Some(white(12)), TEXT, None, 999.0)
        } else {
            plain(None, TEXT_DIM, None, 999.0)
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

/// A take's countdown bar at `t` (0 when start is pressed, 1 as recording begins): from the
/// recording bar's mint (the first audio colour) round the hue wheel through green, yellow-green
/// and amber to orange, saturation held up so the middle never greys. Recording itself is
/// [`REC`].
pub fn countdown(t: f32) -> Color {
    let t = t.clamp(0.0, 1.0);
    let (h0, s0, l0) = COUNTDOWN_FROM;
    let (h1, s1, l1) = COUNTDOWN_TO;
    hsl(h0 + (h1 - h0) * t, s0 + (s1 - s0) * t, l0 + (l1 - l0) * t)
}

/// The countdown's ends (hue degrees, saturation, lightness): `AUDIO[0]`'s mint, and a soft
/// orange of the same lightness.
pub const COUNTDOWN_FROM: (f32, f32, f32) = (167.0, 0.68, 0.72);
pub const COUNTDOWN_TO: (f32, f32, f32) = (30.0, 0.9, 0.7);

/// A colour from hue (degrees), saturation and lightness.
pub fn hsl(h: f32, s: f32, l: f32) -> Color {
    let c = (1.0 - (2.0 * l - 1.0).abs()) * s;
    let hp = h.rem_euclid(360.0) / 60.0;
    let x = c * (1.0 - (hp % 2.0 - 1.0).abs());
    let (r, g, b) = match hp as u32 {
        0 => (c, x, 0.0),
        1 => (x, c, 0.0),
        2 => (0.0, c, x),
        3 => (0.0, x, c),
        4 => (x, 0.0, c),
        _ => (c, 0.0, x),
    };
    let m = l - c / 2.0;
    Color::from_rgb(r + m, g + m, b + m)
}

/// The zoom sliders: a hairline rail in quiet whites (a view, not a value), a small handle.
pub fn zoom_slider(_theme: &Theme, status: slider::Status) -> slider::Style {
    let hot = !matches!(status, slider::Status::Active);
    slider::Style {
        rail: slider::Rail {
            backgrounds: (Background::Color(white(if hot { 110 } else { 70 })), Background::Color(LINE_STRONG)),
            width: 2.0,
            border: border(Color::TRANSPARENT, 0.0, 1.0),
        },
        handle: slider::Handle {
            shape: slider::HandleShape::Circle { radius: if hot { 5.5 } else { 4.5 } },
            background: Background::Color(if hot { TEXT } else { TEXT_DIM }),
            border_width: 0.0,
            border_color: Color::TRANSPARENT,
        },
    }
}

/// A floating panel (synth pane, closed pane handle).
pub fn panel(_theme: &Theme) -> container::Style {
    floating(PANEL, RADIUS_PANEL)
}

/// The right panel's upper part (see [`MIXER_LIFT`]): inside the panel's edge, its top corners
/// following the panel's, square where the inspected channel's line closes it.
pub fn mixer_lift(_theme: &Theme) -> container::Style {
    let r = RADIUS_PANEL - 1.0;
    container::Style {
        background: Some(Background::Color(MIXER_LIFT)),
        border: Border { radius: iced::border::Radius { top_left: r, top_right: r, bottom_right: 0.0, bottom_left: 0.0 }, ..Border::default() },
        ..container::Style::default()
    }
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

/// A card lit in the accent (a matrix row just made or asked for).
pub fn card_lit(_theme: &Theme) -> container::Style {
    container::Style { background: Some(Background::Color(white(9))), border: border(fade(ACCENT, 0.7), 1.0, RADIUS), ..container::Style::default() }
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

#[cfg(test)]
mod tests {
    use super::{AUDIO, COUNTDOWN_TO, countdown, hsl};
    use iced::Color;

    /// Hue (degrees), saturation and lightness of `c`.
    fn hsl_of(c: Color) -> (f32, f32, f32) {
        let (mx, mn) = (c.r.max(c.g).max(c.b), c.r.min(c.g).min(c.b));
        let (d, l) = (mx - mn, (mx + mn) / 2.0);
        let s = if d == 0.0 { 0.0 } else { d / (1.0 - (2.0 * l - 1.0).abs()) };
        let h = if d == 0.0 {
            0.0
        } else if mx == c.r {
            60.0 * ((c.g - c.b) / d).rem_euclid(6.0)
        } else if mx == c.g {
            60.0 * ((c.b - c.r) / d + 2.0)
        } else {
            60.0 * ((c.r - c.g) / d + 4.0)
        };
        (h, s, l)
    }

    fn near(a: Color, b: Color) -> bool {
        (a.r - b.r).abs() < 0.02 && (a.g - b.g).abs() < 0.02 && (a.b - b.b).abs() < 0.02
    }

    #[test]
    fn a_faint_mark_reaches_its_contrast_in_a_dark_ink_and_a_light_one() {
        use super::{BG_MID, SIGNATURE, contrast, faint, mix};
        let violet = Color::from_rgb8(0xe6, 0xd4, 0xff);
        // The old fixed alpha: fine in the violet, all but gone in the dark red.
        let old = |ink: Color| contrast(mix(BG_MID, ink, 0.35), BG_MID);
        assert!(old(violet) > 2.0 && old(SIGNATURE) < 1.6, "{} {}", old(violet), old(SIGNATURE));
        for ink in [violet, SIGNATURE, Color::from_rgb8(0x20, 0x10, 0x60)] {
            let c = faint(ink, BG_MID, 2.2);
            let r = contrast(c, BG_MID);
            assert!((2.2..2.3).contains(&r), "{ink:?}: {r}");
            assert_eq!(c.a, 1.0);
        }
        // A light ink is only faded towards the background: its hue stays (more red than blue).
        let red = faint(SIGNATURE, BG_MID, 2.2);
        assert!(red.r > red.g * 1.5 && red.r > red.b * 1.3, "{red:?}");
        // An ink that can already be read at once is used as little as reaches the ratio.
        assert!(faint(violet, BG_MID, 1.2).r < 0.2);
    }

    #[test]
    fn the_countdown_runs_from_the_mint_to_orange_without_greying() {
        assert!(near(countdown(0.0), AUDIO[0]), "starts at the recording bar's mint");
        assert!(near(countdown(1.0), hsl(COUNTDOWN_TO.0, COUNTDOWN_TO.1, COUNTDOWN_TO.2)));
        assert_eq!(countdown(-1.0), countdown(0.0));
        assert_eq!(countdown(2.0), countdown(1.0));
        let mut last = f32::MAX;
        for i in 0..=20 {
            let (h, s, _) = hsl_of(countdown(i as f32 / 20.0));
            assert!(h <= last + 0.5, "the hue only falls towards orange: {h} after {last}");
            assert!(s > 0.6, "never grey: saturation {s} at step {i}");
            last = h;
        }
        let (mid, _, _) = hsl_of(countdown(0.5));
        assert!((80.0..110.0).contains(&mid), "the middle is a yellow-green: {mid}");
    }
}
