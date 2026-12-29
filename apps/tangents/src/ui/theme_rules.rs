//! What the look & feel pickers may give: the rules a palette keeps so text always reads, and
//! the search that finds the allowed colour nearest to where the pointer is.
//!
//! The rules (WCAG contrast ratios, measured on the colours as drawn, translucent fills
//! composited over what is under them):
//! - main background: primary text ≥ 7:1, dim text ≥ 4.5:1, faint text ≥ 3:1 on it; chroma at
//!   most [`SURFACE_CHROMA`] (a ground, not a colour field);
//! - gradient colour (the main background's second, see `Palette::gradient`): the same text
//!   contrasts on it; chroma at most [`MIXER_CHROMA`] (what lies between the two reads as well);
//! - panel background: the same text contrasts on the panel as drawn over the background and on
//!   the popovers made of it; as drawn, its OKLCH lightness within [`PANEL_DL`] of the main
//!   background's (the panels float on it as one family, never as holes or blocks);
//! - secondary background (the mixer's ground, other panels' quieter sides): the same text
//!   contrasts on its wash as drawn (over the panel); within [`MIXER_DL`] of the main
//!   background's lightness; chroma at most [`MIXER_CHROMA`];
//! - accent: ≥ 3:1 against the main background, both its colours while it is a gradient (a mark
//!   that must be seen), and its on-accent
//!   text ≥ 4.5:1 on it.
//!
//! The picker never offers anything else: it searches its lightness × chroma field (one hue) for
//! the allowed colour nearest the pointer, after rounding to "#rrggbb" — what is kept is what
//! was checked. A palette from the prefs is [`repaired`] the same way (a background changed
//! under an accent moves the accent to the nearest that still reads).

use super::oklch::{Oklch, quantize};
use super::theme::{self, Palette};
use iced::Color;

pub const PRIMARY: f32 = 7.0;
pub const DIM: f32 = 4.5;
pub const FAINT: f32 = 3.0;
pub const ACCENT: f32 = 3.0;
pub const ON_ACCENT: f32 = 4.5;
/// How far, in OKLCH lightness, the panel and the mixer (as drawn) may sit from the background.
pub const PANEL_DL: f32 = 0.10;
pub const MIXER_DL: f32 = 0.16;
/// The most chroma the grounds may have, and the accent.
pub const SURFACE_CHROMA: f32 = 0.08;
pub const MIXER_CHROMA: f32 = 0.12;
pub const ACCENT_CHROMA: f32 = 0.32;

/// One of the colours a person may set.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Role {
    Background,
    Background2,
    Panel,
    Secondary,
    Accent,
}

impl Role {
    pub const ALL: [Role; 5] = [Role::Background, Role::Background2, Role::Panel, Role::Secondary, Role::Accent];

    pub fn label(self) -> &'static str {
        match self {
            Role::Background => "main background",
            Role::Background2 => "gradient colour",
            Role::Panel => "panel background",
            Role::Secondary => "secondary background",
            Role::Accent => "accent",
        }
    }

    pub fn get(self, p: &Palette) -> Color {
        match self {
            Role::Background => p.background,
            Role::Background2 => theme::scoped(*p, theme::second_background),
            Role::Panel => p.panel,
            Role::Secondary => p.secondary,
            Role::Accent => p.accent,
        }
    }

    /// Its colour when not set: the mode's default (the gradient's: a shade of the background).
    pub fn unset(self, p: &Palette) -> Color {
        if self == Role::Background2 {
            return self.get(&Palette { background2: None, ..*p });
        }
        self.get(&Palette::defaults(p.mode))
    }

    pub fn with(self, p: &Palette, c: Color) -> Palette {
        let mut p = *p;
        match self {
            Role::Background => p.background = c,
            Role::Background2 => p.background2 = Some(c),
            Role::Panel => p.panel = c,
            Role::Secondary => p.secondary = c,
            Role::Accent => p.accent = c,
        }
        p
    }

    /// The field's chroma axis runs from 0 to this.
    pub fn max_chroma(self) -> f32 {
        match self {
            Role::Background | Role::Panel => SURFACE_CHROMA,
            Role::Background2 | Role::Secondary => MIXER_CHROMA,
            Role::Accent => ACCENT_CHROMA,
        }
    }
}

/// Primary, dim and faint text all read on `ground` (opaque) in the palette in force.
fn text_reads(ground: Color) -> bool {
    let on = |ink: Color| theme::contrast(theme::over(ink, ground), ground);
    on(theme::text()) >= PRIMARY && on(theme::text_dim()) >= DIM && on(theme::text_faint()) >= FAINT
}

fn lightness(c: Color) -> f32 {
    Oklch::of(c).l
}

/// Whether `p`'s colour for `role` keeps its rules (see the module).
pub fn allows(p: &Palette, role: Role) -> bool {
    let own = role.get(p);
    if role != Role::Accent && Oklch::of(own).c > role.max_chroma() + 0.002 {
        return false;
    }
    theme::scoped(*p, || {
        let bg = theme::background();
        let panel = theme::over(theme::panel_fill(), bg);
        match role {
            Role::Background => text_reads(bg),
            Role::Background2 => text_reads(theme::second_background()),
            Role::Panel => text_reads(panel) && text_reads(theme::popover_fill()) && (lightness(panel) - lightness(bg)).abs() <= PANEL_DL,
            Role::Secondary => {
                let mixer = theme::over(theme::secondary_bg(), panel);
                text_reads(mixer) && (lightness(mixer) - lightness(bg)).abs() <= MIXER_DL
            }
            Role::Accent => {
                let a = theme::accent();
                theme::contrast(a, bg).min(theme::contrast(a, theme::hardest_background())) >= ACCENT && theme::contrast(theme::on_accent(), a) >= ON_ACCENT
            }
        }
    })
}

/// Every rule holds.
#[cfg(test)]
pub fn valid(p: &Palette) -> bool {
    Role::ALL.iter().all(|r| allows(p, *r))
}

/// The field's resolution: lightness and chroma steps searched.
const L_STEPS: usize = 200;
const C_STEPS: usize = 48;

/// The allowed colour for `role` nearest `target` at `target`'s hue (in the field's own
/// proportions: lightness 0–1 up, chroma 0–max across), rounded to bytes; `None` if that hue
/// has none.
pub fn nearest(p: &Palette, role: Role, target: Oklch) -> Option<Color> {
    let cap = role.max_chroma();
    let ok = |c: Color| {
        let c = quantize(c);
        allows(&role.with(p, c), role).then_some(c)
    };
    if target.c <= cap
        && let Some(c) = target.color().and_then(ok)
    {
        return Some(c);
    }
    let (tx, ty) = ((target.c / cap).clamp(0.0, 1.0), target.l.clamp(0.0, 1.0));
    let mut cands: Vec<(f32, Oklch)> = Vec::with_capacity((L_STEPS + 1) * (C_STEPS + 1));
    for i in 0..=L_STEPS {
        for j in 0..=C_STEPS {
            let (y, x) = (i as f32 / L_STEPS as f32, j as f32 / C_STEPS as f32);
            cands.push(((x - tx).powi(2) + (y - ty).powi(2), Oklch::new(y, x * cap, target.h)));
        }
    }
    cands.sort_by(|a, b| a.0.total_cmp(&b.0));
    cands.into_iter().find_map(|(_, o)| o.color().and_then(ok))
}

/// The lightness the field spans, bottom to top: the grounds only the half of their mode (dark
/// grounds are dark, light ones light; the mixer, a wash, a little more), so the part that may be
/// picked is not squeezed into a corner; the accent all of it.
pub fn l_range(mode: crate::model::theme::Mode, role: Role) -> (f32, f32) {
    use crate::model::theme::Mode;
    match (mode, role) {
        (_, Role::Accent) => (0.0, 1.0),
        (Mode::Dark, Role::Secondary) => (0.0, 0.8),
        (Mode::Light, Role::Secondary) => (0.4, 1.0),
        (Mode::Dark, _) => (0.0, 0.55),
        (Mode::Light, _) => (0.5, 1.0),
    }
}

/// The field's height (0 bottom, 1 top) of lightness `l`.
pub fn y_of(mode: crate::model::theme::Mode, role: Role, l: f32) -> f32 {
    let (lo, hi) = l_range(mode, role);
    ((l - lo) / (hi - lo)).clamp(0.0, 1.0)
}

/// What the picker gives for a point of its field (`x` chroma, `y` height, both 0–1 from the
/// bottom left; see [`l_range`]) at hue `hue`: the allowed colour nearest it.
pub fn pick(p: &Palette, role: Role, hue: f32, x: f32, y: f32) -> Option<Color> {
    let (lo, hi) = l_range(p.mode, role);
    nearest(p, role, Oklch::new(lo + y.clamp(0.0, 1.0) * (hi - lo), x.clamp(0.0, 1.0) * role.max_chroma(), hue))
}

/// What the picker gives for a new hue: the current colour's lightness and chroma there, or the
/// nearest allowed.
pub fn pick_hue(p: &Palette, role: Role, hue: f32) -> Option<Color> {
    let o = Oklch::of(role.get(p));
    nearest(p, role, Oklch { h: hue, ..o })
}

/// `p` with each colour that breaks its rules moved to the nearest that keeps them (the
/// background first: the others are measured against it); the mode's default where none does.
pub fn repaired(p: Palette) -> Palette {
    Role::ALL.iter().fold(p, |p, &role| {
        if allows(&p, role) {
            return p;
        }
        let d = role.unset(&p);
        let near = nearest(&p, role, Oklch::of(role.get(&p))).or_else(|| nearest(&p, role, Oklch::of(d)));
        role.with(&p, near.unwrap_or(d))
    })
}

/// One cell of the field as drawn: outside sRGB, or a colour the rules forbid, or one allowed.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Cell {
    Out,
    Blocked(Color),
    Open(Color),
}

/// The field at `hue`: `rows` × `cols` cells over [`l_range`], top row first (lightest), chroma
/// growing rightwards.
pub fn field(p: &Palette, role: Role, hue: f32, cols: usize, rows: usize) -> Vec<Cell> {
    let cap = role.max_chroma();
    let (lo, hi) = l_range(p.mode, role);
    let mut out = Vec::with_capacity(cols * rows);
    for r in 0..rows {
        let l = hi - (r as f32 + 0.5) / rows as f32 * (hi - lo);
        for k in 0..cols {
            let c = (k as f32 + 0.5) / cols as f32 * cap;
            out.push(match Oklch::new(l, c, hue).color() {
                None => Cell::Out,
                Some(col) => {
                    let col = quantize(col);
                    if allows(&role.with(p, col), role) { Cell::Open(col) } else { Cell::Blocked(col) }
                }
            });
        }
    }
    out
}

/// A few curated colours per row, per mode: calm grounds and readable accents.
pub fn swatches(mode: crate::model::theme::Mode, role: Role) -> [Color; 5] {
    use crate::model::theme::Mode;
    const fn c(r: u8, g: u8, b: u8) -> Color {
        Color::from_rgb8(r, g, b)
    }
    match (mode, role) {
        (Mode::Dark, Role::Background) => [c(0x02, 0x02, 0x09), c(0x0b, 0x0d, 0x10), c(0x0e, 0x0a, 0x06), c(0x04, 0x0c, 0x0c), c(0x10, 0x08, 0x12)],
        (Mode::Dark, Role::Background2) => [c(0x1b, 0x1b, 0x22), c(0x1a, 0x22, 0x3c), c(0x2c, 0x1a, 0x38), c(0x0e, 0x2a, 0x2c), c(0x32, 0x1c, 0x14)],
        (Mode::Dark, Role::Panel) => [c(14, 11, 32), c(0x16, 0x18, 0x1c), c(0x1c, 0x15, 0x10), c(0x0d, 0x1a, 0x1a), c(0x22, 0x14, 0x24)],
        (Mode::Dark, Role::Secondary) => [c(82, 79, 128), c(0x5a, 0x5e, 0x66), c(0x6e, 0x5a, 0x48), c(0x3e, 0x6a, 0x66), c(0x70, 0x4a, 0x74)],
        (Mode::Dark, Role::Accent) => [c(0xc9, 0xa2, 0xff), c(0x7f, 0xe3, 0xff), c(0xff, 0xc4, 0x7a), c(0xff, 0x8f, 0xb8), c(0x93, 0xef, 0xb2)],
        (Mode::Light, Role::Background) => [c(0xdd, 0xd7, 0xcc), c(0xe4, 0xe2, 0xdc), c(0xd6, 0xdb, 0xd6), c(0xe6, 0xdc, 0xd6), c(0xd9, 0xdc, 0xe2)],
        (Mode::Light, Role::Background2) => [c(0xc2, 0xbd, 0xb4), c(0xc0, 0xca, 0xd8), c(0xd8, 0xc2, 0xc4), c(0xc0, 0xce, 0xc2), c(0xdc, 0xca, 0xa8)],
        (Mode::Light, Role::Panel) => [c(0xda, 0xd3, 0xc3), c(0xf0, 0xee, 0xe9), c(0xe2, 0xe8, 0xe2), c(0xf0, 0xe6, 0xe0), c(0xe6, 0xe9, 0xef)],
        (Mode::Light, Role::Secondary) => [c(0xc7, 0xbe, 0xad), c(0xd2, 0xd0, 0xc9), c(0xc6, 0xcf, 0xc6), c(0xd8, 0xc8, 0xc0), c(0xc8, 0xcd, 0xd8)],
        (Mode::Light, Role::Accent) => [c(0x02, 0x77, 0x9f), c(0x6a, 0x3f, 0xc0), c(0xb0, 0x3a, 0x2e), c(0x2f, 0x7a, 0x3c), c(0x9a, 0x2f, 0x7a)],
    }
}

#[cfg(test)]
mod tests;
