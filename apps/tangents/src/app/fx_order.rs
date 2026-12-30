//! Effect chains put in another order (the arithmetic is `model::fx_order`, the drag
//! `ui::fx_chain`).
//!
//! An effect row in the inspector is dragged by its header (its grip, left of it, at once; the
//! rest of the header after a few points, so a click still does what it does), or moved one
//! place with alt ↑ / alt ↓ while the pointer is on its header, or with "move up" / "move down"
//! in its header's menu (a right click). One undo step, "fx-move".
//!
//! **Main's two sections** (inserts, heard and recorded into a mixdown, then the mastering
//! preview, heard only; see `soundcraft_mix::mastering`): a drag, a nudge and the menu's "move to
//! …" take an effect from one to the other; a mastering effect (tg-brick) stays in its own.
//!
//! **Everything that names an effect follows it.** An effect is named by its insert slot
//! everywhere (the session's automation lanes, the matrix's targets, the gamepad panels, the
//! folded and hotspot rows, the open row, the tuner, the plugin windows), so a move changes the
//! slots in one place and makes the rest follow:
//! - the engine's `mix.insert_order` moves the inserts and their lanes in one command;
//! - the matrix's targets on them follow in the same undo step (an undo brings the matrix
//!   back with the session, through the canvas marks);
//! - what is kept outside the undo history follows whenever the chain is seen in another
//!   order, a move or its undo or redo alike ([`Tangents::follow_moved_inserts`], from `sync`):
//!   the view's settings, and the player's instances, which move with their inserts and keep
//!   their state (a reverb's tail rings on, a hosted plugin keeps its window).

use super::Tangents;
use crate::model::fx_order;
use crate::model::mix::Channel;
use soundcraft_engine::model::{INSERT_SLOTS, Session, TrackId};
use std::sync::Arc;

impl Tangents {
    /// Moves `ch`'s effect at place `from` of the chain shown to place `to`: one undo step.
    pub(super) fn move_fx(&mut self, ch: Channel, from: usize, to: usize) {
        if ch == Channel::Main {
            // Into the section of the effect whose place it takes.
            return self.place_fx(from, to, to >= self.studio.main_inserts());
        }
        self.move_in_chain(ch, self.shows_chain_b(ch), from, to);
    }

    /// Moves the effect at place `from` of `ch`'s chain b (`b`) or its other to place `to` of it:
    /// one undo step.
    fn move_in_chain(&mut self, ch: Channel, b: bool, from: usize, to: usize) {
        let Some(t) = self.studio.channel_track(ch) else { return };
        let slots: Vec<usize> = self.studio.chain(ch, b).iter().map(|f| f.slot).collect();
        let Some(order) = fx_order::order_for_move(&slots, from, to, INSERT_SLOTS) else { return };
        let moved = fx_order::moved_to(&order);
        let key = self.studio.gesture("fx-move");
        let r = self.studio.merged(&key, "mix.insert_order", &serde_json::json!({"track": t.0, "order": order}));
        let r = r.and_then(|_| self.targets_follow(&key, t, &moved));
        self.studio.end_gesture();
        self.report(r);
        self.apply_matrix();
    }

    /// Within gesture `key`: the matrix's targets on track `t`'s effects follow them.
    fn targets_follow(&mut self, key: &str, t: TrackId, moved: &[usize]) -> crate::studio::Res<()> {
        let mut m = self.projects.meta.matrix.clone();
        if m.follow_inserts(t.0, moved) { self.put_matrix(key, m) } else { Ok(()) }
    }

    /// Moves main's effect at chain place `from` to place `to`, in its mastering preview
    /// (`mastering`) or its inserts: one undo step. A mastering effect does not go to the inserts.
    pub(super) fn place_fx(&mut self, from: usize, to: usize, mastering: bool) {
        let chain = self.studio.effects(Channel::Main);
        let (Some(fx), Some(t)) = (chain.get(from), self.studio.main_track()) else { return };
        if !mastering && soundcraft_mix::mastering::always(&fx.plugin) {
            return;
        }
        // The inserts there are without it, then with it.
        let others = self.studio.main_inserts() - usize::from(from < self.studio.main_inserts());
        let to = if mastering { to.max(others) } else { to.min(others) }.min(chain.len() - 1);
        let key = self.studio.gesture("fx-move");
        let r = self.studio.place_main_effect(&key, from, to, others + usize::from(!mastering));
        let r = r.and_then(|moved| moved.map_or(Ok(()), |m| self.targets_follow(&key, t, &m)));
        self.studio.end_gesture();
        self.report(r);
        self.apply_matrix();
    }

    /// Main's effect in `slot` into its mastering preview (as its first), or its inserts (as the
    /// last).
    pub(super) fn section_fx(&mut self, slot: usize, mastering: bool) {
        let Some(at) = self.studio.effects(Channel::Main).iter().position(|f| f.slot == slot) else { return };
        let inserts = self.studio.main_inserts();
        self.place_fx(at, if mastering { inserts.saturating_sub(1) } else { inserts }, mastering);
    }

    /// Adds `plugin` to `ch` (on main to its mastering preview when `second`, on a drum track to its
    /// chain b), then `more`
    /// with its slot, as one undo step; returns the slot. What names the effects after it follows
    /// them.
    pub(super) fn add_fx(
        &mut self,
        ch: Channel,
        plugin: &str,
        second: bool,
        more: impl FnOnce(&mut crate::studio::Studio, &str, usize) -> crate::studio::Res<()>,
    ) -> crate::studio::Res<usize> {
        // (The chains as they are, to tell where they go.)
        self.follow_moved_inserts();
        let key = self.studio.gesture("fx-add");
        let r = self.studio.add_effect_in(&key, ch, plugin, second).and_then(|(slot, moved)| {
            if let (Some(moved), Some(t)) = (moved, self.studio.channel_track(ch)) {
                self.targets_follow(&key, t, &moved)?;
            }
            more(&mut self.studio, &key, slot).map(|()| slot)
        });
        self.studio.end_gesture();
        self.follow_moved_inserts();
        r
    }

    /// `ch`'s effect in `slot` one place up (`up`) or down the chain, if it can go.
    pub(super) fn nudge_fx(&mut self, ch: Channel, slot: usize, up: bool) {
        let b = self.studio.on_chain_b(ch, slot);
        let chain = self.studio.chain(ch, b);
        let Some(at) = chain.iter().position(|f| f.slot == slot) else { return };
        if ch == Channel::Main && at == if up { self.studio.main_inserts() } else { self.studio.main_inserts().wrapping_sub(1) } {
            // Over the line between the sections.
            return self.section_fx(slot, !up);
        }
        let to = if up { at.checked_sub(1) } else { Some(at + 1).filter(|n| *n < chain.len()) };
        if let Some(to) = to {
            if ch == Channel::Main {
                return self.move_fx(ch, at, to);
            }
            self.move_in_chain(ch, b, at, to);
        }
    }

    /// After the document changed: every track whose effects are now in another order (a move,
    /// its undo or redo, a step of the history) has what names them outside the session follow
    /// (see the module notes). Call before the session goes to the player.
    pub(super) fn follow_moved_inserts(&mut self) {
        let now = self.studio.engine.session_arc();
        let Some(was) = self.fx_seen.replace(Arc::clone(&now)) else { return };
        if Arc::ptr_eq(&was, &now) {
            return;
        }
        for (t, to) in moved_chains(&was, &now) {
            self.player.move_inserts(t, &to);
            self.follow_view(t, &to);
        }
    }

    /// The view's settings on track `t`'s effects follow them (`to[old slot]`: new).
    fn follow_view(&mut self, t: TrackId, to: &[usize]) {
        let at = |slot: usize| to.get(slot).copied().unwrap_or(slot);
        if self.studio.channel_track(self.tab()) == Some(t) {
            self.view.fx_open = self.view.fx_open.iter().map(|s| at(*s)).collect();
        }
        let tracks: Vec<Option<TrackId>> = self.view.tuners.iter().map(|(ch, _)| self.studio.channel_track(*ch)).collect();
        for ((_, slot), track) in self.view.tuners.iter_mut().zip(tracks) {
            if track == Some(t) {
                *slot = at(*slot);
            }
        }
        for (track, slot) in &mut self.pending_states {
            if *track == t {
                *slot = at(*slot);
            }
        }
        let folded = self.projects.meta.folded.iter().map(|k| fold_key_moved(k, t, to)).collect();
        self.projects.set_folded(folded);
        let pads = self
            .projects
            .meta
            .pad_devices
            .iter()
            .cloned()
            .map(|mut d| {
                if d.track == t.0
                    && let Some(n) = to.get(usize::from(d.slot)).and_then(|n| u8::try_from(*n).ok())
                {
                    d.slot = n;
                }
                d
            })
            .collect();
        self.projects.set_pad_devices(pads);
        let chan = self.track_chan_key(t);
        self.projects.edit_rows(|hot, rows, hot_rows| {
            for k in hot.iter_mut() {
                *k = row_key_moved(k, &chan, to);
            }
            *rows = rows.iter().map(|k| row_key_moved(k, &chan, to)).collect();
            *hot_rows = hot_rows.iter().map(|k| row_key_moved(k, &chan, to)).collect();
        });
    }

    /// Track `t`'s channel key (see `chan_key`): main's and the auxes' by name.
    fn track_chan_key(&self, t: TrackId) -> String {
        if self.studio.main_track() == Some(t) {
            return self.chan_key(Channel::Main);
        }
        match (0..crate::mixer::AUX.len()).find(|n| self.studio.aux_track(*n) == Some(t)) {
            Some(n) => self.chan_key(Channel::Aux(n)),
            None => format!("t{}", t.0),
        }
    }
}

/// The tracks of `now` whose inserts are `was`'s in another order, and where each old slot went.
pub fn moved_chains(was: &Session, now: &Session) -> Vec<(TrackId, Vec<usize>)> {
    now.tracks
        .iter()
        .filter_map(|t| {
            let old = was.track(t.id)?;
            fx_order::permutation(&old.mixer.inserts, &t.mixer.inserts, soundcraft_mix::mastering::same).map(|to| (t.id, to))
        })
        .collect()
}

/// A folded set's key (`track:slot`, see `mixer::fold_key`) after track `t`'s move.
fn fold_key_moved(k: &str, t: TrackId, to: &[usize]) -> String {
    match k.split_once(':') {
        Some((track, slot)) if track == t.0.to_string() => {
            slot.parse::<usize>().ok().and_then(|s| to.get(s)).map_or_else(|| k.to_string(), |n| super::mixer::fold_key(t, *n))
        }
        _ => k.to_string(),
    }
}

/// A row key (`<chan>:fx.<slot>.<plugin>`, see `hotspots::row_key`) after the move of channel
/// `chan`'s effects.
fn row_key_moved(k: &str, chan: &str, to: &[usize]) -> String {
    let Some(rest) = k.strip_prefix(chan).and_then(|r| r.strip_prefix(":fx.")) else { return k.to_string() };
    let Some((slot, plugin)) = rest.split_once('.') else { return k.to_string() };
    match slot.parse::<usize>().ok().and_then(|s| to.get(s)) {
        Some(n) => format!("{chan}:fx.{n}.{plugin}"),
        None => k.to_string(),
    }
}

#[cfg(test)]
mod tests;
