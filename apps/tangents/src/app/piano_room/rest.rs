//! Rests: no long silences in the roll when the player takes a break.
//!
//! When nothing has been played for [`REST_AFTER`] seconds (no key down, the sustain pedal up,
//! no note of the roll still held, no file, code or capture playing), the live timeline stands
//! still where that quiet reached [`REST_AFTER`]: the roll stops moving (and asks for no frames
//! for it). The next note played (by hand, a device, the code or a file) runs it again, the note
//! where it stood, sounding as ever; so a break of any length leaves at most about
//! [`REST_AFTER`] seconds of silence in the roll.
//!
//! - **Off the grid** the whole rest is left out of the timeline.
//! - **On the grid** (the part at the rest is played to the metronome, see `grid`) only whole
//!   bars of it are left out: the note lands where the click is in the bar (within a bar after
//!   where the timeline stood), so the bars and beats drawn stay those the click was heard on.
//!   The click itself runs on through the rest as it was (nothing of it is set again).
//! - **The capture** keeps the timeline as it is drawn: what is played after a rest is kept at
//!   its place after it (a capture read again shows the same roll), with a `rest` line saying
//!   where and how much real time was left out (see `capture`).
//!
//! The room's real clock (`RoomState::real`) runs on through a rest: the keys, the candles and
//! the roll mods move on it, the pendulum swings with the click.

use std::time::Instant;

use super::capture::Line;
use super::{RoomState, Tangents};

/// Quiet this long (seconds): the live timeline rests till the next note.
pub const REST_AFTER: f64 = 5.0;

impl RoomState {
    /// The room's real clock at `at` (seconds since it opened, the rests' time and all).
    pub(super) fn real_at(&self, at: Instant) -> f64 {
        self.since.map_or(f64::from(self.real), |s| at.saturating_duration_since(s).as_secs_f64())
    }

    /// Whether anything is being played: a key or the sustain pedal down, a note of the live
    /// roll not let go, a file, the code or a capture playing, the pane in hand or gliding.
    pub(super) fn playing_now(&self) -> bool {
        let held = |r: &super::FloatRoll| r.bars.iter().rev().any(|b| b.end.is_none());
        self.playing_back()
            || self.replay.as_ref().is_some_and(|p| !p.paused())
            || self.hold.is_some()
            || self.glide.moving()
            || self.link.pedal() >= 64
            || self.sound.as_ref().is_some_and(|s| !s.held().is_empty())
            || held(&self.roll)
            || self.live.as_ref().is_some_and(held)
    }

    /// Looked at the real time `raw` (`played`: something was just played): from when it is
    /// quiet.
    pub(super) fn stir(&mut self, raw: f64, played: bool) {
        if self.playing_now() {
            (self.quiet, self.stirred) = (None, true);
        } else if played || (self.stirred && self.quiet.is_none()) {
            self.quiet = Some(self.quiet.map_or(raw, |q| q.max(raw)));
            self.stirred = true;
        }
    }

    /// At the real time `raw`: quiet long enough, the timeline rests where the quiet reached
    /// [`REST_AFTER`] (found late if nothing looked in between: the same place).
    pub(super) fn settle(&mut self, raw: f64) {
        let Some(q) = self.quiet.filter(|q| self.rest.is_none() && raw - q >= REST_AFTER) else { return };
        let p = q + REST_AFTER - self.skip;
        self.rest = Some(p);
        self.time = p as f32;
    }

    /// The timeline runs again at the real time `raw`: the rest left out of it (whole bars of
    /// it where it is on the grid). Where it stood and the seconds left out.
    pub(super) fn resume(&mut self, raw: f64) -> Option<(f64, f64)> {
        let p = self.rest.take()?;
        let gap = (raw - self.skip - p).max(0.0);
        let regions = self.live_regions.as_ref().unwrap_or(&self.regions);
        let clock = match regions.at(p) {
            Some((r, _)) => r.clock,
            None => self.metronome.then(|| self.music()),
        };
        let left = match clock {
            Some(c) => (gap / c.bar_len()).floor() * c.bar_len(),
            None => gap,
        };
        self.skip += left;
        self.time = (raw - self.skip).max(p) as f32;
        Some((p, left))
    }

    /// Where the click's count is now on the live timeline: through a rest it runs on (the
    /// pendulum swings with the click), else the playhead.
    pub(super) fn beat_head(&self) -> f64 {
        if self.rest.is_some() && self.live() { self.beat_now() } else { self.head() }
    }

    /// The live timeline's time now as the click counts it (running on through a rest).
    pub(super) fn beat_now(&self) -> f64 {
        if self.rest.is_some() { f64::from(self.real) - self.skip } else { f64::from(self.time) }
    }
}

impl Tangents {
    /// Every tick: a rest begun; a file or the code playing runs the timeline again.
    pub(super) fn room_rest_tick(&mut self, now: Instant) {
        let raw = self.room.real_at(now);
        self.room.settle(raw);
        if self.room.playing_back() {
            self.room_resume(raw);
        }
        self.room.stir(raw, false);
    }

    /// The timeline runs again at the real time `raw` (see [`RoomState::resume`]): the rest kept
    /// in the capture.
    pub(super) fn room_resume(&mut self, raw: f64) {
        let Some((t, secs)) = self.room.resume(raw) else { return };
        super::trace::say(format_args!("rest: the timeline runs again at {t:.3} s, {secs:.3} s left out"));
        if self.room.capture.path.is_some() && secs > 0.0 {
            self.room_put(&Line::Rest { t: (t * 1e4).round() / 1e4, secs: (secs * 1e4).round() / 1e4 });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::sound::FROM_HAND;
    use super::super::{RoomMsg, capture};
    use super::*;
    use crate::app::{Message, Projects};
    use crate::ui::room3d::Input;
    use std::time::Duration;

    const BASE: u64 = 1_000_000_000_000;

    fn booted(root: &std::path::Path) -> Tangents {
        crate::piano_samples::ensure(true);
        let (studio, projects, _) = Projects::boot(Some(crate::model::project::Store::new(root.to_path_buf())));
        let mut a = Tangents::with(studio, projects);
        a.dialogs = false;
        let _ = a.update(Message::Room(RoomMsg::Enter));
        a.finish_slide();
        a
    }

    /// The room's real clock put at `t` (it stamps what is played; the output's with it), and a
    /// tick there.
    fn at(a: &mut Tangents, t: f64) {
        let now = Instant::now();
        a.room.since = now.checked_sub(Duration::from_secs_f64(t));
        (a.room.out_base, a.room.out_now) = (Some(BASE), Some(BASE + (t * 1e9) as u64));
        a.room_tick(now);
    }

    fn room(a: &mut Tangents, m: RoomMsg) {
        let _ = a.update(Message::Room(m));
    }

    /// A key down at `t`, let go `len` later.
    fn play(a: &mut Tangents, t: f64, pitch: u8, len: f64) {
        at(a, t);
        room(a, RoomMsg::Pointer(Input::Down(pitch, 90)));
        a.room_heard();
        at(a, t + len / 2.0);
        at(a, t + len);
        room(a, RoomMsg::Pointer(Input::Up(pitch)));
        a.room_heard();
        at(a, t + len);
    }

    fn starts(a: &Tangents) -> Vec<f64> {
        a.room.roll.bars.iter().map(|b| (b.start * 1000.0).round() / 1000.0).collect()
    }

    #[test]
    fn a_short_break_is_kept_a_long_one_leaves_rest_after_seconds_of_it() {
        let root = crate::tempdir::TempDir::new("tangents-room-rest");
        let mut a = booted(&root);
        at(&mut a, 0.0);
        play(&mut a, 1.0, 60, 0.5);
        play(&mut a, 5.5, 62, 0.5);
        assert_eq!(starts(&a), vec![1.0, 5.5], "a 4 s gap is kept");
        // A minute's break, looked at now and then: the roll stands where the quiet reached 5 s.
        for t in [8.0, 11.5, 30.0, 66.0] {
            at(&mut a, t);
        }
        assert!((a.room.time - 11.0).abs() < 1e-3, "the roll stands still at the stop: {}", a.room.time);
        assert!(!a.room.roll_moving(1000.0), "and asks for no frames for it");
        assert!(a.room.real >= 66.0, "the room's own clock runs on");
        play(&mut a, 66.0, 64, 0.5);
        assert_eq!(starts(&a), vec![1.0, 5.5, 11.0], "the note where it stood");
        assert!((a.room.time - 11.5).abs() < 1e-3, "and on from there: {}", a.room.time);
        // Nothing looked at in the break (no frames): the same.
        let mut b = booted(&root);
        at(&mut b, 0.0);
        play(&mut b, 1.0, 60, 0.5);
        play(&mut b, 70.0, 62, 0.5);
        assert_eq!(starts(&b), vec![1.0, 6.5]);
    }

    #[test]
    fn a_key_or_the_pedal_held_through_a_break_is_no_rest() {
        let root = crate::tempdir::TempDir::new("tangents-room-rest-held");
        let mut a = booted(&root);
        at(&mut a, 0.0);
        play(&mut a, 1.0, 60, 30.0);
        play(&mut a, 32.0, 62, 0.5);
        assert_eq!(starts(&a), vec![1.0, 32.0], "a key held 30 s: no rest");
        // The sustain pedal down 30 s, nothing else played.
        let mut b = booted(&root);
        at(&mut b, 0.0);
        play(&mut b, 1.0, 60, 0.5);
        at(&mut b, 2.0);
        b.room.link.set_pedal(127);
        b.room.link.tap(FROM_HAND, 0xB0, 64, 127);
        b.room_heard();
        for t in [10.0, 20.0, 32.0] {
            at(&mut b, t);
        }
        b.room.link.set_pedal(0);
        b.room.link.tap(FROM_HAND, 0xB0, 64, 0);
        b.room_heard();
        play(&mut b, 33.0, 62, 0.5);
        assert_eq!(starts(&b), vec![1.0, 33.0], "the pedal down 30 s: no rest");
    }

    #[test]
    fn on_the_grid_whole_bars_are_left_out_so_notes_played_on_the_click_sit_on_its_lines() {
        let root = crate::tempdir::TempDir::new("tangents-room-rest-grid");
        let mut a = booted(&root);
        at(&mut a, 0.0);
        room(&mut a, RoomMsg::Bpm("120".into()));
        room(&mut a, RoomMsg::Meter(Some(4), Some(4)));
        room(&mut a, RoomMsg::Metronome(true));
        at(&mut a, 0.0);
        let c = a.room.click_clock().expect("on the grid");
        let beat = c.beat_len();
        play(&mut a, c.t0 + 2.0 * beat, 60, 0.2);
        let click = a.room.click;
        // A long break with the click running, then played on it again.
        for t in [10.0, 47.3] {
            at(&mut a, t);
        }
        let stop = f64::from(a.room.time);
        assert!((stop - (c.t0 + 2.0 * beat + 5.2)).abs() < 1e-3, "stood still 5 s after the last let go: {stop}");
        let k = ((100.0 - c.t0) / beat).ceil();
        for i in 0..3 {
            play(&mut a, c.t0 + (k + f64::from(i)) * beat, 62 + i as u8, 0.2);
        }
        let got = starts(&a);
        assert_eq!(got.len(), 4, "{got:?}");
        for (i, t) in got[1..].iter().enumerate() {
            let b = c.beats_at(*t);
            assert!((b - b.round()).abs() < 1e-3, "{t} on a beat line ({got:?})");
            // The same beat of the bar as the click it was played on.
            let heard = k + i as f64;
            assert_eq!((b.round() - heard).rem_euclid(f64::from(c.num)), 0.0, "{t}: beat {heard} of the click ({got:?})");
        }
        assert!(got[1] >= stop - 1e-3 && got[1] < stop + c.bar_len(), "within a bar of the stop: {got:?}");
        let bars = a.room.skip / c.bar_len();
        assert!(bars > 10.0 && (bars - bars.round()).abs() < 1e-6, "whole bars left out: {bars}");
        if let (Some(x), Some(y)) = (click, a.room.click) {
            assert!(x.same(&y, 2_000_000), "the click as it was: {x:?} {y:?}");
        }
    }

    #[test]
    fn a_capture_with_a_rest_reads_back_to_the_same_roll_and_old_ones_as_ever() {
        let root = crate::tempdir::TempDir::new("tangents-room-rest-capture");
        let mut a = booted(&root);
        at(&mut a, 0.0);
        play(&mut a, 1.0, 60, 0.5);
        for t in [10.0, 50.0] {
            at(&mut a, t);
        }
        play(&mut a, 60.0, 62, 0.5);
        play(&mut a, 61.0, 64, 0.5);
        let live = starts(&a);
        assert_eq!(live, vec![1.0, 6.5, 7.5]);
        a.room_capture_flush();
        let path = a.room.capture.path.clone().expect("a capture");
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(text.contains(r#"{"k":"rest","t":6.5,"secs":53.5}"#), "{text}");
        let read = capture::read(&capture::lines(&text));
        let back: Vec<f64> = read.bars.iter().map(|b| (b.start * 1000.0).round() / 1000.0).collect();
        assert_eq!(back, live, "the same roll");
        // Loaded from the list: the same.
        room(&mut a, RoomMsg::CaptureLoad(path.clone()));
        assert_eq!(starts(&a), live);
        // One made before rests: as ever.
        let old = "{\"k\":\"on\",\"t\":1.0,\"p\":60,\"v\":90,\"src\":\"hand\"}\n{\"k\":\"off\",\"t\":1.5,\"p\":60,\"src\":\"hand\"}\n{\"k\":\"on\",\"t\":70.0,\"p\":62,\"v\":90,\"src\":\"hand\"}\n";
        let r = capture::read(&capture::lines(old));
        assert_eq!(r.bars.iter().map(|b| b.start).collect::<Vec<_>>(), vec![1.0, 70.0]);
    }
}
