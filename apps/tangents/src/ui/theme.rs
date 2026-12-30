//! tangents' look: its design tokens and the styles the stock iced widgets are dressed in.
//!
//! Calm by default: a plain, all but black background; the toolbar's controls and the editors'
//! graph paper float straight on it, the tool rail and synth pane as translucent panels (hairline
//! edge, soft shadow); the editors drawn as fine luminous graph paper only where the arrangement
//! is. Colours, sizes, spacing and fonts come from here only, so the look can be tuned in one
//! place.
//!
//! The colours come from the theme ([`Palette`]): light or dark, and four base colours (main
//! background, panel background, secondary background, accent); everything else is derived from those
//! by the functions below. The app holds its palette in its state (from `prefs.json`) and
//! installs it here ([`install`]) on the UI thread; views, canvases and style functions read it
//! with [`current`] and the colour functions. A thread-local, not a parameter: some 900 places
//! read colours, many of them inside iced's style closures and canvas programs that are handed
//! only iced's own theme, and iced runs `update`, `view` and `draw` on the one UI thread (the
//! look tool too), so the value read is always the one the app installed; tests, each on its own
//! thread, start from the dark default and cannot disturb each other. Canvas caches fold
//! [`generation`] into their keys, so a new palette redraws them.

use super::room3d::Gradient;
use crate::model::theme::{Backdrop, Mode};
use iced::widget::{button, container, scrollable, slider, text_input};
use iced::{Background, Border, Color, Font, Radians, Shadow, Theme, Vector, gradient, theme};
use std::cell::Cell;

// ---- the palette ---------------------------------------------------------------------------

/// The theme's own values: the mode, the backdrop and the four base colours (opaque).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Palette {
    pub mode: Mode,
    pub backdrop: Backdrop,
    /// The main background: the backdrop and the window's clear colour.
    pub background: Color,
    /// The main background's gradient and its second colour (`None`: a shade of the first; see
    /// [`second_background`]).
    pub gradient: Gradient,
    pub background2: Option<Color>,
    /// The floating panels' ground (drawn translucent in dark mode).
    pub panel: Color,
    /// The secondary background: a lighter wash over the panel (the mixer's ground, the chord
    /// and key panels' right sides; see [`secondary_bg`]).
    pub secondary: Color,
    pub accent: Color,
}

impl Palette {
    /// The dark default: the look tangents has always had.
    pub const DARK: Palette = Palette {
        mode: Mode::Dark,
        backdrop: Backdrop::Plain,
        background: Color::from_rgb8(0x02, 0x02, 0x09),
        gradient: Gradient::Plain,
        background2: None,
        panel: Color::from_rgb8(14, 11, 32),
        secondary: Color::from_rgb8(82, 79, 128),
        accent: Color::from_rgb8(0xc9, 0xa2, 0xff),
    };

    /// The light default: a warm, grayish "millennial beige", its panels a little deeper, a
    /// petrol blue accent.
    pub const LIGHT: Palette = Palette {
        mode: Mode::Light,
        backdrop: Backdrop::Plain,
        background: Color::from_rgb8(0xdd, 0xd7, 0xcc),
        gradient: Gradient::Plain,
        background2: None,
        panel: Color::from_rgb8(0xda, 0xd3, 0xc3),
        secondary: Color::from_rgb8(0xc7, 0xbe, 0xad),
        accent: Color::from_rgb8(0x02, 0x77, 0x9f),
    };

    pub fn defaults(mode: Mode) -> Palette {
        match mode {
            Mode::Dark => Palette::DARK,
            Mode::Light => Palette::LIGHT,
        }
    }

    /// The palette the prefs ask for: their mode's defaults with the colours they keep.
    pub fn from_prefs(p: &crate::model::theme::ThemePrefs) -> Palette {
        let d = Palette::defaults(p.mode);
        let c = p.colors(p.mode);
        let pick =
            |s: &Option<String>, or: Color| s.as_deref().and_then(crate::model::theme::parse_hex).map_or(or, |[r, g, b]| Color::from_rgb8(r, g, b));
        super::theme_rules::repaired(Palette {
            mode: p.mode,
            backdrop: p.backdrop,
            background: pick(&c.background, d.background),
            gradient: c.gradient.as_deref().and_then(Gradient::from_label).unwrap_or_default(),
            background2: c.background2.as_deref().and_then(crate::model::theme::parse_hex).map(|[r, g, b]| Color::from_rgb8(r, g, b)),
            panel: pick(&c.panel, d.panel),
            secondary: pick(&c.secondary, d.secondary),
            accent: pick(&c.accent, d.accent),
        })
    }
}

thread_local! {
    static CURRENT: Cell<Palette> = const { Cell::new(Palette::DARK) };
    static GENERATION: Cell<u64> = const { Cell::new(0) };
}

/// The palette installed now (on this thread; the dark default until one is).
pub fn current() -> Palette {
    CURRENT.with(Cell::get)
}

/// Makes `p` the palette everything draws from; true if it changed (then [`generation`] moves on,
/// so cached drawings are redrawn).
pub fn install(p: Palette) -> bool {
    if current() == p {
        return false;
    }
    CURRENT.with(|c| c.set(p));
    GENERATION.with(|g| g.set(g.get().wrapping_add(1)));
    true
}

/// How many times the palette has changed: canvas caches fold it into their keys.
pub fn generation() -> u64 {
    GENERATION.with(Cell::get)
}

/// Moves the generation on without a new palette: something else every drawing reads changed
/// (the note colours, see `note_colour`), so cached drawings are redrawn.
pub fn invalidate() {
    GENERATION.with(|g| g.set(g.get().wrapping_add(1)));
}

thread_local! {
    static HEAD: Cell<f32> = const { Cell::new(crate::model::theme::HEAD_DEFAULT as f32 / 100.0) };
}

/// The editors' playhead's opacity (0 to 1) installed from the prefs; cached drawings are
/// redrawn if it changed.
pub fn install_playhead(opacity: f32) {
    if HEAD.with(|c| c.replace(opacity)) != opacity {
        invalidate();
    }
}

/// The installed opacity of the editors' playhead.
pub fn playhead_opacity() -> f32 {
    HEAD.with(Cell::get)
}

/// Runs `f` with `p` installed, then puts the palette back, without moving the generation: for
/// measuring a palette (see `theme_rules`), never for drawing.
pub fn scoped<R>(p: Palette, f: impl FnOnce() -> R) -> R {
    let old = CURRENT.with(|c| c.replace(p));
    let r = f();
    CURRENT.with(|c| c.set(old));
    r
}

/// Opaque `top` (with its alpha) painted over opaque `under`.
pub fn over(top: Color, under: Color) -> Color {
    Color { a: 1.0, ..mix(under, Color { a: 1.0, ..top }, top.a) }
}

pub fn is_dark() -> bool {
    current().mode == Mode::Dark
}

/// `dark` in dark mode, `light` in light mode.
fn by_mode(dark: Color, light: Color) -> Color {
    if is_dark() { dark } else { light }
}

/// The light mode's ink: a warm black.
const LIGHT_INK: Color = Color::from_rgb8(0x1a, 0x17, 0x12);

/// `c` at `alpha` (0–255), replacing its own.
fn with_alpha(c: Color, alpha: u8) -> Color {
    Color { a: alpha as f32 / 255.0, ..c }
}

/// A colour's channels as bytes.
fn bytes(c: Color) -> [u8; 3] {
    [c.r, c.g, c.b].map(|v| (v.clamp(0.0, 1.0) * 255.0).round() as u8)
}

// ---- derived colours -----------------------------------------------------------------------

/// The main background (the backdrop, the window's clear colour, "holes" punched in controls).
pub fn background() -> Color {
    current().background
}

/// A gradient's second colour by default: `bg` a little lighter if it is dark, a little darker if
/// it is light (the main background's here, the piano room's there).
pub fn shade_of(bg: Color) -> Color {
    let toward = if luminance(bg) < 0.4 { 1.0 } else { 0.0 };
    let k = if toward > 0.5 { 0.1 } else { 0.12 };
    let m = |c: f32| c + (toward - c) * k;
    Color::from_rgb(m(bg.r), m(bg.g), m(bg.b))
}

/// The main background's second colour: the gradient's other end (there or not).
pub fn second_background() -> Color {
    let p = current();
    p.background2.unwrap_or_else(|| super::oklch::quantize(shade_of(p.background)))
}

/// The main background where it is hardest to read on: of the gradient's two ends the one the
/// text has less contrast on; plain, the background. What inks are measured against.
pub fn hardest_background() -> Color {
    let (a, b) = (background(), second_background());
    if current().gradient != Gradient::Plain && contrast(text(), b) < contrast(text(), a) { b } else { a }
}

thread_local! {
    static VEIL: Cell<f32> = const { Cell::new(1.0) };
}

/// Runs `f` with every ink, the accent and the record colours at `strength` (0 … 1) of their own
/// alpha: what `f` builds or draws is that much fainter over whatever is behind it (see
/// `ui::veil`). The palette and its generation stay.
pub fn veiled<R>(strength: f32, f: impl FnOnce() -> R) -> R {
    let old = VEIL.with(|v| v.replace(v.get() * strength.clamp(0.0, 1.0)));
    let r = f();
    VEIL.with(|v| v.set(old));
    r
}

/// `c` as the veil it is drawn under leaves it.
fn under_veil(c: Color) -> Color {
    fade(c, VEIL.with(Cell::get))
}

/// The text and icon ink at `alpha` (0–255): white in dark mode, a warm black in light mode. The
/// one ingredient of every surface, hairline and secondary text.
pub fn ink(alpha: u8) -> Color {
    under_veil(with_alpha(by_mode(Color::WHITE, LIGHT_INK), alpha))
}

/// Primary text.
pub fn text() -> Color {
    ink(255)
}

/// Secondary text.
pub fn text_dim() -> Color {
    ink(if is_dark() { 166 } else { 196 })
}

/// Captions, disabled.
pub fn text_faint() -> Color {
    ink(if is_dark() { 112 } else { 148 })
}

/// Text on a fill of the accent: whichever of the mode's ink and its opposite reads better.
pub fn on_accent() -> Color {
    ink_on(current().accent)
}

/// Whichever of the two inks (white, the light mode's warm black) reads better on `ground`.
pub fn ink_on(ground: Color) -> Color {
    if contrast(Color::WHITE, ground) >= contrast(LIGHT_INK, ground) { Color::WHITE } else { LIGHT_INK }
}

/// Raised surfaces, by step: hover, pressed, input wells.
pub fn surface() -> Color {
    ink(13)
}
pub fn surface_2() -> Color {
    ink(23)
}
pub fn surface_3() -> Color {
    ink(38)
}

/// The floating panels: the panel colour, translucent in dark mode (a hint of the background
/// shows through), a hairline edge, a soft shadow beneath.
pub fn panel_fill() -> Color {
    with_alpha(current().panel, if is_dark() { 188 } else { 236 })
}
pub fn panel_edge() -> Color {
    by_mode(rgba(196, 204, 255, 30), rgba(60, 48, 30, 46))
}
pub fn panel_shadow() -> Color {
    by_mode(rgba(0, 0, 4, 85), rgba(70, 55, 30, 28))
}

/// The secondary background: the panel's lighter ground, a wash of the theme's secondary colour
/// over the panel (set in settings → look & feel as "secondary background"). Meant for reuse
/// wherever a panel sets a quieter part apart: the right panel's upper part (the connected
/// devices, the strips, the tabs, down to the inspected channel's line), the chord and key
/// panels' right sides (see [`secondary_side`]), the sends' xy pad.
pub fn secondary_bg() -> Color {
    with_alpha(current().secondary, if is_dark() { 51 } else { 150 })
}

/// A drawn keyboard's white keys (the key and chord panels): white-ish in both modes, as a real
/// one. Dark: a soft off-white, the panel's hue in it; light: paper, a touch whiter than the
/// panel (its keys set apart by [`key_white_edge`]).
pub fn key_white() -> Color {
    let p = current().panel;
    if is_dark() { over(ink(214), p) } else { mix(p, Color::WHITE, 0.82) }
}

/// The white keys' edge: the gap between them (dark: the panel's ground shows; light: a line).
pub fn key_white_edge() -> Color {
    by_mode(over(ink(70), current().panel), ink(70))
}

/// A drawn keyboard's black keys: near black in both modes (the background's in dark, the warm
/// ink in light), a thin lighter edge ([`key_black_edge`]).
pub fn key_black() -> Color {
    if is_dark() { over(ink(12), background()) } else { over(ink(222), current().panel) }
}

pub fn key_black_edge() -> Color {
    by_mode(ink(84), ink(255))
}

/// The secondary background as an opaque ground, for what floats off the panels (the tool
/// switcher's submenu strip, the recording helper): [`secondary_bg`] over the panel's ground over
/// the background, the same colour the mixer shows.
pub fn secondary_ground() -> Color {
    over(secondary_bg(), panel_ground())
}

/// How opaque the tiles over a picture are (the welcome screen's over the wordmark and its glow,
/// the piano room's library over the room).
pub const TILE_ALPHA: f32 = 0.88;

/// A tile's two grounds, slightly translucent: the secondary background (a preview's half, the
/// whole of a tile that is a way in) and the panels' own (a tile's words).
pub fn tile_secondary() -> Color {
    fade(secondary_ground(), TILE_ALPHA)
}
pub fn tile_panel() -> Color {
    fade(panel_ground(), TILE_ALPHA)
}

/// A panel's ground as an opaque colour: its fill over the background.
pub fn panel_ground() -> Color {
    over(panel_fill(), background())
}

/// An xy pad's face (every pad: the tg- effects', the synth's, the sends', variance, the
/// performance pads): the secondary background, a touch lighter under the pointer. On a panel
/// already on the secondary background the pad's hairline edge still sets it apart.
pub fn pad_face(hot: bool) -> [Color; 2] {
    [secondary_bg(), ink(if hot { 8 } else { 3 })]
}

/// The pads' helper ink: one subdued grey for everything a pad draws that is not its puck (its
/// curves, slopes, waves and grids, its axis and corner words, the sends pad's "aux"). Quiet,
/// yet its words read at 3:1 on the pad's face in both modes (see the test).
pub fn pad_helper() -> Color {
    ink(if is_dark() { PAD_HELPER.0 } else { PAD_HELPER.1 })
}
/// The helper ink's alpha (dark, light).
pub const PAD_HELPER: (u8, u8) = (92, 132);

/// The helper ink at `k` of its strength: the pads' fainter guides and fills.
pub fn pad_helper_at(k: f32) -> Color {
    fade(pad_helper(), k)
}

/// The grid's own field, where the arrangement is: a faint lift off the background.
pub fn grid_field() -> Color {
    by_mode(rgba(130, 140, 255, 7), rgba(60, 60, 120, 10))
}

/// Dialog panels (menus and tooltips: [`secondary_ground`]): one opaque surface, so nothing behind shows
/// through their text (even 97 % let bright text behind read as ghosts). Dark: the panel colour a
/// quarter brighter; light: the panel colour towards white.
pub fn popover_fill() -> Color {
    let p = current().panel;
    if is_dark() {
        let [r, g, b] = bytes(p).map(|v| ((u16::from(v) * 5 + 2) / 4).min(255) as u8);
        Color::from_rgb8(r, g, b)
    } else {
        mix(p, Color::WHITE, 0.35)
    }
}

pub fn line() -> Color {
    ink(18)
}
pub fn line_strong() -> Color {
    ink(41)
}
/// The section tabs' lines (see `ui::section_tabs`): between [`line_strong`] and the faint text.
pub fn line_tabs() -> Color {
    ink(if is_dark() { 72 } else { 82 })
}

pub fn accent() -> Color {
    under_veil(current().accent)
}

/// The colour modulation curves are drawn in (see `model::theme::CurveColour`): readable on
/// either background (the white is the text's ink: the warm black on paper).
pub fn curve_ink(c: crate::model::theme::CurveColour) -> Color {
    match (c, c.palette_index()) {
        (_, Some(k)) => track_ink(crate::ui::palette::PALETTE[k]),
        (crate::model::theme::CurveColour::Accent, None) => accent(),
        _ => text(),
    }
}

/// The accent as a wash at `alpha` (0..1): on paper a little lighter-handed, where a strong
/// accent tint turns muddy.
pub fn accent_wash(alpha: f32) -> Color {
    fade(accent(), if is_dark() { alpha } else { alpha * 0.6 })
}

/// How strongly things glow (1 in dark mode; light mode softens glows into tinted shadows).
pub fn glow() -> f32 {
    if is_dark() { 1.0 } else { 0.4 }
}

/// A darkening wash at `alpha` (0–255): rows set apart, black keys, a dimmed outside.
pub fn shade(alpha: u8) -> Color {
    by_mode(rgba(0, 0, 0, alpha), rgba(60, 45, 20, alpha / 2))
}

/// The dim veil behind a dialog.
pub fn scrim() -> Color {
    by_mode(Color { a: 0.55, ..Color::BLACK }, rgba(60, 50, 35, 90))
}

/// A muted drum row's name gutter: a pink wash.
pub fn muted_row() -> Color {
    by_mode(rgba(255, 158, 214, 46), rgba(184, 46, 92, 40))
}

/// A black key's fill in the piano roll at `alpha` (0–255).
pub fn black_key(alpha: u8) -> Color {
    by_mode(rgba(10, 4, 24, alpha), rgba(40, 32, 20, alpha / 3))
}

/// A track's colour as it is drawn: made to read against the background (lightness moved in
/// OKLCH, hue kept). Dark mode: at least as well as on the default background, up to 3:1, so the
/// default look keeps every colour as it is; light mode: [`LIGHT_TRACK_CONTRAST`], with more
/// chroma, so the pale "vector display" inks turn into saturated inks on the paper.
pub fn track_ink(c: Color) -> Color {
    let key = (generation(), [c.r, c.g, c.b, c.a].map(f32::to_bits));
    if let Some(hit) = INKS.with(|m| m.borrow().iter().find(|(k, _)| *k == key).map(|(_, v)| *v)) {
        return hit;
    }
    let v = track_ink_of(c);
    INKS.with(|m| {
        let mut m = m.borrow_mut();
        if m.len() >= 96 {
            m.clear();
        }
        m.push((key, v));
    });
    v
}

/// A track colour's least contrast against a light background.
pub const LIGHT_TRACK_CONTRAST: f32 = 3.2;

thread_local! {
    static INKS: std::cell::RefCell<Vec<((u64, [u32; 4]), Color)>> = const { std::cell::RefCell::new(Vec::new()) };
}

fn track_ink_of(c: Color) -> Color {
    use super::oklch::Oklch;
    let bg = hardest_background();
    let opaque = Color { a: 1.0, ..c };
    let (target, boost) = if is_dark() { (contrast(opaque, Palette::DARK.background).min(3.0), 1.0) } else { (LIGHT_TRACK_CONTRAST, 1.3) };
    if contrast(opaque, bg) >= target {
        return c;
    }
    let o = Oklch::of(opaque);
    let end = if luminance(bg) > 0.18 { 0.0 } else { 1.0 };
    let at = |t: f32| Oklch { l: o.l + (end - o.l) * t, c: o.c * boost, ..o }.clamped();
    let (mut lo, mut hi) = (0.0f32, 1.0f32);
    for _ in 0..14 {
        let m = (lo + hi) / 2.0;
        if contrast(at(m), bg) >= target { hi = m } else { lo = m }
    }
    Color { a: c.a, ..at(hi) }
}

/// A colour brightened for a flash or a lit moment: towards white in dark mode, towards a deeper
/// ink of itself in light mode (white would only wash it out on the paper).
pub fn flash(c: Color, t: f32) -> Color {
    if is_dark() { mix(c, Color::WHITE, t) } else { Color { a: c.a, ..mix(c, LIGHT_INK, t * 0.45) } }
}

/// A pale "vector display" ink made fit for paper: in light mode no lighter than mid-tone and
/// half again as saturated (as sRGB allows); kept in dark mode.
pub fn deepen(c: Color) -> Color {
    if is_dark() {
        return c;
    }
    let o = super::oklch::Oklch::of(c);
    Color { a: c.a, ..super::oklch::Oklch { l: o.l.min(0.52), c: o.c * 1.6, ..o }.clamped() }
}

/// The bright core of a glow: white in dark mode, the colour itself deepened in light mode.
pub fn glow_core(c: Color) -> Color {
    if is_dark() { Color::WHITE } else { mix(c, LIGHT_INK, 0.25) }
}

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
/// The graph paper's ink at `alpha` (0–255): a cool cyan-violet in dark mode, an indigo in light.
fn grid_ink(alpha: u8) -> Color {
    with_alpha(by_mode(Color::from_rgb8(150, 180, 255), Color::from_rgb8(60, 70, 130)), alpha)
}

/// The brighter ink of bars and octaves.
fn grid_ink_strong(alpha: u8) -> Color {
    with_alpha(by_mode(Color::from_rgb8(170, 196, 255), Color::from_rgb8(50, 60, 120)), alpha)
}

pub fn grid_step() -> Color {
    grid_ink(26)
}
pub fn grid_beat() -> Color {
    grid_ink(52)
}
pub fn grid_bar() -> Color {
    grid_ink_strong(120)
}
pub fn grid_row() -> Color {
    grid_ink(22)
}
pub fn grid_octave() -> Color {
    grid_ink_strong(80)
}
/// Pitch rows in the scale, and the root's: a faint tint of the same ink.
pub fn scale_lane() -> Color {
    grid_ink(9)
}
pub fn root_lane() -> Color {
    with_alpha(by_mode(Color::from_rgb8(160, 170, 255), Color::from_rgb8(70, 60, 150)), 20)
}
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
pub fn canvas_root() -> Color {
    with_alpha(by_mode(Color::from_rgb8(150, 196, 255), Color::from_rgb8(40, 80, 150)), 64)
}
pub fn canvas_fifth() -> Color {
    grid_ink(28)
}
pub fn canvas_hover() -> Color {
    ink(46)
}
/// The grid's line width: half a point, one physical pixel on a 2× screen.
pub const HAIR: f32 = 0.5;
/// The main channel's colour in the mixer: a cold white.
pub fn main_channel() -> Color {
    by_mode(rgba(214, 222, 255, 230), rgba(44, 46, 72, 230))
}
/// A mute's colour (a warm, quiet red-pink) and a solo's (a pale yellow).
pub fn mute() -> Color {
    by_mode(Color::from_rgb8(0xff, 0x8a, 0xa8), Color::from_rgb8(0xb8, 0x2e, 0x5c))
}
pub fn solo() -> Color {
    by_mode(Color::from_rgb8(0xf2, 0xe0, 0x8a), Color::from_rgb8(0x8a, 0x6a, 0x00))
}
/// A canvas note that sounds off the scale (the ring round its handle, see `ui::note_mark`): a
/// sea green, apart from the accent (selection, the sounding note), the mute and the solo.
pub fn accidental() -> Color {
    by_mode(Color::from_rgb8(0x5c, 0xe6, 0xb8), Color::from_rgb8(0x0a, 0x80, 0x5e))
}
/// A note's slide (its handles and its stretch of the curve, see `app::slides`): the accent; and
/// the warning tone where another note bends with it (the palette's amber).
pub fn slide() -> Color {
    accent()
}
pub fn slide_warn() -> Color {
    by_mode(Color::from_rgb8(0xff, 0xc4, 0x7a), Color::from_rgb8(0x9a, 0x5c, 0x00))
}
/// The spectrum's trace: a cold phosphor white (drawn faint, see `spectrum`).
pub fn spectrum() -> Color {
    by_mode(Color::from_rgb8(0xc8, 0xd4, 0xff), Color::from_rgb8(0x3a, 0x44, 0x80))
}
/// The heat ramp's stops, quiet to loud: out of the strips' ground through the palette's purple,
/// then magenta, red and orange to a pale yellow; on paper the other way in brightness, from the
/// paper through lilac and magenta to a deep red-purple.
pub fn heat_stops() -> [(f32, Color); 6] {
    [
        (0.0, over(grid_field(), background())),
        (0.2, by_mode(Color::from_rgb8(0x2c, 0x1a, 0x5e), Color::from_rgb8(0xc3, 0xb0, 0xd6))),
        (0.42, by_mode(Color::from_rgb8(0x7c, 0x2a, 0x96), Color::from_rgb8(0xb0, 0x74, 0xbe))),
        (0.62, by_mode(Color::from_rgb8(0xd4, 0x3a, 0x68), Color::from_rgb8(0xc0, 0x36, 0x7c))),
        (0.8, by_mode(Color::from_rgb8(0xf8, 0x84, 0x3c), Color::from_rgb8(0x9c, 0x16, 0x40))),
        (1.0, by_mode(Color::from_rgb8(0xff, 0xf2, 0xb8), Color::from_rgb8(0x44, 0x06, 0x30))),
    ]
}

/// A level's colour (0 silence, 1 the loudest) on the heat ramp.
pub fn heat(v: f32) -> Color {
    let stops = heat_stops();
    let i = stops.iter().rposition(|s| v >= s.0).unwrap_or(0).min(stops.len() - 2);
    let (a, b) = (stops[i], stops[i + 1]);
    mix(a.1, b.1, (v - a.0) / (b.0 - a.0))
}
/// Engine errors.
pub fn error() -> Color {
    by_mode(Color::from_rgb8(0xff, 0xb4, 0xd2), Color::from_rgb8(0xa8, 0x22, 0x58))
}

/// The scrollbar under the editors: its strip's height, the thumb's thickness (thicker while
/// hovered or dragged) and colours.
pub const SCROLLBAR_H: f32 = 12.0;
pub const THUMB_H: f32 = 4.0;
pub const THUMB_H_HOT: f32 = 6.0;
pub fn thumb() -> Color {
    ink(40)
}
pub fn thumb_hot() -> Color {
    ink(80)
}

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
/// The macOS title bar's height: the content runs under it (transparent), its traffic lights
/// in its left end.
pub const TRAFFIC_LIGHTS_H: f32 = 28.0;
/// How far down the window's own controls reach: on macOS the title bar's; elsewhere the system
/// draws its title bar above the content and nothing overlaps.
pub const TITLEBAR_CLEAR: f32 = if cfg!(target_os = "macos") { TRAFFIC_LIGHTS_H } else { 0.0 };
/// The toolbar row's top: its play button (at its compact size; the full one's metal within a
/// point or two) starts `OUTER` from the window's top, as the rail does from its left, windowed
/// or full screen, on every system; the left end too (the traffic lights, windowed on macOS,
/// end above its controls).
pub const TOOLBAR_TOP: f32 = OUTER - (TOOLBAR_H - 42.0) / 2.0;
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
/// A folded automation strip's row under a drum track (see `app::auto_strip`).
pub const STRIP_FOLD_H: f32 = 15.0;
/// From the bottom of the editors (the drums, always the last lane) to the window's bottom
/// edge: so far that the drums' automation chevron (in the folded strip's row, the last) is level
/// with the corner's horizontal zoom slider. The scrollbar is in it, reaching into the outer
/// margin; where the editors come near the corner its controls make way (see `app::zoom`).
pub const BOTTOM_SPACE: f32 = OUTER + (ZOOM_ROW_H - STRIP_FOLD_H) / 2.0;
const _: () = assert!(BOTTOM_SPACE - SCROLLBAR_H >= 8.0);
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

// ---- typography ----------------------------------------------------------------------------
//
// The typography trial (see `ui::fonts`): the typeface per role, the base weight, the text size's
// scale and the shaping, installed like the palette (a thread-local the app sets from its prefs;
// [`install_type`] moves the generation on, so cached drawings and laid-out text are redone).
// Every text size goes through [`sz`] (widgets through [`Typeset::type_size`]); layout metrics
// do not: a larger text may overflow its row, as the trial means to show.

/// The typography in use (the prefs' values, a typeface that is not installed as the system's).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Type {
    pub face: crate::model::typography::Face,
    pub weight: crate::model::typography::Weight,
    pub scale: f32,
}

impl Type {
    /// The default as it draws without the trial fonts.
    pub const PLAIN: Type = Type {
        face: crate::model::typography::Face::System,
        weight: crate::model::typography::Weight::Regular,
        scale: crate::model::typography::BASE,
    };

    /// What `t` draws as when `installed` holds the trial fonts it has.
    pub fn of(t: crate::model::typography::Typography, installed: super::fonts::Installed) -> Type {
        let t = t.clamped();
        let face = if installed.has(t.face) { t.face } else { crate::model::typography::Face::System };
        Type { face, weight: t.weight, scale: t.scale() }
    }

    fn font(&self, role: super::fonts::Role) -> Font {
        super::fonts::font(self.face, role, self.weight)
    }
}

thread_local! {
    static TYPE: Cell<Type> = const { Cell::new(Type::PLAIN) };
    static PAGE: Cell<f32> = const { Cell::new(1.0) };
}

/// Builds with `f` a page whose every text is `k` times as large as elsewhere: [`sz`] has it
/// while `f` runs (what a page builds later, in a `responsive`, needs it again there).
pub fn page_text<R>(k: f32, f: impl FnOnce() -> R) -> R {
    let old = PAGE.with(|p| p.replace(k));
    let r = f();
    PAGE.with(|p| p.set(old));
    r
}

/// The typography installed now ([`Type::PLAIN`] until one is).
pub fn typography() -> Type {
    TYPE.with(Cell::get)
}

/// Makes `t` (with the trial fonts installed: see `ui::fonts`) the typography everything draws
/// in; true if it changed (then the generation moves on: cached drawings are redrawn).
pub fn install_type(t: crate::model::typography::Typography) -> bool {
    let t = Type::of(t, super::fonts::installed());
    if typography() == t {
        return false;
    }
    TYPE.with(|c| c.set(t));
    invalidate();
    true
}

/// A text size: `px` at the typography's scale (and the page's: see [`page_text`]).
pub fn sz(px: f32) -> f32 {
    (px * typography().scale * PAGE.with(Cell::get)).clamp(1.0, 512.0)
}

/// How wide `s` is drawn on one line at `px` (at the typography's scale) in `font`: measured, and
/// remembered. For laying out by what words take before they are drawn.
pub fn text_w_in(s: &str, px: f32, font: Font) -> f32 {
    use iced::advanced::text::{Paragraph as _, Text};
    type Widths = std::collections::HashMap<(String, u32, Font), f32>;
    thread_local! {
        static WIDTHS: std::cell::RefCell<Widths> = std::cell::RefCell::default();
    }
    let size = sz(px);
    let key = (s.to_string(), size.to_bits(), font);
    if let Some(w) = WIDTHS.with(|m| m.borrow().get(&key).copied()) {
        return w;
    }
    let w = iced::advanced::graphics::text::Paragraph::with_text(Text {
        content: s,
        bounds: iced::Size::INFINITE,
        size: size.into(),
        line_height: iced::widget::text::LineHeight::default(),
        font,
        align_x: iced::widget::text::Alignment::Default,
        align_y: iced::alignment::Vertical::Top,
        shaping: shaping(),
        wrapping: iced::widget::text::Wrapping::None,
    })
    .min_bounds()
    .width;
    WIDTHS.with(|m| {
        let mut m = m.borrow_mut();
        if m.len() > 4000 {
            m.clear();
        }
        m.insert(key, w);
    });
    w
}

/// [`text_w_in`] in the labels' font.
pub fn text_w(s: &str, px: f32) -> f32 {
    text_w_in(s, px, body())
}

/// Labels' font (and everything's that names no other): the system's by default.
pub fn body() -> Font {
    typography().font(super::fonts::Role::Label)
}

/// Labels' font in the weights of `ui::fonts::WANTED` its typeface really has.
pub fn weights() -> Vec<Font> {
    use super::fonts::{Family, Role, WANTED, family_of, system_fonts};
    let f = body();
    let family = family_of(typography().face, Role::Label);
    if family == Family::System {
        return system_fonts().iter().filter(|f| WANTED.contains(&f.weight)).copied().collect();
    }
    WANTED.into_iter().filter(|w| family.weights().contains(w)).map(|weight| Font { weight, ..f }).collect()
}

/// Labels' font in `weight` (none, or one it does not have: their own).
pub fn weighted(weight: Option<iced::font::Weight>) -> Font {
    weight.and_then(|w| weights().into_iter().find(|f| f.weight == w)).unwrap_or_else(body)
}

/// Values' and figures' font (light by default).
pub fn light() -> Font {
    typography().font(super::fonts::Role::Value)
}

/// Names' font (tracks, channels: semibold by default, the wordmark's weight).
pub fn name() -> Font {
    typography().font(super::fonts::Role::Name)
}

/// Section captions' and titles' font (the labels' by default).
pub fn heading() -> Font {
    typography().font(super::fonts::Role::Heading)
}

/// How text is shaped: ASCII the basic way, unkerned; the rest fully (see `ui::fonts`).
pub fn shaping() -> iced::widget::text::Shaping {
    iced::widget::text::Shaping::Auto
}

/// A text widget's size at the typography's scale, in its font and shaping: what `.size(px)`
/// was before the typography trial (a later `.font(..)` still picks another role).
pub trait Typeset {
    fn type_size(self, px: impl Into<iced::Pixels>) -> Self;
}

impl<'a, Th, R> Typeset for iced::widget::Text<'a, Th, R>
where
    Th: iced::widget::text::Catalog,
    R: iced::advanced::text::Renderer<Font = Font>,
{
    fn type_size(self, px: impl Into<iced::Pixels>) -> Self {
        self.size(sz(px.into().0)).font(body()).shaping(shaping())
    }
}

impl<'a, M: Clone, Th, R> Typeset for iced::widget::TextInput<'a, M, Th, R>
where
    Th: text_input::Catalog,
    R: iced::advanced::text::Renderer<Font = Font>,
{
    fn type_size(self, px: impl Into<iced::Pixels>) -> Self {
        self.size(sz(px.into().0)).font(body())
    }
}

/// A text editor's: the size only (the pattern editor keeps its monospace).
impl<'a, H, M, Th, R> Typeset for iced::widget::TextEditor<'a, H, M, Th, R>
where
    H: iced::advanced::text::Highlighter,
    Th: iced::widget::text_editor::Catalog,
    R: iced::advanced::text::Renderer<Font = Font>,
{
    fn type_size(self, px: impl Into<iced::Pixels>) -> Self {
        self.size(sz(px.into().0))
    }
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
/// The id of a fold chevron's box (what the window's geometry tests measure).
pub const CHEVRON_ID: &str = "track.chevron";

/// A track header's fold chevron, `folded` or open, in its box ([`CHEVRON_ID`]).
pub fn fold_chevron<'a, M: 'a>(folded: bool) -> iced::Element<'a, M> {
    use crate::ui::icons::{Icon, icon};
    iced::widget::container(icon(if folded { Icon::ChevronRight } else { Icon::ChevronDown }, CHEVRON, text_dim())).id(iced::advanced::widget::Id::new(CHEVRON_ID)).into()
}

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
    Theme::custom(
        "tangents",
        theme::Palette { background: background(), text: text(), primary: accent(), success: accent(), warning: error(), danger: error() },
    )
}

/// Window clear colour and default text colour.
pub fn base(_theme: &Theme) -> theme::Style {
    theme::Style { background_color: background(), text_color: text() }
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
        button::Status::Disabled => plain(None, fade(text_dim(), crate::ui::controls::DISABLED), None, 999.0),
        button::Status::Pressed => plain(Some(surface_3()), text(), None, 999.0),
        _ if on => plain(Some(surface_2()), text(), Some(line_strong()), 999.0),
        button::Status::Hovered => plain(Some(surface_2()), text(), None, 999.0),
        button::Status::Active => plain(None, text_dim(), None, 999.0),
    }
}

/// A whole header that is pressed: nothing of its own drawn.
pub fn bare(_theme: &Theme, _status: button::Status) -> button::Style {
    plain(None, text_dim(), None, 0.0)
}

/// A tool in the rail: lit with the accent when chosen.
pub fn tool_button(on: bool) -> impl Fn(&Theme, button::Status) -> button::Style {
    move |_, status| {
        if on {
            plain(Some(accent_wash(0.28)), text(), Some(fade(accent(), 0.55)), 999.0)
        } else if hot(status) {
            plain(Some(surface_2()), text(), None, 999.0)
        } else {
            plain(None, text_dim(), None, 999.0)
        }
    }
}

/// A round button on the tool rail's own ground (the toolbar's "to the start"): the rail's
/// translucent fill and hairline edge, a small soft shadow; a little lifted under the pointer.
pub fn rail_round(_theme: &Theme, status: button::Status) -> button::Style {
    let ground = panel_fill();
    let lift = |c: Color| Color { a: ground.a, ..over(c, Color { a: 1.0, ..ground }) };
    let fill = match status {
        button::Status::Hovered => lift(surface()),
        button::Status::Pressed => lift(surface_2()),
        _ => ground,
    };
    let edge = if hot(status) { line_strong() } else { panel_edge() };
    button::Style {
        background: Some(Background::Color(fill)),
        text_color: text(),
        border: border(edge, 1.0, 999.0),
        shadow: Shadow { color: panel_shadow(), offset: Vector::new(0.0, 1.5), blur_radius: 5.0 },
        snap: true,
    }
}

/// [`rail_round`] lying flat: no shadow (the toolbar's transport rounds).
pub fn flat_round(theme: &Theme, status: button::Status) -> button::Style {
    button::Style { shadow: Shadow::default(), ..rail_round(theme, status) }
}

/// A quiet text trigger (dropdowns, tempo, the project name): `.tg-dd`.
pub fn trigger(open: bool) -> impl Fn(&Theme, button::Status) -> button::Style {
    move |_, status| {
        if open {
            plain(Some(surface_2()), text(), Some(line_strong()), RADIUS_SM)
        } else if hot(status) {
            plain(Some(surface()), text(), None, RADIUS_SM)
        } else if matches!(status, button::Status::Disabled) {
            plain(None, fade(text(), crate::ui::controls::DISABLED), None, RADIUS_SM)
        } else {
            plain(None, text(), None, RADIUS_SM)
        }
    }
}

/// A button that is a picture, on the secondary background inside a hairline; `on`: what it shows is
/// out.
pub fn picture_button(on: bool) -> impl Fn(&Theme, button::Status) -> button::Style {
    move |_, status| {
        let edge = if hot(status) { line_strong() } else { line() };
        plain(Some(if on || hot(status) { surface() } else { secondary_bg() }), text(), Some(edge), RADIUS_SM + 2.0)
    }
}

/// A row in a popover list (`.tg-menu-item`); `selected` in the accent.
pub fn menu_item(selected: bool) -> impl Fn(&Theme, button::Status) -> button::Style {
    move |_, status| {
        let text = if selected {
            accent()
        } else if hot(status) {
            text()
        } else {
            text_dim()
        };
        plain(hot(status).then_some(surface_2()), text, None, RADIUS_SM)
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
pub fn rec() -> Color {
    under_veil(by_mode(Color::from_rgb8(0xff, 0x8a, 0x94), Color::from_rgb8(0xc0, 0x2a, 0x3c)))
}

/// The session record button's dot: the saturated signal red of a tape deck's record lamp.
pub fn rec_lamp() -> Color {
    under_veil(Color::from_rgb8(0xf2, 0x2a, 0x1f))
}

/// The wash under a chosen chord block lit in `tint` (its root's note colour) at `glow`.
pub fn chord_wash(tint: Color, glow: f32) -> Color {
    fade(tint, if is_dark() { 0.32 * glow } else { 0.24 * glow })
}

/// The corner radius of the chord and part row's blocks: blocky, not pills.
pub const BLOCK_RADIUS: f32 = 3.0;

/// A block of the row of chords and parts over the editors (see `app::sections`): a rectangle
/// washed in `tint` (a chord's root colour by note, else the accent), quiet when not chosen,
/// lit, framed and glowing when it is (`glow` its strength: the pulse of a chord waiting for
/// its beat or bar).
pub fn chord_block(on: bool, glow: f32, tint: Option<Color>) -> impl Fn(&Theme, button::Status) -> button::Style {
    move |_, status| {
        let c = tint.unwrap_or_else(accent);
        let dark = is_dark();
        let (wash, edge, ink) = if on {
            (chord_wash(c, glow), 0.9 * glow, text())
        } else if hot(status) {
            (fade(c, if dark { 0.17 } else { 0.13 }), 0.5, text())
        } else {
            (fade(c, if dark { 0.075 } else { 0.06 }), 0.24, text_dim())
        };
        let mut s = plain(Some(wash), ink, Some(fade(c, edge)), BLOCK_RADIUS);
        if on {
            s.shadow = Shadow { color: fade(c, 0.45 * glow * self::glow()), offset: Vector::ZERO, blur_radius: 8.0 };
        }
        s
    }
}

/// A structure's block beside the parts': the edge alone, no wash.
pub fn structure_block(on: bool, glow: f32) -> impl Fn(&Theme, button::Status) -> button::Style {
    move |_, status| {
        let edge = if on { fade(text(), 0.8 * glow) } else { line_strong() };
        let ground = (on || hot(status)).then(|| ink(10));
        plain(ground, text_dim(), Some(edge), BLOCK_RADIUS)
    }
}

/// A chord block's colour bar from `inks` (the root's colour, then its other tones' in stack
/// order), at `alpha`: its first half the root's colour alone, its second a gradient through the
/// other tones, left to right (see [`chord_bar_stops`]). One ink: a plain fill.
pub fn chord_bar(inks: &[Color], alpha: f32) -> Background {
    let stops = chord_bar_stops(inks);
    match stops.as_slice() {
        [] => Background::Color(Color::TRANSPARENT),
        [(_, c)] => Background::Color(fade(*c, alpha)),
        _ => {
            let g = stops.iter().fold(gradient::Linear::new(Radians(std::f32::consts::FRAC_PI_2)), |g, (o, c)| g.add_stop(*o, fade(*c, alpha)));
            Background::Gradient(g.into())
        }
    }
}

/// The colour bar's stops (offset, colour) for `inks`: the root at 0 and ½, then the other
/// tones from just past ½ to 1, evenly (one other tone: from just past ½ to 1 alone); one ink: one
/// stop. Eight at most (a full 13th: the root twice and six more).
pub fn chord_bar_stops(inks: &[Color]) -> Vec<(f32, Color)> {
    let Some((root, rest)) = inks.split_first() else { return Vec::new() };
    let rest = &rest[..rest.len().min(6)];
    if rest.is_empty() {
        return vec![(0.0, *root)];
    }
    const EDGE: f32 = 0.505;
    let mut out = vec![(0.0, *root), (0.5, *root)];
    match rest {
        [one] => out.extend([(EDGE, *one), (1.0, *one)]),
        _ => {
            let k = (rest.len() - 1) as f32;
            out.extend(rest.iter().enumerate().map(|(j, c)| (EDGE + (1.0 - EDGE) * j as f32 / k, *c)));
        }
    }
    out
}

/// A plain fill of `c` (a block's colour bar, a part's progression segment).
pub fn fill(c: Color) -> impl Fn(&Theme) -> container::Style {
    move |_| container::Style { background: Some(Background::Color(c)), border: border(Color::TRANSPARENT, 0.0, 1.0), ..container::Style::default() }
}

/// A thin slider: a hairline rail lit up to the value, the shared ring for its handle.
pub fn thin_slider(_theme: &Theme, status: slider::Status) -> slider::Style {
    let hot = !matches!(status, slider::Status::Active);
    slider::Style {
        rail: slider::Rail {
            backgrounds: (Background::Color(fade(accent(), if hot { 0.9 } else { 0.7 })), Background::Color(line_strong())),
            width: 2.0,
            border: border(Color::TRANSPARENT, 0.0, 1.0),
        },
        handle: crate::ui::ring::handle(status),
    }
}

/// The zoom sliders: a hairline rail in quiet whites (a view, not a value), the shared ring.
pub fn zoom_slider(_theme: &Theme, status: slider::Status) -> slider::Style {
    let hot = !matches!(status, slider::Status::Active);
    slider::Style {
        rail: slider::Rail {
            backgrounds: (Background::Color(ink(if hot { 110 } else { 70 })), Background::Color(line_strong())),
            width: 2.0,
            border: border(Color::TRANSPARENT, 0.0, 1.0),
        },
        handle: crate::ui::ring::handle(status),
    }
}

/// A floating panel (synth pane, closed pane handle).
pub fn panel(_theme: &Theme) -> container::Style {
    floating(panel_fill(), RADIUS_PANEL)
}

/// A block set into a panel's right side on the panel's own ground (the chord panel's
/// transition block, on the matrix's).
pub fn matrix_inset(_theme: &Theme) -> container::Style {
    container::Style { background: Some(Background::Color(panel_fill())), border: border(line(), 1.0, RADIUS_SM + 2.0), ..container::Style::default() }
}

/// A floating panel's right side on the secondary background (see [`secondary_bg`]): inside the
/// panel's edge (the panel padded by its 1-point edge), its right corners following the panel's,
/// square on the left where it meets the panel's own ground: one full-height region.
pub fn secondary_side(_theme: &Theme) -> container::Style {
    let r = RADIUS_PANEL - 1.0;
    container::Style {
        background: Some(Background::Color(secondary_bg())),
        border: Border { radius: iced::border::Radius { top_left: 0.0, top_right: r, bottom_right: r, bottom_left: 0.0 }, ..Border::default() },
        ..container::Style::default()
    }
}

/// The right panel's upper part (see [`secondary_bg()`]): inside the panel's edge, its top corners
/// following the panel's, square where the inspected channel's line closes it.
pub fn mixer_lift(_theme: &Theme) -> container::Style {
    let r = RADIUS_PANEL - 1.0;
    container::Style {
        background: Some(Background::Color(secondary_bg())),
        border: Border { radius: iced::border::Radius { top_left: r, top_right: r, bottom_right: 0.0, bottom_left: 0.0 }, ..Border::default() },
        ..container::Style::default()
    }
}

fn floating(fill: Color, radius: f32) -> container::Style {
    container::Style {
        text_color: Some(text()),
        background: Some(Background::Color(fill)),
        border: border(panel_edge(), 1.0, radius),
        shadow: Shadow { color: panel_shadow(), offset: Vector::new(0.0, 5.0), blur_radius: 17.0 },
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
            shadow: Shadow { color: fade(color, 0.7 * glow()), offset: Vector::ZERO, blur_radius: 6.0 },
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
    floating(panel_fill(), 999.0)
}

/// The tool switcher's submenu strip: a floating pill as the rail, on the secondary ground.
pub fn secondary_strip(_theme: &Theme) -> container::Style {
    floating(secondary_ground(), 999.0)
}

/// The surface of what opens over the window: context menus, dropdowns, tooltips and their
/// panels, on the secondary ground (see [`secondary_ground`]).
pub fn popover(theme: &Theme) -> container::Style {
    container::Style { background: Some(Background::Color(secondary_ground())), ..dialog(theme) }
}

/// A dialog's surface (settings, setup, the loop dialog).
pub fn dialog(_theme: &Theme) -> container::Style {
    container::Style {
        text_color: Some(text()),
        background: Some(Background::Color(popover_fill())),
        border: border(panel_edge(), 1.0, RADIUS),
        shadow: Shadow { color: panel_shadow(), offset: Vector::new(0.0, 9.0), blur_radius: 24.0 },
        snap: true,
    }
}

/// A module card in the synth pane: barely there, a hairline grouping.
pub fn card(_theme: &Theme) -> container::Style {
    container::Style { background: Some(Background::Color(ink(6))), border: border(line(), 1.0, RADIUS), ..container::Style::default() }
}

/// A card on the secondary ground (the recording helper).
pub fn secondary_card(_theme: &Theme) -> container::Style {
    container::Style { background: Some(Background::Color(secondary_ground())), border: border(line_strong(), 1.0, RADIUS), ..container::Style::default() }
}

/// A nested panel's ([`secondary_well`]) padding at its sides.
pub const WELL_PAD: f32 = 10.0;

/// A nested panel on the secondary background (see [`secondary_bg`]; the drum track's chosen
/// sound's panel): its corners as a card's, the top ones square when a line across closes it
/// there (`lidded`: the pads' line, as the inspected channel's line closes [`mixer_lift`]).
pub fn secondary_well(lidded: bool) -> impl Fn(&Theme) -> container::Style {
    move |_| {
        let (top, foot) = (if lidded { 0.0 } else { RADIUS }, RADIUS);
        container::Style {
            background: Some(Background::Color(secondary_bg())),
            border: Border { radius: iced::border::Radius { top_left: top, top_right: top, bottom_right: foot, bottom_left: foot }, ..Border::default() },
            ..container::Style::default()
        }
    }
}

/// A card lit in the accent (a matrix row just made or asked for).
pub fn card_lit(_theme: &Theme) -> container::Style {
    container::Style { background: Some(Background::Color(ink(9))), border: border(fade(accent(), 0.7), 1.0, RADIUS), ..container::Style::default() }
}

/// The status toast.
pub fn toast(_theme: &Theme) -> container::Style {
    container::Style {
        text_color: Some(error()),
        background: Some(Background::Color(popover_fill())),
        border: border(fade(error(), 0.4), 1.0, 999.0),
        ..container::Style::default()
    }
}

/// How tall a one-line field set in `px` (at the typography's scale) with `pad_y` above and below
/// is: its text's line (iced's 1.3) and its padding.
pub fn field_h(px: f32, pad_y: f32) -> f32 {
    px * 1.3 + 2.0 * pad_y
}

/// Every one-line text field, `h` tall ([`field_h`]): no box and no fill, a hairline along its
/// foot, stronger under the pointer, the accent while it has the focus. (A field's style has one
/// border all round, so the line is a hard step in its ground: hence the height.) Built with
/// [`Ruled::ruled`], which keeps the height and the field's size and padding together.
pub fn field(h: f32) -> impl Fn(&Theme, text_input::Status) -> text_input::Style {
    move |_, status| {
        let line = match status {
            text_input::Status::Focused { .. } => accent(),
            text_input::Status::Hovered => line_tabs(),
            text_input::Status::Active => line_strong(),
            text_input::Status::Disabled => line(),
        };
        text_input::Style {
            background: Background::Gradient(iced::Gradient::Linear(step_down(1.0 - 1.0 / h.max(2.0), Color { a: 0.0, ..line }, line))),
            border: border(Color::TRANSPARENT, 0.0, 0.0),
            icon: text_dim(),
            placeholder: text_faint(),
            value: text(),
            selection: fade(accent(), 0.45),
        }
    }
}

/// A ground of two flat colours, `top` above `at` (0 … 1 of its height) and `bottom` below.
pub fn step_down(at: f32, top: Color, bottom: Color) -> iced::gradient::Linear {
    // (iced's gradient runs downwards at π. The step is a fiftieth of a line at most: hard.)
    iced::gradient::Linear::new(iced::Radians(std::f32::consts::PI))
        .add_stop(0.0, top)
        .add_stop(at - 0.001, top)
        .add_stop(at + 0.001, bottom)
        .add_stop(1.0, bottom)
}

/// A one-line text field in the app's one look (see [`field`]).
pub trait Ruled {
    /// Set in `px` at the typography's scale, padded `[above and below, left and right]`.
    fn ruled(self, px: f32, pad: [f32; 2]) -> Self;
}

impl<M: Clone> Ruled for iced::widget::TextInput<'_, M> {
    fn ruled(self, px: f32, pad: [f32; 2]) -> Self {
        self.type_size(px).padding(pad).style(field(field_h(sz(px), pad[0])))
    }
}

/// A multi-line text box (the project's notes), as a field: quiet until focused.
pub fn editor(_theme: &Theme, status: iced::widget::text_editor::Status) -> iced::widget::text_editor::Style {
    let edge = if matches!(status, iced::widget::text_editor::Status::Focused { .. }) { accent() } else { line() };
    iced::widget::text_editor::Style {
        background: Background::Color(surface_2()),
        border: border(edge, 1.0, RADIUS_SM),
        placeholder: text_faint(),
        value: text(),
        selection: fade(accent(), 0.45),
    }
}

// ---- scrollbars --------------------------------------------------------------------------------

/// One scrollbar look for every scrollable (iOS-like): no track, a thin rounded thumb floating
/// over the scrollable's right (or bottom) edge, taking no layout width. It shows while the
/// pointer is over a scrollable that was just scrolled ([`set_scroll_glow`], fading out), and
/// whenever the pointer is near its edge or the thumb is held (then thicker).
///
/// The rail: the band along the edge that counts as "near" (and takes a press).
pub const SCROLL_RAIL: f32 = 7.0;
/// The thumb's thickness when near or held; at rest [`SCROLL_THIN`].
pub const SCROLL_THUMB: f32 = 5.0;
pub const SCROLL_THIN: f32 = 3.0;
/// The rail's inset from the edge.
pub const SCROLL_MARGIN: f32 = 1.0;
/// The room a list leaves on its right for the thumb to float over (its words clear of it).
pub const SCROLL_GUTTER: f32 = 8.0;

thread_local! {
    /// How visible a just-scrolled scrollable's thumb is (0–1), set by the app before it draws.
    static SCROLL_GLOW: Cell<f32> = const { Cell::new(0.0) };
    /// The last scroll came from the margin right of the panel (see [`inspector_scroller`]).
    static SCROLL_PINNED: Cell<bool> = const { Cell::new(false) };
}

/// Sets whether the inspector's thumb shows its fade though the pointer is not over it (the
/// last turn came from the margin right of the panel).
pub fn set_scroll_pinned(on: bool) {
    SCROLL_PINNED.with(|c| c.set(on));
}

/// Sets how visible a just-scrolled thumb is (1 while scrolling, fading to 0 after).
pub fn set_scroll_glow(a: f32) {
    SCROLL_GLOW.with(|c| c.set(a.clamp(0.0, 1.0)));
}

/// So, as last set.
pub fn scroll_glow() -> f32 {
    SCROLL_GLOW.with(Cell::get)
}

/// The shared scrollbar's geometry.
pub fn scrollbar() -> scrollable::Scrollbar {
    scrollable::Scrollbar::new().width(SCROLL_RAIL).scroller_width(SCROLL_THUMB).margin(SCROLL_MARGIN)
}

/// A vertical scrollable in the shared look.
pub fn scroll<'a, M: 'a>(content: impl Into<iced::Element<'a, M>>) -> scrollable::Scrollable<'a, M> {
    scrollable(content).direction(scrollable::Direction::Vertical(scrollbar())).style(scroller)
}

/// A horizontal one.
pub fn scroll_x<'a, M: 'a>(content: impl Into<iced::Element<'a, M>>) -> scrollable::Scrollable<'a, M> {
    scrollable(content).direction(scrollable::Direction::Horizontal(scrollbar())).style(scroller)
}

/// How the thumb shows: hidden, thin at `alpha`, or thick (near or held).
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Thumb {
    Hidden,
    Thin(f32),
    Thick,
}

/// The thumb for a scrollbar: `near` the pointer is over its rail, `held` it is dragged, `over`
/// the pointer is over the scrollable; `glow` from [`set_scroll_glow`].
pub fn scroll_thumb(over: bool, near: bool, held: bool, glow: f32) -> Thumb {
    if held || near {
        Thumb::Thick
    } else if over && glow > 0.0 {
        Thumb::Thin(glow)
    } else {
        Thumb::Hidden
    }
}

fn rail_for(t: Thumb) -> scrollable::Rail {
    // The thin thumb is the thick one less a clear border: the same bounds, narrower ink.
    let (fill, edge) = match t {
        Thumb::Hidden => (Color::TRANSPARENT, 0.0),
        Thumb::Thin(a) => (fade(ink(120), a), (SCROLL_THUMB - SCROLL_THIN) / 2.0),
        Thumb::Thick => (ink(150), 0.0),
    };
    scrollable::Rail {
        background: None,
        border: Border::default(),
        scroller: scrollable::Scroller {
            background: Background::Color(fill),
            border: border(Color::TRANSPARENT, edge, SCROLL_THUMB / 2.0),
        },
    }
}

/// The inspector's scrollbar: the shared one, its thumb also showing (thin, fading) after a turn
/// in the margin right of the panel, the pointer not over it.
pub fn inspector_scroller(theme: &Theme, status: scrollable::Status) -> scrollable::Style {
    let mut s = scroller(theme, status);
    if matches!(status, scrollable::Status::Active { .. }) && SCROLL_PINNED.with(Cell::get) {
        s.vertical_rail = rail_for(scroll_thumb(true, false, false, scroll_glow()));
    }
    s
}

/// The shared scrollbars' style (see [`scroll`]).
pub fn scroller(_theme: &Theme, status: scrollable::Status) -> scrollable::Style {
    use scrollable::Status as S;
    let glow = scroll_glow();
    let (x, y) = match status {
        S::Active { .. } => (Thumb::Hidden, Thumb::Hidden),
        S::Hovered { is_horizontal_scrollbar_hovered: h, is_vertical_scrollbar_hovered: v, .. } => {
            (scroll_thumb(true, h, false, glow), scroll_thumb(true, v, false, glow))
        }
        S::Dragged { is_horizontal_scrollbar_dragged: h, is_vertical_scrollbar_dragged: v, .. } => {
            (scroll_thumb(true, false, h, glow), scroll_thumb(true, false, v, glow))
        }
    };
    scrollable::Style {
        container: container::Style::default(),
        vertical_rail: rail_for(y),
        horizontal_rail: rail_for(x),
        gap: None,
        auto_scroll: scrollable::AutoScroll {
            background: Background::Color(popover_fill()),
            border: Border::default(),
            shadow: Shadow::default(),
            icon: text(),
        },
    }
}

#[cfg(test)]
mod tests {
    use iced::Color;

    /// The heat ramp goes from the ground to its hot colour, brighter all the way in the dark and
    /// darker all the way on paper.
    #[test]
    fn the_heat_ramp_runs_evenly_from_the_ground_to_the_hot_colour_in_both_modes() {
        use super::*;
        let of = |p| {
            scoped(p, || {
                let c: Vec<Color> = (0..=255).map(|i| heat(i as f32 / 255.0)).collect();
                assert_eq!((bytes(c[0]), bytes(c[255])), (bytes(crate::ui::note_colour::ground()), bytes(heat_stops()[5].1)));
                c
            })
        };
        let (dark, light) = (of(Palette::DARK), of(Palette::LIGHT));
        assert!(dark.windows(2).all(|w| luminance(w[1]) > luminance(w[0])), "brighter with every step");
        assert!(light.windows(2).all(|w| luminance(w[1]) < luminance(w[0])), "darker with every step");
        assert!(dark.iter().zip(&light).all(|(d, l)| d != l), "each mode its own");
    }

    /// Every one-line field: no box, no fill, a hairline of one point along its foot, the accent
    /// with the focus.
    #[test]
    fn a_text_field_is_a_line_along_its_foot_and_nothing_else() {
        use super::*;
        use iced::widget::text_input::Status;
        for h in [field_h(CAPTION, 0.0), field_h(TEXT_SM, 6.0), field_h(19.0, 8.0)] {
            let of = |status| {
                let s = field(h)(&Theme::Dark, status);
                assert_eq!((s.border.width, s.border.color.a), (0.0, 0.0), "no box");
                assert_eq!(s.placeholder, text_faint());
                let Background::Gradient(iced::Gradient::Linear(g)) = s.background else { panic!("a line in the ground") };
                let stops: Vec<_> = g.stops.iter().flatten().copied().collect();
                assert!(stops[0].color.a == 0.0 && stops[1].color.a == 0.0, "no fill");
                let at = f32::midpoint(stops[1].offset, stops[2].offset);
                assert!(((1.0 - at) * h - 1.0).abs() < 0.01, "one point high: {}", (1.0 - at) * h);
                stops[3].color
            };
            assert_eq!(of(Status::Focused { is_hovered: false }), accent());
            assert_eq!(of(Status::Active), line_strong());
            assert!(of(Status::Hovered).a > of(Status::Active).a && of(Status::Disabled).a < of(Status::Active).a);
        }
    }

    /// No field in the app has a look of its own: each is built `.ruled(..)` or styled by
    /// [`field`].
    #[test]
    fn every_text_field_in_the_app_takes_the_shared_look() {
        fn walk(dir: &std::path::Path, out: &mut Vec<std::path::PathBuf>) {
            for e in std::fs::read_dir(dir).unwrap().flatten() {
                let p = e.path();
                if p.is_dir() {
                    walk(&p, out);
                } else if p.extension().is_some_and(|x| x == "rs") {
                    out.push(p);
                }
            }
        }
        let src = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
        let mut files = Vec::new();
        for d in ["app", "ui"] {
            walk(&src.join(d), &mut files);
        }
        let mut seen = 0;
        for f in files {
            let s = std::fs::read_to_string(&f).unwrap();
            for (i, _) in s.match_indices("text_input(") {
                let before = &s[..i];
                // (A field built, not an operation's method nor this test's own words.)
                if before.ends_with("fn ") || before.ends_with('"') {
                    continue;
                }
                let near: String = s[i..].chars().take(700).collect();
                assert!(near.contains(".ruled(") || near.contains("theme::field("), "{}: a field without the shared look", f.display());
                seen += 1;
            }
        }
        assert!(seen >= 25, "{seen} fields found");
    }

    #[test]
    fn every_secondary_ground_follows_the_themes_secondary_background() {
        use super::*;
        let bg = |s: container::Style| match s.background {
            Some(Background::Color(c)) => c,
            _ => Color::TRANSPARENT,
        };
        let t = Theme::Dark;
        for base in [Palette::DARK, Palette::LIGHT] {
            install(base);
            let before = [bg(secondary_side(&t)), bg(secondary_strip(&t)), bg(secondary_card(&t)), pad_face(false)[0], secondary_ground()];
            // The chord and key panels' sides, the tool submenu strip, the recording helper's
            // card, the xy pads' face: all of them move with the one colour.
            install(Palette { secondary: Color::from_rgb8(40, 90, 70), ..base });
            let after = [bg(secondary_side(&t)), bg(secondary_strip(&t)), bg(secondary_card(&t)), pad_face(false)[0], secondary_ground()];
            for (i, (a, b)) in before.iter().zip(&after).enumerate() {
                assert_ne!(a, b, "{i}: follows the secondary background");
            }
            assert_eq!(after[0], secondary_bg(), "the panels' sides are its wash");
            assert_eq!(after[3], secondary_bg(), "the pads' face too");
            assert_eq!(after[1], secondary_ground(), "the strip its opaque ground");
        }
        install(Palette::DARK);
    }

    #[test]
    fn the_pads_helper_words_read_at_three_to_one_on_the_pads_face_in_both_modes() {
        use super::*;
        for base in [Palette::DARK, Palette::LIGHT] {
            install(base);
            // The pad's face as it shows: the panel over the window's ground, then the face.
            let mut ground = over(panel_fill(), background());
            for c in pad_face(false) {
                ground = over(c, ground);
            }
            let r = contrast(over(pad_helper(), ground), ground);
            assert!((3.0..4.0).contains(&r), "{:?}: the helper words at {r}", base.mode);
            // Quieter than the captions it replaces on the pads.
            assert!(pad_helper().a < text_faint().a, "{:?}", base.mode);
        }
        install(Palette::DARK);
    }

    #[test]
    fn a_faint_mark_reaches_its_contrast_in_a_dark_ink_and_a_light_one() {
        use super::{SIGNATURE, background, contrast, faint, mix};
        let violet = Color::from_rgb8(0xe6, 0xd4, 0xff);
        // The old fixed alpha: fine in the violet, all but gone in the dark red.
        let old = |ink: Color| contrast(mix(background(), ink, 0.35), background());
        assert!(old(violet) > 2.0 && old(SIGNATURE) < 1.6, "{} {}", old(violet), old(SIGNATURE));
        for ink in [violet, SIGNATURE, Color::from_rgb8(0x20, 0x10, 0x60)] {
            let c = faint(ink, background(), 2.2);
            let r = contrast(c, background());
            assert!((2.2..2.3).contains(&r), "{ink:?}: {r}");
            assert_eq!(c.a, 1.0);
        }
        // A light ink is only faded towards the background: its hue stays (more red than blue).
        let red = faint(SIGNATURE, background(), 2.2);
        assert!(red.r > red.g * 1.5 && red.r > red.b * 1.3, "{red:?}");
        // An ink that can already be read at once is used as little as reaches the ratio.
        assert!(faint(violet, background(), 1.2).r < 0.2);
    }

    #[test]
    fn the_dark_defaults_are_the_old_constants() {
        use super::*;
        assert_eq!(current(), Palette::DARK, "a fresh thread draws in the dark default");
        let rgba8 = |r: u8, g: u8, b: u8, a: u8| Color::from_rgba8(r, g, b, a as f32 / 255.0);
        assert_eq!(background(), Color::from_rgb8(0x02, 0x02, 0x09));
        assert_eq!(text(), Color::WHITE);
        assert_eq!(text_dim(), rgba8(255, 255, 255, 166));
        assert_eq!(text_faint(), rgba8(255, 255, 255, 112));
        assert_eq!(surface_2(), rgba8(255, 255, 255, 23));
        assert_eq!(line_strong(), rgba8(255, 255, 255, 41));
        assert_eq!(panel_fill(), rgba8(14, 11, 32, 188));
        assert_eq!(secondary_bg(), rgba8(82, 79, 128, 51));
        assert_eq!(popover_fill(), rgba8(18, 14, 40, 255));
        assert_eq!(panel_edge(), rgba8(196, 204, 255, 30));
        assert_eq!(panel_shadow(), rgba8(0, 0, 4, 85));
        assert_eq!(accent(), Color::from_rgb8(0xc9, 0xa2, 0xff));
        assert_eq!(grid_bar(), rgba8(170, 196, 255, 120));
        assert_eq!(grid_step(), rgba8(150, 180, 255, 26));
        assert_eq!(root_lane(), rgba8(160, 170, 255, 20));
        assert_eq!(canvas_root(), rgba8(150, 196, 255, 64));
        assert_eq!(main_channel(), rgba8(214, 222, 255, 230));
        assert_eq!(error(), Color::from_rgb8(0xff, 0xb4, 0xd2));
        assert_eq!(rec(), Color::from_rgb8(0xff, 0x8a, 0x94));
        assert_eq!(black_key(200), rgba8(10, 4, 24, 200));
        assert_eq!(shade(30), rgba8(0, 0, 0, 30));
        assert_eq!(muted_row(), rgba8(255, 158, 214, 46));
        assert_eq!(scrim(), Color { a: 0.55, ..Color::BLACK });
        assert_eq!(glow(), 1.0);
        assert_eq!(track_ink(SIGNATURE), SIGNATURE);
        assert_eq!(Palette::from_prefs(&crate::model::theme::ThemePrefs::default()), Palette::DARK);
    }

    #[test]
    fn text_reads_on_each_modes_default_backgrounds() {
        use super::*;
        for p in [Palette::DARK, Palette::LIGHT] {
            install(p);
            let bg = background();
            // The grounds text sits on: the background, a panel over it, the mixer's wash over
            // that, a popover.
            let panel = over(panel_fill(), bg);
            assert_eq!(popover(&Theme::Dark).background, Some(Background::Color(over(secondary_bg(), panel))), "menus and tooltips");
            for (name, ground) in [("background", bg), ("panel", panel), ("mixer", over(secondary_bg(), panel)), ("popover", popover_fill()), ("menu", secondary_ground())] {
                let primary = contrast(over(text(), ground), ground);
                let dim = contrast(over(text_dim(), ground), ground);
                let faint = contrast(over(text_faint(), ground), ground);
                assert!(primary >= 7.0, "{:?} {name}: primary {primary}", p.mode);
                assert!(dim >= 4.5, "{:?} {name}: dim {dim}", p.mode);
                assert!(faint >= 3.0, "{:?} {name}: faint {faint}", p.mode);
            }
            assert!(contrast(accent(), bg) >= 3.0, "{:?}: accent {}", p.mode, contrast(accent(), bg));
            assert!(contrast(on_accent(), accent()) >= 4.5, "{:?}: on accent", p.mode);
        }
        install(Palette::DARK);
    }

    /// The slide handles under a canvas note handle (and the slide's stretch) are the accent's.
    #[test]
    fn a_notes_slide_follows_the_accent_and_its_warning_does_not() {
        use super::*;
        for p in [Palette::DARK, Palette::LIGHT] {
            install(p);
            assert_eq!(slide(), p.accent);
            let warn = slide_warn();
            let own = Color::from_rgb8(0x9a, 0x2f, 0x7a);
            install(Palette { accent: own, ..p });
            assert_eq!((slide(), slide_warn()), (own, warn), "{:?}", p.mode);
        }
        install(Palette::DARK);
    }

    #[test]
    fn a_new_palette_moves_the_generation_and_light_mode_turns_the_ink() {
        use super::*;
        let g = generation();
        assert!(!install(Palette::DARK), "the same palette is no change");
        assert_eq!(generation(), g);
        assert!(install(Palette::LIGHT));
        assert_eq!(generation(), g + 1);
        assert!(luminance(text()) < 0.05 && luminance(background()) > 0.5);
        assert!(contrast(track_ink(AUDIO[8]), background()) >= 3.0, "a pale track colour darkened to read");
        let prefs = crate::model::theme::ThemePrefs {
            mode: crate::model::theme::Mode::Light,
            light: crate::model::theme::ModeColors { accent: Some("#205080".into()), ..Default::default() },
            ..Default::default()
        };
        let p = Palette::from_prefs(&prefs);
        assert_eq!(p.accent, Color::from_rgb8(0x20, 0x50, 0x80));
        assert_eq!(p.background, Palette::LIGHT.background);
        install(Palette::DARK);
        assert_eq!(generation(), g + 2);
    }
}
