//! The inspected track's name, edited where it stands in the inspector's head: a click on it makes
//! it a text field in the same type and place. Enter, or a click anywhere else, keeps what was
//! typed (one undo step), escape leaves the name as it was, and so does an empty one. Every track
//! has it: canvas and piano roll instruments, drum and audio tracks, a multitrack group. Main and
//! the auxes are not tracks and keep their names.
//!
//! **What a name may be** is what a dropped MIDI file's may (see `midi_file::tidy`,
//! `midi_drop::track_name`): lowercase, at most `midi_file::NAME_LEN` letters, a number after one another
//! track has; "drums" and "drums 2" are drum tracks' names. A drum track may have any (see
//! `drum_tracks`).
//!
//! The field takes the keys typed in it as any does (see `keys`). A press elsewhere takes its
//! focus: the press reaches the app after the widgets, which asks then whether the field still has it.

use super::{Message, Tangents};
use crate::midi_file::{self, NAME_LEN};
use crate::model::mix::Channel;
use crate::ui::theme::{self, Ruled as _, Typeset as _};
use iced::advanced::widget::{operate, operation};
use iced::widget::{button, container, text, text_input, tooltip};
use iced::{Element, Task};
use soundcraft_engine::model::TrackId;

/// The field's id.
pub const NAME_ID: &str = "tangents-track-name";
/// The name's type size in the head.
const SIZE: f32 = 15.0;

#[derive(Debug, Clone)]
pub enum NameMsg {
    /// The name of this track clicked.
    Edit(u64),
    Input(String),
    /// Enter, or a click elsewhere.
    Done,
}

/// A name being typed.
#[derive(Debug, Clone)]
pub struct Typing {
    /// Whose, in which project.
    track: TrackId,
    project: String,
    /// The name as the field opened with it, and as typed.
    was: String,
    typed: String,
}

impl Tangents {
    pub(super) fn head_name_msg(&mut self, m: NameMsg) -> Task<Message> {
        match m {
            NameMsg::Edit(t) => {
                let Some(track) = self.studio.engine.session().track(TrackId(t)) else { return Task::none() };
                let was = track.name.to_lowercase();
                self.view.popup = None;
                self.head_name = Some(Typing { track: track.id, project: self.projects.meta.id.clone(), typed: was.clone(), was });
                return super::keys::select_all_in(super::keys::MAIN_ROOT, NAME_ID);
            }
            NameMsg::Input(s) => {
                if let Some(n) = &mut self.head_name {
                    n.typed = s.to_lowercase().chars().take(NAME_LEN).collect();
                }
            }
            NameMsg::Done => self.head_name_done(),
        }
        Task::none()
    }

    /// What was typed kept: one undo step (none when it is empty or the same).
    fn head_name_done(&mut self) {
        let Some(n) = self.head_name.take().filter(|n| n.project == self.projects.meta.id && n.typed != n.was) else { return };
        let Some(name) = midi_file::tidy(&n.typed) else { return };
        let name = super::midi_drop::name_for(&self.studio, &name, n.track);
        let same = self.studio.engine.session().track(n.track).is_none_or(|t| t.name == name);
        if !same {
            let r = self.studio.action("rename track", |s, k| s.rename_track(k, n.track, &name));
            self.report(r);
        }
    }

    /// Escape: the name stays as it was. Whether one was being typed.
    pub(super) fn head_name_escape(&mut self) -> bool {
        self.head_name.take().is_some()
    }

    /// After the left button went down somewhere: the name kept, unless its field still has the focus.
    pub(super) fn head_name_press(&self) -> Task<Message> {
        if self.head_name.is_none() {
            return Task::none();
        }
        let field = operation::scope(super::keys::MAIN_ROOT.into(), operation::focusable::is_focused(NAME_ID.into()));
        operate(field).collect().then(|on| if on.contains(&true) { Task::none() } else { Task::done(Message::HeadName(NameMsg::Done)) })
    }

    /// After every message: the field is gone (another channel inspected): what was typed is kept.
    pub(super) fn head_name_follow(&mut self) {
        let shown = self.studio.channel_track(self.tab());
        if self.head_name.as_ref().is_some_and(|n| Some(n.track) != shown) {
            self.head_name_done();
        }
    }

    /// The name of `ch` in the head, `room` wide: a press on it edits it.
    pub(super) fn head_name(&self, ch: Channel, room: f32) -> Element<'_, Message> {
        let track = self.studio.channel_track(ch).filter(|_| !matches!(ch, Channel::Main | Channel::Aux(_)));
        if let Some(n) = self.head_name.as_ref().filter(|n| Some(n.track) == track) {
            return text_input("name", &n.typed)
                .id(NAME_ID)
                .on_input(|s| Message::HeadName(NameMsg::Input(s)))
                .on_submit(Message::HeadName(NameMsg::Done))
                .ruled(SIZE, [0.0, 0.0])
                .font(theme::name())
                .width(room)
                .into();
        }
        let shown = crate::ui::toolbar::cut_in(&self.channel_name(ch), room, |s| theme::text_w_in(s, SIZE, theme::name()));
        let words = text(shown).type_size(SIZE).font(theme::name()).wrapping(text::Wrapping::None);
        let Some(t) = track else { return words.into() };
        let name = button(words).padding(0).style(|_, _| button::Style { text_color: theme::text(), ..button::Style::default() });
        let tip = container(text("rename").type_size(theme::CAPTION)).padding([4, 8]).style(theme::popover);
        tooltip(name.on_press(Message::HeadName(NameMsg::Edit(t.0))), tip, tooltip::Position::Bottom).gap(4).into()
    }
}

#[cfg(test)]
mod tests;
