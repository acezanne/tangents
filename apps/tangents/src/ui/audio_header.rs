//! An audio track's header: fold chevron, colour dot and name (the file's), what it is ("loop ·
//! 2 bars", "one-shot"), "file missing" when its audio is not there, then record, extract,
//! mute and solo, and remove. An
//! empty one (from the add menu) has "choose" (the file dialog; a file dropped on the window
//! goes into it too).

use crate::ui::theme::Typeset as _;
use crate::app::Message;
use crate::app::audio::AudioMsg;
use crate::model::drums::HEADER_H;
use crate::ui::icons::{Icon, icon};
use crate::ui::menu::{self, caption};
use crate::ui::popover::{Align, anchored};
use crate::ui::theme;
use iced::widget::{button, container, row, space, text, tooltip};
use iced::{Alignment, Element, Length};

pub struct Header<'a> {
    pub track: u64,
    pub name: String,
    pub color: iced::Color,
    pub collapsed: bool,
    /// "loop · 2 bars", "one-shot".
    pub what: String,
    pub missing: bool,
    pub muted: bool,
    pub soloed: bool,
    /// It has no file yet: "choose" shows.
    pub empty: bool,
    /// Its recording helper is open; a take is on its way.
    pub rec_open: bool,
    pub recording: bool,
    /// The extract popup, while open.
    pub extract: Option<Element<'a, Message>>,
}

/// The record button's and the extract button's ids (what the tests measure).
pub const REC_ID: &str = "audio.head.rec";
pub const EXTRACT_ID: &str = "audio.head.extract";

fn msg(m: AudioMsg) -> Message {
    Message::Audio(m)
}

/// The tooltip under an icon button.
pub fn tip<'a>(e: Element<'a, Message>, s: &'static str) -> Element<'a, Message> {
    tooltip(e, container(text(s).type_size(theme::CAPTION)).padding([4, 8]).style(theme::popover), tooltip::Position::Top).gap(4).into()
}

/// "choose": the file dialog, into empty track `t`.
fn choose_button<'a>(t: u64) -> Element<'a, Message> {
    let b = button(row![icon(Icon::Folder, 11.0, theme::text_dim()), text("choose").type_size(theme::CAPTION)].spacing(4).align_y(Alignment::Center))
        .padding([2, 8])
        .style(theme::pill)
        .on_press(msg(AudioMsg::Open(t)));
    tip(b.into(), "choose an audio file for this track (or drop one on the window)")
}

impl<'a> Header<'a> {
    pub fn view(self) -> Element<'a, Message> {
        let t = self.track;
        let chevron = button(
            row![
                icon(if self.collapsed { Icon::ChevronRight } else { Icon::ChevronDown }, theme::CHEVRON, theme::text_dim()),
                theme::dot(self.color, 6.0),
                text(self.name).type_size(theme::TEXT_MD).font(theme::name()).wrapping(text::Wrapping::None)
            ]
            .spacing(6)
            .align_y(Alignment::Center),
        )
        .padding([4.0, theme::CHEVRON_PAD_X])
        .style(theme::trigger(false))
        .on_press(msg(AudioMsg::Fold(t)));
        // Dragged up or down: the track's height (see `app::heights`).
        let chevron = crate::app::heights::handle(chevron, t);
        let mut r = row![chevron, caption(self.what)].spacing(8).align_y(Alignment::Center);
        if self.missing {
            r = r.push(
                row![container(space()).width(8).height(1).style(theme::hairline(theme::ink(80))), caption("file missing")].spacing(6).align_y(Alignment::Center),
            );
        }
        r = r.push(space().width(Length::Fill));
        if self.empty {
            r = r.push(choose_button(t));
        }
        // Extract (notes from the audio), then record, directly left of mute and solo.
        let has_audio = !self.empty && !self.missing;
        let open = self.extract.is_some();
        let trigger = menu::icon_button(Icon::Extract, 14.0, has_audio.then_some(Message::Toggle(crate::state::Popup::Extract(t))), open);
        let trigger = if has_audio { tip(trigger, "notes from this audio: melody to shape, or drums") } else { trigger };
        r = r.push(container(anchored(trigger, self.extract, Align::End, Message::Dismiss)).id(EXTRACT_ID));
        let rec_tip = if self.recording { "recording: click to cancel the take" } else { "record into this track" };
        r = r.push(container(crate::ui::head_buttons::rec(self.rec_open, self.recording, crate::app::record::toggle(t), rec_tip)).id(REC_ID));
        let solo = Message::Mix(crate::app::mixer::MixMsg::Solo(crate::model::mix::Channel::Audio(t)));
        r = r.push(crate::ui::head_buttons::mute_solo(self.muted, self.soloed, msg(AudioMsg::Mute(t)), solo));
        r = r.push(tip(menu::icon_button(Icon::Trash, 13.0, Some(msg(AudioMsg::Remove(t))), false), "remove this audio track (undo brings it back)"));
        let line = container(space()).width(Length::Fill).height(1).style(theme::hairline(theme::line()));
        iced::widget::column![line, container(r).padding([0.0, theme::HEADER_PAD_X]).height(HEADER_H - 1.0).align_y(Alignment::Center)].into()
    }
}

#[cfg(test)]
mod tests {
    use iced::advanced::widget::{Id, Operation};

    /// In the window, an audio track's header: extract first, then record (by mute and solo).
    #[test]
    fn in_the_window_extract_comes_before_record() {
        let Ok(mut l) = crate::look::Look::new(crate::app::Tangents::boot(None)) else {
            eprintln!("no GPU: skipped");
            return;
        };
        l.step("size=1440x900").unwrap();
        l.step("msg=rec").unwrap();
        struct B(Vec<(&'static str, iced::Rectangle)>);
        impl Operation for B {
            fn traverse(&mut self, operate: &mut dyn FnMut(&mut dyn Operation)) {
                operate(self);
            }
            fn container(&mut self, id: Option<&Id>, bounds: iced::Rectangle) {
                for n in [super::REC_ID, super::EXTRACT_ID] {
                    if id == Some(&Id::new(n)) {
                        self.0.push((n, bounds));
                    }
                }
            }
        }
        let mut b = B(Vec::new());
        l.operate(&mut b);
        let at = |n: &str| b.0.iter().find(|x| x.0 == n).map(|x| x.1).unwrap_or_else(|| panic!("{n} in the header"));
        let (rec, extract) = (at(super::REC_ID), at(super::EXTRACT_ID));
        assert!(extract.x + extract.width <= rec.x, "extract {extract:?} before record {rec:?}");
        assert!((rec.center_y() - extract.center_y()).abs() <= 1.0, "on one line");
    }
}
