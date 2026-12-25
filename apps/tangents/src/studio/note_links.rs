//! The notes of the tracks that can have linked copies (see `model::note_link`): the drum tracks
//! and the piano roll tracks that play the arrangement (one playing a part of its own is left
//! out). Read as the model wants them, and written without an undo step of their own: what an
//! edit changes in the other copies belongs to that edit.

use super::{Layer, MARK_PREFIX, Studio};
use crate::model::note_link::{Change, Note, Score, Track};
use crate::model::notes::NoteKey;
use soundcraft_engine::model::{ClipContent, ClipId, TrackId};
use soundcraft_mix::timing;

/// A timeline lane's parameter and its points over a span (0 its start … 1 its end, values).
pub type LaneSpan = (soundcraft_engine::model::AutoParam, Vec<(f64, f32)>);

impl Studio {
    /// The clip of track `t`, if its notes can be linked.
    fn link_clip(&self, t: u64) -> Option<ClipId> {
        let own: Vec<ClipId> = self.part_clips().into_iter().map(|(c, _)| c).collect();
        let drums = self.drum_tracks().into_iter().map(|d| (d.track, d.clip));
        let rolls = self.roll_tracks().into_iter().map(|r| (r.track, r.clip)).filter(|r| !own.contains(&r.1));
        drums.chain(rolls).find(|x| x.0.0 == t).map(|x| x.1)
    }

    /// Every such track's hand-placed notes (a drum hit's lane is its row).
    pub fn link_score(&self) -> Score {
        let own: Vec<ClipId> = self.part_clips().into_iter().map(|(c, _)| c).collect();
        let mut tracks = std::collections::BTreeMap::new();
        for d in self.drum_tracks() {
            let map = self.drum_map_of(d.track);
            let lane = |p: u8| map.row_of(p).and_then(|r| u8::try_from(r).ok());
            let top = u8::try_from(crate::model::drums::ROWS.len()).unwrap_or(14) - 1;
            tracks.insert(d.track.0, Track { top, notes: self.link_notes(d.clip, lane) });
        }
        for r in self.roll_tracks().into_iter().filter(|r| !own.contains(&r.clip)) {
            tracks.insert(r.track.0, Track { top: 127, notes: self.link_notes(r.clip, Some) });
        }
        Score { total: self.total_ticks(), bar: self.ticks_per_bar(), tracks }
    }

    fn link_notes(&self, clip: ClipId, lane: impl Fn(u8) -> Option<u8>) -> Vec<Note> {
        let hand = self.raw(clip).into_iter().filter(|r| r.layer == Layer::Hand);
        hand.filter_map(|r| Some(Note { lane: lane(r.key.pitch)?, start: r.key.start, len: r.key.length, vel: r.velocity, var: r.release })).collect()
    }

    /// Makes `changes` in the document as it is, no undo step of their own. A note's manual
    /// timing goes with it.
    pub fn write_links(&mut self, changes: &[Change]) {
        let map: Vec<(&Change, ClipId, Option<TrackId>)> =
            changes.iter().filter_map(|c| Some((c, self.link_clip(c.track)?, Some(TrackId(c.track)).filter(|t| self.is_drum_track(*t))))).collect();
        let pitch = |t: Option<TrackId>, n: &Note| t.map_or(n.lane, |t| self.drum_map_of(t).note(usize::from(n.lane)));
        let map: Vec<_> = map.into_iter().map(|(c, clip, t)| (clip, c.from.map(|n| (pitch(t, &n), n)), c.to.map(|n| (pitch(t, &n), n)))).collect();
        if map.is_empty() {
            return;
        }
        let s = self.engine.session_mut();
        // The offsets of all that move first, so none lands on one that is still to move.
        let mut nudges = Vec::new();
        for (clip, from, to) in &map {
            let Some((p, n)) = from else { continue };
            if let Some(ms) = s.edit.values.remove(&timing::note_key(*clip, 0, n.start, *p))
                && let Some((p, n)) = to
            {
                nudges.push((timing::note_key(*clip, 0, n.start, *p), ms));
            }
        }
        s.edit.values.extend(nudges);
        for (clip, from, to) in map {
            let Some(ClipContent::Midi { sequence }) = s.find_clip_mut(clip).map(|c| &mut c.content) else { continue };
            let at = from.and_then(|(p, n)| {
                sequence.notes.iter().position(|x| {
                    Layer::of(x.channel) == Layer::Hand
                        && (x.pitch, x.start, x.length, x.velocity, x.release_velocity) == (p, n.start, n.len, n.vel, n.var)
                })
            });
            match (at, to) {
                (Some(i), Some((p, n))) => {
                    let x = &mut sequence.notes[i];
                    (x.pitch, x.start, x.length, x.velocity, x.release_velocity) = (p, n.start, n.len, n.vel, n.var);
                }
                (Some(i), None) => {
                    sequence.notes.remove(i);
                }
                (None, Some((p, n))) => sequence.notes.push(soundcraft_midi::Note {
                    pitch: p,
                    velocity: n.vel,
                    release_velocity: n.var,
                    channel: 0,
                    start: n.start,
                    length: n.len,
                }),
                (None, None) => {}
            }
            sequence.sort();
        }
    }

    /// The canvas' mark written into the document as it is (see `set_canvas_mark`), as part of
    /// the last undo step. Whether there is an instrument to keep it.
    pub fn mark_quietly(&mut self, mark: u64) -> bool {
        let Some(first) = self.instruments().first().copied() else { return false };
        let s = self.engine.session_mut();
        let Some(t) = s.tracks.iter_mut().find(|t| t.id == first.track) else { return false };
        t.comments = format!("{MARK_PREFIX}{mark}");
        true
    }

    /// Within gesture `key`: `n` back on track `t`.
    pub fn put_link_note(&mut self, key: &str, t: TrackId, n: &Note) -> super::Res<()> {
        if self.is_drum_track(t) {
            return self.add_drum_hits(key, t, &[(usize::from(n.lane), n.start, n.len, n.vel, soundcraft_mix::variation_of(n.var))]);
        }
        let clip = self.link_clip(t.0).ok_or("no such track")?;
        self.add_notes(key, clip, &[(NoteKey { pitch: n.lane, start: n.start, length: n.len }, n.vel)], 0, soundcraft_mix::variation_of(n.var))
    }

    /// Track `t`'s timeline lanes over `a..b` (ticks): each with its points there and its value
    /// at both ends.
    pub fn lane_spans(&self, t: TrackId, a: i64, b: i64) -> Vec<LaneSpan> {
        let Some(tr) = self.engine.session().track(t) else { return Vec::new() };
        let (sa, sb) = (self.samples_at(a), self.samples_at(b));
        let lanes = tr.automation.iter().filter(|l| !l.points.is_empty());
        lanes
            .map(|l| {
                let long = (sb - sa).max(1) as f64;
                let mut points = vec![(0.0, l.value_at(sa, 0.0))];
                points.extend(l.points.iter().filter(|p| p.at > sa && p.at < sb).map(|p| ((p.at - sa) as f64 / long, p.value)));
                points.push((1.0, l.value_at(sb, 0.0)));
                (l.param.clone(), points)
            })
            .collect()
    }

    /// `spans` laid down on track `t`'s lanes of the same parameters from tick `to` on, `len`
    /// long, in place of what is there, without an undo step of its own.
    pub fn lay_lanes_quietly(&mut self, t: TrackId, to: i64, len: i64, spans: &[LaneSpan]) {
        let total = self.total_ticks();
        let end = (to + len).min(total);
        let (sa, sb) = (self.samples_at(to), self.samples_at(end));
        let long = (self.samples_at(to + len) - sa) as f64;
        let there = |l: &soundcraft_engine::model::AutomationLane, p: &soundcraft_engine::model::AutoParam| l.param == *p && !l.points.is_empty();
        if sb <= sa || !self.engine.session().track(t).is_some_and(|tr| tr.automation.iter().any(|l| spans.iter().any(|s| there(l, &s.0)))) {
            return;
        }
        let s = self.engine.session_mut();
        let Some(tr) = s.tracks.iter_mut().find(|x| x.id == t) else { return };
        for (param, points) in spans {
            let Some(l) = tr.automation.iter_mut().find(|l| there(l, param)) else { continue };
            // Outside the span it is heard as before.
            let (before, after) = (l.value_at(sa - 1, 0.0), l.value_at(sb, 0.0));
            l.points.retain(|p| p.at < sa || p.at > sb);
            if sa > 0 {
                l.set_point(sa - 1, before);
            }
            for (at, v) in points.iter().map(|p| (sa + (p.0 * long).round() as i64, p.1)).filter(|p| p.0 < sb) {
                l.set_point(at, v);
            }
            l.set_point(sb, after);
        }
    }
}
