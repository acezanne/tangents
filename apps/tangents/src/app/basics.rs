//! tg-basics in the app: its graph's and pads' input (see `ui::basics`). A tg-basics is every
//! track's first insert in a new project, and in any project every track added from then on gets
//! one (see `Studio::basics_on_new`): instrument, piano roll, drum and audio tracks. A duplicate
//! keeps the copy of its own; tracks brought from another project keep what they had; main has
//! none, nor have the aux returns (adding their tracks to the list in `Studio::new_project` gives
//! them one). It shows open until folded (per track and slot, see
//! `Tangents::default_open`), and once deleted it stays gone.

use super::Tangents;
use super::mixer::MixMsg;
use crate::model::mix::Channel;
use crate::ui::basics::{EqInput, gain_travel};
use crate::ui::xy::XyInput;
use soundcraft_dsp::plugins::basics::{BAND_IDS, BANDS, BASICS_INFO, BELL, MIN_BANDS};

/// How much one wheel step changes a band's width.
const Q_STEP: f32 = 1.12;

impl Tangents {
    pub(super) fn basics_eq(&mut self, ch: Channel, slot: usize, input: EqInput) {
        let default = |id: &str| BASICS_INFO.param(id).map_or(0.0, |p| p.default);
        let on = |app: &Tangents| (0..BANDS).filter(|n| app.studio.fx_param(ch, slot, BAND_IDS[*n][0]).unwrap_or(0.0) >= 0.5).count();
        match input {
            EqInput::Band(n, XyInput::Reset) => {
                self.end_pad();
                let ids = BAND_IDS[n];
                let r = self.studio.action("eq band", |s, k| {
                    s.set_fx_param(k, ch, slot, ids[2], default(ids[2]))?;
                    s.set_fx_param(k, ch, slot, ids[3], 0.0)?;
                    s.set_fx_param(k, ch, slot, ids[4], default(ids[4]))
                });
                self.report(r);
            }
            EqInput::Band(n, i) => {
                let ids = BAND_IDS[n];
                let reset = (default(ids[2]), gain_travel(0.0));
                self.pad_input_on(ch, slot, [ids[2], ids[3]], reset, i);
            }
            EqInput::Q(n, steps) => {
                let id = BAND_IDS[n][4];
                let q = self.studio.fx_param(ch, slot, id).unwrap_or(1.0);
                let to = (q * Q_STEP.powf(steps)).clamp(0.3, 8.0);
                let r = self.studio.action("eq width", |s, k| s.set_fx_param(k, ch, slot, id, to));
                self.report(r);
            }
            EqInput::Add(x, gain) => {
                let Some(n) = (0..BANDS).find(|n| self.studio.fx_param(ch, slot, BAND_IDS[*n][0]).unwrap_or(0.0) < 0.5) else { return };
                let ids = BAND_IDS[n];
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
                let ids = BAND_IDS[n];
                let r = self.studio.action("eq band", |s, k| {
                    s.set_fx_param(k, ch, slot, ids[0], 0.0)?;
                    s.set_fx_param(k, ch, slot, ids[3], 0.0)
                });
                self.report(r);
            }
        }
    }

    /// Every parameter of `ch`'s tg-basics in `slot` as it sounds now (the graph's).
    pub(super) fn basics_values(&self, ch: Channel, slot: usize) -> Vec<(&'static str, f32)> {
        let head = self.player.position();
        BASICS_INFO
            .params
            .iter()
            .map(|p| {
                let v = self.studio.fx_sounding(ch, slot, p.id, head).unwrap_or(p.default);
                (p.id, v)
            })
            .collect()
    }
}

/// The messages a tg-basics' controls send.
pub fn set(ch: Channel, slot: usize, id: &'static str, v: f32) -> super::Message {
    super::Message::Mix(MixMsg::BasicsSet(ch, slot, id, v))
}

#[cfg(test)]
mod tests;
