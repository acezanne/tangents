//! The mute hotkeys in the window (the keys: `model::mute_keys`).
//!
//! Every track's header, every canvas layer and group and every drum has its hotkey in brackets
//! at the left end of the margin, before the fold chevron, the mute ring or the drum's light;
//! empty brackets without one. A click there mutes, a right click opens the menu: press a key, or
//! pick one.
//!
//! **Mute groups.** What shares a key is muted together: while any of them sounds the key mutes
//! them all, else it brings them all back. Tracks change in one undo step; a drum's mute is none
//! (see `model::drums`).

use super::context::{CtxMenu, MenuKind, Under, entry, hairline};
use super::{Message, Tangents};
use super::canvas_list::MARGIN_TOGGLE;
use crate::model::drums::{HEADER_H, KEY_W, ROWS};
use crate::model::mute_keys::{self, Hotkey, MuteAt};
use crate::ui::{controls, fonts, menu};
use crate::ui::theme::{self, TEXT_SM, Typeset as _};
use iced::keyboard::{self, Key, key::Named};
use iced::widget::{Column, Row, button, column, container, space, stack, text, tooltip};
use iced::{Alignment, Color, Element, Length, Point, Task};
use soundcraft_engine::model::TrackId;
use std::time::Instant;

/// The id of a mark's box (what the tests measure).
pub const MARK_ID: &str = "mute-key.mark";
/// The marks' text, where it fits.
const MARK_SIZE: f32 = 8.5;
/// Where a mark of one key ends in the margin: as far from the mute ring right of it as that is
/// from the canvas list's solo.
pub const MARK_END: f32 = theme::CHEVRON_X - controls::RING / 2.0 - (MARGIN_TOGGLE - controls::RING);
/// A fixed-width bracket's air on its outer side, in ems.
const BRACKET_AIR: f32 = 0.2;
/// A key in the menu: its side and the gap between two.
const PICK: f32 = 22.0;
const PICK_GAP: f32 = 2.0;
const MENU_W: f32 = 12.0 * PICK + 11.0 * PICK_GAP;

#[derive(Clone, Debug)]
pub enum MuteKeyMsg {
    /// The hotkey pressed: all that have it.
    Press(Hotkey),
    /// A click on a mark: that one alone.
    Toggle(MuteAt),
    /// A right click on a mark, at this place in the window.
    Menu(MuteAt, Point),
    Give(MuteAt, Option<Hotkey>),
}

fn msg(m: MuteKeyMsg) -> Message {
    Message::MuteKey(m)
}

/// A mark: its words, their size, and where they begin from the margin's left edge.
pub struct Mark {
    pub words: String,
    pub size: f32,
    pub x: f32,
}

/// The mark of `key`, in the fixed-width font: every one begins at the same place, those of one
/// key (and the empty one) end on [`MARK_END`]; a function key's is smaller, within [`KEY_W`].
pub fn mark(key: Option<Hotkey>) -> Mark {
    let words = key.map_or_else(|| "[ ]".to_string(), |k| format!("[{}]", k.label()));
    let w = |s: &str| theme::text_w_in(s, MARK_SIZE, fonts::mono());
    let air = BRACKET_AIR * theme::sz(MARK_SIZE);
    let one = w("[ ]").max(1.0);
    let fits = (MARK_END / (one - air)).min(1.0);
    let x = MARK_END - (one - air) * fits;
    let size = MARK_SIZE * fits.min((KEY_W - x) / (w(&words) - air).max(1.0));
    Mark { words, size, x }
}

/// A mark's ink: receding, with a key or without, but under the pointer (`hover`).
pub fn mark_ink(hover: bool) -> Color {
    if hover { theme::text() } else { theme::fade(theme::text_faint(), 0.7) }
}

impl Tangents {
    /// The hotkey of `at`.
    pub(super) fn mute_key(&self, at: MuteAt) -> Option<Hotkey> {
        mute_keys::key_of(&self.projects.meta.mute_keys, self.studio.base_drums.0, at)
    }

    /// Everything a hotkey can mute now.
    fn mute_places(&self) -> Vec<MuteAt> {
        let layers = self.studio.instruments();
        let tracks = self.lane_tracks().into_iter().chain(layers.iter().map(|i| i.track)).map(|t| MuteAt::Track(t.0));
        let rows = self.studio.drum_tracks().into_iter().flat_map(|d| (0..ROWS.len()).map(move |r| MuteAt::Row(d.track.0, r)));
        let groups = crate::model::group::ids(&self.canvas.shapes).into_iter().map(MuteAt::Group);
        tracks.chain(rows).chain(groups).collect()
    }

    fn muted_at(&self, at: MuteAt) -> bool {
        match at {
            MuteAt::Track(t) => self.studio.muted(TrackId(t)),
            MuteAt::Row(t, r) => self.studio.row_mutes_of(TrackId(t)).get(r).copied().unwrap_or(false),
            MuteAt::Group(g) => self.projects.meta.group_muted.contains(&g),
        }
    }

    fn mute_name(&self, at: MuteAt) -> String {
        match at {
            MuteAt::Track(t) => self.studio.engine.session().track(TrackId(t)).map_or_else(|| "track".into(), |t| t.name.to_lowercase()),
            MuteAt::Row(t, r) => {
                let own = self.custom_kit_of(TrackId(t)).and_then(|k| k.on_row(r)).map(|i| i.alias.clone());
                own.unwrap_or_else(|| ROWS.get(r).copied().unwrap_or("row").to_string())
            }
            MuteAt::Group(g) => format!("group {g}"),
        }
    }

    /// What else has the hotkey of `at`, by name.
    fn mute_group_of(&self, at: MuteAt) -> Vec<String> {
        let Some(key) = self.mute_key(at) else { return Vec::new() };
        self.mute_places().into_iter().filter(|p| *p != at && self.mute_key(*p) == Some(key)).map(|p| self.mute_name(p)).collect()
    }

    /// `places` muted or not, those that are not yet.
    fn set_mutes(&mut self, places: &[MuteAt], on: bool) -> Task<Message> {
        let to: Vec<MuteAt> = places.iter().copied().filter(|p| self.muted_at(*p) != on).collect();
        let tracks: Vec<TrackId> = to.iter().filter_map(|p| if let MuteAt::Track(t) = p { Some(TrackId(*t)) } else { None }).collect();
        if !tracks.is_empty() {
            let r = self.studio.action("mute", |s, k| tracks.iter().try_for_each(|t| s.set_mute(k, *t, on)));
            self.report(r);
        }
        let mut tasks = Vec::new();
        for p in to {
            match p {
                MuteAt::Track(_) => {}
                MuteAt::Row(t, r) => tasks.push(self.update(Self::row_mute_to(TrackId(t), r, on))),
                MuteAt::Group(g) => self.canvas_flag(super::canvas_list::group_row(g), super::canvas_list::Flag::Mute),
            }
        }
        Task::batch(tasks)
    }

    pub(super) fn mute_key_msg(&mut self, m: MuteKeyMsg) -> Task<Message> {
        match m {
            MuteKeyMsg::Press(key) => {
                let all: Vec<MuteAt> = self.mute_places().into_iter().filter(|p| self.mute_key(*p) == Some(key)).collect();
                let on = all.iter().any(|p| !self.muted_at(*p));
                return self.set_mutes(&all, on);
            }
            MuteKeyMsg::Toggle(at) => return self.set_mutes(&[at], !self.muted_at(at)),
            MuteKeyMsg::Menu(at, window) => {
                // In pick mode a right click ends it.
                if self.ctx.picking.is_some() {
                    self.open_context(window, None, Under::Object);
                    return Task::none();
                }
                self.view.popup = None;
                self.movement.menu = None;
                self.ctx.menu = Some(CtxMenu { at: window, kind: MenuKind::MuteKey { of: at, no: None } });
                // The next key is the menu's, not a field's that still has the focus.
                let root = super::keys::MAIN_ROOT.into();
                return iced::advanced::widget::operate(iced::advanced::widget::operation::scope(
                    root,
                    iced::advanced::widget::operation::focusable::unfocus(),
                ));
            }
            MuteKeyMsg::Give(at, key) => {
                self.ctx.menu = None;
                self.projects.set_mute_key(self.studio.base_drums, at, key);
                let name = self.mute_name(at);
                let words = match key {
                    None => format!("{name} has no mute hotkey"),
                    Some(k) => match self.mute_group_of(at).as_slice() {
                        [] => format!("{} mutes {name}", k.label()),
                        others => format!("{} mutes {name} with {}", k.label(), others.join(", ")),
                    },
                };
                self.status = Some((words, Instant::now()));
            }
        }
        Task::none()
    }

    /// A key pressed while the hotkeys' menu is open (None: not for it).
    pub(super) fn mute_key_typed(&mut self, event: &keyboard::Event) -> Option<Task<Message>> {
        let keyboard::Event::KeyPressed { key, physical_key, modifiers, repeat: false, .. } = event else { return None };
        let Some(CtxMenu { kind: MenuKind::MuteKey { of, no }, .. }) = &mut self.ctx.menu else { return None };
        let of = *of;
        if !modifiers.is_empty() {
            return None;
        }
        if matches!(key, Key::Named(Named::Backspace | Named::Delete)) {
            return Some(self.mute_key_msg(MuteKeyMsg::Give(of, None)));
        }
        let key = Hotkey::of(key, physical_key)?;
        if let Hotkey::Letter(c) = key
            && let Some(whose) = mute_keys::reserved(c)
        {
            *no = Some(format!("{c} is {whose}: pick another"));
            return Some(Task::none());
        }
        Some(self.mute_key_msg(MuteKeyMsg::Give(of, Some(key))))
    }

    /// The mark of `at`, `h` high in the margin's first column.
    pub(super) fn mute_mark(&self, at: MuteAt, h: f32) -> Element<'_, Message> {
        let key = self.mute_key(at);
        let m = mark(key);
        let words = text(m.words).type_size(m.size).font(fonts::mono()).wrapping(text::Wrapping::None);
        let style = theme::icon_button(false);
        let b = button(container(words).padding(iced::Padding::ZERO.left(m.x)).center_y(Length::Fill).width(Length::Fill))
            .width(KEY_W)
            .height(h)
            .padding(0)
            .style(move |t, status| {
                let hover = matches!(status, button::Status::Hovered | button::Status::Pressed);
                button::Style { text_color: mark_ink(hover), ..style(t, status) }
            })
            .on_press(msg(MuteKeyMsg::Toggle(at)));
        let b = crate::ui::context_area::context_area(b, move |p| msg(MuteKeyMsg::Menu(at, p)));
        let tip = key.map_or_else(
            || "mute · right-click: give it a hotkey".to_string(),
            |k| format!("mute, or press {} · right-click: another hotkey", k.label()),
        );
        let tip = container(text(tip).type_size(theme::CAPTION)).padding([4, 8]).style(theme::popover);
        let b = container(b).id(iced::advanced::widget::Id::new(MARK_ID));
        tooltip(b, tip, tooltip::Position::Top).gap(4).into()
    }

    /// Track header `header` with track `t`'s mark before its fold chevron.
    pub(super) fn marked<'a>(&'a self, t: TrackId, header: Element<'a, Message>) -> Element<'a, Message> {
        // (Under the header's line, as what the header says.)
        let mark = container(self.mute_mark(MuteAt::Track(t.0), crate::ui::head_buttons::CELL_H)).height(HEADER_H - 1.0).align_y(Alignment::Center);
        stack![header, column![space().height(1), mark]].into()
    }

    /// The menu on the mark of `at` (`no`: why the key just pressed cannot be it).
    pub(super) fn mute_key_menu(&self, at: MuteAt, no: Option<&str>) -> Element<'_, Message> {
        let now = self.mute_key(at);
        let line = |s: String, c: Color| text(s).type_size(theme::CAPTION).color(c);
        let mut keys = Column::new().spacing(PICK_GAP);
        for r in Hotkey::offered() {
            keys = keys.push(
                Row::from_iter(r.into_iter().map(|k| {
                    let on = now == Some(k);
                    let word = text(k.label())
                        .type_size(theme::CAPTION)
                        .color(if on { theme::text() } else { theme::text_dim() })
                        .wrapping(text::Wrapping::None);
                    button(container(word).center(Length::Fill))
                        .width(PICK)
                        .height(PICK)
                        .padding(0)
                        .style(theme::tool_button(on))
                        .on_press(msg(MuteKeyMsg::Give(at, Some(k))))
                        .into()
                }))
                .spacing(PICK_GAP),
            );
        }
        let with = self.mute_group_of(at);
        let says = match no {
            Some(no) => line(no.to_string(), theme::text()),
            None if !with.is_empty() => line(format!("together with {}", with.join(", ")), theme::text_dim()),
            None => line("the same key on several mutes them together".into(), theme::text_faint()),
        };
        let mut col = column![
            menu::caption("mute hotkey"),
            text(super::context::short(&self.mute_name(at), super::context::NAME_MAX)).type_size(TEXT_SM).color(theme::text()),
            line("press a key, or pick one".into(), theme::text_dim()),
            keys,
            says,
        ]
        .spacing(6);
        if now.is_some() {
            col = col.push(hairline()).push(entry("no hotkey", msg(MuteKeyMsg::Give(at, None))));
        }
        self.with_todo(container(col).width(MENU_W))
    }
}

#[cfg(test)]
mod tests;
