//! The bright chord block: a chord's button filled with its notes' colours (the chord sheet's
//! "bright"; the chord panel's matrix can take it too, see `Tangents::matrix_block`). On the left
//! a square-ish block of the root's colour with the root's name, a shade darker the more complex
//! the chord; the rest is the notes' colours mixed, the chord's name on it and at its right end
//! the notes as a tiny piano roll (see `ui::chord_roll`), each in its colour. Solid fills all.

use super::Message;
use crate::model::scales::NOTE_NAMES;
use crate::ui::chord_roll::{self, chord_roll};
use crate::ui::note_colour::blend;
use crate::ui::oklch::Oklch;
use crate::ui::theme::{self, Typeset as _};
use iced::border::{self, Radius};
use iced::font::Weight;
use iced::widget::{container, row, space, stack, text};
use iced::{Border, Color, Element, Length, Padding, Shadow, Vector};

/// The most of the width the root's block takes (it is as wide as high where that is less).
const ROOT_SHARE: f32 = 0.36;
/// Before the chord's name; in a cell narrower than [`NARROW`].
const NAME_PAD: f32 = 5.0;
const NAME_PAD_NARROW: f32 = 3.0;
const NARROW: f32 = 70.0;
/// The width of a sounding block's frame.
const FRAME: f32 = 2.0;
/// The root's name's strength (the chord's is at full).
const ROOT_NAME: f32 = 0.8;
/// What a step of complexity takes from the root colour's lightness, and the share of its chroma.
const STEP_L: f32 = 0.022;
const STEP_C: f32 = 0.03;
/// The most steps that show.
const STEPS: usize = 4;
/// How much of the accent the right part keeps over the ground when not coloured by note, so
/// the two parts stay apart.
const PLAIN_MIX: f32 = 0.8;

/// The least a note's line stands off the ground in lightness where it is close to it in colour,
/// and how close that is (both in OKLab).
const APART_L: f32 = 0.17;
const APART: f32 = 0.17;
/// The dark names' lightness (OKLCH), from no tint to the most.
const TINT_L: [f32; 2] = [0.14, 0.44];
/// Yellows, by hue: from where they turn as they darken, by how much at the most, where that
/// begins to ease off, and where it has (the greens).
const YELLOW: [f32; 3] = [60.0, 110.0, 118.0];
const GREENS: f32 = 142.0;
const YELLOW_TURN: f32 = 44.0;
/// Darkened by this much lightness, a yellow has turned all the way.
const TURNED_BY: f32 = 0.4;
/// Before the notes' lines, and after them.
const ROLL_GAP: f32 = 3.0;

/// The names' colour (see `super_chords::InkMode`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Ink {
    /// White, on grounds lighter than `flip` the root's colour made dark, `tint` of it kept.
    Tinted { tint: f32, flip: f32 },
    Contrast,
    Fixed(Color),
}

/// How far (degrees) a hue turns towards orange when it is darkened a lot: yellows and
/// yellow-greens go to amber and brown, as they do in paint and in shadow, where the same hue
/// would look olive; none outside them. (No two hues change places.)
fn warm_turn(hue: f32) -> f32 {
    let [from, most, ease] = YELLOW;
    let share = if hue <= most { (hue - from) / (most - from) } else { (GREENS - hue) / (GREENS - ease) };
    YELLOW_TURN * share.clamp(0.0, 1.0)
}

/// `root` as dark ink: darkened in OKLCH to the lightness `amount` asks for (0: near black, 1: a
/// clearly coloured deep tone), its hue kept but for the yellows (see [`warm_turn`]), with as
/// much of its chroma as sRGB has there.
pub fn dark_tint(root: Color, amount: f32) -> Color {
    let o = Oklch::of(root);
    let l = TINT_L[0] + (TINT_L[1] - TINT_L[0]) * amount.clamp(0.0, 1.0);
    let turned = ((o.l - l) / TURNED_BY).clamp(0.0, 1.0);
    Oklch { l, c: o.c, h: o.h - turned * warm_turn(o.h) }.fitted()
}

/// Note colour `c` to be told from the `ground` it lies on: as it is where it is, else a little
/// lighter, or darker on a light ground (lighter still it would only be white).
pub fn apart(c: Color, ground: Color) -> Color {
    let (a, g) = (Oklch::of(c), Oklch::of(ground));
    let at = |o: Oklch| (o.c * o.h.to_radians().cos(), o.c * o.h.to_radians().sin());
    let ((ax, ay), (gx, gy)) = (at(a), at(g));
    let far = ((a.l - g.l).powi(2) + (ax - gx).powi(2) + (ay - gy).powi(2)).sqrt();
    if far >= APART {
        return c;
    }
    let up = g.l + APART_L <= 0.87;
    Oklch { l: (if up { g.l + APART_L } else { g.l - APART_L }).clamp(0.0, 1.0), ..a }.clamped()
}

/// What the chord sheet's display options do to a bright cell (see `model::super_chords::SheetLook`).
/// The default is the plain bright look.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BrightLook {
    /// The names' size, a factor.
    pub font: f32,
    /// The root's name's weight, and the chord's (none: the labels').
    pub root_weight: Option<Weight>,
    pub name_weight: Option<Weight>,
    pub ink: Ink,
    /// What a step of complexity takes, a factor: from the root's colour, from the mixed one.
    pub root_shade: f32,
    pub mix_shade: f32,
    /// How far everything is blended towards the ground, 0 … 1.
    pub dim: f32,
    /// The corners' radius.
    pub round: f32,
}

impl Default for BrightLook {
    fn default() -> BrightLook {
        BrightLook { font: 1.0, root_weight: None, name_weight: None, ink: Ink::Tinted { tint: 0.4, flip: 0.62 }, root_shade: 1.0, mix_shade: 0.0, dim: 0.0, round: theme::BLOCK_RADIUS }
    }
}

/// How much of the colours, and of the names' strength, the global dimming takes at its most.
const DIM_COLOURS: f32 = 0.85;
const DIM_NAMES: f32 = 0.6;

impl BrightLook {
    /// The share of its colours a cell keeps: `near` of them, less the global dimming.
    pub fn kept(&self, near: f32) -> f32 {
        near * (1.0 - DIM_COLOURS * self.dim)
    }
}

/// How complex a chord of these `tones` (pitch classes) on `root` is: a step for each past
/// three, and one for a fifth lowered or raised (dim, aug).
pub fn complexity(root: u8, tones: &[u8]) -> usize {
    let has = |interval: u8| tones.iter().any(|t| (t + 12 - root % 12) % 12 == interval);
    tones.len().saturating_sub(3) + usize::from(!has(7) && ((has(3) && has(6)) || (has(4) && has(8))))
}

/// Colour `c` `steps` of complexity on: a little darker and duller each, up to [`STEPS`], `by`
/// times as much (0: as it is).
pub fn shade(c: Color, steps: usize, by: f32) -> Color {
    if steps == 0 || by <= 0.0 {
        return c;
    }
    let (o, n) = (Oklch::of(c), steps.min(STEPS) as f32 * by);
    Oklch { l: (o.l - STEP_L * n).max(0.0), c: o.c * (1.0 - STEP_C * n).max(0.0), ..o }.clamped()
}

/// The even mix of `inks` (each next one blended in at its share).
pub fn mixed(inks: &[Color]) -> Option<Color> {
    let (first, rest) = inks.split_first()?;
    Some(rest.iter().enumerate().fold(*first, |m, (i, c)| blend(m, *c, 1.0 / (i + 2) as f32)))
}

/// A bright block's colours, opaque.
#[derive(Clone, Debug, PartialEq)]
pub struct Colours {
    /// The left block's.
    pub root: Color,
    /// The rest's.
    pub mix: Color,
    /// The notes', the root's first (one, not by note), told from `mix`.
    pub roll: Vec<Color>,
    /// The root's as it is, neither held back nor shaded.
    pub pure: Color,
}

impl Colours {
    /// The colours of a chord of `notes`, the root first (none: `accent`, not coloured by note),
    /// `mix` the colours it is mixed of (the same but in the chromatic system: see
    /// `note_colour::System::mix_pc`), `steps` complex and shaded as `look` has it, `near` of them kept over `ground`.
    pub fn new(notes: &[Color], mix: &[Color], accent: Color, steps: usize, near: f32, ground: Color, look: &BrightLook) -> Colours {
        let kept = |c: Color| theme::mix(ground, c, near);
        let (pure, mix) = match notes.first() {
            Some(root) => (*root, mixed(mix).unwrap_or(*root)),
            None => (accent, theme::mix(ground, accent, PLAIN_MIX)),
        };
        let mix = kept(shade(mix, steps, look.mix_shade));
        let own = if notes.is_empty() { std::slice::from_ref(&accent) } else { notes };
        let roll = own.iter().map(|c| apart(kept(*c), mix)).collect();
        Colours { root: kept(shade(pure, steps, look.root_shade)), mix, roll, pure }
    }

    /// The root's name's ink and the chord's, each by what it is on.
    pub fn inks(&self, ink: Ink) -> [Color; 2] {
        let on = |c: Color| match ink {
            Ink::Fixed(f) => f,
            Ink::Contrast => theme::ink_on(c),
            Ink::Tinted { flip, .. } if Oklch::of(c).l <= flip => Color::WHITE,
            Ink::Tinted { tint, .. } => dark_tint(self.pure, tint),
        };
        [theme::fade(on(self.root), ROOT_NAME), on(self.mix)]
    }
}

fn name_pad(w: f32) -> f32 {
    if w < NARROW { NAME_PAD_NARROW } else { NAME_PAD }
}

/// The root's block's width in a cell of `size`.
fn root_w(size: (f32, f32)) -> f32 {
    size.1.min(size.0 * ROOT_SHARE).round()
}

/// The names' size in a cell of `size`, the look's factor aside.
fn name_px(size: (f32, f32)) -> f32 {
    if size.0 - root_w(size) - name_pad(size.0) < 44.0 { theme::CAPTION } else { theme::TEXT_SM }
}

/// The room for the chord's name in a cell of `size`: between the root's block and the notes.
pub fn name_w(size: (f32, f32), look: &BrightLook) -> f32 {
    let pad = name_pad(size.0);
    (size.0 - root_w(size) - 2.0 * pad - ROLL_GAP - chord_roll::side(theme::sz(name_px(size) * look.font))).max(0.0)
}

/// The root's name as the chord's `name` spells it (none, or not a note's: the plain one).
pub fn root_name(name: Option<&str>, root: u8) -> String {
    let plain = || NOTE_NAMES[usize::from(root % 12)].to_string();
    let Some(n) = name.filter(|n| n.starts_with(|c: char| ('A'..='G').contains(&c))) else { return plain() };
    let end = 1 + n[1..].chars().take_while(|c| matches!(c, '#' | 'b')).map(char::len_utf8).sum::<usize>();
    n[..end].to_string()
}

/// The chord's `name` without its root, which its block has already ("m7", "sus2"; a plain major
/// chord: "maj").
pub fn rest_name(name: &str, root: u8) -> &str {
    match name.strip_prefix(root_name(Some(name), root).as_str()) {
        Some("") => "maj",
        Some(rest) => rest,
        None => name,
    }
}

fn filled<'a>(c: Color, radius: impl Into<Radius>) -> container::Container<'a, Message> {
    let radius = radius.into();
    container(space()).width(Length::Fill).height(Length::Fill).style(move |_| container::Style {
        background: Some(c.into()),
        border: Border { radius, ..Border::default() },
        ..container::Style::default()
    })
}

fn inked(ink: Color) -> impl Fn(&iced::Theme) -> container::Style {
    move |_| container::Style { text_color: Some(ink), ..container::Style::default() }
}

/// The block: `root`, the root's name, `label` and the notes `tones` over `colours`; `on` it sounds (framed and
/// glowing, at `glow`), `hot` the pointer is on it (a thinner frame); the names as `look` has them.
pub fn bright_block<'a>(
    root: String,
    label: Element<'a, Message>,
    tones: &[u8],
    colours: &Colours,
    (on, glow, hot): (bool, f32, bool),
    size: (f32, f32),
    look: &BrightLook,
) -> Element<'a, Message> {
    let r = look.round;
    let (left, pad) = (root_w(size), name_pad(size.0));
    let fill = row![filled(colours.root, border::left(r)).width(left), filled(colours.mix, border::right(r))];
    let names = if on || hot { 1.0 } else { 1.0 - DIM_NAMES * look.dim };
    let [root_ink, ink] = colours.inks(look.ink).map(|c| theme::fade(c, names));
    let root_size = name_px(size);
    let last = colours.roll.last().copied().unwrap_or(colours.pure);
    let notes = (0..tones.len()).map(|i| colours.roll.get(i).copied().unwrap_or(last)).collect();
    let notes = chord_roll(tones, notes, theme::sz(root_size * look.font));
    // (Larger, as far as its block holds it.)
    let root_size = (root_size * look.font).min(root_size.max(left * 0.72));
    let root = text(root).type_size(root_size).font(theme::weighted(look.root_weight)).wrapping(text::Wrapping::None);
    let words = row![
        container(root).center_x(left).center_y(Length::Fill).style(inked(root_ink)),
        container(label)
            .padding(Padding { left: pad, ..Padding::ZERO })
            .width(Length::Fill)
            .center_y(Length::Fill)
            .clip(true)
            .style(inked(ink)),
        container(notes).padding(Padding { left: ROLL_GAP, right: pad, ..Padding::ZERO }).center_y(Length::Fill),
    ];
    // The frame is in the mode's ink, to stand off the panel's ground too; lit it is wider.
    let (edge, width) = match (on, hot) {
        (true, _) => (theme::fade(theme::text(), 0.95 * glow), FRAME),
        (_, true) => (theme::fade(theme::text(), 0.8), 1.0),
        _ => (Color::TRANSPARENT, 0.0),
    };
    let frame = container(words)
        .width(Length::Fill)
        .height(Length::Fill)
        .style(move |_| container::Style { border: Border { color: edge, width, radius: r.into() }, ..container::Style::default() });
    let under = colours.root;
    let shadow = if on { Shadow { color: theme::fade(under, 0.8 * glow), offset: Vector::ZERO, blur_radius: 10.0 } } else { Shadow::default() };
    container(stack![fill, frame])
        .width(size.0)
        .height(size.1)
        .style(move |_| container::Style {
            background: on.then(|| under.into()),
            border: Border { radius: r.into(), ..Border::default() },
            shadow,
            ..container::Style::default()
        })
        .into()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::note_colour::System;
    use crate::model::super_chords::QUALITIES;
    use crate::model::theme::Mode;
    use crate::ui::note_colour;

    const GROUND: Color = Color::from_rgb(0.05, 0.04, 0.1);
    const RED: Color = Color::from_rgb(0.9, 0.2, 0.2);
    const BLUE: Color = Color::from_rgb(0.2, 0.3, 0.9);
    const GREEN: Color = Color::from_rgb(0.2, 0.8, 0.3);

    fn same(a: Color, b: Color) -> bool {
        (a.r - b.r).abs() + (a.g - b.g).abs() + (a.b - b.b).abs() < 1e-3
    }

    /// The colours of a chord mixed of its notes' own.
    fn own(notes: &[Color], accent: Color, steps: usize, near: f32, ground: Color, look: &BrightLook) -> Colours {
        Colours::new(notes, notes, accent, steps, near, ground, look)
    }

    /// Those of the chord of `tones` on `root` in `system`, as the sheet makes them.
    fn of(system: System, root: u8, tones: &[u8], steps: usize, near: f32, ground: Color, look: &BrightLook) -> Colours {
        let ink = |pc: u8| note_colour::treated(system, 1.0, pc);
        let notes: Vec<Color> = tones.iter().map(|t| ink(*t)).collect();
        let mix: Vec<Color> = tones.iter().map(|t| ink(system.mix_pc(root, *t))).collect();
        Colours::new(&notes, &mix, notes[0], steps, near, ground, look)
    }

    #[test]
    fn a_chromatic_chord_is_filled_as_its_like_by_fifths_and_not_grey() {
        in_both_modes(|mode| {
            let fill = |system: System, root: u8, stack: &[u8]| {
                let tones: Vec<u8> = stack.iter().map(|s| (root + s) % 12).collect();
                of(system, root, &tones, 0, 1.0, GROUND, &BrightLook::default())
            };
            for q in QUALITIES {
                // C as C; C# as G, a step round the wheel.
                for (chromatic, fifths) in [(0, 0), (1, 7), (2, 2), (5, 11)] {
                    let (a, b) = (fill(System::Chromatic, chromatic, q.stack), fill(System::Fifths, fifths, q.stack));
                    assert!(same(a.root, b.root) && same(a.mix, b.mix), "{mode:?} {}: {a:?} {b:?}", q.label);
                }
            }
            for stack in [&[0u8, 4, 7], &[0, 3, 7]] {
                for root in 0..12 {
                    let c = Oklch::of(fill(System::Chromatic, root, stack).mix).c;
                    let own: Vec<Color> = stack.iter().map(|s| note_colour::treated(System::Chromatic, 1.0, (root + s) % 12)).collect();
                    let was = Oklch::of(mixed(&own).unwrap()).c;
                    assert!(c > 0.07 && c > was, "{mode:?} {root}: {c}, of its own colours {was}");
                }
            }
            // The lines keep the notes' own colours (as far as they are told from the fill).
            let c = fill(System::Chromatic, 0, &[0, 4, 7]);
            for (line, pc) in c.roll.iter().zip([0, 4, 7]) {
                let want = note_colour::treated(System::Chromatic, 1.0, pc);
                assert!(same(*line, apart(want, c.mix)), "{mode:?} {pc}");
            }
        });
    }

    fn in_both_modes(f: impl Fn(Mode)) {
        for mode in [Mode::Dark, Mode::Light] {
            theme::scoped(theme::Palette::defaults(mode), || f(mode));
        }
    }

    #[test]
    fn the_root_the_mix_and_a_line_for_each_note() {
        let c = own(&[RED, BLUE, GREEN], RED, 0, 1.0, GROUND, &BrightLook::default());
        assert!(same(c.root, RED) && same(c.mix, mixed(&[RED, BLUE, GREEN]).unwrap()));
        assert!(c.roll.len() == 3 && same(c.roll[0], RED) && same(c.roll[1], BLUE) && same(c.roll[2], GREEN), "in the chord's order, the root too");
        // Not by note: the accent, its two parts apart, one line.
        let plain = own(&[], BLUE, 0, 1.0, GROUND, &BrightLook::default());
        assert!(same(plain.root, BLUE) && !same(plain.mix, BLUE) && plain.roll.len() == 1);
        // Held back it nears the ground, all of it.
        let near = |n: f32| {
            let c = own(&[GREEN, RED], GREEN, 0, n, GROUND, &BrightLook::default());
            [c.root, c.mix].map(|c| theme::contrast(c, GROUND))
        };
        assert!(near(1.0).iter().zip(near(0.45)).zip(near(0.27)).all(|((a, b), c)| *a > b && b > c && c > 1.0));
    }

    #[test]
    fn the_shade_deepens_with_complexity_and_stays_subtle() {
        let steps = |l: &str| complexity(0, QUALITIES.iter().find(|q| q.label == l).unwrap().stack);
        assert_eq!(["major", "minor", "sus4", "5", "quartal"].map(steps), [0; 5]);
        assert_eq!(["dim", "aug", "7", "add9", "m7b5", "9", "11", "13"].map(steps), [1, 1, 1, 1, 2, 2, 3, 4]);
        assert_eq!(complexity(9, &[9, 0, 3]), 1, "a dim on another root");
        in_both_modes(|mode| {
            for system in System::ALL {
                let table: [Color; 12] = std::array::from_fn(|pc| note_colour::treated(system, 1.0, pc as u8));
                for root in table {
                    assert_eq!(shade(root, 0, 1.0), root);
                    let l: Vec<f32> = (0..=4).map(|n| Oklch::of(shade(root, n, 1.0)).l).collect();
                    assert!(l.windows(2).all(|w| w[1] < w[0]), "{mode:?} {system:?}: {l:?}");
                    let (a, b) = (Oklch::of(root), Oklch::of(shade(root, 9, 1.0)));
                    // (At the edge of sRGB, a pure blue, the darker one has less chroma to have.)
                    assert!(a.l - b.l < 0.1 && b.c > 0.75 * a.c, "{mode:?} {system:?}: {a:?} {b:?}");
                    let hue = (a.h - b.h).abs();
                    assert!(a.c < 0.03 || hue.min(360.0 - hue) < 6.0, "{mode:?} {system:?}: {a:?} {b:?}");
                }
            }
        });
    }

    #[test]
    fn both_names_read_on_every_fill() {
        in_both_modes(|mode| {
            let ground = theme::panel_ground();
            for system in System::ALL {
                for (root, q) in (0..12u8).flat_map(|r| QUALITIES.iter().map(move |q| (r, q))) {
                    let tones: Vec<u8> = q.stack.iter().map(|s| (root + s) % 12).collect();
                    for near in [1.0, 0.45, 0.27] {
                        let c = of(system, root, &tones, complexity(root, &tones), near, ground, &BrightLook::default());
                        let [a, b] = c.inks(Ink::Contrast);
                        let (a, b) = (theme::contrast(theme::over(a, c.root), c.root), theme::contrast(b, c.mix));
                        assert!(a >= 3.0 && b >= 4.0, "{mode:?} {system:?} {root} {} at {near}: {a} {b}", q.label);
                    }
                }
            }
        });
    }

    #[test]
    fn the_shades_go_from_none_to_clearly_visible_and_a_fixed_ink_is_kept() {
        let with = |root_shade: f32, mix_shade: f32, steps: usize| {
            own(&[RED, BLUE, GREEN], RED, steps, 1.0, GROUND, &BrightLook { root_shade, mix_shade, ..BrightLook::default() })
        };
        let plain = with(0.0, 0.0, 4);
        assert!(same(plain.root, RED) && same(plain.mix, mixed(&[RED, BLUE, GREEN]).unwrap()));
        assert_eq!(with(1.0, 0.0, 4), own(&[RED, BLUE, GREEN], RED, 4, 1.0, GROUND, &BrightLook::default()));
        let l = |c: Color| Oklch::of(c).l;
        let most = with(5.0, 5.0, 4);
        assert!(l(plain.root) - l(most.root) > 0.25 && l(plain.mix) - l(most.mix) > 0.25);
        assert!(with(5.0, 5.0, 0) == plain, "a plain triad has nothing to shade");
        let [a, b] = plain.inks(Ink::Fixed(BLUE));
        assert!(same(a, BLUE) && b == BLUE);
        let dim = BrightLook { dim: 1.0, ..BrightLook::default() };
        assert!((dim.kept(1.0) - 0.15).abs() < 1e-6 && dim.kept(0.45) < 0.1 && BrightLook::default().kept(0.45) == 0.45);
    }

    #[test]
    fn the_name_is_left_without_its_root() {
        let rest = [("C", "maj"), ("F#", "maj"), ("Bbm", "m"), ("Bdim", "dim"), ("Gsus2", "sus2"), ("E7", "7"), ("Dbmaj7", "maj7"), ("F#m7b5", "m7b5"), ("A5", "5")];
        for (name, want) in rest {
            assert_eq!(rest_name(name, 0), want, "{name}");
        }
    }

    #[test]
    fn the_root_is_spelled_as_in_the_name_and_its_block_holds_it() {
        let named = [("F#m7b5", "F#"), ("Bbsus4", "Bb"), ("Bdim", "B"), ("Dbmaj9", "Db"), ("C", "C")];
        assert!(named.iter().all(|(n, r)| root_name(Some(n), 0) == *r));
        assert_eq!(root_name(None, 6), NOTE_NAMES[6]);
        assert_eq!(root_w((107.0, 26.0)), 26.0, "square where there is room");
        let (left, name) = (root_w((47.0, 20.0)), name_w((47.0, 20.0), &BrightLook::default()));
        assert!(left >= 16.0 && name >= 10.0, "at the least window: {left} {name}");
        let big = BrightLook { font: 1.6, ..BrightLook::default() };
        assert!(name_w((107.0, 26.0), &big) < name_w((107.0, 26.0), &BrightLook::default()), "bigger notes leave less");
    }

    /// The angle between two hues.
    fn turn(a: f32, b: f32) -> f32 {
        let d = (a - b).rem_euclid(360.0);
        d.min(360.0 - d)
    }

    #[test]
    fn a_dark_tint_has_its_lightness_its_hue_and_all_the_chroma_there_is() {
        for system in System::ALL {
            for root in (0..12).map(|pc| note_colour::treated(system, 1.0, pc)) {
                let from = Oklch::of(root);
                let mut last = 0.0;
                for i in 0..=10 {
                    let amount = i as f32 / 10.0;
                    let c = dark_tint(root, amount);
                    assert!([c.r, c.g, c.b].iter().all(|v| (0.0..=1.0).contains(v)));
                    let o = Oklch::of(c);
                    assert!((o.l - (TINT_L[0] + (TINT_L[1] - TINT_L[0]) * amount)).abs() < 0.01, "{root:?} {amount}: {o:?}");
                    assert!(o.l > last, "monotonic");
                    last = o.l;
                    if from.c > 0.03 && warm_turn(from.h) == 0.0 {
                        assert!(turn(o.h, from.h) < 4.0, "{root:?} {amount}: {from:?} {o:?}");
                    }
                    // Not less colour than there is: a bit more of it would not be in sRGB.
                    assert!(o.c > from.c - 0.01 || Oklch::of(Oklch { c: o.c + 0.012, ..o }.fitted()).c < o.c + 0.006, "{root:?} {amount}: {o:?}");
                }
            }
        }
    }

    #[test]
    fn yellows_darken_to_amber_not_to_olive() {
        for (r, g, b) in [(1.0, 1.0, 0.0), (0.95, 0.85, 0.1), (0.8, 0.8, 0.05), (1.0, 0.9, 0.4)] {
            let yellow = Color::from_rgb(r, g, b);
            for amount in [0.0, 0.5, 1.0] {
                let (from, c) = (Oklch::of(yellow), dark_tint(yellow, amount));
                let to = Oklch::of(c);
                assert!(to.h < from.h - 15.0 && (45.0..85.0).contains(&to.h), "{yellow:?} {amount}: {from:?} {to:?}");
                assert!(c.r > c.g && c.g >= c.b, "red leads, not green: {c:?}");
            }
        }
        // It tapers off, and hues keep their order.
        let turned: Vec<f32> = (0..360).map(|h| h as f32 - warm_turn(h as f32)).collect();
        assert!(turned.windows(2).all(|w| w[1] > w[0]));
        assert!([0.0, 30.0, 60.0, 142.0, 200.0, 265.0, 300.0].iter().all(|h| warm_turn(*h) == 0.0));
    }

    /// For looking at: every note colour and its dark tints, as hex.
    #[test]
    #[ignore = "prints a table"]
    fn print_the_dark_tints() {
        let hex = crate::ui::palette::hex;
        for system in System::ALL {
            for c in (0..12).map(|pc| note_colour::treated(system, 1.0, pc)) {
                println!("tint {system:?} {} {} {} {}", hex(c), hex(dark_tint(c, 0.0)), hex(dark_tint(c, 0.4)), hex(dark_tint(c, 1.0)));
            }
        }
    }

    #[test]
    fn the_names_flip_at_the_threshold_to_the_roots_dark_tint() {
        let c = own(&[GREEN, BLUE], GREEN, 0, 1.0, GROUND, &BrightLook::default());
        let (root, mix) = (Oklch::of(c.root).l, Oklch::of(c.mix).l);
        assert!(root > mix);
        // (The root's name is a little see-through.)
        let inks = |flip: f32| c.inks(Ink::Tinted { tint: 0.5, flip }).map(|c| Color { a: 1.0, ..c });
        let dark = dark_tint(GREEN, 0.5);
        assert_eq!(inks(root + 0.01), [Color::WHITE; 2]);
        assert_eq!(inks((root + mix) / 2.0), [dark, Color::WHITE], "each by what it is on");
        assert_eq!(inks(mix - 0.01), [dark; 2]);
        assert_eq!(c.inks(Ink::Contrast).map(|c| Color { a: 1.0, ..c }), [theme::ink_on(c.root), theme::ink_on(c.mix)]);
    }

    #[test]
    fn every_notes_line_is_told_from_its_ground() {
        assert!(same(apart(RED, BLUE), RED), "as it is where it is far enough");
        in_both_modes(|mode| {
            for system in System::ALL {
                for (root, q) in (0..12u8).flat_map(|r| QUALITIES.iter().map(move |q| (r, q))) {
                    let tones: Vec<u8> = q.stack.iter().map(|s| (root + s) % 12).collect();
                    let c = of(system, root, &tones, complexity(root, &tones), 1.0, theme::panel_ground(), &BrightLook::default());
                    for line in &c.roll {
                        let (a, b) = (Oklch::of(*line), Oklch::of(c.mix));
                        let at = |o: Oklch| (o.l, o.c * o.h.to_radians().cos(), o.c * o.h.to_radians().sin());
                        let (a, b) = (at(a), at(b));
                        let far = ((a.0 - b.0).powi(2) + (a.1 - b.1).powi(2) + (a.2 - b.2).powi(2)).sqrt();
                        assert!(far > 0.12, "{mode:?} {system:?} {root} {}: {far}", q.label);
                    }
                }
            }
        });
    }
}
