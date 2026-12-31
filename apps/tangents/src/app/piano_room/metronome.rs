//! The room's time: one tempo (the room's: the code plays at it, a file "fixed" plays at it, the
//! metronome counts it) and a time signature, kept in the prefs, set in the panel's "time & key"
//! beside the key.
//!
//! **The metronome** is a click on the output's own clock, on the room's player
//! (`soundcraft_playback::beats`: an accent on each bar's first beat, placed to the frame). It
//! asks nothing of that player's transport, which never runs in the room: switching it, moving
//! the playhead, a loop going round or a scrub cannot start, stop, seek or silence what the
//! piano sounds (see `sync`). The room's musical clock ([`Clock`]) counts its beats on the
//! room's clock from when it was switched on.
//!
//! **Parts on and off the grid.** What is played while the metronome is on is on its grid, what
//! is played while it is off is not: each part of the timeline keeps which it was, with its
//! tempo and signature (see `grid`). The switch, the tempo and the signature say how the
//! timeline goes on from now; they never change a part already played. Played again, a part on
//! the grid clicks on its own beats while the switch is on, a part off the grid never clicks.
//!
//! **Bars to loop.** Where the timeline is on the grid, the roll shows faint bar and beat lines
//! (a file's own while a file shows, whatever the switch says; those found in free playing where
//! it is off the grid, see `found`) and a thin strip along its top: dragged there, a range of whole bars
//! is chosen (a soft band with a handle at each end, dragged to move that end); a click on the
//! strip outside it clears it. A file, a capture played again, and the click loop it.

use super::roll::{GridLine, Phase};
use super::Tangents;
use crate::app::scoped::Scoped;

/// The room's tempo at first and its bounds (bpm), its signature at first, the click's level
/// at first (0 … 1), the denominators.
pub const BPM_MIN: f32 = 20.0;
pub const BPM_MAX: f32 = 300.0;
pub const METER: (u8, u8) = (4, 4);
pub const LEVEL: f32 = 0.7;
pub const DENOMINATORS: [u8; 4] = [2, 4, 8, 16];
/// The metronome's place on the floor at first (x, z): front right of the piano.
pub const AT: [f32; 2] = [0.62, 0.66];
/// The pendulum's swing either way (radians).
pub const SWING: f32 = 0.42;

/// The musical clock: `bpm` beats (each the signature's denominator) a minute, `num` to a bar,
/// bar 1 beat 1 at `t0` (seconds on the room's clock).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Clock {
    pub bpm: f64,
    pub num: u8,
    pub den: u8,
    pub t0: f64,
}

impl Clock {
    pub fn beat_len(&self) -> f64 {
        60.0 / self.bpm.max(1.0)
    }

    pub fn bar_len(&self) -> f64 {
        self.beat_len() * f64::from(self.num.max(1))
    }

    /// Beats since bar 1 beat 1 at `t`.
    pub fn beats_at(&self, t: f64) -> f64 {
        (t - self.t0) / self.beat_len()
    }

    /// The bar `t` falls in (0 the first).
    pub fn bar_at(&self, t: f64) -> i64 {
        (self.beats_at(t) / f64::from(self.num.max(1))).floor() as i64
    }

    pub fn bar_start(&self, k: i64) -> f64 {
        self.t0 + k as f64 * self.bar_len()
    }

    /// Bar and beat at `t`, each from 1 (as a count-in reads).
    pub fn position(&self, t: f64) -> (i64, u32) {
        let b = self.beats_at(t).floor() as i64;
        let n = i64::from(self.num.max(1));
        (b.div_euclid(n) + 1, u32::try_from(b.rem_euclid(n)).unwrap_or(0) + 1)
    }

    /// Whether beat `b` (counted from 0) is a bar's first (the accent).
    pub fn accent(&self, b: i64) -> bool {
        b.rem_euclid(i64::from(self.num.max(1))) == 0
    }

    /// The same beat at `t` on, at `bpm` (a tempo change keeps the count).
    pub fn retempo(&self, t: f64, bpm: f64) -> Clock {
        let beats = self.beats_at(t);
        let mut c = Clock { bpm, ..*self };
        c.t0 = t - beats * c.beat_len();
        c
    }

    /// The bar and beat lines from `a` to `b`: the beats only where they are `min` seconds
    /// apart or more (else the bars only); at most `max`.
    pub fn grid(&self, a: f64, b: f64, min: f64, max: usize) -> Vec<GridLine> {
        let beats = self.beat_len() >= min;
        let step = if beats { 1 } else { i64::from(self.num.max(1)) };
        let first = (self.beats_at(a) / step as f64).ceil() as i64 * step;
        let mut out = Vec::new();
        let mut k = first;
        while out.len() < max {
            let t = self.t0 + k as f64 * self.beat_len();
            if t > b {
                break;
            }
            out.push(GridLine { t, bar: self.accent(k), number: u32::try_from(k.div_euclid(i64::from(self.num.max(1))) + 1).unwrap_or(0) });
            k += step;
        }
        out
    }
}

/// The bar-strip's gesture: the bar pressed (its start and end), and which end of the band
/// is dragged (None: a new range from the bar pressed), whether it moved.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct StripDrag {
    pub bar: (f64, f64),
    pub edge: Option<bool>,
    pub moved: bool,
}

impl super::RoomState {
    /// The metronome's count begins at bar 1 now: at once while the room follows now, else when
    /// it does again (what is played back keeps its own grid meanwhile).
    pub fn count_from_now(&mut self) {
        if self.live() {
            self.clock_t0 = f64::from(self.time);
            self.count_due = false;
        } else {
            self.count_due = true;
        }
    }

    /// The room's musical clock now.
    pub fn music(&self) -> Clock {
        Clock { bpm: f64::from(self.code.bpm), num: self.meter.0, den: self.meter.1, t0: self.clock_t0 }
    }

    /// The bar `t` falls in, on the timeline shown: the file's own bars while a file shows,
    /// else the room's clock's.
    pub fn bar_of(&self, t: f64) -> (f64, f64) {
        if self.shows_file()
            && let Some(s) = &self.timed
        {
            let bars: Vec<f64> = s.beats.iter().filter(|b| b.1).map(|b| b.0).collect();
            if bars.len() >= 2 {
                let i = bars.partition_point(|b| *b <= t).saturating_sub(1);
                let len = bars.get(i + 1).map_or(bars[i] - bars[i.saturating_sub(1)], |n| n - bars[i]);
                return (bars[i], bars[i] + len.max(1e-3));
            }
        }
        let grid = if self.shows_file() { self.file_grid.at(t).and_then(|g| g.0.clock) } else { self.grid_at(t) };
        let c = match grid {
            Some(c) => c,
            None => match self.found_map().and_then(|m| m.bar_span(t)) {
                Some(span) => return span,
                None => self.music(),
            },
        };
        let k = c.bar_at(t);
        (c.bar_start(k), c.bar_start(k + 1))
    }

    /// Whether there are bars at `t` of the timeline shown: a file's (its own, whatever the
    /// switch says; one without beats: the metronome on), the grid's where it was played to the
    /// metronome, those found where it was not.
    pub fn bars_at(&self, t: f64) -> bool {
        if self.shows_file() {
            return self.file_bars();
        }
        self.grid_at(t).is_some() || self.found_map().is_some_and(|m| m.bar_span(t).is_some())
    }

    /// The grid at `t` of the timeline of what was played: the clock of the region there (see
    /// `grid`), none where it is off the grid. (Before the timeline has a region: as the
    /// metronome's switch says.)
    pub fn grid_at(&self, t: f64) -> Option<Clock> {
        match self.regions.at(t) {
            Some((r, _)) => r.clock,
            None => self.metronome.then(|| self.music()),
        }
    }

    /// Whether any part of the timeline of what was played is on the grid, any off it.
    pub fn any_grid(&self) -> bool {
        if self.regions.is_empty() { self.metronome } else { self.regions.any_grid() }
    }

    pub fn any_free(&self) -> bool {
        if self.regions.is_empty() { !self.metronome } else { self.regions.any_free() }
    }

    /// Whether a file shown has bars: its own grid (see `grid`: always, from its tempo and
    /// signature), or, one without beats, the room's while the metronome is on.
    pub fn file_bars(&self) -> bool {
        !self.file_grid.is_empty() || self.metronome
    }

    /// Whether the roll has bars now: a file's (see [`Self::file_bars`]); else the grid's where
    /// it was played to the metronome, or those found in free playing.
    pub fn has_bars(&self) -> bool {
        if self.shows_file() {
            return self.file_bars();
        }
        self.any_grid() || self.found_map().is_some()
    }

    /// The room follows now: this visit's timeline at its end, nothing played back, shown from
    /// elsewhere or scrubbed. Only then does the timeline's grid go on as the switch says.
    pub fn live(&self) -> bool {
        self.file.is_none() && self.replay.is_none() && self.view.is_none() && self.loaded.is_none() && !self.hold_on() && !self.glide.moving()
    }

    /// The bars chosen to loop, while there are bars and they belong to what is shown.
    pub fn loop_span(&self) -> Option<(f64, f64)> {
        self.band.filter(|_| self.has_bars() && self.band_file == self.shows_file())
    }
}

impl Tangents {
    /// The roll's bar and beat lines: the file's own beats while a file shows (whatever the
    /// switch says); else each part's own (see `grid`): the metronome's where it was played to it,
    /// whatever the switch says now, and those found where it was not.
    pub(super) fn room_grid(&self, w: f32) -> Vec<GridLine> {
        let r = &self.room;
        let (a, b) = super::timeline::window(r.head(), r.zoom, r.playhead, w);
        // Beats closer than 6 points: the bars only.
        let min = 6.0 / f64::from(r.zoom.max(1e-3));
        if r.shows_file() && !r.file_bars() {
            return Vec::new();
        }
        if r.shows_file()
            && let Some(s) = &r.timed
        {
            let mut bar = 0u32;
            let mut out = Vec::new();
            let dense = s.beats.windows(2).next().is_some_and(|w| w[1].0 - w[0].0 < min);
            for &(t, is_bar) in &s.beats {
                bar += u32::from(is_bar);
                if t >= a && t <= b && (is_bar || !dense) && out.len() < 2000 {
                    out.push(GridLine { t, bar: is_bar, number: bar.max(1) });
                }
            }
            return out;
        }
        let mut out = if r.regions.is_empty() {
            if r.metronome { r.music().grid(a, b, min, 2000) } else { Vec::new() }
        } else {
            r.regions.lines(a, b, min, 2000)
        };
        out.extend(r.found_grid(a, b, min));
        out.sort_by(|x, y| x.t.total_cmp(&y.t));
        out
    }

    pub(super) fn room_band(&self) -> Option<(f64, f64)> {
        self.room.loop_span()
    }

    pub(super) fn room_strip_on(&self) -> bool {
        self.room.has_bars()
    }

    /// The bar strip pressed, dragged, let go at `t` (see the module's words).
    pub(super) fn room_strip(&mut self, phase: Phase, t: f64) {
        if !self.room.has_bars() {
            return;
        }
        // A found bar line pressed (where the timeline is off the grid): dragged (see `found`).
        let free = !self.room.shows_file() && self.room.grid_at(t).is_none();
        if (self.room.found.drag.is_some() || (phase == Phase::Press && free)) && self.room_found_strip(phase, t) {
            return;
        }
        // No bars there (off the grid, none found): nothing to choose.
        if phase == Phase::Press && !self.room.bars_at(t) {
            return;
        }
        let r = &mut self.room;
        let bar = r.bar_of(t);
        match phase {
            Phase::Press => {
                // Near an end of the band (6 points): that end moves.
                let near = 6.0 / f64::from(r.zoom.max(1e-3));
                let edge = r.loop_span().and_then(|(a, b)| {
                    if (t - a).abs() <= near {
                        Some(false)
                    } else if (t - b).abs() <= near {
                        Some(true)
                    } else {
                        None
                    }
                });
                r.strip = Some(StripDrag { bar, edge, moved: false });
            }
            Phase::Drag => {
                let Some(d) = &mut r.strip else { return };
                let new = !d.moved && d.edge.is_none();
                d.moved = true;
                let d = *d;
                let span = match (d.edge, r.loop_span()) {
                    (Some(false), Some((_, b))) => (bar.0.min(b - 1e-3), b),
                    (Some(true), Some((a, _))) => (a, bar.1.max(a + 1e-3)),
                    _ => (d.bar.0.min(bar.0), d.bar.1.max(bar.1)),
                };
                let file = r.shows_file();
                (r.band, r.band_file) = (Some(span), file);
                if new {
                    // Other bars begin as they were played (see `moves`).
                    self.room_moves_end();
                }
                self.room_apply_loop();
            }
            Phase::Let => {
                let Some(d) = r.strip.take() else { return };
                // A click outside the band clears it (one inside leaves it).
                if !d.moved && d.edge.is_none() && !r.loop_span().is_some_and(|(a, b)| t >= a && t <= b) {
                    r.band = None;
                    self.room_apply_loop();
                }
            }
        }
    }

    pub(super) fn room_loop_span(&self) -> Option<(f64, f64)> {
        self.room.loop_span()
    }

    /// The bars chosen loop what plays: the file, a capture played again, and the click.
    pub(super) fn room_apply_loop(&mut self) {
        let span = self.room.loop_span();
        if let Some(f) = &self.room.file {
            f.set_loop(span);
        }
        if let Some(p) = &self.room.replay {
            p.set_loop(span);
        }
        self.room_click_sync();
    }

    /// The metronome switched on or off. Following now, the timeline goes on on its grid (a
    /// new count from bar 1 here) or off it from now; while something is played back or shown
    /// from elsewhere only its sound is switched (what was played keeps its grid; the timeline
    /// goes on as the switch says once it follows now again).
    pub(super) fn room_metronome(&mut self, on: bool) {
        let r = &mut self.room;
        if r.metronome == on {
            return;
        }
        r.metronome = on;
        super::trace::say(format_args!("metronome switched {} ({})", if on { "on" } else { "off" }, if r.live() { "following now" } else { "playing back: its sound only" }));
        // A file's own bars stay whatever the switch says (it only sounds the click); those of
        // one without beats come and go with it: chosen on them, they go.
        if r.shows_file() && r.file_grid.is_empty() {
            r.band = None;
        }
        if on {
            r.count_from_now();
        }
        self.room_click();
        self.room_apply_loop();
        self.room_save_prefs();
    }

    /// The click as the room says: its document takes the tempo and signature (for what of its
    /// instrument and effects follows the tempo), the click its beats (see `sync`).
    pub(super) fn room_click(&mut self) {
        let (bpm, (num, den)) = (f64::from(self.room.code.bpm), self.room.meter);
        let Some(s) = Scoped::alt_mut(&mut self.studio) else { return };
        let mut changed = false;
        if (s.bpm() - bpm).abs() > 1e-6 {
            changed |= s.action("tempo", |s, k| s.set_tempo(k, bpm)).is_ok();
        }
        if s.meter() != (u32::from(num), u32::from(den)) {
            changed |= s.action("meter", |s, k| s.set_meter(k, u32::from(num), u32::from(den))).is_ok();
        }
        if changed {
            self.room_doc_heard();
        }
        self.room_click_sync();
    }

    /// The click stopped (the room left).
    pub(super) fn room_click_stop(&mut self) {
        if let Some(p) = Scoped::alt(&self.player) {
            p.set_beats(None);
            if self.room.click.take().is_some() {
                super::trace::say(format_args!("click: beats ended (the room left) on {}", super::trace::who(p)));
            }
        }
        self.room.click = None;
    }

    /// A tempo typed (in time & key or the code's field): taken when in bounds; the clock keeps
    /// its count, a file at the room's tempo is timed again, the click and the code follow.
    pub(super) fn room_bpm(&mut self, t: String) {
        let v = t.trim().parse::<f32>().ok().filter(|v| v.is_finite() && (BPM_MIN..=BPM_MAX).contains(v));
        self.room.code.bpm_text = t;
        let Some(v) = v else { return };
        let r = &mut self.room;
        let now = f64::from(r.time);
        r.clock_t0 = r.music().retempo(now, f64::from(v)).t0;
        r.code.bpm = v;
        self.room_retime();
        self.room_code_follow();
        self.room_click();
        self.room_apply_loop();
        self.room_save_prefs();
    }

    /// The time signature's numerator or denominator chosen.
    pub(super) fn room_meter(&mut self, num: Option<u8>, den: Option<u8>) {
        self.view.popup = None;
        let r = &mut self.room;
        r.meter = (num.unwrap_or(r.meter.0).clamp(1, 12), den.filter(|d| DENOMINATORS.contains(d)).unwrap_or(r.meter.1));
        // The count starts again from bar 1 here.
        r.count_from_now();
        self.room_click();
        self.room_apply_loop();
        self.room_save_prefs();
    }

    /// The click's level slider.
    pub(super) fn room_click_level(&mut self, i: crate::ui::range::RangeInput) {
        use crate::ui::range::RangeInput;
        let r = &mut self.room;
        match i {
            RangeInput::Drag(_, dn) => r.click_level = (r.click_level + dn).clamp(0.0, 1.0),
            RangeInput::Reset(_) => r.click_level = LEVEL,
            RangeInput::End(_) => {}
            RangeInput::Begin(_) | RangeInput::Context(..) => return,
        }
        if matches!(i, RangeInput::Reset(_) | RangeInput::End(_)) {
            self.room_save_prefs();
        }
        self.room_click();
    }
}

#[cfg(test)]
mod tests {
    use super::Clock;

    #[test]
    fn the_clock_counts_bars_and_beats_in_any_signature() {
        for (num, den, bpm) in [(4u8, 4u8, 120.0), (3, 4, 90.0), (6, 8, 180.0), (7, 8, 210.0), (5, 4, 100.0)] {
            let c = Clock { bpm, num, den, t0: 10.0 };
            let beat = 60.0 / bpm;
            assert_eq!(c.position(10.0), (1, 1), "{num}/{den}: bar 1 beat 1 at the start");
            assert_eq!(c.position(10.0 + beat * 1.5), (1, 2));
            assert_eq!(c.position(10.0 + beat * f64::from(num) + 1e-9), (2, 1), "{num}/{den}: the next bar after {num} beats");
            assert_eq!(c.position(10.0 - beat * 0.5), (0, num.into()), "before the start: the bar before, its last beat");
            assert!(c.accent(0) && c.accent(i64::from(num)) && !c.accent(1));
            assert!((c.bar_start(3) - (10.0 + 3.0 * beat * f64::from(num))).abs() < 1e-9);
            let g = c.grid(10.0, 10.0 + c.bar_len() * 2.0 - 1e-9, 0.0, 100);
            assert_eq!(g.len(), 2 * usize::from(num));
            assert!(g[0].bar && g[0].number == 1 && g[usize::from(num)].bar && g[usize::from(num)].number == 2);
            assert_eq!(g.iter().filter(|l| l.bar).count(), 2);
            // Too dense for beats: the bars only.
            assert!(c.grid(10.0, 10.0 + c.bar_len() * 4.0, beat * 2.0, 100).iter().all(|l| l.bar));
        }
    }

    #[test]
    fn a_tempo_change_keeps_the_count() {
        let c = Clock { bpm: 120.0, num: 4, den: 4, t0: 0.0 };
        let t = 3.25;
        let d = c.retempo(t, 60.0);
        assert!((d.beats_at(t) - c.beats_at(t)).abs() < 1e-9, "the same beat at the change");
        assert!((d.beats_at(t + 1.0) - c.beats_at(t) - 1.0).abs() < 1e-9, "a beat a second after it");
    }
}
