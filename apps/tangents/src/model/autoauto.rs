//! Auto-automate™, the arithmetic (pure, unit tested; the app side is `app::autoauto`, the
//! lane's drawing `ui::scope_lane`).
//!
//! **A capture** ([`Capture`]) is what one control did by hand: one trace (a slider) or two (an
//! xy pad: across, up), each a list of (beat, travel 0…1). Beats are quarter notes counted from
//! the first movement (0). Its **origin** is where that first movement was on the song (beats
//! from the arrangement's start, as the transport played it; 0 when stopped: a free clock starts
//! on a bar line at the first movement), so the raster and a loop picked from it line up with
//! the song's beats and bars. The lane shows the capture from the bar line at or before the
//! first movement ([`Capture::span`]); before the first movement it holds where the control
//! rested. A capture stops growing at [`CAP_BARS`] bars.
//!
//! **Played song positions** wrap at the arrangement loop; [`Unwrap`] turns them into a beat
//! count that goes straight on through the wraps.
//!
//! **The raster** ([`ticks`]): a tick per beat unit along the top edge and per bar along the
//! bottom, every one placed where the song has it; when neighbours would come closer than
//! [`MIN_TICK_PX`] only every 2nd, 4th, 8th … is kept.
//!
//! **A region** ([`Region`]): the loop picked on the lane, snapped to the song's beats (picked
//! on the top edge) or bars (the bottom edge); its ends and its body move on the same grid (or
//! freely), kept inside the capture's span.
//!
//! **As a loop** ([`Loop`]): the region's piece of each trace, played over and over, every
//! cycle starting where the song is at the region's start plus whole cycles. In the matrix it is
//! a curve (x 0…1 across one cycle) on a row whose cycle is the region's length (see
//! `model::matrix::Cycle`).
//!
//! **Stepped axes** ([`Capture::steps`]): a choice, a switch, a stepper is kept in whole steps
//! (travel `i / n` of `n` steps): each value pushed is snapped to its step, with hysteresis
//! ([`snap_step`]) so a hand or a controller resting near a boundary does not flutter; between
//! points it holds (stairs, no gliding), on the lane and in the loop a keep makes.

/// A capture stops growing at this many bars.
pub const CAP_BARS: f64 = 64.0;
/// Ticks closer than this (points) are thinned.
pub const MIN_TICK_PX: f32 = 4.0;
/// The shortest loop a free (alt) handle drag can leave, in beats.
pub const MIN_FREE: f64 = 1.0 / 16.0;

/// Song positions (beats, wrapping at the arrangement's loop of `len` beats) as a count that
/// goes straight on.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Unwrap {
    pub len: f64,
    last: Option<f64>,
    wraps: f64,
}

impl Unwrap {
    pub fn new(len: f64) -> Unwrap {
        Unwrap { len: len.max(1e-9), last: None, wraps: 0.0 }
    }

    /// The position `pos` (0 … len) as beats since the arrangement's start, wraps counted: a
    /// jump back of more than half the loop is a wrap.
    pub fn beats(&mut self, pos: f64) -> f64 {
        if let Some(last) = self.last
            && pos < last - self.len / 2.0
        {
            self.wraps += self.len;
        }
        self.last = Some(pos);
        pos + self.wraps
    }
}

/// One control's movement by hand (see the module notes).
#[derive(Clone, Debug, PartialEq)]
pub struct Capture {
    /// 1 (a slider) or 2 (an xy pad: across, up).
    pub axes: usize,
    /// (beat, travel per axis), beats going forward from the first movement (0).
    pub points: Vec<(f64, [f32; 2])>,
    /// Where it rested before the first movement.
    pub rest: [f32; 2],
    /// The song's beat at the first movement (0: stopped, a free clock on a bar line).
    pub origin: f64,
    /// Whether the song played (bar numbers are shown then).
    pub playing: bool,
    /// The arrangement's length (beats), bar numbers counted within it.
    pub song: f64,
    /// A bar, and the beat unit (the grid's: a quarter, or the meter's), in quarter notes.
    pub bar: f64,
    pub beat: f64,
    /// The cap was reached: it stopped growing.
    pub full: bool,
    /// Per axis: 0 (continuous) or its number of steps `n` (values at travel `i / n`).
    pub steps: [u32; 2],
}

impl Capture {
    pub fn new(axes: usize, rest: [f32; 2], origin: f64, playing: bool, song: f64, bar: f64, beat: f64) -> Capture {
        let axes = axes.clamp(1, 2);
        Capture { axes, points: Vec::new(), rest, origin, playing, song: song.max(1e-9), bar: bar.max(1e-6), beat: beat.max(1e-6), full: false, steps: [0; 2] }
    }

    /// The same, axis `axis` kept in `n` whole steps (0: continuous); its rest snapped.
    pub fn stepped(mut self, axis: usize, n: u32) -> Capture {
        let k = axis.min(1);
        self.steps[k] = n;
        self.rest[k] = snap_step(self.rest[k], n, None);
        self
    }

    /// Whether axis `axis` is kept in whole steps.
    pub fn is_stepped(&self, axis: usize) -> bool {
        self.steps[axis.min(1)] > 0
    }

    /// The values `v` at beat `at` (forward only: earlier is ignored, the same beat replaces).
    /// False once full (nothing more is kept).
    pub fn push(&mut self, at: f64, v: [f32; 2]) -> bool {
        if self.full {
            return false;
        }
        if at > CAP_BARS * self.bar {
            self.full = true;
            return false;
        }
        let mut v = v.map(|x| x.clamp(0.0, 1.0));
        // A stepped axis: its whole step, held near a boundary (against the last one kept).
        for k in 0..2 {
            let held = self.points.last().map_or(self.rest[k], |p| p.1[k]);
            v[k] = snap_step(v[k], self.steps[k], Some(held));
        }
        match self.points.last_mut() {
            Some(last) if (at - last.0).abs() < 1e-9 => last.1 = v,
            Some(last) if at < last.0 => {}
            _ => self.points.push((at, v)),
        }
        true
    }

    /// The last beat kept (0 with none).
    pub fn end(&self) -> f64 {
        self.points.last().map_or(0.0, |p| p.0)
    }

    /// The bar line at or before the first movement, as a capture beat (0 or less).
    pub fn first_bar(&self) -> f64 {
        (self.origin / self.bar).floor() * self.bar - self.origin
    }

    /// What the lane shows: from the bar line at or before the first movement to the last beat
    /// kept (at least a beat unit).
    pub fn span(&self) -> (f64, f64) {
        let a = self.first_bar();
        (a, self.end().max(a + self.beat))
    }

    /// Whether a lane's eased time axis `shown` has (all but) reached [`Self::span`]: nothing
    /// left to move on screen (a hundredth of a beat is under a pixel at any lane's width).
    pub fn eased(&self, shown: (f64, f64)) -> bool {
        let (a, b) = self.span();
        (shown.0 - a).abs() < 0.01 && (shown.1 - b).abs() < 0.01
    }

    /// Axis `axis` at beat `at`: linear between points (a stepped axis holds: stairs), holding
    /// the rest before the first and the last after the end.
    pub fn value_at(&self, axis: usize, at: f64) -> f32 {
        let k = axis.min(1);
        let i = self.points.partition_point(|p| p.0 <= at);
        match (i.checked_sub(1).and_then(|j| self.points.get(j)), self.points.get(i)) {
            (None, _) => self.rest[k],
            (Some(a), None) => a.1[k],
            (Some(a), Some(_)) if self.is_stepped(k) => a.1[k],
            (Some(a), Some(b)) => {
                let f = if b.0 - a.0 <= 1e-12 { 1.0 } else { ((at - a.0) / (b.0 - a.0)) as f32 };
                a.1[k] + (b.1[k] - a.1[k]) * f
            }
        }
    }

    /// The song's grid of `unit` beats as capture beats: `p` snapped to the nearest line.
    pub fn snap(&self, p: f64, unit: f64) -> f64 {
        ((self.origin + p) / unit).round() * unit - self.origin
    }

    /// The song's grid line of `unit` beats at or before `p` (capture beats).
    pub fn floor_to(&self, p: f64, unit: f64) -> f64 {
        ((self.origin + p) / unit + 1e-9).floor() * unit - self.origin
    }

    /// The song's grid line of `unit` beats at or after `p` (capture beats).
    pub fn ceil_to(&self, p: f64, unit: f64) -> f64 {
        ((self.origin + p) / unit - 1e-9).ceil() * unit - self.origin
    }

    /// The song's bar number (1 …, within the arrangement) of the bar line at capture beat `p`.
    pub fn bar_number(&self, p: f64) -> u32 {
        let song = self.origin + p;
        let bars = (self.song / self.bar).round().max(1.0);
        ((song / self.bar).round().rem_euclid(bars) + 1.0) as u32
    }
}

/// A tick of the raster: its capture beat and its count on the song's grid (beats or bars).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Tick {
    pub at: f64,
    pub n: i64,
}

/// Where capture beat `at` is across a lane `width` wide showing `span`.
pub fn x_of(at: f64, span: (f64, f64), width: f32) -> f32 {
    let len = (span.1 - span.0).max(1e-9);
    (((at - span.0) / len) as f32 * width).clamp(0.0, width)
}

/// The capture beat at `x` across a lane `width` wide showing `span`.
pub fn at_x(x: f32, span: (f64, f64), width: f32) -> f64 {
    span.0 + f64::from((x / width.max(1e-6)).clamp(0.0, 1.0)) * (span.1 - span.0)
}

/// The thinning step for ticks `unit` beats apart at `px` points a beat: 1, 2, 4, 8 …
pub fn thin_step(unit: f64, px: f64) -> i64 {
    let mut k = 1i64;
    while unit * k as f64 * px < f64::from(MIN_TICK_PX) && k < 1 << 20 {
        k *= 2;
    }
    k
}

/// The ticks of the song's `unit`-beat grid within `span` of capture `c`, thinned for a lane
/// `width` wide.
pub fn ticks(c: &Capture, unit: f64, span: (f64, f64), width: f32) -> Vec<Tick> {
    let px = f64::from(width) / (span.1 - span.0).max(1e-9);
    let step = thin_step(unit, px);
    let first = ((c.origin + span.0) / unit - 1e-9).ceil() as i64;
    let last = ((c.origin + span.1) / unit + 1e-9).floor() as i64;
    (first..=last).filter(|n| n.rem_euclid(step) == 0).map(|n| Tick { at: n as f64 * unit - c.origin, n }).collect()
}

/// The loop picked on a lane: capture beats `from` … `to`, on the grid of `unit` beats.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Region {
    pub from: f64,
    pub to: f64,
    pub unit: f64,
}

impl Region {
    /// Its length, beats.
    pub fn beats(&self) -> f64 {
        self.to - self.from
    }
}

/// The span a region may cover: the capture's, its end rounded up to `unit`.
fn room(c: &Capture, unit: f64) -> (f64, f64) {
    let (a, b) = c.span();
    (c.floor_to(a, unit), c.ceil_to(b, unit))
}

/// A drag from `a` to `b` on the grid of `unit`: every unit it touches (at least one; a click,
/// `a` = `b`: the unit it is in).
pub fn span_pick(c: &Capture, a: f64, b: f64, unit: f64) -> Region {
    let (lo, hi) = room(c, unit);
    let (a, b) = (a.min(b).clamp(lo, hi), a.max(b).clamp(lo, hi));
    let from = c.floor_to(a, unit).min(hi - unit).max(lo);
    let to = c.ceil_to(b, unit).clamp(from + unit, hi.max(from + unit));
    Region { from, to, unit }
}

/// Which part of a region is moved.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Grip {
    Start,
    End,
    Body,
}

/// Region `r` with `grip` moved to (or, for the body, by) capture beat `at` / `by`: on its grid,
/// or freely (`free`), kept inside the capture's span, at least one unit (free: [`MIN_FREE`]).
pub fn moved(c: &Capture, r: Region, grip: Grip, to: f64, free: bool) -> Region {
    let (lo, hi) = room(c, r.unit);
    let snap = |p: f64| if free { p } else { c.snap(p, r.unit) };
    let least = if free { MIN_FREE } else { r.unit };
    match grip {
        Grip::Start => Region { from: snap(to).clamp(lo, (r.to - least).max(lo)), ..r },
        Grip::End => Region { to: snap(to).clamp((r.from + least).min(hi), hi), ..r },
        Grip::Body => {
            let len = r.beats();
            let from = snap(r.from + to).clamp(lo, (hi - len).max(lo));
            Region { from, to: from + len, ..r }
        }
    }
}

/// A region as a loop of capture `c` (see the module notes).
#[derive(Clone, Debug, PartialEq)]
pub struct Loop {
    /// Its length, beats.
    pub beats: f64,
    /// Where a cycle starts on the song: 0 ≤ at < beats (beats from the arrangement's start,
    /// modulo the length).
    pub at: f64,
    /// Per axis: the piece as curve points, x 0…1 across one cycle, y the travel.
    pub curves: Vec<Vec<(f64, f32)>>,
}

/// Region `r` of capture `c` as a loop: each trace's points inside it, its ends interpolated (a
/// stepped axis: stairs, each step held up to [`STAIR`] before the next).
pub fn as_loop(c: &Capture, r: Region) -> Loop {
    let len = r.beats().max(1e-9);
    let curves = (0..c.axes)
        .map(|k| {
            let mut pts = vec![(0.0, c.value_at(k, r.from))];
            for p in c.points.iter().filter(|p| p.0 > r.from && p.0 < r.to) {
                let x = (p.0 - r.from) / len;
                let held = pts.last().map_or(p.1[k], |l: &(f64, f32)| l.1);
                if c.is_stepped(k) {
                    if (held - p.1[k]).abs() < 1e-6 {
                        continue;
                    }
                    let lx = pts.last().map_or(0.0, |l| l.0);
                    pts.push(((x - STAIR).max(lx), held));
                }
                pts.push((x, p.1[k]));
            }
            let end = c.value_at(k, r.to);
            if c.is_stepped(k) {
                let held = pts.last().map_or(end, |l| l.1);
                pts.push((1.0, held));
            } else {
                pts.push((1.0, end));
            }
            pts
        })
        .collect();
    Loop { beats: len, at: (c.origin + r.from).rem_euclid(len), curves }
}

/// A stair's riser in a loop's curve (a share of the cycle): the step before is held to here.
pub const STAIR: f64 = 1e-4;

/// Travel `v` (0 … 1) snapped to the nearest of `n` whole steps (travel `i / n`; 0: as it is).
/// `held`: the step it is on, kept while `v` stays within its zone widened by the matrix's
/// selector hysteresis (see `matrix::HYSTERESIS`).
pub fn snap_step(v: f32, n: u32, held: Option<f32>) -> f32 {
    if n == 0 {
        return v;
    }
    let v = if v.is_finite() { v.clamp(0.0, 1.0) } else { 0.0 };
    let n = n as f32;
    let w = 1.0 / n;
    if let Some(h) = held {
        let c = (h.clamp(0.0, 1.0) * n).round() / n;
        let pad = (w * crate::model::matrix::HYSTERESIS).min(crate::model::matrix::HYSTERESIS_MAX);
        if (v - c).abs() <= w / 2.0 + pad {
            return c;
        }
    }
    (v * n).round() / n
}

/// Region `r` of capture `c` played as a loop: axis `axis` at `beats` into it (any number: it
/// wraps).
pub fn loop_value(c: &Capture, r: Region, axis: usize, beats: f64) -> f32 {
    let len = r.beats().max(1e-9);
    c.value_at(axis, r.from + beats.rem_euclid(len))
}

/// Where in region `r` of capture `c` the song is at song beat `song` (beats into the loop).
pub fn loop_phase(c: &Capture, r: Region, song: f64) -> f64 {
    (song - (c.origin + r.from)).rem_euclid(r.beats().max(1e-9))
}

/// A loop's length as words: "1 beat", "8 beats", "2.5 beats".
pub fn beats_text(beats: f64) -> String {
    let b = (beats * 100.0).round() / 100.0;
    match b {
        b if (b - 1.0).abs() < 1e-9 => "1 beat".into(),
        b if (b - b.round()).abs() < 1e-9 => format!("{} beats", b.round() as i64),
        b => format!("{b} beats"),
    }
}

#[cfg(test)]
mod tests;
