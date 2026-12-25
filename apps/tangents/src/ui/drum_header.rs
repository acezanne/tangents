//! A drum track's header: fold chevron and its name ("drums", "drums 2"...), the drum
//! instrument (a small dropdown: the built-in kit or any hosted instrument), its editor button
//! when it has a window, the kit, the "no sound yet" legend when the kit lacks rows, then hide
//! unused rows, mute, duplicate, and (an added track's) remove. The top header also has "+" (add a drum
//! track). Its messages act on the edited drum track; the app sends them through
//! `Message::OnDrums` for this header's track.

use crate::ui::theme::Typeset as _;
use crate::app::{Message, Part};
use crate::model::drums::HEADER_H;
use crate::state::Popup;
use crate::ui::controls;
use crate::ui::icons::{Icon, icon};
use crate::ui::menu::{self, caption};
use crate::ui::popover::{Align, anchored};
use crate::ui::theme::{self, TEXT_SM};
use iced::widget::{button, container, row, space, text};
use iced::{Alignment, Element, Length};

pub struct Header<'a> {
    pub track: u64,
    pub name: String,
    pub color: iced::Color,
    pub collapsed: bool,
    /// Showing only the used rows.
    pub hide_unused: bool,
    /// An added track (the default one cannot go). Tracks are added from the rail's "+".
    pub removable: bool,
    pub popup: Option<Popup>,
    pub instrument: String,
    /// The drum sampler's kits as shown (its `kit` value, label) and the current one, if it plays.
    pub kit: Option<(Vec<(usize, String)>, usize)>,
    pub has_editor: bool,
    /// Some rows of the current kit make no sound.
    pub missing: bool,
    pub muted: bool,
    pub soloed: bool,
    /// Its mixer channel (solo is the mixer's).
    pub channel: crate::model::mix::Channel,
    pub choices: Option<Element<'a, Message>>,
    /// The header's width (0: not laid out yet).
    pub room: f32,
    /// With the kit group on "custom": the chosen kit's name (none chosen: `None`), and the
    /// chooser's panel while it is open.
    pub custom: Option<(Option<String>, Option<Element<'a, Message>>)>,
    /// The custom kit the track names is not in the kits folder.
    pub kit_missing: Option<String>,
    /// Its recording helper is open; a take is on its way (see `app::drum_record`).
    pub rec_open: bool,
    pub recording: bool,
}

/// The line of buttons at the right, the gaps and the paddings: what the header's words have not.
const FIXED_W: f32 = 250.0;
/// The remove button and its gap (a drum track added has one).
const REMOVE_W: f32 = 28.0;
const KIT_PAD: [f32; 2] = [2.0, 9.0];

impl<'a> Header<'a> {
    /// Whether the kits' switch fits between the words and the buttons.
    fn kit_fits(&self) -> bool {
        let Some((labels, _)) = &self.kit else { return true };
        let labels: Vec<&str> = labels.iter().map(|(_, l)| l.as_str()).collect();
        let words = theme::text_w_in(&self.name, theme::TEXT_MD, theme::name()) + theme::text_w(&self.instrument, TEXT_SM);
        let remove = if self.removable { REMOVE_W } else { 0.0 };
        FIXED_W + remove + words + controls::group_width(&labels, KIT_PAD[1]) <= self.room
    }

    pub fn view(mut self) -> Element<'a, Message> {
        let chevron = button(
            row![
                theme::fold_chevron(self.collapsed),
                theme::dot(self.color, 6.0),
                text(self.name.clone()).type_size(theme::TEXT_MD).font(theme::name())
            ]
            .spacing(6)
            .align_y(Alignment::Center),
        )
        .padding([4.0, theme::CHEVRON_PAD_X])
        .style(theme::trigger(false))
        .on_press(Message::ToggleDrums);
        // Dragged up or down: the track's height (see `app::heights`).
        let chevron = crate::app::heights::handle(chevron, self.track);
        let open = self.popup == Some(Popup::DrumInstrument);
        let trigger =
            button(controls::with_caret(text(self.instrument.clone()).type_size(TEXT_SM).color(theme::text_dim()).wrapping(text::Wrapping::None), open))
                .padding([3, 8])
                .style(theme::trigger(open))
                .on_press(Message::Toggle(Popup::DrumInstrument));
        let pick = anchored(trigger, self.choices.take(), Align::Start, Message::Dismiss);
        let mut r = row![chevron, pick].spacing(6).align_y(Alignment::Center);
        if self.has_editor {
            r = r.push(
                button(row![icon(Icon::Window, 12.0, theme::text_dim()), text("editor").type_size(theme::CAPTION)].spacing(5).align_y(Alignment::Center))
                    .padding([3, 10])
                    .style(theme::pill)
                    .on_press(Message::OpenEditor(Part::Drums)),
            );
        }
        // Too narrow for it, the kits' switch is left to the inspector (which has the same one).
        let fits = self.kit_fits();
        if let Some((labels, current)) = self.kit.take().filter(|_| fits) {
            let seg = controls::group_padded(labels.into_iter().map(|(i, l)| (l, i == current, Some(Message::DrumKit(i as f32)))).collect(), KIT_PAD);
            r = r.push(row![caption("kit"), seg].spacing(6).align_y(Alignment::Center));
        }
        if let Some((name, panel)) = self.custom.take() {
            let open = panel.is_some();
            let label = name.unwrap_or_else(|| "choose…".into());
            let trigger = button(controls::with_caret(text(label).type_size(TEXT_SM).color(theme::text_dim()).wrapping(text::Wrapping::None), open))
                .padding([3, 8])
                .style(theme::trigger(open))
                .on_press(Message::Toggle(Popup::CustomKit));
            r = r.push(anchored(trigger, panel, Align::Start, Message::Dismiss));
        }
        if let Some(name) = self.kit_missing.take() {
            r = r.push(caption(format!("kit \"{name}\" is missing: silent")));
        }
        r = r.push(space().width(Length::Fill));
        if self.missing && !self.collapsed {
            r = r.push(
                row![container(space()).width(8).height(1).style(theme::hairline(theme::ink(80))), caption("no sound yet")]
                    .spacing(6)
                    .align_y(Alignment::Center),
            );
        }
        let tip = |e: Element<'a, Message>, s: &'static str| -> Element<'a, Message> {
            iced::widget::tooltip(
                e,
                container(text(s).type_size(theme::CAPTION)).padding([4, 8]).style(theme::popover),
                iced::widget::tooltip::Position::Top,
            )
            .gap(4)
            .into()
        };
        r = r.push(tip(
            menu::icon_button(Icon::Rows, 14.0, Some(Message::ToggleHideUnused), self.hide_unused),
            if self.hide_unused { "show every row" } else { "hide unused rows" },
        ));
        r = r.push(crate::ui::head_buttons::rec(
            self.rec_open,
            self.recording,
            crate::app::drum_record::toggle(self.track),
            "record from the midi inputs and the home row keys: at once; again stops, then keeps the piece picked",
        ));
        let solo = Message::Mix(crate::app::mixer::MixMsg::Solo(self.channel));
        r = r.push(crate::ui::head_buttons::mute_solo(self.muted, self.soloed, Message::ToggleMute(Part::Drums), solo));
        r = r.push(tip(menu::icon_button(Icon::Duplicate, 13.0, Some(Message::DuplicateDrumTrack), false), "duplicate track"));
        if self.removable {
            r = r.push(tip(
                menu::icon_button(Icon::Trash, 13.0, Some(Message::RemoveDrumTrack), false),
                "remove this drum track (undo brings it back)",
            ));
        }
        let line = container(space()).width(Length::Fill).height(1).style(theme::hairline(theme::line()));
        iced::widget::column![line, container(r).padding([0.0, theme::HEADER_PAD_X]).height(HEADER_H - 1.0).align_y(Alignment::Center)].into()
    }
}
