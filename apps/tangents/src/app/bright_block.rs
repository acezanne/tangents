//! The bright chord block: a chord's button filled with its notes' colours (the chord sheet's
//! "bright"; the chord panel's matrix can take it too, see `Tangents::matrix_block`). Along the
//! bottom a strip of the root's colour; above it, left to right, the root's again, then a blend
//! to all the notes' mixed, which on the right parts into a band per note, the lowest at the
//! bottom, each fading in from the mix.

use super::Message;
use super::chords::BLOCK_FOOT;
use crate::ui::note_colour::blend;
use crate::ui::theme;
use iced::widget::{Column, column, container, row, space, stack};
use iced::{Background, Border, Color, Element, Length, Padding, Radians, Shadow, Vector, gradient};

/// The strip's height.
const STRIP_H: f32 = BLOCK_FOOT / 2.0 + 1.0;
/// Where the root's colour starts to blend and where it has reached the mix; the bands start
/// there too (shares of the width).
const ROOT_TO: f32 = 0.25;
const MIX_AT: f32 = 0.75;
/// Where in its length a band has its note's colour alone.
const BAND_FULL: f32 = 0.6;

/// The words' least contrast on the body.
const LEAST: f32 = 3.0;

/// A bright block's colours, opaque.
#[derive(Clone, Debug, PartialEq)]
pub struct Colours {
    /// The strip's and the left's.
    pub root: Color,
    pub mix: Color,
    /// The bands', the lowest note first (none: one colour all over).
    pub bands: Vec<Color>,
    /// The words': of the two inks the one that reads better on all of the body.
    pub ink: Color,
}

impl Colours {
    /// The colours of a chord on `root` with the notes `inks`, `near` of them kept over `ground`.
    pub fn new(root: Color, inks: &[Color], near: f32, ground: Color) -> Colours {
        let kept = |c: Color| theme::mix(ground, c, near);
        let mix = mixed(inks).unwrap_or(root);
        let mut c = Colours { root: kept(root), mix: kept(mix), bands: inks.iter().map(|c| kept(*c)).collect(), ink: Color::WHITE };
        let [light, dark] = theme::inks();
        c.ink = if c.reads(light) >= c.reads(dark) { light } else { dark };
        if c.reads(c.ink) < LEAST {
            // Neither ink reads from the root's colour to the mix: the root's own, and the mix
            // moved away from it by the least that does.
            c.ink = theme::ink_on(c.root);
            let away = if c.ink == light { dark } else { light };
            for _ in 0..20 {
                if c.reads(c.ink) >= LEAST {
                    break;
                }
                c.mix = theme::mix(c.mix, away, 0.04);
            }
        }
        c
    }

    /// The contrast of words in `ink` at their worst place on the body.
    fn reads(&self, ink: Color) -> f32 {
        self.body().iter().map(|(_, c)| theme::contrast(ink, *c)).fold(f32::MAX, f32::min)
    }

    /// The body's stops across the whole width, the bands left out: a few steps on the way, so
    /// the blend is as clean as the colours' own.
    pub fn body(&self) -> [(f32, Color); 6] {
        let at = |t: f32| (ROOT_TO + (MIX_AT - ROOT_TO) * t, blend(self.root, self.mix, t));
        [(0.0, self.root), (ROOT_TO, self.root), at(0.33), at(0.67), (MIX_AT, self.mix), (1.0, self.mix)]
    }
}

/// The even mix of `inks` (each next one blended in at its share).
pub fn mixed(inks: &[Color]) -> Option<Color> {
    let (first, rest) = inks.split_first()?;
    Some(rest.iter().enumerate().fold(*first, |m, (i, c)| blend(m, *c, 1.0 / (i + 2) as f32)))
}

fn across(stops: &[(f32, Color)]) -> Background {
    let g = gradient::Linear::new(Radians(std::f32::consts::FRAC_PI_2));
    Background::Gradient(stops.iter().fold(g, |g, (o, c)| g.add_stop(*o, *c)).into())
}

fn filled<'a>(b: Background, radius: iced::border::Radius) -> container::Container<'a, Message> {
    container(space()).width(Length::Fill).height(Length::Fill).style(move |_| container::Style {
        background: Some(b),
        border: Border { radius, ..Border::default() },
        ..container::Style::default()
    })
}

/// The block: `label` over `colours`; `on` it sounds (framed and glowing, at `glow`),
/// `hot` the pointer is on it (a thinner frame).
pub fn bright_block<'a>(
    label: Element<'a, Message>,
    colours: &Colours,
    (on, glow, hot): (bool, f32, bool),
    size: (f32, f32),
) -> Element<'a, Message> {
    let r = theme::BLOCK_RADIUS;
    let (root, ink) = (colours.root, colours.ink);
    let body = filled(across(&colours.body()), iced::border::top(r));
    let n = colours.bands.len();
    let mut bands = Column::new();
    for (i, c) in colours.bands.iter().enumerate().rev() {
        let corner = if i + 1 == n { iced::border::top_right(r) } else { 0.0.into() };
        bands = bands.push(filled(across(&[(0.0, colours.mix), (BAND_FULL, *c), (1.0, *c)]), corner));
    }
    let share = |s: f32| Length::FillPortion((s * 100.0) as u16);
    let bands = row![space().width(share(MIX_AT)), container(bands).width(share(1.0 - MIX_AT))];
    let fill = column![stack![body, bands].width(Length::Fill).height(Length::Fill), filled(root.into(), iced::border::bottom(r)).height(STRIP_H)];
    // The frame over the fill, in the mode's ink (it stands off the panel's ground too); lit it stands out by its width and the glow too.
    let (edge, width) =
        if on { (theme::fade(theme::text(), 0.95 * glow), 2.0) } else { (theme::fade(theme::text(), if hot { 0.8 } else { 0.0 }), 1.0) };
    let words = container(label).center(Length::Fill).padding(Padding { bottom: STRIP_H, ..Padding::ZERO }).style(move |_| container::Style {
        text_color: Some(ink),
        border: Border { color: edge, width, radius: r.into() },
        ..container::Style::default()
    });
    let shadow = if on { Shadow { color: theme::fade(root, 0.8 * glow), offset: Vector::ZERO, blur_radius: 10.0 } } else { Shadow::default() };
    container(stack![fill, words])
        .width(size.0)
        .height(size.1)
        .style(move |_| container::Style {
            background: on.then(|| root.into()),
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
    use crate::ui::note_colour;
    use crate::ui::oklch::Oklch;

    const GROUND: Color = Color::from_rgb(0.05, 0.04, 0.1);
    const RED: Color = Color::from_rgb(0.9, 0.2, 0.2);
    const BLUE: Color = Color::from_rgb(0.2, 0.3, 0.9);
    const GREEN: Color = Color::from_rgb(0.2, 0.8, 0.3);

    #[test]
    fn root_then_the_mix_then_a_band_a_note() {
        let c = Colours::new(RED, &[RED, BLUE, GREEN], 1.0, GROUND);
        let same = |a: Color, b: Color| (a.r - b.r).abs() + (a.g - b.g).abs() + (a.b - b.b).abs() < 1e-3;
        assert!(same(c.root, RED) && c.bands.len() == 3);
        assert!(c.bands.iter().zip([RED, BLUE, GREEN]).all(|(a, b)| same(*a, b)), "the lowest first");
        let s = c.body();
        assert_eq!((s[0], s[1]), ((0.0, c.root), (0.25, c.root)), "a quarter the root's");
        assert_eq!((s[4], s[5]), ((0.75, c.mix), (1.0, c.mix)), "the mix under the bands");
        assert!(s.windows(2).all(|w| w[0].0 < w[1].0));
        // The mix is even, whatever the order.
        let (a, b) = (Oklch::of(c.mix), Oklch::of(mixed(&[GREEN, RED, BLUE]).unwrap()));
        assert!((a.l - b.l).abs() < 0.02 && (a.c - b.c).abs() < 0.03, "{a:?} {b:?}");
        assert_eq!(mixed(&[]), None);
    }

    #[test]
    fn without_note_colours_it_is_one_colour_and_held_back_it_nears_the_ground() {
        let c = Colours::new(BLUE, &[], 1.0, GROUND);
        assert!(c.bands.is_empty() && c.mix == c.root);
        let near = |n: f32| theme::contrast(Colours::new(GREEN, &[GREEN, RED], n, GROUND).root, GROUND);
        assert!(near(1.0) > near(0.45) && near(0.45) > near(0.27) && near(0.27) > 1.0);
    }

    /// Every triad and seventh reads in every system, in both modes, at full and held back.
    #[test]
    fn the_name_reads_on_every_fill() {
        use crate::model::theme::Mode;
        for mode in [Mode::Dark, Mode::Light] {
            theme::scoped(theme::Palette::defaults(mode), || {
                let ground = theme::panel_ground();
                for system in System::ALL {
                    for (root, stack) in (0..12u8).flat_map(|r| [[0, 4, 7, 11], [0, 3, 7, 10], [0, 3, 6, 9]].map(|s| (r, s))) {
                        let inks = stack.map(|s| note_colour::treated(system, 1.0, (root + s) % 12));
                        for near in [1.0, 0.45, 0.27] {
                            let c = Colours::new(inks[0], &inks, near, ground);
                            let worst = c.reads(c.ink);
                            assert!(worst >= LEAST, "{mode:?} {system:?} {root} {stack:?} at {near}: {worst}");
                        }
                    }
                }
            });
        }
    }
}
