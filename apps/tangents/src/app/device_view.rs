//! The device section of a "midi out" track's inspector, and its device chooser (see `device`).

use super::device::{DeviceMsg, generic_ref};
use super::{Message, Tangents};
use crate::device_data::{self, Device, DeviceRef, Orientation, Param, Via, usage};
use crate::model::settings::MidiSetting;
use crate::state::Popup;
use crate::ui::device_bar::{self, Bar, BarInput};
use crate::ui::popover::{Align, anchored};
use crate::ui::theme::{self, CAPTION, TEXT_SM};
use crate::ui::{controls, menu};
use iced::widget::{Column, button, column, container, row, scrollable, space, text, text_input};
use iced::{Alignment, Element, Length, Padding};
use soundcraft_engine::model::TrackId;

/// The parameter name's column, and the value's.
/// A parameter's bar, on the right of its row (under its name when that is long).
const BAR_W: f32 = 64.0;
/// About how wide a character of a parameter's name is.
const CHAR_W: f32 = 5.8;
const VALUE_W: f32 = 56.0;
/// The "×" (unset) at a row's end, kept when it is not there so the bars line up.
const UNSET_W: f32 = 18.0;
/// Entries the chooser lists at most (type to find the rest).
const LISTED: usize = 160;
/// A device with this many parameters or more shows its sections folded.
const LONG: usize = 150;

fn msg(m: DeviceMsg) -> Message {
    Message::Device(m)
}

fn small(s: impl Into<String>, color: iced::Color) -> Element<'static, Message> {
    text(s.into()).size(CAPTION).color(color).into()
}

/// A parameter's usage as one line for its tooltip ("0–63 off; 64–127 on"), shortened when long.
pub fn usage_text(items: &[usage::Usage]) -> Option<String> {
    let parts: Vec<String> = items
        .iter()
        .map(|u| match u {
            usage::Usage::Range { from, to, label, .. } => format!("{from}–{to} {}", label.to_lowercase()),
            usage::Usage::Value { at, label } => format!("{at} {}", label.to_lowercase()),
            usage::Usage::Note(s) => s.to_lowercase(),
        })
        .collect();
    if parts.is_empty() {
        return None;
    }
    let mut s = parts.join("; ");
    if s.chars().count() > 400 {
        s = s.chars().take(399).collect::<String>() + "…";
    }
    Some(s)
}

/// The words for `p` at raw `v`: its usage's, else the number (from the middle when it rests
/// there).
pub fn value_text(p: &Param, span: device_data::Span, v: u16) -> String {
    if let Some(l) = usage::label(&p.usage, v) {
        return l.to_lowercase();
    }
    if p.orientation == Orientation::Centered {
        let mid = (i32::from(span.min) + i32::from(span.max) + 1) / 2;
        let d = i32::from(v) - mid;
        return if d > 0 { format!("+{d}") } else { d.to_string() };
    }
    v.to_string()
}

/// The device data's credit, its link opening midi.guide (the chooser's foot, settings).
pub fn credit() -> Element<'static, Message> {
    button(text(device_data::CREDIT).size(CAPTION).color(theme::text_faint()))
        .padding(0)
        .style(theme::icon_button(false))
        .on_press(msg(DeviceMsg::Credit))
        .into()
}

impl Tangents {
    /// The device section of the inspected channel, when its track sends to MIDI.
    pub(super) fn device_section(&self, t: TrackId) -> Option<Element<'_, Message>> {
        let m = self.device_setting(t);
        if !m.out {
            return None;
        }
        let id = t.0;
        let open = self.view.popup == Some(Popup::Device(id));
        let said = match &m.device {
            None => "none".to_string(),
            Some(d) if *d == generic_ref() => "generic midi controllers".into(),
            Some(d) if self.device_missing(t) => format!("{} · not found", d.label()),
            Some(d) => d.label(),
        };
        let trigger =
            button(controls::with_caret(text(said).size(TEXT_SM).color(if m.device.is_some() { theme::text() } else { theme::text_dim() }), open))
                .padding([3, 6])
                .style(theme::trigger(open))
                .on_press(Message::Toggle(Popup::Device(id)));
        let chooser = anchored(trigger, open.then(|| self.device_chooser(id, &m)), Align::Start, Message::Dismiss);
        let mut head = row![menu::caption("device"), chooser].spacing(6).align_y(Alignment::Center);
        let device = self.device_of(t);
        if let Some(d) = &device {
            let n = d.params.len();
            let mut words = format!("{n} parameters");
            if d.skipped > 0 {
                words.push_str(&format!(" · {} skipped", d.skipped));
            }
            head = head.push(space().width(Length::Fill)).push(small(words, theme::text_faint()));
        }
        let mut col = Column::new().spacing(6).push(head);
        match (&m.device, &device) {
            (None, _) => {}
            (Some(_), None) if self.device_missing(t) => {
                col = col.push(small("its file is not here: the values stay with the track", theme::text_faint()));
            }
            (Some(_), None) => col = col.push(small("reading…", theme::text_faint())),
            (Some(_), Some(d)) => col = col.push(self.device_params(t, &m, d)),
        }
        Some(container(col).padding(Padding { bottom: 6.0, ..Padding::ZERO }).into())
    }

    /// The parameters: a filter, send all, pinned first, then the sections.
    fn device_params(&self, t: TrackId, m: &MidiSetting, d: &Device) -> Element<'_, Message> {
        let id = t.0;
        let filter = text_input("filter parameters", &self.gear.param_filter)
            .on_input(|s| msg(DeviceMsg::ParamFilter(s)))
            .size(TEXT_SM)
            .padding([4, 8])
            .style(theme::field)
            .width(Length::Fill);
        let send = button(text("send all").size(CAPTION)).padding([3, 8]).style(theme::pill).on_press(msg(DeviceMsg::SendAll(id)));
        let on_open = controls::toggle("on open", m.send_on_open, Some(msg(DeviceMsg::SendOnOpen(id))));
        let mut col = Column::new().spacing(4).push(row![filter, send, on_open].spacing(6).align_y(Alignment::Center));
        let words: Vec<String> = self.gear.param_filter.split_whitespace().map(str::to_lowercase).collect();
        let matches = |p: &Param| {
            let hay = format!("{} {} {}", p.section, p.name, p.description).to_lowercase();
            words.iter().all(|w| hay.contains(w.as_str()))
        };
        // Pinned, in the order pinned.
        let pinned: Vec<&Param> = m.pinned.iter().filter_map(|k| d.param(k)).filter(|p| matches(p)).collect();
        if !pinned.is_empty() {
            col = col.push(menu::caption("pinned"));
            for p in pinned {
                col = col.push(self.device_param_row(t, m, p, true));
            }
        }
        let sections = d.sections();
        let first = sections.first().map(|s| s.0.clone());
        for (name, idx) in sections {
            let shown: Vec<&Param> = idx.iter().filter_map(|i| d.params.get(*i)).filter(|p| matches(p)).collect();
            if shown.is_empty() {
                continue;
            }
            // Open while filtering; else as first shown (a short list open, a long one folded but
            // for its first section when nothing is pinned), flipped by a click.
            let by_default = d.params.len() < LONG || (m.pinned.is_empty() && first.as_ref() == Some(&name));
            let open = !words.is_empty() || (by_default != self.gear.open.contains(&name));
            let set = shown.iter().filter(|p| m.values.contains_key(&p.key())).count();
            let count = if set > 0 { format!("{} · {set} set", shown.len()) } else { shown.len().to_string() };
            let chevron = if open { crate::ui::icons::Icon::ChevronDown } else { crate::ui::icons::Icon::ChevronRight };
            let header = button(
                row![
                    crate::ui::icons::icon(chevron, 10.0, theme::text_faint()),
                    text(name.to_lowercase()).size(TEXT_SM).color(theme::text_dim()),
                    small(count, theme::text_faint())
                ]
                .spacing(6)
                .align_y(Alignment::Center),
            )
            .padding([3, 0])
            .style(theme::icon_button(false))
            .on_press(msg(DeviceMsg::Section(name.clone())));
            col = col.push(header);
            if open {
                for p in shown {
                    col = col.push(self.device_param_row(t, m, p, false));
                }
            }
        }
        // The drum rows on the device's own notes.
        if self.studio.is_drum_track(t) && !d.triggers.is_empty() {
            col = col.push(controls::toggle("use the device's drum notes", m.device_notes, Some(msg(DeviceMsg::DeviceNotes(t.0)))));
            if m.device_notes {
                let found = super::device::row_sounds(d);
                let words: Vec<String> = found
                    .iter()
                    .filter_map(|(r, i)| {
                        Some(format!(
                            "{} → {} {}",
                            crate::model::drums::ROWS.get(*r)?,
                            d.triggers.get(*i)?.name.to_lowercase(),
                            d.triggers.get(*i)?.note
                        ))
                    })
                    .collect();
                col = col.push(small(if words.is_empty() { "no row found among its sounds".into() } else { words.join(" · ") }, theme::text_faint()));
                let channels: std::collections::BTreeSet<u8> = d.triggers.iter().filter_map(|t| t.channel).collect();
                if channels.len() > 1 {
                    col = col.push(small(
                        format!("it plays its sounds on {} channels; tangents sends on ch {}", channels.len(), m.channel),
                        theme::text_faint(),
                    ));
                }
            }
        }
        let nrpn = d.params.iter().any(|p| p.nrpn.is_some());
        let mut foot = row![small("lanes and the matrix move these as it plays · a mixdown sends nothing", theme::text_faint())].spacing(8);
        if nrpn {
            foot = foot.push(space().width(Length::Fill)).push(controls::toggle("nrpn null", m.nrpn_null, Some(msg(DeviceMsg::NrpnNull(t.0)))));
        }
        col.push(foot.align_y(Alignment::Center)).into()
    }

    /// One parameter: pin, name, slider (stepped where it names settings), value, and the
    /// address it goes on (cc or nrpn, where it has both). Its bar is a bound control (see
    /// `bind`): its auto-automate lane opens under it (`pinned`: in the pinned list, a slot of
    /// its own there).
    fn device_param_row(&self, t: TrackId, m: &MidiSetting, p: &Param, pinned_list: bool) -> Element<'_, Message> {
        let id = t.0;
        let key = p.key();
        let via = m.via.get(&key).copied();
        let Some((addr, span)) = p.chosen(via) else { return space().into() };
        let dragging = self.gear.dragging.as_ref().filter(|d| d.0 == id && d.1 == key).map(|d| d.2);
        let set = dragging.or_else(|| m.values.get(&key).copied());
        let rest = span.default.unwrap_or(if p.orientation == Orientation::Centered { (span.min + span.max).div_ceil(2) } else { span.min });
        // Driven by rows (or a loop being tried): where they have it now (shown, and read out).
        let target = self.device_target(id, &key);
        let driven = target.as_ref().and_then(|tg| self.moved_target(tg)).map(|x| (x.round().max(0.0) as u16).clamp(span.min, span.max));
        let v = driven.or(set).unwrap_or(rest).clamp(span.min, span.max);
        let pinned = m.pinned.contains(&key);
        // The pin's light on the inspector's left edge (its button's ground hangs out).
        let pin = container(
            button(controls::led(pinned, theme::accent(), true))
                .padding([2, 3])
                .style(theme::icon_button(false))
                .on_press(msg(DeviceMsg::Pin(id, key.clone()))),
        )
        .padding(Padding { left: -3.0, ..Padding::ZERO });
        let mut name = p.name.to_lowercase();
        if p.placeholder() {
            name = format!("{name} ·");
        }
        // The name takes the row; the bar and the value sit compact on its right, or on a line
        // of their own under a long name.
        let extras = UNSET_W + if p.cc.is_some() && p.nrpn.is_some() { 34.0 } else { 0.0 };
        // The pane less its chrome and the scrollbar's gutter, less the pin, the bar, the value,
        // the buttons and the gaps between them.
        let room = self.view.pane_w - 2.0 * theme::PANEL_PAD - 14.0 - (20.0 + BAR_W + VALUE_W + extras + 24.0);
        let long = name.chars().count() as f32 * CHAR_W > room;
        let name_el =
            container(text(name).size(TEXT_SM).color(if set.is_some() { theme::text() } else { theme::text_dim() }).wrapping(text::Wrapping::None))
                .width(Length::Fill)
                .clip(true);
        let steps = if p.discrete() { usage::steps(&p.usage) } else { Vec::new() };
        let at = if steps.len() >= 2 {
            steps.iter().rposition(|s| s.0 <= v).unwrap_or(0) as f32 / (steps.len() - 1) as f32
        } else {
            f32::from(v - span.min) / f32::from((span.max - span.min).max(1))
        };
        let shape = Bar {
            at,
            set: set.is_some() || driven.is_some(),
            steps: if steps.len() >= 2 { steps.len() } else { 0 },
            centred: p.orientation == Orientation::Centered,
        };
        let k1 = key.clone();
        let bar: Element<'_, BarInput> = iced::widget::canvas(shape).width(BAR_W).height(device_bar::HEIGHT).into();
        let ch = self.channel_of_track(t).unwrap_or(crate::model::mix::Channel::Inst(0));
        let host = crate::app::autoauto::RowAt::place(&format!("device t{id} {key}{}", if pinned_list { " pinned" } else { "" }), ch);
        let slot = self.auto_slot(&host);
        let axes = target.map(|tg| vec![vec![tg]]).unwrap_or_default();
        let bar = self.bound_bar(axes, Some(host), bar, move |i| msg(DeviceMsg::Bar(id, k1.clone(), i)));
        let readout = if set.is_some() || driven.is_some() { value_text(p, span, v) } else { "unset".into() };
        let value = container(
            text(readout).size(CAPTION).color(if driven.is_some() { theme::accent() } else if set.is_some() { theme::text_dim() } else { theme::text_faint() }).wrapping(text::Wrapping::None),
        )
        .width(VALUE_W)
        .clip(true);
        let mut r = row![bar, value].spacing(6).align_y(Alignment::Center);
        if p.cc.is_some() && p.nrpn.is_some() {
            let now = if matches!(addr, soundcraft_mix::device_out::DeviceAddr::Nrpn7(..) | soundcraft_mix::device_out::DeviceAddr::Nrpn14(..)) {
                Via::Nrpn
            } else {
                Via::Cc
            };
            let next = if now == Via::Cc { Via::Nrpn } else { Via::Cc };
            let word = if now == Via::Cc { "cc" } else { "nrpn" };
            r = r.push(button(text(word).size(CAPTION)).padding([1, 4]).style(theme::icon_button(via.is_some())).on_press(msg(DeviceMsg::Via(
                id,
                key.clone(),
                Some(next),
            ))));
        }
        r = r.push(if set.is_some() {
            Element::from(
                button(text("×").size(CAPTION))
                    .padding([1, 4])
                    .width(UNSET_W)
                    .style(theme::icon_button(false))
                    .on_press(msg(DeviceMsg::Unset(id, key))),
            )
        } else {
            space().width(UNSET_W).into()
        });
        let r: Element<'_, Message> = if long {
            column![row![pin, name_el].spacing(6).align_y(Alignment::Center), row![space().width(Length::Fill), r]]
                .spacing(1)
                .width(Length::Fill)
                .into()
        } else {
            row![pin, name_el, r].spacing(6).align_y(Alignment::Center).width(Length::Fill).into()
        };
        let mut tip = format!("{} · {}", p.section.to_lowercase(), addr.id());
        for s in [p.description.as_str(), p.notes.as_str()].into_iter().filter(|s| !s.is_empty()) {
            tip.push('\n');
            tip.push_str(s);
        }
        // What its values mean (the dataset's usage), when it says.
        if let Some(u) = usage_text(&p.usage) {
            tip.push('\n');
            tip.push_str(&u);
        }
        let r = iced::widget::tooltip(
            r,
            container(text(tip).size(CAPTION)).padding([4, 8]).max_width(320).style(theme::popover),
            iced::widget::tooltip::Position::Bottom,
        )
        .gap(4);
        column![r, slot].into()
    }

    /// The chooser: a filter, none, the generic controllers, recent, the user's, the dataset's by
    /// maker; the credit and the user's folder at the foot.
    /// The chooser for track `id`'s device.
    fn device_chooser(&self, id: u64, m: &MidiSetting) -> Element<'_, Message> {
        self.device_list(m.device.clone(), true, move |to| msg(DeviceMsg::Choose(id, to)))
    }

    /// The device chooser (a track's, or a MIDI interface's "+ device"): `now` marked, "none"
    /// offered when `none`, a choice sent through `on`.
    pub(super) fn device_list(&self, now: Option<DeviceRef>, none: bool, choose: impl Fn(Option<DeviceRef>) -> Message) -> Element<'_, Message> {
        let field = text_input("type a maker or a device", &self.gear.filter)
            .id(menu::FILTER_ID)
            .on_input(|s| msg(DeviceMsg::Filter(s)))
            .size(TEXT_SM)
            .padding([6, 10])
            .style(theme::field);
        let pick = |label: String, to: Option<DeviceRef>, on: bool| {
            button(text(label).size(TEXT_SM).wrapping(text::Wrapping::None))
                .padding([3, 10])
                .width(Length::Fill)
                .style(theme::menu_item(on))
                .on_press(choose(to))
        };
        let group = |name: &str| container(menu::caption(name.to_string())).padding(Padding { top: 6.0, right: 10.0, bottom: 1.0, left: 10.0 });
        let mut col = Column::new().spacing(1).width(Length::Fill);
        let filtering = !self.gear.filter.trim().is_empty();
        if !filtering {
            if none {
                col = col.push(pick("none".into(), None, now.is_none()));
            }
            col = col.push(pick("generic midi controllers".into(), Some(generic_ref()), now == Some(generic_ref())));
        }
        match &self.gear.index {
            None => col = col.push(container(small("looking for devices…", theme::text_faint())).padding([4, 10])),
            Some(ix) => {
                let found = ix.filtered(&self.gear.filter);
                let recent: Vec<&DeviceRef> = self.gear.recent.iter().filter(|r| found.iter().any(|e| e.id == **r)).collect();
                if !recent.is_empty() && !filtering {
                    col = col.push(group("recent"));
                    for r in recent {
                        col = col.push(pick(r.label(), Some(r.clone()), now.as_ref() == Some(r)));
                    }
                }
                let mine: Vec<_> = found.iter().filter(|e| e.id.user).collect();
                col = col.push(group("my devices"));
                if mine.is_empty() {
                    col = col.push(container(small("none yet: new device from template, below", theme::text_faint())).padding([2, 10]));
                }
                for e in mine {
                    col = col.push(pick(e.id.label(), Some(e.id.clone()), now.as_ref() == Some(&e.id)));
                }
                let theirs: Vec<_> = found.iter().filter(|e| !e.id.user).collect();
                if ix.dataset.is_none() {
                    col = col.push(group("midi guide"));
                    col = col.push(
                        container(small("not here: it goes in devices/midi-guide beside the app or in the data folder", theme::text_faint()))
                            .padding([2, 10]),
                    );
                }
                let mut maker = String::new();
                for e in theirs.iter().take(LISTED) {
                    if e.id.manufacturer != maker {
                        maker.clone_from(&e.id.manufacturer);
                        col = col.push(group(&maker.to_lowercase()));
                    }
                    col = col.push(pick(e.id.device.to_lowercase(), Some(e.id.clone()), now.as_ref() == Some(&e.id)));
                }
                if theirs.len() > LISTED {
                    col = col
                        .push(container(small(format!("{} more: type to find them", theirs.len() - LISTED), theme::text_faint())).padding([4, 10]));
                }
            }
        }
        let bar = scrollable::Scrollbar::new().width(4).scroller_width(4).margin(2);
        let list = scrollable(col).direction(scrollable::Direction::Vertical(bar)).style(theme::scroller).height(Length::Fixed(300.0));
        let tool =
            |label: &'static str, m: DeviceMsg| button(text(label).size(CAPTION)).padding([2, 6]).style(theme::icon_button(false)).on_press(msg(m));
        let foot = column![
            row![
                tool("new device from template", DeviceMsg::NewDevice),
                tool("show folder", DeviceMsg::ShowFolder),
                tool("reload", DeviceMsg::Reload)
            ]
            .spacing(2),
            small("my devices: csv files in the data folder's devices/user, in the midi guide format", theme::text_faint()),
            credit(),
        ]
        .spacing(3);
        menu::panel(container(column![field, list, foot].spacing(6)).width(300))
    }
}
