//! The bottom roll's time: a pane of glass on lubricant. The roll shows a timeline (a midi
//! file's notes, or what was played in the room, see `capture`) running past a thin playhead
//! (by default in the middle): what is to come on the right, what was on the left. Dragged
//! sideways anywhere, the pane moves time under the playhead; let go, it glides on with the
//! speed it was let go at (taken from the last [`FLICK_WINDOW`] of motion) and slows with very
//! little friction (to a tenth in [`TENTH`] seconds), a press catching it at once. Under
//! [`STOP_PX`] points a second it stops, and the room goes idle.
//!
//! While the pane is dragged or glides, every note whose start crosses the playhead (either way)
//! sounds through the room's instrument: struck at the crossing, its velocity scaled by the
//! scrub velocity damper, let go after its written length at the scrub's speed (within
//! [`SCRUB_MIN`] … [`SCRUB_MAX`] s); at most [`SCRUB_VOICES`] sound at once (more are left out).
//!
//! All pure: the app gives it the times.

/// The roll's zoom at first (points a second: the old floating roll's speed) and its bounds.
pub const ZOOM: f32 = 60.0;
pub const ZOOM_MIN: f32 = 2.0;
pub const ZOOM_MAX: f32 = 800.0;
/// The playhead's place at first: the roll's middle (a share of its width).
pub const PLAYHEAD: f32 = 0.5;
/// How near the playhead a press grabs it (points either side).
pub const HEAD_GRAB: f32 = 5.0;
/// The glide's friction: its speed falls to a tenth in this many seconds.
pub const TENTH: f64 = 2.5;
/// The motion a flick's speed is taken from (seconds before the release).
pub const FLICK_WINDOW: f64 = 0.08;
/// A glide slower than this (points a second) stops.
pub const STOP_PX: f64 = 4.0;
/// The fastest a glide starts (points a second).
pub const MAX_PX: f64 = 40_000.0;
/// The most notes a scrub sounds at once, and how short and long each sounds (seconds).
pub const SCRUB_VOICES: usize = 32;
pub const SCRUB_MIN: f64 = 0.03;
pub const SCRUB_MAX: f64 = 4.0;
/// The scrub velocity damper at first (a share of each note's velocity).
pub const DAMPER: f32 = 0.5;

/// The glide's time constant (seconds).
pub fn tau() -> f64 {
    TENTH / std::f64::consts::LN_10
}

/// The zoom slider's place (0 … 1, logarithmic) for zoom `z`, and back.
pub fn zoom_pos(z: f32) -> f32 {
    ((z.clamp(ZOOM_MIN, ZOOM_MAX) / ZOOM_MIN).ln() / (ZOOM_MAX / ZOOM_MIN).ln()).clamp(0.0, 1.0)
}

pub fn zoom_at(p: f32) -> f32 {
    ZOOM_MIN * (ZOOM_MAX / ZOOM_MIN).powf(p.clamp(0.0, 1.0))
}

/// Where time `t` is drawn across a roll `w` wide: the playhead (at `ph` of the width) shows
/// `head`, `zoom` points a second.
pub fn x_of(t: f64, head: f64, zoom: f32, ph: f32, w: f32) -> f32 {
    ph * w + ((t - head) * f64::from(zoom)) as f32
}

/// The time at `x` (the inverse of [`x_of`]).
pub fn t_at(x: f32, head: f64, zoom: f32, ph: f32, w: f32) -> f64 {
    head + f64::from(x - ph * w) / f64::from(zoom.max(1e-3))
}

/// The time shown across the roll: from its left edge to its right.
pub fn window(head: f64, zoom: f32, ph: f32, w: f32) -> (f64, f64) {
    (t_at(0.0, head, zoom, ph, w), t_at(w, head, zoom, ph, w))
}

/// The pane in the pointer's hold: where it was grabbed (x) and what the playhead showed then,
/// and the motion so far (real seconds, time at the playhead).
#[derive(Debug, Clone, PartialEq)]
pub struct Hold {
    pub x0: f32,
    pub head0: f64,
    pub samples: Vec<(f64, f64)>,
}

impl Hold {
    pub fn new(x0: f32, head0: f64, now: f64) -> Hold {
        Hold { x0, head0, samples: vec![(now, head0)] }
    }

    /// The pointer at `x` at `now`: the time the playhead shows (a glass pane: what was under
    /// the pointer stays under it).
    pub fn moved(&mut self, x: f32, zoom: f32, now: f64) -> f64 {
        let head = self.head0 - f64::from(x - self.x0) / f64::from(zoom.max(1e-3));
        self.samples.push((now, head));
        // Only the latest motion counts for a flick.
        let keep = now - 4.0 * FLICK_WINDOW;
        let first = self.samples.partition_point(|s| s.0 < keep);
        if first > 0 && self.samples.len() > 2 {
            self.samples.drain(..first.min(self.samples.len() - 2));
        }
        head
    }

    /// The speed it is let go at, at `now` (time a second): the motion over the last
    /// [`FLICK_WINDOW`]; none if the pointer stood still that long.
    pub fn release(&self, now: f64, zoom: f32) -> f64 {
        let recent: Vec<&(f64, f64)> = self.samples.iter().filter(|s| s.0 >= now - FLICK_WINDOW).collect();
        let (Some(a), Some(b)) = (recent.first(), recent.last()) else { return 0.0 };
        if recent.len() < 2 || b.0 - a.0 <= 1e-4 {
            return 0.0;
        }
        let v = (b.1 - a.1) / (b.0 - a.0).max(0.008);
        let cap = MAX_PX / f64::from(zoom.max(1e-3));
        v.clamp(-cap, cap)
    }
}

/// The pane gliding: its speed (time a second at the playhead; 0 still).
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Glide {
    pub v: f64,
}

impl Glide {
    /// `dt` seconds of the glide: how far it moved (the exact integral of the decaying speed);
    /// slower than [`STOP_PX`] at `zoom`, it stops.
    pub fn step(&mut self, dt: f64, zoom: f32) -> f64 {
        if self.v == 0.0 {
            return 0.0;
        }
        let tau = tau();
        let k = (-dt.max(0.0) / tau).exp();
        let d = self.v * tau * (1.0 - k);
        self.v *= k;
        if self.v.abs() * f64::from(zoom) < STOP_PX {
            self.v = 0.0;
        }
        d
    }

    pub fn moving(&self) -> bool {
        self.v != 0.0
    }

    /// How far a glide at `v` goes before it stops (about: the friction's whole integral).
    #[cfg(test)]
    pub fn reach(v: f64) -> f64 {
        v * tau()
    }
}

/// The notes among `starts` ((index, start)) whose start the playhead crosses going from `from`
/// to `to`: forward those in (from, to], back those in [to, from).
pub fn crossings(starts: impl Iterator<Item = (usize, f64)>, from: f64, to: f64) -> Vec<usize> {
    if to > from {
        starts.filter(|&(_, s)| s > from && s <= to).map(|s| s.0).collect()
    } else if to < from {
        starts.filter(|&(_, s)| s >= to && s < from).map(|s| s.0).collect()
    } else {
        Vec::new()
    }
}

/// How long a note `len` seconds long sounds when scrubbed at `speed` (time a second).
pub fn scrub_len(len: f64, speed: f64) -> f64 {
    (len.max(0.0) / speed.abs().max(1e-6)).clamp(SCRUB_MIN, SCRUB_MAX)
}

/// A scrubbed note's velocity: `vel` scaled by the damper (at least 1).
pub fn damped(vel: u8, damper: f32) -> u8 {
    (f32::from(vel) * damper.clamp(0.0, 1.0)).round().clamp(1.0, 127.0) as u8
}

/// What a strike does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Strike {
    /// A new voice.
    New,
    /// The pitch sounds already: struck again (its end moved on).
    Again,
    /// Over the cap: left out.
    Full,
}

/// The notes a scrub sounds: (pitch, when it is let go: real seconds).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Voices {
    pub on: Vec<(u8, f64)>,
}

impl Voices {
    pub fn strike(&mut self, pitch: u8, now: f64, len: f64) -> Strike {
        if let Some(v) = self.on.iter_mut().find(|v| v.0 == pitch) {
            v.1 = now + len;
            return Strike::Again;
        }
        if self.on.len() >= SCRUB_VOICES {
            return Strike::Full;
        }
        self.on.push((pitch, now + len));
        Strike::New
    }

    /// Those due to be let go by `now`.
    pub fn due(&mut self, now: f64) -> Vec<u8> {
        let mut out = Vec::new();
        self.on.retain(|v| {
            let keep = v.1 > now;
            if !keep {
                out.push(v.0);
            }
            keep
        });
        out
    }

    /// Every one, let go now.
    pub fn all(&mut self) -> Vec<u8> {
        self.on.drain(..).map(|v| v.0).collect()
    }

    pub fn is_empty(&self) -> bool {
        self.on.is_empty()
    }
}

/// "fit": the closest zoom at which all of the material (`from` … `to`) shows around the playhead
/// where it is (`head`; it does not move), on a roll `w` wide with the playhead at `ph`.
pub fn fit(from: f64, to: f64, head: f64, ph: f32, w: f32) -> f32 {
    let margin = 0.95;
    let left = (head - from).max(0.0);
    let right = (to - head).max(0.0);
    let mut z = f64::from(ZOOM_MAX);
    if left > 1e-6 {
        z = z.min(f64::from(ph * w) * margin / left);
    }
    if right > 1e-6 {
        z = z.min(f64::from((1.0 - ph) * w) * margin / right);
    }
    (z as f32).clamp(ZOOM_MIN, ZOOM_MAX)
}

/// Zoom `z` stepped by a wheel's `dy` (lines; up: closer).
pub fn wheel_zoom(z: f32, dy: f32) -> f32 {
    (z * 1.15f32.powf(dy)).clamp(ZOOM_MIN, ZOOM_MAX)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A flick: the pointer moved `px` points in `ms` milliseconds (in steps of 8 ms), then let go.
    fn flick(px: f32, ms: f64, zoom: f32) -> (Hold, f64) {
        let mut h = Hold::new(500.0, 10.0, 0.0);
        let steps = (ms / 8.0).ceil() as usize;
        let mut t = 0.0;
        for i in 1..=steps {
            t = i as f64 * ms / 1000.0 / steps as f64;
            h.moved(500.0 + px * i as f32 / steps as f32, zoom, t);
        }
        (h, t)
    }

    #[test]
    fn a_small_fast_flick_glides_far_and_a_slow_drag_hardly_at_all() {
        let zoom = ZOOM;
        // 60 points in 50 ms leftward: the pane moves on (time forward) at 1200 pt/s.
        let (h, t) = flick(-60.0, 50.0, zoom);
        let v = h.release(t, zoom);
        assert!((v * f64::from(zoom) - 1200.0).abs() < 1.0, "1200 pt/s forward: {}", v * f64::from(zoom));
        let mut g = Glide { v };
        let (mut went, mut secs) = (0.0, 0.0);
        while g.moving() && secs < 60.0 {
            went += g.step(1.0 / 60.0, zoom);
            secs += 1.0 / 60.0;
        }
        let px = went * f64::from(zoom);
        assert!(px > 1200.0, "a little flick travels far: {px:.0} pt (more than a 960 pt window)");
        assert!((px - Glide::reach(v) * f64::from(zoom)).abs() < 10.0, "as the friction's integral");
        assert!(secs > 4.0 && secs < 12.0, "long and slow to stop: {secs:.1} s");
        // A tenth of the speed after TENTH seconds.
        let mut g = Glide { v };
        for _ in 0..(TENTH * 600.0) as usize {
            g.step(1.0 / 600.0, zoom);
        }
        assert!((g.v / v - 0.1).abs() < 1e-3, "{}", g.v / v);
        // The pointer stood still before letting go: no glide.
        let (h, t) = flick(-60.0, 50.0, zoom);
        assert_eq!(h.release(t + 0.2, zoom), 0.0);
        // A slow drag: hardly any.
        let (h, t) = flick(-10.0, 400.0, zoom);
        assert!(h.release(t, zoom).abs() * f64::from(zoom) < 30.0);
        // Rightward: back in time.
        let (h, t) = flick(80.0, 40.0, zoom);
        assert!(h.release(t, zoom) < 0.0);
    }

    #[test]
    fn a_glide_stops_and_goes_idle_and_a_press_catches_it() {
        let mut g = Glide { v: 3.0 };
        let mut n = 0;
        while g.moving() {
            g.step(1.0 / 60.0, ZOOM);
            n += 1;
            assert!(n < 10_000);
        }
        assert_eq!(g.step(1.0, ZOOM), 0.0, "still: nothing moves");
        // Caught: a hold from where it is now, no jump.
        let mut g = Glide { v: 3.0 };
        let d = g.step(0.1, ZOOM);
        let mut h = Hold::new(300.0, 10.0 + d, 0.0);
        g = Glide::default();
        assert!(!g.moving());
        assert_eq!(h.moved(300.0, ZOOM, 0.01), 10.0 + d);
    }

    #[test]
    fn a_drag_keeps_what_was_under_the_pointer_under_it() {
        let mut h = Hold::new(100.0, 5.0, 0.0);
        let head = h.moved(160.0, 60.0, 0.1);
        assert!((head - 4.0).abs() < 1e-9, "dragged right a second's worth: a second back");
        let w = 800.0;
        assert!((x_of(5.0, head, 60.0, 0.5, w) - (400.0 + 60.0)).abs() < 1e-3);
        assert!((t_at(x_of(7.25, 3.0, 33.0, 0.3, w), 3.0, 33.0, 0.3, w) - 7.25).abs() < 1e-6);
    }

    #[test]
    fn starts_crossing_the_playhead_either_way_are_found_once() {
        let starts = [1.0, 2.0, 2.5, 4.0];
        let it = || starts.iter().copied().enumerate();
        assert_eq!(crossings(it(), 0.5, 2.5), vec![0, 1, 2]);
        assert_eq!(crossings(it(), 2.5, 3.9), Vec::<usize>::new(), "a start on the old place is not struck again");
        assert_eq!(crossings(it(), 4.5, 1.5), vec![1, 2, 3], "backward: at the start crossing too");
        assert_eq!(crossings(it(), 2.0, 2.0), Vec::<usize>::new());
    }

    #[test]
    fn scrubbed_notes_are_damped_timed_by_the_scrub_and_capped() {
        assert_eq!(damped(100, 0.5), 50);
        assert_eq!(damped(1, 0.0), 1);
        assert_eq!(damped(127, 1.0), 127);
        assert!((scrub_len(1.0, 2.0) - 0.5).abs() < 1e-9);
        assert_eq!(scrub_len(0.001, 1.0), SCRUB_MIN);
        assert_eq!(scrub_len(10.0, 0.1), SCRUB_MAX);
        let mut v = Voices::default();
        for p in 0..40u8 {
            let s = v.strike(p, 0.0, 0.5);
            assert_eq!(s, if usize::from(p) < SCRUB_VOICES { Strike::New } else { Strike::Full });
        }
        assert_eq!(v.strike(3, 0.2, 1.0), Strike::Again);
        let due = v.due(0.6);
        assert_eq!(due.len(), SCRUB_VOICES - 1, "all but the one struck again");
        assert_eq!(v.due(1.3), vec![3]);
        assert!(v.is_empty());
    }

    #[test]
    fn zoom_runs_on_a_log_slider_and_fit_shows_everything_around_the_playhead() {
        for z in [ZOOM_MIN, 60.0, ZOOM_MAX] {
            assert!((zoom_at(zoom_pos(z)) - z).abs() / z < 1e-4);
        }
        assert!(wheel_zoom(60.0, 1.0) > 60.0 && wheel_zoom(60.0, -1.0) < 60.0);
        let w = 1000.0;
        // A minute of material, the playhead at its end in the middle: the minute fills the left.
        let z = fit(0.0, 60.0, 60.0, 0.5, w);
        let (a, _) = window(60.0, z, 0.5, w);
        assert!(a <= 0.0 && a > -5.0, "{a}");
        // In the middle of a file: both sides show.
        let z = fit(0.0, 100.0, 30.0, 0.5, w);
        let (a, b) = window(30.0, z, 0.5, w);
        assert!(a <= 0.0 && b >= 100.0, "{a} {b}");
    }
}
