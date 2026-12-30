//! The look's choices as `prefs.json` keeps them (app-wide): light or dark, the backdrop, and per
//! mode the four colours a person may set (main background, panel background, secondary
//! background, accent), each `None` while it is the mode's default. Everything else is derived
//! from these (see `ui::theme`).

use super::note_colour::NoteLook;
use serde::{Deserialize, Serialize};

/// Light or dark.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Mode {
    #[default]
    Dark,
    Light,
}

/// What is drawn behind the panels. One for now; more can come.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Backdrop {
    /// The main background, flat.
    #[default]
    Plain,
}

/// One mode's colours ("#rrggbb"): the four of the theme, and the main background's gradient;
/// `None`: the mode's default.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ModeColors {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub background: Option<String>,
    /// The main background's gradient ("horizontal" or "circular"; `None` plain) and its second
    /// colour (`None` a shade of the first).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gradient: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub background2: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub panel: Option<String>,
    /// The secondary background (the mixer's lighter ground, reused by other panels' quieter
    /// sides). Kept under its first name, "mixer", so the themes people saved keep it.
    #[serde(default, skip_serializing_if = "Option::is_none", rename = "mixer", alias = "secondary")]
    pub secondary: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub accent: Option<String>,
}

impl ModeColors {
    pub fn is_default(&self) -> bool {
        *self == ModeColors::default()
    }
}

/// The canvas' ghost notes' opacity unless set (percent): about the strength the filled and
/// outlined notes had before they went flat.
pub const GHOST_DEFAULT: u8 = 45;
/// The editors' playhead's opacity unless set (percent): the parked line's (see
/// `ui::timeline::head_line`).
pub const HEAD_DEFAULT: u8 = 22;

impl ThemePrefs {
    /// The canvas' ghost notes' opacity, 0 to 1.
    pub fn ghost(&self) -> f32 {
        f32::from(self.ghost_opacity.unwrap_or(GHOST_DEFAULT).min(100)) / 100.0
    }

    /// The editors' playhead's opacity, 0 to 1.
    pub fn playhead(&self) -> f32 {
        f32::from(self.playhead_opacity.unwrap_or(HEAD_DEFAULT).min(100)) / 100.0
    }
}

/// The theme in the prefs.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ThemePrefs {
    #[serde(default)]
    pub mode: Mode,
    #[serde(default)]
    pub backdrop: Backdrop,
    #[serde(default, skip_serializing_if = "ModeColors::is_default")]
    pub dark: ModeColors,
    #[serde(default, skip_serializing_if = "ModeColors::is_default")]
    pub light: ModeColors,
    /// The note colours: the system, its depth, what the canvas and the arrangement colour by.
    #[serde(default = "NoteLook::unsaved")]
    pub note_colours: NoteLook,
    /// Micro-timing: which timing marks show, and which way alt + scroll nudges.
    #[serde(default, skip_serializing_if = "crate::model::timing::TimingLook::is_default")]
    pub timing: crate::model::timing::TimingLook,
    /// Auto-automate switched off (it is on unless switched off; see `app::autoauto`).
    #[serde(default, skip_serializing_if = "is_false")]
    pub auto_automate_off: bool,
    /// A piano roll overdub shorter than the part it is added to is merged once, where it was
    /// played, instead of repeated across the part (see `app::rec_lane`).
    #[serde(default, skip_serializing_if = "is_false")]
    pub overdub_once: bool,
    /// The canvas's modulation curves' colour (see `Shape::mod_curve`).
    #[serde(default, skip_serializing_if = "CurveColour::is_default")]
    pub curve_colour: CurveColour,
    /// The canvas selection's colour: its box (dotted) with its grips, and the marquee (the
    /// same choices as the curves'; the default is the text's ink, as it always was).
    #[serde(default, skip_serializing_if = "CurveColour::is_default")]
    pub selection_colour: CurveColour,
    /// The wordmark's glow onto the background (the welcome screen's pad; see `ui::glow`):
    /// the centre is none (written as such; the default is a little off it).
    #[serde(default, skip_serializing_if = "GlowPos::is_default")]
    pub glow: GlowPos,
    /// The ripples of a to-do marked done (see `app::todo_pick`) and its completion sound (see
    /// `app::chime`): off, with no setting for them. (Older prefs hold `ripples_off` and
    /// `chime_off`, from when both were on unless switched off: not read.)
    #[serde(default, skip_serializing_if = "is_false")]
    pub ripples: bool,
    #[serde(default, skip_serializing_if = "is_false")]
    pub chime: bool,
    /// Shapes made from notes (MIDI and audio extract, the canvas margin) stay steps instead of
    /// becoming curves (see `model::fit_curve`).
    #[serde(default, skip_serializing_if = "is_false")]
    pub shapes_as_steps: bool,
    /// The typography trial: typeface, text size, weight (see `ui::fonts`).
    #[serde(default, skip_serializing_if = "crate::model::typography::Typography::is_default")]
    pub typography: crate::model::typography::Typography,
    /// The screens' transitions: their speed and easing (see `app::slide`).
    #[serde(default, skip_serializing_if = "Transitions::is_default")]
    pub transitions: Transitions,
    /// The canvas' ghost notes' opacity, percent (none: [`GHOST_DEFAULT`]; 0 hides them). UI
    /// only.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ghost_opacity: Option<u8>,
    /// The editors' playhead's opacity, percent (none: [`HEAD_DEFAULT`]; 0 hides it). UI only.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub playhead_opacity: Option<u8>,
}

/// How the screens change (UI only): the speed, in percent of the designed durations' pace (50
/// … 300; 200: twice as fast, every duration halved), and the easing (0: linear, 50: the
/// designed curves, 100: strongly eased, a soft landing). Whole numbers so the prefs compare
/// exactly.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Transitions {
    pub speed: u16,
    pub easing: u8,
}

impl Default for Transitions {
    fn default() -> Self {
        Transitions { speed: 100, easing: 50 }
    }
}

impl Transitions {
    pub const SPEED_MIN: u16 = 50;
    pub const SPEED_MAX: u16 = 300;

    pub fn is_default(&self) -> bool {
        *self == Transitions::default()
    }

    /// Within range.
    pub fn clamped(self) -> Self {
        Transitions { speed: self.speed.clamp(Self::SPEED_MIN, Self::SPEED_MAX), easing: self.easing.min(100) }
    }

    /// What the designed durations are multiplied by.
    pub fn scale(self) -> f32 {
        100.0 / f32::from(self.clamped().speed)
    }

    /// The easing, 0 … 1.
    pub fn amount(self) -> f32 {
        f32::from(self.clamped().easing) / 100.0
    }
}

/// The glow pad's position, across and down from its centre, in thousandths of its half-width
/// (-1000 … 1000 each way; whole numbers so the prefs compare exactly).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct GlowPos {
    pub x: i16,
    pub y: i16,
}

impl Default for GlowPos {
    /// A soft glow, right of the centre and below it; both modes'.
    fn default() -> GlowPos {
        GlowPos { x: 290, y: 280 }
    }
}

impl GlowPos {
    /// No glow.
    pub const CENTRE: GlowPos = GlowPos { x: 0, y: 0 };
    /// Within this of the centre is the centre (a drag back to it lands there).
    pub const SNAP: i16 = 60;

    /// From the pad's -1 … 1 each way (snapped to the centre near it).
    pub fn of(x: f32, y: f32) -> GlowPos {
        let q = |v: f32| (v.clamp(-1.0, 1.0) * 1000.0).round() as i16;
        let p = GlowPos { x: q(x), y: q(y) };
        if p.x.abs().max(p.y.abs()) <= Self::SNAP { GlowPos::CENTRE } else { p }
    }

    pub fn is_centre(&self) -> bool {
        *self == GlowPos::CENTRE
    }

    pub fn is_default(&self) -> bool {
        *self == GlowPos::default()
    }

    /// -1 … 1 each way.
    pub fn xy(self) -> (f32, f32) {
        (f32::from(self.x.clamp(-1000, 1000)) / 1000.0, f32::from(self.y.clamp(-1000, 1000)) / 1000.0)
    }
}

/// The colour modulation curves are drawn in: the text's ink (white on the dark theme, the warm
/// black on the light one), the accent, or one of a few palette hues (made to read on either
/// background, as track colours are).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum CurveColour {
    #[default]
    White,
    Accent,
    Cyan,
    Mint,
    Amber,
    Pink,
    Violet,
}

impl CurveColour {
    pub const ALL: [CurveColour; 7] =
        [CurveColour::White, CurveColour::Accent, CurveColour::Cyan, CurveColour::Mint, CurveColour::Amber, CurveColour::Pink, CurveColour::Violet];

    pub fn is_default(&self) -> bool {
        *self == CurveColour::White
    }

    /// Its name in the settings (the white one is "ink" on the light theme).
    pub fn name(self, dark: bool) -> &'static str {
        match self {
            CurveColour::White => {
                if dark {
                    "white"
                } else {
                    "ink"
                }
            }
            CurveColour::Accent => "accent",
            CurveColour::Cyan => "cyan",
            CurveColour::Mint => "mint",
            CurveColour::Amber => "amber",
            CurveColour::Pink => "pink",
            CurveColour::Violet => "violet",
        }
    }

    /// Its palette colour (`ui::palette::PALETTE`'s index), for the hues.
    pub fn palette_index(self) -> Option<usize> {
        match self {
            CurveColour::White | CurveColour::Accent => None,
            CurveColour::Cyan => Some(12),
            CurveColour::Mint => Some(11),
            CurveColour::Amber => Some(9),
            CurveColour::Pink => Some(15),
            CurveColour::Violet => Some(14),
        }
    }
}

fn is_false(b: &bool) -> bool {
    !*b
}

impl ThemePrefs {
    /// What prefs without a theme were kept with (see [`NoteLook::unsaved`]).
    pub fn unsaved() -> ThemePrefs {
        ThemePrefs { note_colours: NoteLook::unsaved(), ..ThemePrefs::default() }
    }

    /// The colours kept for `mode`.
    pub fn colors(&self, mode: Mode) -> &ModeColors {
        match mode {
            Mode::Dark => &self.dark,
            Mode::Light => &self.light,
        }
    }
}

/// "#rrggbb" (or "rrggbb") to its bytes.
pub fn parse_hex(s: &str) -> Option<[u8; 3]> {
    let s = s.trim().trim_start_matches('#');
    if s.len() != 6 || !s.is_ascii() {
        return None;
    }
    let byte = |i: usize| u8::from_str_radix(&s[i..i + 2], 16).ok();
    Some([byte(0)?, byte(2)?, byte(4)?])
}


#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::note_colour::System;

    #[test]
    fn the_theme_round_trips_through_the_prefs_with_only_the_note_colours_by_default() {
        let p = crate::model::project::Prefs::default();
        let text = serde_json::to_string(&p).unwrap();
        assert!(text.contains(r#""theme":{"mode":"dark""#) && text.contains(r#""note_colours":{"system":"chromatic""#) && !text.contains("glow"), "{text}");
        let t = ThemePrefs {
            mode: Mode::Light,
            backdrop: Backdrop::Plain,
            timing: crate::model::timing::TimingLook::default(),
            dark: ModeColors { accent: Some("#ff8800".into()), ..ModeColors::default() },
            light: ModeColors { background: Some("#ddd7cc".into()), panel: Some("#e8e3da".into()), ..ModeColors::default() },
            note_colours: NoteLook { system: super::super::note_colour::System::Rimsky, depth: 55, ..NoteLook::default() },
            auto_automate_off: true,
            overdub_once: true,
            curve_colour: CurveColour::Cyan,
            selection_colour: CurveColour::Amber,
            glow: GlowPos { x: 600, y: -250 },
            ripples: true,
            chime: true,
            shapes_as_steps: true,
            typography: crate::model::typography::Typography::default(),
            transitions: Transitions { speed: 150, easing: 80 },
            ghost_opacity: Some(30),
            playhead_opacity: Some(60),
        };
        let p = crate::model::project::Prefs { theme: t.clone(), ..crate::model::project::Prefs::default() };
        let text = serde_json::to_string(&p).unwrap();
        assert!(text.contains("\"mode\":\"light\"") && text.contains("\"backdrop\":\"plain\""), "{text}");
        assert!(text.contains("\"note_colours\":{\"system\":\"rimsky\",\"depth\":55"), "{text}");
        assert!(text.contains("\"curve_colour\":\"cyan\""), "{text}");
        assert!(text.contains("\"selection_colour\":\"amber\""), "{text}");
        assert!(text.contains("\"glow\":{\"x\":600,\"y\":-250}"), "{text}");
        let back: crate::model::project::Prefs = serde_json::from_str(&text).unwrap();
        assert_eq!(back.theme, t);
        // An older file, with no theme: the defaults.
        let old: crate::model::project::Prefs = serde_json::from_str("{}").unwrap();
        assert_eq!(old.theme, ThemePrefs::unsaved());
        assert_eq!(old.theme.mode, Mode::Dark);
        // The note colours as they were then, by fifths, whatever is the default now; that is kept.
        assert_eq!(old.theme.note_colours.system, System::Fifths);
        let bare: ThemePrefs = serde_json::from_str(r#"{"mode":"light"}"#).unwrap();
        assert_eq!(bare.note_colours.system, System::Fifths);
        let new: crate::model::project::Prefs = serde_json::from_str(&serde_json::to_string(&crate::model::project::Prefs::default()).unwrap()).unwrap();
        assert_eq!(new.theme.note_colours.system, System::Chromatic);
        assert_eq!(old.theme.curve_colour, CurveColour::White, "curves white unless set");
        assert_eq!(old.theme.selection_colour, CurveColour::White, "the selection in the ink unless set");
        // A theme kept before the selection's colour was a setting: the default.
        let before: ThemePrefs = serde_json::from_str(r#"{"mode":"light","curve_colour":"mint"}"#).unwrap();
        assert_eq!((before.curve_colour, before.selection_colour), (CurveColour::Mint, CurveColour::White));
        // One from when the section switch's band had a colour of its own: read, the colour dropped.
        let band: ThemePrefs = serde_json::from_str(r##"{"mode":"light","light":{"panel":"#e8e3da","crossfader":"#e6dcd6"}}"##).unwrap();
        assert_eq!(band.light, ModeColors { panel: Some("#e8e3da".into()), ..ModeColors::default() });
        assert!(!serde_json::to_string(&band).unwrap().contains("crossfader"));
        // The glow: the default's unless set; one put at the centre (none) stays there.
        assert_eq!(old.theme.glow, GlowPos { x: 290, y: 280 });
        let none = ThemePrefs { glow: GlowPos::CENTRE, ..ThemePrefs::default() };
        let text_none = serde_json::to_string(&none).unwrap();
        assert_eq!(serde_json::from_str::<ThemePrefs>(&text_none).unwrap().glow, GlowPos::CENTRE, "{text_none}");
        let set: ThemePrefs = serde_json::from_str(r#"{"glow":{"x":218,"y":58}}"#).unwrap();
        assert_eq!(set.glow, GlowPos { x: 218, y: 58 }, "kept");
        // Prefs from when the notes could be drawn as waves: read, the word dropped.
        let waves: ThemePrefs = serde_json::from_str(r#"{"mode":"light","notes_as_waves":false}"#).unwrap();
        assert_eq!(waves, bare);
        assert!(!serde_json::to_string(&waves).unwrap().contains("notes_as_waves"));
        assert!(text.contains("\"transitions\":{\"speed\":150,\"easing\":80}"), "{text}");
        assert_eq!(old.theme.transitions, Transitions::default(), "the designed pace unless set");
        // Only one of the two kept: the other at its default.
        let half: Transitions = serde_json::from_str("{\"easing\":0}").unwrap();
        assert_eq!(half, Transitions { speed: 100, easing: 0 });
    }

    #[test]
    fn the_transitions_scale_and_ease_within_their_ranges() {
        assert_eq!(Transitions::default().scale(), 1.0);
        assert_eq!(Transitions { speed: 200, easing: 50 }.scale(), 0.5);
        assert_eq!(Transitions { speed: 50, easing: 50 }.scale(), 2.0);
        assert_eq!(Transitions { speed: 999, easing: 200 }.clamped(), Transitions { speed: 300, easing: 100 });
        assert_eq!(Transitions::default().amount(), 0.5);
    }

    #[test]
    fn the_secondary_background_keeps_its_saved_key() {
        // A theme saved when the colour was the "mixer background": its value is the secondary
        // background now, and written back under the same key (older builds still read it).
        let old = r##"{"mode":"dark","dark":{"mixer":"#3a3560"},"light":{"mixer":"#c8c0b0","accent":"#6a3fc0"}}"##;
        let t: ThemePrefs = serde_json::from_str(old).unwrap();
        assert_eq!(t.dark.secondary.as_deref(), Some("#3a3560"));
        assert_eq!(t.light.secondary.as_deref(), Some("#c8c0b0"));
        let text = serde_json::to_string(&t).unwrap();
        assert!(text.contains("\"mixer\":\"#3a3560\"") && !text.contains("secondary"), "{text}");
        assert_eq!(serde_json::from_str::<ThemePrefs>(&text).unwrap(), t);
        // And the palette drawn from it uses it.
        let p = crate::ui::theme::Palette::from_prefs(&t);
        let want = crate::ui::theme::Palette::from_prefs(&ThemePrefs { dark: ModeColors::default(), ..t.clone() });
        assert_ne!(p.secondary, want.secondary, "the kept colour, not the default");
        // A file written with the new name reads too.
        let new: ThemePrefs = serde_json::from_str(r##"{"dark":{"secondary":"#3a3560"}}"##).unwrap();
        assert_eq!(new.dark.secondary.as_deref(), Some("#3a3560"));
    }

    #[test]
    fn hex_colours_read_and_write() {
        assert_eq!(parse_hex("#ddd7cc"), Some([0xdd, 0xd7, 0xcc]));
        assert_eq!(parse_hex("C9A2FF"), Some([0xc9, 0xa2, 0xff]));
        assert_eq!(parse_hex("#ddd7c"), None);
        assert_eq!(parse_hex("#gg0000"), None);
    }
}
