//! An audio track's header: fold chevron, colour dot and name (the file's), what it is ("loop ·
//! 2 bars", "one-shot"), "file missing" when its audio is not there, then mute and remove. The
//! top one also has "+ audio" (the file dialog; files can also be dropped on the window).

use crate::app::Message;
use crate::app::audio::AudioMsg;
use crate::model::drums::HEADER_H;
use crate::ui::icons::{Icon, icon};
use crate::ui::menu::{self, caption};
use crate::ui::theme;
use iced::widget::{button, container, row, space, text, tooltip};
use iced::{Alignment, Element, Length};

pub struct Header {
    pub track: u64,
    pub name: String,
    pub color: iced::Color,
    pub collapsed: bool,
    /// "loop · 2 bars", "one-shot".
    pub what: String,
    pub missing: bool,
    pub muted: bool,
    /// The top header: "+ audio" shows here.
    pub can_add: bool,
}

fn msg(m: AudioMsg) -> Message {
    Message::Audio(m)
}

/// The tooltip under an icon button.
pub fn tip<'a>(e: Element<'a, Message>, s: &'static str) -> Element<'a, Message> {
    tooltip(e, container(text(s).size(theme::CAPTION)).padding([4, 8]).style(theme::popover), tooltip::Position::Top).gap(4).into()
}

/// "+ audio": the file dialog.
pub fn add_button<'a>() -> Element<'a, Message> {
    let b = button(row![icon(Icon::Plus, 11.0, theme::TEXT_DIM), text("audio").size(theme::CAPTION)].spacing(4).align_y(Alignment::Center))
        .padding([2, 8])
        .style(theme::pill)
        .on_press(msg(AudioMsg::Open));
    tip(b.into(), "add audio files (or drop them on the window)")
}

impl Header {
    pub fn view<'a>(self) -> Element<'a, Message> {
        let t = self.track;
        let chevron = button(
            row![
                icon(if self.collapsed { Icon::ChevronRight } else { Icon::ChevronDown }, 13.0, theme::TEXT_DIM),
                theme::dot(self.color, 6.0),
                text(self.name).size(theme::TEXT_MD).font(theme::WORDMARK).wrapping(text::Wrapping::None)
            ]
            .spacing(6)
            .align_y(Alignment::Center),
        )
        .padding([4, 8])
        .style(theme::trigger(false))
        .on_press(msg(AudioMsg::Fold(t)));
        let mut r = row![chevron, caption(self.what)].spacing(8).align_y(Alignment::Center);
        if self.missing {
            r = r.push(
                row![container(space()).width(8).height(1).style(theme::hairline(theme::white(80))), caption("file missing")].spacing(6).align_y(Alignment::Center),
            );
        }
        r = r.push(space().width(Length::Fill));
        r = r.push(menu::icon_button(if self.muted { Icon::SpeakerOff } else { Icon::Speaker }, 14.0, Some(msg(AudioMsg::Mute(t))), self.muted));
        r = r.push(tip(menu::icon_button(Icon::Trash, 13.0, Some(msg(AudioMsg::Remove(t))), false), "remove this audio track (undo brings it back)"));
        if self.can_add {
            r = r.push(add_button());
        }
        let line = container(space()).width(Length::Fill).height(1).style(theme::hairline(theme::LINE));
        iced::widget::column![line, container(r).padding([0, 8]).height(HEADER_H - 1.0).align_y(Alignment::Center)].into()
    }
}
