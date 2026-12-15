//! tg-noise's panel, aligned to the gamepad (slider · pad · pad · slider), then a row under it:
//!
//! - **sticks · triggers**: the left slider is `pump` (the left trigger), then the left stick's
//!   pad (colour across, focus up: the spectrum as it is tilted and focused), the right stick's
//!   pad (grain across, drop up: drops as a sparse field, a slow swell to the left), and the
//!   right slider `level` (the right trigger). The header's gamepad icon holds the pad (see
//!   `pad_map`); the puck of a pad then follows its stick, and a mouse drag moves the stick's
//!   value. A stick past 0.9 of its travel (the pad's outer tenth, by hand or by stick) cranks the
//!   track's sends: the left pad the first, the right the second (see `chop`).
//! - **lift · gate · key**: `lift` (the left bumper) as a slider and a button held with the mouse;
//!   `gate` free or notes; `width`; and the pump's key: the track and note whose hits duck it
//!   (the main drums' bass drum for a new one), as tg-duck's "ducked by".
//!
//! Every control is a parameter of the instrument, built as a bound control, so each has the move
//! menu, pick mode, auto-automate, the matrix and controllers. The key is routing, not sound.

use crate::ui::theme::Typeset as _;
use super::rows::Scope;
use super::{Tangents, param_fader};
use crate::app::bind::{knob_press, pad_press};
use crate::app::hotspots::RowKind;
use crate::app::pad_map::INST_SLOT;
use crate::app::{Message, mixer::MixMsg};
use crate::state::Popup;
use crate::ui::controls;
use crate::ui::knob::KnobEvent;
use crate::ui::menu::caption;
use crate::ui::pads;
use crate::ui::popover::{Align, anchored};
use crate::ui::range::Range;
use crate::ui::synth_pads::{self, Which};
use crate::ui::theme;
use iced::widget::{button, column, container, mouse_area, row, space, text};
use iced::{Alignment, Element, Length};
use soundcraft_dsp::PluginInfo;
use soundcraft_dsp::plugins::noise::{GATES, slope_of};

/// The sliders' width.
const SLIDER_W: f32 = 30.0;

/// A colour's name: pink and its neighbours by their slopes, else the slope.
pub(crate) fn colour_word(x: f32) -> String {
    let s = slope_of(x);
    for (slope, name) in [(-6.0, "brown"), (-3.0, "pink"), (0.0, "white"), (3.0, "blue"), (6.0, "violet")] {
        if (s - slope).abs() < 0.35 {
            return name.into();
        }
    }
    format!("{s:+.0} db/oct")
}

/// A pad's two values, as its cell shows them under it.
pub(crate) fn pad_values(which: Which, x: f32, y: f32) -> (String, String) {
    let t = (y - 0.5) * 2.0;
    match which {
        Which::NoiseColour => {
            let focus = if t.abs() < 0.05 {
                "no focus".to_string()
            } else if t > 0.0 {
                format!("band {:.0}", t * 100.0)
            } else {
                format!("hollow {:.0}", -t * 100.0)
            };
            (colour_word(x), focus)
        }
        _ => {
            let g = (x - 0.5) * 2.0;
            let grain = if g.abs() < 0.03 {
                "continuous".to_string()
            } else if g > 0.0 {
                format!("rain {:.0}/s", soundcraft_dsp::plugins::noise::drops_per_second(g, t))
            } else {
                format!("swell {:.0}%", -g * 100.0)
            };
            (
                grain,
                if t.abs() < 0.05 {
                    "medium".into()
                } else if t > 0.0 {
                    format!("heavy {:.0}%", t * 100.0)
                } else {
                    format!("fine {:.0}%", -t * 100.0)
                },
            )
        }
    }
}

impl Tangents {
    /// A parameter's value as shown: what sounds at the playhead where a lane drives it, what the
    /// matrix or the gamepad moves it to, else the stored one.
    fn noise_value(&self, info: &'static PluginInfo, s: &Scope, id: &str) -> f32 {
        let Some(p) = info.param(id) else { return 0.0 };
        let automated = s.automated.iter().any(|a| a == id);
        let v = if automated { self.studio.sounding(s.track, id, self.player.position()) } else { self.studio.param_of(s.track, id) };
        let v = self.moved_or(&knob_press(self.inst_axes(s.ch, &[p.id])), 0, v.unwrap_or(p.default));
        self.device_travel(s.ch, INST_SLOT, id).map_or(v, |t| p.from_normalized(t))
    }

    /// tg-noise's rows (see the module text).
    pub(super) fn noise_row(&self, info: &'static PluginInfo, s: &Scope, kind: &RowKind) -> Element<'_, Message> {
        if *kind == RowKind::NoiseDeck { self.noise_deck(info, s) } else { self.noise_under(info, s) }
    }

    fn noise_deck(&self, info: &'static PluginInfo, s: &Scope) -> Element<'_, Message> {
        let ink = self.channel_color(s.ch);
        let lever = |id: &'static str, label: &str| -> Element<'_, Message> {
            let Some(p) = info.param(id) else { return space().width(SLIDER_W).into() };
            let v = self.noise_value(info, s, id);
            let mut f = param_fader(p, v, label);
            f.automated = s.automated.iter().any(|a| a == id);
            f.in_lane = s.track == self.studio.synth && self.view.lane_param == id;
            f.width = SLIDER_W;
            f.height = pads::PAD_H;
            f.readout = format!("{:.0}", v * 100.0);
            self.bound_fader(self.inst_axes(s.ch, &[id]), None, f, move |input| Message::Knob(KnobEvent { id, input }))
        };
        let pad = |which: Which| {
            let axes = self.inst_axes(s.ch, &which.ids());
            let press = pad_press(axes.clone());
            let (x, y) = self.device_at(s.ch, INST_SLOT, which.ids()).unwrap_or_else(|| self.synth_pad_in(s.track, &s.automated, which, &press));
            let route = self.pad_glide(&press, (x, y));
            let automated = which.ids().iter().any(|id| s.automated.iter().any(|a| a == id));
            let pad = synth_pads::Pad { which, x, y, decay: 0.0, sustain: 0.0, ink, automated, route };
            let pad = self.bound_pad(axes, None, |on| synth_pads::view(pad, on), move |i| Message::SynthPad(which, i));
            pads::cell(Some(which.name()), pad, pad_values(which, x, y))
        };
        row![
            lever("pump", "pump"),
            container(pad(Which::NoiseColour)).width(Length::FillPortion(1)),
            container(pad(Which::NoiseGrain)).width(Length::FillPortion(1)),
            lever("level", "level")
        ]
        .spacing(pads::PAD_GAP)
        .align_y(Alignment::End)
        .width(Length::Fill)
        .into()
    }

    fn noise_under(&self, info: &'static PluginInfo, s: &Scope) -> Element<'_, Message> {
        let ink = self.channel_color(s.ch);
        let automated = |id: &str| s.automated.iter().any(|a| a == id);
        let travel = |id: &str| info.param(id).map_or(0.0, |p| p.to_normalized(self.noise_value(info, s, id)));
        let lift = self.slider(
            s,
            "lift",
            Range { heads: vec![travel("lift")], ink, automated: automated("lift") },
            &["lift"],
            format!("{:.0}%", self.noise_value(info, s, "lift") * 100.0),
        );
        let hold = mouse_area(
            button(text("hold").type_size(theme::TEXT_SM).color(theme::text_dim()))
                .padding([2, 8])
                .style(theme::trigger(self.view.lift_held))
                .on_press(Message::NoiseLift(true)),
        )
        .on_release(Message::NoiseLift(false));
        let hold = crate::ui::audio_header::tip(
            hold.into(),
            "lift while held: a high-pass sweeps up like a riser,\nand falls back when let go (the gamepad's left bumper)",
        );
        let width = self.slider(
            s,
            "width",
            Range { heads: vec![travel("width")], ink, automated: automated("width") },
            &["width"],
            format!("{:.0}%", self.noise_value(info, s, "width") * 100.0),
        );
        let own = self.noise_value(info, s, "gate").round().max(0.0) as usize;
        let gate = self.bound_segments(
            self.inst_axes(s.ch, &["gate"]),
            None,
            move |driven, pick| {
                let options = GATES.iter().enumerate().map(|(i, m)| ((*m).to_string(), i == driven.unwrap_or(own), Some(pick(i)))).collect();
                let marks: Vec<controls::Mark> = (0..GATES.len())
                    .map(|i| match driven {
                        Some(d) if d == i => controls::Mark::Driven,
                        Some(_) if i == own => controls::Mark::Own,
                        _ => controls::Mark::None,
                    })
                    .collect();
                controls::group_marked(options, [2.0, 8.0], &marks)
            },
            move |i| Message::Choice("gate", i as f32),
        );
        let gate = crate::ui::audio_header::tip(
            gate,
            "free: sounds whenever the level is up\nnotes: played notes open it, their pitch\nsets the focus band's centre",
        );
        let open = self.view.popup == Some(Popup::NoiseKey(s.ch));
        let (src, note) = (self.studio.param_of(s.track, "source").unwrap_or(0.0), self.studio.param_of(s.track, "note").unwrap_or(-1.0));
        let said = self.studio.duck_source_text(src, note);
        let quiet = said == "none" || said == "source gone";
        let ch = s.ch;
        let pick = button(controls::with_caret(
            text(said).type_size(theme::TEXT_SM).color(if quiet { theme::text_dim() } else { theme::text() }).wrapping(text::Wrapping::None),
            open,
        ))
        .padding([3, 6])
        .style(theme::trigger(open))
        .on_press(Message::Toggle(Popup::NoiseKey(ch)));
        let pick = crate::ui::audio_header::tip(pick.into(), "pump key: the hits that duck the noise\n(a muted source still ducks, unheard)");
        let menu = open.then(|| self.source_menu(ch, src, note, move |to| Message::Mix(MixMsg::NoiseKey(ch, to))));
        let key = row![caption("pump key"), anchored(pick, menu, Align::Start, Message::Dismiss)].spacing(6).align_y(Alignment::Center);
        column![row![lift, hold].spacing(6).align_y(Alignment::Center), row![caption("gate"), gate].spacing(6).align_y(Alignment::Center), width, key]
            .spacing(theme::ITEM_GAP)
            .into()
    }

    /// The lift button held with the mouse (or let go): while the gamepad holds the panel the
    /// pad's value is moved (live); else the parameter is set to 1 in one undo gesture and put
    /// back when let go.
    pub(in crate::app) fn noise_lift(&mut self, on: bool) {
        self.view.lift_held = on;
        let Some(ch) = self.channel_of_track(self.studio.synth) else { return };
        if self.device_set(ch, INST_SLOT, "lift", if on { 1.0 } else { 0.0 }) {
            return;
        }
        if on {
            let was = self.studio.param_of(self.studio.synth, "lift").unwrap_or(0.0);
            let key = self.studio.gesture("lift");
            let r = self.studio.set_param(&key, "lift", 1.0);
            self.report(r);
            self.lift_hold = Some((key, was));
        } else if let Some((key, was)) = self.lift_hold.take() {
            let r = self.studio.set_param(&key, "lift", was);
            self.report(r);
            self.studio.end_gesture();
        }
    }
}
