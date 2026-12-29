//! What a custom control panel looks like: its row and block in the inspector, and the dialog
//! that wires it (the block again, live, over the list of its controls; beside them every
//! parameter of the device). See `control_panel`.

use super::super::bind::{BoundEvent, BoundInput};
use super::{Dialog, FILTER_ID, PanelMsg, Reach, pad_slot};
use crate::app::{Message, Tangents};
use crate::model::control_panel::{self as cp, At, Kind, Layout, Panel, Part, Seat, Wire};
use crate::model::matrix::{Slot, Target, What};
use crate::state::Popup;
use crate::ui::controls;
use crate::ui::fader::Fader;
use crate::ui::icons::{Icon, icon};
use crate::ui::matrix::RangeBar;
use crate::ui::menu;
use crate::ui::pads;
use crate::ui::panel_pad::{self, PanelPad};
use crate::ui::theme::{self, CAPTION, Ruled as _, TEXT_MD, TEXT_SM, Typeset as _};
use crate::ui::toolbar::cut_in;
use iced::advanced::widget::Id;
use iced::widget::{Column, Row, button, column, container, mouse_area, pin, row, space, stack, text, text_input};
use iced::{Alignment, Element, Length, Padding, mouse};
use soundcraft_engine::model::TrackId;

/// The parameters' list (scrolled to its top by a new filter).
pub(super) const LIST_ID: Id = Id::new("tangents-panel-params");
/// A parameter's row in it: only the rows in sight are made (a plug-in may have thousands).
const ROW_H: f32 = 24.0;
/// How many rows are made, and how many over the top edge.
const ROWS: usize = 60;
const OVER: usize = 10;
/// The dialog's most: its width, its height, its controls' column.
const W: f32 = 880.0;
const H: f32 = 760.0;
const LEFT: f32 = 430.0;
/// The room the dialog keeps from the window's edges.
const EDGE: f32 = 48.0;
/// The row's buttons hang out of the content by their padding, so their words stand at its edge.
const HANG: f32 = 6.0;
/// A wire's range slider.
const RANGE_W: f32 = 120.0;

fn msg(m: PanelMsg) -> Message {
    Message::Panel(m)
}

fn small<'a>(s: impl Into<String>, color: iced::Color) -> Element<'a, Message> {
    text(s.into()).type_size(CAPTION).color(color).wrapping(text::Wrapping::None).into()
}

/// `s` as a caption cut to `w`.
fn cut<'a>(s: &str, w: f32, color: iced::Color) -> Element<'a, Message> {
    small(cut_in(s, w, |s| theme::text_w(s, CAPTION)), color)
}

fn tip<'a>(e: impl Into<Element<'a, Message>>, words: impl Into<String>) -> Element<'a, Message> {
    let t = container(text(words.into()).type_size(CAPTION)).padding([4, 8]).style(theme::popover);
    iced::widget::tooltip(e, t, iced::widget::tooltip::Position::Bottom).gap(4).into()
}

/// `body` as a place a parameter on its way is dropped on, for a control's axis.
fn drop_area<'a>(part: &'static str, axis: usize, body: Element<'a, Message>) -> Element<'a, Message> {
    let over = move |on| msg(PanelMsg::Over(part, axis, on));
    mouse_area(body).on_enter(over(true)).on_move(move |_| over(true)).on_exit(over(false)).into()
}

impl Tangents {
    /// The row under a device's header or chooser, "wire up controls", and under it the device's
    /// panel once it has one. Nothing where there is nothing to wire (a plug-in that did not
    /// load).
    /// (`inset`: brings the controls to the inspector's content, where the row hangs out of it as
    /// its neighbours do.)
    pub(in crate::app) fn panel_section(&self, seat: Seat, inset: Padding) -> Element<'_, Message> {
        let reachable = match self.seat_key(seat) {
            Some(_) if seat.at == At::Midi => true,
            Some(id) => !crate::app::matrix::plugin_params(&id).is_empty(),
            None => seat.at == At::Midi && self.midi_of(TrackId(seat.track)).out,
        };
        if !reachable {
            return space().height(0).into();
        }
        let shown = self.panel_in(seat);
        let open = self.view.popup == Some(Popup::Wire(seat));
        let label = shown.map_or("wire up controls", |(_, l)| l.name);
        let trigger = button(controls::with_caret(
            row![icon(Icon::Perf, 11.0, theme::text_dim()), small(label, theme::text_dim())].spacing(5).align_y(Alignment::Center),
            open,
        ))
        .padding([3, 6])
        .style(theme::trigger(open))
        .on_press(Message::Toggle(Popup::Wire(seat)));
        let list = open.then(|| {
            let now = shown.map(|(_, l)| l.id);
            let mut items: Vec<menu::Item> =
                cp::LAYOUTS.iter().map(|l| menu::item(l.name, msg(PanelMsg::Choose(seat, l.id)), now == Some(l.id))).collect();
            let n = items.len();
            if shown.is_some() {
                items.push(menu::item("remove controls", msg(PanelMsg::Remove(seat)), false));
            }
            menu::panel(column![container(menu::caption("layout")).padding([2, 10]), menu::list(items, Some(n), 180.0, 240.0)].spacing(2))
        });
        let trigger = crate::ui::popover::anchored(trigger, list, crate::ui::popover::Align::Start, Message::Dismiss);
        let mut head = row![trigger, space().width(Length::Fill)].spacing(6).align_y(Alignment::Center);
        let hang = Padding { left: inset.left - HANG, right: inset.right - HANG, ..Padding::ZERO };
        let Some((panel, l)) = shown else { return container(head).padding(hang).into() };
        head = head.push(self.panel_pad_icon(seat));
        let edit =
            button(text("mapping").type_size(CAPTION)).padding([1, 6]).style(controls::toggle_style(false)).on_press(msg(PanelMsg::Edit(seat)));
        head = head.push(tip(edit, "which parameter each control moves, and how far"));
        let block = container(self.panel_block(seat, panel, l, pads::inner(self.pane_w()), false)).padding(inset);
        let head = container(head).padding(hang);
        column![head, block].spacing(6).width(Length::Fill).into()
    }

    /// The gamepad button of the panel in `seat` (see `pad_map`).
    fn panel_pad_icon(&self, seat: Seat) -> Element<'_, Message> {
        let ch = self.channel_of_track(TrackId(seat.track));
        ch.and_then(|ch| self.pad_icon(ch, pad_slot(seat.at))).unwrap_or_else(|| space().into())
    }

    /// The controls of layout `l`, `inner` wide: its first slider, two pads and second slider in
    /// a row as tg-chop's, a line with what the sliders move, then its buttons.
    /// `drop`: in the dialog, where a parameter on its way may be dropped right on a control.
    fn panel_block(&self, seat: Seat, panel: &Panel, l: &'static Layout, inner: f32, drop: bool) -> Element<'_, Message> {
        let side = pads::side(inner, true);
        let of = |k: Kind| l.parts.iter().filter(move |p| p.kind == k);
        let slide = |p: Option<&'static Part>| p.map_or_else(|| space().into(), |p| self.drop_over(drop, p, self.panel_slider(seat, p, side)));
        let pad = |p: Option<&'static Part>| p.map_or_else(|| space().width(side).into(), |p| self.panel_xy(seat, p, side, drop));
        let (mut sliders, mut xy) = (of(Kind::Slider), of(Kind::Pad));
        let ends = [sliders.next(), sliders.next()];
        let (a, b) = (xy.next(), xy.next());
        let top = pads::flanked(inner, side, slide(ends[0]), pad(a), pad(b), slide(ends[1]));
        let half = (inner - pads::PAD_GAP) / 2.0;
        let mut names = Row::new().spacing(pads::PAD_GAP);
        for p in ends.into_iter().flatten() {
            names = names.push(container(self.part_line(seat, panel, p, half)).width(half));
        }
        let mut buttons = Row::new().spacing(pads::PAD_GAP);
        for p in of(Kind::Button) {
            buttons = buttons.push(container(self.drop_over(drop, p, self.panel_button(seat, panel, p, half))).width(half));
        }
        column![top, names, buttons].spacing(6).into()
    }

    /// What a one-axis control is and moves, with its value ("l2 cutoff 1.2 khz"), in `w`.
    fn part_line(&self, seat: Seat, panel: &Panel, part: &'static Part, w: f32) -> Element<'_, Message> {
        let name = self.wire_names(panel, part, 0);
        let value = self.axis_text(seat, part, 0);
        let (lw, vw) = (theme::text_w(part.label, CAPTION), theme::text_w(&value, CAPTION).min(w * 0.4));
        let named = !name.is_empty();
        let name = if named { name } else { "not wired".into() };
        row![
            small(part.label, theme::text_dim()),
            cut(&name, (w - lw - vw - 12.0).max(10.0), if named { theme::text() } else { theme::text_faint() }),
            space().width(Length::Fill),
            cut(&value, vw, theme::text_dim()),
        ]
        .spacing(5)
        .align_y(Alignment::Center)
        .into()
    }

    /// The names of what an axis moves.
    fn wire_names(&self, panel: &Panel, part: &Part, axis: usize) -> String {
        panel.on(part.id, axis).map(|w| w.name.rsplit(" · ").next().unwrap_or(&w.name)).collect::<Vec<_>>().join(", ")
    }

    /// An axis' first parameter's value in words (none: empty).
    fn axis_text(&self, seat: Seat, part: &Part, axis: usize) -> String {
        let Some((w, t)) = self.wired(seat, part.id, axis).into_iter().next() else { return String::new() };
        // Where the parameter is, which may be outside the range the control moves it in.
        let held = self.panels.hold.as_ref().is_some_and(|h| h.seat == seat && h.part == part.id);
        let sounding = if held { None } else { self.sounding_travel(&t) };
        self.travel_text(seat, &w.param, &t, sounding.unwrap_or_else(|| w.out(self.control_at(seat, part, axis))))
    }

    /// `t` (`param`, as a wire names it) at travel `v` in words: the device's own where it has
    /// them.
    fn travel_text(&self, seat: Seat, param: &str, t: &Target, v: f32) -> String {
        let track = TrackId(seat.track);
        let Ok(range) = self.resolve_target(t).map(|t| t.range) else { return String::new() };
        let value = range.value(v);
        if seat.at == At::Midi {
            let via = self.midi_of(track).via.get(param).copied();
            let words = self.device_of(track).and_then(|d| {
                let p = d.param(param)?;
                let span = p.chosen(via)?.1;
                Some(crate::app::device_view::value_text(p, span, value.round().max(0.0) as u16))
            });
            return words.unwrap_or_default();
        }
        let What::Param { slot, param } = &t.what else { return String::new() };
        let n = match slot {
            Slot::Instrument => soundcraft_mix::INSTRUMENT_SLOT,
            Slot::Insert { slot, .. } => usize::from(*slot),
        };
        self.player.editor_value_text(track, n, param, value).map_or_else(|| self.target_text(t, v), |s| s.trim().to_lowercase())
    }

    /// Whether anything but the hand is on a part's parameters.
    fn part_automated(&self, seat: Seat, part: &Part) -> bool {
        (0..part.axes()).flat_map(|a| self.wired(seat, part.id, a)).any(|(_, t)| self.read_lane(&t).is_some())
    }

    /// While rows move a one-axis control: where its own setting is.
    fn own_mark(&self, seat: Seat, part: &Part) -> Option<f32> {
        let (w, t) = self.wired(seat, part.id, 0).into_iter().next()?;
        self.moved_target(&t)?;
        Some(w.back(self.target_travel(&t)?))
    }

    fn panel_ink(&self, seat: Seat) -> iced::Color {
        self.channel_of_track(TrackId(seat.track)).map_or_else(theme::accent, |ch| self.channel_color(ch))
    }

    fn panel_slider(&self, seat: Seat, part: &'static Part, side: f32) -> Element<'_, Message> {
        let axes = self.panel_axes(seat, part);
        let mut f = Fader::new(self.control_at(seat, part, 0), self.axis_text(seat, part, 0));
        f.label = Some(part.label.to_string());
        f.width = crate::app::panel::CHOP_FADER_W;
        pads::fit_beside(&mut f, side);
        f.dim = axes.is_empty();
        f.automated = self.part_automated(seat, part);
        f.set_mark = self.own_mark(seat, part);
        f.color = self.panel_ink(seat);
        self.bound_fader(axes, None, f, move |i| msg(PanelMsg::Slide(seat, part.id, i)))
    }

    fn panel_xy(&self, seat: Seat, part: &'static Part, side: f32, drop: bool) -> Element<'_, Message> {
        let axes = self.panel_axes(seat, part);
        let panel = self.panel_in(seat).map(|p| p.0);
        let names = [0, 1].map(|a| panel.map_or_else(String::new, |p| self.wire_names(p, part, a)));
        let at = (self.control_at(seat, part, 0), self.control_at(seat, part, 1));
        // Its automation's route is in the parameters' own travel: drawn where that is the pad's.
        let plain = [0, 1].map(|a| self.wired(seat, part.id, a)).iter().all(|w| matches!(w.as_slice(), [(w, _)] if w.min == 0.0 && w.max == 1.0));
        let route = if plain {
            let press = BoundEvent { axes: axes.clone(), input: BoundInput::Xy(crate::ui::xy::XyInput::Begin(None)), host: None, apply: None };
            self.pad_glide(&Message::Bound(Box::new(press)), at)
        } else {
            crate::ui::xy_path::Glide::default()
        };
        let pad = PanelPad { at, ink: self.panel_ink(seat), names, automated: self.part_automated(seat, part), route };
        let values = [0, 1].map(|a| cut_in(&self.axis_text(seat, part, a), (side - 6.0) / 2.0, |s| theme::text_w(s, CAPTION)));
        let [x, y] = values;
        let pad = self.bound_pad(axes, None, |on| panel_pad::view(pad, on), move |i| msg(PanelMsg::Pad(seat, part.id, i)));
        pads::cell(Some(part.label), self.drop_over(drop, part, pad), (x, y), side)
    }

    /// A button: on while held, what it moves beside it.
    fn panel_button(&self, seat: Seat, panel: &Panel, part: &'static Part, w: f32) -> Element<'_, Message> {
        let on = self.control_at(seat, part, 0) >= 0.5;
        let held = self.panels.hold.as_ref().is_some_and(|h| h.seat == seat && h.part == part.id);
        let key = container(
            row![
                controls::led(on, self.panel_ink(seat), true),
                text(part.label).type_size(TEXT_SM).color(if on { theme::text() } else { theme::text_dim() })
            ]
            .spacing(5)
            .align_y(Alignment::Center),
        )
        .padding([2, 6])
        .style(move |_: &iced::Theme| container::Style {
            background: Some(iced::Background::Color(theme::ink(if on { 22 } else { 8 }))),
            border: iced::Border { color: theme::ink(if on { 90 } else { 40 }), width: 1.0, radius: 999.0.into() },
            ..container::Style::default()
        });
        let key = self.bound_hold(self.panel_axes(seat, part), None, held, key.into(), move |on| msg(PanelMsg::Hold(seat, part.id, on)));
        let name = self.wire_names(panel, part, 0);
        let (name, ink) = if name.is_empty() { ("not wired".into(), theme::text_faint()) } else { (name, theme::text()) };
        row![key, cut(&name, (w - 52.0).max(10.0), ink)].spacing(6).align_y(Alignment::Center).into()
    }

    // ---- the dialog --------------------------------------------------------------------------

    /// The mapping dialog, while open.
    pub(in crate::app) fn panel_dialog(&self) -> Option<Element<'_, Message>> {
        let d = self.panels.dialog.as_ref()?;
        let (panel, l) = self.panel_in(d.seat)?;
        let close = tip(menu::icon_button(Icon::Reset, 11.0, Some(msg(PanelMsg::Close)), false), "close  esc");
        let title = row![
            text(self.seat_name(d.seat)).type_size(TEXT_MD).color(theme::text()).wrapping(text::Wrapping::None),
            small(l.name, theme::text_faint()),
            space().width(Length::Fill),
            self.panel_pad_icon(d.seat),
            close
        ]
        .spacing(8)
        .align_y(Alignment::Center);
        let inner = LEFT - theme::SCROLL_GUTTER;
        let mut zones = Column::new().spacing(4).width(Length::Fill);
        for part in l.parts {
            for axis in 0..part.axes() {
                zones = zones.push(self.zone(d, panel, part, axis, inner));
            }
        }
        let zones = theme::scroll(container(zones).padding(Padding { right: theme::SCROLL_GUTTER, ..Padding::ZERO })).height(Length::Fill);
        let left = column![self.panel_block(d.seat, panel, l, inner, true), zones].spacing(12).width(LEFT);
        let body = row![left, self.param_list(d, panel)].spacing(20).height(Length::Fill);
        let dialog = container(column![title, body].spacing(10))
            .padding(theme::PANEL_PAD)
            .width(Length::Fill)
            .height(Length::Fill)
            .max_width(W)
            .max_height(H)
            .style(theme::popover);
        let scrim =
            mouse_area(container(space()).width(Length::Fill).height(Length::Fill).style(|_: &iced::Theme| container::Style {
                background: Some(iced::Background::Color(theme::scrim())),
                ..container::Style::default()
            }))
            .on_press(msg(PanelMsg::Close));
        // (Always there, so the dialog keeps its state as a drag comes and goes.)
        let ghost: Element<'_, Message> = match d.take.as_ref().filter(|t| t.moved) {
            Some(t) => {
                let chip = container(small(t.name.clone(), theme::text())).padding([3, 8]).style(theme::popover);
                pin(chip).x(t.at.x + 10.0).y(t.at.y + 6.0).into()
            }
            None => space().into(),
        };
        let mut all = mouse_area(stack![scrim, container(iced::widget::opaque(dialog)).center(Length::Fill).padding(EDGE), ghost])
            .on_release(msg(PanelMsg::Drop));
        if d.take.is_some() {
            all = all.on_move(|p| msg(PanelMsg::Pointer(p))).interaction(mouse::Interaction::Grabbing);
        }
        Some(all.into())
    }

    /// The device in `seat` by name.
    fn seat_name(&self, seat: Seat) -> String {
        match (seat.at, self.seat_key(seat)) {
            (At::Midi, _) => self.midi_of(TrackId(seat.track)).device.map_or_else(String::new, |d| d.label().to_lowercase()),
            (_, Some(id)) => crate::app::matrix::plugin_name(&id),
            _ => String::new(),
        }
    }

    /// While a parameter is on its way (`drop`: in the dialog): `body`, the control `part`, with
    /// a box over it for each of its axes, up over across, to drop it on.
    fn drop_over<'a>(&'a self, drop: bool, part: &'static Part, body: Element<'a, Message>) -> Element<'a, Message> {
        let Some(d) = self.panels.dialog.as_ref().filter(|d| drop && d.take.is_some()) else { return body };
        let mut boxes = Column::new().spacing(2);
        for axis in (0..part.axes()).rev() {
            let over = d.over == Some((part.id, axis));
            let words = if over && part.kind == Kind::Pad { part.axis_label(axis) } else { String::new() };
            let b = container(small(words, theme::text())).center(Length::Fill).style(move |_: &iced::Theme| container::Style {
                background: Some(iced::Background::Color(theme::accent_wash(if over { 0.3 } else { 0.08 }))),
                border: iced::Border { color: theme::fade(theme::accent(), if over { 0.8 } else { 0.25 }), width: 1.0, radius: theme::RADIUS.into() },
                ..container::Style::default()
            });
            boxes = boxes.push(drop_area(part.id, axis, b.into()));
        }
        stack![body, iced::widget::opaque(boxes)].into()
    }

    /// An axis of a control in the dialog: what is wired to it, each with its range; a parameter
    /// is dropped anywhere on it.
    fn zone(&self, d: &Dialog, panel: &Panel, part: &'static Part, axis: usize, w: f32) -> Element<'_, Message> {
        let wires: Vec<&Wire> = panel.on(part.id, axis).collect();
        let over = d.over == Some((part.id, axis)) && d.take.is_some();
        let label = small(part.axis_label(axis), if over { theme::text() } else { theme::text_dim() });
        let mut col = Column::new().spacing(3).width(Length::Fill);
        if wires.is_empty() {
            let hint = if over { "wire it here" } else { "drop a parameter here" };
            col = col.push(row![label, space().width(Length::Fill), small(hint, theme::text_faint())].align_y(Alignment::Center));
        } else {
            col = col.push(label);
        }
        for wire in wires {
            col = col.push(self.wire_line(d.seat, part, axis, wire, w - 16.0));
        }
        let boxed = container(col).padding([5, 8]).width(Length::Fill).style(move |_: &iced::Theme| container::Style {
            background: Some(iced::Background::Color(if over { theme::accent_wash(0.12) } else { theme::ink(6) })),
            border: iced::Border {
                color: if over { theme::fade(theme::accent(), 0.6) } else { theme::ink(18) },
                width: 1.0,
                radius: theme::RADIUS.into(),
            },
            ..container::Style::default()
        });
        if d.take.is_some() { drop_area(part.id, axis, boxed.into()) } else { boxed.into() }
    }

    /// A wire: its parameter, its range (two heads) and that range in words, and its way out.
    fn wire_line(&self, seat: Seat, part: &'static Part, axis: usize, wire: &Wire, w: f32) -> Element<'_, Message> {
        let target = self.wire_target(seat, wire);
        let out = tip(menu::icon_button(Icon::Reset, 8.0, Some(msg(PanelMsg::Unwire(wire.param.clone()))), false), "take it off this control");
        let words_w = 96.0;
        let name = if wire.name.is_empty() { wire.param.as_str() } else { wire.name.as_str() };
        let name_w = (w - RANGE_W - words_w - 22.0 - 3.0 * 6.0).max(40.0);
        let name_at = |color| container(cut(name, name_w, color)).width(name_w);
        let Some(t) = target else {
            return row![name_at(theme::text_faint()), small("not in this device now", theme::text_faint()), space().width(Length::Fill), out]
                .spacing(6)
                .align_y(Alignment::Center)
                .into();
        };
        let bar = RangeBar {
            min: wire.min,
            max: wire.max,
            value: Some(wire.out(self.control_at(seat, part, axis))),
            color: self.panel_ink(seat),
            dim: false,
        };
        let param = wire.param.clone();
        let bar = bar.view(RANGE_W, 20.0, move |i| msg(PanelMsg::Range(param.clone(), i)));
        let end = |v: f32| self.travel_text(seat, &wire.param, &t, v);
        let words = format!("{} – {}", end(wire.min), end(wire.max));
        row![name_at(theme::text()), bar, container(cut(&words, words_w, theme::text_dim())).width(words_w), out]
            .spacing(6)
            .align_y(Alignment::Center)
            .into()
    }

    /// Every parameter of the device under the filter, each to be dragged onto a control.
    fn param_list(&self, d: &Dialog, panel: &Panel) -> Element<'_, Message> {
        let all = self.reaches(d.seat);
        let total = all.len();
        let words: Vec<String> = d.filter.to_lowercase().split_whitespace().map(str::to_string).collect();
        let found: Vec<Reach> = all.into_iter().filter(|r| words.iter().all(|w| r.name.contains(w.as_str()))).collect();
        let field = text_input("type to filter", &d.filter).id(FILTER_ID).on_input(|s| msg(PanelMsg::Filter(s))).ruled(TEXT_SM, [6.0, 10.0]);
        let count = if words.is_empty() { total.to_string() } else { format!("{} of {total}", found.len()) };
        let head = row![menu::caption("parameters"), space().width(Length::Fill), small(count, theme::text_faint())].align_y(Alignment::Center);
        let first = ((d.scroll / ROW_H).max(0.0) as usize).saturating_sub(OVER).min(found.len());
        let last = (first + ROWS).min(found.len());
        let mut col = Column::new().width(Length::Fill).push(space().height(first as f32 * ROW_H));
        for r in &found[first..last] {
            col = col.push(self.param_row(d, panel, r));
        }
        col = col.push(space().height((found.len() - last) as f32 * ROW_H));
        if found.is_empty() {
            let why = if total > 0 {
                "nothing by that name"
            } else if d.seat.at == At::Midi {
                "this device's parameters are not read yet, or it is not found"
            } else {
                "this plug-in offers no parameters"
            };
            col = col.push(container(small(why, theme::text_faint())).padding([4, 8]));
        }
        let list = theme::scroll(col).id(LIST_ID).height(Length::Fill).on_scroll(|v| msg(PanelMsg::Scrolled(v.absolute_offset().y)));
        let foot = small("drag one onto a control, or click it, then the control", theme::text_faint());
        column![head, field, list, foot].spacing(6).width(Length::Fill).into()
    }

    fn param_row(&self, d: &Dialog, panel: &Panel, r: &Reach) -> Element<'_, Message> {
        let taken = d.take.as_ref().is_some_and(|t| t.param == r.param);
        let on = panel.wires.iter().find(|w| w.param == r.param);
        let part = on.and_then(|w| cp::layout(&panel.layout)?.part(&w.part).map(|p| p.axis_label(usize::from(w.axis))));
        let value = self.sounding_travel(&r.target).map(|v| self.travel_text(d.seat, &r.param, &r.target, v)).unwrap_or_default();
        let ink = if taken || on.is_some() { theme::text() } else { theme::text_dim() };
        let line = row![
            container(small(r.name.clone(), ink)).width(Length::Fill).clip(true),
            small(part.unwrap_or_default(), theme::accent()),
            container(cut(&value, 84.0, theme::text_faint())).width(84.0).align_x(iced::alignment::Horizontal::Right),
        ]
        .spacing(8)
        .align_y(Alignment::Center);
        let boxed = container(line)
            .padding(Padding { left: 8.0, right: theme::SCROLL_GUTTER + 4.0, ..Padding::ZERO })
            .height(ROW_H)
            .align_y(Alignment::Center)
            .width(Length::Fill)
            .style(move |_: &iced::Theme| container::Style {
                background: taken.then(|| iced::Background::Color(theme::accent_wash(0.14))),
                border: iced::Border { radius: theme::RADIUS.into(), ..iced::Border::default() },
                ..container::Style::default()
            });
        mouse_area(boxed).on_press(msg(PanelMsg::Take(r.param.clone(), r.name.clone()))).interaction(mouse::Interaction::Grab).into()
    }
}
