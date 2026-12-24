//! tangents fork: where a block's notes are in a long clip.
//!
//! The scheduler (`midi::schedule_notes`) asks every note of every clip under the block whether
//! it starts or ends there: a comparison per note, per block, which a clip of a few hundred
//! notes never notices and one of a hundred thousand (dense generated note fields, "black MIDI")
//! pays for all the time, also where it is silent. This index answers with the few notes around
//! the block instead: the notes are sorted by start (`Sequence::sort`), so those starting up to
//! the block's end are a prefix, and with the latest end of all notes up to each one (a running
//! maximum, so it never falls) the ones that ended before the block are a prefix too.
//!
//! It is made off the audio thread ([`NoteIndex::of`]) for the session about to be handed
//! to the engine, and names the clips by where their notes are in memory: it holds that session,
//! so no other notes can ever be at the same place. A clip it does not know (a short one, one
//! whose notes are not sorted, another session's) is scanned whole, as without it.

use super::{ClipContent, PATTERN_CHANNELS, Session};
use soundcraft_midi::Note;
use std::collections::HashMap;
use std::ops::{Range, RangeInclusive};
use std::sync::Arc;

/// Clips with fewer notes than this are not indexed: scanning them costs less than looking them up.
pub const DENSE_NOTES: usize = 256;

struct Entry {
    len: usize,
    /// The latest end (ticks in the clip; a start before 0 counts as 0, a length under 1 as 1,
    /// as the scheduler plays them) of the notes up to and including each one.
    ends: Vec<i64>,
    /// Some notes are a code pattern's (`PATTERN_CHANNELS`): with passes they do not play where
    /// they are written.
    patterned: bool,
}

/// See the module.
pub struct NoteIndex {
    /// The session whose clips these are, kept so their notes stay where they are.
    of: Arc<Session>,
    clips: HashMap<usize, Entry>,
}

fn place(notes: &[Note]) -> usize {
    notes.as_ptr() as usize
}

impl NoteIndex {
    /// The index of `s`'s dense MIDI clips, none when it has no such clip. Call off the audio
    /// thread: it reads every note of those clips once.
    pub fn of(s: &Arc<Session>) -> Option<NoteIndex> {
        let mut clips = HashMap::new();
        for clip in s.tracks.iter().flat_map(|t| t.clips()) {
            let ClipContent::Midi { sequence } = &clip.content else { continue };
            let notes = sequence.notes.as_slice();
            if notes.len() < DENSE_NOTES || notes.windows(2).any(|w| matches!(w, [a, b] if a.start > b.start)) {
                continue;
            }
            let mut latest = i64::MIN;
            let ends = notes
                .iter()
                .map(|n| {
                    latest = latest.max(n.start.max(0).saturating_add(n.length.max(1)));
                    latest
                })
                .collect();
            let patterned = notes.iter().any(|n| PATTERN_CHANNELS.contains(&n.channel));
            clips.insert(place(notes), Entry { len: notes.len(), ends, patterned });
        }
        (!clips.is_empty()).then(|| NoteIndex { of: Arc::clone(s), clips })
    }

    /// The session this index is of.
    pub fn session(&self) -> &Arc<Session> {
        &self.of
    }

    /// Which of `notes` (a clip's, whole) can start or end within `near` (clip ticks, both ends
    /// included): never fewer than those that do. The scheduler plays a note `delay` ticks
    /// late, `longer` when a real-time property stretches it, and with `passes` a code pattern's
    /// notes elsewhere altogether: each widens the answer as far as it must.
    pub(crate) fn around(&self, notes: &[Note], near: &RangeInclusive<i64>, (delay, longer, passes): (i64, bool, bool)) -> Range<usize> {
        let all = 0..notes.len();
        let Some(e) = self.clips.get(&place(notes)).filter(|e| e.len == notes.len()) else { return all };
        if passes && e.patterned {
            return all;
        }
        let end = notes.partition_point(|n| n.start.saturating_add(delay).max(0) <= *near.end());
        // Moved or stretched notes end elsewhere than the index has them: from the first, then.
        let start = if delay == 0 && !longer { e.ends.partition_point(|x| x < near.start()).min(end) } else { 0 };
        start..end
    }
}
