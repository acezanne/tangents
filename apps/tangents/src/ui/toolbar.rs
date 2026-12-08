//! The toolbar, its controls floating straight on the background: the project (list, new) on the
//! left, undo / play / redo in the middle, the musical settings (root, mode, tempo, grid,
//! shuffle) and the window controls (fullscreen, settings) on the right. Every control opens its
//! popover in place. There is no metre: a bar is a cycle of four beats, and the grid alone says
//! how it is divided.

use crate::app::Message;
use crate::model::grid::Grid;
use crate::model::scales::NOTE_NAMES;
use crate::state::Popup;
use crate::ui::icons::{Icon, icon};
use crate::ui::menu::{self, caption};
use crate::ui::popover::{Align, anchored};
use crate::ui::theme::{self, TEXT_SM};
use crate::ui::drag_value::drag_value;
use iced::widget::{Row, button, container, mouse_area, row, slider, space, text, text_input};
use iced::{Alignment, Element, Length, mouse};

/// Id of the tempo field.
pub const TEMPO_ID: &str = "tangents-tempo";

pub struct Toolbar<'a> {
    pub popup: Option<Popup>,
    pub playing: bool,
    pub can_undo: bool,
    pub can_redo: bool,
    pub name: &'a str,
    pub root: u8,
    pub mode: &'a str,
    pub mode_filter: &'a str,
    pub tempo_text: &'a str,
    pub grid: Grid,
    /// The grid menu's number field.
    pub grid_text: &'a str,
    /// The shuffle, 0 to 1.
    pub swing: f32,
    pub fullscreen: bool,
    /// The projects and settings panels (built by the app).
    pub projects: Option<Element<'a, Message>>,
    pub settings: Option<Element<'a, Message>>,
    /// The export popup (built by the app, while open), and the session record's elapsed time
    /// while it captures.
    pub export: Option<Element<'a, Message>>,
    pub session: Option<String>,
}

fn sep<'a>() -> Element<'a, Message> {
    container(space()).width(1).height(18).style(theme::hairline(theme::LINE_STRONG)).into()
}

impl<'a> Toolbar<'a> {
    fn open(&self, p: Popup) -> bool {
        self.popup == Some(p)
    }

    pub fn view(mut self) -> Element<'a, Message> {
        let left = self.left();
        let centre = row![
            menu::icon_button(Icon::Undo, 18.0, self.can_undo.then_some(Message::Undo), false),
            button(container(icon(if self.playing { Icon::Pause } else { Icon::Play }, 20.0, theme::TEXT)).center(Length::Fill))
                .width(42)
                .height(42)
                .padding(0)
                .style(theme::play_button(self.playing))
                .on_press(Message::TogglePlay),
            menu::icon_button(Icon::Redo, 18.0, self.can_redo.then_some(Message::Redo), false),
        ]
        .spacing(theme::ITEM_GAP + 4.0)
        .align_y(Alignment::Center);
        let right = self.right();
        let bar = row![
            container(left).width(Length::Fill).align_left(Length::Fill),
            centre,
            container(right).width(Length::Fill).align_right(Length::Fill),
        ]
        .align_y(Alignment::Center)
        .padding([0.0, theme::TOOLBAR_PAD])
        .height(theme::TOOLBAR_H);
        bar.into()
    }

    fn left(&mut self) -> Element<'a, Message> {
        let open = self.open(Popup::Projects);
        let name = button(
            row![
                icon(Icon::Folder, 16.0, if open { theme::TEXT } else { theme::TEXT_DIM }),
                text(self.name.to_string()).size(theme::TEXT_MD).color(theme::TEXT_DIM).wrapping(text::Wrapping::None)
            ]
            .spacing(8)
            .align_y(Alignment::Center),
        )
        .padding([6, 10])
        .height(30)
        .style(theme::trigger(open))
        .on_press(Message::Toggle(Popup::Projects));
        let projects = anchored(name, self.projects.take(), Align::Start, Message::Dismiss);
        // Clear of the macOS traffic lights, which share the row.
        row![space().width((theme::TRAFFIC_LIGHTS_W - theme::ITEM_GAP / 2.0).max(0.0)), projects, menu::icon_button(Icon::Plus, 16.0, Some(Message::NewProject), false)]
            .spacing(theme::ITEM_GAP / 2.0)
            .align_y(Alignment::Center)
            .into()
    }

    fn right(&mut self) -> Element<'a, Message> {
        let root = anchored(
            menu::trigger(Some("key"), NOTE_NAMES[usize::from(self.root % 12)].to_lowercase(), self.open(Popup::Root), Message::Toggle(Popup::Root)),
            self.open(Popup::Root).then(|| menu::roots_menu(self.root, Message::SetRoot)),
            Align::Start,
            Message::Dismiss,
        );
        let mode = anchored(
            menu::trigger(None, self.mode.to_string(), self.open(Popup::Mode), Message::Toggle(Popup::Mode)),
            self.open(Popup::Mode).then(|| menu::modes_menu(self.mode, self.mode_filter, Message::SetMode)),
            Align::Start,
            Message::Dismiss,
        );
        let tempo_field = text_input("120", self.tempo_text)
            .id(TEMPO_ID)
            .on_input(Message::TempoInput)
            .on_submit(Message::TempoDone)
            .size(theme::TEXT_MD)
            .width(54)
            .padding([5, 8])
            .style(theme::field);
        // Drag up or down on the tempo to change it (shift: finely); a click types.
        let tempo_drag = drag_value(row![tempo_field, caption("bpm")].spacing(6).align_y(Alignment::Center), Message::TempoDrag, Message::TempoDragEnd);
        let tempo = mouse_area(tempo_drag)
            .on_scroll(|d| {
                let y = match d {
                    mouse::ScrollDelta::Lines { y, .. } => y,
                    mouse::ScrollDelta::Pixels { y, .. } => y / 8.0,
                };
                Message::TempoStep(if y > 0.0 { 1.0 } else { -1.0 })
            })
            .interaction(mouse::Interaction::ResizingVertically);
        let grid = anchored(
            menu::trigger(Some("grid"), self.grid.label(), self.open(Popup::Grid), Message::Toggle(Popup::Grid)),
            self.open(Popup::Grid).then(|| menu::grid_menu(self.grid, self.grid_text, Message::SetGrid)),
            Align::End,
            Message::Dismiss,
        );
        let shuffle = row![
            caption("shuffle"),
            slider(0.0..=1.0, self.swing, Message::SetSwing).step(0.01_f32).width(64).style(theme::thin_slider),
            container(text(format!("{:.0}%", self.swing * 100.0)).size(TEXT_SM).color(theme::TEXT_DIM)).width(32),
        ]
        .spacing(8)
        .align_y(Alignment::Center);
        // Export and the session record, towards the project end.
        let export = anchored(
            menu::icon_button(Icon::Export, 16.0, Some(Message::Toggle(Popup::Export)), self.open(Popup::Export)),
            self.export.take(),
            Align::End,
            Message::Dismiss,
        );
        let toggle = Message::Export(crate::app::export::ExportMsg::Session);
        let session: Element<'a, Message> = match self.session.take() {
            Some(elapsed) => button(row![icon(Icon::Session, 14.0, theme::REC), text(elapsed).size(TEXT_SM)].spacing(6).align_y(Alignment::Center))
                .padding([4, 10])
                .style(theme::session_button(true))
                .on_press(toggle)
                .into(),
            None => iced::widget::tooltip(
                button(container(icon(Icon::Session, 16.0, theme::TEXT_DIM)).center(Length::Fill)).width(30).height(30).padding(0).style(theme::session_button(false)).on_press(toggle),
                container(text("session record").size(theme::CAPTION)).padding([4, 8]).style(theme::popover),
                iced::widget::tooltip::Position::Bottom,
            )
            .gap(4)
            .into(),
        };
        let full = menu::icon_button(if self.fullscreen { Icon::Shrink } else { Icon::Expand }, 16.0, Some(Message::Fullscreen), false);
        let gear = anchored(
            menu::icon_button(Icon::Gear, 17.0, Some(Message::Toggle(Popup::Settings)), self.open(Popup::Settings)),
            self.settings.take(),
            Align::End,
            Message::Dismiss,
        );
        // Groups (key, time: tempo, grid and shuffle, window) set apart by a hairline with room
        // around it.
        let group = |items: Vec<Element<'a, Message>>| Row::from_vec(items).spacing(theme::ITEM_GAP / 2.0).align_y(Alignment::Center);
        row![group(vec![root.into(), mode.into()]), sep(), group(vec![tempo.into(), grid.into(), shuffle.into()]), sep(), group(vec![export.into(), session]), sep(), group(vec![full, gear.into()])]
            .spacing(theme::GROUP_GAP / 2.0 + 2.0)
            .align_y(Alignment::Center)
            .into()
    }
}
