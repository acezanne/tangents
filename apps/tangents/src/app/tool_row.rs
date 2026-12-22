//! The tool switcher's two forms, and where the canvas selection's panel stands.
//!
//! - **The rail**, the full switcher down the window's left (see `tools`), while the panel is
//!   not shown.
//! - **The row**: while the panel shows (shapes selected, the select tool on; see
//!   `shape_panel`), the switcher is a compact row on the chord row's line, its right edge on
//!   the panel's ([`LINE_IN`] left of the canvas' grid), as wide as the panel, with five tools
//!   spread evenly ([`ROW_TOOLS`], in the rail's order): select, brush, wave, block chord,
//!   knife. It stands where the
//!   note colours' switch is, left of the chord row (hidden meanwhile). The other tools are the quick switch's
//!   (`quick_tool`) or a key away. Picking a drawing tool hides the panel: the rail is back.
//!   The switch between the forms is instant (nothing ticks).
//! - **The panel**'s right edge is on a line [`LINE_IN`] left of the canvas' grid (its left
//!   border): just right of the margin's handles, chevrons and mute/solo rings, at the pitch
//!   names' right edge. While it shows it lies over those (its presses are its own, never
//!   theirs). Its top is just under the chord row (the events lane is over that row),
//!   and it runs down to the zoom corner, clear of it; taller than that, it scrolls (see
//!   `tips`). The layout keeps only the room it needs left of the canvas (`state::PANEL_ROOM`),
//!   whether it shows or not: the canvas never moves for it.

use super::{Message, Tangents};
use crate::state::{CANVAS_TOOLS, CanvasTool, Editor};
use crate::ui::icons::icon;
use crate::ui::theme;
use crate::ui::theme::Typeset as _;
use iced::widget::{Row, button, container, opaque, pin, text, tooltip};
use iced::{Element, Length};

/// The column's top: the rail's, under the toolbar.
pub const TOP: f32 = theme::TOOLBAR_TOP + theme::TOOLBAR_H + theme::GAP;
/// How far left of the canvas' grid (the canvas' left border) the panel and the row end: the
/// line the owner marked, just right of the margin's controls.
pub const LINE_IN: f32 = 11.0;
/// The rail's option strip's gap right of the rail (see `tools::submenu_at`).
pub const STRIP_IN: f32 = 6.0;
/// The row's tools, in the rail's order.
pub const ROW_TOOLS: [CanvasTool; 5] = [CanvasTool::Select, CanvasTool::Brush, CanvasTool::Wave, CanvasTool::Block, CanvasTool::Knife];
/// A button of the row, its padding; the row's size (the panel's width), the space between its
/// buttons (spread evenly across it).
pub const ROW_BUTTON: f32 = 24.0;
const ROW_PAD: f32 = 3.0;
pub const ROW_H: f32 = ROW_BUTTON + 2.0 * ROW_PAD;
pub const ROW_W: f32 = super::shape_panel::PANEL_W;
const ROW_SPACING: f32 = (ROW_W - 2.0 * ROW_PAD - ROW_TOOLS.len() as f32 * ROW_BUTTON) / (ROW_TOOLS.len() as f32 - 1.0);
/// Between the panel's foot and the zoom corner under it.
const CLEAR: f32 = 6.0;
/// The rail's buttons' spacing, its padding, a divider's height (for the tests that find its
/// buttons in the window).
#[cfg(test)]
const SPACING: f32 = 4.0;
#[cfg(test)]
const PAD: f32 = 6.0;
#[cfg(test)]
const DIVIDER_H: f32 = 9.0;

impl Tangents {
    /// Whether the canvas selection's panel is shown.
    pub(super) fn shape_panel_shown(&self) -> bool {
        self.panel_in_margin() && self.view.shape_sel.iter().any(|i| *i < self.canvas.shapes.len())
    }

    /// Whether the switcher is the compact row (the panel shows) rather than the rail.
    pub(super) fn tools_compact(&self) -> bool {
        self.view.editor == Editor::Canvas && self.tools_shown() && self.hist.rewind.is_none() && self.shape_panel_shown()
    }

    /// The rail's height as laid out (see `tools::rail`): its buttons, dividers and padding.
    #[cfg(test)]
    pub(super) fn rail_h(&self) -> f32 {
        let canvas = self.view.editor == Editor::Canvas;
        let (mut buttons, mut dividers) = (if canvas { CANVAS_TOOLS.len() } else { crate::state::TOOLS.len() }, 0usize);
        if crate::state::ROLL_VIEW {
            buttons += 2;
            dividers += 1;
        }
        let items = buttons + dividers;
        buttons as f32 * theme::RAIL_BUTTON + dividers as f32 * DIVIDER_H + (items.saturating_sub(1)) as f32 * SPACING + 2.0 * PAD
    }

    /// The line the panel and the row end on, in the window: [`LINE_IN`] left of the canvas'
    /// grid.
    pub(super) fn panel_line(&self) -> f32 {
        self.canvas_origin().0 + crate::model::viewport::GUTTER - LINE_IN
    }

    /// The row's top left in the window: its right edge on the panel's line (never left of
    /// the column), centred on the chord row's line.
    pub(super) fn tool_row_at(&self) -> (f32, f32) {
        let line = TOP + self.key_panel_h() + self.events_slot_h();
        ((self.panel_line() - ROW_W).max(0.0), line + ((super::chords::ROW_H - ROW_H) / 2.0).round())
    }

    /// The panel's top in the window: just under the chord row, which the compact row is on.
    pub(super) fn panel_top(&self) -> f32 {
        let pad = if self.events_slot_h() > 0.0 { super::events::PAD } else { 0.0 };
        TOP + self.key_panel_h() + self.events_slot_h() + super::chords::ROW_H + pad
    }

    /// The panel's top left in the window: its right edge on the line (never left of the
    /// column), under the compact row.
    pub(super) fn panel_at(&self) -> (f32, f32) {
        let x = (self.panel_line() - self.shape_panel_w()).max(0.0);
        (x, self.panel_top())
    }

    /// The most height the panel shows from its top before it scrolls: down to the zoom corner
    /// (the bug's button and the upright slider over "fit"), clear of it.
    pub(super) fn panel_room(&self) -> f32 {
        let wh = self.view.window_h;
        if wh <= 0.0 {
            return f32::MAX;
        }
        let corner = wh - (theme::OUTER + theme::ZOOM_ROW_H + 10.0 + super::zoom::V_SLIDER_H + 10.0 + super::bug::BUTTON);
        (corner - CLEAR - self.panel_top()).max(120.0)
    }

    /// The compact row: the four tools, the one on lit, each with its tip under it.
    fn tool_row(&self) -> Element<'_, Message> {
        let buttons = ROW_TOOLS.map(|t| {
            let (_, label, key) = CANVAS_TOOLS.iter().copied().find(|c| c.0 == t).unwrap_or((t, "", ' '));
            let on = self.view.canvas_tool == t;
            let glyph = icon(t.icon(self.view.wave_kind), 14.0, if on { theme::text() } else { theme::text_dim() });
            let b = button(container(glyph).center(Length::Fill))
                .width(ROW_BUTTON)
                .height(ROW_BUTTON)
                .padding(0)
                .style(theme::tool_button(on))
                .on_press(Message::SetCanvasTool(t));
            let words = format!("{label}  {key}\n{}", super::quick_tool::TIP);
            let tip = container(text(words).type_size(theme::CAPTION)).padding([4, 8]).style(theme::popover);
            tooltip(b, tip, tooltip::Position::Bottom).gap(theme::GAP).into()
        });
        let row = Row::from_iter(buttons).spacing(ROW_SPACING).padding(ROW_PAD);
        container(row).width(ROW_W).height(ROW_H).style(theme::rail).into()
    }

    /// The compact row as a layer over the window while it shows (None otherwise).
    pub(super) fn tool_row_layer(&self) -> Option<Element<'_, Message>> {
        if !self.tools_compact() {
            return None;
        }
        let (x, y) = self.tool_row_at();
        // Opaque: a press on the row is its own, never what is under it.
        Some(pin(opaque(self.tool_row())).x(x).y(y).width(Length::Fill).height(Length::Fill).into())
    }
}

#[cfg(test)]
mod tests;
