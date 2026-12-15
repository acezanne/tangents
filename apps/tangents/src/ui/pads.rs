//! How the inspector lays out its xy pads (the tg- effects', the built-in synth's), so no panel
//! drifts from the others:
//!
//! - every pad is [`PAD_H`] tall and as wide as it is given;
//! - two pads of one panel sit side by side, each half the panel's width, [`PAD_GAP`] between
//!   them, never stacked ([`pair`]);
//! - a panel with one pad gives it the panel's whole width ([`single`]), as tall as the others;
//! - over each pad its name (a caption), under it its two values: across at the left, up at the
//!   right ([`cell`]). The pad itself carries only its four axis words.

use crate::ui::theme::Typeset as _;
use crate::ui::theme;
use iced::widget::{Row, column, container, row, space, text};
use iced::{Element, Length};

/// Every inspector pad's height.
pub const PAD_H: f32 = 128.0;
/// Between the two pads of a pair.
pub const PAD_GAP: f32 = 8.0;

/// A pad with its name over it (none: no caption) and its two values (across, up) under it.
pub fn cell<'a, M: 'a>(name: Option<&str>, pad: Element<'a, M>, values: (String, String)) -> Element<'a, M> {
    let value = |s: String| text(s).type_size(theme::CAPTION).color(theme::text_dim()).wrapping(text::Wrapping::None);
    let under = row![value(values.0), space().width(Length::Fill), value(values.1)].spacing(4);
    let mut col = column![].spacing(3).width(Length::Fill);
    if let Some(n) = name {
        col = col.push(text(n.to_string()).type_size(theme::CAPTION).color(theme::text_faint()));
    }
    col.push(container(pad).width(Length::Fill).height(PAD_H)).push(container(under).width(Length::Fill).clip(true)).into()
}

/// Two pads (see [`cell`]) side by side, each half the width.
pub fn pair<'a, M: 'a>(a: Element<'a, M>, b: Element<'a, M>) -> Element<'a, M> {
    Row::new()
        .push(container(a).width(Length::FillPortion(1)))
        .push(container(b).width(Length::FillPortion(1)))
        .spacing(PAD_GAP)
        .width(Length::Fill)
        .into()
}

/// One pad (see [`cell`]) across the panel's width.
pub fn single<'a, M: 'a>(a: Element<'a, M>) -> Element<'a, M> {
    container(a).width(Length::Fill).into()
}

/// The two halves of a pair `inner` wide.
#[cfg(test)]
pub fn half(inner: f32) -> f32 {
    ((inner - PAD_GAP) / 2.0).max(1.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_pair_halves_the_panel_at_every_width() {
        // The narrowest inspector (the panel at its least, less its margins) to a wide one.
        for inner in [260.0, 284.0, 400.0, 560.0] {
            let w = half(inner);
            assert!((2.0 * w + PAD_GAP - inner).abs() < 0.01);
            assert!(w >= 120.0, "{inner}: {w}");
        }
    }
}
