//! A drum track's header: fold chevron and its name ("drums", "drums 2"...), the drum
//! instrument (a small dropdown: the built-in kit or any hosted instrument), its editor button
//! when it has a window, the kit, the "no sound yet" legend when the kit lacks rows, then hide
//! unused rows, mute, and (an added track's) remove. The top header also has "+" (add a drum
//! track). Its messages act on the edited drum track; the app sends them through
//! `Message::OnDrums` for this header's track.

use crate::app::{Message, Part};
use crate::model::drums::HEADER_H;
use crate::state::Popup;
use crate::ui::icons::{Icon, icon};
use crate::ui::menu::{self, caption};
use crate::ui::popover::{Align, anchored};
use crate::ui::theme::{self, TEXT_SM};
use iced::widget::{button, container, row, space, text};
use iced::{Alignment, Element, Length};

pub struct Header<'a> {
    pub name: String,
    pub color: iced::Color,
    pub collapsed: bool,
    /// Showing only the used rows.
    pub hide_unused: bool,
    /// An added track (the default one cannot go), and whether "+" shows here (the top header,
    /// with room for another track).
    pub removable: bool,
    pub can_add: bool,
    /// "+ audio" shows here (the top header when there are no audio tracks).
    pub add_audio: bool,
    pub popup: Option<Popup>,
    pub instrument: String,
    /// The kit choices of a built-in kit instrument (labels, current), if it has a `kit`.
    pub kit: Option<(Vec<String>, usize)>,
    pub has_editor: bool,
    /// Some rows of the current kit make no sound.
    pub missing: bool,
    pub muted: bool,
    pub choices: Option<Element<'a, Message>>,
}

impl<'a> Header<'a> {
    pub fn view(mut self) -> Element<'a, Message> {
        let chevron = button(
            row![
                icon(if self.collapsed { Icon::ChevronRight } else { Icon::ChevronDown }, 13.0, theme::TEXT_DIM),
                theme::dot(self.color, 6.0),
                text(self.name.clone()).size(theme::TEXT_MD).font(theme::WORDMARK)
            ]
            .spacing(6)
            .align_y(Alignment::Center),
        )
        .padding([4, 8])
        .style(theme::trigger(false))
        .on_press(Message::ToggleDrums);
        let open = self.popup == Some(Popup::DrumInstrument);
        let trigger = button(
            row![
                text(self.instrument.clone()).size(TEXT_SM).color(theme::TEXT_DIM).wrapping(text::Wrapping::None),
                icon(Icon::ChevronDown, 11.0, theme::TEXT_FAINT)
            ]
            .spacing(5)
            .align_y(Alignment::Center),
        )
        .padding([3, 8])
        .style(theme::trigger(open))
        .on_press(Message::Toggle(Popup::DrumInstrument));
        let pick = anchored(trigger, self.choices.take(), Align::Start, Message::Dismiss);
        let mut r = row![chevron, pick].spacing(6).align_y(Alignment::Center);
        if self.has_editor {
            r = r.push(
                button(row![icon(Icon::Window, 12.0, theme::TEXT_DIM), text("editor").size(theme::CAPTION)].spacing(5).align_y(Alignment::Center))
                    .padding([3, 10])
                    .style(theme::pill)
                    .on_press(Message::OpenEditor(Part::Drums)),
            );
        }
        if let Some((labels, current)) = self.kit.take() {
            let mut seg = iced::widget::Row::new().spacing(2).padding(2);
            for (i, l) in labels.into_iter().enumerate() {
                seg = seg.push(
                    button(text(l).size(theme::CAPTION)).padding([2, 8]).style(theme::segment(i == current)).on_press(Message::DrumKit(i as f32)),
                );
            }
            r = r.push(row![caption("kit"), container(seg).style(theme::segments)].spacing(6).align_y(Alignment::Center));
        }
        r = r.push(space().width(Length::Fill));
        if self.missing && !self.collapsed {
            r = r.push(
                row![container(space()).width(8).height(1).style(theme::hairline(theme::white(80))), caption("no sound yet")]
                    .spacing(6)
                    .align_y(Alignment::Center),
            );
        }
        let tip = |e: Element<'a, Message>, s: &'static str| -> Element<'a, Message> {
            iced::widget::tooltip(e, container(text(s).size(theme::CAPTION)).padding([4, 8]).style(theme::popover), iced::widget::tooltip::Position::Top).gap(4).into()
        };
        r = r.push(tip(
            menu::icon_button(Icon::Rows, 14.0, Some(Message::ToggleHideUnused), self.hide_unused),
            if self.hide_unused { "show every row" } else { "hide unused rows" },
        ));
        r = r.push(menu::icon_button(
            if self.muted { Icon::SpeakerOff } else { Icon::Speaker },
            14.0,
            Some(Message::ToggleMute(Part::Drums)),
            self.muted,
        ));
        if self.removable {
            r = r.push(tip(menu::icon_button(Icon::Trash, 13.0, Some(Message::RemoveDrumTrack), false), "remove this drum track (undo brings it back)"));
        }
        if self.can_add {
            r = r.push(tip(menu::icon_button(Icon::Plus, 13.0, Some(Message::AddDrumTrack), false), "add a drum track"));
        }
        if self.add_audio {
            r = r.push(crate::ui::audio_header::add_button());
        }
        let line = container(space()).width(Length::Fill).height(1).style(theme::hairline(theme::LINE));
        iced::widget::column![line, container(r).padding([0, 8]).height(HEADER_H - 1.0).align_y(Alignment::Center)].into()
    }
}
