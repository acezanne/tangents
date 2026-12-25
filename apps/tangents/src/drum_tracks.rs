//! Several drum tracks: the default one ("drums", always there, at the bottom of the drum area)
//! and more ("drums 2", "drums 3"..., within the tracks' limit, `studio::MAX_TRACKS`), each an instrument track of its own with one
//! clip, its own drum instrument (and kit), its own hits and row mutes, and its own mixer strip.
//!
//! A drum track is known by its name: the default by [`Studio::base_drums`] (found as "drums"
//! when a project opens), the others as "drums N". One given another name by hand is known by a
//! mark in its comments instead ([`MAIN_MARK`], [`EXTRA_MARK`]; see [`Studio::rename_track`]). An audition reaches only its own track (see
//! [`Studio::audition_channel`]). Shown top to bottom, the newest added
//! is on top and the default is last; the mixer and the drum area use that order.
//!
//! Adding and removing are undo steps (the engine's `track.new` and `track.delete`); an undo of
//! a removal brings the track back with its hits. Its row mutes stay in the studio (by track), so
//! they come back too.

use crate::model::drums::{self, ROWS, RowMutes};
use crate::studio::{DRUM_TRACK, Res, Studio};
use serde_json::json;
use soundcraft_engine::model::{ClipId, Track, TrackId};

/// The comments of a drum track that no longer has a drum track's name: the default one's, an
/// added one's.
pub const MAIN_MARK: &str = "tangents main drums";
pub const EXTRA_MARK: &str = "tangents drums";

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

/// Whether `t` is an added drum track, by its mark or its name.
pub fn is_extra(t: &Track) -> bool {
    t.comments == EXTRA_MARK || (is_extra_name(&t.name) && t.comments != MAIN_MARK)
}

/// The default drum track among a session's `instruments`, by its mark, else its name.
pub fn main_among<'a>(instruments: impl IntoIterator<Item = &'a Track> + Clone) -> Option<&'a Track> {
    let named = |t: &&Track| t.name == DRUM_TRACK && t.comments != EXTRA_MARK;
    instruments.clone().into_iter().find(|t| t.comments == MAIN_MARK).or_else(|| instruments.into_iter().find(named))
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
        let mut out: Vec<DrumTrack> = s.tracks.iter().filter(|t| t.instrument.is_some() && t.id != self.base_drums && is_extra(t)).filter_map(with_clip).collect();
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
        self.room_for_a_track()?;
        let all = self.drum_tracks();
        let names: Vec<String> = all.iter().filter_map(|d| self.engine.session().track(d.track).map(|t| t.name.clone())).collect();
        let n = (2..).find(|n| !names.contains(&format!("drums {n}"))).unwrap_or(2);
        let p = json!({"kind": "instrument", "format": "stereo", "name": format!("drums {n}"), "instrument": plugin});
        let t = self.merged(key, "track.new", &p)?;
        let track = t["tracks"][0].as_u64().ok_or("track.new returned no track")?;
        let end = self.samples_at(self.total_ticks());
        self.merged(key, "midi.new_clip", &json!({"track": track, "start": 0, "length": end}))?;
        self.basics_for_new(key, TrackId(track))?;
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
    use super::{is_extra_name, shown_rows};
    use crate::studio::Studio;
    use serde_json::json;
    use soundcraft_engine::model::TrackId;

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
    fn a_project_from_before_opens_and_grows_to_sixteen_its_old_channels_ignored() {
        use crate::studio::MAX_TRACKS;
        // As projects were saved before: each instrument and drum track with a channel of its
        // own in its input route (1.., 10, 11, 12, 13), the drum tracks at their old most.
        let mut s = Studio::new().unwrap();
        for _ in 0..3 {
            s.action("d", |s, k| s.add_drum_track(k, "drum_synth")).unwrap();
        }
        s.action("i", |s, k| s.add_instrument(k)).unwrap();
        let old: Vec<(u64, String)> = s
            .instruments()
            .iter()
            .enumerate()
            .map(|(i, x)| (x.track.0, format!("MIDI:{}:*", i + 1)))
            .chain(s.drum_tracks().iter().rev().enumerate().map(|(i, d)| (d.track.0, format!("MIDI:{}:*", 10 + i))))
            .collect();
        for (t, input) in &old {
            s.action("route", |s, k| s.merged(k, "track.input", &json!({"tracks": [t], "input": input})).map(drop)).unwrap();
        }
        let dir = crate::tempdir::TempDir::new("tangents-old-channels");
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("old.scraft");
        s.save(&path).unwrap();
        let mut back = Studio::open(&path).unwrap();
        assert_eq!((back.drum_tracks().len(), back.instruments().len()), (4, 2), "opens as it was");
        while back.track_count() < MAX_TRACKS {
            back.action("d", |s, k| s.add_drum_track(k, "drum_sampler")).unwrap();
        }
        let mut all: Vec<_> = back.instruments().iter().map(|x| x.track).collect();
        all.extend(back.drum_tracks().iter().map(|d| d.track));
        let chans: std::collections::BTreeSet<u8> = all.iter().map(|t| back.audition_channel(*t)).collect();
        assert_eq!(chans.len(), MAX_TRACKS, "each track auditioned on its own, whatever its old route");
        // The session keeps the old routes as they were: nothing was rewritten.
        let kept = back.engine.session().track(TrackId(old[0].0)).map(|t| format!("{:?}", t.mixer.input)).unwrap_or_default();
        assert!(kept.contains("MIDI:1:"), "{kept}");
        let _ = std::fs::remove_dir_all(dir);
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
        let chans = [s.audition_channel(base), s.audition_channel(a), s.audition_channel(b)];
        assert!(chans[0] != chans[1] && chans[1] != chans[2] && chans[0] != chans[2], "each reached on its own");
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
        // As many as the tracks' limit leaves room for.
        while s.track_count() < crate::studio::MAX_TRACKS {
            s.action("d", |s, k| s.add_drum_track(k, "drum_synth")).unwrap();
        }
        assert_eq!(s.drum_tracks().len(), crate::studio::MAX_TRACKS - s.instruments().len());
        assert!(s.action("d", |s, k| s.add_drum_track(k, "drum_synth")).is_err());
    }
}
