//! tg-piano's panel, two rows: its two pads ("filter": cutoff across, resonance up; "dynamics":
//! the noise gate across, the compression up), then its touch: the dynamic range (one slider,
//! two heads: the lowest and the highest velocity) and autotouch (one head, 0 … 200 %). A note
//! under them when the samples are missing (where they go).
//!
//! Every control is a parameter of the instrument: the pads go through `synth_pad` (as the
//! synth's), the sliders' heads through `knob` (each head its parameter), so lanes, the
//! matrix, takes and undo treat them as the synth's.

use crate::ui::theme::Typeset as _;
use super::Tangents;
use super::rows::Scope;
use crate::app::Message;
use crate::app::bind::{knob_press, pad_press};
use crate::app::hotspots::RowKind;
use crate::ui::knob::{KnobEvent, KnobInput};
use crate::ui::pads;
use crate::ui::range::Range;
use crate::ui::synth_pads::{self, Which};
use crate::ui::synth_pane::readout;
use crate::ui::theme::{self, TEXT_SM};
use iced::widget::{column, container, row, text};
use iced::{Alignment, Element, Length};
use soundcraft_dsp::PluginInfo;
use soundcraft_dsp::plugins::piano::{comp_curve, gate_threshold};

/// The dynamic range's two parameters (low head, high head) and autotouch's.
pub(crate) const RANGE: [&str; 2] = ["range_lo", "range_hi"];
pub(crate) const AUTOTOUCH: &str = soundcraft_dsp::plugins::piano::AUTOTOUCH;
/// The labels' column.
pub(super) const LABEL_W: f32 = 86.0;
/// The values' column.
pub(super) const VALUE_W: f32 = 46.0;

/// A pad's two values, as its cell shows them under it.
pub(crate) fn pad_values(info: &PluginInfo, which: Which, x: f32, y: f32) -> (String, String) {
    let [a, b] = which.ids();
    let value = |id: &str, t: f32| info.param(id).map(|p| p.from_normalized(t)).unwrap_or_default();
    match which {
        Which::PianoDynamics => (
            gate_threshold(x).map_or_else(|| "no gate".into(), |db| format!("gate {db:.0} db")),
            if y <= 0.0 { "no squeeze".into() } else { format!("{:.1}:1", comp_curve(y).1) },
        ),
        _ => {
            let cut = info.param(a).map_or_else(String::new, |p| if x >= 0.999 { "open".into() } else { readout(p, value(a, x)) });
            (cut, info.param(b).map(|p| readout(p, value(b, y))).unwrap_or_default())
        }
    }
}

/// Autotouch's value: "off" at 0.
pub(crate) fn autotouch_text(v: f32) -> String {
    if v <= 0.0 { "off".into() } else { format!("{v:.0}%") }
}

impl Tangents {
    /// tg-piano's rows (see the module text): its two pads, or its touch.
    pub(super) fn piano_row(&self, info: &'static PluginInfo, s: &Scope, kind: &RowKind) -> Element<'_, Message> {
        let ink = self.channel_color(s.ch);
        let automated = |ids: &[&str]| ids.iter().any(|id| s.automated.iter().any(|a| a == id));
        if *kind == RowKind::PianoPads {
            let pad = |which: Which| {
                let axes = self.inst_axes(s.ch, &which.ids());
                let press = pad_press(axes.clone());
                let (x, y) = self.synth_pad_in(s.track, &s.automated, which, &press);
                let route = self.pad_glide(&press, (x, y));
                let pad = synth_pads::Pad { which, x, y, poles: Default::default(), decay: 0.0, sustain: 0.0, ink, automated: automated(&which.ids()), route };
                let values = pad_values(info, which, x, y);
                let pad = self.bound_pad(axes, None, |on| synth_pads::view(pad, on), move |i| Message::SynthPad(which, i));
                pads::cell(Some(which.name()), pad, values, self.pad_side(false))
            };
            return pads::pair(pad(Which::PianoFilter), pad(Which::PianoDynamics));
        }
        let (lo, hi) = (self.piano_value(info, s, RANGE[0]), self.piano_value(info, s, RANGE[1]));
        let touch = self.piano_value(info, s, AUTOTOUCH);
        let travel = |id: &str, v: f32| info.param(id).map_or(0.0, |p| p.to_normalized(v));
        let range = self.slider(
            s,
            "dynamic range",
            Range { heads: vec![travel(RANGE[0], lo), travel(RANGE[1], hi)], ink, automated: automated(&RANGE) },
            &RANGE,
            format!("{:.0}–{:.0}", lo.min(hi), lo.max(hi)),
        );
        let auto = self.slider(
            s,
            "autotouch",
            Range { heads: vec![travel(AUTOTOUCH, touch)], ink, automated: automated(&[AUTOTOUCH]) },
            &[AUTOTOUCH],
            autotouch_text(touch),
        );
        let mut col = column![range, auto, self.piano_hd_row(s)].spacing(theme::ITEM_GAP);
        if let crate::piano_samples::Status::Missing(_) = crate::piano_samples::status() {
            col = col.push(text(crate::piano_samples::WHERE).type_size(theme::CAPTION).color(theme::text_dim()));
        }
        col.into()
    }

    /// The hd samples' switch: a bound control (automated, a note plays the samples it is
    /// struck with), disabled with a tip when they are not installed.
    fn piano_hd_row(&self, s: &Scope) -> Element<'_, Message> {
        use crate::ui::switch::Switch;
        let words = |w: &str, c| container(text(w.to_string()).type_size(TEXT_SM).color(c).wrapping(text::Wrapping::None)).width(LABEL_W);
        if !crate::piano_hd::available() {
            let off: Element<'_, Message> = row![words("hd samples", theme::fade(theme::text_dim(), crate::ui::controls::DISABLED))].into();
            return crate::ui::audio_header::tip(off, crate::piano_hd::MISSING);
        }
        let id = soundcraft_dsp::plugins::piano::HD_PARAM;
        let automated = s.automated.iter().any(|a| a == id);
        let v = if automated { self.studio.sounding(s.track, id, self.player.position()) } else { self.studio.param_of(s.track, id) };
        let on = v.unwrap_or(0.0) >= 0.5;
        let sw = self.bound_switch(self.inst_axes(s.ch, &[id]), None, Switch { on, driven: automated }, Message::PianoHd);
        let state = match crate::piano_hd::status() {
            crate::piano_hd::Status::Loading if on => "loading",
            _ if on => "high resolution",
            _ => "standard",
        };
        row![words("hd samples", theme::text_dim()), sw, iced::widget::space().width(Length::Fill), text(state).type_size(theme::CAPTION).color(theme::text_faint())]
            .spacing(6)
            .align_y(Alignment::Center)
            .into()
    }

    /// A parameter's value as shown: what sounds at the playhead where a lane drives it, what the
    /// matrix moves it to while playing, else the stored one.
    fn piano_value(&self, info: &'static PluginInfo, s: &Scope, id: &'static str) -> f32 {
        let Some(p) = info.param(id) else { return 0.0 };
        let automated = s.automated.iter().any(|a| a == id);
        let v = if automated { self.studio.sounding(s.track, id, self.player.position()) } else { self.studio.param_of(s.track, id) };
        let v = v.unwrap_or(p.default);
        self.moved_or(&knob_press(self.inst_axes(s.ch, &[p.id])), 0, v)
    }

    /// A labelled slider whose heads set `ids` (in order; each head a bound control on its
    /// parameter), its value at the right.
    pub(super) fn slider(&self, s: &Scope, label: &str, r: Range, ids: &[&'static str], value: String) -> Element<'_, Message> {
        let heads = ids.iter().map(|id| self.inst_axes(s.ch, &[id])).collect();
        let ids: Vec<&'static str> = ids.to_vec();
        let knob = move |head: usize, input: KnobInput| Message::Knob(KnobEvent { id: ids.get(head).or(ids.first()).copied().unwrap_or(AUTOTOUCH), input });
        let words = |s: String, w: f32| container(text(s).type_size(TEXT_SM).color(theme::text_dim()).wrapping(text::Wrapping::None)).width(w);
        row![words(label.to_string(), LABEL_W), self.bound_range(heads, None, r, knob), container(words(value, VALUE_W)).align_right(VALUE_W)]
            .spacing(6)
            .align_y(Alignment::Center)
            .width(Length::Fill)
            .into()
    }

    /// A dynamic range head's value `v` kept from crossing the other head (the heads may meet).
    pub(in crate::app) fn within_range_heads(&self, id: &str, v: f32) -> f32 {
        let other = |o: &str| self.studio.param(o);
        match id {
            "range_lo" if self.is_piano() => other(RANGE[1]).map_or(v, |hi| v.min(hi)),
            "range_hi" if self.is_piano() => other(RANGE[0]).map_or(v, |lo| v.max(lo)),
            _ => v,
        }
    }

    fn is_piano(&self) -> bool {
        self.studio.instrument(self.studio.synth).as_deref() == Some(soundcraft_dsp::plugins::piano::PIANO_ID)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_pads_and_sliders_say_their_values_in_lowercase() {
        let info = soundcraft_dsp::plugin_info("tg-piano").unwrap();
        assert_eq!(pad_values(info, Which::PianoFilter, 1.0, 0.0), ("open".to_string(), "0%".to_string()));
        assert_eq!(pad_values(info, Which::PianoDynamics, 0.0, 0.0), ("no gate".to_string(), "no squeeze".to_string()));
        assert_eq!(pad_values(info, Which::PianoDynamics, 1.0, 1.0), ("gate -16 db".to_string(), "10.0:1".to_string()));
        assert!(pad_values(info, Which::PianoFilter, 0.5, 0.5).0.ends_with("hz"));
        assert_eq!(autotouch_text(0.0), "off");
        assert_eq!(autotouch_text(100.0), "100%");
    }
}
