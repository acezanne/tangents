//! One timeline for the roll and the metronome: the click's bar and beat are the roll's
//! position at the playhead, never a clock of their own.
//!
//! - **How it sounds.** The click is a list of beats on the output's clock
//!   (`soundcraft_playback::beats`), on the room's player: "beat k is heard at this moment".
//!   The room's timeline is real time (the room's clock while it follows now; a file's or a
//!   capture's place while one plays), so each beat line at or after the playhead has a moment
//!   it is heard at; those moments are what the player is given ([`beats_from`]). They are given
//!   again only when they change (the metronome switched, another tempo, the playhead moved,
//!   another part of the timeline under it): never every tick, and whatever the app's frames
//!   do meanwhile changes nothing. Nothing else of the player is touched: its transport never
//!   runs, nothing is sought or reset, so a note held, by hand or by a capture playing, is never
//!   cut by the click, the playhead, a loop going round or a scrub.
//! - **Running.** The click runs while the timeline runs on its own ([`RoomState::advancing`]):
//!   a file or a capture playing, or the live timeline following now; and only where the
//!   timeline is on the grid (see `grid`): a part played with the metronome off never clicks.
//!   Pause stops the clicks and the pendulum (it rests where the playhead is); play starts them
//!   again from the playhead, in phase with the grid.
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
//! A file shows its own beats (its tempo and signature, see `grid`): the click follows them
//! while it plays at 100 % (as written or fixed); at another speed it is silent while the file
//! plays.

use super::metronome::Clock;
use super::{RoomState, Tangents};
use crate::app::scoped::Scoped;
use soundcraft_playback::beats::Beats;

/// Beats are given to the player again only when they differ by more than this (ns).
const SAME_NS: u64 = 2_000_000;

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

/// A part of the timeline on `clock`'s grid, from `from` to `to` (seconds on the timeline).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Part {
    pub clock: Clock,
    pub from: f64,
    pub to: f64,
}

/// The beats of `part` heard from the timeline's place `x0` on, which is heard at `ns0` on the
/// output clock (the timeline running at real time): the first beat line at or after `x0`
/// (none before the part or its clock's bar 1), every one after it, none from the part's end
/// on. None when there is none.
pub fn beats_from(part: &Part, x0: f64, ns0: u64, gain: f32) -> Option<Beats> {
    let c = &part.clock;
    let beat = c.beat_len();
    let first = ((part.from.max(c.t0) - c.t0) / beat - 1e-6).ceil().max(0.0);
    let k = ((x0 - c.t0) / beat - 1e-6).ceil().max(first);
    let at = c.t0 + k * beat;
    if at >= part.to - 1e-9 {
        return None;
    }
    let ns = |x: f64| (ns0 as f64 + (x - x0) * 1e9).round().max(0.0) as u64;
    let bar = i64::from(c.num.max(1));
    Some(Beats {
        origin_ns: ns(at),
        period_ns: (beat * 1e9).round() as u64,
        bar: u32::from(c.num.max(1)),
        phase: u32::try_from((k as i64).rem_euclid(bar)).unwrap_or(0),
        gain: gain.clamp(0.0, 1.0),
        until_ns: part.to.is_finite().then(|| ns(part.to)),
    })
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

    /// The part of the timeline shown the playhead is in, if it is on a grid the click follows:
    /// on the room's own timeline, the region there (see `grid`: none where it was played with
    /// the metronome off); on a file's, while it plays at 100 %, the region of its own grid there
    /// (its tempo and signature, as written or fixed; one without beats: its first beat at the
    /// room's tempo while fixed), else none.
    pub fn click_part(&self) -> Option<Part> {
        if !self.shows_file() {
            return match self.regions.at(self.head()) {
                Some((r, to)) => r.clock.map(|clock| Part { clock, from: r.from, to }),
                None => self.metronome.then(|| Part { clock: self.music(), from: f64::NEG_INFINITY, to: f64::INFINITY }),
            };
        }
        if (self.speed() - 1.0).abs() >= 1e-6 {
            return None;
        }
        if let Some((r, to)) = self.file_grid.at(self.head()) {
            return r.clock.map(|clock| Part { clock, from: r.from, to });
        }
        let c = self.music();
        let s = self.timed.as_ref().filter(|_| self.midi_fixed)?;
        Some(Part { clock: Clock { t0: s.beats.first().map_or(0.0, |b| b.0), ..c }, from: f64::NEG_INFINITY, to: f64::INFINITY })
    }

    /// The click's clock on the timeline shown, at the playhead (see [`Self::click_part`]).
    pub fn click_clock(&self) -> Option<Clock> {
        self.click_part().map(|p| p.clock)
    }

    /// The output clock (`soundcraft_playback::clock`) at the live timeline's time `t` (the
    /// rests skipped before it are real time gone by: see `rest`).
    pub fn out_ns(&self, t: f64) -> u64 {
        let base = self.out_base.unwrap_or_else(|| soundcraft_playback::clock::now_ns().saturating_sub((f64::from(self.real) * 1e9) as u64));
        base.saturating_add(((t + self.skip).max(0.0) * 1e9).round() as u64)
    }

    /// The output clock now (tests: the made-up one they keep).
    pub fn out_now(&self) -> u64 {
        self.out_now.unwrap_or_else(soundcraft_playback::clock::now_ns)
    }
}

impl Tangents {
    /// The timeline's grid goes on from `now` (the room's clock) as the metronome's switch, the
    /// tempo and the signature say, while the room follows now (see `grid`); the region begun
    /// is kept in the capture.
    pub(super) fn room_grid_follow(&mut self, now: f64) {
        let r = &mut self.room;
        // (Not while the room slides away: its timeline is over.)
        if !r.open || !r.live() {
            return;
        }
        if std::mem::take(&mut r.count_due) && r.metronome {
            r.clock_t0 = now;
        }
        let want = r.metronome.then(|| r.music());
        // (A note begun before a part and still held is the part before's.)
        let bars = &r.roll.bars;
        let Some(region) = r.regions.follow(now, want, |from| bars.iter().rev().any(|b| b.start >= from)) else { return };
        super::trace::say(format_args!("grid: from {:.3} s the timeline is {}", region.from, match region.clock {
            Some(c) => format!("on the grid ({} bpm, {}/{}, bar 1 at {:.3} s)", c.bpm, c.num, c.den, c.t0),
            None => "off the grid".into(),
        }));
        if self.room.capture.path.is_some() {
            self.room_put(&super::grid::Regions::line(&region));
        }
    }

    /// The click kept on the timeline: its beats those of the part under the playhead while the
    /// timeline runs and the metronome is on, given to the room's player when they change.
    pub(super) fn room_click_sync(&mut self) {
        self.room_grid_follow(f64::from(self.room.time));
        let now = self.room.out_now();
        let want = self.room_click_want(now);
        let r = &mut self.room;
        let Some(p) = Scoped::alt(&self.player) else { return };
        let same = match (&r.click, &want) {
            (None, None) => true,
            (Some(a), Some(b)) => a.same(b, SAME_NS),
            _ => false,
        };
        if !same {
            p.set_beats(want);
            if super::trace::on() {
                let words = want.map_or_else(
                    || "none".to_string(),
                    |b| {
                        let ms = (b.origin_ns as f64 - now as f64) / 1e6;
                        let until = b.until_ns.map_or_else(String::new, |u| format!(", none from {:.1} ms on", (u as f64 - now as f64) / 1e6));
                        format!("first in {ms:.1} ms, one every {:.3} ms, beat {} of {}, level {:.2}{until}", b.period_ns as f64 / 1e6, b.phase + 1, b.bar, b.gain)
                    },
                );
                super::trace::say(format_args!("click: beats set ({words}) on {}", super::trace::who(p)));
            }
            r.click = want;
        }
        super::trace::watch("room's", p, &mut r.seen.0);
        super::trace::watch("project's", Scoped::main(&self.player), &mut r.seen.1);
    }

    /// The beats the click should have now (the output clock at `now`).
    fn room_click_want(&self, now: u64) -> Option<Beats> {
        let r = &self.room;
        // (Left, the room slides away with its piano ringing on: no click.)
        if !r.open || !r.metronome || !r.advancing() || r.click_until.is_some_and(|u| now >= u) {
            return None;
        }
        let mut part = r.click_part()?;
        // Where the timeline is, and when that is heard: what plays is heard a buffer and the
        // output's latency after it is sent; the room's own clock is the output's.
        let (x0, ns0) = match r.file.as_ref().or(r.replay.as_ref()) {
            Some(f) => {
                let late = Scoped::alt(&self.player).map_or(0, super::handover::heard_after);
                let (played, seen) = f.seen();
                let at = f.position();
                // Its last step's place and time while they hold (a seek since: where it is, now).
                let on = played + (now as f64 - seen as f64) / 1e9 * f.speed();
                let (x0, ns0) = if (on - at).abs() < 0.05 { (played, seen) } else { (at, now) };
                // A loop of whole bars of this part goes round on the beat: the beats run on.
                // Any other ends them at its end (given again from its start).
                if let Some((a, b)) = r.loop_span().filter(|l| l.1 <= part.to) {
                    let n = (b - a) / part.clock.beat_len();
                    let whole = (n - n.round()).abs() < 1e-3 && (n.round() as i64) % i64::from(part.clock.num.max(1)) == 0 && a >= part.from - 1e-9;
                    part.to = if whole { f64::INFINITY } else { b };
                }
                (x0, ns0.saturating_add(late))
            }
            None => {
                let x = f64::from(r.time);
                (x, r.out_ns(x))
            }
        };
        let mut beats = beats_from(&part, x0, ns0, r.click_level)?;
        if let Some(u) = r.click_until {
            beats.until_ns = Some(beats.until_ns.map_or(u, |e| e.min(u)));
        }
        Some(beats)
    }

    /// The playhead scrubbed from `from` to `to`: a beat line crossed clicks once (the bar's
    /// first accented), as soft as the scrubbed notes (the damper).
    pub(super) fn room_click_scrub(&mut self, from: f64, to: f64) {
        let r = &self.room;
        if !r.metronome || r.advancing() {
            return;
        }
        let Some(part) = r.click_part() else { return };
        let c = part.clock;
        let Some(t) = crossed_beat(&c, from, to).filter(|t| *t >= c.t0 && *t >= part.from && *t < part.to) else { return };
        let Some(p) = Scoped::alt(&self.player) else { return };
        let accent = c.accent(c.beats_at(t).round() as i64);
        p.click_shot(accent, (r.click_level * r.scrub_vel).clamp(0.0, 1.0));
        super::trace::say(format_args!("click: one scrubbed ({}) on {}", if accent { "accent" } else { "beat" }, super::trace::who(p)));
        self.room.click_shots += 1;
    }

    /// The pendulum's angle now: the timeline's position on the click's clock (still while off).
    pub(super) fn room_swing(&self) -> f32 {
        let r = &self.room;
        if !r.metronome {
            return 0.0;
        }
        swing_at(&r.click_clock().unwrap_or_else(|| r.music()), r.beat_head())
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
    fn the_beats_are_the_parts_beat_lines_from_the_playhead_on_at_the_moments_they_are_heard() {
        let part = Part { clock: clock(), from: f64::NEG_INFINITY, to: f64::INFINITY };
        // The playhead at 3.25 s is heard at 10 s on the output clock: the next line (3.5 s, the
        // sixth beat: beat 2 of its bar) a quarter of a second on.
        let b = beats_from(&part, 3.25, 10_000_000_000, 0.7).unwrap();
        assert_eq!((b.origin_ns, b.period_ns, b.bar, b.phase, b.until_ns), (10_250_000_000, 500_000_000, 4, 1, None));
        // On a line: that one. Later from the same clock: the same beats, so nothing is set again.
        let on = beats_from(&part, 3.0, 9_750_000_000, 0.7).unwrap();
        assert_eq!((on.origin_ns, on.phase), (9_750_000_000, 0));
        assert!(on.same(&b, SAME_NS) && b.same(&beats_from(&part, 7.9, 14_650_000_000, 0.7).unwrap(), SAME_NS));
        // Before bar 1 the first is bar 1's; a part's end ends them; a part begun later begins them.
        assert_eq!(beats_from(&part, 0.2, 0, 0.7).unwrap().origin_ns, 800_000_000);
        let ends = beats_from(&Part { to: 4.25, ..part }, 3.25, 10_000_000_000, 0.7).unwrap();
        assert_eq!(ends.until_ns, Some(11_000_000_000));
        assert_eq!(beats_from(&Part { to: 3.4, ..part }, 3.25, 10_000_000_000, 0.7), None, "no line left in the part");
        let later = beats_from(&Part { from: 2.2, ..part }, 1.6, 5_000_000_000, 0.7).unwrap();
        assert_eq!((later.origin_ns, later.phase), (5_900_000_000, 3), "the first line in the part: 2.5 s");
    }
}
