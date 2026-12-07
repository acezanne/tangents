//! The synth pane on the right: the synth track's instrument (a dropdown), mute, and its sound.
//! For the built-in subtractive synth that is a knob per parameter, grouped like the synth
//! itself (oscillators, filter, the two envelopes, voice), read from the engine's parameter
//! descriptors; the wave shapes are segmented choices. A hosted plugin is played through its own
//! window instead. Folded away, the pane is a thin handle.

use crate::app::{Message, Part};
use crate::state::Popup;
use crate::ui::icons::{Icon, icon};
use crate::ui::knob::{self, Knob};
use crate::ui::menu::{self, caption};
use crate::ui::popover::{Align, anchored};
use crate::ui::theme::{self, TEXT_SM};
use iced::widget::{Column, Row, button, column, container, row, scrollable, space, text};
use iced::{Alignment, Element, Length};
use soundcraft_dsp::{ParamInfo, PluginInfo, Unit};

/// The groups of the subtractive synth, with the short label of each knob.
const GROUPS: [(&str, &[(&str, &str)]); 5] = [
    ("oscillators", &[("osc2_semitones", "pitch"), ("osc2_detune", "detune"), ("osc_mix", "mix")]),
    ("filter", &[("cutoff", "cutoff"), ("resonance", "reso"), ("filter_env_amount", "env")]),
    ("filter envelope", &[("filter_attack", "attack"), ("filter_decay", "decay"), ("filter_sustain", "sustain"), ("filter_release", "release")]),
    ("amp envelope", &[("amp_attack", "attack"), ("amp_decay", "decay"), ("amp_sustain", "sustain"), ("amp_release", "release")]),
    ("voice", &[("glide", "glide"), ("velocity", "velocity"), ("level", "level")]),
];

/// The wave choices shown above the oscillator knobs.
const WAVES: [(&str, &str); 2] = [("osc1_wave", "osc 1"), ("osc2_wave", "osc 2")];

pub struct Pane<'a> {
    pub open: bool,
    /// The active instrument's track name ("synth", "synth 2") and colour.
    pub title: String,
    pub color: iced::Color,
    pub popup: Option<Popup>,
    /// The instrument's display name and, for the built-in synth, its descriptors.
    pub instrument: String,
    pub builtin: Option<&'static PluginInfo>,
    /// Where the parameter values are read (the built-in synth only).
    pub studio: &'a crate::studio::Studio,
    pub muted: bool,
    pub has_editor: bool,
    pub choices: Option<Element<'a, Message>>,
    /// Parameters with automation (their knobs show the value at `head`, in samples) and the
    /// one the lane shows.
    pub automated: &'a [String],
    pub lane_param: &'a str,
    pub head: i64,
}

/// The group and short knob label of a subtractive-synth parameter.
pub fn param_label(id: &str) -> Option<(&'static str, &'static str)> {
    GROUPS
        .iter()
        .find_map(|(g, ks)| ks.iter().find(|k| k.0 == id).map(|k| (*g, k.1)))
        .or_else(|| WAVES.iter().find(|w| w.0 == id).map(|w| ("oscillators", w.1)))
}

/// A value as the knob shows it, lowercase and short.
pub fn readout(info: &ParamInfo, v: f32) -> String {
    match info.unit {
        Unit::Ms if v >= 1000.0 => format!("{:.2} s", v / 1000.0),
        Unit::Ms if v >= 100.0 => format!("{v:.0} ms"),
        Unit::Hz if v < 1000.0 => format!("{v:.0} hz"),
        Unit::Percent if info.min < 0.0 => format!("{v:+.0}%"),
        Unit::Semitones => format!("{v:+.0} st"),
        Unit::Cents => format!("{v:+.0} ct"),
        _ => info.format(v).to_lowercase(),
    }
}

impl<'a> Pane<'a> {
    pub fn view(mut self) -> Element<'a, Message> {
        if !self.open {
            let handle = button(container(icon(Icon::ChevronLeft, 14.0, theme::TEXT_DIM)).center(Length::Fill))
                .width(theme::PANE_HANDLE_W)
                .height(Length::Fill)
                .padding(0)
                .style(theme::icon_button(false))
                .on_press(Message::ToggleSynthPane);
            return container(handle).width(theme::PANE_HANDLE_W).height(Length::Fill).style(theme::panel).into();
        }
        let header = self.header();
        let body: Element<'a, Message> = match self.builtin {
            Some(info) => scrollable(self.knobs(info)).style(theme::scroller).height(Length::Fill).into(),
            None => self.hosted(),
        };
        container(column![header, body].spacing(theme::CARD_GAP + 4.0))
            .padding(iced::Padding { right: theme::PANEL_PAD - 6.0, ..iced::Padding::new(theme::PANEL_PAD) })
            .width(theme::PANE_W)
            .height(Length::Fill)
            .style(theme::panel)
            .into()
    }

    fn header(&mut self) -> Element<'a, Message> {
        let open = self.popup == Some(Popup::SynthInstrument);
        let trigger = button(
            row![text(self.instrument.clone()).size(theme::TEXT_MD).wrapping(text::Wrapping::None), icon(Icon::ChevronDown, 12.0, theme::TEXT_DIM)]
                .spacing(6)
                .align_y(Alignment::Center),
        )
        .padding([5, 8])
        .style(theme::trigger(open))
        .on_press(Message::Toggle(Popup::SynthInstrument));
        let pick = anchored(trigger, self.choices.take(), Align::Start, Message::Dismiss);
        let mute =
            menu::icon_button(if self.muted { Icon::SpeakerOff } else { Icon::Speaker }, 15.0, Some(Message::ToggleMute(Part::Synth)), self.muted);
        let fold = menu::icon_button(Icon::ChevronRight, 14.0, Some(Message::ToggleSynthPane), false);
        column![
            row![
                row![theme::dot(self.color, 7.0), text(self.title.clone()).size(15).font(theme::WORDMARK)].spacing(8).align_y(Alignment::Center),
                space().width(Length::Fill),
                mute,
                fold
            ]
            .spacing(2)
            .align_y(Alignment::Center),
            row![caption("instrument"), pick].spacing(8).align_y(Alignment::Center),
        ]
        .spacing(6)
        .into()
    }

    fn hosted(&self) -> Element<'a, Message> {
        let mut col = Column::new().spacing(12);
        if self.has_editor {
            col = col.push(
                button(row![icon(Icon::Window, 14.0, theme::TEXT_DIM), text("open editor").size(TEXT_SM)].spacing(8).align_y(Alignment::Center))
                    .padding([6, 14])
                    .style(theme::pill)
                    .on_press(Message::OpenEditor(Part::Synth)),
            );
        }
        let note = if self.has_editor {
            "this plugin is shaped in its own window. what you change there is kept with the project."
        } else {
            "this plugin has no window here, so it plays with its own sound. switch back to the subtractive synth for knobs."
        };
        col = col.push(text(note).size(TEXT_SM).color(theme::TEXT_DIM));
        container(col).padding([4, 0]).into()
    }

    fn knobs(&self, info: &'static PluginInfo) -> Element<'a, Message> {
        // Room on the right for the scrollbar, so it never covers a card.
        let mut col = Column::new().spacing(theme::CARD_GAP).padding(iced::Padding { bottom: 4.0, right: 10.0, ..iced::Padding::ZERO });
        for (title, knobs) in GROUPS {
            let mut card = Column::new().spacing(theme::ITEM_GAP + 2.0);
            card = card.push(caption(title));
            if title == "oscillators" {
                for (id, label) in WAVES {
                    if let Some(p) = info.param(id) {
                        card = card.push(self.waves(p, label));
                    }
                }
            }
            let mut r = Row::new().spacing(0);
            for (id, label) in knobs {
                let Some(p) = info.param(id) else { continue };
                let automated = self.automated.iter().any(|a| a == id);
                // An automated knob shows what sounds at the playhead (it follows playback).
                let v = if automated { self.studio.sounding(self.studio.synth, id, self.head) } else { self.studio.param(id) }.unwrap_or(p.default);
                let origin = if p.min < 0.0 && p.max > 0.0 { p.to_normalized(0.0) } else { 0.0 };
                let k = Knob {
                    id: p.id,
                    label: (*label).to_string(),
                    value: p.to_normalized(v),
                    origin,
                    readout: readout(p, v),
                    automated,
                    in_lane: self.lane_param == *id,
                };
                r = r.push(knob::view(k).map(Message::Knob));
            }
            card = card.push(r);
            col = col.push(container(card).padding(theme::CARD_PAD).width(Length::Fill).style(theme::card));
        }
        col.into()
    }

    fn waves(&self, p: &'static ParamInfo, label: &'static str) -> Element<'a, Message> {
        let current = self.studio.param(p.id).unwrap_or(p.default).round() as usize;
        let mut seg = Row::new().spacing(2).padding(2);
        for (i, name) in p.choices.iter().enumerate() {
            let shape = match name.to_lowercase().as_str() {
                "square" => Icon::Square,
                "sine" => Icon::Sine,
                "triangle" => Icon::Triangle,
                _ => Icon::Saw,
            };
            let on = i == current;
            seg = seg.push(
                button(container(icon(shape, 16.0, if on { theme::TEXT } else { theme::TEXT_DIM })).center(Length::Fill))
                    .width(36)
                    .height(24)
                    .padding(0)
                    .style(theme::segment(on))
                    .on_press(Message::Choice(p.id, i as f32)),
            );
        }
        row![container(text(label).size(TEXT_SM).color(theme::TEXT_DIM)).width(48), container(seg).style(theme::segments)]
            .spacing(8)
            .align_y(Alignment::Center)
            .into()
    }
}

#[cfg(test)]
mod tests {
    use super::{GROUPS, WAVES, readout};

    #[test]
    fn every_synth_parameter_has_a_control_and_short_readouts() {
        let info = soundcraft_dsp::plugin_info(crate::studio::SYNTH).unwrap();
        let shown: Vec<&str> = GROUPS.iter().flat_map(|g| g.1.iter().map(|k| k.0)).chain(WAVES.iter().map(|w| w.0)).collect();
        for p in info.params {
            assert!(shown.contains(&p.id), "{} has no control", p.id);
        }
        assert_eq!(shown.len(), info.params.len());
        let cutoff = info.param("cutoff").unwrap();
        assert_eq!(readout(cutoff, 440.0), "440 hz");
        assert_eq!(readout(cutoff, 2000.0), "2.00 khz");
        let rel = info.param("amp_release").unwrap();
        assert_eq!(readout(rel, 1500.0), "1.50 s");
        assert_eq!(readout(info.param("filter_env_amount").unwrap(), 30.0), "+30%");
    }
}
