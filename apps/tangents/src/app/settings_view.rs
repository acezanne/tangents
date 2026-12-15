//! The inspector's track settings: the "override global settings" section under the header, and
//! the colour picker the header's small swatch opens.
//!
//! The section is folded by default to one quiet row (a small accent dot on it says some
//! setting is overridden). Open, it lists the track's key, scale, grid and shuffle (a drum track
//! only grid and shuffle): a setting that follows the project shows the project's value faintly
//! ("c · global"); one the track overrides shows its own value brightly, with a cross that puts
//! it back to the global one.

use crate::ui::theme::Typeset as _;
use super::settings::Ov;
use super::{Message, Tangents};
use crate::model::scales::NOTE_NAMES;
use crate::state::Popup;
use crate::ui::icons::{Icon, icon};
use crate::ui::menu::{self, caption};
use crate::ui::palette::{self, COLUMNS, PALETTE, SIGNATURES};
use crate::ui::popover::{Align, anchored};
use crate::ui::theme::{self, TEXT_SM};
use iced::widget::{Column, Row, button, column, container, mouse_area, row, slider, space, text, text_input};
use iced::{Alignment, Background, Border, Color, Element, Length, Padding};
use soundcraft_engine::model::TrackId;

/// The width of a setting's label column.
const LABEL_W: f32 = 52.0;
/// A palette swatch.
const SWATCH: f32 = 18.0;

/// Id of the colour picker's hex field.
pub const HEX_ID: &str = "tangents-hex";

fn reset<'a>(on: Message) -> Element<'a, Message> {
    let b = button(container(icon(Icon::Reset, 10.0, theme::text_dim())).center(Length::Fill))
        .width(18)
        .height(18)
        .padding(0)
        .style(theme::icon_button(false))
        .on_press(on);
    iced::widget::tooltip(
        b,
        container(text("back to global").type_size(theme::CAPTION)).padding([4, 8]).style(theme::popover),
        iced::widget::tooltip::Position::Left,
    )
    .gap(4)
    .into()
}

/// A value: bright when the track's own, else the global one faintly.
fn value<'a>(v: String, own: bool) -> Element<'a, Message> {
    if own {
        text(v).type_size(TEXT_SM).color(theme::text()).wrapping(text::Wrapping::None).into()
    } else {
        row![
            text(v).type_size(TEXT_SM).color(theme::text_faint()).wrapping(text::Wrapping::None),
            text("· global").type_size(theme::CAPTION).color(theme::text_faint())
        ]
        .spacing(5)
        .align_y(Alignment::Center)
        .into()
    }
}

fn setting_row<'a>(label: &'a str, body: Element<'a, Message>, own: bool, on_reset: Message) -> Element<'a, Message> {
    let end: Element<'a, Message> = if own { reset(on_reset) } else { space().width(18).height(18).into() };
    row![container(caption(label)).width(LABEL_W), container(body).width(Length::Fill), end].spacing(6).align_y(Alignment::Center).height(28).into()
}

impl Tangents {
    /// The override section of the inspected track (none for main and the aux returns).
    pub(super) fn overrides(&self) -> Option<Element<'_, Message>> {
        let (t, drums) = self.override_track()?;
        let own = self.settings_of(t);
        let any = own.overrides();
        let open = self.view.overrides_open;
        let mut head = row![text("override global settings").type_size(theme::CAPTION).color(if open { theme::text_dim() } else { theme::text_faint() })]
            .spacing(7)
            .align_y(Alignment::Center);
        if any {
            head = head.push(theme::dot(theme::accent(), 5.0));
        }
        let head = button(
            row![head, space().width(Length::Fill), icon(if open { Icon::ChevronDown } else { Icon::ChevronRight }, 11.0, theme::text_faint())]
                .align_y(Alignment::Center),
        )
        .padding([4, 6])
        .width(Length::Fill)
        .style(theme::trigger(false))
        .on_press(Message::ToggleOverrides);
        if !open {
            return Some(head.into());
        }
        let e = self.effective(t);
        let id = t.0;
        let pop = |p: Popup| self.view.popup == Some(p);
        let mut rows = Column::new().spacing(0).padding(Padding { left: 6.0, right: 2.0, ..Padding::ZERO });
        if !drums {
            let root = anchored(
                button(crate::ui::controls::with_caret(
                    value(NOTE_NAMES[usize::from(e.root % 12)].to_lowercase(), own.root.is_some()),
                    pop(Popup::OvRoot),
                ))
                .padding([3, 6])
                .style(theme::trigger(pop(Popup::OvRoot)))
                .on_press(Message::Toggle(Popup::OvRoot)),
                pop(Popup::OvRoot).then(|| menu::roots_menu(e.root, move |r| Message::Override(id, Ov::Root(Some(r))))),
                Align::Start,
                Message::Dismiss,
            );
            rows = rows.push(setting_row("key", root.into(), own.root.is_some(), Message::Override(id, Ov::Root(None))));
            let mode = anchored(
                button(crate::ui::controls::with_caret(value(e.mode.clone(), own.mode.is_some()), pop(Popup::OvMode)))
                    .padding([3, 6])
                    .style(theme::trigger(pop(Popup::OvMode)))
                    .on_press(Message::Toggle(Popup::OvMode)),
                pop(Popup::OvMode).then(|| menu::modes_menu(&e.mode, &self.view.mode_filter, move |m| Message::Override(id, Ov::Mode(Some(m))))),
                Align::Start,
                Message::Dismiss,
            );
            rows = rows.push(setting_row("scale", mode.into(), own.mode.is_some(), Message::Override(id, Ov::Mode(None))));
        }
        let grid = anchored(
            button(crate::ui::controls::with_caret(value(e.grid.label(), own.grid.is_some()), pop(Popup::OvGrid)))
                .padding([3, 6])
                .style(theme::trigger(pop(Popup::OvGrid)))
                .on_press(Message::Toggle(Popup::OvGrid)),
            pop(Popup::OvGrid).then(|| menu::grid_menu(e.grid, &self.view.grid_text, move |g| Message::Override(id, Ov::Grid(Some(g))))),
            Align::Start,
            Message::Dismiss,
        );
        rows = rows.push(setting_row("grid", grid.into(), own.grid.is_some(), Message::Override(id, Ov::Grid(None))));
        let has_swing = own.swing.is_some();
        let shuffle = row![
            slider(0.0..=1.0, e.swing, move |v| Message::Override(id, Ov::Swing(Some(v)))).step(0.01_f32).width(72).style(theme::thin_slider),
            value(format!("{:.0}%", e.swing * 100.0), has_swing),
        ]
        .spacing(8)
        .align_y(Alignment::Center);
        rows = rows.push(setting_row("shuffle", shuffle.into(), has_swing, Message::Override(id, Ov::Swing(None))));
        // An instrument's part in the chord field (canvas and piano roll instruments alike).
        if !drums {
            let role = own.chord_role;
            let back = Message::Chords(super::chords::ChordMsg::Role(id, self.default_chord_role(t)));
            rows = rows.push(setting_row("chords", self.chord_role_row(t), role.is_some(), back));
        }
        Some(column![head, rows].spacing(2).into())
    }

    /// The colour trigger of the inspector's header: a small ringed swatch (the colour dot itself
    /// is the sends pad's puck).
    pub(super) fn colour_trigger(&self, t: TrackId, color: Color) -> Element<'_, Message> {
        let open = self.view.popup == Some(Popup::Colour);
        let b = button(space().width(9).height(9))
            .padding(0)
            .width(13)
            .height(13)
            .style(move |_, status| {
                // Always the track's own colour; a ring when it is about to be pressed.
                let hot = open || matches!(status, button::Status::Hovered | button::Status::Pressed);
                button::Style {
                    background: Some(Background::Color(color)),
                    border: Border { color: if hot { theme::text() } else { Color::TRANSPARENT }, width: 1.0, radius: 3.5.into() },
                    ..button::Style::default()
                }
            })
            .on_press(Message::Toggle(Popup::Colour));
        let b = iced::widget::tooltip(
            b,
            container(text("colour").type_size(theme::CAPTION)).padding([4, 8]).style(theme::popover),
            iced::widget::tooltip::Position::Bottom,
        )
        .gap(4);
        anchored(b, open.then(|| self.colour_menu(t, color)), Align::Start, Message::Dismiss).into()
    }

    /// The colour picker, top to bottom, its groups a little apart: the signature row, the
    /// palette, the custom colours (two rows), then a hex field, the system colour panel and the
    /// default. The slots of the track's colour wear the selected ring, in every group.
    fn colour_menu(&self, t: TrackId, current: Color) -> Element<'_, Message> {
        let id = t.0;
        let mut signature = Row::new().spacing(6);
        for slot in SIGNATURES {
            signature = signature.push(match slot {
                Some(c) => swatch(c, palette::ringed(slot, current), Message::SetColor(id, Some(c))),
                None => empty_ring(),
            });
        }
        let mut grid = Column::new().spacing(6);
        for chunk in PALETTE.chunks(COLUMNS) {
            let mut r = Row::new().spacing(6);
            for &c in chunk {
                r = r.push(swatch(c, palette::ringed(Some(c), current), Message::SetColor(id, Some(c))));
            }
            grid = grid.push(r);
        }
        let mut custom = Column::new().spacing(6);
        for (row_n, chunk) in self.custom_colors.chunks(COLUMNS).enumerate() {
            let mut r = Row::new().spacing(6);
            for (k, &slot) in chunk.iter().enumerate() {
                let n = row_n * COLUMNS + k;
                r = r.push(match slot {
                    Some(c) => {
                        let b = mouse_area(swatch(c, palette::ringed(slot, current), Message::CustomColor(id, n)))
                            .on_right_press(Message::ClearCustom(n));
                        crate::ui::audio_header::tip(b.into(), "right-click to clear")
                    }
                    None => crate::ui::audio_header::tip(add_slot(Message::CustomColor(id, n)), "pick a colour for this slot"),
                });
            }
            custom = custom.push(r);
        }
        let hex = text_input(&palette::hex(current), &self.view.color_text)
            .id(HEX_ID)
            .on_input(Message::ColorText)
            .on_submit(Message::ColorTyped(id))
            .type_size(TEXT_SM)
            .padding([5, 8])
            .width(Length::Fill)
            .style(theme::field);
        let mut tail = row![].spacing(6).align_y(Alignment::Center);
        if super::os_color::AVAILABLE {
            tail = tail.push(crate::ui::controls::action("system…", Some(Message::SystemColor(id))));
        }
        tail = tail.push(space().width(Length::Fill));
        tail = tail.push(crate::ui::controls::action("default", Some(Message::SetColor(id, None))));
        let rule = container(space().height(1)).width(Length::Fill).style(theme::hairline(theme::line_strong())).height(1);
        let w = COLUMNS as f32 * (SWATCH + 6.0) - 6.0;
        let foot = column![rule, hex, tail].spacing(8);
        menu::panel(column![signature, grid, custom, foot].spacing(GROUP_GAP).padding(6).width(w + 12.0))
    }
}

/// The space between the colour picker's groups (twice that inside one).
const GROUP_GAP: f32 = 12.0;

/// A colour slot holding `c`, ringed when it is the track's colour (`on`).
fn swatch<'a>(c: Color, on: bool, press: Message) -> Element<'a, Message> {
    button(space().width(SWATCH).height(SWATCH))
        .padding(0)
        .width(SWATCH)
        .height(SWATCH)
        .style(move |_, status| {
            let hot = matches!(status, button::Status::Hovered | button::Status::Pressed);
            button::Style {
                background: Some(Background::Color(c)),
                border: Border {
                    color: if on {
                        theme::text()
                    } else if hot {
                        theme::fade(theme::text(), 0.6)
                    } else {
                        Color::TRANSPARENT
                    },
                    width: if on { 2.0 } else { 1.0 },
                    radius: (SWATCH / 2.0).into(),
                },
                shadow: iced::Shadow { color: theme::fade(c, if on || hot { 0.7 } else { 0.0 }), offset: iced::Vector::ZERO, blur_radius: 8.0 },
                ..button::Style::default()
            }
        })
        .on_press(press)
        .into()
}

/// The faint hollow ring of an empty slot's edge (brighter while `hot`).
fn ring_border(hot: bool) -> Border {
    Border { color: theme::fade(theme::text(), if hot { 0.55 } else { 0.18 }), width: 1.0, radius: (SWATCH / 2.0).into() }
}

/// An empty signature slot: a faint ring that does nothing (a readout).
fn empty_ring<'a>() -> Element<'a, Message> {
    container(space()).width(SWATCH).height(SWATCH).style(|_| container::Style { border: ring_border(false), ..container::Style::default() }).into()
}

/// An empty custom slot: a faint ring with a small "+" that picks a colour for it.
fn add_slot<'a>(press: Message) -> Element<'a, Message> {
    button(container(icon(Icon::Plus, 8.0, theme::text_faint())).center(SWATCH))
        .padding(0)
        .width(SWATCH)
        .height(SWATCH)
        .style(|_, status| button::Style {
            border: ring_border(matches!(status, button::Status::Hovered | button::Status::Pressed)),
            ..button::Style::default()
        })
        .on_press(press)
        .into()
}
