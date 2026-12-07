//! The toolbar, its controls floating straight on the background: the project (list, new) on the
//! left, undo / play / redo in the middle, the musical settings (root, mode, time signature,
//! tempo, grid, shuffle) and the window controls (fullscreen, settings) on the right. Every control opens its popover in place.

use crate::app::Message;
use crate::model::grid::{GRIDS, Grid};
use crate::model::scales::{COMMON_COUNT, NOTE_NAMES, mode_names};
use crate::state::Popup;
use crate::ui::icons::{Icon, icon};
use crate::ui::menu::{self, caption, item};
use crate::ui::popover::{Align, anchored};
use crate::ui::theme::{self, TEXT_SM};
use crate::ui::drag_value::drag_value;
use iced::widget::{Row, button, column, container, mouse_area, row, slider, space, text, text_input};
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
    pub meter: (u32, u32),
    pub tempo_text: &'a str,
    pub grid: Grid,
    /// The shuffle, 0 to 1.
    pub swing: f32,
    pub fullscreen: bool,
    /// The projects and settings panels (built by the app).
    pub projects: Option<Element<'a, Message>>,
    pub settings: Option<Element<'a, Message>>,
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
            self.open(Popup::Root).then(|| self.roots()),
            Align::Start,
            Message::Dismiss,
        );
        let mode = anchored(
            menu::trigger(None, self.mode.to_string(), self.open(Popup::Mode), Message::Toggle(Popup::Mode)),
            self.open(Popup::Mode).then(|| self.modes()),
            Align::Start,
            Message::Dismiss,
        );
        let (n, d) = self.meter;
        let sig = anchored(
            menu::trigger(None, format!("{n}/{d}"), self.open(Popup::SigNum), Message::Toggle(Popup::SigNum)),
            self.open(Popup::SigNum).then(|| self.meters()),
            Align::End,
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
            self.open(Popup::Grid).then(|| self.grids()),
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
        let full = menu::icon_button(if self.fullscreen { Icon::Shrink } else { Icon::Expand }, 16.0, Some(Message::Fullscreen), false);
        let gear = anchored(
            menu::icon_button(Icon::Gear, 17.0, Some(Message::Toggle(Popup::Settings)), self.open(Popup::Settings)),
            self.settings.take(),
            Align::End,
            Message::Dismiss,
        );
        // Groups (key, metre and tempo, grid, window) set apart by a hairline with room around it.
        let group = |items: Vec<Element<'a, Message>>| Row::from_vec(items).spacing(theme::ITEM_GAP / 2.0).align_y(Alignment::Center);
        row![group(vec![root.into(), mode.into()]), sep(), group(vec![sig.into(), tempo.into()]), sep(), group(vec![grid.into(), shuffle.into()]), sep(), group(vec![full, gear.into()])]
            .spacing(theme::GROUP_GAP / 2.0 + 2.0)
            .align_y(Alignment::Center)
            .into()
    }

    fn roots(&self) -> Element<'a, Message> {
        let mut rows = column![].spacing(4);
        for chunk in (0..12u8).collect::<Vec<_>>().chunks(4) {
            let mut r = Row::new().spacing(4);
            for &i in chunk {
                let on = i == self.root % 12;
                r = r.push(
                    button(container(text(NOTE_NAMES[usize::from(i)].to_lowercase()).size(TEXT_SM)).center_x(Length::Fill))
                        .width(44)
                        .padding([6, 0])
                        .style(theme::segment(on))
                        .on_press(Message::SetRoot(i)),
                );
            }
            rows = rows.push(r);
        }
        menu::panel(column![caption("root"), rows].spacing(8).padding(6))
    }

    fn modes(&self) -> Element<'a, Message> {
        let names = mode_names();
        let shown = menu::filter_labels(&names, self.mode_filter);
        let filtering = !self.mode_filter.trim().is_empty();
        let items = shown.iter().map(|m| item(*m, Message::SetMode((*m).to_string()), *m == self.mode)).collect();
        let list = menu::list(items, (!filtering).then_some(COMMON_COUNT), 240.0, 360.0);
        menu::panel(menu::filtered(self.mode_filter, Message::ModeFilter, list))
    }

    fn meters(&self) -> Element<'a, Message> {
        let (n, d) = self.meter;
        let chips = |values: &[u32], current: u32, make: &dyn Fn(u32) -> Message| {
            let mut r = Row::new().spacing(3);
            for &v in values {
                r = r.push(
                    button(container(text(v.to_string()).size(TEXT_SM)).center_x(Length::Fill))
                        .width(30)
                        .padding([5, 0])
                        .style(theme::segment(v == current))
                        .on_press(make(v)),
                );
            }
            r
        };
        let nums: Vec<u32> = (1..=8).collect();
        let more: Vec<u32> = (9..=16).collect();
        menu::panel(
            column![
                caption("beats per bar"),
                chips(&nums, n, &|v| Message::SetMeter(v, d)),
                chips(&more, n, &|v| Message::SetMeter(v, d)),
                space().height(4),
                caption("beat"),
                chips(&[2, 4, 8, 16], d, &|v| Message::SetMeter(n, v)),
            ]
            .spacing(6)
            .padding(6),
        )
    }

    fn grids(&self) -> Element<'a, Message> {
        let items = GRIDS.iter().map(|g| item(g.label(), Message::SetGrid(*g), *g == self.grid)).collect();
        menu::panel(menu::list(items, Some(6), 120.0, 400.0))
    }
}
