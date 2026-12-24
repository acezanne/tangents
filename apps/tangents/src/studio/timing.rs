//! Manual micro-timing in the session (see `soundcraft_mix::timing`): each note's or hit's own
//! offset in ms, kept in the session's edit values under its clip, channel, written start and
//! pitch, so it saves, undoes, bounces and plays with its note. Moves carry it along (an edit
//! here, a drum hit's move), a delete takes it away.
//!
//! What every note's timing is as it plays (the automatic offsets, swing and autotouch, and the
//! manual one that overrides them) is read here too, for the editors' marks: from the mix's own
//! [`soundcraft_mix::timing::place`], so what is drawn is what is heard.

use super::{Layer, Res, Studio};
use crate::model::notes::NoteKey;
use serde_json::json;
use soundcraft_engine::model::{ClipContent, ClipId, TrackId};
use soundcraft_mix::timing;
use std::collections::HashMap;

/// A note as its manual offset knows it: channel, start (clip ticks, as written), pitch.
pub type NudgeId = (u8, i64, u8);

/// A note's timing as it plays, for the marks: where it is written (clip ticks), its pitch and
/// layer (channel), the automatic offset (ms; 0: none), the manual one as it sounds (clamped, a
/// time warp's added; it overrides the automatic one).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct NoteTiming {
    pub key: NoteKey,
    pub channel: u8,
    pub auto_ms: f32,
    pub manual_ms: Option<f32>,
}

impl NoteTiming {
    /// The offset it sounds with (ms).
    pub fn ms(&self) -> f32 {
        self.manual_ms.unwrap_or(self.auto_ms)
    }
}

impl Studio {
    /// The manual offsets kept for `clip`'s notes (ms).
    pub fn nudges_of(&self, clip: ClipId) -> HashMap<NudgeId, f64> {
        let pre = format!("{}{}.", timing::PREFIX, clip.0);
        let values = &self.engine.session().edit.values;
        let mut out = HashMap::new();
        for (k, v) in values.range::<str, _>((std::ops::Bound::Included(pre.as_str()), std::ops::Bound::Unbounded)) {
            let Some(rest) = k.strip_prefix(&pre) else { break };
            let mut it = rest.split('.');
            let (Some(ch), Some(start), Some(pitch)) = (it.next(), it.next(), it.next()) else { continue };
            let (Ok(ch), Ok(start), Ok(pitch)) = (ch.parse::<u8>(), start.parse::<i64>(), pitch.parse::<u8>()) else { continue };
            if let Some(ms) = timing::kept_ms(*v) {
                out.insert((ch, start, pitch), ms);
            }
        }
        out
    }

    /// Sets (`Some`) or clears (`None`) manual offsets of `clip`'s notes, within gesture `key`.
    pub(crate) fn set_nudges(&mut self, key: &str, clip: ClipId, set: &[(NudgeId, Option<f64>)]) -> Res<()> {
        if set.is_empty() {
            return Ok(());
        }
        let notes: Vec<_> = set.iter().map(|((ch, start, pitch), ms)| json!({"channel": ch, "start": start, "pitch": pitch, "ms": ms})).collect();
        self.merged(key, "midi.nudge", &json!({"clip": clip.0, "notes": notes})).map(drop)
    }

    /// Hand notes `keys` of `clip` (as the roll shows them): their identities as kept.
    fn hand_ids(&self, clip: ClipId, keys: &[NoteKey]) -> Vec<NudgeId> {
        let Ok(backs) = self.backs(clip, keys) else { return Vec::new() };
        let raw = self.raw(clip);
        backs.iter().filter_map(|k| raw.iter().find(|r| r.layer == Layer::Hand && r.key == *k).map(|r| (r.channel, k.start, k.pitch))).collect()
    }

    /// The manual offset of hand note `k` of `clip` (as the roll shows it), if it has one.
    pub fn note_nudge(&self, clip: ClipId, k: &NoteKey) -> Option<f64> {
        let id = *self.hand_ids(clip, &[*k]).first()?;
        self.nudges_of(clip).get(&id).copied()
    }

    /// Gives hand notes `keys` of `clip` manual offset `ms` (none: automatic again).
    pub fn set_note_nudges(&mut self, key: &str, clip: ClipId, keys: &[NoteKey], ms: Option<f64>) -> Res<()> {
        let set: Vec<(NudgeId, Option<f64>)> = self.hand_ids(clip, keys).into_iter().map(|id| (id, ms)).collect();
        self.set_nudges(key, clip, &set)
    }

    /// The manual offset of drum track `t`'s hit `(row, start)`, if it has one.
    pub fn hit_nudge(&self, t: TrackId, hit: (usize, i64)) -> Option<f64> {
        let clip = self.drum_clip_of(t).ok()?;
        self.nudges_of(clip).get(&(0, hit.1, self.drum_map_of(t).note(hit.0))).copied()
    }

    /// Gives drum track `t`'s hits manual offset `ms` (none: automatic again).
    pub fn set_hit_nudges(&mut self, key: &str, t: TrackId, hits: &[(usize, i64)], ms: Option<f64>) -> Res<()> {
        let clip = self.drum_clip_of(t)?;
        let map = self.drum_map_of(t);
        let set: Vec<(NudgeId, Option<f64>)> = hits.iter().map(|h| ((0, h.1, map.note(h.0)), ms)).collect();
        self.set_nudges(key, clip, &set)
    }

    /// An audio track's manual offset (ms), if it has one.
    pub fn track_nudge(&self, t: TrackId) -> Option<f64> {
        self.engine.session().edit.values.get(&timing::track_key(t)).copied().and_then(timing::kept_ms)
    }

    /// Gives audio tracks `tracks` manual offset `ms` (none: automatic again): all their clips.
    pub fn set_track_nudges(&mut self, key: &str, tracks: &[TrackId], ms: Option<f64>) -> Res<()> {
        for t in tracks {
            self.merged(key, "midi.nudge", &json!({"track": t.0, "ms": ms}))?;
        }
        Ok(())
    }

    /// Before notes of `clip` change from `old` to `new` (pairs of identities): what their
    /// offsets become (the old places cleared, the new ones given the old's).
    pub(super) fn carried(&self, clip: ClipId, pairs: &[(NudgeId, NudgeId)]) -> Vec<(NudgeId, Option<f64>)> {
        let have = self.nudges_of(clip);
        let mut set: Vec<(NudgeId, Option<f64>)> = Vec::new();
        for (old, _) in pairs.iter().filter(|(o, n)| o != n && have.contains_key(o)) {
            set.push((*old, None));
        }
        for (old, new) in pairs.iter().filter(|(o, n)| o != n) {
            if let Some(ms) = have.get(old) {
                set.retain(|(id, _)| id != new);
                set.push((*new, Some(*ms)));
            }
        }
        set
    }

    /// The notes of `t`'s clip `clip` that sound away from where they are written, as they play
    /// now (the track's shuffle, its autotouch, the manual offsets), in clip ticks.
    pub fn timings_of(&self, t: TrackId, clip: ClipId) -> Vec<NoteTiming> {
        let s = self.engine.session();
        let Some(track) = s.track(t) else { return Vec::new() };
        let Some(c) = track.clips().iter().find(|c| c.id == clip) else { return Vec::new() };
        let ClipContent::Midi { sequence } = &c.content else { return Vec::new() };
        let piano = track.instrument.as_ref().is_some_and(|i| i.plugin == soundcraft_dsp::plugins::piano::PIANO_ID);
        let touch = self
            .param_of(t, soundcraft_dsp::plugins::piano::AUTOTOUCH)
            .filter(|_| piano)
            .map(|a| f64::from(a) / 100.0)
            .filter(|a| a.is_finite() && *a > 0.0)
            .map(|a| (a, t.0));
        let ctx = timing::Ctx {
            s,
            clip: c,
            notes: &sequence.notes,
            swing: self.groove(t).swing,
            warp: self.groove(t).warp,
            touch,
            floor: i64::MIN,
            until: i64::MAX,
            nudged: timing::has_nudges(s, clip),
        };
        let sr = s.sample_rate.as_f64().max(1.0);
        let ms = |d: i64| (d as f64 / sr * 1000.0) as f32;
        let mut out = Vec::new();
        for (i, n) in sequence.notes.iter().enumerate() {
            if soundcraft_mix::PATTERN_CHANNELS.contains(&n.channel) {
                continue;
            }
            let p = timing::place(&ctx, i, n, |_, _| true);
            if p.timing.offset() == 0 && p.timing.manual.is_none() {
                continue;
            }
            out.push(NoteTiming {
                key: NoteKey { pitch: n.pitch, start: n.start, length: n.length },
                channel: n.channel,
                auto_ms: ms(p.timing.automatic()),
                manual_ms: p.timing.manual.map(|_| ms(p.timing.offset())),
            });
        }
        out
    }
}
