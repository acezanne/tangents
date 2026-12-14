//! An audio loop's seams, crossfaded (tangents fork; upstream has no such thing).
//!
//! Where a loop wraps, the audio jumps from the end of its window back to its beginning; cut
//! anywhere but at a quiet moment the jump is a click. So, at playback (the file stays as it
//! is), every seam of a loop's clips is crossfaded, a few milliseconds long, as samplers do:
//!
//! - **The classic loop crossfade**: the end of what plays before the seam fades into the
//!   material just before where what follows begins (its pre-roll, in the file before the
//!   window), so at the seam it is already the audio that goes on: the next pass starts
//!   exactly as before, sample for sample, and only the last few milliseconds before the seam
//!   change. Equal power (sine and cosine), as the two are different moments of the music.
//! - **No pre-roll** (the window starts at the file's beginning): the same the other way round,
//!   the beginning after the seam fading in from the material just after where what played
//!   before ended (its post-roll, in the file after the window).
//! - **Neither** (the window is the whole file, as a recorded take's is): a short dip, the end
//!   fading out (raised cosine) and the beginning fading in.
//!
//! What happens after a seam is kept short, an eighth of the crossfade (1.25 ms): a loop's
//! first beat is often its downbeat's attack, which keeps its punch (and its place: an onset
//! is not moved later by a slow fade-in). The end of a pass, usually a tail, takes the whole
//! crossfade.
//!
//! A seam is where one clip of a loop (clips sharing a loop id) ends and the next begins, and
//! the arrangement's wrap: from the loop's last clip to its first, if the first begins at the
//! arrangement's start, or a clip that cycles on the free clock into itself (a bar-locked loop).
//! Where the file runs on across a join there is no seam and nothing changes. Nothing but the
//! crossfaded samples changes, nor where anything plays, nor how long.
//!
//! The crossfade is [`FADE_SECS`] long, at most an eighth of the loop's window (a loop of a
//! sixteenth note keeps seven eighths of it untouched). It is decided from the clips alone, the
//! same in playback and in a bounce. One-shots (no loop id) are left alone, also when they run
//! on through the wraps. A loop read from a stretched copy that is not the file itself (another
//! tempo, transposed) is left alone too: that copy is made as a circle and joins itself smoothly
//! already (see `stretch`).

use soundcraft_model::{Clip, ClipContent};

/// The crossfade's length, seconds: long enough that the jump's step is gone (no broadband
/// click), short enough not to soften an attack or move the groove (a 64th note at 180 bpm
/// is 21 ms).
pub const FADE_SECS: f64 = 0.010;
/// The crossfade is at most this part of the loop's window.
const MOST: i64 = 8;
/// What follows a seam changes for this part of the crossfade only (see the module text).
const AFTER: i64 = 8;
/// A loop shorter than this many samples a crossfade is not crossfaded.
const LEAST: i64 = 8;

/// A clip's seams as its loop lays them out (see the module text).
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Neighbours {
    /// The crossfade's length, output samples.
    pub(crate) fade: i64,
    /// Where (file frames) what follows the clip's end begins, if a seam is there.
    pub(crate) next: Option<f64>,
    /// Where (file frames) what played before the clip's start ended, if a seam is there.
    pub(crate) prev: Option<f64>,
}

fn stretch_of(c: &Clip) -> f64 {
    if c.stretch.is_finite() && c.stretch > 0.0 { c.stretch } else { 1.0 }
}

/// Where in its file a clip begins and ends (frames).
fn span(c: &Clip) -> Option<(f64, f64)> {
    let ClipContent::Audio { offset, .. } = c.content else { return None };
    Some((offset as f64, offset as f64 + c.length as f64 / stretch_of(c)))
}

/// `clip`'s seams among `clips` (its track's), if it is a loop's. `cycles`: the track's clips
/// cycle on the free clock (each into itself).
pub(crate) fn neighbours(clips: &[Clip], clip: &Clip, sample_rate: f32, cycles: bool) -> Option<Neighbours> {
    let lid = clip.loop_id?;
    let ClipContent::Audio { source, .. } = clip.content else { return None };
    let (from, to) = span(clip)?;
    let stretch = stretch_of(clip);
    let end = clip.start.saturating_add(clip.length);
    let (mut next, mut prev, mut first, mut last): (Option<&Clip>, Option<&Clip>, Option<&Clip>, Option<&Clip>) = (None, None, None, None);
    let (mut w0, mut w1) = (from, to);
    for c in clips.iter().filter(|c| c.loop_id == Some(lid) && !c.muted) {
        let ClipContent::Audio { source: s, .. } = c.content else { continue };
        let Some((a, b)) = span(c).filter(|_| s == source) else { continue };
        (w0, w1) = (w0.min(a), w1.max(b));
        if c.start == end {
            next = Some(c);
        }
        if c.start.saturating_add(c.length) == clip.start {
            prev = Some(c);
        }
        if first.is_none_or(|f| c.start < f.start) {
            first = Some(c);
        }
        if last.is_none_or(|l| c.start > l.start) {
            last = Some(c);
        }
    }
    let window = ((w1 - w0) * stretch).round() as i64;
    let fade = ((FADE_SECS * f64::from(sample_rate)).round() as i64).min(window / MOST);
    if fade < LEAST {
        return None;
    }
    // The arrangement's wrap: from the last clip to the first, if that begins with it (a clip
    // cycling goes round into itself).
    let (is_first, is_last) = (first.is_some_and(|c| c.id == clip.id), last.is_some_and(|c| c.id == clip.id));
    let wrap_next = if cycles { Some(clip) } else { first.filter(|c| c.start <= 0) };
    let wrap_prev = if cycles { Some(clip) } else { last.filter(|_| clip.start <= 0) };
    let next = next.or(if is_last { wrap_next } else { None });
    let prev = prev.or(if is_first { wrap_prev } else { None });
    // Where the file runs on across the join, there is no seam.
    let next = next.and_then(span).map(|s| s.0).filter(|at| (at - to).abs() > 0.5);
    let prev = prev.and_then(span).map(|s| s.1).filter(|at| (at - from).abs() > 0.5);
    (next.is_some() || prev.is_some()).then_some(Neighbours { fade, next, prev })
}

/// How one side of a seam plays.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Join {
    None,
    /// The end fades into the pre-roll of file frame `at` (where what follows begins).
    Into(f64),
    /// The beginning fades in from the post-roll of file frame `at` (where what was before ended).
    From(f64),
    /// Faded out (the end) or in (the beginning).
    Dip,
}

/// A clip's seams, as it plays them from a file `frames` long.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Seam {
    fade: i64,
    stretch: f64,
    len: i64,
    end: Join,
    start: Join,
}

impl Seam {
    /// The seams of a clip `len` samples long playing file frames from `offset` at `stretch`,
    /// from a file `frames` long.
    pub(crate) fn new(n: Neighbours, offset: i64, len: i64, stretch: f64, frames: usize) -> Seam {
        let need = n.fade as f64 / stretch + 2.0;
        let pre = |at: f64| at - need >= 0.0;
        let post = |at: f64| at + need <= frames as f64;
        let end_at = offset as f64 + len as f64 / stretch;
        // Each side decides from the same two places, so the two clips of a seam agree.
        let end = match n.next {
            None => Join::None,
            Some(at) if pre(at) => Join::Into(at),
            Some(_) if post(end_at) => Join::None,
            Some(_) => Join::Dip,
        };
        let start = match n.prev {
            None => Join::None,
            Some(_) if pre(offset as f64) => Join::None,
            Some(at) if post(at) => Join::From(at),
            Some(_) => Join::Dip,
        };
        Seam { fade: n.fade, stretch, len, end, start }
    }

    /// Whether any sample of `rel0..rel1` (clip samples) is changed.
    pub(crate) fn touches(&self, rel0: i64, rel1: i64) -> bool {
        (self.start != Join::None && rel0 < self.after()) || (self.end != Join::None && rel1 > self.len - self.fade)
    }

    /// How long the beginning after a seam is changed: an eighth of the crossfade.
    fn after(&self) -> i64 {
        (self.fade / AFTER).max(1)
    }

    /// The clip's sample `v` at `rel`, its seams crossfaded; `read` reads the file at a
    /// (fractional) frame, as the clip reads it.
    pub(crate) fn blend(&self, v: f32, rel: i64, read: impl Fn(f64) -> f32) -> f32 {
        use std::f64::consts::FRAC_PI_2;
        let mut v = v;
        let (f, a) = (self.fade, self.after());
        match self.start {
            Join::From(at) if rel >= 0 && rel < a => {
                let t = (rel as f64 + 0.5) / a as f64 * FRAC_PI_2;
                v = v * t.sin() as f32 + read(at + rel as f64 / self.stretch) * t.cos() as f32;
            }
            Join::Dip if rel >= 0 && rel < a => {
                let t = (rel as f64 + 0.5) / a as f64 * FRAC_PI_2;
                v *= (t.sin() * t.sin()) as f32;
            }
            _ => {}
        }
        let left = self.len - rel;
        match self.end {
            Join::Into(at) if left > 0 && left <= f => {
                let t = (f - left) as f64 + 0.5;
                let t = t / f as f64 * FRAC_PI_2;
                v = v * t.cos() as f32 + read(at - left as f64 / self.stretch) * t.sin() as f32;
            }
            Join::Dip if left > 0 && left <= f => {
                let t = (left as f64 - 0.5) / f as f64 * FRAC_PI_2;
                v *= (t.sin() * t.sin()) as f32;
            }
            _ => {}
        }
        v
    }
}

#[cfg(test)]
#[path = "seams_tests.rs"]
mod tests;
