//! One timeline for the roll and the metronome: the click's bar and beat are the roll's
//! position at the playhead, never a clock of their own.
//!
//! - **Running.** The click runs while the timeline runs on its own ([`RoomState::advancing`]):
//!   a file or a capture playing, or the live timeline following now. Pause stops the clicks and
//!   the pendulum (it rests where the playhead is); play starts them again from the playhead, in
//!   phase with the grid. While it runs, the click's player is kept on the playhead (moved when
//!   it slips more than [`SLIP`]); with a bar loop, both loop the same bars.
//! - **Live.** With the metronome on, the live timeline (following now) counts as playing:
//!   pause there holds the view where it is; play again goes on from there (the capture played
//!   again from the playhead, or, with nothing played yet, the count carrying on from where it
//!   stopped). A note played by hand brings the view back to now, so the click runs again.
//! - **Scrubbing.** A drag or a glide strikes a click whenever a beat line crosses the playhead,
//!   either way (the bar's first accented), at most one a step (as scrubbed notes are capped),
//!   its level scaled by the scrub velocity damper; the pendulum's angle is the timeline's
//!   position, so a slow drag swings it by hand.
//! - **After a scrub** what was playing when the pane was grabbed plays on: at once when let go
//!   without a glide; with a glide, when it has slowed to the playing speed going forward (the
//!   glide eases into playback, no stop between) or come to rest. What was paused stays paused.
//!
//! A file shows its own beats: the click follows it only when it plays at the room's tempo
//! (fixed, at 100 %); otherwise it is silent while the file plays.

use super::metronome::Clock;
use super::{RoomState, Tangents};
use crate::app::scoped::Scoped;

/// The click is moved onto the playhead's beat when this far off (seconds).
const SLIP: f64 = 0.03;
/// A scrubbed click's length on the click's player (seconds: the blip is 30 ms).
const SHOT: f64 = 0.04;

/// What was playing when the pane was grabbed (to play on after the scrub).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Resume {
    File,
    Replay,
    Live,
}

/// The beat line `clock` puts last between `from` and `to` (crossed going that way: forward
/// those in (from, to], back those in [to, from)).
pub fn crossed_beat(clock: &Clock, from: f64, to: f64) -> Option<f64> {
    let len = clock.beat_len();
    if to > from {
        let k = ((to - clock.t0) / len).floor();
        let t = clock.t0 + k * len;
        (t > from).then_some(t)
    } else if to < from {
        let k = ((to - clock.t0) / len).ceil();
        let t = clock.t0 + k * len;
        (t < from).then_some(t)
    } else {
        None
    }
}

/// The pendulum's angle at timeline position `head` on `clock`: at an end of its swing on each
/// beat.
pub fn swing_at(clock: &Clock, head: f64) -> f32 {
    super::metronome::SWING * (std::f64::consts::PI * clock.beats_at(head)).cos() as f32
}

/// How far the click heard at `heard` has slipped from the playhead's `at` (seconds), its usual
/// `offset` taken away; with a loop of `looped` seconds, the nearest way round (the heard clock
/// runs straight through the loop's wraps).
pub fn slip(heard: f64, at: f64, offset: f64, looped: Option<f64>) -> f64 {
    let d = heard - at - offset;
    match looped.filter(|l| *l > 1e-6) {
        Some(l) => d - (d / l).round() * l,
        None => d,
    }
}

/// What the click's player is to do: (start at, locate to, stop) in seconds from its start.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Plan {
    Keep,
    Play(f64),
    Locate(f64),
    Stop,
}

/// The plan for the click: it should run (`want`, at `at` seconds into its clock), it runs
/// (`running`, at `pos`).
pub fn plan(want: bool, at: f64, running: bool, pos: f64) -> Plan {
    match (want && at >= 0.0, running) {
        (true, false) => Plan::Play(at),
        (true, true) if (pos - at).abs() > SLIP => Plan::Locate(at),
        (false, true) => Plan::Stop,
        _ => Plan::Keep,
    }
}

impl RoomState {
    /// Whether the timeline runs on its own now (see the module's words); never while the pane
    /// is held or glides.
    pub fn advancing(&self) -> bool {
        if self.hold_on() || self.glide.moving() {
            return false;
        }
        if let Some(f) = &self.file {
            return !f.paused();
        }
        if let Some(p) = &self.replay {
            return !p.paused();
        }
        self.view.is_none()
    }

    /// The click's clock on the timeline shown: the room's on its own timeline; on a file's,
    /// its first beat at the room's tempo while it plays at it (fixed, at 100 %), else none.
    pub fn click_clock(&self) -> Option<Clock> {
        let c = self.music();
        if !self.shows_file() {
            return Some(c);
        }
        let s = self.timed.as_ref().filter(|_| self.midi_fixed && (self.speed() - 1.0).abs() < 1e-6)?;
        Some(Clock { t0: s.beats.first().map_or(0.0, |b| b.0), ..c })
    }
}

impl Tangents {
    /// The click kept on the timeline: running while it runs, from the playhead, on its beat.
    pub(super) fn room_click_sync(&mut self) {
        self.room_click_sync_at(soundcraft_playback::clock::now_ns());
    }

    /// [`Self::room_click_sync`] at `now` on the output clock (`soundcraft_playback::clock`).
    ///
    /// The click's place is read where it is heard (its player's output clock, at `now`), not
    /// where its transport has rendered to: that runs a device buffer and a block ahead, more
    /// than [`SLIP`] on a large buffer, and every move put it back (a click heard twice; and a
    /// move silences the player, the piano's notes too). Heard, it is a buffer and the output's
    /// latency behind the playhead: that offset is measured once after each start or move, and
    /// only a change of it is a slip.
    pub(super) fn room_click_sync_at(&mut self, now: u64) {
        let r = &self.room;
        let rate = self.room_rate();
        let clock = r.click_clock();
        let want = r.metronome && r.advancing() && clock.is_some();
        let at = clock.map_or(0.0, |c| r.head() - c.t0);
        let running = r.click_running;
        let span = self.room_click_span();
        let looped = span.map(|s| (s.end - s.start) as f64 / rate);
        let Some(p) = Scoped::alt(&self.player) else { return };
        let r = &mut self.room;
        // Without a reading (a start or a move on its way to the audio thread, or a player with
        // no output clock) it is where it should be.
        let pos = match p.heard() {
            Some(h) => {
                let heard = soundcraft_playback::clock::position_at(h, now, rate as u32) as f64 / rate;
                match r.click_offset.filter(|_| running) {
                    Some(offset) => at + slip(heard, at, offset, looped),
                    None => {
                        r.click_offset = running.then_some(heard - at);
                        at
                    }
                }
            }
            None => at,
        };
        match plan(want, at, running, pos) {
            Plan::Keep => {}
            Plan::Play(at) => {
                p.play((at * rate).round() as i64, None, span);
                (r.click_running, r.click_offset) = (true, None);
            }
            Plan::Locate(at) => {
                p.locate((at * rate).round() as i64);
                r.click_offset = None;
            }
            Plan::Stop => {
                p.stop();
                (r.click_running, r.click_offset) = (false, None);
            }
        }
    }

    /// The bars looped on the click's clock (samples), on the room's own timeline.
    pub(super) fn room_click_span(&self) -> Option<soundcraft_time::Range> {
        let r = &self.room;
        let rate = self.room_rate();
        let c = r.click_clock()?;
        let (a, b) = r.loop_span()?;
        ((a - c.t0) >= 0.0).then(|| soundcraft_time::Range::new(((a - c.t0) * rate).round() as i64, ((b - c.t0) * rate).round() as i64))
    }

    /// The playhead scrubbed from `from` to `to`: a beat line crossed clicks once (at its own
    /// place on the click's clock, so a bar's first is accented).
    pub(super) fn room_click_scrub(&mut self, from: f64, to: f64) {
        let r = &self.room;
        if !r.metronome || r.click_running {
            return;
        }
        let Some(c) = r.click_clock() else { return };
        let Some(t) = crossed_beat(&c, from, to).filter(|t| *t >= c.t0) else { return };
        let rate = self.room_rate();
        let Some(p) = Scoped::alt(&self.player) else { return };
        let at = ((t - c.t0) * rate).round() as i64;
        p.play(at, Some(at + (SHOT * rate) as i64), None);
        self.room.click_shots += 1;
    }

    /// The pendulum's angle now: the timeline's position on the click's clock (still while off).
    pub(super) fn room_swing(&self) -> f32 {
        let r = &self.room;
        if !r.metronome {
            return 0.0;
        }
        swing_at(&r.click_clock().unwrap_or_else(|| r.music()), r.head())
    }

    /// The pane grabbed: what plays is noted (to play on after the scrub).
    pub(super) fn room_scrub_begin(&mut self) {
        let r = &self.room;
        let resume = match (&r.file, &r.replay) {
            (Some(f), _) => (!f.paused()).then_some(Resume::File),
            (None, Some(p)) => (!p.paused()).then_some(Resume::Replay),
            (None, None) => (r.metronome && r.view.is_none()).then_some(Resume::Live),
        };
        // A glide caught keeps what it was to play on to.
        if r.resume.is_none() || resume.is_some() {
            self.room.resume = resume;
        }
        self.room_click();
    }

    /// The scrub over (let go without a glide, the glide slowed to playing speed or at rest):
    /// what was playing plays on from the playhead.
    pub(super) fn room_scrub_end(&mut self) {
        self.room.glide = super::timeline::Glide::default();
        let resume = self.room.resume.take();
        match resume {
            Some(Resume::File) => {
                if let Some(f) = &self.room.file {
                    f.set_paused(false);
                }
            }
            Some(Resume::Replay) => {
                if let Some(p) = &self.room.replay {
                    p.set_paused(false);
                }
            }
            Some(Resume::Live) => {
                let r = &mut self.room;
                let head = r.head();
                if head >= f64::from(r.time) - 0.05 || r.roll.is_empty() {
                    self.room_live_on(head);
                } else {
                    self.room_replay(head);
                }
            }
            None => {}
        }
        self.room_click();
    }

    /// The live timeline runs again from `head`: following now, the count carried on from where
    /// it stood (the room's clock moved under it).
    pub(super) fn room_live_on(&mut self, head: f64) {
        let r = &mut self.room;
        let now = f64::from(r.time);
        if r.roll.is_empty() {
            r.clock_t0 += now - head;
        }
        r.view = None;
    }

    /// While a glide runs after a scrub that interrupted playing: going forward at the playing
    /// speed or slower, playback takes over.
    pub(super) fn room_glide_hand_back(&mut self) -> bool {
        let r = &self.room;
        if r.resume.is_none() || r.hold_on() {
            return false;
        }
        let v = r.glide.v;
        if !r.glide.moving() || (v > 0.0 && v <= 1.0) {
            self.room_scrub_end();
            return true;
        }
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn clock() -> Clock {
        Clock { bpm: 120.0, num: 4, den: 4, t0: 1.0 }
    }

    #[test]
    fn a_beat_line_crossed_either_way_is_found_once() {
        let c = clock();
        assert_eq!(crossed_beat(&c, 1.2, 1.6), Some(1.5));
        assert_eq!(crossed_beat(&c, 1.5, 1.9), None, "the line it started on is not crossed again");
        assert_eq!(crossed_beat(&c, 1.2, 2.6), Some(2.5), "the last crossed");
        assert_eq!(crossed_beat(&c, 2.6, 1.9), Some(2.0), "back: the last crossed going back");
        assert_eq!(crossed_beat(&c, 2.0, 1.6), None);
        assert_eq!(crossed_beat(&c, 2.0, 2.0), None);
    }

    #[test]
    fn the_pendulum_is_a_function_of_the_timeline() {
        let c = clock();
        assert!((swing_at(&c, 1.0) - super::super::metronome::SWING).abs() < 1e-6);
        assert!((swing_at(&c, 1.5) + super::super::metronome::SWING).abs() < 1e-6);
        assert!(swing_at(&c, 1.25).abs() < 1e-6);
        assert_eq!(swing_at(&c, 7.3), swing_at(&c, 7.3));
    }

    #[test]
    fn the_slip_is_the_change_of_the_heard_offset_the_nearest_way_round_a_loop() {
        assert!(slip(9.96, 10.0, -0.04, None).abs() < 1e-9, "a buffer and the latency behind: no slip");
        assert!((slip(10.06, 10.0, -0.04, None) - 0.1).abs() < 1e-9);
        assert!(slip(4.96, 3.0, -0.04, Some(2.0)).abs() < 1e-9, "the playhead wrapped, the heard clock runs on");
    }

    #[test]
    fn the_click_starts_from_the_playhead_keeps_on_it_and_stops_with_it() {
        assert_eq!(plan(true, 3.25, false, 0.0), Plan::Play(3.25));
        assert_eq!(plan(true, 3.25, true, 3.24), Plan::Keep);
        assert_eq!(plan(true, 3.25, true, 2.0), Plan::Locate(3.25), "a loop's wrap or a slip: back on the playhead");
        assert_eq!(plan(false, 3.25, true, 3.25), Plan::Stop);
        assert_eq!(plan(false, 3.25, false, 3.25), Plan::Keep);
        assert_eq!(plan(true, -0.5, false, 0.0), Plan::Keep, "before bar 1: nothing to play yet");
    }
}
