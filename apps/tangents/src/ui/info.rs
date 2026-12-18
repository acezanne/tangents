//! A description kept behind a small info icon: a thin circled "i", faint, at the right end of
//! the row it explains. Hovered, the whole text shows in the app's tooltip; a click unfolds it
//! inline under the row (faint, wrapped, the same words), another folds it. Folded by default;
//! which are open is view state, not saved (see `Tangents::info_open`).
//!
//! Two pieces: [`icon`] for the row's end and [`unfolded`] for the place under the row, which is
//! always there (an empty slot while folded), so the widget tree keeps its shape and nothing but
//! the opened text moves.

use crate::ui::icons::{Icon, icon_thin as glyph};
use crate::ui::theme::{self, Typeset as _};
use iced::widget::{button, container, space, text, tooltip};
use iced::{Element, Length};

/// The icon's size and its cell.
const SIZE: f32 = 15.0;
const CELL: f32 = 18.0;
/// The tooltip's widest.
const TIP_W: f32 = 300.0;

/// The info icon for `says`: its tooltip, a click `toggle`s the text under the row.
pub fn icon<'a, M: Clone + 'a>(says: impl Into<String>, open: bool, toggle: M) -> Element<'a, M> {
    let ink = if open { theme::text_dim() } else { theme::text_faint() };
    let b = button(container(glyph(Icon::Info, SIZE, ink)).center(CELL))
        .width(CELL)
        .height(CELL)
        .padding(0)
        .style(theme::icon_button(open))
        .on_press(toggle);
    let tip = container(text(says.into()).type_size(theme::CAPTION)).padding([4, 8]).max_width(TIP_W).style(theme::popover);
    tooltip(b, tip, tooltip::Position::Bottom).gap(4).into()
}

/// The text under its row while `open` (an empty slot while folded).
pub fn unfolded<'a, M: 'a>(says: impl Into<String>, open: bool) -> Element<'a, M> {
    if open {
        container(text(says.into()).type_size(theme::CAPTION).color(theme::text_faint())).width(Length::Fill).into()
    } else {
        container(space()).width(Length::Fill).height(0).into()
    }
}
