//! The tool switcher: the editor's tools, snap and note colours, what acts on selected shapes,
//! and its own layout button. Two layouts (see [`ToolsLayout`], kept in the prefs):
//!
//! - vertical: the rail down the left of the editors; a tool's submenu (the brush's smoothing,
//!   expression and tip; the wave's kinds) opens as a narrow strip of icons beside it, parallel
//!   to the rail, level with the tool's button, on the secondary background;
//! - horizontal: a pill in a row of its own between the chord field and the editor (the editor
//!   moves down by the row's height, one row always); a submenu continues that row (labelled, or
//!   in icons with its amounts in tooltips when the row is short), or where even that does not
//!   fit beside the tools (a narrow window), it opens as a strip under the tool's button, over
//!   the editor's top edge, as the vertical layout's lies beside the rail.
//!
//! Any tool may have a submenu ([`Tangents::submenu`]); it shows while that tool is the tool.
//! The switcher is hidden while the history's timeline is open (and on a session's page).

use crate::ui::theme::Typeset as _;
use super::{Message, Tangents};
use crate::state::{Axis, CANVAS_TOOLS, CanvasTool, Editor, TOOLS, Tool, ToolsLayout};
use crate::ui::icons::{Icon, icon};
use crate::ui::theme;
use iced::widget::tooltip::Position;
use iced::widget::{Column, Row, button, container, opaque, pin, row, space, text};
use iced::{Alignment, Element, Length, Padding};

/// The horizontal layout's row: the pill (a button and its padding) and the air under it.
pub(super) const ROW_H: f32 = theme::RAIL_W + 6.0;
/// A button's step along the switcher (its side and the spacing).
const STEP: f32 = theme::RAIL_BUTTON + 4.0;

/// How a submenu is laid out.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Dir {
    /// A strip down beside the rail: icons, upright sliders.
    Down,
    /// Along the row; `labels`: words before the controls (else icons, when the row is short).
    Across { labels: bool },
}

/// A control with its tooltip, on the side away from the switcher.
pub(super) fn tipped<'a>(e: impl Into<Element<'a, Message>>, tip: String, across: bool) -> Element<'a, Message> {
    let tip = container(text(tip).type_size(theme::CAPTION)).padding([4, 8]).style(theme::popover);
    let at = if across { Position::Bottom } else { Position::Right };
    iced::widget::tooltip(e, tip, at).gap(theme::GAP).into()
}

impl Tangents {
    /// The switcher laid out the other way; kept in the prefs.
    pub(super) fn set_tools_layout(&mut self, l: ToolsLayout) {
        if self.view.tools_layout == l {
            return;
        }
        self.view.tools_layout = l;
        if let Some(store) = &self.projects.store {
            let mut prefs = store.prefs();
            let want = (l != ToolsLayout::Vertical).then_some(l);
            if prefs.tools_layout != want {
                prefs.tools_layout = want;
                let r = store.write_prefs(&prefs);
                self.report(r);
            }
        }
    }

    /// Whether the switcher is there: not while the history's timeline is open, nor on a
    /// session's page or the arrangement.
    pub(super) fn tools_shown(&self) -> bool {
        self.hist.rewind.is_none() && self.sess.arr.is_none() && self.sess.page.is_none()
    }

    fn across(&self) -> bool {
        self.view.tools_layout == ToolsLayout::Horizontal
    }

    /// The switcher's buttons in order (tools, snap, note colours, the layout button, then what
    /// acts on selected shapes, last so nothing before it moves).
    fn tool_buttons(&self, across: bool) -> Vec<Element<'static, Message>> {
        let tool = |glyph: Icon, on: bool, msg: Message, tip: String, quiet: bool| {
            let b = button(container(icon(glyph, 17.0, if on { theme::text() } else { theme::text_dim() })).center(Length::Fill))
                .width(theme::RAIL_BUTTON)
                .height(theme::RAIL_BUTTON)
                .padding(0)
                .style(move |t, st| if quiet { theme::icon_button(on)(t, st) } else { theme::tool_button(on)(t, st) })
                .on_press(msg);
            tipped(b, tip, across)
        };
        let divider = || -> Element<'static, Message> {
            let (w, h) = if across { (1.0, 18.0) } else { (18.0, 1.0) };
            let line = container(space()).width(w).height(h).style(theme::hairline(theme::line_strong()));
            if across {
                container(line).center_y(theme::RAIL_BUTTON).padding([0, 4]).into()
            } else {
                container(line).center_x(theme::RAIL_BUTTON).padding([4, 0]).into()
            }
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
            let snap = if self.view.snap { "snap on  s" } else { "snap off  s" };
            out.push(tool(Icon::Magnet, self.view.snap, Message::ToggleSnap, snap.into(), true));
            let notes = self.look.prefs.note_colours.by_note();
            let tip = if notes { "note colours  n" } else { "track colours  n" };
            out.push(tool(Icon::NoteColours, notes, Message::ToggleNoteColours, tip.into(), true));
        } else {
            for (t, label, key) in TOOLS {
                let glyph = if t == Tool::Draw { Icon::Pencil } else { Icon::Cursor };
                out.push(tool(glyph, self.view.tool == t, Message::SetTool(t), format!("{label}  {key}"), false));
            }
        }
        out.push(self.layout_button(across));
        // With shapes selected on the canvas: what acts on them.
        if canvas && !self.view.shape_sel.is_empty() {
            out.push(divider());
            out.push(tool(Icon::MirrorTime, false, Message::Mirror(Axis::Time), "mirror in time  ⇧h".into(), true));
            out.push(tool(Icon::MirrorPitch, false, Message::Mirror(Axis::Pitch), "mirror in pitch  ⇧v".into(), true));
            out.push(tool(Icon::Duplicate, false, Message::Duplicate, "duplicate  ⌘d".into(), true));
        }
        out
    }

    /// The small button that lays the switcher the other way (its glyph: that layout).
    fn layout_button(&self, across: bool) -> Element<'static, Message> {
        let (glyph, tip) = if across { (Icon::ToolsDown, "tools down the left") } else { (Icon::ToolsAcross, "tools across the top") };
        let b = button(container(icon(glyph, 13.0, theme::text_faint())).center(Length::Fill))
            .width(theme::RAIL_BUTTON)
            .height(if across { theme::RAIL_BUTTON } else { 22.0 })
            .padding(0)
            .style(theme::icon_button(false))
            .on_press(Message::ToolsLayout(self.view.tools_layout.other()));
        tipped(b, tip.into(), across)
    }

    /// The vertical layout's rail; its room left empty while laid across (the zoom corner is
    /// under it; the editors keep their place).
    pub(super) fn rail(&self) -> Element<'_, Message> {
        if self.across() {
            return space().width(theme::RAIL_W).height(Length::Fill).into();
        }
        let col = Column::from_vec(self.tool_buttons(false)).spacing(4).padding(6);
        // A pill at the top, level with the editor sheet.
        container(container(col).style(theme::rail)).width(theme::RAIL_W).height(Length::Fill).align_top(Length::Fill).into()
    }

    /// The horizontal layout's row's height (0 while laid down the left or hidden): one line.
    pub(super) fn tools_row_h(&self) -> f32 {
        if !self.across() || !self.tools_shown() {
            return 0.0;
        }
        ROW_H
    }

    /// The horizontal row's room, from the gutter's edge.
    fn row_room(&self) -> f32 {
        self.view.block(self.studio.total_ticks()).width() - crate::model::viewport::GUTTER
    }

    /// The tools pill's width across.
    fn pill_w(&self) -> f32 {
        let n = self.tool_buttons(true).len() as f32;
        n * STEP - 4.0 + 12.0
    }

    /// How the row fits in `room`: (the submenu labelled, it beside the tools on one line).
    fn row_fit(&self, room: f32) -> (bool, bool) {
        let used = self.pill_w() + 6.0;
        match self.submenu_w() {
            None => (true, true),
            Some((labelled, _)) if used + labelled <= room => (true, true),
            Some((_, icons)) => (false, used + icons <= room),
        }
    }

    /// The current tool's submenu's width across: (labelled, with icons).
    fn submenu_w(&self) -> Option<(f32, f32)> {
        if self.view.editor != Editor::Canvas {
            return None;
        }
        match self.view.canvas_tool {
            CanvasTool::Brush => Some((LABELLED_W, ICONS_W)),
            CanvasTool::Wave => Some((WAVE_W + 40.0, WAVE_W)),
            _ => None,
        }
    }

    /// The horizontal layout's row between the chord field and the editor, `room` wide from the
    /// gutter's edge; a zero-height space otherwise (always an element there, so the editor
    /// under it keeps its place in the layout and its state).
    pub(super) fn tools_row(&self, room: f32) -> Element<'_, Message> {
        let h = self.tools_row_h();
        if h <= 0.0 {
            return space().width(Length::Fill).height(0).into();
        }
        let buttons = self.tool_buttons(true);
        let pill = container(Row::from_vec(buttons).spacing(4).align_y(Alignment::Center)).padding(6).style(theme::rail);
        let (labels, one_line) = self.row_fit(room);
        let menu = self
            .submenu(Dir::Across { labels })
            .map(|m| container(m).padding([0, 8]).height(theme::RAIL_W).center_y(theme::RAIL_W).style(theme::secondary_strip));
        // Not beside the tools: under the tool's button instead (see `submenu_layer`).
        let body: Element<'_, Message> = match menu {
            Some(m) if one_line => row![pill, m].spacing(6).align_y(Alignment::Center).into(),
            _ => pill.into(),
        };
        container(body).padding(Padding { left: crate::model::viewport::GUTTER, bottom: 6.0, ..Padding::ZERO }).width(Length::Fill).height(h).into()
    }

    /// The current tool's submenu, laid out `dir` (None: it has none, or it is not shown).
    pub(super) fn submenu(&self, dir: Dir) -> Option<Element<'_, Message>> {
        if self.view.editor != Editor::Canvas || !self.tools_shown() {
            return None;
        }
        match self.view.canvas_tool {
            CanvasTool::Brush => Some(self.brush_menu(dir)),
            CanvasTool::Wave => Some(self.wave_menu(dir)),
            _ => None,
        }
    }

    /// The vertical layout's submenu as a layer over the window, beside the tool's button; an
    /// empty layer while there is none (always a layer there, so the ones above keep their
    /// state).
    pub(super) fn submenu_layer(&self) -> Element<'_, Message> {
        if self.across() {
            return self.submenu_under();
        }
        // Beside the rail it would lie over the key panel's roots or the chord panel's left
        // edge: it waits while either is open.
        if self.submenu_waits() {
            return space().into();
        }
        let Some(menu) = self.submenu(Dir::Down) else { return space().into() };
        let strip = container(menu).width(theme::RAIL_W).padding([8, 0]).style(theme::secondary_strip);
        let (x, y) = self.submenu_at();
        // Opaque: a press on the strip is its own, never the canvas' under it.
        pin(opaque(strip)).x(x).y(y).width(Length::Fill).height(Length::Fill).into()
    }

    /// Whether the vertical layout's submenu waits: while the key panel or the chord panel is
    /// open (it would lie over them), back when they close.
    pub(super) fn submenu_waits(&self) -> bool {
        self.view.key_panel || self.chords.open
    }

    /// The horizontal layout's submenu when it does not fit beside the tools: a strip under the
    /// tool's button, over the editor's top edge (an empty layer otherwise).
    fn submenu_under(&self) -> Element<'_, Message> {
        if !self.tools_shown() || self.row_fit(self.row_room()).1 {
            return space().into();
        }
        let Some(menu) = self.submenu(Dir::Across { labels: false }) else { return space().into() };
        // Solid, over what is under it (the editor's top, a selection's panel).
        let strip = container(menu).padding([0, 8]).height(theme::RAIL_W).center_y(theme::RAIL_W).style(theme::secondary_strip);
        let (x, y) = self.submenu_under_at();
        pin(opaque(strip)).x(x).y(y).width(Length::Fill).height(Length::Fill).into()
    }

    /// Where [`Tangents::submenu_under`] goes in the window: its left edge under the tool's
    /// button, its top just under the tools' row (laid out as [`Tangents::tools_row`] lays it).
    fn submenu_under_at(&self) -> (f32, f32) {
        let top = theme::TOOLBAR_TOP + theme::TOOLBAR_H + theme::GAP + self.chords_h() + ROW_H;
        let left = theme::OUTER + theme::RAIL_W + theme::GAP + crate::model::viewport::GUTTER;
        let switch = if crate::state::ROLL_VIEW { 2.0 * STEP + 9.0 } else { 0.0 };
        let before = CANVAS_TOOLS.iter().position(|c| c.0 == self.view.canvas_tool).unwrap_or(0) as f32;
        (left + switch + before * STEP, top - 2.0)
    }

    /// The canvas' top left in the window, as the view lays it out (the rail's room, the editor
    /// block's place in the room it has, the panels and rows over the canvas).
    pub(super) fn canvas_origin(&self) -> (f32, f32) {
        let left = if self.view.avail_w > 0.0 { self.view.block(self.studio.total_ticks()).left } else { 0.0 };
        let ox = theme::OUTER + theme::RAIL_W + theme::GAP + left;
        let oy = theme::TOOLBAR_TOP + theme::TOOLBAR_H + theme::GAP + self.key_panel_h() + self.chords_h() + self.tools_row_h();
        (ox, oy)
    }

    /// The tool switcher's parts that border the canvas (the rail and the strip beside it, laid
    /// down the left; the strip under the tools' row, laid across), in the canvas' own
    /// coordinates (its top left the editor's): a selection's panel keeps clear of them.
    pub(super) fn tools_in_canvas(&self) -> Vec<iced::Rectangle> {
        use iced::{Point, Rectangle, Size};
        if !self.tools_shown() {
            return Vec::new();
        }
        let (ox, oy) = self.canvas_origin();
        let local = |x: f32, y: f32, w: f32, h: f32| Rectangle::new(Point::new(x - ox, y - oy), Size::new(w, h));
        let mut out = Vec::new();
        let rail_top = theme::TOOLBAR_TOP + theme::TOOLBAR_H + theme::GAP;
        if self.across() {
            if !self.row_fit(self.row_room()).1
                && let Some((_, w)) = self.submenu_w().filter(|_| self.submenu(Dir::Across { labels: false }).is_some())
            {
                let (x, y) = self.submenu_under_at();
                out.push(local(x, y, w + 16.0, theme::RAIL_W));
            }
        } else {
            let n = self.tool_buttons(false).len() as f32;
            out.push(local(theme::OUTER, rail_top, theme::RAIL_W, n * STEP + 8.0));
            if !self.submenu_waits() && self.submenu(Dir::Down).is_some() {
                let (x, y) = self.submenu_at();
                out.push(local(x, y, theme::RAIL_W, SUBMENU_DOWN_H));
            }
        }
        out
    }

    /// Where the vertical submenu goes in the window: just right of the rail, its top level with
    /// the tool's button's (laid out as [`Tangents::rail`] lays the rail out).
    pub(super) fn submenu_at(&self) -> (f32, f32) {
        let rail_top = theme::TOOLBAR_TOP + theme::TOOLBAR_H + theme::GAP;
        // The editor switch and its divider (1 high, 4 above and below) come first when shown.
        let switch = if crate::state::ROLL_VIEW { 2.0 * STEP + 9.0 + 4.0 } else { 0.0 };
        let t = self.view.canvas_tool;
        let before = CANVAS_TOOLS.iter().position(|c| c.0 == t).unwrap_or(0) as f32;
        let y = rail_top + 6.0 + switch + before * STEP;
        (theme::OUTER + theme::RAIL_W + 6.0, y - 6.0)
    }
}

/// The room the brush's submenu wants across, labelled and with icons; the wave's kinds'.
const LABELLED_W: f32 = 560.0;
const ICONS_W: f32 = 300.0;
/// About how tall the strip beside the rail is (a submenu's few icons and upright sliders).
const SUBMENU_DOWN_H: f32 = 320.0;
const WAVE_W: f32 = 9.0 * 22.0;

impl Tangents {
    /// The wave tool's submenu: its nine kinds as small glyph buttons, the current one lit (the
    /// tooltip names it). Down the strip beside the rail: one column on the strip's centre line,
    /// as the brush's controls; across: a row, after the word "kind" when there is room.
    pub(super) fn wave_menu(&self, dir: Dir) -> Element<'_, Message> {
        use crate::model::wave::WaveKind;
        let across = dir != Dir::Down;
        let kind = |k: WaveKind| -> Element<'static, Message> {
            let on = self.view.wave_kind == k;
            let b = button(container(icon(Icon::Shape(k), 14.0, if on { theme::text() } else { theme::text_dim() })).center(Length::Fill))
                .width(20)
                .height(20)
                .padding(0)
                .style(theme::tool_button(on))
                .on_press(Message::WaveKind(k));
            tipped(b, k.name().to_string(), across)
        };
        if !across {
            return Column::from_iter(WaveKind::ALL.into_iter().map(kind)).spacing(6).align_x(Alignment::Center).width(Length::Fill).into();
        }
        let kinds = Row::from_iter(WaveKind::ALL.into_iter().map(kind)).spacing(2).align_y(Alignment::Center);
        if dir == (Dir::Across { labels: true }) {
            row![text("kind").type_size(theme::CAPTION).color(theme::text_dim()), kinds].spacing(8).align_y(Alignment::Center).into()
        } else {
            kinds.into()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::project::Store;

    #[test]
    fn the_layout_is_kept_app_wide_and_vertical_unless_set() {
        let root = crate::tempdir::TempDir::new("tools-layout");
        let boot = || Tangents::boot(Some(Store::new(root.to_path_buf())));
        let mut a = boot();
        assert_eq!(a.view.tools_layout, ToolsLayout::Vertical, "the default");
        let _ = a.update(Message::ToolsLayout(ToolsLayout::Horizontal));
        assert_eq!(Store::new(root.to_path_buf()).prefs().tools_layout, Some(ToolsLayout::Horizontal));
        drop(a);
        let mut b = boot();
        assert_eq!(b.view.tools_layout, ToolsLayout::Horizontal, "the next start has it");
        let _ = b.update(Message::ToolsLayout(ToolsLayout::Vertical));
        assert_eq!(Store::new(root.to_path_buf()).prefs().tools_layout, None, "the default again: nothing kept");
    }

    #[test]
    fn the_row_takes_room_only_across_and_not_with_the_timeline() {
        let root = crate::tempdir::TempDir::new("tools-row");
        let mut a = Tangents::boot(Some(Store::new(root.to_path_buf())));
        let _ = a.update(Message::SetEditor(Editor::Canvas));
        let _ = a.update(Message::SetCanvasTool(CanvasTool::Line));
        assert_eq!(a.tools_row_h(), 0.0);
        let _ = a.update(Message::ToolsLayout(ToolsLayout::Horizontal));
        assert_eq!(a.tools_row_h(), ROW_H, "no submenu: one line");
        // The brush's submenu: beside the tools when there is room, else under them.
        let _ = a.update(Message::SetCanvasTool(CanvasTool::Brush));
        assert_eq!(a.row_fit(2000.0), (true, true));
        assert_eq!(a.row_fit(a.pill_w() + 6.0 + ICONS_W), (false, true), "icons instead of words");
        assert_eq!(a.row_fit(a.pill_w()), (false, false), "under the tool's button");
        assert_eq!(a.tools_row_h(), ROW_H, "one row always");
        let _ = a.update(Message::Rewind(super::super::rewind::RewindMsg::Toggle));
        assert!(a.hist.rewind.is_some(), "the timeline open");
        assert!(!a.tools_shown());
        assert_eq!(a.tools_row_h(), 0.0, "hidden with the history's timeline");
    }

    #[test]
    fn the_rails_submenu_waits_while_the_key_or_chord_panel_is_open() {
        let mut a = Tangents::boot(None);
        let _ = a.update(Message::SetEditor(Editor::Canvas));
        let _ = a.update(Message::SetCanvasTool(CanvasTool::Brush));
        assert!(!a.submenu_waits() && a.submenu(Dir::Down).is_some(), "shown beside the rail");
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
    fn the_brush_and_the_wave_have_submenus_in_either_layout() {
        let mut a = Tangents::boot(None);
        let _ = a.update(Message::SetEditor(Editor::Canvas));
        for t in [CanvasTool::Brush, CanvasTool::Wave] {
            let _ = a.update(Message::SetCanvasTool(t));
            assert!(a.submenu(Dir::Down).is_some() && a.submenu(Dir::Across { labels: false }).is_some(), "{t:?}");
            assert!(a.submenu(Dir::Across { labels: true }).is_some() && a.submenu_w().is_some(), "{t:?}");
        }
        // The wave's kinds are no longer in the rail: its buttons are the same with any tool.
        let n = a.tool_buttons(false).len();
        let _ = a.update(Message::SetCanvasTool(CanvasTool::Line));
        assert_eq!(a.tool_buttons(false).len(), n, "the rail keeps its buttons");
        for t in [CanvasTool::Select, CanvasTool::Line, CanvasTool::Curve, CanvasTool::Block] {
            let _ = a.update(Message::SetCanvasTool(t));
            assert!(a.submenu(Dir::Down).is_none(), "{t:?}");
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
