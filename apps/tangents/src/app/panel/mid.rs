//! tg-mid's panel, three rows:
//!
//! - **sound**: "family · name" between a step back and a step on (through every sound, the
//!   kits last), opening the picker: a filter field over two columns, the seventeen families
//!   (the sixteen General MIDI ones and the kits) and the chosen family's sounds (or, while
//!   typing, every sound that matches). A sound picked or stepped to is heard at once (middle
//!   C, a kit's snare) while the transport is stopped. While the picker is open ↑/↓ step the
//!   sound (through the matches while filtering), shift ↑/↓ the family, return picks the first
//!   match, escape closes it.
//!   Under it "patch", a lying slider through the same sounds in the list's order, one step a
//!   sound, its readout the sound's number and name.
//! - **pads**: "filter" (cutoff across, resonance up; fully open, the sound as the bank makes it)
//!   and "space" (chorus across, reverb up).
//! - **envelope · output**: the envelope's shape (the bank's for this sound at middle C, as the
//!   four controls change it) over its a, d, s, r faders (each an offset over the bank's: the
//!   middle leaves it as designed); then octave, fine, velocity and level.
//!
//! Every control is a parameter of the instrument (the sound too: a stepped one), so lanes,
//! the matrix, takes and undo treat them as the synth's. A quiet line under the sound when the
//! bank is missing (where it goes).

use crate::ui::theme::Typeset as _;
use super::rows::Scope;
use super::{SYNTH_FADER_H, Tangents, param_fader};
use crate::app::Message;
use crate::app::bind::{knob_press, pad_press};
use crate::app::hotspots::RowKind;
use crate::state::Popup;
use crate::ui::icons::{Icon, icon};
use crate::ui::knob::KnobEvent;
use crate::ui::menu::{self, FILTER_ID, caption};
use crate::ui::pads;
use crate::ui::popover::{Align, anchored};
use crate::ui::synth_pads::{self, Which};
use crate::ui::synth_pane::readout;
use crate::ui::{controls, theme};
use iced::widget::{Column, Row, button, column, container, row, space, text, text_input};
use iced::{Alignment, Element, Length, Task};
use soundcraft_dsp::PluginInfo;
use soundcraft_dsp::plugins::mid::names::{FAMILIES, KIT_FAMILY, PROGRAMS, SOUND_COUNT, SOUNDS, family_of, family_sounds};
use soundcraft_dsp::plugins::mid::{MOST, shaped_sustain, shaped_time};

/// The picker's columns, a row's height, and the rows shown.
const FAMILY_W: f32 = 128.0;
const SOUND_W: f32 = 176.0;
const ROW_H: f32 = 18.0;
const ROWS: usize = 17;
/// The envelope faders' ids, and the output's.
const ENV: [&str; 4] = ["attack", "decay", "sustain", "release"];
const OUTPUT: [(&str, &str); 4] = [("octave", "oct"), ("fine", "fine"), ("velocity", "vel"), ("level", "level")];
/// The patch slider's tip.
const PATCH_TIP: &str = "patch: every sound in the list's order, one step each (the families, then the kits)";
/// The key a sound is heard on when picked (a kit: its snare, else its first drum).
const HEAR_KEY: u8 = 60;
const HEAR_DRUM: u8 = 38;

/// The picker's and the sound row's messages.
#[derive(Debug, Clone)]
pub enum MidMsg {
    /// A sound by its number (see `names`).
    Pick(usize),
    /// The sound `n` on (through the matches while filtering), the family `n` on.
    Step(i32),
    StepFamily(i32),
    /// The families column: the family whose sounds are shown.
    Family(usize),
    /// The filter field's text, and return in it (the first match).
    Filter(String),
    PickFirst,
}

/// The sounds matching `query` (every word, best first), by number.
pub fn matches(query: &str) -> Vec<usize> {
    menu::filter_labels(&SOUNDS, query).into_iter().filter_map(|l| SOUNDS.iter().position(|s| *s == l)).collect()
}

/// The sound `by` on from `sound` in `list` (held at its ends; `sound` not in it: its first).
pub fn step_in(list: &[usize], sound: usize, by: i32) -> Option<usize> {
    let at = list.iter().position(|s| *s == sound);
    let to = match at {
        Some(i) => (i as i64 + i64::from(by)).clamp(0, list.len() as i64 - 1),
        None => 0,
    };
    list.get(usize::try_from(to).ok()?).copied()
}

/// The sound at the same place in the family `by` on (held at the ends; the family's last
/// where it has fewer).
pub fn step_family(sound: usize, by: i32) -> usize {
    let fam = family_of(sound);
    let to = (fam as i64 + i64::from(by)).clamp(0, FAMILIES.len() as i64 - 1) as usize;
    let place = sound - family_sounds(fam).start;
    let r = family_sounds(to);
    (r.start + place).min(r.end - 1)
}

/// The name as the sound row shows it: "family · name".
pub fn sound_label(sound: usize) -> String {
    let s = sound.min(SOUND_COUNT - 1);
    format!("{} · {}", FAMILIES[family_of(s)], SOUNDS[s])
}

/// An envelope time (s) as a shape's travel, 0 … 1 (a millisecond to ten seconds, log).
fn time_travel(s: f32) -> f32 {
    ((s.max(0.001) / 0.001).ln() / (10_000f32).ln()).clamp(0.0, 1.0)
}

impl Tangents {
    /// tg-mid's rows (see the module text).
    pub(super) fn mid_row(&self, info: &'static PluginInfo, s: &Scope, kind: &RowKind) -> Element<'_, Message> {
        match kind {
            RowKind::MidSound => self.mid_sound(info, s),
            RowKind::MidPads => self.mid_pads(info, s),
            _ => self.mid_shape(info, s),
        }
    }

    /// A parameter's value as shown: what sounds at the playhead where a lane drives it, what the
    /// matrix moves it to while playing, else the stored one.
    fn mid_value(&self, info: &'static PluginInfo, s: &Scope, id: &str) -> f32 {
        let Some(p) = info.param(id) else { return 0.0 };
        let automated = s.automated.iter().any(|a| a == id);
        let v = if automated { self.studio.sounding(s.track, id, self.player.position()) } else { self.studio.param_of(s.track, id) };
        self.moved_or(&knob_press(self.inst_axes(s.ch, &[p.id])), 0, v.unwrap_or(p.default))
    }

    fn mid_sound(&self, info: &'static PluginInfo, s: &Scope) -> Element<'_, Message> {
        let sound = (self.mid_value(info, s, "sound").round().max(0.0) as usize).min(SOUND_COUNT - 1);
        let open = self.view.popup == Some(Popup::MidSound) && !s.hot;
        let chevron = |which: Icon, m: Option<Message>| -> Element<'_, Message> {
            let ink = if m.is_some() { theme::text_dim() } else { theme::fade(theme::text_dim(), controls::DISABLED) };
            button(container(icon(which, 10.0, ink)).center(Length::Fill))
                .width(20)
                .height(24)
                .padding(0)
                .style(theme::icon_button(false))
                .on_press_maybe(m)
                .into()
        };
        let back = chevron(Icon::ChevronLeft, (sound > 0).then_some(Message::Mid(MidMsg::Step(-1))));
        let on = chevron(Icon::ChevronRight, (sound + 1 < SOUND_COUNT).then_some(Message::Mid(MidMsg::Step(1))));
        let label = text(sound_label(sound)).type_size(theme::TEXT_SM).color(theme::text()).wrapping(text::Wrapping::None);
        let trigger = button(controls::with_caret(container(label).width(Length::Fill).clip(true), open))
            .padding([4, 8])
            .width(Length::Fill)
            .style(theme::trigger(open))
            .on_press(Message::Toggle(Popup::MidSound));
        let picker = open.then(|| self.mid_picker(sound));
        let trigger: Element<'_, Message> = anchored(trigger, picker, Align::Start, Message::Dismiss).into();
        let line = row![back, trigger, on].spacing(2).align_y(Alignment::Center).width(Length::Fill);
        let mut col = Column::new().spacing(4).push(line);
        // Under it the patch as a lying slider: through every sound in the list's order (the
        // families', then the kits), one step a sound; a bound control of the same parameter.
        if let Some(b) = self.binding(self.inst_axes(s.ch, &["sound"]), "patch", Some(PATCH_TIP)) {
            let value_w = (pads::inner(self.pane_w()) * 0.45).floor();
            let look = crate::app::bind::SliderLook { label_w: 34.0, lead: 0.0, value_w, height: 22.0, gap: 6.0, cut: true, stacked: false };
            col = col.push(self.bound_hslider(&b, None, look));
        }
        if let crate::gm_bank::Status::Missing(_) = crate::gm_bank::status() {
            col = col.push(text(crate::gm_bank::WHERE).type_size(theme::CAPTION).color(theme::text_dim()));
        }
        col.into()
    }

    /// The picker: the filter field, the families and the sounds (see the module text).
    fn mid_picker(&self, sound: usize) -> Element<'_, Message> {
        let query = self.view.mid_filter.clone();
        let filtering = !query.trim().is_empty();
        let family = self.view.mid_family.unwrap_or_else(|| family_of(sound));
        let field = text_input("type to find a sound", &query)
            .id(FILTER_ID)
            .on_input(|t| Message::Mid(MidMsg::Filter(t)))
            .on_submit(Message::Mid(MidMsg::PickFirst))
            .type_size(theme::TEXT_SM)
            .padding([6, 10])
            .style(theme::field);
        let entry = |label: String, on: bool, m: Message| -> Element<'_, Message> {
            let b = button(text(label).type_size(theme::TEXT_SM).wrapping(text::Wrapping::None))
                .padding([0, 8])
                .width(Length::Fill)
                .height(ROW_H)
                .style(move |t, st| {
                    let mut style = theme::menu_item(on)(t, st);
                    if on {
                        style.background = Some(iced::Background::Color(theme::accent_wash(0.16)));
                    }
                    style
                })
                .on_press(m);
            container(b).height(ROW_H).clip(true).into()
        };
        let mut families = Column::new().width(FAMILY_W);
        for (i, name) in FAMILIES.iter().enumerate() {
            // The kits set apart from the sixteen families by a hairline.
            let line =
                container(space()).width(Length::Fill).height(if i == KIT_FAMILY { 1 } else { 0 }).style(theme::hairline(theme::line_strong()));
            families = families.push(line).push(entry((*name).to_string(), !filtering && i == family, Message::Mid(MidMsg::Family(i))));
        }
        let list: Vec<usize> = if filtering { matches(&query) } else { family_sounds(family).collect() };
        let mut sounds = Column::new().width(Length::Fill);
        for i in &list {
            sounds = sounds.push(entry(SOUNDS[*i].to_string(), *i == sound, Message::Mid(MidMsg::Pick(*i))));
        }
        if list.is_empty() {
            sounds = sounds.push(container(text("no sound by that name").type_size(theme::CAPTION).color(theme::text_faint())).padding([2, 8]));
        }
        let sounds = theme::scroll(sounds)
            .height(ROWS as f32 * ROW_H + 1.0)
            .width(SOUND_W);
        let rule = container(space()).width(1).height(Length::Fill).style(theme::hairline(theme::line()));
        let columns = row![families, rule, sounds].spacing(6).height(ROWS as f32 * ROW_H + 1.0);
        let hint = text("↑↓ sound   ⇧↑↓ family   return picks").type_size(theme::CAPTION).color(theme::text_faint()).wrapping(text::Wrapping::None);
        menu::panel(column![field, columns, hint].spacing(6).width(FAMILY_W + SOUND_W + 13.0))
    }

    fn mid_pads(&self, info: &'static PluginInfo, s: &Scope) -> Element<'_, Message> {
        let ink = self.channel_color(s.ch);
        let pad = |which: Which| {
            let axes = self.inst_axes(s.ch, &which.ids());
            let press = pad_press(axes.clone());
            let (x, y) = self.synth_pad_in(s.track, &s.automated, which, &press);
            let route = self.pad_glide(&press, (x, y));
            let automated = which.ids().iter().any(|id| s.automated.iter().any(|a| a == id));
            let pad = synth_pads::Pad { which, x, y, decay: 0.0, sustain: 0.0, ink, automated, route };
            let values = pad_values(info, which, x, y);
            let pad = self.bound_pad(axes, None, |on| synth_pads::view(pad, on), move |i| Message::SynthPad(which, i));
            pads::cell(Some(which.name()), pad, values, self.pad_side(false))
        };
        pads::pair(pad(Which::MidFilter), pad(Which::MidSpace))
    }

    /// The envelope (its shape over its four faders) and the output's faders, on the synth's
    /// eight column grid.
    fn mid_shape(&self, info: &'static PluginInfo, s: &Scope) -> Element<'_, Message> {
        let ink = self.channel_color(s.ch);
        let inner = self.pane_w() - super::PANE_CHROME - 10.0;
        let cw = ((inner - pads::PAD_GAP) / 8.0).floor();
        let in_lane = |id: &str| s.track == self.studio.synth && self.view.lane_param == id;
        let fader = |id: &'static str, label: &str| -> Element<'_, Message> {
            let Some(p) = info.param(id) else { return space().width(cw).into() };
            let v = self.mid_value(info, s, id);
            let mut f = param_fader(p, v, label);
            f.automated = s.automated.iter().any(|a| a == id);
            f.in_lane = in_lane(id);
            f.width = cw;
            f.height = SYNTH_FADER_H;
            // The octave from its middle (no shift), as the offsets are.
            if id == "octave" {
                f.origin = 0.5;
            }
            self.bound_fader(self.inst_axes(s.ch, &[id]), None, f, move |input| Message::Knob(KnobEvent { id, input }))
        };
        let faders = |ids: &[(&'static str, &str)]| ids.iter().fold(Row::new(), |r, (id, label)| r.push(fader(id, label)));
        // The shape: the bank's envelope for this sound at middle C, as the controls make it.
        let sound = (self.mid_value(info, s, "sound").round().max(0.0) as usize).min(SOUND_COUNT - 1);
        let amounts = ENV.map(|id| self.mid_value(info, s, id) / 100.0);
        let env =
            soundcraft_dsp::plugins::mid::bank::published().and_then(|b| b.envelope(sound, if sound >= PROGRAMS { HEAR_DRUM } else { HEAR_KEY }));
        let adsr = env.map_or([0.1, 0.4, 0.7, 0.3], |e| {
            [
                time_travel(shaped_time(e.attack, amounts[0], MOST[0])),
                time_travel(shaped_time(e.hold + e.decay, amounts[1], MOST[1])),
                shaped_sustain(e.sustain, amounts[2]),
                time_travel(shaped_time(e.release, amounts[3], MOST[2])),
            ]
        });
        let shape = crate::ui::adsr::Shape { adsr, ink };
        let envelope = column![
            caption("envelope"),
            container(crate::ui::adsr::view(shape)).width(4.0 * cw),
            faders(&[(ENV[0], "a"), (ENV[1], "d"), (ENV[2], "s"), (ENV[3], "r")])
        ]
        .spacing(3);
        let output = column![caption("output"), space().height(crate::ui::adsr::HEIGHT), faders(&OUTPUT)].spacing(3);
        row![container(envelope).width(Length::FillPortion(1)), container(output).width(Length::FillPortion(1))].spacing(pads::PAD_GAP).into()
    }

    // ---- messages ----------------------------------------------------------------------------

    /// The sound of the inspected tg-mid now.
    fn mid_sound_now(&self) -> usize {
        let v = self.studio.param_of(self.studio.synth, "sound").unwrap_or(0.0);
        (v.round().max(0.0) as usize).min(SOUND_COUNT - 1)
    }

    pub(in crate::app) fn mid_msg(&mut self, m: MidMsg) -> Task<Message> {
        let sound = self.mid_sound_now();
        let to = match m {
            MidMsg::Pick(i) => Some(i),
            MidMsg::Step(by) => {
                let list: Vec<usize> = if self.view.mid_filter.trim().is_empty() || self.view.popup != Some(Popup::MidSound) {
                    (0..SOUND_COUNT).collect()
                } else {
                    matches(&self.view.mid_filter)
                };
                step_in(&list, sound, by)
            }
            MidMsg::StepFamily(by) => {
                self.view.mid_filter.clear();
                Some(step_family(sound, by))
            }
            MidMsg::Family(f) => {
                self.view.mid_family = Some(f.min(FAMILIES.len() - 1));
                None
            }
            MidMsg::Filter(t) => {
                self.view.mid_filter = t;
                None
            }
            MidMsg::PickFirst => matches(&self.view.mid_filter).first().copied(),
        };
        if let Some(to) = to.filter(|t| *t < SOUND_COUNT) {
            self.mid_pick(to);
        }
        Task::none()
    }

    /// Sound `to` on the inspected tg-mid (one undo step), heard while the transport is stopped.
    fn mid_pick(&mut self, to: usize) {
        self.view.mid_family = None;
        if to != self.mid_sound_now() {
            let r = self.studio.action("param", |s, k| s.set_param(k, "sound", to as f32));
            self.report(r);
        }
        if self.player.is_playing() {
            return;
        }
        // The player has the new sound before the note (the session goes to it now).
        self.sync();
        let bank = soundcraft_dsp::plugins::mid::bank::published();
        let key = if to < PROGRAMS {
            HEAR_KEY
        } else {
            let regions = bank.as_ref().map(|b| b.regions_of(to).to_vec()).unwrap_or_default();
            if regions.iter().any(|r| r.covers(HEAR_DRUM, 100)) { HEAR_DRUM } else { regions.first().map_or(HEAR_DRUM, |r| r.keys.0) }
        };
        let ch = self.studio.audition_channel(self.studio.synth);
        self.audition_now().play(ch, key, 100, std::time::Duration::from_millis(600));
    }

    /// What the picker takes while open: ↑/↓ (shift: the family).
    pub(in crate::app) fn mid_takes(&mut self, m: &Message) -> Option<Task<Message>> {
        if self.view.popup != Some(Popup::MidSound) {
            return None;
        }
        match m {
            Message::Nudge(n) if n.steps == 0 && n.beats == 0 && n.semitones != 0 => {
                // Up is the row above (the list's order); with shift the semitones are twelve.
                let by = if n.semitones > 0 { -1 } else { 1 };
                let step = if n.semitones.abs() >= 12 { MidMsg::StepFamily(by) } else { MidMsg::Step(by) };
                Some(self.mid_msg(step))
            }
            _ => None,
        }
    }
}

/// A pad's two values, as its cell shows them under it.
pub(crate) fn pad_values(info: &PluginInfo, which: Which, x: f32, y: f32) -> (String, String) {
    let [a, b] = which.ids();
    let value = |id: &str, t: f32| info.param(id).map(|p| p.from_normalized(t)).unwrap_or_default();
    match which {
        Which::MidSpace => {
            let pct = |word: &str, t: f32| {
                if t <= 0.0 { format!("no {word}") } else { format!("{word} {:.0}%", value(if word == "chorus" { a } else { b }, t)) }
            };
            (pct("chorus", x), pct("reverb", y))
        }
        _ => {
            let cut = info.param(a).map_or_else(String::new, |p| if x >= 0.999 { "open".into() } else { readout(p, value(a, x)) });
            (cut, info.param(b).map(|p| readout(p, value(b, y))).unwrap_or_default())
        }
    }
}

#[cfg(test)]
mod tests;
