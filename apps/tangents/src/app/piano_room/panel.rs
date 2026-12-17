//! The room's control panel (bottom right, folds away): tg-piano's own controls drawn with the
//! inspector's widgets (its two pads, the dynamic range and autotouch, see `panel::piano`), its
//! hd switch, the MIDI input chooser and the candles' pad.
//!
//! A thin adapter, not a second panel: the widgets and the values' wording are the inspector's
//! (`synth_pads`, `pads::cell`/`pair`, `range`, `switch`, `xy`, `panel::piano::pad_values`), but
//! they set the room's own piano, which is no project's track: so they are not bound controls
//! (no lanes, no matrix, no undo in a project), and are listed in the census as such.

use super::{RoomMsg, Tangents};
use crate::app::Message;
use crate::app::panel::piano::{AUTOTOUCH, RANGE, autotouch_text, pad_values};
use crate::ui::range::{Range, RangeInput};
use crate::ui::synth_pads::{self, Which};
use crate::ui::theme::{self, CAPTION, TEXT_SM, Typeset as _};
use crate::ui::xy::{self, XyInput};
use crate::ui::{icons::Icon, menu, pads, switch};
use iced::widget::{Column, button, column, container, row, space, text, tooltip};
use iced::{Alignment, Element, Length};
use soundcraft_dsp::plugins::piano::{HD_PARAM, PIANO_INFO};

/// The panel's width, and its pads' side.
const WIDTH: f32 = 300.0;
const SIDE: f32 = 128.0;
const LABEL_W: f32 = 74.0;
const VALUE_W: f32 = 46.0;

impl Tangents {
    fn room_value(&self, id: &str) -> f32 {
        let d = PIANO_INFO.param(id).map_or(0.0, |p| p.default);
        self.room.sound.as_ref().and_then(|s| s.param(id)).unwrap_or(d)
    }

    fn room_travel(&self, id: &str) -> f32 {
        PIANO_INFO.param(id).map_or(0.0, |p| p.to_normalized(self.room_value(id)))
    }

    fn room_set_travel(&mut self, id: &str, t: f32) {
        let Some(p) = PIANO_INFO.param(id) else { return };
        let v = p.from_normalized(t.clamp(0.0, 1.0));
        if let Some(s) = &mut self.room.sound {
            s.set_param(id, v);
        }
    }

    pub(super) fn room_pad(&mut self, which: Which, i: XyInput) {
        let [a, b] = which.ids();
        let now = (self.room_travel(a), self.room_travel(b));
        let to = match i {
            XyInput::Begin(Some(at)) => at,
            XyInput::Drag { dx, dy, fine } => xy::dragged(now, dx, dy, fine),
            XyInput::Reset => {
                let d = |id: &str| PIANO_INFO.param(id).map_or(0.0, |p| p.to_normalized(p.default));
                (d(a), d(b))
            }
            XyInput::Begin(None) | XyInput::End | XyInput::Context(_) => return,
        };
        self.room_set_travel(a, to.0);
        self.room_set_travel(b, to.1);
    }

    pub(super) fn room_range(&mut self, head: usize, i: RangeInput) {
        let id = match head {
            0 | 1 => RANGE[head],
            _ => AUTOTOUCH,
        };
        match i {
            RangeInput::Drag(_, dn) => {
                let t = self.room_travel(id) + dn;
                self.room_set_travel(id, t);
            }
            RangeInput::Reset(_) => {
                let d = PIANO_INFO.param(id).map_or(0.0, |p| p.to_normalized(p.default));
                self.room_set_travel(id, d);
            }
            RangeInput::Begin(_) | RangeInput::End(_) | RangeInput::Context(..) => {}
        }
    }

    /// The panel, folded (its header only) or not.
    pub(super) fn room_panel(&self) -> Element<'_, Message> {
        let open = self.room.panel_open;
        let chevron = menu::icon_button(if open { Icon::ChevronDown } else { Icon::ChevronLeft }, 16.0, Some(Message::Room(RoomMsg::Panel)), false);
        let head = row![text("piano").type_size(CAPTION).color(theme::text_faint()), space().width(Length::Fill), chevron].align_y(Alignment::Center);
        let mut col = Column::new().spacing(theme::ITEM_GAP).width(WIDTH).push(head);
        if open {
            col = col
                .push(self.room_pads())
                .push(self.room_sliders())
                .push(self.room_hd_row())
                .push(self.room_input_row())
                .push(self.room_candles_pad());
        }
        let width = if open { Length::Fixed(WIDTH + 28.0) } else { Length::Shrink };
        container(col).padding([10, 14]).width(width).style(theme::panel).into()
    }

    fn room_pads(&self) -> Element<'_, Message> {
        let ink = theme::accent();
        let pad = |which: Which| {
            let [a, b] = which.ids();
            let (x, y) = (self.room_travel(a), self.room_travel(b));
            let p = synth_pads::Pad { which, x, y, decay: 0.0, sustain: 0.0, ink, automated: false, route: Default::default() };
            let values = pad_values(&PIANO_INFO, which, x, y);
            let e = synth_pads::view(p, move |i| Message::Room(RoomMsg::Pad(which, i)));
            pads::cell(Some(which.name()), e, values, SIDE)
        };
        pads::pair(pad(Which::PianoFilter), pad(Which::PianoDynamics))
    }

    fn room_sliders(&self) -> Element<'_, Message> {
        let ink = theme::accent();
        let (lo, hi, touch) = (self.room_value(RANGE[0]), self.room_value(RANGE[1]), self.room_value(AUTOTOUCH));
        let range = Range { heads: vec![self.room_travel(RANGE[0]), self.room_travel(RANGE[1])], ink, automated: false };
        let auto = Range { heads: vec![self.room_travel(AUTOTOUCH)], ink, automated: false };
        let range = crate::ui::range::view(range, |i| Message::Room(RoomMsg::Range(head_of(&i), i)));
        let auto = crate::ui::range::view(auto, |i| Message::Room(RoomMsg::Range(2, i)));
        column![labelled("dynamic range", range, format!("{:.0}–{:.0}", lo.min(hi), lo.max(hi))), labelled("autotouch", auto, autotouch_text(touch)),]
            .spacing(theme::ITEM_GAP)
            .into()
    }

    fn room_hd_row(&self) -> Element<'_, Message> {
        let on = self.room_value(HD_PARAM) >= 0.5;
        if !crate::piano_hd::available() {
            let words = text("hd").type_size(TEXT_SM).color(theme::fade(theme::text_dim(), crate::ui::controls::DISABLED));
            let off: Element<'_, Message> = row![words].into();
            return tooltip(
                off,
                container(text(crate::piano_hd::MISSING).type_size(CAPTION)).padding([4, 8]).style(theme::popover),
                tooltip::Position::Top,
            )
            .into();
        }
        let state = match crate::piano_hd::status() {
            crate::piano_hd::Status::Loading if on => "loading",
            _ if on => "high resolution",
            _ => "standard",
        };
        let sw: Element<'_, switch::SwitchInput> =
            iced::widget::canvas(switch::Switch { on, driven: false }).width(switch::WIDTH).height(switch::HEIGHT).into();
        let sw = sw.map(|i| Message::Room(RoomMsg::Hd(i == switch::SwitchInput::Press)));
        let words =
            |s: &str, w: f32| container(text(s.to_string()).type_size(TEXT_SM).color(theme::text_dim()).wrapping(text::Wrapping::None)).width(w);
        row![words("hd samples", LABEL_W), sw, space().width(Length::Fill), text(state).type_size(CAPTION).color(theme::text_faint())]
            .spacing(6)
            .align_y(Alignment::Center)
            .into()
    }

    /// The MIDI input: every device, one, or none (as a piano roll instrument's chooser).
    fn room_input_row(&self) -> Element<'_, Message> {
        let popup = crate::state::Popup::RoomInput;
        let chosen = self.room.input.clone();
        let words = match chosen.as_deref() {
            None => "all inputs".to_string(),
            Some("") => "no input".to_string(),
            Some(p) => p.to_lowercase(),
        };
        let open = self.view.popup == Some(popup);
        let trigger = button(crate::ui::controls::with_caret(text(words).type_size(CAPTION).wrapping(text::Wrapping::None), open))
            .padding([2, 8])
            .style(theme::trigger(open))
            .on_press(Message::Toggle(popup));
        let list = open.then(|| {
            let mut col = Column::new().spacing(1).width(Length::Fixed(220.0));
            let devices = self.audition.devices();
            let mut entries: Vec<(String, Option<String>)> = vec![("all inputs".into(), None)];
            for p in &devices {
                entries.push((self.rig.rig.label(p), Some(p.clone())));
            }
            if let Some(c) = chosen.as_ref().filter(|c| !c.is_empty() && !devices.contains(c)) {
                entries.push((format!("{} · not connected", c.to_lowercase()), Some(c.clone())));
            }
            entries.push(("none".into(), Some(String::new())));
            for (label, v) in entries {
                let on = v == chosen;
                col = col.push(
                    button(text(label).type_size(TEXT_SM))
                        .padding([5, 10])
                        .width(Length::Fill)
                        .style(theme::menu_item(on))
                        .on_press(Message::Room(RoomMsg::Input(v))),
                );
            }
            menu::panel(container(col))
        });
        let chooser = crate::ui::popover::anchored(trigger, list, crate::ui::popover::Align::End, Message::Dismiss);
        let label = container(text("midi in").type_size(TEXT_SM).color(theme::text_dim())).width(LABEL_W);
        row![label, space().width(Length::Fill), chooser].align_y(Alignment::Center).into()
    }

    /// The candles: across how warm and still, up how bright (the low corner: dim).
    fn room_candles_pad(&self) -> Element<'_, Message> {
        let (x, y) = self.room.candles;
        let pad = xy::Xy {
            x,
            y,
            color: theme::accent(),
            readout: (format!("{:.0}%", x * 100.0), format!("{:.0}%", y * 100.0)),
            dim: false,
            lift: false,
            route: Default::default(),
            watermark: None,
        };
        let pad = xy::view(pad, |i| Message::Room(RoomMsg::Candles(i)));
        let words = column![
            text("candles").type_size(TEXT_SM).color(theme::text_dim()),
            text("across: warmer, stiller").type_size(CAPTION).color(theme::text_faint()),
            text("up: brighter").type_size(CAPTION).color(theme::text_faint()),
        ]
        .spacing(2);
        row![words, space().width(Length::Fill), pad].align_y(Alignment::Center).into()
    }
}

fn head_of(i: &RangeInput) -> usize {
    match i {
        RangeInput::Begin(h) | RangeInput::Drag(h, _) | RangeInput::End(h) | RangeInput::Reset(h) | RangeInput::Context(h, _) => *h,
    }
}

/// A slider with its label at the left and its value at the right (as the inspector's).
fn labelled<'a>(label: &str, slider: Element<'a, Message>, value: String) -> Element<'a, Message> {
    let words = |s: String, w: f32| container(text(s).type_size(TEXT_SM).color(theme::text_dim()).wrapping(text::Wrapping::None)).width(w);
    row![words(label.to_string(), LABEL_W), slider, container(words(value, VALUE_W)).align_right(VALUE_W)]
        .spacing(6)
        .align_y(Alignment::Center)
        .width(Length::Fill)
        .into()
}
