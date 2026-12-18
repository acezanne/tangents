//! The room's time: one tempo (the room's: the code plays at it, a file "fixed" plays at it, the
//! metronome counts it) and a time signature, kept in the prefs, set in the panel's "time & key"
//! beside the key.
//!
//! **The metronome** is the app's own click (the player's metronome, `soundcraft_mix`'s click:
//! an accent on each bar's first beat), on the room's own player: its document takes the room's
//! tempo, signature and click level, its transport runs while the metronome is on (nothing else
//! of the room's document plays), so the clicks are sample-accurate on that player's clock. The
//! room's musical clock ([`Clock`]) counts the same beats on the room's clock from when it was
//! switched on; while a capture plays again (or a file at the room's tempo: fixed, at 100 %),
//! the click is kept on the playhead's beat.
//!
//! **Bars to loop.** With the metronome on, the roll shows faint bar and beat lines (the file's
//! own while a file shows) and a thin strip along its top: dragged there, a range of whole bars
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
/// The click is moved onto the playhead's beat when this far off (seconds).
const SLIP: f64 = 0.03;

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

/// The click's level (0 … 1) as the click's volume (dB).
pub fn level_db(level: f32) -> f64 {
    f64::from(20.0 * level.clamp(0.001, 1.0).log10()).clamp(-60.0, 0.0)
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
        let c = self.music();
        let k = c.bar_at(t);
        (c.bar_start(k), c.bar_start(k + 1))
    }

    /// The bars chosen to loop, while the metronome is on and they belong to what is shown.
    pub fn loop_span(&self) -> Option<(f64, f64)> {
        self.band.filter(|_| self.metronome && self.band_file == self.shows_file())
    }
}

impl Tangents {
    /// The roll's bar and beat lines (the metronome on): the file's own beats while a file shows,
    /// else the room's clock's.
    pub(super) fn room_grid(&self, w: f32) -> Vec<GridLine> {
        let r = &self.room;
        if !r.metronome {
            return Vec::new();
        }
        let (a, b) = super::timeline::window(r.head(), r.zoom, r.playhead, w);
        // Beats closer than 6 points: the bars only.
        let min = 6.0 / f64::from(r.zoom.max(1e-3));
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
        r.music().grid(a, b, min, 2000)
    }

    pub(super) fn room_band(&self) -> Option<(f64, f64)> {
        self.room.loop_span()
    }

    pub(super) fn room_strip_on(&self) -> bool {
        self.room.metronome
    }

    /// The bar strip pressed, dragged, let go at `t` (see the module's words).
    pub(super) fn room_strip(&mut self, phase: Phase, t: f64) {
        let r = &mut self.room;
        if !r.metronome {
            return;
        }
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
                d.moved = true;
                let d = *d;
                let span = match (d.edge, r.loop_span()) {
                    (Some(false), Some((_, b))) => (bar.0.min(b - 1e-3), b),
                    (Some(true), Some((a, _))) => (a, bar.1.max(a + 1e-3)),
                    _ => (d.bar.0.min(bar.0), d.bar.1.max(bar.1)),
                };
                let file = r.shows_file();
                (r.band, r.band_file) = (Some(span), file);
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
        self.room_click_loop();
    }

    /// The click's player loops the bars chosen on the room's clock (a file's are its own: the
    /// click is kept on its beat by [`Self::room_click_follow`]).
    fn room_click_loop(&self) {
        let r = &self.room;
        let Some(p) = Scoped::alt(&self.player) else { return };
        if !r.metronome {
            return;
        }
        let rate = self.room_rate();
        let c = r.music();
        let span = r.loop_span().filter(|_| !r.shows_file()).map(|(a, b)| ((a - c.t0) * rate, (b - c.t0) * rate));
        p.set_loop(span.filter(|s| s.0 >= 0.0).map(|(a, b)| soundcraft_time::Range::new(a.round() as i64, b.round() as i64)));
    }

    /// The room's player's sample rate.
    fn room_rate(&self) -> f64 {
        Scoped::alt(&self.studio).map_or(48_000.0, |s| f64::from(s.engine.session().sample_rate.hz()))
    }

    /// The metronome switched on or off.
    pub(super) fn room_metronome(&mut self, on: bool) {
        let r = &mut self.room;
        if r.metronome == on {
            return;
        }
        r.metronome = on;
        if on {
            r.clock_t0 = f64::from(r.time);
        }
        self.room_click();
        self.room_apply_loop();
        self.room_save_prefs();
    }

    /// The click as the room says: its document takes the tempo, signature and level; its
    /// transport runs from the clock's place while the metronome is on.
    pub(super) fn room_click(&mut self) {
        let (bpm, (num, den), level, on) = (f64::from(self.room.code.bpm), self.room.meter, self.room.click_level, self.room.metronome);
        let Some(s) = Scoped::alt_mut(&mut self.studio) else { return };
        let mut changed = false;
        if (s.bpm() - bpm).abs() > 1e-6 {
            changed |= s.action("tempo", |s, k| s.set_tempo(k, bpm)).is_ok();
        }
        if s.meter() != (u32::from(num), u32::from(den)) {
            changed |= s.action("meter", |s, k| s.set_meter(k, u32::from(num), u32::from(den))).is_ok();
        }
        let db = level_db(level);
        if (s.engine.session().edit.value("click.volume_db", -6.0) - db).abs() > 1e-3 {
            changed |= s.action("click", |s, k| s.merged(k, "setup.click_countoff", &serde_json::json!({ "volume_db": db })).map(drop)).is_ok();
        }
        if changed {
            self.room_doc_heard();
        }
        let Some(p) = Scoped::alt(&self.player) else { return };
        p.set_click(Some(on));
        if on {
            let c = self.room.music();
            let from = ((f64::from(self.room.time) - c.t0).max(0.0) * self.room_rate()).round() as i64;
            p.play(from, None, None);
        } else {
            p.stop();
        }
    }

    /// The click stopped (the room left).
    pub(super) fn room_click_stop(&self) {
        if let Some(p) = Scoped::alt(&self.player) {
            p.set_click(Some(false));
            p.stop();
        }
    }

    /// While something plays back, the click kept on the playhead's beat (a capture's on the
    /// room's clock; a file's when it plays at the room's tempo: fixed, at 100 %).
    pub(super) fn room_click_follow(&self) {
        let r = &self.room;
        if !r.metronome {
            return;
        }
        let playing = r.file.as_ref().is_some_and(|f| !f.paused()) || r.replay.as_ref().is_some_and(|p| !p.paused());
        if !playing {
            return;
        }
        let want = if r.shows_file() {
            let Some(s) = r.timed.as_ref().filter(|_| r.midi_fixed && (r.speed() - 1.0).abs() < 1e-6) else { return };
            r.head() - s.beats.first().map_or(0.0, |b| b.0)
        } else {
            r.head() - r.music().t0
        };
        let Some(p) = Scoped::alt(&self.player) else { return };
        let rate = self.room_rate();
        let at = p.position() as f64 / rate;
        if want >= 0.0 && (at - want).abs() > SLIP {
            p.locate((want * rate).round() as i64);
        }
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
        r.clock_t0 = f64::from(r.time);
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

    /// The pendulum's angle now (radians; still while off): at an end of its swing on each beat.
    pub(super) fn room_swing(&self) -> f32 {
        let r = &self.room;
        if !r.metronome {
            return 0.0;
        }
        let beats = r.music().beats_at(f64::from(r.time));
        SWING * (std::f64::consts::PI * beats).cos() as f32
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
        assert_eq!(super::level_db(1.0), 0.0);
        assert!((super::level_db(0.5) + 6.02).abs() < 0.01);
    }
}
