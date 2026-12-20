//! The tool switcher and the canvas selection's panel share the column down the window's left:
//! while the panel shows (shapes selected, the select tool on; see `shape_panel`), it stands at
//! the column's top and the switcher slides down to stand under it; when the panel goes, the
//! switcher slides back up to its place.
//!
//! - **Both fit.** The switcher keeps clear of the zoom corner under it where the window is tall
//!   enough; where it is not, the panel keeps at least [`PANEL_LEAST`] and the switcher goes
//!   down over the corner's upright slider, never over its "fit" row. A panel taller than the
//!   room it is left scrolls (see `tips`).
//! - **The slide** runs on the frames while it moves ([`SLIDE`], eased out), then nothing
//!   ticks (as the settings panel's, see `settings_side`).

use super::Tangents;
use crate::state::{CANVAS_TOOLS, Editor, TOOLS};
use crate::ui::theme;
use std::cell::Cell;
use std::time::{Duration, Instant};

/// How long the switcher takes to slide down or back up.
pub const SLIDE: Duration = Duration::from_millis(200);
/// The column's top: the rail's, under the toolbar.
pub const TOP: f32 = theme::TOOLBAR_TOP + theme::TOOLBAR_H + theme::GAP;
/// The least height the panel keeps over the switcher where the window is short.
pub const PANEL_LEAST: f32 = 180.0;
/// Between the column's foot and what is under it (the zoom corner).
const CLEAR: f32 = 6.0;
/// The rail's buttons' spacing, its padding, a divider's height.
const SPACING: f32 = 4.0;
const PAD: f32 = 6.0;
pub(super) const DIVIDER_H: f32 = 9.0;

/// The switcher's place in the column.
#[derive(Clone, Debug, Default)]
pub struct RailDrop {
    /// Down under the panel (or sliding there).
    pub down: bool,
    /// How far down it is (0 … 1 of the drop).
    pub shown: f32,
    /// A slide under way: where it began, and its first frame's time.
    pub slide: Option<(f32, Option<Instant>)>,
    /// The drop the panel last asked for (points), kept for the slide back up after it went.
    pub last: Cell<f32>,
}

impl Tangents {
    /// Whether the canvas selection's panel is in the column now.
    pub(super) fn shape_panel_shown(&self) -> bool {
        self.panel_in_margin() && self.view.shape_sel.iter().any(|i| *i < self.canvas.shapes.len())
    }

    /// The rail's height as laid out (see `tools::rail`): its buttons, dividers and padding.
    pub(super) fn rail_h(&self) -> f32 {
        let canvas = self.view.editor == Editor::Canvas;
        let (mut buttons, mut dividers) = (if canvas { CANVAS_TOOLS.len() } else { TOOLS.len() }, 0usize);
        if crate::state::ROLL_VIEW {
            buttons += 2;
            dividers += 1;
        }
        if canvas && !self.view.shape_sel.is_empty() {
            buttons += 1;
            dividers += 1;
        }
        let items = buttons + dividers;
        buttons as f32 * theme::RAIL_BUTTON + dividers as f32 * DIVIDER_H + (items.saturating_sub(1)) as f32 * SPACING + 2.0 * PAD
    }

    /// The column for a panel `h` tall: how far the switcher goes down, and the most height
    /// the panel may take (more than that, it scrolls).
    pub(super) fn column_fit(&self, h: f32) -> (f32, f32) {
        let want = h + theme::GAP;
        let wh = self.view.window_h;
        if wh <= 0.0 {
            return (want, f32::MAX);
        }
        let rail = self.rail_h();
        let corner = wh - (theme::OUTER + theme::ZOOM_ROW_H + 10.0 + super::zoom::V_SLIDER_H);
        let clear = corner - CLEAR - rail - TOP;
        let fit_row = wh - theme::OUTER - theme::ZOOM_ROW_H - CLEAR - rail - TOP;
        let drop = want.min(clear.max(PANEL_LEAST + theme::GAP)).min(fit_row).max(0.0);
        (drop, (drop - theme::GAP).max(0.0))
    }

    /// How far down the switcher is drawn now (points).
    pub(super) fn rail_offset(&self) -> f32 {
        let d = &self.view.rail_drop;
        if d.shown <= 0.0 {
            return 0.0;
        }
        let drop = match self.shape_panel().filter(|_| self.shape_panel_shown()) {
            Some(((_, h), _, _)) => {
                let drop = self.column_fit(h).0;
                d.last.set(drop);
                drop
            }
            None => d.last.get(),
        };
        (d.shown * drop).round()
    }

    /// After every message: the switcher goes down or up with the panel.
    pub(super) fn rail_drop_follow(&mut self) {
        let want = self.shape_panel_shown() && self.tools_shown();
        let d = &mut self.view.rail_drop;
        if want != d.down {
            d.down = want;
            d.slide = Some((d.shown, None));
        }
    }

    /// Moves the slide on at `now` (a frame while it moves).
    pub(super) fn rail_drop_tick(&mut self, now: Instant) {
        let d = &mut self.view.rail_drop;
        let Some((from, since)) = d.slide else { return };
        let since = since.unwrap_or(now);
        d.slide = Some((from, Some(since)));
        let t = now.saturating_duration_since(since).as_secs_f32() / SLIDE.as_secs_f32();
        let to = if d.down { 1.0 } else { 0.0 };
        d.shown = from + (to - from) * crate::ui::crossfader::ease(t);
        if t >= 1.0 {
            d.shown = to;
            d.slide = None;
        }
    }

    /// The slide, if one is under way, run to its end (tests and the look-only instance).
    pub(crate) fn finish_rail_drop(&mut self) {
        let now = Instant::now();
        self.rail_drop_tick(now);
        self.rail_drop_tick(now + SLIDE);
    }

    /// The switcher sliding (a reason for frames).
    pub(crate) fn rail_drop_sliding(&self) -> bool {
        self.view.rail_drop.slide.is_some()
    }
}

#[cfg(test)]
mod tests;
