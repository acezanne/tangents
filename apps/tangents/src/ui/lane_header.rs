//! The automation lane's header: fold chevron, "automation", the parameter it shows (a dropdown
//! of the instrument's parameters, those with automation marked with a dot), a clear action, and
//! a note when the keyboard acts on the lane's points.

use crate::ui::theme::Typeset as _;
use crate::app::Message;
use crate::model::automation::HEADER_H;
use crate::state::Popup;
use crate::ui::controls;
use crate::ui::icons::{Icon, icon};
use crate::ui::menu::caption;
use crate::ui::popover::{Align, anchored};
use crate::ui::theme::{self, TEXT_SM};
use iced::widget::{button, container, row, space, text};
use iced::{Alignment, Element, Length};

pub struct Header<'a> {
    pub open: bool,
    pub popup: Option<Popup>,
    /// The parameter's label, and whether it has automation; `None` when the lane is unavailable.
    pub param: Option<(String, bool)>,
    pub has_points: bool,
    /// The wave stamp: on, its icon, and the readout while one is dragged.
    pub stamp: bool,
    pub stamp_icon: Icon,
    pub stamp_label: Option<String>,
    /// The keyboard acts on the lane.
    pub focused: bool,
    pub choices: Option<Element<'a, Message>>,
}

/// The dot that marks automation, in lists and on the trigger.
pub const MARK: &str = "•";

impl<'a> Header<'a> {
    pub fn view(mut self) -> Element<'a, Message> {
        let chevron = button(
            row![
                icon(if self.open { Icon::ChevronDown } else { Icon::ChevronRight }, theme::CHEVRON, theme::text_dim()),
                text("automation").type_size(theme::TEXT_MD).font(theme::name())
            ]
            .spacing(6)
            .align_y(Alignment::Center),
        )
        .padding([4.0, theme::CHEVRON_PAD_X])
        .style(theme::trigger(false))
        .on_press(Message::ToggleLane);
        let mut r = row![chevron].spacing(6).align_y(Alignment::Center);
        if let Some((name, automated)) = self.param.take() {
            let open = self.popup == Some(Popup::LaneParam);
            let mut inner = row![text(name).type_size(TEXT_SM).color(theme::text()).wrapping(text::Wrapping::None)].spacing(5).align_y(Alignment::Center);
            if automated {
                inner = inner.push(text(MARK).type_size(TEXT_SM).color(theme::accent()));
            }
            inner = inner.push(controls::caret(open));
            let trigger = button(inner).padding([3, 8]).style(theme::trigger(open)).on_press(Message::Toggle(Popup::LaneParam));
            r = r.push(anchored(trigger, self.choices.take(), Align::Start, Message::Dismiss));
            r = r.push(
                button(text("clear").type_size(theme::CAPTION))
                    .padding([3, 10])
                    .style(theme::pill)
                    .on_press_maybe(self.has_points.then_some(Message::ClearLane)),
            );
            let stamp = button(
                row![icon(self.stamp_icon, 13.0, if self.stamp { theme::text() } else { theme::text_dim() }), text("wave").type_size(theme::CAPTION)]
                    .spacing(5)
                    .align_y(Alignment::Center),
            )
            .padding([3, 10])
            .style(theme::trigger(self.stamp))
            .on_press(Message::LaneStamp);
            r = r.push(iced::widget::tooltip(
                stamp,
                container(
                    text("drag a box in the lane: the wave tool's kind as points; the wheel while dragging sets the frequency").type_size(theme::CAPTION),
                )
                .padding([4, 8])
                .style(theme::popover),
                iced::widget::tooltip::Position::Bottom,
            ));
            if let Some(l) = self.stamp_label.take() {
                r = r.push(caption(l));
            }
        }
        r = r.push(space().width(Length::Fill));
        if self.focused {
            r = r.push(row![text(MARK).type_size(TEXT_SM).color(theme::accent()), caption("keys edit points")].spacing(6).align_y(Alignment::Center));
        }
        let line = container(space()).width(Length::Fill).height(1).style(theme::hairline(theme::line()));
        iced::widget::column![line, container(r).padding([0.0, theme::HEADER_PAD_X]).height(HEADER_H - 1.0).align_y(Alignment::Center)].into()
    }
}
