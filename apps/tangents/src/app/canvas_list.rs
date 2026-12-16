//! The canvas's instruments, small in its lower left corner (over the lowest pitch rows, clear
//! of the zoom controls under the rail): a colour dot, the name and the number of shapes each,
//! the active one bright, muted ones (or the others while some are soloed) faint. A click on
//! one makes it the active channel (the inspector follows), selects all its shapes (select
//! tool), and fits the canvas to them: zoomed across to their span, centred on their pitches.
//! Neither the click nor the fit is an undo step.
//!
//! The list is text on the canvas, no panel behind it: only the row under the pointer gets a
//! faint backing (and the active one its name's pill). Each row starts with a minimal grid of
//! fixed columns, always shown, so they line up down the list: the colour dot (a click as on the
//! name), mute and solo (rings in the mixer's mute and solo colours, a filled dot while on: the
//! mixer's own, an undo step each), the eye (hide: its shapes and note marks are not drawn nor
//! picked, it still sounds; hidden, the eye struck through in the accent) and the lock (its
//! shapes cannot be selected, moved, cut or erased, drawn receded; locked, the shackle closed
//! and the padlock in the accent), both view settings kept per instrument in the tangents
//! file; then the name and the number of shapes. A row without one of them (the curves have no
//! mute or solo) leaves its column empty.
//!
//! Under them, while there are any, the modulation curves (see `Shape::mod_curve`): a row of
//! their own, "curves", with lock and hide (they play nothing, so no mute or solo); a click
//! selects them all and fits the canvas to them. Their flags are kept with the instruments', by
//! a track id no track has ([`CURVES_TRACK`]).

use crate::ui::theme::Typeset as _;
use super::{Message, Tangents};
use crate::model::mix::Channel;
use crate::model::shapes::Shape;
use crate::model::viewport::{GUTTER, MAX_PX_PER_BEAT, MIN_PX_PER_BEAT, Viewport, grid_room};
use crate::state::CanvasTool;
use crate::ui::theme;
use crate::ui::icons::{Icon, icon, icon_thin};
use iced::widget::{Column, button, container, mouse_area, row, text};
use iced::{Alignment, Element, Length, Padding};

/// The most instruments listed (the rest summed up in a line).
const MOST: usize = 6;

/// The curves' row, where the list's messages name an instrument.
pub const CURVES: usize = usize::MAX;

/// The track id the curves' lock and hide are kept under.
pub const CURVES_TRACK: soundcraft_engine::model::TrackId = soundcraft_engine::model::TrackId(u64::MAX);

/// The row of canvas group `g` (see `groups`), where the list's messages name an instrument.
pub fn group_row(g: u64) -> usize {
    usize::MAX - 1 - usize::try_from(g).unwrap_or(0)
}

/// The group a row is (none: an instrument's row or the curves').
pub fn row_group(i: usize) -> Option<u64> {
    (i != CURVES && i >= usize::MAX / 2).then(|| (usize::MAX - 1 - i) as u64)
}

/// The track id group `g`'s lock and hide are kept under (with the instruments' flags).
pub fn group_track(g: u64) -> soundcraft_engine::model::TrackId {
    soundcraft_engine::model::TrackId(u64::MAX - 1 - g)
}

/// The groups listed one by one while there are this many at most; more fold into a "groups"
/// row that opens them.
const GROUPS_SHOWN: usize = 3;

/// A row's toggles' side, and the glyph in it.
const TOGGLE: f32 = 20.0;
const GLYPH: f32 = 15.0;

/// A mute or solo column's ring: its colour's, faint, while off; a filled dot, lit, while on.
const RING: f32 = 9.0;

/// One of a row's toggles.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Flag {
    Lock,
    Hide,
    Mute,
    Solo,
}

/// The id of a grid column's cell (what the window's geometry test measures).
pub const CELL_ID: &str = "canvas-list.cell";

/// A row's grid (see the module notes): `lead` (the dot's column), mute, solo, eye and lock
/// (`toggles`: each (flag, on, tip); None leaves its column empty), then `pick` (the name).
fn grid<'a>(i: usize, lead: Element<'a, Message>, toggles: [Option<(Flag, bool, &'static str)>; 4], pick: Element<'a, Message>) -> iced::widget::Row<'a, Message> {
    let column = |e: Element<'a, Message>| container(e).width(TOGGLE).id(iced::advanced::widget::Id::new(CELL_ID));
    let mut r = row![column(lead)].spacing(0).align_y(Alignment::Center);
    for t in toggles {
        r = r.push(column(match t {
            Some((f, on, tip)) => cell(glyph(f, on), Message::CanvasFlag(i, f), tip),
            None => iced::widget::space().width(TOGGLE).height(TOGGLE).into(),
        }));
    }
    r.push(iced::widget::space().width(2)).push(pick)
}

/// A grid cell: `g` in the middle of a [`TOGGLE`] square button (the hit), its tip over it.
fn cell<'a>(g: Element<'a, Message>, m: Message, tip: &'static str) -> Element<'a, Message> {
    let b = button(container(g).center(Length::Fill)).width(TOGGLE).height(TOGGLE).padding(0).style(theme::icon_button(false)).on_press(m);
    let tip = container(text(tip).type_size(theme::CAPTION)).padding([4, 8]).style(theme::popover);
    iced::widget::tooltip(b, tip, iced::widget::tooltip::Position::Top).gap(4).into()
}

/// Toggle `f`'s glyph, `on` or off (see the module notes).
fn glyph<'a>(f: Flag, on: bool) -> Element<'a, Message> {
    match f {
        Flag::Mute | Flag::Solo => {
            let c = if f == Flag::Mute { theme::mute() } else { theme::solo() };
            container(iced::widget::space().width(RING).height(RING))
                .style(move |_: &iced::Theme| container::Style {
                    background: on.then_some(iced::Background::Color(c)),
                    border: iced::Border { color: if on { c } else { theme::fade(c, 0.6) }, width: 1.0, radius: (RING / 2.0).into() },
                    shadow: if on { iced::Shadow { color: theme::fade(c, 0.6), offset: iced::Vector::ZERO, blur_radius: 5.0 } } else { iced::Shadow::default() },
                    ..container::Style::default()
                })
                .into()
        }
        Flag::Hide => {
            // (The strike always there, unseen while shown: the tree keeps its shape.)
            let strike = if on { theme::accent() } else { iced::Color::TRANSPARENT };
            iced::widget::stack![icon_thin(Icon::Eye, GLYPH, theme::text_faint()), icon_thin(Icon::Strike, GLYPH, strike)].into()
        }
        Flag::Lock if on => icon_thin(Icon::Lock, GLYPH, theme::accent()),
        Flag::Lock => icon_thin(Icon::LockOpen, GLYPH, theme::text_faint()),
    }
}

impl Tangents {
    /// Per canvas instrument: (locked, hidden).
    pub(super) fn inst_flags(&self) -> Vec<(bool, bool)> {
        self.studio.instruments().iter().map(|i| (self.projects.is_locked(i.track), self.projects.is_hidden(i.track))).collect()
    }

    /// Whether a shape may be edited (selected, moved, cut, erased): its instrument neither
    /// locked nor hidden. Owns what it needs, so it may be held while the app changes.
    pub(super) fn editable_mask(&self) -> impl Fn(&Shape) -> bool + use<> {
        let flags = self.inst_flags();
        let (cl, ch) = self.curve_flags();
        let (gl, gh) = self.group_view_flags();
        move |s: &Shape| {
            let layer = if s.mod_curve { !cl && !ch } else { flags.get(s.inst).is_none_or(|(l, h)| !l && !h) };
            // A member of a locked or hidden group is too (either way).
            layer && !s.group.iter().any(|g| gl.contains(g) || gh.contains(g))
        }
    }

    /// The canvas groups locked, and hidden (see `groups`).
    pub(super) fn group_view_flags(&self) -> (Vec<u64>, Vec<u64>) {
        let ids = crate::model::group::ids(&self.canvas.shapes);
        let of = |hide: bool| ids.iter().copied().filter(|g| if hide { self.projects.is_hidden(group_track(*g)) } else { self.projects.is_locked(group_track(*g)) }).collect();
        (of(false), of(true))
    }

    /// The modulation curves' layer: (locked, hidden).
    pub(super) fn curve_flags(&self) -> (bool, bool) {
        (self.projects.is_locked(CURVES_TRACK), self.projects.is_hidden(CURVES_TRACK))
    }

    /// How many modulation curves the canvas has.
    pub(super) fn curve_count(&self) -> usize {
        self.canvas.shapes.iter().filter(|s| s.mod_curve).count()
    }

    /// Whether shape `s` may be edited (see [`Tangents::editable_mask`]).
    pub(super) fn shape_editable(&self, s: &Shape) -> bool {
        self.editable_mask()(s)
    }

    /// A row's toggle pressed: lock or hide (view settings in the tangents file, not undo
    /// steps; the selection lets go of the shapes they take out of reach), mute or solo (the
    /// mixer's own, an undo step each).
    pub(super) fn canvas_flag(&mut self, i: usize, f: Flag) {
        if let Some(g) = row_group(i) {
            return self.group_flag(g, f);
        }
        let t = if i == CURVES {
            if !matches!(f, Flag::Lock | Flag::Hide) {
                return;
            }
            CURVES_TRACK
        } else {
            let Some(t) = self.studio.instruments().get(i).map(|x| x.track) else { return };
            t
        };
        match f {
            Flag::Lock | Flag::Hide => {
                self.projects.toggle_view_flag(t, f == Flag::Hide);
                let usable = self.editable_mask();
                let shapes = &self.canvas.shapes;
                let before = self.view.shape_sel.len();
                self.view.shape_sel.retain(|k| shapes.get(*k).is_some_and(&usable));
                if self.view.shape_sel.len() != before {
                    self.view.anchor_sel = None;
                }
            }
            Flag::Mute => self.mix(super::mixer::MixMsg::Mute(Channel::Inst(i))),
            Flag::Solo => self.mix(super::mixer::MixMsg::Solo(Channel::Inst(i))),
        }
    }

    /// The list, for the canvas's lower left corner (None: no instruments). Each row's grid
    /// (dot, mute, solo, eye, lock) shows always, in fixed columns (see the module notes).
    /// About where the list is in a canvas `size` big (its rows with their toggles), so a
    /// selection's panel can keep off it (see `tips`).
    pub(super) fn canvas_list_reach(&self, size: iced::Size) -> Option<iced::Rectangle> {
        let insts = self.studio.instruments();
        let rows = insts.len().min(MOST) + usize::from(insts.len() > MOST) + usize::from(self.curve_count() > 0) + self.group_rows_shown();
        let longest = (0..insts.len().min(MOST)).map(|i| self.channel_name(Channel::Inst(i)).chars().count()).max()?.max(6);
        let (row_h, w) = (22.0, 40.0 + longest as f32 * 7.5 + 4.0 * (TOGGLE + 2.0));
        let h = rows as f32 * row_h + 6.0;
        Some(iced::Rectangle::new(iced::Point::new(0.0, size.height - h), iced::Size::new(GUTTER + 4.0 + w, h)))
    }

    pub(super) fn canvas_list(&self) -> Option<Element<'_, Message>> {
        let insts = self.studio.instruments();
        if insts.is_empty() {
            return None;
        }
        let colors = self.inst_inks();
        let heard = self.heard_instruments();
        let flags = self.inst_flags();
        let active = self.studio.active;
        let mut col = Column::new().spacing(0);
        for (i, inst) in insts.iter().enumerate().take(MOST) {
            let n = self.canvas.shapes.iter().filter(|s| s.inst == i && !s.mod_curve).count();
            let on = i == active;
            let quiet = !heard.get(i).copied().unwrap_or(true);
            let (locked, hidden) = flags.get(i).copied().unwrap_or_default();
            let ink = if on {
                theme::text()
            } else if quiet || hidden {
                theme::text_faint()
            } else {
                theme::text_dim()
            };
            let color = colors.get(i).copied().unwrap_or(theme::text_dim());
            let dot = container(iced::widget::space().width(7).height(7)).style(move |_: &iced::Theme| container::Style {
                background: Some(iced::Background::Color(if quiet || hidden { theme::fade(color, 0.4) } else { color })),
                border: iced::Border { radius: 3.5.into(), ..iced::Border::default() },
                ..container::Style::default()
            });
            let name = text(self.channel_name(Channel::Inst(i))).type_size(theme::TEXT_MD).color(ink).wrapping(text::Wrapping::None);
            let count = text(n.to_string()).type_size(theme::TEXT_SM).color(theme::text_faint());
            let line = row![name, count].spacing(6).align_y(Alignment::Center);
            let pick = button(line).padding([2, 5]).style(theme::icon_button(on)).on_press(Message::CanvasInst(i));
            let hover = self.view.list_hover == Some(i);
            let (muted, soloed) = (self.studio.muted(inst.track), self.studio.soloed(inst.track));
            let lead = cell(dot.into(), Message::CanvasInst(i), "its shapes selected, the canvas fitted to them");
            let toggles = [
                Some((Flag::Mute, muted, "mute")),
                Some((Flag::Solo, soloed, "solo")),
                Some((Flag::Hide, hidden, if hidden { "show shapes" } else { "hide shapes" })),
                Some((Flag::Lock, locked, if locked { "unlock shapes" } else { "lock shapes" })),
            ];
            let r = grid(i, lead, toggles, pick.into());
            // Text on the canvas; only the row under the pointer gets a faint backing, so its
            // toggles read over the shapes (the active one has its own, the name's pill).
            let r = container(r).style(move |_: &iced::Theme| container::Style {
                background: hover.then(|| iced::Background::Color(theme::fade(theme::background(), 0.72))),
                border: iced::Border { radius: 6.0.into(), ..iced::Border::default() },
                ..container::Style::default()
            });
            let r = mouse_area(r).on_enter(Message::CanvasListHover(Some(i))).on_exit(Message::CanvasListLeave(i));
            col = col.push(r);
        }
        if insts.len() > MOST {
            col = col.push(
                container(text(format!("+{} more", insts.len() - MOST)).type_size(theme::TEXT_SM).color(theme::text_faint()))
                    .padding(Padding { left: 18.0, ..Padding::ZERO }),
            );
        }
        for r in self.group_rows() {
            col = col.push(r);
        }
        if let Some(r) = self.curves_row() {
            col = col.push(r);
        }
        let pad = Padding { left: GUTTER + 4.0, bottom: 6.0, ..Padding::ZERO };
        Some(container(col).padding(pad).align_left(Length::Fill).align_bottom(Length::Fill).into())
    }

    /// The modulation curves' row (none while there are none): a dotted wave in the curve
    /// colour, "curves", how many; lock and hide.
    fn curves_row(&self) -> Option<Element<'_, Message>> {
        let n = self.curve_count();
        if n == 0 {
            return None;
        }
        let (locked, hidden) = self.curve_flags();
        let hover = self.view.list_hover == Some(CURVES);
        let c = theme::curve_ink(self.look.prefs.curve_colour);
        let glyph = icon(Icon::ModCurve, 12.0, if hidden { theme::fade(c, 0.4) } else { c });
        let ink = if hidden { theme::text_faint() } else { theme::text_dim() };
        let name = text("curves").type_size(theme::TEXT_MD).color(ink).wrapping(text::Wrapping::None);
        let count = text(n.to_string()).type_size(theme::TEXT_SM).color(theme::text_faint());
        let line = row![name, count].spacing(6).align_y(Alignment::Center);
        let pick = button(line).padding([2, 5]).style(theme::icon_button(false)).on_press(Message::CanvasInst(CURVES));
        // Their wave in the dot's column; they play nothing: no mute nor solo.
        let lead = cell(glyph, Message::CanvasInst(CURVES), "the curves selected, the canvas fitted to them");
        let toggles = [
            None,
            None,
            Some((Flag::Hide, hidden, if hidden { "show curves" } else { "hide curves" })),
            Some((Flag::Lock, locked, if locked { "unlock curves" } else { "lock curves" })),
        ];
        let r = grid(CURVES, lead, toggles, pick.into());
        let r = container(r).style(move |_: &iced::Theme| container::Style {
            background: hover.then(|| iced::Background::Color(theme::fade(theme::background(), 0.72))),
            border: iced::Border { radius: 6.0.into(), ..iced::Border::default() },
            ..container::Style::default()
        });
        Some(mouse_area(r).on_enter(Message::CanvasListHover(Some(CURVES))).on_exit(Message::CanvasListLeave(CURVES)).into())
    }

    /// How many rows the groups take in the list.
    fn group_rows_shown(&self) -> usize {
        let n = crate::model::group::ids(&self.canvas.shapes).len();
        match n {
            0 => 0,
            n if n <= GROUPS_SHOWN => n,
            n => 1 + if self.view.groups_open { n.min(MOST) } else { 0 },
        }
    }

    /// The groups' rows (see `groups`): each "group n", dots of its instruments' colours (a
    /// dotted wave if it holds curves), how many shapes; lock, hide, mute and solo as an
    /// instrument's. More than [`GROUPS_SHOWN`] fold into a "groups" row that opens them.
    fn group_rows(&self) -> Vec<Element<'_, Message>> {
        let ids = crate::model::group::ids(&self.canvas.shapes);
        if ids.is_empty() {
            return Vec::new();
        }
        let mut out = Vec::new();
        let folded = ids.len() > GROUPS_SHOWN;
        if folded {
            let open = self.view.groups_open;
            let line = row![
                icon(if open { Icon::ChevronDown } else { Icon::ChevronRight }, 10.0, theme::text_faint()),
                text("groups").type_size(theme::TEXT_MD).color(theme::text_dim()).wrapping(text::Wrapping::None),
                text(ids.len().to_string()).type_size(theme::TEXT_SM).color(theme::text_faint()),
            ]
            .spacing(5)
            .align_y(Alignment::Center);
            out.push(button(line).padding([2, 5]).style(theme::icon_button(false)).on_press(Message::GroupsOpen(!open)).into());
            if !open {
                return out;
            }
        }
        let colors = self.inst_inks();
        let picked = self.selection_is_group().then(|| self.view.shape_sel.first().and_then(|i| self.canvas.shapes.get(*i)).and_then(|s| s.group.get(self.view.group_iso.len())).copied()).flatten();
        let more = ids.len().saturating_sub(MOST);
        for g in ids.into_iter().take(MOST) {
            let members: Vec<&Shape> = self.canvas.shapes.iter().filter(|s| s.group.contains(&g)).collect();
            let (locked, hidden) = (self.projects.is_locked(group_track(g)), self.projects.is_hidden(group_track(g)));
            let (muted, soloed) = (self.projects.meta.group_muted.contains(&g), self.projects.meta.group_soloed.contains(&g));
            let on = picked == Some(g);
            let mut insts: Vec<usize> = members.iter().filter(|s| !s.mod_curve).map(|s| s.inst).collect();
            insts.sort_unstable();
            insts.dedup();
            let mut hint = row![].spacing(2).align_y(Alignment::Center);
            for k in insts.into_iter().take(3) {
                let c = colors.get(k).copied().unwrap_or_else(theme::text_dim);
                hint = hint.push(container(iced::widget::space().width(6).height(6)).style(move |_: &iced::Theme| container::Style {
                    background: Some(iced::Background::Color(if hidden { theme::fade(c, 0.4) } else { c })),
                    border: iced::Border { radius: 3.0.into(), ..iced::Border::default() },
                    ..container::Style::default()
                }));
            }
            if members.iter().any(|s| s.mod_curve) {
                hint = hint.push(icon(Icon::ModCurve, 10.0, theme::curve_ink(self.look.prefs.curve_colour)));
            }
            let ink = if on { theme::text() } else if hidden || muted { theme::text_faint() } else { theme::text_dim() };
            let name = text(format!("group {g}")).type_size(theme::TEXT_MD).color(ink).wrapping(text::Wrapping::None);
            let count = text(members.len().to_string()).type_size(theme::TEXT_SM).color(theme::text_faint());
            let line = row![hint, name, count].spacing(6).align_y(Alignment::Center);
            let i = group_row(g);
            let pick = button(line).padding([2, 5]).style(theme::icon_button(on)).on_press(Message::CanvasInst(i));
            let hover = self.view.list_hover == Some(i);
            // Its instruments' dots stay by its name (several: no one colour for the column).
            let lead = iced::widget::space().width(TOGGLE).height(TOGGLE).into();
            let toggles = [
                Some((Flag::Mute, muted, "mute group")),
                Some((Flag::Solo, soloed, "solo group")),
                Some((Flag::Hide, hidden, if hidden { "show group" } else { "hide group" })),
                Some((Flag::Lock, locked, if locked { "unlock group" } else { "lock group" })),
            ];
            let r = grid(i, lead, toggles, pick.into());
            let r = container(r).padding(Padding { left: if folded { 10.0 } else { 0.0 }, ..Padding::ZERO }).style(move |_: &iced::Theme| container::Style {
                background: hover.then(|| iced::Background::Color(theme::fade(theme::background(), 0.72))),
                border: iced::Border { radius: 6.0.into(), ..iced::Border::default() },
                ..container::Style::default()
            });
            out.push(mouse_area(r).on_enter(Message::CanvasListHover(Some(i))).on_exit(Message::CanvasListLeave(i)).into());
        }
        if more > 0 {
            out.push(container(text(format!("+{more} more")).type_size(theme::TEXT_SM).color(theme::text_faint())).padding(Padding { left: 28.0, ..Padding::ZERO }).into());
        }
        out
    }

    /// Group `g`'s toggle: lock and hide as an instrument's (view settings, not undo steps);
    /// mute and solo an undo step each (as the mixer's are), its shapes rendered again.
    fn group_flag(&mut self, g: u64, f: Flag) {
        match f {
            Flag::Lock | Flag::Hide => {
                self.projects.toggle_view_flag(group_track(g), f == Flag::Hide);
                let usable = self.editable_mask();
                let shapes = &self.canvas.shapes;
                self.view.shape_sel.retain(|k| shapes.get(*k).is_some_and(&usable));
            }
            Flag::Mute | Flag::Solo => {
                let (mut muted, mut soloed) = (self.projects.meta.group_muted.clone(), self.projects.meta.group_soloed.clone());
                let list = if f == Flag::Mute { &mut muted } else { &mut soloed };
                match list.iter().position(|x| *x == g) {
                    Some(k) => {
                        list.remove(k);
                    }
                    None => list.push(g),
                }
                self.projects.set_group_flags(muted, soloed);
                let shapes = self.canvas.shapes.clone();
                self.edit_shapes(if f == Flag::Mute { "group-mute" } else { "group-solo" }, shapes);
            }
        }
    }

    /// Group `g` from the list: its shapes selected (outside any group being edited), the
    /// canvas fitted to them.
    fn select_group(&mut self, g: u64) {
        self.view.group_iso.clear();
        self.set_canvas_tool(CanvasTool::Select);
        let first = self.canvas.shapes.iter().position(|s| s.group.contains(&g));
        let Some(first) = first else { return };
        let path = self.canvas.shapes[first].group.iter().position(|x| *x == g).map(|k| self.canvas.shapes[first].group[..=k].to_vec()).unwrap_or_default();
        self.view.shape_sel = self.canvas.shapes.iter().enumerate().filter(|(_, s)| s.group.starts_with(&path)).map(|(i, _)| i).collect();
        self.view.anchor_sel = None;
    }

    /// Instrument `i` from the list (or the curves, [`CURVES`]): active, its shapes selected,
    /// the canvas fitted to them.
    pub(super) fn canvas_inst(&mut self, i: usize) {
        if let Some(g) = row_group(i) {
            return self.select_group(g);
        }
        let curves = i == CURVES;
        if i >= self.studio.instruments().len() && !curves {
            return;
        }
        if !curves {
            self.set_tab(Channel::Inst(i));
        }
        self.set_canvas_tool(CanvasTool::Select);
        let mine = move |s: &Shape| if curves { s.mod_curve } else { s.inst == i && !s.mod_curve };
        let usable = self.editable_mask();
        self.view.shape_sel = self.canvas.shapes.iter().enumerate().filter(|(_, s)| mine(s) && (!curves || usable(s))).map(|(k, _)| k).collect();
        self.view.anchor_sel = None;
        let span = self.canvas.shapes.iter().filter(|s| mine(s)).filter_map(Shape::bounds).fold(
            None,
            |acc: Option<(f64, f64, f64, f64)>, (t0, t1, lo, hi)| {
                Some(acc.map_or((t0, t1, lo, hi), |(a, b, c, d)| (a.min(t0), b.max(t1), c.min(lo), d.max(hi))))
            },
        );
        let Some((t0, t1, lo, hi)) = span else { return };
        // Across: the span with a little air, zoomed to fill the grid.
        let avail = self.view.avail();
        let room = grid_room(avail) - 8.0;
        let beats = ((t1 - t0) as f32).max(0.25) * 1.1;
        if room > 0.0 {
            let ppb = (room / beats).clamp(MIN_PX_PER_BEAT, MAX_PX_PER_BEAT);
            let scroll_x = (t0 as f32 * ppb - room * 0.05).max(0.0);
            self.end_glide();
            self.view.vp = Viewport { px_per_beat: ppb, scroll_x }.clamped(self.studio.total_ticks(), avail);
            self.save_zoom();
        }
        // Up and down: centred on its pitches.
        let h = self.view.roll_size.height;
        if h > crate::model::notes::RULER_H {
            self.view.canvas_scroll_y = self.canvas_view().centred_on(lo, hi, h);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::Projects;
    use crate::model::project::Store;
    use crate::model::shapes::{Anchor, Pt};
    use crate::model::transform::Mods;
    use crate::ui::canvas::CanvasInput;

    fn line(inst: usize, d: f64) -> Shape {
        Shape::new(inst, vec![Anchor::corner(Pt::new(0.0, d)), Anchor::corner(Pt::new(2.0, d))])
    }

    fn app(root: &std::path::Path) -> Tangents {
        let (studio, projects, _) = Projects::boot(Some(Store::new(root.to_path_buf())));
        let mut a = Tangents::with(studio, projects);
        // These tests click at the plain default view, not a new project's home.
        (a.view.new_home, a.view.canvas_centre) = (false, true);
        let _ = a.update(Message::SetEditor(crate::state::Editor::Canvas));
        let _ = a.update(Message::Canvas(CanvasInput::Resized(iced::Size::new(1000.0, 600.0))));
        let _ = a.update(Message::AddInstrument);
        a.edit_shapes("setup", vec![line(0, 0.0), line(1, 2.0)]);
        let _ = a.update(Message::SetCanvasTool(CanvasTool::Select));
        a
    }

    fn click(a: &mut Tangents, t: f64, d: f64) {
        let (x, y) = a.canvas_view().to_screen(Pt::new(t, d));
        let p = iced::Point::new(x, y);
        let _ = a.update(Message::Canvas(CanvasInput::Press { at: p, mods: Mods::default(), double: false }));
        let _ = a.update(Message::Canvas(CanvasInput::Release { at: p }));
    }

    #[test]
    fn a_new_projects_canvas_opens_zoomed_in_on_c1_to_c2_with_padding() {
        use crate::model::notes::RULER_H;
        let root = crate::tempdir::TempDir::new("canvas-home");
        let (studio, projects, _) = Projects::boot(Some(Store::new(root.to_path_buf())));
        assert!(projects.fresh);
        let mut a = Tangents::with(studio, projects);
        let _ = a.update(Message::SetEditor(crate::state::Editor::Canvas));
        let _ = a.update(Message::Scroll(crate::ui::scrollbar::ScrollInput::Resized(iced::Size::new(1400.0, 40.0))));
        let _ = a.update(Message::Canvas(CanvasInput::Resized(iced::Size::new(1400.0, 700.0))));
        assert_eq!(a.view.vp.px_per_beat, crate::model::viewport::NEW_PX_PER_BEAT, "1.5 times the old 128");
        let cv = a.canvas_view();
        let scale = a.scale_map();
        let (lo, hi) = (crate::extract::degree_of(&scale, 24), crate::extract::degree_of(&scale, 36));
        let (y_hi, y_lo) = (cv.y_of(hi), cv.y_of(lo));
        let h = 700.0;
        assert!(y_hi > RULER_H + 0.05 * (h - RULER_H), "padding above c2: {y_hi}");
        assert!(y_lo < h - 0.05 * (h - RULER_H), "padding below c1: {y_lo}");
        assert!((y_lo - y_hi) > 0.6 * (h - RULER_H), "the octave fills the canvas: {}", y_lo - y_hi);
        // An opened project keeps the plain defaults.
        let (studio, projects) = Projects::load(&Store::new(root.to_path_buf()), &a.projects.meta.id).map(|(s, m)| (s, Projects::new(None, m, 0))).unwrap_or_else(|_| {
            let (s, p, _) = Projects::boot(None);
            (s, p)
        });
        let mut b = Tangents::with(studio, projects);
        let _ = b.update(Message::Canvas(CanvasInput::Resized(iced::Size::new(1400.0, 700.0))));
        assert_eq!(b.view.vp.px_per_beat, crate::model::viewport::DEFAULT_PX_PER_BEAT);
        assert_eq!(b.view.canvas_v, 1.0);
    }

    #[test]
    fn a_locked_or_hidden_instruments_shapes_are_out_of_reach_and_the_flags_are_kept() {
        let root = crate::tempdir::TempDir::new("canvas-flags");
        let mut a = app(&root);
        a.view.shape_sel = vec![0, 1];
        let steps = a.studio.engine.can_undo();
        let _ = a.update(Message::CanvasFlag(1, Flag::Lock));
        assert_eq!(a.view.shape_sel, vec![0], "the selection lets go of it");
        assert_eq!(a.studio.engine.can_undo(), steps);
        click(&mut a, 1.0, 2.0);
        assert!(a.view.shape_sel.is_empty(), "a click passes it over");
        let _ = a.update(Message::SelectAll);
        assert_eq!(a.view.shape_sel, vec![0], "select all too");
        // The knife leaves it whole.
        let _ = a.update(Message::SetCanvasTool(CanvasTool::Knife));
        click(&mut a, 1.0, 2.0);
        assert_eq!(a.canvas.shapes.len(), 2);
        let _ = a.update(Message::SetCanvasTool(CanvasTool::Select));
        // Unlocked, hidden: the same, and it still sounds.
        let _ = a.update(Message::CanvasFlag(1, Flag::Lock));
        let _ = a.update(Message::CanvasFlag(1, Flag::Hide));
        click(&mut a, 1.0, 2.0);
        assert!(a.view.shape_sel.is_empty());
        assert!(a.studio.rendered().iter().any(|r| r.inst == 1), "a hidden instrument is heard");
        a.projects.save(&mut a.studio).unwrap();
        let (studio, projects, _) = Projects::boot(Some(Store::new(root.to_path_buf())));
        let b = Tangents::with(studio, projects);
        assert_eq!(b.inst_flags(), vec![(false, false), (false, true)], "kept in the tangents file");
        // Shown again: in reach.
        let _ = a.update(Message::CanvasFlag(1, Flag::Hide));
        click(&mut a, 1.0, 2.0);
        assert_eq!(a.view.shape_sel, vec![1]);
    }

    #[test]
    fn mute_and_solo_are_the_mixers_own() {
        let root = crate::tempdir::TempDir::new("canvas-mute");
        let mut a = app(&root);
        let t = a.studio.instruments()[1].track;
        let _ = a.update(Message::CanvasFlag(1, Flag::Mute));
        assert!(a.studio.muted(t));
        let _ = a.update(Message::Mix(crate::app::mixer::MixMsg::Mute(Channel::Inst(1))));
        assert!(!a.studio.muted(t), "the mixer's mute is the same switch");
        let _ = a.update(Message::Undo);
        assert!(a.studio.muted(t), "an undo step each, as in the mixer");
        let _ = a.update(Message::CanvasFlag(0, Flag::Solo));
        assert!(a.studio.soloed(a.studio.instruments()[0].track));
        assert_eq!(a.quiet(), vec![false, true]);
    }

    #[test]
    fn every_rows_grid_lines_up_in_five_columns_always_shown() {
        use iced::advanced::widget::{Id, Operation};
        #[derive(Default)]
        struct Cells(Vec<iced::Rectangle>);
        impl Operation for Cells {
            fn traverse(&mut self, operate: &mut dyn FnMut(&mut dyn Operation)) {
                operate(self);
            }
            fn container(&mut self, id: Option<&Id>, bounds: iced::Rectangle) {
                if id == Some(&Id::new(CELL_ID)) {
                    self.0.push(bounds);
                }
            }
        }
        for size in ["1440x900", "960x640"] {
            let Ok(mut look) = crate::look::Look::new(Tangents::boot(None)) else {
                eprintln!("no GPU: skipped");
                return;
            };
            look.step(&format!("size={size}")).unwrap();
            // Two instruments, a group and a curve; nothing hovered.
            assert!(crate::app::look_step(&mut look.app, "group-demo"));
            look.app.view.list_hover = None;
            look.settle(&[]);
            let mut c = Cells::default();
            look.operate(&mut c);
            let mut rows: Vec<Vec<iced::Rectangle>> = Vec::new();
            for r in c.0 {
                match rows.iter_mut().find(|row| (row[0].y - r.y).abs() < 0.5) {
                    Some(row) => row.push(r),
                    None => rows.push(vec![r]),
                }
            }
            assert!(rows.len() >= 4, "{size}: the instruments', the group's and the curves' rows: {}", rows.len());
            for row in &rows {
                assert_eq!(row.len(), 5, "{size}: five columns in every row");
                for (k, (a, b)) in row.iter().zip(&rows[0]).enumerate() {
                    assert!((a.x - b.x).abs() <= 0.5 && (a.width - TOGGLE).abs() <= 0.5, "{size}: column {k} at {} in one row, {} in the first", a.x, b.x);
                }
            }
        }
    }
}
