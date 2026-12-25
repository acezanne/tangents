//! tg-duck's source, as the studio keeps it: the insert's `source` parameter holds the track id
//! it listens to (0: none) and `note` the pitch (-1: every note). A drum track's rows are its
//! notes in its kit's map, by name ("drums · bd"); an instrument, piano roll or canvas track
//! ducks on every note it plays. Audio tracks have no notes: they are listed, not offered
//! ("extract to notes first").
//!
//! A drum row is kept as its note, and follows its row when the kit's instrument changes (see
//! [`Studio::follow_duck_rows`]): "drums · bd" stays on bd.
//!
//! A muted source still ducks (its track, or its drum row): muting silences what it plays, not
//! its schedule, so a muted kick can drive the pump unheard. The chooser says so.
//!
//! A new tg-duck listens to the main drum track's kick (none on the main drum track itself). A
//! channel never listens to itself. A source that has gone leaves the insert listening to
//! nothing, and says so ("source gone"); bringing a track over from another project brings its
//! tg-duck's source with it when that came too, else it listens to nothing.

use crate::model::mix::Channel;
use crate::studio::{Res, Studio};
use soundcraft_dsp::plugins::contraption::MANUALLY;
use soundcraft_dsp::plugins::duck::DUCK_INFO;
use soundcraft_engine::model::{TrackId, TrackKind};

/// Whether `plugin` listens to the notes its `source` and `note` name: tg-duck, and the
/// contraptions other tracks' notes can strike.
fn listens(plugin: &str) -> bool {
    plugin == DUCK_INFO.id || crate::mixer::BOTH.contains(&plugin)
}

/// One group of the "ducked by" chooser: a track, and what of it can be listened to.
#[derive(Debug, Clone, PartialEq)]
pub struct SourceGroup {
    pub track: TrackId,
    pub name: String,
    /// A drum track's rows: name and note. Empty for an instrument (every note).
    pub rows: Vec<(&'static str, u8)>,
    /// An audio track: shown, not offered.
    pub audio: bool,
}

/// What `note` means for a source: every note, or this one.
pub fn note_of(note: f32) -> Option<u8> {
    (note >= 0.0).then(|| note.round().clamp(0.0, 127.0) as u8)
}

impl Studio {
    fn track_label(&self, t: TrackId) -> String {
        let s = self.engine.session();
        s.track(t).map_or_else(String::new, |t| if t.kind == TrackKind::Master { "main".into() } else { t.name.to_lowercase() })
    }

    /// What can duck channel `ch`, grouped by track: the drum tracks (top to bottom, by row),
    /// the instruments and piano rolls, then the audio tracks (not offered). Never `ch` itself.
    pub fn duck_sources(&self, ch: Channel) -> Vec<SourceGroup> {
        let own = self.channel_track(ch);
        let mut out = Vec::new();
        for d in self.drum_tracks() {
            let map = self.drum_map_of(d.track);
            let rows = crate::model::drums::ROWS.iter().enumerate().filter(|(r, _)| map.sounds(*r)).map(|(r, name)| (*name, map.note(r))).collect();
            out.push(SourceGroup { track: d.track, name: self.track_label(d.track), rows, audio: false });
        }
        for i in self.instruments().into_iter().chain(self.roll_tracks()) {
            out.push(SourceGroup { track: i.track, name: self.track_label(i.track), rows: Vec::new(), audio: false });
        }
        for a in self.audio_tracks() {
            out.push(SourceGroup { track: a.track, name: self.track_label(a.track), rows: Vec::new(), audio: true });
        }
        out.retain(|g| Some(g.track) != own);
        out
    }

    /// A new tg-duck's source on channel `ch`: the main drum track's kick (none there itself).
    pub fn default_duck_source(&self, ch: Channel) -> Option<(TrackId, u8)> {
        let t = self.base_drums;
        (self.channel_track(ch) != Some(t) && self.engine.session().track(t).is_some()).then(|| (t, self.drum_map_of(t).note(0)))
    }

    /// The chooser's words for a source: "drums · bd", "lead · every note", "none", "source
    /// gone".
    pub fn duck_source_text(&self, source: f32, note: f32) -> String {
        let id = source.round().max(0.0) as u64;
        if id == 0 {
            return "none".into();
        }
        let t = TrackId(id);
        let Some(track) = self.engine.session().track(t) else { return "source gone".into() };
        if !matches!(track.kind, TrackKind::Instrument | TrackKind::Midi) {
            return "source gone".into();
        }
        let name = self.track_label(t);
        match note_of(note) {
            None if self.is_drum_track(t) => format!("{name} · every hit"),
            None => format!("{name} · every note"),
            Some(n) if self.is_drum_track(t) => match self.drum_map_of(t).row_of(n) {
                Some(r) => format!("{name} · {}", crate::model::drums::ROWS[r]),
                None => format!("{name} · note {n}"),
            },
            Some(n) => format!("{name} · {}", crate::model::scales::pitch_name(n)),
        }
    }

    /// In gesture `key`: tg-duck in `slot` of `ch` listens to `source` (track and note; none:
    /// nothing). Its own channel is refused.
    pub fn set_duck_source(&mut self, key: &str, ch: Channel, slot: usize, source: Option<(TrackId, Option<u8>)>) -> Res<()> {
        if source.is_some_and(|(t, _)| Some(t) == self.channel_track(ch)) {
            return Err("a channel cannot duck itself".into());
        }
        let (id, note) = source.map_or((0.0, -1.0), |(t, n)| (t.0 as f32, n.map_or(-1.0, f32::from)));
        self.set_fx_param(key, ch, slot, "source", id)?;
        self.set_fx_param(key, ch, slot, "note", note)
    }

    /// In gesture `key`: the tg-noise on `ch` is keyed by `source` (track and note; none: nothing).
    pub fn set_noise_key(&mut self, key: &str, ch: Channel, source: Option<(TrackId, Option<u8>)>) -> Res<()> {
        let own = self.channel_track(ch).ok_or("no track")?;
        if source.is_some_and(|(t, _)| t == own) {
            return Err("a track cannot key itself".into());
        }
        let (id, note) = source.map_or((0.0, -1.0), |(t, n)| (t.0 as f32, n.map_or(-1.0, f32::from)));
        self.set_param_of(key, own, "source", id)?;
        self.set_param_of(key, own, "note", note)
    }

    /// In gesture `key`: a new tg-duck in `slot` of `ch` listens to the default source.
    pub fn set_duck_defaults(&mut self, key: &str, ch: Channel, slot: usize) -> Res<()> {
        if self.insert(ch, slot).is_some_and(|i| i.plugin == DUCK_INFO.id) {
            let d = self.default_duck_source(ch);
            self.set_duck_source(key, ch, slot, d.map(|(t, n)| (t, Some(n))))?;
        }
        Ok(())
    }

    /// Whether tg-duck in `slot` of `ch` ducks: only the first
    /// [`FED_PER_CHANNEL`](soundcraft_dsp::plugins::duck::FED_PER_CHANNEL) of a channel's that
    /// run (on, not bypassed), in insert order, do; the engine leaves any further one still.
    pub fn duck_fed(&self, ch: Channel, slot: usize) -> bool {
        let Some(track) = self.channel_track(ch).and_then(|t| self.engine.session().track(t)) else { return false };
        let runs = |i: &&soundcraft_engine::model::Insert| i.plugin == DUCK_INFO.id && i.active && !i.bypass;
        let before = track.mixer.inserts.iter().take(slot).flatten().filter(runs).count();
        before < soundcraft_dsp::plugins::duck::FED_PER_CHANNEL
    }

    /// Whether tg-duck in `slot` of `ch` listens to something muted (its track, or its drum
    /// row): it still ducks, unheard (a "ghost kick").
    pub fn duck_source_muted(&self, ch: Channel, slot: usize) -> bool {
        let v = |id: &str| self.fx_param(ch, slot, id).unwrap_or(0.0);
        let id = v("source").round().max(0.0) as u64;
        if id == 0 {
            return false;
        }
        let t = TrackId(id);
        let row = note_of(v("note")).filter(|_| self.is_drum_track(t)).and_then(|n| self.drum_map_of(t).row_of(n));
        self.muted(t) || row.is_some_and(|r| self.row_mutes_of(t).get(r).copied().unwrap_or(false))
    }

    /// In gesture `key`, after drum track `t`'s instrument changed and its notes moved (`moves`:
    /// old note, new): the tg-ducks listening to one of its rows listen to the same row on its
    /// new note, so "bd" stays on bd.
    pub fn follow_duck_rows(&mut self, key: &str, t: TrackId, moves: &[(u8, u8)]) -> Res<()> {
        let mut edits: Vec<(TrackId, usize, f32)> = Vec::new();
        for track in &self.engine.session().tracks {
            for (slot, ins) in track.mixer.inserts.iter().enumerate() {
                let Some(ins) = ins.as_ref().filter(|i| listens(&i.plugin)) else { continue };
                if ins.params.get("source").copied().unwrap_or(0.0).round() as u64 != t.0 {
                    continue;
                }
                let Some(n) = note_of(ins.params.get("note").copied().unwrap_or(-1.0)) else { continue };
                if let Some((_, to)) = moves.iter().find(|(from, _)| *from == n) {
                    edits.push((track.id, slot, f32::from(*to)));
                }
            }
        }
        for (track, slot, v) in edits {
            self.set_track_fx_param(key, track, slot, "note", v)?;
        }
        Ok(())
    }

    /// In gesture `key`, after tracks came over from another project (`pairs`: their id there
    /// and the new one here; `replaced`: mine each new one replaced): the tg-ducks that came
    /// listen to their source's new track (nothing when it did not come), and mine that
    /// listened to a replaced track listen to its replacement.
    pub fn fix_duck_sources(&mut self, key: &str, pairs: &[(u64, TrackId)], replaced: &[(TrackId, TrackId)]) -> Res<()> {
        let mut edits: Vec<(TrackId, usize, f32)> = Vec::new();
        for t in &self.engine.session().tracks {
            let brought = pairs.iter().any(|p| p.1 == t.id);
            for (slot, ins) in t.mixer.inserts.iter().enumerate() {
                let Some(ins) = ins.as_ref().filter(|i| listens(&i.plugin)) else { continue };
                let id = ins.params.get("source").copied().unwrap_or(0.0).round().max(0.0) as u64;
                // (No track, or none but the hand: nobody to follow.)
                if id == 0 || id == MANUALLY as u64 {
                    continue;
                }
                let to = if brought {
                    pairs.iter().find(|p| p.0 == id).map_or(0, |p| p.1.0)
                } else {
                    match replaced.iter().find(|(old, _)| old.0 == id) {
                        Some((_, new)) => new.0,
                        None => continue,
                    }
                };
                let to = if to == t.id.0 { 0 } else { to };
                if to != id {
                    edits.push((t.id, slot, to as f32));
                }
            }
        }
        for (t, slot, v) in edits {
            self.set_track_fx_param(key, t, slot, "source", v)?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_new_duck_listens_to_the_main_kick_and_never_to_itself() {
        let mut s = Studio::new().unwrap();
        crate::demo::fill(&mut s).unwrap();
        let bass = Channel::Inst(0);
        let slot = s.action("fx", |s, k| s.add_effect(k, bass, DUCK_INFO.id)).unwrap();
        s.action("fx", |s, k| s.set_duck_defaults(k, bass, slot)).unwrap();
        assert_eq!(s.fx_param(bass, slot, "source"), Some(s.base_drums.0 as f32));
        assert_eq!(s.fx_param(bass, slot, "note"), Some(f32::from(s.drum_map().note(0))));
        assert_eq!(s.duck_source_text(s.base_drums.0 as f32, f32::from(s.drum_map().note(0))), "drums · bd");
        // On the drum track itself: none.
        let slot = s.action("fx", |s, k| s.add_effect(k, Channel::Drums, DUCK_INFO.id)).unwrap();
        s.action("fx", |s, k| s.set_duck_defaults(k, Channel::Drums, slot)).unwrap();
        assert_eq!(s.fx_param(Channel::Drums, slot, "source"), Some(0.0));
        assert!(s.action("fx", |s, k| s.set_duck_source(k, Channel::Drums, slot, Some((s.base_drums, None)))).is_err());
        assert!(s.duck_sources(Channel::Drums).iter().all(|g| g.track != s.base_drums));
        assert!(s.duck_sources(bass).iter().any(|g| g.track == s.base_drums && g.rows.first() == Some(&("bd", s.drum_map().note(0)))));
        assert_eq!(s.duck_source_text(0.0, -1.0), "none");
        assert_eq!(s.duck_source_text(999_999.0, -1.0), "source gone");
    }
}
