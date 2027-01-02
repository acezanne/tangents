//! The canvas's instruments, small in its lower left corner (over the lowest pitch rows, clear
//! of the zoom controls under the rail): a colour dot, the name and the number of shapes each,
//! the active one bright, muted ones (or the others while some are soloed) faint. A click on
//! one makes it the active channel (the inspector follows), selects all its shapes (select
//! tool), and fits the canvas to them: zoomed across to their span, centred on their pitches.
//! Neither the click nor the fit is an undo step.
//!
//! The list is text on the canvas, no panel behind it: only the row under the pointer gets a
//! faint backing (and the active one its name's pill). Each row is a minimal grid of fixed
//! columns, always shown, so they line up down the list. In the canvas' left margin, mute and
//! solo (rings in the mixer's mute and solo colours, a filled dot while on: the mixer's own, an
//! undo step each): mute on the track headers' fold chevrons' axis (`theme::CHEVRON_X` from the
//! canvas' left), solo beside it, the rest of the margin's keyboard (`ui::play_strip`) left
//! free to play ([`MARGIN_END`]); left of mute the row's mute hotkey (see `mute_keys`). Then, on
//! the canvas, where the grid begins: the colour dot (a click as on the name), the eye (hide: its shapes and note marks are not drawn nor
//! picked, it still sounds; hidden, the eye struck through in the accent) and the lock (its
//! shapes cannot be selected, moved, cut or erased, drawn receded; locked, the shackle closed
//! and the padlock in the accent), both view settings kept per instrument in the tangents
//! file; then the name and the number of shapes. A row without one of them (the curves have no
//! mute or solo) leaves its column empty.
//!
//! While the automation lane under the canvas is open (see `auto_strip`) the rows are compact:
//! mute and solo in the margin and the dot, nothing else over the grid (the lane's group labels
//! are the names then); the row under the pointer shows whole.
//!
//! Folded, the lane's handle lies under the list, in the canvas' corner.
//!
//! In pick mode (see `context`) every instrument a shape's notes can be sent to is listed whole,
//! outlined, with "send notes" by its name: a click anywhere on the row sends them (see `sends`).
//!
//! Groups, while there are any, are the topmost rows.
//!
//! Over them all, in the margin on mute's axis, a rec button: the instrument in front played
//! from the audio input, its panel in the margin while it listens (see `sing`).
//!
//! Under them, while there are any, the modulation curves (see `Shape::mod_curve`): a row of
//! their own, "curves", with lock and hide (they play nothing, so no mute or solo); a click
//! selects them all and fits the canvas to them. Their flags are kept with the instruments', by
//! a track id no track has ([`CURVES_TRACK`]).

use crate::ui::theme::Typeset as _;
use super::{Message, Tangents};
use crate::model::mix::Channel;
use crate::model::mute_keys::MuteAt;
use crate::model::shapes::Shape;
use crate::model::viewport::{GUTTER, MAX_PX_PER_BEAT, Viewport, floor_of, grid_room};
use crate::state::CanvasTool;
use crate::ui::theme;
use crate::ui::chevron;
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

/// The rows' text: the drum kits' names' in the drum tracks' headers (see `controls::group_padded`).
const NAME_SIZE: f32 = theme::CAPTION;
/// A line of it (iced's line height), and the room over and under a name in its button.
const LINE: f32 = 1.3;
const NAME_PAD: f32 = 2.0;
/// The room under the list.
const FOOT: f32 = 6.0;
/// Between the rec button and the list under it.
const REC_GAP: f32 = 8.0;
/// A row's toggles' side, and the glyph in it.
const TOGGLE: f32 = 20.0;
const GLYPH: f32 = 15.0;

/// A margin column (mute, solo): narrower than the others, so the margin's keyboard keeps room.
pub const MARGIN_TOGGLE: f32 = 16.0;
/// Where the margin columns begin, from the canvas' left: mute centred on the chevrons' axis.
pub const MARGIN_X: f32 = theme::CHEVRON_X - MARGIN_TOGGLE / 2.0;
/// Where they end: right of it the margin's keyboard is free.
pub const MARGIN_END: f32 = MARGIN_X + 2.0 * MARGIN_TOGGLE;
/// Where the columns on the canvas begin (just inside the grid).
const INSIDE_X: f32 = GUTTER + 4.0;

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
/// The id of the rec button's row's over the grid.
pub const REC_ID: &str = "canvas-list.rec";

/// A row's grid (see the module notes): mute and solo in the margin, then on the canvas `lead`
/// (the dot's column), eye and lock, then `pick` (the name). `toggles`: mute, solo, eye, lock,
/// each (flag, on, tip); None leaves its column empty. The part on the canvas is `indent`ed
/// and, under the pointer (`hover`), on a faint backing, so its toggles read over the shapes
/// (the active one has its own, the name's pill). `key`: its mute hotkey's mark, left of mute
/// (see `mute_keys`).
fn grid<'a>(
    i: usize,
    lead: Element<'a, Message>,
    toggles: [Option<(Flag, bool, &'static str)>; 4],
    pick: Element<'a, Message>,
    hover: bool,
    (indent, compact): (f32, bool),
    key: Element<'a, Message>,
) -> Element<'a, Message> {
    let column = |e: Element<'a, Message>, w: f32| container(e).width(w).id(iced::advanced::widget::Id::new(CELL_ID));
    let toggle = |t: Option<(Flag, bool, &'static str)>, w: f32| {
        column(
            match t {
                Some((f, on, tip)) => cell(glyph(f, on), Message::CanvasFlag(i, f), tip, w),
                None => iced::widget::space().width(w).height(TOGGLE).into(),
            },
            w,
        )
    };
    let [mute, solo, hide, lock] = toggles;
    let mut inside = row![column(lead, TOGGLE)].spacing(0).align_y(Alignment::Center);
    if !compact || hover {
        inside = inside.push(toggle(hide, TOGGLE)).push(toggle(lock, TOGGLE)).push(iced::widget::space().width(2)).push(pick);
    }
    let inside = container(inside).padding(Padding { left: indent, ..Padding::ZERO }).style(move |_: &iced::Theme| container::Style {
        background: hover.then(|| iced::Background::Color(theme::fade(theme::background(), 0.72))),
        border: iced::Border { radius: 6.0.into(), ..iced::Border::default() },
        ..container::Style::default()
    });
    let r = row![iced::widget::space().width(MARGIN_X), toggle(mute, MARGIN_TOGGLE), toggle(solo, MARGIN_TOGGLE), iced::widget::space().width(INSIDE_X - MARGIN_END), inside].spacing(0).align_y(Alignment::Center);
    iced::widget::stack![r, key].into()
}

/// A grid cell: `g` in the middle of a `w` by [`TOGGLE`] button (the hit), its tip over it.
fn cell<'a>(g: Element<'a, Message>, m: Message, tip: &'static str, w: f32) -> Element<'a, Message> {
    let b = button(container(g).center(Length::Fill)).width(w).height(TOGGLE).padding(0).style(theme::icon_button(false)).on_press(m);
    let tip = container(text(tip).type_size(theme::CAPTION)).padding([4, 8]).style(theme::popover);
    iced::widget::tooltip(b, tip, iced::widget::tooltip::Position::Top).gap(4).into()
}

/// Toggle `f`'s glyph, `on` or off (see the module notes).
fn glyph<'a>(f: Flag, on: bool) -> Element<'a, Message> {
    match f {
        Flag::Mute | Flag::Solo => crate::ui::controls::ring(on, if f == Flag::Mute { theme::mute() } else { theme::solo() }),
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

    /// Whether the rows are compact now (see the module notes).
    pub(super) fn list_compact(&self) -> bool {
        self.autos_open(super::auto_strip::CANVAS)
    }

    /// The list, for the canvas's lower left corner (None: no instruments). Each row's grid
    /// (dot, mute, solo, eye, lock) shows always, in fixed columns (see the module notes).
    pub(super) fn canvas_list(&self) -> Option<Element<'_, Message>> {
        let insts = self.studio.instruments();
        if insts.is_empty() {
            return None;
        }
        let colors = self.inst_inks();
        let heard = self.heard_instruments();
        let flags = self.inst_flags();
        let active = self.studio.active;
        let picking = insts.iter().any(|x| self.pick_sends_to(x.track));
        let compact = self.list_compact() && !picking;
        let most = if picking { insts.len() } else { MOST };
        // The groups first (see the module notes).
        let mut col = self.group_rows().into_iter().fold(Column::new().spacing(0), Column::push);
        for (i, inst) in insts.iter().enumerate().take(most) {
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
            let name = text(self.channel_name(Channel::Inst(i))).type_size(NAME_SIZE).color(ink).wrapping(text::Wrapping::None);
            let count = text(n.to_string()).type_size(NAME_SIZE).color(theme::text_faint());
            let send = self.pick_sends_to(inst.track).then(|| text(super::sends::SEND_NOTES).type_size(NAME_SIZE).color(theme::accent()));
            let line = row![name, count].push(send).spacing(6).align_y(Alignment::Center);
            let pick = button(line).padding([NAME_PAD, 5.0]).style(theme::icon_button(on)).on_press(Message::CanvasInst(i));
            let hover = self.view.list_hover == Some(i);
            let (muted, soloed) = (self.studio.muted(inst.track), self.studio.soloed(inst.track));
            let lead = cell(dot.into(), Message::CanvasInst(i), "its shapes selected, the canvas fitted to them", TOGGLE);
            let toggles = [
                Some((Flag::Mute, muted, "mute")),
                Some((Flag::Solo, soloed, "solo")),
                Some((Flag::Hide, hidden, if hidden { "show shapes" } else { "hide shapes" })),
                Some((Flag::Lock, locked, if locked { "unlock shapes" } else { "lock shapes" })),
            ];
            let r = grid(i, lead, toggles, pick.into(), hover, (0.0, compact), self.mute_mark(MuteAt::Track(inst.track.0), TOGGLE));
            let r = mouse_area(r).on_enter(Message::CanvasListHover(Some(i))).on_exit(Message::CanvasListLeave(i));
            col = col.push(self.sendable(Some(inst.track), r.into(), false));
        }
        if insts.len() > most {
            col = col.push(
                container(text(format!("+{} more", insts.len() - most)).type_size(NAME_SIZE).color(theme::text_faint()))
                    .padding(Padding { left: INSIDE_X + 18.0, ..Padding::ZERO }),
            );
        }
        if let Some(r) = self.curves_row() {
            col = col.push(r);
        }
        let rec = container(self.sing_button()).center_x(MARGIN_TOGGLE).center_y(TOGGLE).id(iced::advanced::widget::Id::new(REC_ID));
        let col = iced::widget::column![container(rec).padding(Padding { left: MARGIN_X, bottom: REC_GAP, ..Padding::ZERO }), super::context::object(col)];
        // From the canvas' left edge on (the mute hotkeys' column, then the margin's others).
        let pad = Padding { bottom: FOOT + self.canvas_grip_h(), ..Padding::ZERO };
        Some(container(col).padding(pad).align_left(Length::Fill).align_bottom(Length::Fill).into())
    }

    /// How far up from the canvas' lower edge the list reaches with the rec button over it (none:
    /// nothing listed), as [`Tangents::canvas_list`] lays it out.
    pub(super) fn canvas_list_h(&self) -> f32 {
        let insts = self.studio.instruments();
        if self.view.editor != crate::state::Editor::Canvas || insts.is_empty() {
            return self.canvas_grip_h();
        }
        let line = theme::sz(NAME_SIZE) * LINE;
        let folder = line + 2.0 * NAME_PAD;
        let row = folder.max(TOGGLE);
        let rows = |n: usize, most: usize| n.min(most) as f32 * row + if n > most { line } else { 0.0 };
        let groups = match crate::model::group::ids(&self.canvas.shapes).len() {
            n if n <= GROUPS_SHOWN => rows(n, n),
            _ if !self.view.groups_open => folder,
            n => folder + rows(n, MOST),
        };
        let picking = insts.iter().any(|x| self.pick_sends_to(x.track));
        let curves = if self.curve_count() > 0 { row } else { 0.0 };
        TOGGLE + REC_GAP + groups + rows(insts.len(), if picking { insts.len() } else { MOST }) + curves + FOOT + self.canvas_grip_h()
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
        let name = text("curves").type_size(NAME_SIZE).color(ink).wrapping(text::Wrapping::None);
        let count = text(n.to_string()).type_size(NAME_SIZE).color(theme::text_faint());
        let line = row![name, count].spacing(6).align_y(Alignment::Center);
        let pick = button(line).padding([NAME_PAD, 5.0]).style(theme::icon_button(false)).on_press(Message::CanvasInst(CURVES));
        // Their wave in the dot's column; they play nothing: no mute nor solo.
        let lead = cell(glyph, Message::CanvasInst(CURVES), "the curves selected, the canvas fitted to them", TOGGLE);
        let toggles = [
            None,
            None,
            Some((Flag::Hide, hidden, if hidden { "show curves" } else { "hide curves" })),
            Some((Flag::Lock, locked, if locked { "unlock curves" } else { "lock curves" })),
        ];
        let compact = self.list_compact();
        let r = grid(CURVES, lead, toggles, pick.into(), hover, (0.0, compact), iced::widget::space().into());
        Some(mouse_area(r).on_enter(Message::CanvasListHover(Some(CURVES))).on_exit(Message::CanvasListLeave(CURVES)).into())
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
        let compact = self.list_compact();
        let folded = ids.len() > GROUPS_SHOWN;
        if folded {
            let open = self.view.groups_open;
            let line = row![
                chevron::fold("groups", open, 10.0, theme::text_faint()),
                text("groups").type_size(NAME_SIZE).color(theme::text_dim()).wrapping(text::Wrapping::None),
                text(ids.len().to_string()).type_size(NAME_SIZE).color(theme::text_faint()),
            ]
            .spacing(5)
            .align_y(Alignment::Center);
            let fold = button(line).padding([NAME_PAD, 5.0]).style(theme::icon_button(false)).on_press(Message::GroupsOpen(!open));
            out.push(container(fold).padding(Padding { left: INSIDE_X, ..Padding::ZERO }).into());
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
            let name = text(format!("group {g}")).type_size(NAME_SIZE).color(ink).wrapping(text::Wrapping::None);
            let count = text(members.len().to_string()).type_size(NAME_SIZE).color(theme::text_faint());
            let i = group_row(g);
            let hover = self.view.list_hover == Some(i);
            // Its instruments' dots stay by its name (several: no one colour for the column),
            // unless there is no name.
            let small = compact && !hover;
            let (lead, by) = if small { (container(hint).center_x(TOGGLE).center_y(TOGGLE).into(), None) } else { (iced::widget::space().width(TOGGLE).height(TOGGLE).into(), Some(hint)) };
            let line = row![].push(by).push(name).push(count).spacing(6).align_y(Alignment::Center);
            let pick = button(line).padding([NAME_PAD, 5.0]).style(theme::icon_button(on)).on_press(Message::CanvasInst(i));
            let toggles = [
                Some((Flag::Mute, muted, "mute group")),
                Some((Flag::Solo, soloed, "solo group")),
                Some((Flag::Hide, hidden, if hidden { "show group" } else { "hide group" })),
                Some((Flag::Lock, locked, if locked { "unlock group" } else { "lock group" })),
            ];
            let r = grid(i, lead, toggles, pick.into(), hover, (if folded && !compact { 10.0 } else { 0.0 }, compact), self.mute_mark(MuteAt::Group(g), TOGGLE));
            out.push(mouse_area(r).on_enter(Message::CanvasListHover(Some(i))).on_exit(Message::CanvasListLeave(i)).into());
        }
        if more > 0 {
            out.push(container(text(format!("+{more} more")).type_size(NAME_SIZE).color(theme::text_faint())).padding(Padding { left: INSIDE_X + 28.0, ..Padding::ZERO }).into());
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
            let ppb = (room / beats).clamp(floor_of(self.studio.total_ticks(), avail), MAX_PX_PER_BEAT);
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
        assert_eq!(a.view.vp.px_per_beat, crate::model::viewport::NEW_PX_PER_BEAT);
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

    /// The app started on a new project, and "new project" in it: the same width, whichever of
    /// the canvas and the scrollbar is laid out first; the least window gets what fits.
    #[test]
    fn a_new_projects_bar_opens_725_points_wide_or_as_wide_as_fits() {
        use crate::model::viewport::{AIR, grid_room};
        use crate::ui::scrollbar::ScrollInput;
        for (avail, canvas_first) in [(1060.0, true), (1060.0, false), (580.0, true), (580.0, false)] {
            let root = crate::tempdir::TempDir::new("new-width");
            let (studio, projects, _) = Projects::boot(Some(Store::new(root.to_path_buf())));
            let mut a = Tangents::with(studio, projects);
            let canvas = Message::Canvas(CanvasInput::Resized(iced::Size::new(avail, 600.0)));
            let bar = Message::Scroll(ScrollInput::Resized(iced::Size::new(avail, 40.0)));
            for m in if canvas_first { [canvas, bar] } else { [bar, canvas] } {
                let _ = a.update(m);
            }
            let check = |a: &Tangents| {
                let want = 725.0_f32.min(grid_room(a.view.avail()) - AIR);
                let w = a.view.vp.width_of(a.studio.total_ticks());
                assert!((w - want).abs() < 0.5, "{w} for {want} in {avail}, canvas first: {canvas_first}");
                assert_eq!(want == 725.0, avail > 1000.0);
            };
            check(&a);
            let home = (a.view.canvas_v, a.view.canvas_scroll_y);
            let _ = a.update(Message::NewProject);
            check(&a);
            assert_eq!((a.view.canvas_v, a.view.canvas_scroll_y), home, "at c1 to c2 too, with no resize to come");
        }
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
    fn the_groups_are_the_topmost_rows() {
        #[derive(Default)]
        struct Texts(Vec<(String, f32)>);
        impl iced::advanced::widget::Operation for Texts {
            fn traverse(&mut self, operate: &mut dyn FnMut(&mut dyn iced::advanced::widget::Operation)) {
                operate(self);
            }
            fn text(&mut self, _: Option<&iced::advanced::widget::Id>, bounds: iced::Rectangle, text: &str) {
                self.0.push((text.to_string(), bounds.y));
            }
        }
        let Ok(mut look) = crate::look::Look::new(Tangents::boot(None)) else { return };
        assert!(crate::app::look_step(&mut look.app, "group-demo"));
        look.settle(&[]);
        let size = iced::Size::new(600.0, 600.0);
        // As few groups as show, and more than do (folded under "groups").
        for first in ["group 1", "groups"] {
            if first == "groups" {
                for k in 0..4 {
                    let s = Shape { group: vec![10 + k], ..look.app.canvas.shapes[0].clone() };
                    look.app.canvas.shapes.push(s);
                }
            }
            let list = look.app.canvas_list().unwrap();
            let mut t = Texts::default();
            let mut other = crate::look::Look::new(Tangents::boot(None)).unwrap();
            other.operate_on(list, size, &mut t);
            let y = |w: &str| t.0.iter().find(|x| x.0 == w).unwrap_or_else(|| panic!("{w} in {:?}", t.0)).1;
            let least = t.0.iter().map(|x| x.1).fold(f32::INFINITY, f32::min);
            assert!((y(first) - least).abs() < 4.0, "{first} first: {:?}", t.0);
            assert!(y(first) < y("curves"));
        }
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
                    // Mute and solo in the margin (narrower), then the dot, the eye, the lock.
                    let w = if k < 2 { MARGIN_TOGGLE } else { TOGGLE };
                    assert!((a.x - b.x).abs() <= 0.5 && (a.width - w).abs() <= 0.5, "{size}: column {k} at {} in one row, {} in the first", a.x, b.x);
                }
            }
        }
    }

    /// Mute and solo stand in the canvas' margin on the track headers' fold chevrons' axis, as
    /// a piano roll track's buttons do; the margin's keyboard right of them still plays; the
    /// dot, the eye, the lock and the name are on the canvas.
    #[test]
    fn mute_and_solo_and_a_rolls_buttons_stand_on_the_chevrons_axis_clear_of_the_margins_keyboard() {
        use crate::ui::canvas::CanvasInput;
        use crate::ui::play_strip::StripInput;
        use iced::advanced::widget::{Id, Operation};
        #[derive(Default)]
        struct Boxes(Vec<iced::Rectangle>, Vec<iced::Rectangle>, Vec<iced::Rectangle>);
        impl Operation for Boxes {
            fn traverse(&mut self, operate: &mut dyn FnMut(&mut dyn Operation)) {
                operate(self);
            }
            fn container(&mut self, id: Option<&Id>, bounds: iced::Rectangle) {
                if id == Some(&Id::new(CELL_ID)) {
                    self.0.push(bounds);
                } else if id == Some(&Id::new(theme::CHEVRON_ID)) {
                    self.1.push(bounds);
                } else if id == Some(&Id::new(crate::app::roll_tracks::LANE_ID)) {
                    self.2.push(bounds);
                }
            }
        }
        for size in ["1440x900", "960x640"] {
            for inspector in [true, false] {
                let Ok(mut look) = crate::look::Look::new(Tangents::boot(None)) else {
                    eprintln!("no GPU: skipped");
                    return;
                };
                let what = format!("{size}, inspector {inspector}");
                look.step(&format!("size={size}")).unwrap();
                let _ = look.app.update(Message::SetEditor(crate::state::Editor::Canvas));
                if look.app.view.synth_open != inspector {
                    let _ = look.app.update(Message::ToggleSynthPane);
                }
                // Three canvas instruments, and a piano roll track under the canvas.
                let _ = look.app.update(Message::AddInstrument);
                let _ = look.app.update(Message::AddInstrument);
                let _ = look.app.update(Message::AddRollTrack);
                let _ = look.app.update(Message::SetEditor(crate::state::Editor::Canvas));
                look.app.view.list_hover = None;
                look.settle(&[]);
                let mut b = Boxes::default();
                look.operate(&mut b);
                let Boxes(cells, chevrons, lanes) = b;
                assert!(cells.len() >= 15 && !chevrons.is_empty() && !lanes.is_empty(), "{what}: {} cells, {} chevrons, {} lanes", cells.len(), chevrons.len(), lanes.len());
                // Every header's chevron on one axis.
                let axis = chevrons[0].center_x();
                assert!(chevrons.iter().all(|c| (c.center_x() - axis).abs() <= 0.01), "{what}: {chevrons:?}");
                // The roll's buttons on it: the lane's column is drawn at `CONTROLS_X` in it.
                for lane in &lanes {
                    let (slots, _) = crate::ui::piano_roll::control_layout(lane.height);
                    for (_, r) in slots {
                        assert!((lane.x + r.center_x() - axis).abs() <= 0.01, "{what}: a button centred at {}, the chevrons at {axis}", lane.x + r.center_x());
                    }
                }
                // The canvas' own left edge: the headers begin there too.
                let (ox, oy) = look.app.canvas_origin();
                assert!((ox + theme::CHEVRON_X - axis).abs() <= 0.01, "{what}: the canvas from {ox}, the chevrons at {axis}");
                let (strip, gutter) = (crate::ui::play_strip::W, GUTTER);
                for row in cells.chunks(5) {
                    let [mute, solo, dot, _, lock] = row else { panic!("{what}: five columns a row") };
                    assert!((mute.center_x() - axis).abs() <= 0.01, "{what}: mute centred at {}, the chevrons at {axis}", mute.center_x());
                    assert!((solo.x - (mute.x + mute.width)).abs() <= 0.01, "{what}: solo beside it");
                    // In the margin, and the keyboard right of them free: at least a third of it.
                    let end = solo.x + solo.width - ox;
                    assert!((end - MARGIN_END).abs() <= 0.01 && end <= gutter - strip / 3.0, "{what}: the margin's columns end at {end}");
                    // The rest on the canvas, right of the margin.
                    assert!(dot.x - ox >= gutter && lock.x > dot.x, "{what}: the dot from {}", dot.x - ox);
                    // A press on the keyboard beside the row plays it; one on mute is mute's.
                    let y = mute.center_y();
                    if y - oy > crate::model::notes::RULER_H {
                        let free = iced::Point::new(ox + (MARGIN_END + gutter) / 2.0, y);
                        let got = look.press_messages(free);
                        assert!(got.iter().any(|m| matches!(m, Message::Canvas(CanvasInput::Strip(StripInput::Press { .. })))), "{what}: the keyboard at {free:?}: {got:?}");
                        look.settle(&[iced::Event::Mouse(iced::mouse::Event::ButtonReleased(iced::mouse::Button::Left))]);
                        let got = look.press_messages(mute.center());
                        assert!(!got.iter().any(|m| matches!(m, Message::Canvas(_))), "{what}: mute's press is not the canvas': {got:?}");
                        look.settle(&[iced::Event::Mouse(iced::mouse::Event::ButtonReleased(iced::mouse::Button::Left))]);
                    }
                }
            }
        }
    }
}
