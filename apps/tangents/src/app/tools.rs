//! The tool switcher: the editor's tools. It is the rail down the left of the editors; a tool's submenu (the brush's smoothing,
//! expression and tip; the wave's kinds; the drawing tools' aids, see `draw_aids`) opens as a narrow strip of icons beside it, parallel to
//! the rail, level with the tool's button, on the secondary background. Any tool may have a
//! submenu ([`Tangents::submenu`]); it shows while that tool is the tool.
//!
//! While the canvas selection's panel shows, the switcher is a compact row of four tools on the
//! chord row's line instead (see `tool_row`). Snap is in the toolbar, the note colours' switch
//! left of the chord row, mirror, invert and duplicate in the selection's panel. The switcher is
//! hidden while the history's timeline is open (and on a session's page).

use crate::ui::theme::Typeset as _;
use super::{Message, Tangents};
use crate::state::{CANVAS_TOOLS, CanvasTool, Editor, TOOLS, Tool};
use crate::ui::icons::{Icon, icon};
use crate::ui::theme;
use iced::widget::tooltip::Position;
use iced::widget::{Column, button, container, opaque, pin, space, text};
use iced::{Alignment, Element, Length};

/// The id of the strip beside the rail (what the window's geometry tests measure).
pub(super) const STRIP_ID: &str = "tools.strip";
/// A button's step along the switcher (its side and the spacing).
const STEP: f32 = theme::RAIL_BUTTON + 4.0;

/// A control with its tooltip, on the side away from the switcher.
pub(super) fn tipped<'a>(e: impl Into<Element<'a, Message>>, tip: String) -> Element<'a, Message> {
    let tip = container(text(tip).type_size(theme::CAPTION)).padding([4, 8]).style(theme::popover);
    iced::widget::tooltip(e, tip, Position::Right).gap(theme::GAP).into()
}

impl Tangents {
    /// Whether the switcher is there: not while the history's timeline is open, nor on a
    /// session's page or the arrangement.
    pub(super) fn tools_shown(&self) -> bool {
        self.hist.rewind.is_none() && self.sess.arr.is_none() && self.sess.page.is_none()
    }

    /// The switcher's buttons in order.
    fn tool_buttons(&self) -> Vec<Element<'static, Message>> {
        let tool = |glyph: Icon, on: bool, msg: Message, tip: String, quiet: bool| {
            let b = button(container(icon(glyph, 17.0, if on { theme::text() } else { theme::text_dim() })).center(Length::Fill))
                .width(theme::RAIL_BUTTON)
                .height(theme::RAIL_BUTTON)
                .padding(0)
                .style(move |t, st| if quiet { theme::icon_button(on)(t, st) } else { theme::tool_button(on)(t, st) })
                .on_press(msg);
            tipped(b, tip)
        };
        let divider = || -> Element<'static, Message> {
            let line = container(space()).width(18).height(1).style(theme::hairline(theme::line_strong()));
            container(line).center_x(theme::RAIL_BUTTON).padding([4, 0]).into()
        };
        let canvas = self.view.editor == Editor::Canvas;
        let mut out = Vec::new();
        if crate::state::ROLL_VIEW {
            out.push(tool(Icon::Keys, !canvas, Message::SetEditor(Editor::Roll), "piano roll  tab".into(), true));
            out.push(tool(Icon::Canvas, canvas, Message::SetEditor(Editor::Canvas), "canvas  tab".into(), true));
            out.push(divider());
        }
        if canvas {
            for (t, label, key) in CANVAS_TOOLS {
                let glyph = t.icon(self.view.wave_kind);
                let tip = if t == CanvasTool::Wave {
                    format!("wave: {}  w · w again: next kind\n{}", self.view.wave_kind.name(), super::quick_tool::TIP)
                } else {
                    format!("{label}  {key}\n{}", super::quick_tool::TIP)
                };
                // (The wave tool's kinds are its submenu, as the brush's options are.)
                out.push(tool(glyph, self.view.canvas_tool == t, Message::SetCanvasTool(t), tip, false));
            }
        } else {
            for (t, label, key) in TOOLS {
                let glyph = if t == Tool::Draw { Icon::Pencil } else { Icon::Cursor };
                out.push(tool(glyph, self.view.tool == t, Message::SetTool(t), format!("{label}  {key}"), false));
            }
        }
        out
    }

    /// The rail: a pill at the top of the column down the left, level with the editor sheet;
    /// its room left empty while the compact row stands in for it (see `tool_row`).
    pub(super) fn rail(&self) -> Element<'_, Message> {
        if self.tools_compact() {
            return container(space()).width(theme::RAIL_W).height(Length::Fill).into();
        }
        let col = Column::from_vec(self.tool_buttons()).spacing(4).padding(6);
        container(container(col).style(theme::rail))
            .width(theme::RAIL_W)
            .height(Length::Fill)
            .align_top(Length::Fill)
            .into()
    }

    /// The current tool's submenu (None: it has none, or it is not shown).
    pub(super) fn submenu(&self) -> Option<Element<'_, Message>> {
        if self.view.editor != Editor::Canvas || !self.tools_shown() {
            return None;
        }
        match self.view.canvas_tool {
            CanvasTool::Brush => Some(self.brush_menu()),
            CanvasTool::Wave => Some(self.wave_menu()),
            t @ (CanvasTool::Line | CanvasTool::Curve) => Some(self.aids_menu(t)),
            _ => None,
        }
    }

    /// The submenu as a layer over the window, beside the tool's button; an empty layer while
    /// there is none (always a layer there, so the ones above keep their state).
    pub(super) fn submenu_layer(&self) -> Element<'_, Message> {
        // Beside the rail it would lie over the key panel's roots or the chord panel's left
        // edge: it waits while either is open.
        // The compact row (the panel shown) in its place: there is no submenu then.
        if let Some(row) = self.tool_row_layer() {
            return row;
        }
        if self.submenu_waits() {
            return space().into();
        }
        let Some(menu) = self.submenu() else { return space().into() };
        let strip = container(menu).id(STRIP_ID).width(theme::RAIL_W).padding([8, 0]).style(theme::secondary_strip);
        let (x, y) = self.submenu_at();
        // Opaque: a press on the strip is its own, never the canvas' under it.
        pin(opaque(strip)).x(x).y(y).width(Length::Fill).height(Length::Fill).into()
    }

    /// Whether the submenu waits: while the key panel or the chord panel is open (it would lie
    /// over them), back when they close.
    pub(super) fn submenu_waits(&self) -> bool {
        self.view.key_panel || self.chords.open
    }

    /// The canvas' top left in the window, as the view lays it out (the rail's room, the editor
    /// block's place in the room it has, the panels and rows over the canvas).
    pub(super) fn canvas_origin(&self) -> (f32, f32) {
        let left = if self.view.avail_w > 0.0 { self.view.block(self.studio.total_ticks()).left } else { 0.0 };
        let ox = theme::OUTER + theme::RAIL_W + theme::GAP + left;
        let oy = theme::TOOLBAR_TOP + theme::TOOLBAR_H + theme::GAP + self.key_panel_h() + self.chords_h();
        (ox, oy)
    }

    /// The rail and the strip beside it in the window (where they are drawn), for the tests
    /// that hold the panel clear of them.
    #[cfg(test)]
    pub(super) fn tools_in_window(&self) -> Vec<iced::Rectangle> {
        use iced::{Point, Rectangle, Size};
        if !self.tools_shown() {
            return Vec::new();
        }
        if self.tools_compact() {
            let (x, y) = self.tool_row_at();
            return vec![Rectangle::new(Point::new(x, y), Size::new(super::tool_row::ROW_W, super::tool_row::ROW_H))];
        }
        let mut out = vec![Rectangle::new(Point::new(theme::OUTER, super::tool_row::TOP), Size::new(theme::RAIL_W, self.rail_h()))];
        if !self.submenu_waits() && self.submenu().is_some() {
            let (x, y) = self.submenu_at();
            out.push(Rectangle::new(Point::new(x, y), Size::new(theme::RAIL_W, SUBMENU_DOWN_H)));
        }
        out
    }

    /// Where the submenu goes in the window: just right of the rail, its top level with the
    /// tool's button's (laid out as [`Tangents::rail`] lays the rail out).
    pub(super) fn submenu_at(&self) -> (f32, f32) {
        let rail_top = super::tool_row::TOP;
        // The editor switch and its divider (1 high, 4 above and below) come first when shown.
        let switch = if crate::state::ROLL_VIEW { 2.0 * STEP + 9.0 + 4.0 } else { 0.0 };
        let t = self.view.canvas_tool;
        let before = CANVAS_TOOLS.iter().position(|c| c.0 == t).unwrap_or(0) as f32;
        let y = rail_top + 6.0 + switch + before * STEP;
        (theme::OUTER + theme::RAIL_W + super::tool_row::STRIP_IN, y - 6.0)
    }
}

/// About how tall the strip beside the rail is (a submenu's few icons and upright sliders).
#[cfg(test)]
const SUBMENU_DOWN_H: f32 = 320.0;

impl Tangents {
    /// The wave tool's submenu: its nine kinds as small glyph buttons in one column on the
    /// strip's centre line, the current one lit (the tooltip names it), as the brush's controls.
    pub(super) fn wave_menu(&self) -> Element<'_, Message> {
        use crate::model::wave::WaveKind;
        let kind = |k: WaveKind| -> Element<'static, Message> {
            let on = self.view.wave_kind == k;
            let b = button(container(icon(Icon::Shape(k), 14.0, if on { theme::text() } else { theme::text_dim() })).center(Length::Fill))
                .width(20)
                .height(20)
                .padding(0)
                .style(theme::tool_button(on))
                .on_press(Message::WaveKind(k));
            tipped(b, k.name().to_string())
        };
        let kinds = Column::from_iter(WaveKind::ALL.into_iter().map(kind)).spacing(6).align_x(Alignment::Center);
        let mut col = Column::new().push(kinds).push(super::draw_aids::rule());
        for c in self.aid_controls(CanvasTool::Wave) {
            col = col.push(c);
        }
        col.spacing(8).align_x(Alignment::Center).width(Length::Fill).into()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::project::Store;

    #[test]
    fn a_kept_horizontal_layout_still_parses_and_the_switcher_stays_down_the_left() {
        let root = crate::tempdir::TempDir::new("tools-layout");
        let store = Store::new(root.to_path_buf());
        let mut prefs = store.prefs();
        prefs.tools_layout = Some(crate::state::ToolsLayout::Horizontal);
        store.write_prefs(&prefs).unwrap();
        let mut a = Tangents::boot(Some(Store::new(root.to_path_buf())));
        assert_eq!(Store::new(root.to_path_buf()).prefs().tools_layout, Some(crate::state::ToolsLayout::Horizontal), "still read");
        let _ = a.update(Message::SetEditor(Editor::Canvas));
        assert_eq!(a.canvas_origin().1, theme::TOOLBAR_TOP + theme::TOOLBAR_H + theme::GAP + a.key_panel_h() + a.chords_h(), "no row of tools over the canvas");
        assert_eq!(a.tool_buttons().len(), CANVAS_TOOLS.len(), "the tools only: no layout button, snap or note colours");
    }

    #[test]
    fn the_rails_submenu_waits_while_the_key_or_chord_panel_is_open() {
        let mut a = Tangents::boot(None);
        let _ = a.update(Message::SetEditor(Editor::Canvas));
        let _ = a.update(Message::SetCanvasTool(CanvasTool::Brush));
        assert!(!a.submenu_waits() && a.submenu().is_some(), "shown beside the rail");
        assert!(!a.chords.open);
        let toggle = Message::Chords(super::super::chords::ChordMsg::Open);
        let _ = a.update(toggle.clone());
        assert!(a.chords.open, "the chord panel open");
        assert!(a.submenu_waits(), "the brush's strip waits");
        let _ = a.update(toggle);
        assert!(!a.chords.open && !a.submenu_waits(), "back when it closes");
        let _ = a.update(Message::KeyPanel(super::super::key_panel::KeyMsg::Toggle));
        assert!(a.view.key_panel && a.submenu_waits(), "and while the key panel is open");
    }

    #[test]
    fn the_drawing_tools_have_submenus() {
        let mut a = Tangents::boot(None);
        let _ = a.update(Message::SetEditor(Editor::Canvas));
        for t in [CanvasTool::Brush, CanvasTool::Wave, CanvasTool::Line, CanvasTool::Curve] {
            let _ = a.update(Message::SetCanvasTool(t));
            assert!(a.submenu().is_some(), "{t:?}");
        }
        // The wave's kinds are no longer in the rail: its buttons are the same with any tool.
        let n = a.tool_buttons().len();
        let _ = a.update(Message::SetCanvasTool(CanvasTool::Line));
        assert_eq!(a.tool_buttons().len(), n, "the rail keeps its buttons");
        for t in [CanvasTool::Select, CanvasTool::Block, CanvasTool::Knife] {
            let _ = a.update(Message::SetCanvasTool(t));
            assert!(a.submenu().is_none(), "{t:?}");
        }
    }

    #[test]
    fn the_knife_is_the_last_tool_after_the_block_chord_and_keeps_its_key() {
        let order: Vec<CanvasTool> = CANVAS_TOOLS.iter().map(|t| t.0).collect();
        assert_eq!(order.last(), Some(&CanvasTool::Knife));
        assert_eq!(order[order.len() - 2], CanvasTool::Block, "right after the block chord");
        assert_eq!(CANVAS_TOOLS.iter().find(|t| t.0 == CanvasTool::Knife).map(|t| t.2), Some('k'));
        assert_eq!(order[0], CanvasTool::Select, "select still first");
    }
}
