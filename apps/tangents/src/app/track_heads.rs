//! The track headers at rest and under the pointer. At rest a header says what the track is (its
//! name, what it holds, its kit) and has solo and mute; the rest (its choosers, extract, delete,
//! duplicate, record) fades in while the pointer is anywhere over the track, its header, its
//! recording helper or its lane (see `ui::track_hover`), and out again after it. A record button
//! that is armed or recording stays.
//!
//! What fades keeps its place at rest, so nothing moves as it comes (see `ui::veil`). While a
//! popup is open the headers stay as they were when it opened: its button does not fade from
//! over it. The frames run only while something fades (see `idle_tests`).

use super::Tangents;
use std::time::{Duration, Instant};

/// How long a header's controls take to fade in, and out.
pub const FADE_IN: Duration = Duration::from_millis(110);
pub const FADE_OUT: Duration = Duration::from_millis(180);

/// One track's controls on their way: from a strength since a moment, to all or nothing.
#[derive(Clone, Copy, Debug)]
struct Fade {
    track: u64,
    from: f32,
    shown: bool,
    since: Instant,
}

impl Fade {
    fn progress(&self, now: Instant) -> f32 {
        let all = if self.shown { FADE_IN } else { FADE_OUT };
        (now.saturating_duration_since(self.since).as_secs_f32() / all.as_secs_f32()).min(1.0)
    }

    fn strength(&self, now: Instant) -> f32 {
        let k = self.progress(now);
        let to = if self.shown { 1.0 } else { 0.0 };
        self.from + (to - self.from) * k * (2.0 - k)
    }
}

#[derive(Debug, Default)]
pub struct TrackHeads {
    /// The track the pointer is over.
    pub over: Option<u64>,
    /// The track whose controls show (`over`, but while a popup is open).
    shown: Option<u64>,
    /// The shown track's, and those of the tracks it was before that have not gone yet.
    fades: Vec<Fade>,
}

impl TrackHeads {
    /// How strongly track `t`'s controls show at `now` (0 … 1).
    pub fn strength(&self, t: u64, now: Instant) -> f32 {
        self.fades.iter().find(|f| f.track == t).map_or(0.0, |f| f.strength(now))
    }

    /// Something is on its way at `now`.
    pub fn fading(&self, now: Instant) -> bool {
        self.fades.iter().any(|f| f.progress(now) < 1.0 && f.strength(now) != if f.shown { 1.0 } else { 0.0 })
    }

    fn turn(&mut self, t: u64, shown: bool, now: Instant) {
        let from = self.strength(t, now);
        self.fades.retain(|f| f.track != t);
        self.fades.push(Fade { track: t, from, shown, since: now });
    }

    /// The controls follow the pointer; `held` (a popup is open), they stay.
    pub fn follow(&mut self, held: bool, now: Instant) {
        if !held && self.shown != self.over {
            if let Some(t) = self.shown {
                self.turn(t, false, now);
            }
            if let Some(t) = self.over {
                self.turn(t, true, now);
            }
            self.shown = self.over;
        }
        self.fades.retain(|f| f.shown || f.progress(now) < 1.0);
    }

    /// Everything where it is going.
    pub fn finish(&mut self) {
        self.fades.retain(|f| f.shown);
        for f in &mut self.fades {
            f.from = 1.0;
        }
    }
}

impl Tangents {
    /// The headers' clock: the last tick's time, or the latest turn's where none came since.
    fn heads_now(&self) -> Option<Instant> {
        let turned = self.heads.fades.iter().map(|f| f.since).max()?;
        Some(self.last_tick.map_or(turned, |t| t.max(turned)))
    }

    /// How strongly the controls of track `t`'s header show (0 at rest, 1 under the pointer).
    pub(super) fn head_strength(&self, t: u64) -> f32 {
        self.heads_now().map_or(0.0, |now| self.heads.strength(t, now))
    }

    /// Whether a header's controls are on their way (the frames go on until they are there).
    pub(crate) fn heads_fading(&self) -> bool {
        self.heads_now().is_some_and(|now| self.heads.fading(now))
    }

    /// After every message: the controls follow the pointer.
    pub(super) fn heads_follow(&mut self) {
        let now = if self.heads_fading() { self.heads_now() } else { None }.unwrap_or_else(Instant::now);
        self.heads.follow(self.view.popup.is_some(), now);
    }

    pub(crate) fn finish_heads(&mut self) {
        self.heads.finish();
    }
}

#[cfg(test)]
#[path = "track_heads/tests.rs"]
mod tests;
