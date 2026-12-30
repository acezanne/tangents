//! Off unless the prefs file says `chime` (no setting).
//!
//! The completion sound: a to-do marked done (the ripples' trigger, see `todo_pick`) plays a soft
//! glissando up the project's key, on the voice the key panel's scale preview uses: auditions
//! (`audition`) on the preview's instrument (the inspected one, else the arrangement's first),
//! the same live path as the gutter's keys. Nothing is written into the project and the
//! transport is not touched; the notes are not on a track's timeline. Auditions reach a MIDI
//! take being recorded on that instrument and the main output a session records, so while
//! either records the run stays silent.
//!
//! A run: from the tonic (in the octave from F#3 to F4) up the scale, its notes coming a little
//! further apart each time (an ease-out) and softer towards the top, each ringing on into the
//! next. The grand one (the last open to-do) starts a fifth below and ends on the tonic an
//! octave up, with a soft tonic and fifth under it. At most [`MAX_RUNS`] at once: a new one
//! ends the oldest. The app's frames step a run while it plays (the ripples' frame source);
//! every note is played with its length, so its end is the audition's own, and a run ended
//! early (the project left, the app closed, the pref turned off) releases what it started.

use super::Tangents;
use crate::model::scales;
use std::time::{Duration, Instant};

/// A run's notes over this long (seconds), the grand one's.
pub const SPAN: f32 = 1.3;
pub const GRAND_SPAN: f32 = 1.7;
/// Onsets spread as `u^EASE` (`u` the place in the run, 0 to 1): later gaps longer.
const EASE: f32 = 1.5;
/// The first note's velocity, the top's.
pub const VEL_LOW: u8 = 72;
pub const VEL_TOP: u8 = 40;
/// A note rings on this many of its gaps (overlapping the next), at least `MIN_LEN` seconds;
/// the top one `LAST` (the grand `GRAND_LAST`, with its chord).
const RING: f32 = 1.8;
const MIN_LEN: f32 = 0.12;
const LAST: f32 = 0.9;
const GRAND_LAST: f32 = 1.6;
const CHORD_VEL: u8 = 34;
pub const MAX_RUNS: usize = 2;

/// A note of a run: when (seconds from its start), what, how loud, how long (seconds).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Note {
    pub at: f32,
    pub pitch: u8,
    pub velocity: u8,
    pub len: f32,
}

/// A run playing.
#[derive(Debug, Clone)]
pub struct Chime {
    channel: u8,
    pub notes: Vec<Note>,
    start: Instant,
    /// The next note to play.
    next: usize,
    /// The pitches played so far.
    played: Vec<u8>,
}

/// The tonic of `root` in the octave from F#3 (54) to F4 (65).
pub fn tonic(root: u8) -> u8 {
    let t = 60 + root % 12;
    if t > 65 { t - 12 } else { t }
}

/// A run up `mode` from `root` (an unknown mode: major), grand or not.
pub fn run(root: u8, mode: &str, grand: bool) -> Vec<Note> {
    let steps = scales::steps(mode).filter(|s| !s.is_empty()).unwrap_or_else(|| vec![0, 2, 4, 5, 7, 9, 11]);
    let n = steps.len() as i32;
    let tonic = i32::from(tonic(root));
    let pitch = |deg: i32| (tonic + 12 * deg.div_euclid(n) + i32::from(steps[deg.rem_euclid(n) as usize])).clamp(0, 127) as u8;
    let count = (n + 3).clamp(8, 12);
    // The grand run: two notes more, ending on the octave's tonic.
    let (first, count, span, last) = if grand { (n - count - 1, count + 2, GRAND_SPAN, GRAND_LAST) } else { (0, count, SPAN, LAST) };
    let at = |i: i32| span * (i as f32 / (count - 1) as f32).powf(EASE);
    let mut notes: Vec<Note> = (0..count)
        .map(|i| {
            let u = i as f32 / (count - 1) as f32;
            let velocity = (f32::from(VEL_LOW) + (f32::from(VEL_TOP) - f32::from(VEL_LOW)) * u).round() as u8;
            let len = if i + 1 == count { last } else { ((at(i + 1) - at(i)) * RING).max(MIN_LEN) };
            Note { at: at(i), pitch: pitch(first + i), velocity, len }
        })
        .collect();
    if grand {
        let fifth = if steps.contains(&7) { 7 } else { steps[steps.len() / 2] };
        for p in [tonic, tonic + i32::from(fifth)] {
            notes.push(Note { at: span, pitch: p as u8, velocity: CHORD_VEL, len: GRAND_LAST });
        }
    }
    notes
}

impl Tangents {
    /// A to-do marked done (`grand`: the last open one): its run starts, if the pref is on (it is
    /// off, with no setting), something has the preview's voice, and no take or session records.
    pub(super) fn chime_start(&mut self, grand: bool) {
        if !self.look.prefs.chime || self.roll_rec.take.is_some() || self.sess.live.as_ref().is_some_and(|l| l.recording()) {
            return;
        }
        let Some(track) = self.preview_track() else { return };
        let (root, mode) = self.studio.key();
        let channel = self.studio.audition_channel(track);
        while self.todo.chimes.len() >= MAX_RUNS {
            let old = self.todo.chimes.remove(0);
            self.chime_release(&old);
        }
        let start = self.last_tick.unwrap_or_else(Instant::now).max(Instant::now());
        self.todo.chimes.push(Chime { channel, notes: run(root, &mode, grand), start, next: 0, played: Vec::new() });
        self.chime_tick(start);
    }

    /// Plays the notes due by `now`; a run whose notes are all played is done (they end
    /// themselves).
    pub(super) fn chime_tick(&mut self, now: Instant) {
        let mut chimes = std::mem::take(&mut self.todo.chimes);
        for c in &mut chimes {
            let t = now.saturating_duration_since(c.start).as_secs_f32();
            while let Some(n) = c.notes.get(c.next).filter(|n| n.at <= t) {
                self.audition.play(c.channel, n.pitch, n.velocity, Duration::from_secs_f32(n.len));
                c.played.push(n.pitch);
                c.next += 1;
            }
        }
        chimes.retain(|c| c.next < c.notes.len());
        self.todo.chimes = chimes;
    }

    /// Every run ends now, its sounding notes too.
    pub(super) fn chime_stop(&mut self) {
        for c in std::mem::take(&mut self.todo.chimes) {
            self.chime_release(&c);
        }
    }

    fn chime_release(&mut self, c: &Chime) {
        for &p in &c.played {
            self.audition.release(c.channel, p);
        }
    }

    /// Whether a run plays (the frames run then).
    pub(super) fn chime_live(&self) -> bool {
        !self.todo.chimes.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pitches(v: &[Note]) -> Vec<u8> {
        v.iter().map(|n| n.pitch).collect()
    }

    #[test]
    fn a_run_climbs_the_key_from_its_tonic() {
        assert_eq!(pitches(&run(0, "major", false)), vec![60, 62, 64, 65, 67, 69, 71, 72, 74, 76]);
        assert_eq!(pitches(&run(9, "minor", false)), vec![57, 59, 60, 62, 64, 65, 67, 69, 71, 72]);
        // The grand one: from a fifth below to the octave's tonic, a soft tonic and fifth under.
        assert_eq!(pitches(&run(0, "major", true)), vec![53, 55, 57, 59, 60, 62, 64, 65, 67, 69, 71, 72, 60, 67]);
        assert_eq!(pitches(&run(9, "minor", true)), vec![50, 52, 53, 55, 57, 59, 60, 62, 64, 65, 67, 69, 57, 64]);
        for root in 0..12 {
            for mode in ["major", "minor", "dorian", "major pentatonic", "chromatic", "nonsense"] {
                for grand in [false, true] {
                    let r = run(root, mode, grand);
                    let up = if grand { &r[..r.len() - 2] } else { &r[..] };
                    assert!((8..=14).contains(&up.len()), "{root} {mode}");
                    assert!(up.windows(2).all(|w| w[0].pitch < w[1].pitch), "{root} {mode}: ascending");
                    let classes = scales::pitch_classes(root, if scales::is_mode(mode) { mode } else { "major" });
                    assert!(r.iter().all(|n| classes[usize::from(n.pitch % 12)]), "{root} {mode}: in the key");
                    let span = i32::from(up[up.len() - 1].pitch) - i32::from(up[0].pitch);
                    assert!((9..=24).contains(&span), "{root} {mode}: about one to two octaves ({span})");
                }
            }
        }
    }

    #[test]
    fn a_run_slows_softens_and_rings_on() {
        for grand in [false, true] {
            let r = run(4, "minor", grand);
            let up = if grand { &r[..r.len() - 2] } else { &r[..] };
            assert_eq!(up[0].at, 0.0);
            let end = up[up.len() - 1].at;
            assert!((1.2..=1.8).contains(&end), "{end}");
            let gaps: Vec<f32> = up.windows(2).map(|w| w[1].at - w[0].at).collect();
            assert!(gaps.windows(2).all(|g| g[1] > g[0]), "each gap longer: {gaps:?}");
            assert!(gaps[0] > 0.03, "not a smear");
            assert!(up.windows(2).all(|w| w[0].velocity >= w[1].velocity), "softer to the top");
            assert_eq!((up[0].velocity, up[up.len() - 1].velocity), (VEL_LOW, VEL_TOP));
            assert!(up.windows(2).all(|w| w[0].at + w[0].len > w[1].at), "each rings into the next");
        }
    }
}
