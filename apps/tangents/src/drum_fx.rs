//! A drum track's two effect chains, a and b, on the engine (how they sound, and what is stored:
//! `soundcraft_mix::drum_chains`; the panel's switch and the rows' marks: `app::drum_fx`).
//!
//! Every row of the kit goes through one of the two, a unless set to b. The two share the
//! track's insert slots (ten effects in all): an effect's slot names it whichever chain it is on,
//! so its lanes, its matrix targets, its controllers and its window are bound as on any track.
//! A chain is its effects in slot order.

use crate::mixer::Fx;
use crate::model::drums::ROWS;
use crate::model::fx_order;
use crate::model::mix::Channel;
use crate::studio::{Res, Studio};
use serde_json::json;
use soundcraft_engine::model::{INSERT_SLOTS, TrackId};
use soundcraft_mix::drum_chains;

/// Whether `row` is one of the rows `set` (bit n: row n).
pub fn has(set: u16, row: usize) -> bool {
    row < ROWS.len() && set & (1 << row) != 0
}

/// The names of the rows `set`, bottom to top.
pub fn names(set: u16) -> Vec<&'static str> {
    ROWS.iter().enumerate().filter(|(row, _)| has(set, *row)).map(|(_, name)| *name).collect()
}

impl Studio {
    /// Whether track `t` has a chain b: a drum track on one of tangents' own drum devices (a
    /// plug-in's rows cannot be told apart from outside, so all of them go through a).
    pub fn has_chain_b(&self, t: TrackId) -> bool {
        self.is_drum_track(t) && self.instrument(t).is_some_and(|p| drum_chains::splits(&p))
    }

    /// The rows of drum track `t` set to chain b (bit n: row n), kept while a plug-in plays.
    pub fn rows_b(&self, t: TrackId) -> u16 {
        drum_chains::rows_set(self.engine.session(), t)
    }

    /// Within gesture `key`: the rows of drum track `t` on chain b become `rows`.
    pub fn set_rows_b(&mut self, key: &str, t: TrackId, rows: u16) -> Res<()> {
        let list: Vec<usize> = (0..ROWS.len()).filter(|r| has(rows, *r)).collect();
        self.merged(key, "mix.chain_b_rows", &json!({"track": t.0, "rows": list})).map(drop)
    }

    /// The effects of `ch`'s chain b (`b`), or the others: chain a's, any other track's own.
    pub fn chain(&self, ch: Channel, b: bool) -> Vec<Fx> {
        self.effects(ch).into_iter().filter(|f| f.b == b).collect()
    }

    /// Whether the effect in `slot` of `ch` is on chain b.
    pub fn on_chain_b(&self, ch: Channel, slot: usize) -> bool {
        let Some(t) = self.channel_track(ch).and_then(|t| self.engine.session().track(t)) else { return false };
        t.mixer.inserts.get(slot).and_then(Option::as_ref).is_some_and(|i| drum_chains::on_b(t, i))
    }

    /// Within gesture `key`: the effect just added in `slot` of `ch`, a track with a chain b, goes
    /// to the end of its chain (it went to the first free slot, which may be before others of its
    /// own). Its slot then, and where each old slot went (None: none moved).
    pub(crate) fn place_at_chain_end(&mut self, key: &str, ch: Channel, slot: usize) -> Res<(usize, Option<Vec<usize>>)> {
        let slots: Vec<usize> = self.chain(ch, self.on_chain_b(ch, slot)).iter().map(|f| f.slot).collect();
        let Some(from) = slots.iter().position(|s| *s == slot) else { return Ok((slot, None)) };
        let last = slots.len() - 1;
        let Some(order) = fx_order::order_for_move(&slots, from, last, INSERT_SLOTS) else { return Ok((slot, None)) };
        let t = self.track_for_edit(key, ch)?;
        self.merged(key, "mix.insert_order", &json!({"track": t.0, "order": order}))?;
        Ok((slots[last], Some(fx_order::moved_to(&order))))
    }
}
