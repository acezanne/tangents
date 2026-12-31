//! The session's side of "make this the 1" (see `app::the_one`): every hand-drawn note and drum
//! hit of the arrangement's clips, and every automation lane of every track, turned round the
//! arrangement so a place in it becomes its start (`model::rotate` has the arithmetic).
//!
//! Notes keep everything (velocity, release velocity, which carries a hit's variation, and the
//! channel, which is the layer) and their manual timing offsets. A note across the cut is two
//! notes, one each side (struck again at the new start: nothing reaches past the arrangement's
//! end), but one struck a hair before the new start lands on it whole; a drum hit across it is cut at the end. A piano roll part's clip plays its own window
//! and is turned by its start instead (see `app::parts`), so it is left alone here; the rendered
//! and generated layers are the app's to render again.

use super::{Layer, Res, Studio};
use crate::model::rotate;
use serde_json::json;
use soundcraft_engine::model::{AutoParam, ClipContent, ClipId};
use std::collections::{BTreeMap, HashSet};

/// A clip note as kept: its index, pitch, velocity, release velocity, channel, start, length.
type Kept = (usize, u8, u8, u8, u8, i64, i64);

/// The automation commands' name for lane `p` (as `AutoParam::parse` and the instrument lanes
/// read it back).
fn lane_name(p: &AutoParam) -> String {
    let letter = |i: u8| char::from(b'a'.saturating_add(i.min(25)));
    match p {
        AutoParam::Volume => "volume".into(),
        AutoParam::Pan(0) => "pan".into(),
        AutoParam::Pan(i) => format!("pan{}", u16::from(*i) + 1),
        AutoParam::Mute => "mute".into(),
        AutoParam::SendLevel(i) => format!("send_{}_level", letter(*i)),
        AutoParam::SendPan(i) => format!("send_{}_pan", letter(*i)),
        AutoParam::SendMute(i) => format!("send_{}_mute", letter(*i)),
        AutoParam::Plugin { slot, param } => format!("plugin:{slot}:{param}"),
    }
}

impl Studio {
    /// Within gesture `key`: the hand-drawn notes and drum hits of every clip that is the
    /// arrangement's (not a piano roll part's), turned by `off` ticks.
    pub(crate) fn turn_notes(&mut self, key: &str, off: i64) -> Res<()> {
        let len = self.total_ticks();
        let owned: Vec<ClipId> = self.part_clips().into_iter().map(|(c, _)| c).collect();
        let drums: Vec<ClipId> = self.drum_tracks().iter().map(|d| d.clip).collect();
        for clip in self.clips().into_iter().filter(|c| !owned.contains(c)) {
            self.turn_clip(key, clip, off, len, !drums.contains(&clip))?;
        }
        Ok(())
    }

    fn turn_clip(&mut self, key: &str, clip: ClipId, off: i64, len: i64, split: bool) -> Res<()> {
        let Some(ClipContent::Midi { sequence }) = self.engine.session().find_clip(clip).map(|(_, c)| &c.content) else { return Ok(()) };
        let hand: Vec<Kept> = sequence
            .notes
            .iter()
            .enumerate()
            .filter(|(_, n)| Layer::of(n.channel) == Layer::Hand)
            .map(|(i, n)| (i, n.pitch, n.velocity, n.release_velocity, n.channel, n.start, n.length))
            .collect();
        if hand.is_empty() {
            return Ok(());
        }
        let nudges = self.nudges_of(clip);
        // How far before the new start a note was struck for it: a quarter of a sixteenth.
        let early = self.ticks_per_bar() / 64;
        let indices: Vec<usize> = hand.iter().map(|h| h.0).collect();
        self.merged(key, "midi.note_delete", &json!({"clip": clip.0, "indices": indices}))?;
        // The old places' offsets cleared, the new ones given them (the first piece's).
        let mut set: BTreeMap<super::NudgeId, Option<f64>> = BTreeMap::new();
        for &(_, pitch, _, _, ch, start, _) in &hand {
            if nudges.contains_key(&(ch, start, pitch)) {
                set.insert((ch, start, pitch), None);
            }
        }
        for &(_, pitch, velocity, release, ch, start, length) in &hand {
            let pieces =
                if split { rotate::turned_hand(start, length, off, len, early) } else { rotate::turned_note(start, length, off, len, false) };
            for (k, (s, l)) in pieces.into_iter().enumerate() {
                let p = json!({
                    "clip": clip.0, "pitch": pitch, "start_ticks": s, "length_ticks": l.max(1),
                    "velocity": velocity, "channel": ch, "release_velocity": release,
                });
                self.merged(key, "midi.note_add", &p)?;
                if k == 0
                    && let Some(ms) = nudges.get(&(ch, start, pitch))
                {
                    set.insert((ch, s, pitch), Some(*ms));
                }
            }
        }
        let set: Vec<(super::NudgeId, Option<f64>)> = set.into_iter().collect();
        self.set_nudges(key, clip, &set)
    }

    /// Within gesture `key`: every automation lane of every track (instrument parameters, the
    /// variance's, the mixer's and the effects') turned by `off` ticks, the same value at every
    /// sample of the turned arrangement. Each lane is written over in place (its new points,
    /// then the old ones that are not among them taken away), so it stays the lane it was.
    pub(crate) fn turn_lanes(&mut self, key: &str, off: i64) -> Res<()> {
        let (off_s, len_s) = (self.samples_at(off), self.samples_at(self.total_ticks()));
        let lanes: Vec<(u64, String, Vec<(i64, f32)>, bool)> = self
            .engine
            .session()
            .tracks
            .iter()
            .flat_map(|t| {
                t.automation.iter().filter(|l| l.points.len() >= 2).map(move |l| {
                    let step = matches!(l.param, AutoParam::Mute | AutoParam::SendMute(_));
                    (t.id.0, lane_name(&l.param), l.points.iter().map(|p| (p.at, p.value)).collect(), step)
                })
            })
            .collect();
        for (t, param, pts, step) in lanes {
            let new = rotate::turned_lane(&pts, off_s, len_s, step);
            if new == pts {
                continue;
            }
            for (at, value) in &new {
                self.merged(key, "automation.set_point", &json!({"track": t, "param": param, "at": at, "value": value}))?;
            }
            let keep: HashSet<i64> = new.iter().map(|p| p.0).collect();
            for (at, _) in pts.iter().filter(|p| !keep.contains(&p.0)) {
                self.merged(key, "automation.clear", &json!({"track": t, "param": param, "start": at, "end": at + 1}))?;
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::lane_name;
    use soundcraft_engine::model::AutoParam;

    #[test]
    fn lane_names_read_back_as_the_lane() {
        for p in [
            AutoParam::Volume,
            AutoParam::Pan(0),
            AutoParam::Pan(1),
            AutoParam::Mute,
            AutoParam::SendLevel(1),
            AutoParam::SendPan(0),
            AutoParam::SendMute(3),
            AutoParam::Plugin { slot: 254, param: "cutoff".into() },
            AutoParam::Plugin { slot: 2, param: "Mix".into() },
        ] {
            assert_eq!(AutoParam::parse(&lane_name(&p)), Some(p.clone()), "{}", lane_name(&p));
        }
    }
}
