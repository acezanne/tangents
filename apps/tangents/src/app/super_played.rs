//! The chord sheet's "played" row, over its scratchpad: every chord played in the sheet, in order,
//! the newest on the right; by a click or by "play on hover", from the grid, the scratchpad or a
//! progression row (a row going round is not collected, nor a chord played again from here, which
//! would move the row under the pointer). One the same as the last is not entered twice.
//!
//! The chips are the scratchpad's. As the row fills they shrink together, down to their words and
//! a little padding; then the oldest leave to the left, and the wheel or an arrow at either edge
//! goes back and forth, a whole chip at a time. A new chord brings the newest back into view.
//!
//! Kept while the app runs, the piano room's apart from the project's (another project's begins
//! empty); in no file and no undo step.

use super::chord_panel::PAD_W;
use super::super_matrix::{From, SuperMsg};
use super::super_view::{PAD_H, msg, pressed, tray_style};
use super::{Message, Tangents};
use crate::model::chords::Abs;
use crate::ui::icons::Icon;
use crate::ui::menu::{self, caption};
use crate::ui::theme::{self, Typeset as _};
use iced::mouse::ScrollDelta;
use iced::widget::{Row, column, container, mouse_area, row, space, stack, text};
use iced::{Alignment, Element, Length};
use std::collections::VecDeque;
use std::ops::Range;

/// The most chords kept.
pub const MOST: usize = 300;
/// Between two chips; the tray's sides; an edge's fade under its arrow.
const GAP: f32 = 4.0;
const TRAY: f32 = 5.0;
const FADE_W: f32 = 34.0;
/// Points of a trackpad's scroll a chip.
const SCROLL_CHIP: f32 = 40.0;

/// The chords played, oldest first, and how many of the newest are out of view to the right.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Played {
    pub chords: VecDeque<Abs>,
    pub back: usize,
    frac: f32,
}

impl Played {
    pub fn push(&mut self, a: Abs) {
        if self.chords.back().is_some_and(|l| l.same(&a)) {
            return;
        }
        if self.chords.len() >= MOST {
            self.chords.pop_front();
        }
        self.chords.push_back(a);
        (self.back, self.frac) = (0, 0.0);
    }

    /// `chips` further back (negative: towards the newest), at the most `most`.
    pub fn step(&mut self, chips: f32, most: usize) {
        // (The row may have become wider since.)
        self.back = self.back.min(most);
        self.frac += chips;
        let whole = self.frac.trunc();
        self.frac -= whole;
        let to = self.back as f32 + whole;
        // (At an end nothing is left over, so the way back begins at once.)
        if to <= 0.0 && self.frac < 0.0 || to >= most as f32 && self.frac > 0.0 {
            self.frac = 0.0;
        }
        self.back = to.clamp(0.0, most as f32) as usize;
    }
}

/// The chips' widths in a row `w` wide, `least` the least of each: all [`PAD_W`] while they fit
/// so, then all as much nearer their least as it takes, never under it.
pub fn widths(least: &[f32], w: f32) -> Vec<f32> {
    let room = w - GAP * least.len().saturating_sub(1) as f32;
    let full = |l: f32| l.max(PAD_W);
    let (small, large) = least.iter().fold((0.0, 0.0), |(s, l), x| (s + x, l + full(*x)));
    let k = if large <= room { 1.0 } else { ((room - small) / (large - small).max(0.01)).clamp(0.0, 1.0) };
    least.iter().map(|l| l + (full(*l) - l) * k).collect()
}

/// How many of `widths` fit in `w`, one at the least.
fn fits(widths: impl Iterator<Item = f32>, w: f32) -> usize {
    let mut x = -GAP;
    widths
        .take_while(|c| {
            x += c + GAP;
            x <= w + 0.5
        })
        .count()
        .max(1)
}

/// How far back a row `w` wide goes: its oldest chip at the left then.
pub fn furthest(widths: &[f32], w: f32) -> usize {
    widths.len().saturating_sub(fits(widths.iter().copied(), w))
}

/// The chips in view in a row `w` wide, `back` of the newest out of it.
pub fn in_view(widths: &[f32], w: f32, back: usize) -> Range<usize> {
    if widths.is_empty() {
        return 0..0;
    }
    let end = widths.len() - back.min(furthest(widths, w));
    end - fits(widths[..end].iter().rev().copied(), w)..end
}

/// A turn of the wheel in chips: up or left goes back.
pub fn turned(d: ScrollDelta) -> f32 {
    let main = |x: f32, y: f32| if x.abs() > y.abs() { x } else { y };
    match d {
        ScrollDelta::Lines { x, y } => main(x, y),
        ScrollDelta::Pixels { x, y } => main(x, y) / SCROLL_CHIP,
    }
}

/// An edge with more behind it: faded, a small arrow on it.
fn edge<'a>(left: bool, chips: f32) -> Element<'a, Message> {
    let arrow = menu::icon_button(if left { Icon::ChevronLeft } else { Icon::ChevronRight }, 11.0, Some(msg(SuperMsg::Back(chips))), false);
    let fade = container(arrow).width(FADE_W).height(Length::Fill).center_y(Length::Fill).style(move |_| {
        let (ground, clear) = (theme::secondary_bg(), theme::fade(theme::secondary_bg(), 0.0));
        let ends = if left { [ground, clear] } else { [clear, ground] };
        let g = iced::gradient::Linear::new(iced::Radians(std::f32::consts::FRAC_PI_2)).add_stop(0.0, ends[0]);
        let g = g.add_stop(0.5, theme::fade(ground, 0.85)).add_stop(1.0, ends[1]);
        container::Style { background: Some(g.into()), ..container::Style::default() }
    });
    let fade = if left { fade.align_left(FADE_W) } else { fade.align_right(FADE_W) };
    fade.into()
}

impl Tangents {
    /// The row of what the sheet is attached to.
    pub(super) fn super_played(&self) -> &Played {
        &self.super_ui.played[usize::from(self.super_in_room())]
    }

    /// `a` played from `src`.
    pub(super) fn super_collect(&mut self, src: &From, a: Abs) {
        if !matches!(src, From::Played(_)) {
            let room = usize::from(self.super_in_room());
            self.super_ui.played[room].push(a);
        }
    }

    /// The chips' widths, and the row's.
    fn played_layout(&self, inner: f32) -> (Vec<f32>, f32) {
        let w = inner - 2.0 * TRAY;
        let least: Vec<f32> = self.super_played().chords.iter().map(|a| self.super_least(a)).collect();
        (widths(&least, w), w)
    }

    /// The row moved by `chips`.
    pub(super) fn super_back(&mut self, chips: f32) {
        let (widths, w) = self.played_layout(self.super_inner());
        let room = usize::from(self.super_in_room());
        self.super_ui.played[room].step(chips, furthest(&widths, w));
    }

    pub(super) fn super_played_row(&self, inner: f32) -> Element<'_, Message> {
        let p = self.super_played();
        let (widths, w) = self.played_layout(inner);
        let most = furthest(&widths, w);
        let view = in_view(&widths, w, p.back);
        let lit = self.super_lit();
        let mut chips = Row::new().spacing(GAP).align_y(Alignment::Center);
        for i in view.clone() {
            let (a, cw) = (&p.chords[i], widths[i]);
            let src = From::Played(i);
            let hot = self.super_ui.hover.as_ref() == Some(&src);
            let b = self.super_block(a, (cw, PAD_H), lit.as_ref().is_some_and(|l| l.same(a)), hot);
            chips = chips.push(pressed(container(b).width(cw).height(PAD_H).into(), src));
        }
        if p.chords.is_empty() {
            chips = chips.push(text("the chords you play here collect in this row").type_size(theme::CAPTION).color(theme::text_faint()));
        }
        // (Full, it ends at the newest: what is left over is at the left, under the fade.)
        let chips = container(chips).width(Length::Fill).height(Length::Fill).center_y(Length::Fill).clip(true);
        let chips = if view.start > 0 { chips.align_right(Length::Fill) } else { chips };
        let step = (view.len() / 2).max(1) as f32;
        let left = if view.start > 0 { edge(true, step) } else { space().into() };
        let right = if view.end < widths.len() { edge(false, -step) } else { space().into() };
        let edges = row![left, space().width(Length::Fill), right];
        let tray = container(stack![container(chips).padding([0.0, TRAY]), edges]).width(Length::Fill).height(PAD_H + 8.0).clip(true).style(tray_style(false));
        let mut tray = mouse_area(tray);
        if most > 0 {
            tray = tray.on_scroll(|d| msg(SuperMsg::Back(turned(d))));
        }
        column![caption("played"), tray].spacing(4).into()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::chords::Kind;

    fn chord(root: u8) -> Abs {
        Abs { root: root % 12, kind: Kind::Triad, stack: vec![0, 4, 7], implied: None }
    }

    #[test]
    fn chips_are_full_then_shrink_together_to_their_least() {
        let least = [20.0, 40.0, 30.0];
        let sum = |v: &[f32]| v.iter().sum::<f32>() + GAP * (v.len() - 1) as f32;
        assert_eq!(widths(&least, 1000.0), [PAD_W; 3]);
        let w = widths(&least, 150.0);
        assert!((sum(&w) - 150.0).abs() < 0.01, "it fills the row: {w:?}");
        assert!(w.iter().zip(&least).all(|(w, l)| w > l && *w < PAD_W));
        assert_eq!(widths(&least, 50.0), least);
        assert!(widths(&[], 50.0).is_empty());
    }

    #[test]
    fn past_that_the_oldest_leave_and_come_back() {
        let w = [30.0; 10];
        // Three and their gaps take 98.
        assert_eq!((furthest(&w, 100.0), in_view(&w, 100.0, 0)), (7, 7..10));
        assert_eq!(in_view(&w, 100.0, 2), 5..8);
        assert_eq!(in_view(&w, 100.0, 7), 0..3);
        assert_eq!(in_view(&w, 100.0, 99), 0..3, "no further");
        assert_eq!((furthest(&w, 400.0), in_view(&w, 400.0, 5)), (0, 0..10), "all fit");
        assert_eq!(in_view(&[], 100.0, 3), 0..0);
    }

    #[test]
    fn the_wheel_goes_by_whole_chips_and_a_new_chord_to_the_newest() {
        let mut p = Played::default();
        (0..12).for_each(|r| p.push(chord(r)));
        p.step(turned(ScrollDelta::Lines { x: 0.0, y: 2.0 }), 7);
        assert_eq!(p.back, 2);
        p.step(turned(ScrollDelta::Pixels { x: 30.0, y: 1.0 }), 7);
        assert_eq!(p.back, 2, "not yet a chip");
        p.step(turned(ScrollDelta::Pixels { x: 30.0, y: 1.0 }), 7);
        assert_eq!(p.back, 3);
        p.step(50.0, 7);
        assert_eq!(p.back, 7);
        p.step(-1.0, 7);
        assert_eq!(p.back, 6);
        p.push(chord(11));
        assert_eq!((p.chords.len(), p.back), (12, 6), "the last again: nothing");
        p.push(chord(3));
        assert_eq!((p.chords.len(), p.back), (13, 0));
    }

    #[test]
    fn the_oldest_go_past_the_most() {
        let mut p = Played::default();
        (0..MOST + 5).for_each(|i| p.push(chord((i % 12) as u8)));
        assert_eq!(p.chords.len(), MOST);
        assert!(p.chords[0].same(&chord(5)));
    }
}
