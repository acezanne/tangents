//! tg-basics in the app: its graph's and pads' input (see `ui::basics`). A tg-basics is every
//! track's first insert in a new project, and in any project every track added from then on gets
//! one (see `Studio::basics_on_new`): instrument, piano roll, drum and audio tracks. A duplicate
//! keeps the copy of its own; tracks brought from another project keep what they had; main has
//! none, nor have the aux returns (adding their tracks to the list in `Studio::new_project` gives
//! them one). It shows open until folded (per track and slot, see
//! `Tangents::default_open`), and once deleted it stays gone.
//!
//! **Its send side.** A channel's first tg-basics holds a second instance that processes only
//! what the channel sends to the auxes (see `soundcraft_mix`'s `send_fx`): its parameters are
//! the insert's own, each under `send.` (`soundcraft_dsp::plugins::basics::send_id`), so the
//! session keeps them, lanes and the matrix reach them and every bound control addresses them,
//! as the channel side's. The header's `channel · send` switch ([`Path`]) chooses which side the
//! same controls show and edit; the send side adds its tap (`send.pre`) and, before the fader,
//! its level (`send.level`). A dot on the hidden side tells it does something.

use super::Tangents;
use super::mixer::MixMsg;
use crate::model::mix::Channel;
use crate::ui::basics::{EqInput, gain_travel};
use crate::ui::xy::XyInput;
use soundcraft_dsp::plugins::basics::{BAND_IDS, BANDS, BASICS_INFO, BELL, CORE, MIN_BANDS, send_id};

/// Which of a tg-basics' instances a control addresses: the channel's own, or the one on its
/// send path. Its parameters differ by their ids only (`send.` before the send side's), so a
/// separate instance per send could come as `send1.`, `send2.` without a change of format.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub enum Path {
    #[default]
    Channel,
    Send,
}

impl Path {
    /// The id of the channel side's parameter `id` on this side.
    pub fn id(self, id: &'static str) -> &'static str {
        match self {
            Path::Channel => id,
            Path::Send => send_id(id).unwrap_or(id),
        }
    }

    /// [`Self::id`] of both of a pad's parameters.
    pub fn ids(self, ids: [&'static str; 2]) -> [&'static str; 2] {
        ids.map(|id| self.id(id))
    }
}

/// How much one wheel step changes a band's width.
const Q_STEP: f32 = 1.12;

impl Tangents {
    pub(super) fn basics_eq(&mut self, ch: Channel, slot: usize, path: Path, input: EqInput) {
        let default = |id: &str| BASICS_INFO.param(id).map_or(0.0, |p| p.default);
        let band = |n: usize| BAND_IDS[n].map(|id| path.id(id));
        let on = |app: &Tangents| (0..BANDS).filter(|n| app.studio.fx_param(ch, slot, band(*n)[0]).unwrap_or(0.0) >= 0.5).count();
        match input {
            EqInput::Band(n, XyInput::Reset) => {
                self.end_pad();
                let ids = band(n);
                let r = self.studio.action("eq band", |s, k| {
                    s.set_fx_param(k, ch, slot, ids[2], default(ids[2]))?;
                    s.set_fx_param(k, ch, slot, ids[3], 0.0)?;
                    s.set_fx_param(k, ch, slot, ids[4], default(ids[4]))
                });
                self.report(r);
            }
            EqInput::Band(n, i) => {
                let ids = band(n);
                let reset = (default(ids[2]), gain_travel(0.0));
                self.pad_input_on(ch, slot, [ids[2], ids[3]], reset, i);
            }
            EqInput::Q(n, steps) => {
                let id = band(n)[4];
                let q = self.studio.fx_param(ch, slot, id).unwrap_or(1.0);
                let to = (q * Q_STEP.powf(steps)).clamp(0.3, 8.0);
                let r = self.studio.action("eq width", |s, k| s.set_fx_param(k, ch, slot, id, to));
                self.report(r);
            }
            EqInput::Add(x, gain) => {
                let Some(n) = (0..BANDS).find(|n| self.studio.fx_param(ch, slot, band(*n)[0]).unwrap_or(0.0) < 0.5) else { return };
                let ids = band(n);
                let r = self.studio.action("eq band", |s, k| {
                    s.set_fx_param(k, ch, slot, ids[0], 1.0)?;
                    s.set_fx_param(k, ch, slot, ids[1], BELL as f32)?;
                    s.set_fx_param(k, ch, slot, ids[2], x)?;
                    s.set_fx_param(k, ch, slot, ids[3], gain)?;
                    s.set_fx_param(k, ch, slot, ids[4], 1.0)
                });
                self.report(r);
            }
            EqInput::Remove(n) => {
                self.end_pad();
                if on(self) <= MIN_BANDS {
                    return;
                }
                let ids = band(n);
                let r = self.studio.action("eq band", |s, k| {
                    s.set_fx_param(k, ch, slot, ids[0], 0.0)?;
                    s.set_fx_param(k, ch, slot, ids[3], 0.0)
                });
                self.report(r);
            }
        }
    }

    /// Every parameter of side `path` of `ch`'s tg-basics in `slot` as it sounds now (the
    /// graph's), by its channel side's id.
    pub(super) fn basics_values(&self, ch: Channel, slot: usize, path: Path) -> Vec<(&'static str, f32)> {
        let head = self.player.position();
        BASICS_INFO
            .params
            .iter()
            .take(CORE)
            .map(|p| {
                let v = self.studio.fx_sounding(ch, slot, path.id(p.id), head).unwrap_or(p.default);
                (p.id, v)
            })
            .collect()
    }

    /// The side of `ch`'s tg-basics in `slot` its panel shows.
    pub(super) fn basics_path(&self, ch: Channel, slot: usize) -> Path {
        if self.view.basics_send.contains(&(ch, slot)) { Path::Send } else { Path::Channel }
    }

    /// Whether `ch`'s tg-basics in `slot` has a send side: the channel's first tg-basics (the one
    /// the mixer runs on the send path).
    pub(super) fn basics_sends(&self, ch: Channel, slot: usize) -> bool {
        self.studio.chain(ch, false).iter().find(|f| f.plugin == BASICS_INFO.id).is_some_and(|f| f.slot == slot)
    }

    /// Whether side `path` of `ch`'s tg-basics in `slot` does anything (for the dot on the side
    /// not shown), as its sound goes: a filter closed, a band on with gain, the compressor,
    /// saturation or modulation in (stored so, or on a lane that plays); and not bypassed. The
    /// send side's tap before the fader counts too.
    pub(super) fn basics_active(&self, ch: Channel, slot: usize, path: Path) -> bool {
        let Some(ins) = self.studio.insert(ch, slot) else { return false };
        let stored = |id: &'static str| ins.params.get(id).copied().unwrap_or_else(|| BASICS_INFO.param(id).map_or(0.0, |p| p.default));
        let lane = |id: &'static str| self.studio.fx_automated(ch, slot, id);
        let moves = |id: &'static str| {
            let id = path.id(id);
            stored(id).abs() > 1e-6 || lane(id)
        };
        let bands = BAND_IDS.iter().any(|ids| (stored(path.id(ids[0])) >= 0.5 || lane(path.id(ids[0]))) && moves(ids[3]));
        let own = bands || ["highpass", "lowpass", "comp_amount", "saturation", "mod_depth"].into_iter().any(moves);
        match path {
            Path::Channel => !ins.bypass && own,
            Path::Send => stored("send.bypass") < 0.5 && (own || stored("send.pre") >= 0.5 || lane("send.pre")),
        }
    }

    /// Shows side `path` of `ch`'s tg-basics in `slot`.
    pub(super) fn show_basics_path(&mut self, ch: Channel, slot: usize, path: Path) {
        let shown = &mut self.view.basics_send;
        shown.retain(|x| *x != (ch, slot));
        if path == Path::Send {
            shown.push((ch, slot));
        }
    }
}

/// The messages a tg-basics' controls send.
pub fn set(ch: Channel, slot: usize, id: &'static str, v: f32) -> super::Message {
    super::Message::Mix(MixMsg::BasicsSet(ch, slot, id, v))
}

impl Tangents {
    /// The screenshot states `basics-send` and `basics-send-dot`: the channel side's highpass in a
    /// little, the send side busy and before the fader at -6 db (its reduction made up); shown
    /// in `basics-send`, else the channel side is, the send side's dot lit. Any other state: nothing.
    pub(crate) fn look_basics_send(&mut self, ch: Channel, slot: usize, state: &str) {
        if !state.starts_with("basics-send") {
            return;
        }
        let show = state == "basics-send";
        let r = self.studio.action("look", |s, k| {
            for (id, v) in [
                ("highpass", 0.12),
                ("send.highpass", 0.42),
                ("send.lowpass", 0.3),
                ("send.b2_gain", 5.0),
                ("send.b2_q", 1.6),
                ("send.b4_gain", -6.0),
                ("send.comp_character", 0.8),
                ("send.comp_amount", 0.7),
                ("send.mod_type", 0.0),
                ("send.mod_depth", 0.65),
                ("send.mod_rate", 0.55),
                ("send.saturation", 0.6),
                ("send.pre", 1.0),
                ("send.level", -6.0),
            ] {
                s.set_fx_param(k, ch, slot, id, v)?;
            }
            Ok(())
        });
        self.report(r);
        if show {
            let _ = self.update(super::Message::Mix(MixMsg::BasicsPath(ch, slot, Path::Send)));
        }
        if let Some(t) = self.studio.channel_track(ch) {
            self.meters.basics_send.insert(t, soundcraft_dsp::BasicsReading { gr_db: 4.0, makeup_db: 2.5 });
            self.meters.frozen = true;
        }
    }
}

#[cfg(test)]
mod tests;
#[cfg(test)]
mod send_tests;
