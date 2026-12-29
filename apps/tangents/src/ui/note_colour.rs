//! Note colours as they are drawn: the system's colour of a pitch (see `model::note_colour`),
//! at the look's depth, made to read on the background.
//!
//! - **Depth** (the look & feel slider, 0–100 %): 100 % is the colour as the system defines it.
//!   Less takes it towards the theme's dim ink in OKLCH (chroma down, lightness towards the
//!   ink's, hue kept); 0 % is that ink: neutral, still readable.
//! - **The guard**: a colour that would not read on the canvas ground or the piano roll's tinted
//!   rows (less than [`LEAST`] against them, e.g. Rimsky's white C on the light paper, Scriabin's
//!   deep blue B on the dark) has its lightness moved, by the least that reaches it, away from
//!   the ground (hue kept, chroma as far as sRGB allows). One that reads stays exactly as it is.
//!
//! The look installed ([`install`]) and the palette in force are thread-locals as the palette
//! is (see `ui::theme`); a change moves the theme's generation so cached canvases redraw. The
//! twelve colours are worked out once per generation.

use super::oklch::Oklch;
use super::theme;
use crate::model::note_colour::{NoteLook, System, pitch_class};
use crate::model::render::ScaleMap;
use iced::Color;
use std::cell::Cell;

/// The least contrast a note colour keeps against the canvas ground.
pub const LEAST: f32 = 3.0;

thread_local! {
    static LOOK: Cell<NoteLook> = Cell::new(NoteLook::default());
    static TABLE: Cell<Option<(u64, [Color; 12])>> = const { Cell::new(None) };
}

/// Makes `look` the one everything draws with; true if it changed (then the theme's generation
/// moves on).
pub fn install(look: NoteLook) -> bool {
    if LOOK.with(Cell::get) == look {
        return false;
    }
    LOOK.with(|l| l.set(look));
    theme::invalidate();
    true
}

/// The look installed.
pub fn look() -> NoteLook {
    LOOK.with(Cell::get)
}

/// The canvas' ground (its field over the background).
pub fn ground() -> Color {
    theme::over(theme::grid_field(), theme::background())
}

/// The ground where it is hardest to read on (the main background may be a gradient).
fn hardest_ground() -> Color {
    theme::over(theme::grid_field(), theme::hardest_background())
}

/// The neutral a depth of 0 gives: the dim ink as drawn on the ground.
fn neutral() -> Color {
    theme::over(theme::text_dim(), hardest_ground())
}

/// Least contrast of `c` against the ground, the plain background, and the piano roll's
/// tinted rows (its scale's and its root's, see `ui::piano_roll`): every ground a note colour
/// is drawn on.
fn reads(c: Color) -> f32 {
    let rows = [theme::scale_lane(), theme::root_lane()].map(|t| theme::contrast(c, theme::over(t, hardest_ground())));
    rows.into_iter().fold(theme::contrast(c, hardest_ground()).min(theme::contrast(c, theme::hardest_background())), f32::min)
}

/// The system's colour as defined.
pub fn raw(system: System, pc: u8) -> Color {
    let [r, g, b] = system.rgb(pc);
    Color::from_rgb(r, g, b)
}

/// `c` at `depth` (0..1): towards the neutral ink, hue kept.
fn at_depth(c: Color, depth: f32) -> Color {
    if depth >= 0.999 {
        return c;
    }
    let (o, n) = (Oklch::of(c), Oklch::of(neutral()));
    let d = depth.clamp(0.0, 1.0);
    Oklch { l: n.l + (o.l - n.l) * d, c: o.c * d, h: o.h }.clamped()
}

/// `c` itself if it reads on the ground; else its lightness moved away from the ground by the
/// least that makes it read (hue kept, chroma as sRGB allows).
pub fn guarded(c: Color) -> Color {
    if reads(c) >= LEAST {
        return c;
    }
    let o = Oklch::of(c);
    let end = if theme::luminance(hardest_ground()) > 0.18 { 0.0 } else { 1.0 };
    let at = |t: f32| Oklch { l: o.l + (end - o.l) * t, ..o }.clamped();
    let (mut lo, mut hi) = (0.0f32, 1.0f32);
    for _ in 0..18 {
        let m = (lo + hi) / 2.0;
        if reads(at(m)) >= LEAST { hi = m } else { lo = m }
    }
    at(hi)
}

/// Pitch class `pc`'s colour in `system` at `depth` (0..1), as drawn in the palette in force.
pub fn treated(system: System, depth: f32, pc: u8) -> Color {
    guarded(at_depth(raw(system, pc), depth))
}

/// The twelve colours, C … B, of the look installed, in the palette in force.
pub fn table() -> [Color; 12] {
    let g = theme::generation();
    if let Some((at, t)) = TABLE.with(Cell::get)
        && at == g
    {
        return t;
    }
    let l = look();
    let t = std::array::from_fn(|pc| treated(l.system, l.depth(), pc as u8));
    TABLE.with(|c| c.set(Some((g, t))));
    t
}

/// A MIDI pitch's colour (the look installed).
pub fn of(midi: i32) -> Color {
    table()[usize::from(pitch_class(midi))]
}

/// `a` blended towards `b` by `t` in OKLab (a clean blend: no grey dip between hues).
pub fn blend(a: Color, b: Color, t: f32) -> Color {
    let lab = |c: Color| {
        let o = Oklch::of(c);
        let h = o.h.to_radians();
        (o.l, o.c * h.cos(), o.c * h.sin())
    };
    let (p, q) = (lab(a), lab(b));
    let t = t.clamp(0.0, 1.0);
    let (l, x, y) = (p.0 + (q.0 - p.0) * t, p.1 + (q.1 - p.1) * t, p.2 + (q.2 - p.2) * t);
    Oklch { l, c: x.hypot(y), h: y.atan2(x).to_degrees().rem_euclid(360.0) }.clamped()
}

/// The colour at degree `d` (fractional: between lines) of an instrument in `scale`: its line's
/// colour, blended between the two lines around it.
pub fn at_degree(scale: &ScaleMap, d: f64) -> Color {
    let lo = d.floor();
    let colour = |k: f64| scale.pitch(k as i64).map_or_else(neutral, |p| of(i32::from(p)));
    let t = (d - lo) as f32;
    if t < 1e-4 { colour(lo) } else { blend(colour(lo), colour(lo + 1.0), t) }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::theme::Mode;
    use crate::ui::theme::{Palette, contrast, scoped};
    use crate::ui::theme_rules::{self, Role};

    /// The defaults, and every curated background (and panel) the pickers offer, per mode.
    fn palettes() -> Vec<Palette> {
        let mut out = vec![Palette::DARK, Palette::LIGHT];
        for mode in [Mode::Dark, Mode::Light] {
            for bg in theme_rules::swatches(mode, Role::Background) {
                out.push(theme_rules::repaired(Role::Background.with(&Palette::defaults(mode), bg)));
            }
        }
        // The extremes the background picker allows: its darkest and lightest per mode.
        for (mode, y) in [(Mode::Dark, 0.0), (Mode::Dark, 1.0), (Mode::Light, 0.0), (Mode::Light, 1.0)] {
            let d = Palette::defaults(mode);
            if let Some(c) = theme_rules::pick(&d, Role::Background, 250.0, 1.0, y) {
                out.push(theme_rules::repaired(Role::Background.with(&d, c)));
            }
        }
        out
    }

    #[test]
    fn every_system_reads_on_every_background_at_every_depth() {
        for p in palettes() {
            scoped(p, || {
                for s in System::ALL {
                    for depth in [1.0, 0.75, 0.5, 0.25, 0.0] {
                        for pc in 0..12 {
                            let c = treated(s, depth, pc);
                            let r = contrast(c, ground()).min(contrast(c, theme::background()));
                            assert!(r >= LEAST - 0.01, "{:?} {:?} {s:?} {depth} pc {pc}: {r}", p.mode, p.background);
                        }
                    }
                }
            });
        }
    }

    #[test]
    fn colours_that_read_stay_as_defined_and_the_others_keep_their_hue() {
        for p in [Palette::DARK, Palette::LIGHT] {
            scoped(p, || {
                for s in System::ALL {
                    for pc in 0..12 {
                        let (r, c) = (raw(s, pc), treated(s, 1.0, pc));
                        if reads(r) >= LEAST {
                            assert_eq!(crate::ui::palette::hex(c), crate::ui::palette::hex(r), "{:?} {s:?} {pc}: as defined", p.mode);
                        } else {
                            let (a, b) = (Oklch::of(r), Oklch::of(c));
                            // Hue: kept where there is one to keep.
                            if a.c > 0.04 {
                                let dh = (a.h - b.h).rem_euclid(360.0);
                                assert!(dh.min(360.0 - dh) < 12.0, "{:?} {s:?} {pc}: hue {} → {}", p.mode, a.h, b.h);
                            }
                            // Neutrals stay neutral.
                            if a.c < 0.02 {
                                assert!(b.c < 0.03, "{:?} {s:?} {pc}: no invented hue", p.mode);
                            }
                        }
                    }
                }
            });
        }
    }

    #[test]
    fn the_guard_moves_only_what_it_must() {
        // Rimsky's white C on the light paper, Scriabin's blue B and Newton's indigo A on the dark.
        scoped(Palette::LIGHT, || assert_ne!(crate::ui::palette::hex(treated(System::Rimsky, 1.0, 0)), "#ffffff"));
        scoped(Palette::DARK, || {
            assert_eq!(crate::ui::palette::hex(treated(System::Rimsky, 1.0, 0)), "#ffffff");
            assert_ne!(crate::ui::palette::hex(treated(System::Scriabin, 1.0, 11)), "#0000fe");
            assert_ne!(crate::ui::palette::hex(treated(System::Newton, 1.0, 9)), "#3a2fd0");
            // Just enough: a hair less would not read.
            let c = treated(System::Newton, 1.0, 9);
            assert!(reads(c) < LEAST + 0.15, "{}", reads(c));
        });
    }

    #[test]
    fn depth_takes_the_colours_to_neutral() {
        for p in [Palette::DARK, Palette::LIGHT] {
            scoped(p, || {
                for s in System::ALL {
                    let chroma = |d: f32| (0..12).map(|pc| Oklch::of(treated(s, d, pc)).c).sum::<f32>();
                    assert!(chroma(1.0) > chroma(0.5) && chroma(0.5) > chroma(0.0), "{s:?}");
                    for pc in 0..12 {
                        assert!(Oklch::of(treated(s, 0.0, pc)).c < 0.02, "{s:?} {pc}: neutral at 0 %");
                    }
                }
            });
        }
    }

    #[test]
    fn a_new_look_redraws_and_the_table_follows_it() {
        let g = theme::generation();
        assert!(!install(NoteLook::default()), "the same look is no change");
        assert!(install(NoteLook { system: System::Castel, ..NoteLook::default() }));
        assert_eq!(theme::generation(), g + 1);
        assert_eq!(crate::ui::palette::hex(of(60)), crate::ui::palette::hex(treated(System::Castel, 1.0, 0)));
        assert_eq!(crate::ui::palette::hex(of(72)), crate::ui::palette::hex(of(48)), "octaves share a colour");
        install(NoteLook::default());
        assert_eq!(crate::ui::palette::hex(of(60)), crate::ui::palette::hex(treated(System::Chromatic, 1.0, 0)));
    }

    #[test]
    fn between_lines_the_colour_blends_in_oklab() {
        let scale = ScaleMap::new(0, "major");
        let (c, d) = (at_degree(&scale, 0.0), at_degree(&scale, 1.0));
        assert_eq!(crate::ui::palette::hex(c), crate::ui::palette::hex(of(i32::from(scale.pitch(0).unwrap_or(60)))));
        let mid = at_degree(&scale, 0.5);
        let (a, b, m) = (Oklch::of(c), Oklch::of(d), Oklch::of(mid));
        assert!((m.l - (a.l + b.l) / 2.0).abs() < 0.03, "lightness halfway: {a:?} {b:?} {m:?}");
    }

    /// The roll notes (whole, by note) on the roll's grounds: the plain one, a scale row's and
    /// the root row's tint; the chord buttons: a root's colour on the strip's ground (the root's
    /// name), and the chosen cell's text and root name on its wash.
    #[test]
    fn roll_notes_and_chord_buttons_read_in_every_system_and_mode() {
        use crate::ui::theme::{background, chord_wash, over, root_lane, scale_lane, text};
        for p in [Palette::DARK, Palette::LIGHT] {
            scoped(p, || {
                for s in System::ALL {
                    for pc in 0..12 {
                        let c = treated(s, 1.0, pc);
                        for g in [ground(), over(scale_lane(), ground()), over(root_lane(), ground())] {
                            let r = contrast(c, g);
                            assert!(r >= LEAST - 0.01, "{:?} {s:?} pc {pc}: roll note {r}", p.mode);
                        }
                        let r = contrast(c, background());
                        assert!(r >= LEAST - 0.01, "{:?} {s:?} pc {pc}: chord root name {r}", p.mode);
                        let wash = over(chord_wash(c, 1.0), background());
                        let r = contrast(text(), wash);
                        assert!(r >= 4.5, "{:?} {s:?} pc {pc}: chosen chord's label {r}", p.mode);
                        let r = contrast(c, wash);
                        assert!(r >= 2.0, "{:?} {s:?} pc {pc}: chosen chord's root name {r}", p.mode);
                    }
                }
            });
        }
    }

    /// Which colours the guard moves, per mode (`cargo test … guard_report -- --nocapture`).
    #[test]
    fn guard_report() {
        for p in [Palette::DARK, Palette::LIGHT] {
            scoped(p, || {
                for s in System::ALL {
                    let names = ["C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B"];
                    let moved: Vec<String> = (0..12u8)
                        .filter(|pc| reads(raw(s, *pc)) < LEAST)
                        .map(|pc| {
                            format!(
                                "{} {}→{}",
                                names[usize::from(pc)],
                                crate::ui::palette::hex(raw(s, pc)),
                                crate::ui::palette::hex(treated(s, 1.0, pc))
                            )
                        })
                        .collect();
                    println!("{:?} {s:?}: {}", p.mode, moved.join(", "));
                }
            });
        }
    }
}
