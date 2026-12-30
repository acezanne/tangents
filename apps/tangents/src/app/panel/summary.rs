//! What a folded row says on one line under its header: its parameters, the automated ones first
//! (in the accent, following the playhead), then the ones set away from their default, then the
//! others in their order. Whole ones only: what does not fit the line is left out.
//!
//! Automated: a lane with points that plays, or a matrix row on it.

use super::Tangents;
use super::rows::Scope;
use crate::app::Message;
use crate::app::basics::Path;
use crate::app::hotspots::RowKind;
use crate::app::lane::LaneParams;
use crate::model::drums::{DRUM_SAMPLER, ROWS};
use crate::model::matrix::{Slot, Target, What};
use crate::model::mix::Channel;
use crate::ui::synth_pane::readout;
use crate::ui::theme::{self, Typeset as _};
use iced::widget::{Row, container, text};
use iced::{Element, Length};
use soundcraft_dsp::plugins::basics::{BASICS_INFO, SEND_PREFIX};
use soundcraft_dsp::{ParamInfo, Unit};
use std::collections::BTreeMap;

/// The line's height, and the room between two of its parameters.
pub(super) const LINE_H: f32 = 14.0;
const GAP: f32 = 10.0;
/// More than fit the widest panel.
const MOST: usize = 12;

/// One thing the line says.
#[derive(Clone, Debug, PartialEq)]
pub(in crate::app) struct Said {
    pub words: String,
    pub automated: bool,
}

/// The device a row's controls belong to: its slot, plugin and stored values.
struct Device {
    ch: Channel,
    slot: Slot,
    plugin: String,
    values: BTreeMap<String, f32>,
}

/// Whether row `kind` shows parameter `id` of its device (`pad`: the drum pad chosen).
fn shows(kind: &RowKind, id: &str, pad: &str) -> bool {
    let of = |ids: &[&str]| ids.contains(&id);
    let osc = |id: &str| id.starts_with("osc") || matches!(id, "voice" | "level" | "sub" | "drift");
    let synth_pads = &["cutoff", "resonance", "filter_env_amount", "filter_attack", "glide", "velocity", "filter_type", "filter_slope", "drive"];
    let (piano_pads, mid_pads) = (&["cutoff", "resonance", "gate", "compress"], &["cutoff", "resonance", "chorus", "reverb"]);
    let noise_deck = &["color", "focus", "grain", "drop", "pump", "level"];
    match kind {
        RowKind::SynthPads => of(synth_pads),
        RowKind::Osc => osc(id),
        RowKind::Envs => id == "filter_attack" || !(of(synth_pads) || osc(id)),
        RowKind::PianoPads => of(piano_pads),
        RowKind::Touch => !of(piano_pads),
        RowKind::MidSound => id == "sound",
        RowKind::MidPads => of(mid_pads),
        RowKind::MidShape => id != "sound" && !of(mid_pads),
        RowKind::NoiseDeck => of(noise_deck),
        // (Its key's source and note name a track and a pitch, its seed the instance.)
        RowKind::NoiseUnder => !of(noise_deck) && !of(&["source", "note", "seed"]),
        RowKind::PopStick => id.starts_with("stick_"),
        RowKind::PopPlate => id.starts_with("plate_") || id.starts_with("spring_"),
        RowKind::PopPickup => id.starts_with("mount_") || id.starts_with("pickup_"),
        RowKind::PopPlay => !["stick_", "plate_", "spring_", "mount_", "pickup_"].iter().any(|p| id.starts_with(p)),
        RowKind::DrumLevels => id.strip_suffix("_level").is_some_and(|p| ROWS.contains(&p)),
        RowKind::DrumPad => id.strip_prefix(pad).is_some_and(|r| r.starts_with('_')),
        _ => true,
    }
}

/// Parameter `p` at `v` in a word or two.
fn said(kind: &RowKind, p: &ParamInfo, v: f32) -> String {
    let value = match kind {
        RowKind::PopStick | RowKind::PopPlate | RowKind::PopPlay => super::pop::said(p.id, v),
        // A plain travel reads as a percentage.
        _ if p.unit == Unit::None
            && p.min == 0.0
            && p.max == 1.0
            && !p.id.ends_with("_hp")
            && !p.id.ends_with("_lp")
            && !p.id.ends_with("_attack") =>
        {
            format!("{:.0}%", v * 100.0)
        }
        // (Slow rates: to the hundredth.)
        _ if p.unit == Unit::Hz && v < 10.0 => format!("{v:.2} hz"),
        _ => readout(p, v),
    };
    let name = match kind {
        RowKind::DrumLevels => p.id.trim_end_matches("_level").to_string(),
        RowKind::DrumPad => p.id.split_once('_').map_or(p.id, |x| x.1).to_string(),
        RowKind::MidSound => return value,
        _ => p.name.to_lowercase().trim_start_matches("send ").to_string(),
    };
    format!("{name} {value}")
}

impl Tangents {
    /// Row `kind` of `s`' device, when it has parameters.
    fn row_device(&self, s: &Scope, kind: &RowKind) -> Option<Device> {
        let insert = |ch: Channel, slot: usize| {
            let i = self.studio.insert(ch, slot)?;
            Some(Device {
                ch,
                slot: Slot::Insert { slot: u8::try_from(slot).ok()?, plugin: i.plugin.clone() },
                plugin: i.plugin,
                values: i.params.into_iter().collect(),
            })
        };
        match kind {
            RowKind::Fx(slot, _) => insert(s.ch, *slot),
            RowKind::Aux(n) => insert(Channel::Aux(*n), 0),
            RowKind::Channels | RowKind::Playback => None,
            _ => {
                let i = self.studio.engine.session().track(s.track)?.instrument.as_ref()?;
                Some(Device { ch: s.ch, slot: Slot::Instrument, plugin: i.plugin.clone(), values: i.params.clone().into_iter().collect() })
            }
        }
    }

    /// What `d`'s parameters are automated to at the playhead, by id.
    fn automated_of(&self, s: &Scope, d: &Device) -> BTreeMap<String, f32> {
        let head = self.player.position();
        let mut out: BTreeMap<String, f32> = match &d.slot {
            Slot::Instrument => s.automated.iter().filter_map(|id| Some((id.clone(), self.studio.sounding(s.track, id, head)?))).collect(),
            Slot::Insert { slot, .. } => self.studio.fx_lanes(d.ch, usize::from(*slot), head).into_iter().collect(),
        };
        let Some(track) = self.studio.channel_track(d.ch) else { return out };
        for id in self.matrix_params(track.0, &d.slot) {
            let target = Target { track: track.0, what: What::Param { slot: d.slot.clone(), param: id.clone() } };
            // (Between plays: its own setting, or its lane's.)
            let v = self.moved_target(&target).or_else(|| out.get(&id).copied()).or_else(|| d.values.get(&id).copied());
            if let Some(v) = v.or_else(|| crate::app::matrix::find_param(&d.plugin, &id).map(|p| p.default)) {
                out.insert(id, v);
            }
        }
        out
    }

    /// What folded row `kind` of `s` says, the most important first.
    pub(in crate::app) fn row_summary(&self, s: &Scope, kind: &RowKind) -> Vec<Said> {
        let plain = |words: String| Said { words, automated: false };
        if matches!(kind, RowKind::Playback | RowKind::Channels) {
            return self.audio_words(s.track).map(plain).into_iter().collect();
        }
        let Some(d) = self.row_device(s, kind) else { return Vec::new() };
        let automated = self.automated_of(s, &d);
        let Some(info) = soundcraft_dsp::plugin_info(&d.plugin) else {
            // A plug-in shapes itself in its own window: only what moves it from here.
            let known = soundcraft_engine::cmd::plugin_info(&d.plugin);
            let mut out: Vec<Said> = automated
                .iter()
                .map(|(id, v)| Said {
                    words: known.and_then(|i| i.param(id)).map_or_else(|| id.to_lowercase(), |p| said(kind, p, *v)),
                    automated: true,
                })
                .take(MOST)
                .collect();
            if out.is_empty() {
                out.push(plain("nothing automated".into()));
            }
            return out;
        };
        let pad = ROWS.get(self.view.pad).copied().unwrap_or("bd");
        // tg-basics' side shown, as its controls.
        let send = matches!(kind, RowKind::Fx(slot, _) if info.id == BASICS_INFO.id && self.basics_sends(d.ch, *slot) && self.basics_path(d.ch, *slot) == Path::Send);
        let mine = |p: &&ParamInfo| shows(kind, p.id, pad) && (info.id != BASICS_INFO.id || p.id.starts_with(SEND_PREFIX) == send);
        let params: Vec<&'static ParamInfo> =
            LaneParams::Builtin(info).all().into_iter().filter(|p| mine(p) && (info.id != DRUM_SAMPLER || p.id != "kit")).collect();
        let own = |p: &ParamInfo| d.values.get(p.id).copied().unwrap_or(p.default);
        let mut out: Vec<Said> = params.iter().filter_map(|p| Some(Said { words: said(kind, p, *automated.get(p.id)?), automated: true })).collect();
        // Which space tg-space is says more than any of its settings.
        if info.id == soundcraft_dsp::plugins::space::SPACE_INFO.id {
            let number = d.values.get("space").map_or(soundcraft_dsp::plugins::space::ir::DEFAULT_SPACE, |v| v.round().max(0.0) as u32);
            out.push(plain(self.space_label(number).0));
        }
        let changed = |p: &&&'static ParamInfo| (own(p) - p.default).abs() > 1.0e-4 * (p.max - p.min).abs();
        let rest = || params.iter().filter(|p| !automated.contains_key(p.id));
        out.extend(rest().filter(changed).chain(rest().filter(|p| !changed(p))).map(|p| plain(said(kind, p, own(p)))));
        out.truncate(MOST);
        out
    }

    /// Folded row `kind` of `s`' line.
    pub(super) fn summary_line(&self, s: &Scope, kind: &RowKind) -> Element<'_, Message> {
        let mut r = Row::new().spacing(GAP);
        for Said { words, automated } in self.row_summary(s, kind) {
            let ink = if automated { theme::accent() } else { theme::text_dim() };
            r = r.push(container(text(words).type_size(theme::CAPTION).color(ink).wrapping(text::Wrapping::None)).height(LINE_H).center_y(LINE_H));
        }
        // What does not fit goes onto a second line, under the edge.
        container(r.wrap()).width(Length::Fill).height(LINE_H).clip(true).into()
    }
}

#[cfg(test)]
mod tests {
    use super::Said;
    use crate::app::Tangents;
    use crate::app::hotspots::RowKind;
    use crate::model::mix::Channel;

    fn lines(a: &Tangents, slot: usize, plugin: &str) -> Vec<Said> {
        a.row_summary(&a.scope(Channel::Inst(0), false), &RowKind::Fx(slot, plugin.into()))
    }

    #[test]
    fn a_folded_effect_says_what_is_automated_first_then_what_was_changed() {
        let mut a = Tangents::boot(None);
        let ch = Channel::Inst(0);
        let slot = a.studio.add_effect("t", ch, "tg-space").unwrap();
        a.studio.set_fx_param("t", ch, slot, "mix", 55.0).unwrap();
        let said = lines(&a, slot, "tg-space");
        assert!(said.iter().all(|s| !s.automated));
        // (After the space's name.)
        assert_eq!(said[1].words, "mix 55%");
        a.studio.write_fx_point("t", (ch, slot), "width", 0, 140.0, None).unwrap();
        let said = lines(&a, slot, "tg-space");
        assert_eq!(said[0], Said { words: "width 140%".into(), automated: true });
        assert_eq!(said.iter().filter(|s| s.words.starts_with("width")).count(), 1, "once");
        assert!(said[2].words.starts_with("mix"));
    }
}
