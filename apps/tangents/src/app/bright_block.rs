//! The bright chord block: a chord's button filled with its notes' colours (the chord sheet's
//! "bright"; the chord panel's matrix can take it too, see `Tangents::matrix_block`). On the left
//! a square-ish block of the root's colour with the root's name, a shade darker the more complex
//! the chord; the rest is the notes' colours mixed, the chord's name on it, underlined by a
//! segment in the colour of each note over the root. Solid fills all of them.

use super::Message;
use crate::model::scales::NOTE_NAMES;
use crate::ui::note_colour::blend;
use crate::ui::oklch::Oklch;
use crate::ui::theme::{self, Typeset as _};
use iced::border::{self, Radius};
use iced::widget::{Row, column, container, row, space, stack, text};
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

/// How complex a chord of these `tones` (pitch classes) on `root` is: a step for each past
/// three, and one for a fifth lowered or raised (dim, aug).
pub fn complexity(root: u8, tones: &[u8]) -> usize {
    let has = |interval: u8| tones.iter().any(|t| (t + 12 - root % 12) % 12 == interval);
    tones.len().saturating_sub(3) + usize::from(!has(7) && ((has(3) && has(6)) || (has(4) && has(8))))
}

/// The root's colour `steps` of complexity on: a little darker and duller each, up to [`STEPS`].
pub fn shade(root: Color, steps: usize) -> Color {
    if steps == 0 {
        return root;
    }
    let (o, n) = (Oklch::of(root), steps.min(STEPS) as f32);
    Oklch { l: (o.l - STEP_L * n).max(0.0), c: o.c * (1.0 - STEP_C * n), ..o }.clamped()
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
    /// The underline's segments, left to right.
    pub line: Vec<Color>,
}

impl Colours {
    /// The colours of a chord of `notes`, the root first (none: `accent`, not coloured by note),
    /// `steps` complex, `near` of them kept over `ground`.
    pub fn new(notes: &[Color], accent: Color, steps: usize, near: f32, ground: Color) -> Colours {
        let kept = |c: Color| theme::mix(ground, c, near);
        let (root, mix, line) = match notes.split_first() {
            Some((root, over)) => (*root, mixed(notes).unwrap_or(*root), over.iter().map(|c| kept(*c)).collect()),
            None => (accent, theme::mix(ground, accent, PLAIN_MIX), vec![kept(accent)]),
        };
        Colours { root: kept(shade(root, steps)), mix: kept(mix), line }
    }

    /// The root's name's ink and the chord's.
    pub fn inks(&self) -> [Color; 2] {
        [theme::fade(theme::ink_on(self.root), ROOT_NAME), theme::ink_on(self.mix)]
    }
}

fn name_pad(w: f32) -> f32 {
    if w < NARROW { NAME_PAD_NARROW } else { NAME_PAD }
}

/// The root's block's width in a cell of `size`, and the room for the chord's name after it.
pub fn widths(size: (f32, f32)) -> (f32, f32) {
    let left = size.1.min(size.0 * ROOT_SHARE).round();
    (left, size.0 - left - name_pad(size.0))
}

/// The root's name as the chord's `name` spells it (none, or not a note's: the plain one).
pub fn root_name(name: Option<&str>, root: u8) -> String {
    let plain = || NOTE_NAMES[usize::from(root % 12)].to_string();
    let Some(n) = name.filter(|n| n.starts_with(|c: char| ('A'..='G').contains(&c))) else { return plain() };
    let end = 1 + n[1..].chars().take_while(|c| matches!(c, '#' | 'b')).map(char::len_utf8).sum::<usize>();
    n[..end].to_string()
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

/// The block: `root`, the root's name, and `label` over `colours`; `on` it sounds (framed and
/// glowing, at `glow`), `hot` the pointer is on it (a thinner frame).
pub fn bright_block<'a>(
    root: String,
    label: Element<'a, Message>,
    colours: &Colours,
    (on, glow, hot): (bool, f32, bool),
    size: (f32, f32),
) -> Element<'a, Message> {
    let r = theme::BLOCK_RADIUS;
    let (left, name_w) = widths(size);
    // (Lit, the frame lies over its lower part.)
    let line_h = (size.1 * 0.14).round().clamp(3.0, 5.0) + if on { FRAME } else { 0.0 };
    let n = colours.line.len();
    let line = Row::with_children(colours.line.iter().enumerate().map(|(i, c)| {
        let corner = if i + 1 == n { border::bottom_right(r) } else { 0.0.into() };
        filled(*c, corner).into()
    }));
    let right = stack![filled(colours.mix, border::right(r)), column![space().height(Length::Fill), line.height(line_h)]];
    let fill = row![filled(colours.root, border::left(r)).width(left), right.width(Length::Fill).height(Length::Fill)];
    let [root_ink, ink] = colours.inks();
    let root_size = if name_w < 44.0 { theme::CAPTION } else { theme::TEXT_SM };
    let root = text(root).type_size(root_size).wrapping(text::Wrapping::None);
    let words = row![
        container(root).center_x(left).center_y(Length::Fill).style(inked(root_ink)),
        container(label)
            .padding(Padding { left: name_pad(size.0), ..Padding::ZERO })
            .width(Length::Fill)
            .center_y(Length::Fill)
            .clip(true)
            .style(inked(ink)),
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

    fn in_both_modes(f: impl Fn(Mode)) {
        for mode in [Mode::Dark, Mode::Light] {
            theme::scoped(theme::Palette::defaults(mode), || f(mode));
        }
    }

    #[test]
    fn the_root_the_mix_and_a_segment_for_each_other_note() {
        let c = Colours::new(&[RED, BLUE, GREEN], RED, 0, 1.0, GROUND);
        assert!(same(c.root, RED) && same(c.mix, mixed(&[RED, BLUE, GREEN]).unwrap()));
        assert!(c.line.len() == 2 && same(c.line[0], BLUE) && same(c.line[1], GREEN), "in the chord's order, the root left out");
        // Not by note: the accent, its two parts apart, one line.
        let plain = Colours::new(&[], BLUE, 0, 1.0, GROUND);
        assert!(same(plain.root, BLUE) && !same(plain.mix, BLUE) && plain.line.len() == 1);
        // Held back it nears the ground, all of it.
        let near = |n: f32| {
            let c = Colours::new(&[GREEN, RED], GREEN, 0, n, GROUND);
            [c.root, c.mix, c.line[0]].map(|c| theme::contrast(c, GROUND))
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
                    assert_eq!(shade(root, 0), root);
                    let l: Vec<f32> = (0..=4).map(|n| Oklch::of(shade(root, n)).l).collect();
                    assert!(l.windows(2).all(|w| w[1] < w[0]), "{mode:?} {system:?}: {l:?}");
                    let (a, b) = (Oklch::of(root), Oklch::of(shade(root, 9)));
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
                    let notes: Vec<Color> = tones.iter().map(|t| note_colour::treated(system, 1.0, *t)).collect();
                    for near in [1.0, 0.45, 0.27] {
                        let c = Colours::new(&notes, notes[0], complexity(root, &tones), near, ground);
                        let [a, b] = c.inks();
                        let (a, b) = (theme::contrast(theme::over(a, c.root), c.root), theme::contrast(b, c.mix));
                        assert!(a >= 3.0 && b >= 4.0, "{mode:?} {system:?} {root} {} at {near}: {a} {b}", q.label);
                    }
                }
            }
        });
    }

    #[test]
    fn the_root_is_spelled_as_in_the_name_and_its_block_holds_it() {
        let named = [("F#m7b5", "F#"), ("Bbsus4", "Bb"), ("Bdim", "B"), ("Dbmaj9", "Db"), ("C", "C")];
        assert!(named.iter().all(|(n, r)| root_name(Some(n), 0) == *r));
        assert_eq!(root_name(None, 6), NOTE_NAMES[6]);
        assert_eq!(widths((107.0, 26.0)).0, 26.0, "square where there is room");
        let (left, name) = widths((47.0, 20.0));
        assert!(left >= 16.0 && name >= 24.0, "at the least window: {left} {name}");
    }
}
