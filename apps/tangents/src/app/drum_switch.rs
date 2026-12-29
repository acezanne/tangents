//! The drum switch of a drum track's inspector, laid out as the instrument switch is (see
//! `inst_switch`): "sound" and its source, tg-drums · plug-in · off; under it, while internal,
//! "kit" and the drum sampler's kits (tg-808 · tg-909 · tg-707 · tg-606 · tg-live · custom).
//! ("midi out" is on the head's icon strip, see `head_switch`.)
//!
//! - **tg-drums** plays the built-in drum sampler on the kit it has (from another instrument it
//!   puts the sampler back, as the header's instrument dropdown did).
//! - **a kit** plays the built-in drum sampler on that kit: the same choice as the kit group in
//!   the drum editor's header (`Message::DrumKit`); from another instrument it puts the sampler
//!   back first (as the header's instrument dropdown did).
//! - **plug-in** plays any other drum instrument: the built-in drum synth, or a hosted one. While
//!   one plays, a line under the switch names it (its chooser) and opens its window. From the
//!   sampler it opens the chooser.
//! - **off**: the track's own sound off (the "internal" toggle it had: `MidiMsg::Internal`): silent here and in a bounce, its notes
//!   still go to midi out.
//! - with "custom", the line under the switch is the custom kit's chooser.
//!
//! Its messages go through `Message::OnDrums` (the inspected drum track is the edited one).

use super::{Message, Part, Tangents};
use crate::model::drums::DRUM_SAMPLER;
use crate::state::Popup;
use crate::ui::controls;
use crate::ui::icons::{Icon, icon};
use crate::ui::menu;
use crate::ui::popover::{Align, anchored};
use crate::ui::theme;
use crate::ui::theme::Typeset as _;
use iced::widget::{Row, button, column, container, text};
use iced::{Alignment, Element, Length};
use soundcraft_dsp::plugins::drum_sampler::{CUSTOM_KIT, KIT_ORDER};
use soundcraft_engine::model::TrackId;
use soundcraft_mix::INSTRUMENT_SLOT;

/// A position of the switch.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DrumPos {
    /// The drum sampler on its kit `i` (a value of its `kit` parameter).
    Kit(usize),
    Plugin,
    Off,
}

#[derive(Debug, Clone)]
pub enum DrumSwitchMsg {
    Pick(DrumPos),
    /// A drum instrument chosen from the plug-in chooser (its plugin id).
    Plugin(String),
    /// "tg-drums": the drum sampler (its own sound on), on the kit it has.
    Internal,
}

/// The switch's horizontal padding per option, as the instrument switch's.
const PAD_X: f32 = 6.0;

/// The kits in the order the choosers show them (custom last): the value of the drum sampler's
/// `kit` parameter, and its label.
pub fn kits_shown() -> Vec<(usize, String)> {
    soundcraft_dsp::plugin_info(DRUM_SAMPLER)
        .and_then(|p| p.param("kit"))
        .map(|p| KIT_ORDER.iter().filter_map(|i| Some((*i, p.choices.get(*i)?.to_lowercase()))).collect())
        .unwrap_or_default()
}

impl Tangents {
    /// Drum track `t`'s switch now.
    pub(super) fn drum_pos(&self, t: TrackId) -> DrumPos {
        if !self.midi_of(t).internal {
            return DrumPos::Off;
        }
        if self.studio.instrument(t).as_deref() != Some(DRUM_SAMPLER) {
            return DrumPos::Plugin;
        }
        DrumPos::Kit(self.studio.param_of(t, "kit").unwrap_or(0.0).round().max(0.0) as usize)
    }

    pub(super) fn drum_switch_msg(&mut self, m: DrumSwitchMsg) {
        let t = self.studio.drums;
        match m {
            DrumSwitchMsg::Pick(pos) => self.drum_pick(t, pos),
            DrumSwitchMsg::Internal => {
                if matches!(self.drum_pos(t), DrumPos::Kit(_)) {
                    return;
                }
                if !self.midi_of(t).internal {
                    self.midi_msg(super::midi::MidiMsg::Internal(t.0));
                }
                if self.studio.instrument(t).as_deref() != Some(DRUM_SAMPLER) {
                    self.set_instrument(Part::Drums, DRUM_SAMPLER);
                }
            }
            DrumSwitchMsg::Plugin(id) => {
                self.view.popup = None;
                if !self.midi_of(t).internal {
                    self.midi_msg(super::midi::MidiMsg::Internal(t.0));
                }
                self.set_instrument(Part::Drums, &id);
            }
        }
    }

    fn drum_pick(&mut self, t: TrackId, pos: DrumPos) {
        if self.drum_pos(t) == pos {
            return;
        }
        let internal = self.midi_of(t).internal;
        match pos {
            DrumPos::Off => self.midi_msg(super::midi::MidiMsg::Internal(t.0)),
            DrumPos::Kit(i) => {
                if !internal {
                    self.midi_msg(super::midi::MidiMsg::Internal(t.0));
                }
                if self.studio.instrument(t).as_deref() != Some(DRUM_SAMPLER) {
                    self.set_instrument(Part::Drums, DRUM_SAMPLER);
                }
                if self.drum_pos(t) != pos {
                    self.choose_kit(i as f32);
                }
            }
            // Another instrument kept (switched off): back on. From the sampler: the chooser.
            DrumPos::Plugin if !internal && self.studio.instrument(t).as_deref() != Some(DRUM_SAMPLER) => {
                self.midi_msg(super::midi::MidiMsg::Internal(t.0));
            }
            DrumPos::Plugin => self.view.popup = Some(Popup::PanelDrumInstrument),
        }
    }

    /// A drum track's sound, as an instrument track's (see `inst_switch`): "sound" and its
    /// source, tg-drums · plug-in · off; under it, while tg-drums, "kit" and the sampler's kits;
    /// then a line: the custom kit's chooser, the plug-in playing (its chooser, its window), or
    /// what "off" means. Always the same rows (an unused one empty and of no height).
    pub(super) fn drum_switch(&self, t: TrackId) -> Element<'_, Message> {
        let open = self.view.popup == Some(Popup::PanelDrumInstrument);
        let now = self.drum_pos(t);
        let shown = if open { DrumPos::Plugin } else { now };
        let on = |m: DrumSwitchMsg| Message::OnDrums(t.0, Box::new(Message::DrumSwitch(m)));
        let source = vec![
            (
                crate::studio::DRUMS_NAME.to_string(),
                matches!(shown, DrumPos::Kit(_)),
                Some(on(DrumSwitchMsg::Internal)),
                "tg-drums: the built-in sampled drums, on one of its kits".to_string(),
            ),
            (
                "plug-in".into(),
                shown == DrumPos::Plugin,
                Some(on(DrumSwitchMsg::Pick(DrumPos::Plugin))),
                "plug-in: another drum instrument, the built-in drum synth or a hosted one".into(),
            ),
            (
                "off".into(),
                shown == DrumPos::Off,
                Some(on(DrumSwitchMsg::Pick(DrumPos::Off))),
                "off: no sound of its own, here or in a bounce. its notes still go to midi out".into(),
            ),
        ];
        let labels: Vec<&str> = source.iter().map(|o| o.0.as_str()).collect();
        let rows = super::inst_switch::rows_for(&labels);
        let switch = controls::group_tipped(source, [2.0, PAD_X], &rows);
        let source = super::inst_switch::labelled("sound", switch);
        let source = anchored(source, open.then(|| self.drum_plugin_list(t)), Align::Start, Message::Dismiss);
        // The kits, while the sampler plays (first of the drum sampler's panels).
        let kits: Vec<(String, bool, Option<Message>, String)> = kits_shown()
            .into_iter()
            .map(|(i, l)| {
                let tip = if i == CUSTOM_KIT {
                    "custom: tg-drums on a kit of your own samples".to_string()
                } else {
                    format!("{l}: tg-drums on its {l} kit")
                };
                (l, now == DrumPos::Kit(i), Some(on(DrumSwitchMsg::Pick(DrumPos::Kit(i)))), tip)
            })
            .collect();
        let labels: Vec<&str> = kits.iter().map(|o| o.0.as_str()).collect();
        let rows = super::inst_switch::rows_for(&labels);
        let kit = super::inst_switch::labelled("kit", controls::group_tipped(kits, [2.0, PAD_X], &rows));
        let sampler = matches!(now, DrumPos::Kit(_));
        let kit = container(kit).height(if sampler { Length::Shrink } else { Length::Fixed(0.0) }).clip(!sampler);
        column![source, kit, self.drum_line(t, now)].spacing(6).into()
    }

    /// The line under the switch: the custom kit's chooser, the plug-in playing, or what "off"
    /// means; empty and of no height otherwise.
    fn drum_line(&self, t: TrackId, now: DrumPos) -> Element<'_, Message> {
        let mut r = Row::new().spacing(6).align_y(Alignment::Center);
        let words = |s: String| text(s).type_size(theme::CAPTION).color(theme::text_faint()).wrapping(text::Wrapping::None);
        let trigger = |label: String, open: bool, popup: Popup| {
            button(controls::with_caret(text(label).type_size(theme::TEXT_SM).color(theme::text_dim()).wrapping(text::Wrapping::None), open))
                .padding([3, 6])
                .style(theme::trigger(open))
                .on_press(Message::Toggle(popup))
        };
        let shown = match now {
            DrumPos::Kit(CUSTOM_KIT) => {
                let open = self.view.popup == Some(Popup::PanelCustomKit);
                let name = self.kit_ref(t).map_or_else(|| "choose…".into(), |k| k.name);
                let pick =
                    anchored(trigger(name, open, Popup::PanelCustomKit), open.then(|| self.custom_kit_list(t)), Align::Start, Message::Dismiss);
                r = r.push(crate::ui::audio_header::tip(pick.into(), "the custom kit"));
                if let Some(name) = self.missing_kit(t) {
                    r = r.push(words(format!("kit \"{name}\" is missing: silent")));
                }
                true
            }
            DrumPos::Plugin => {
                let open = self.view.popup == Some(Popup::PanelDrumInstrument);
                let name = self.instrument_name(self.studio.instrument(t).as_deref());
                r = r.push(crate::ui::audio_header::tip(trigger(name, open, Popup::PanelDrumInstrument).into(), "choose another drum instrument"));
                if self.player.has_editor(t, INSTRUMENT_SLOT) {
                    let b = button(icon(Icon::Window, 13.0, theme::text_dim()))
                        .padding([3, 6])
                        .style(theme::icon_button(false))
                        .on_press(Message::OpenEditor(Part::Drums));
                    r = r.push(crate::ui::audio_header::tip(b.into(), "open its window"));
                }
                true
            }
            DrumPos::Off => {
                let s = if self.midi_of(t).out { "silent here and in a bounce · its notes go to midi out" } else { "silent here and in a bounce" };
                r = r.push(container(words(s.into())).padding([0, 6]));
                true
            }
            DrumPos::Kit(_) => false,
        };
        let h = if shown { Length::Shrink } else { Length::Fixed(0.0) };
        container(r).height(h).clip(!shown).into()
    }

    /// The plug-in chooser: the built-in drum instruments other than the sampler (the drum
    /// synth), then the hosted ones.
    fn drum_plugin_list(&self, t: TrackId) -> Element<'_, Message> {
        let current = self.studio.instrument(t);
        let pick = |id: &str| Message::OnDrums(t.0, Box::new(Message::DrumSwitch(DrumSwitchMsg::Plugin(id.to_string()))));
        let others = self.builtin.iter().filter(|p| crate::model::drums::is_drum_kit(&p.id) && p.id != DRUM_SAMPLER);
        let mut items: Vec<_> =
            others.map(|p| menu::item(format!("{} (built in)", p.name), pick(&p.id), current.as_deref() == Some(p.id.as_str()))).collect();
        let divider = items.len();
        for p in &self.hosted {
            items.push(menu::item(p.name.clone(), pick(&p.id), current.as_deref() == Some(p.id.as_str())));
        }
        let mut col = column![menu::list(items, Some(divider), 260.0, 320.0)].spacing(6);
        if self.hosted.is_empty() {
            col = col.push(container(menu::caption("no plug-in instruments found")).padding([0, 10]));
        }
        menu::panel(col)
    }
}

#[cfg(test)]
mod tests;
