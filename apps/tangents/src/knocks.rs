//! Knocks looped: the tracks whose notes are a contraption's kept knocks (tg-plate's, tg-workshop's;
//! see `soundcraft_dsp::plugins::contraption::KNOCKS`).
//!
//! What the mouse knocks on a contraption is kept in the events lane, and a loop of it becomes a piano
//! roll instrument that is silent itself (its sound off): its notes strike the very device that was
//! knocked, as it is set while they play, whether it is an instrument or an effect, on a track, an aux or
//! main. The device names the tracks, up to four ([`KNOCKS`]'s parameters hold their ids, 0: none), so
//! several loops play on it at once.
//!
//! The knocks track's mute and stop silence them; what the device's own track does (its mute, its
//! solo, its fader) goes for their sound. A copy of a knocks track strikes the same device, a copy of
//! the device is struck by the same knocks. A knocks track that is gone leaves its place free.

use crate::studio::{Res, Studio};
use soundcraft_dsp::plugins::contraption::KNOCKS;
use soundcraft_engine::model::{Insert, TrackId};

/// A device: its track and its insert slot (none: the track's instrument).
pub type Device = (TrackId, Option<usize>);

impl Studio {
    fn device(&self, (t, slot): Device) -> Option<&Insert> {
        let t = self.engine.session().track(t)?;
        let ins = match slot {
            Some(slot) => t.mixer.inserts.get(slot)?.as_ref(),
            None => t.instrument.as_ref(),
        };
        ins.filter(|i| crate::mixer::BOTH.contains(&i.plugin.as_str()))
    }

    /// Every contraption of the session.
    fn contraptions(&self) -> Vec<Device> {
        let slots = |t: &soundcraft_engine::model::Track| {
            std::iter::once(None).chain((0..t.mixer.inserts.len()).map(Some)).map(|s| (t.id, s)).collect::<Vec<_>>()
        };
        self.engine.session().tracks.iter().flat_map(slots).filter(|d| self.device(*d).is_some()).collect()
    }

    /// The track ids `d`'s knocks parameters hold, 0 for none (every one none for any other device).
    fn knock_ids(&self, d: Device) -> [u64; KNOCKS.len()] {
        let ins = self.device(d);
        KNOCKS.map(|id| ins.and_then(|i| i.params.get(id)).map_or(0, |v| v.round().max(0.0) as u64))
    }

    /// The tracks whose knocks strike device `d`, those that are there.
    pub fn knock_tracks(&self, d: Device) -> Vec<TrackId> {
        self.knock_ids(d).into_iter().map(TrackId).filter(|t| t.0 != 0 && self.engine.session().track(*t).is_some()).collect()
    }

    /// The devices the knocks on track `t` strike.
    pub fn knocked_by(&self, t: TrackId) -> Vec<Device> {
        self.contraptions().into_iter().filter(|d| self.knock_ids(*d).contains(&t.0)).collect()
    }

    fn set_knocks(&mut self, key: &str, (t, slot): Device, k: usize, to: TrackId) -> Res<()> {
        match slot {
            Some(slot) => self.set_track_fx_param(key, t, slot, KNOCKS[k], to.0 as f32),
            None => self.set_param_of(key, t, KNOCKS[k], to.0 as f32),
        }
    }

    /// In gesture `key`: the notes of track `t` are knocks on device `d` from now on.
    pub fn add_knock_track(&mut self, key: &str, d: Device, t: TrackId) -> Res<()> {
        let ids = self.knock_ids(d);
        if ids.contains(&t.0) {
            return Ok(());
        }
        let gone = |id: &u64| *id == 0 || self.engine.session().track(TrackId(*id)).is_none();
        let k = ids.iter().position(gone).ok_or_else(|| format!("{} tracks of knocks strike it already: replace one", KNOCKS.len()))?;
        self.set_knocks(key, d, k, t)
    }

    /// In gesture `key`: the notes of `copy` strike what those of `t`, copied, do (where there is room).
    pub fn copy_knocks(&mut self, key: &str, t: TrackId, copy: TrackId) -> Res<()> {
        for d in self.knocked_by(t) {
            if self.knock_tracks(d).len() < KNOCKS.len() {
                self.add_knock_track(key, d, copy)?;
            }
        }
        Ok(())
    }

    /// In gesture `key`, after tracks came over from another project: as `Studio::fix_duck_sources`, for the
    /// devices' knocks tracks.
    pub fn fix_knock_tracks(&mut self, key: &str, pairs: &[(u64, TrackId)], replaced: &[(TrackId, TrackId)]) -> Res<()> {
        for d in self.contraptions() {
            let brought = pairs.iter().any(|p| p.1 == d.0);
            for (k, id) in self.knock_ids(d).into_iter().enumerate().filter(|(_, id)| *id != 0) {
                let to = if brought {
                    pairs.iter().find(|p| p.0 == id).map_or(TrackId(0), |p| p.1)
                } else {
                    replaced.iter().find(|(old, _)| old.0 == id).map_or(TrackId(id), |(_, new)| *new)
                };
                if to.0 != id {
                    self.set_knocks(key, d, k, to)?;
                }
            }
        }
        Ok(())
    }
}
