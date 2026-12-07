//! Several drum tracks: the default one ("drums", always there, at the bottom of the drum area)
//! and up to three more ("drums 2", "drums 3"...), each an instrument track of its own with one
//! clip, its own drum instrument (and kit), its own hits and row mutes, and its own mixer strip.
//!
//! A drum track is known by its name: the default by [`Studio::base_drums`] (found as "drums"
//! when a project opens), the others as "drums N". They listen to MIDI channels 11, 12, 13 (the
//! default 10), so an audition reaches only its own track. Shown top to bottom, the newest added
//! is on top and the default is last; the mixer and the drum area use that order.
//!
//! Adding and removing are undo steps (the engine's `track.new` and `track.delete`); an undo of
//! a removal brings the track back with its hits. Its row mutes stay in the studio (by track), so
//! they come back too.

use crate::model::drums::{self, ROWS, RowMutes};
use crate::studio::{DRUM_CHANNEL, Res, Studio};
use serde_json::json;
use soundcraft_engine::model::{ClipId, TrackId};

/// The most drum tracks, the default one included.
pub const MAX_DRUM_TRACKS: usize = 4;

/// A drum track and its clip.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DrumTrack {
    pub track: TrackId,
    pub clip: ClipId,
}

/// Whether `name` is an added drum track's ("drums 2"...).
pub fn is_extra_name(name: &str) -> bool {
    name.strip_prefix("drums ").is_some_and(|n| n.parse::<u32>().is_ok_and(|n| n >= 2))
}

/// The rows a drum track shows with "hide unused" on: those with hits, and the muted ones (a
/// mute is a use). Bottom to top. With nothing used, every row (an empty track must still be
/// drawable on).
pub fn shown_rows(hits: &[(usize, i64)], mutes: &RowMutes, hide_unused: bool) -> Vec<usize> {
    let all: Vec<usize> = (0..ROWS.len()).collect();
    if !hide_unused {
        return all;
    }
    let used: Vec<usize> = all.iter().copied().filter(|r| mutes.get(*r).copied().unwrap_or(false) || hits.iter().any(|h| h.0 == *r)).collect();
    if used.is_empty() { all } else { used }
}

impl Studio {
    /// The drum tracks, top to bottom as shown: the added ones newest first, the default last.
    pub fn drum_tracks(&self) -> Vec<DrumTrack> {
        let s = self.engine.session();
        let with_clip = |t: &soundcraft_engine::model::Track| t.clips().first().map(|c| DrumTrack { track: t.id, clip: c.id });
        let mut out: Vec<DrumTrack> = s.tracks.iter().filter(|t| t.instrument.is_some() && is_extra_name(&t.name)).filter_map(with_clip).collect();
        out.reverse();
        out.extend(s.track(self.base_drums).and_then(with_clip));
        out
    }

    pub fn is_drum_track(&self, t: TrackId) -> bool {
        self.drum_tracks().iter().any(|d| d.track == t)
    }

    /// Edits drum track `t` from now on (nothing if it is not one).
    pub fn focus_drums(&mut self, t: TrackId) {
        if let Some(d) = self.drum_tracks().into_iter().find(|d| d.track == t) {
            (self.drums, self.drum_clip) = (d.track, d.clip);
        }
    }

    /// Adds a drum track on top, playing `plugin`, an empty clip as long as the arrangement.
    /// Returns its track.
    pub fn add_drum_track(&mut self, key: &str, plugin: &str) -> Res<TrackId> {
        let all = self.drum_tracks();
        if all.len() >= MAX_DRUM_TRACKS {
            return Err(format!("at most {MAX_DRUM_TRACKS} drum tracks"));
        }
        let names: Vec<String> = all.iter().filter_map(|d| self.engine.session().track(d.track).map(|t| t.name.clone())).collect();
        let n = (2..).find(|n| !names.contains(&format!("drums {n}"))).unwrap_or(2);
        // The first channel after the default's no other drum track listens to.
        let inputs: Vec<String> = all.iter().filter_map(|d| self.engine.session().track(d.track).map(|t| format!("{:?}", t.mixer.input))).collect();
        let channel = (DRUM_CHANNEL + 1..DRUM_CHANNEL + MAX_DRUM_TRACKS as u8)
            .find(|c| !inputs.iter().any(|i| i.contains(&format!("MIDI:{c}:"))))
            .unwrap_or(DRUM_CHANNEL + 1);
        let p = json!({"kind": "instrument", "format": "stereo", "name": format!("drums {n}"), "instrument": plugin});
        let t = self.merged(key, "track.new", &p)?;
        let track = t["tracks"][0].as_u64().ok_or("track.new returned no track")?;
        self.merged(key, "track.input", &json!({"tracks": [track], "input": format!("MIDI:{channel}:*")}))?;
        let end = self.samples_at(self.total_ticks());
        self.merged(key, "midi.new_clip", &json!({"track": track, "start": 0, "length": end}))?;
        Ok(TrackId(track))
    }

    /// Removes an added drum track (never the default). Its row mutes are kept, for an undo.
    pub fn remove_drum_track(&mut self, key: &str, t: TrackId) -> Res<()> {
        if t == self.base_drums || !self.is_drum_track(t) {
            return Err("the default drum track stays".into());
        }
        self.merged(key, "track.delete", &json!({"tracks": [t.0]}))?;
        if self.drums == t {
            self.focus_drums(self.base_drums);
        }
        Ok(())
    }

    /// The MIDI channel (1-based) drum track `t` listens to (an audition's), 10 if unknown.
    pub fn drum_midi_channel(&self, t: TrackId) -> u8 {
        let input = self.engine.session().track(t).map(|t| format!("{:?}", t.mixer.input)).unwrap_or_default();
        input.split("MIDI:").nth(1).and_then(|r| r.split(':').next()).and_then(|c| c.parse().ok()).unwrap_or(DRUM_CHANNEL)
    }

    /// The rows drum track `t` shows (see [`shown_rows`]).
    pub fn shown_rows(&self, t: TrackId, hide_unused: bool) -> Vec<usize> {
        shown_rows(&self.drum_hits_of(t), &self.row_mutes_of(t), hide_unused)
    }

    /// Row mutes of every drum track, by track id, for the tangents file (muted row names).
    pub fn all_row_mutes(&self) -> Vec<(TrackId, Vec<String>)> {
        self.drum_tracks().iter().map(|d| (d.track, drums::names_of(&self.row_mutes_of(d.track)))).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::{MAX_DRUM_TRACKS, is_extra_name, shown_rows};
    use crate::studio::Studio;

    #[test]
    fn names_tell_added_drum_tracks() {
        assert!(is_extra_name("drums 2") && is_extra_name("drums 13"));
        assert!(!is_extra_name("drums") && !is_extra_name("drums 1") && !is_extra_name("synth 2") && !is_extra_name("drums two"));
    }

    #[test]
    fn hide_unused_keeps_rows_with_hits_and_muted_ones() {
        let mut mutes = [false; 14];
        assert_eq!(shown_rows(&[(0, 0), (7, 240)], &mutes, false).len(), 14, "off: every row");
        assert_eq!(shown_rows(&[(0, 0), (7, 240), (7, 480)], &mutes, true), vec![0, 7]);
        mutes[3] = true;
        assert_eq!(shown_rows(&[(0, 0)], &mutes, true), vec![0, 3], "a muted row counts as used");
        assert_eq!(shown_rows(&[], &[false; 14], true).len(), 14, "nothing used: every row");
    }

    #[test]
    fn drum_tracks_stack_newest_on_top_and_the_default_stays() {
        let mut s = Studio::new().unwrap();
        let base = s.base_drums;
        let instruments = s.instruments().len();
        let a = s.action("d", |s, k| s.add_drum_track(k, "drum_synth")).unwrap();
        let b = s.action("d", |s, k| s.add_drum_track(k, "drum_sampler")).unwrap();
        let order: Vec<_> = s.drum_tracks().iter().map(|d| d.track).collect();
        assert_eq!(order, vec![b, a, base], "newest on top, the default last");
        assert_eq!(s.instruments().len(), instruments, "a drum track is not an instrument");
        assert_eq!(s.engine.session().track(b).unwrap().name, "drums 3");
        assert_eq!((s.drum_midi_channel(base), s.drum_midi_channel(a), s.drum_midi_channel(b)), (10, 11, 12), "each its own channel");
        assert!(s.action("rm", |s, k| s.remove_drum_track(k, base)).is_err(), "the default cannot go");
        // Per-track mutes and hits.
        s.focus_drums(a);
        s.action("hit", |s, k| s.set_drum_hit(k, 2, 0, 240, true)).unwrap();
        s.toggle_row_mute(5);
        assert_eq!((s.drum_hits_of(a), s.drum_hits_of(base).len()), (vec![(2, 0)], 4));
        assert!(s.row_mutes_of(a)[5] && !s.row_mutes_of(base)[5]);
        assert_ne!(s.note_mutes().get(a), 0);
        assert_eq!(s.note_mutes().get(base), 0);
        // Removed and back with undo, hits and mutes and all.
        s.action("rm", |s, k| s.remove_drum_track(k, a)).unwrap();
        assert_eq!((s.drum_tracks().len(), s.drums), (2, base), "the edited track falls back to the default");
        s.undo().unwrap();
        assert_eq!(s.drum_tracks().iter().map(|d| d.track).collect::<Vec<_>>(), vec![b, a, base]);
        assert_eq!(s.drum_hits_of(a), vec![(2, 0)]);
        assert!(s.row_mutes_of(a)[5]);
        // At most four.
        s.action("d", |s, k| s.add_drum_track(k, "drum_synth")).unwrap();
        assert_eq!(s.drum_tracks().len(), MAX_DRUM_TRACKS);
        assert!(s.action("d", |s, k| s.add_drum_track(k, "drum_synth")).is_err());
    }
}
