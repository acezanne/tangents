//! Autotouch (tangents fork): written notes read the way a pianist would read them, then played
//! a little differently from how they are written. Pure and deterministic: notes in, for each
//! note its velocity and its onset and length offsets out. Nothing here knows an instrument;
//! the scheduling (`midi::schedule_notes`) asks it about the notes of a track whose instrument
//! wants it (today tg-piano, by its `autotouch` parameter) as they are about to play, so live
//! playback and a bounce play the same.
//!
//! Ported from the owner's earlier piano ("THE TOUCH", `pianotouch.ts`) for one instrument
//! track, which is one voice (no roles across voices). A note's **reading** ([`read`]) is a set
//! of deviations from the note as written, at 100 %:
//!
//! - **Velocity** (in touch units, 1.0 = 127): a chord's top note lifted ([`TOP_LIFT`]); the
//!   metre (the bar's downbeat firmest, the half bar of 4/4 and 6/4 next, off-beats and finer
//!   values softer, [`metre_lift`]); the line's contour (its top notes over the 4 beats either
//!   side: rising towards the high note, [`CONTOUR`]); a phrase's last note eased
//!   ([`PHRASE_END`]: a rest of [`PHRASE_REST`] beats after it); long notes firmer, fast ones
//!   softer ([`LEN_STEP`] a doubling against [`LEN_REF_S`]); a chord's inner notes softer
//!   ([`INNER`]); and a small hash ([`JITTER`]). The written velocity is where it starts (the
//!   reference's "written dynamics").
//! - **Onset** (seconds, never early: [`Lag`]): the melody (a chord's top, a single note) on
//!   the beat; a chord's bottom a hair after; its inner notes after that, rolled low to high;
//!   a phrase's first note a breath late; and a hash's micro-timing.
//! - **Length** (seconds): a line running into its next note overlaps it ([`LEGATO_S`]); a
//!   chord's inner notes are let go sooner ([`INNER_HOLD`]).
//!
//! Left out (they need several voices): roles, octave doublings of a higher voice, a pad's
//! chord struck again, the pedal over a bass note, doubled keys as one string.
//!
//! [`play`] blends a reading at `amount` (0 … [`MAX_AMOUNT`], 1 = as read): 0 is the note as
//! written (velocity, onset and length unchanged, exactly), 2 doubles every deviation. Only the
//! bounds a note must keep: the velocity within 1 … 127; and, worked out in [`read`] so they
//! hold at every amount up to 2, the onset never before the written one (so never before the
//! arrangement or a loop's start), never at or past the next onset, the note's own end or the
//! end of what plays (the loop's or a part window's end), and the length never past the next
//! note of the same pitch or that end, never shorter than the delayed onset needs.

use soundcraft_time::TICKS_PER_QUARTER;

/// What a reading's deviations are multiplied by at most (200 %).
pub const MAX_AMOUNT: f64 = 2.0;
/// A chord's top note (velocity, touch units).
pub const TOP_LIFT: f32 = 0.09;
/// The metre's deviations: the bar's downbeat, the half bar, a beat, an off-beat, finer.
pub const METRE_DOWN: f32 = 0.07;
pub const METRE_MID: f32 = 0.025;
pub const METRE_OFF: f32 = -0.025;
pub const METRE_FINE: f32 = -0.045;
/// The contour's deviation at the window's top (and bottom), and the window (beats either side).
pub const CONTOUR: f32 = 0.07;
pub const CONTOUR_BEATS: i64 = 4;
/// A phrase's last note, and the rest after it that ends a phrase (beats).
pub const PHRASE_END: f32 = -0.04;
pub const PHRASE_REST: f64 = 1.5;
/// Per doubling of a note's length against [`LEN_REF_S`] (within ±2 doublings).
pub const LEN_STEP: f32 = 0.025;
pub const LEN_REF_S: f64 = 0.4;
/// A chord's inner note (neither its top nor its bottom).
pub const INNER: f32 = -0.04;
/// The hash's spread (±).
pub const JITTER: f32 = 0.015;

/// The onset's lags (seconds, all ≥ 0).
pub struct Lag;

impl Lag {
    /// A chord's bottom note.
    pub const BOTTOM: f64 = 0.004;
    /// A chord's inner notes, then each a little later from the lowest up, at most `ROLL_MAX`.
    pub const INNER: f64 = 0.010;
    pub const ROLL: f64 = 0.0035;
    pub const ROLL_MAX: f64 = 0.012;
    /// A phrase's first note (a breath; not on the first note of all).
    pub const BREATH: f64 = 0.012;
    /// The hash's micro-timing, 0 … this.
    pub const MICRO: f64 = 0.004;
    /// The most any note gets at 100 %.
    pub const MAX: f64 = Lag::INNER + Lag::ROLL_MAX + Lag::MICRO;
}

/// A line's note running into its next overlaps it by this (s).
pub const LEGATO_S: f64 = 0.05;
/// A chord's inner notes are held this share of their length.
pub const INNER_HOLD: f64 = 0.88;
/// How close (beats) a note's end and the next onset are for the line to be legato.
const LEGATO_BEATS: f64 = 0.02;
/// The share of the room to the next onset (or the note's end) a delayed onset may use at
/// [`MAX_AMOUNT`]: a third, so a swing that shortens the room still keeps the order.
const ROOM: f64 = 1.0 / 3.0;
/// The most distinct onsets the contour looks at.
const WINDOW: usize = 64;

/// A written note as the reading needs it (ticks of [`TICKS_PER_QUARTER`]).
pub trait Written {
    fn start(&self) -> i64;
    fn length(&self) -> i64;
    fn pitch(&self) -> u8;
}

impl Written for soundcraft_midi::Note {
    fn start(&self) -> i64 {
        self.start
    }
    fn length(&self) -> i64 {
        self.length
    }
    fn pitch(&self) -> u8 {
        self.pitch
    }
}

/// Where the notes are in time: seconds and bars at a tick (the notes' own ticks).
pub trait Clock {
    fn seconds(&self, tick: i64) -> f64;
    /// The bar holding `tick`: its first tick and its length in ticks.
    fn bar(&self, tick: i64) -> (i64, i64);
}

/// A steady clock: `bpm`, bars of `quarters` quarter notes from tick 0 (tests, tools).
#[derive(Clone, Copy, Debug)]
pub struct Steady {
    pub bpm: f64,
    pub quarters: f64,
}

impl Clock for Steady {
    fn seconds(&self, tick: i64) -> f64 {
        tick as f64 / TICKS_PER_QUARTER as f64 * 60.0 / self.bpm.max(1.0)
    }
    fn bar(&self, tick: i64) -> (i64, i64) {
        let len = ((self.quarters * TICKS_PER_QUARTER as f64) as i64).max(1);
        (tick.div_euclid(len) * len, len)
    }
}

/// A note's reading at 100 %: its velocity's deviation (touch units, 1.0 = 127), how late it
/// starts and how much longer it is held (s; negative: shorter).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Reading {
    pub touch: f32,
    pub lag_s: f64,
    pub hold_s: f64,
}

/// A note as played at an amount: its velocity, how late it starts, how much longer it lasts.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Played {
    pub velocity: u8,
    pub lag_s: f64,
    pub hold_s: f64,
}

/// `r` at `amount` (0 … [`MAX_AMOUNT`]) on a note written at `velocity`.
pub fn play(velocity: u8, r: &Reading, amount: f64) -> Played {
    let a = if amount.is_finite() { amount.clamp(0.0, MAX_AMOUNT) } else { 0.0 };
    if a <= 0.0 {
        return Played { velocity, lag_s: 0.0, hold_s: 0.0 };
    }
    let touch = (f64::from(velocity) / 127.0 + a * f64::from(r.touch)).clamp(0.0, 1.0);
    Played { velocity: (touch * 127.0).round().clamp(1.0, 127.0) as u8, lag_s: (a * r.lag_s).max(0.0), hold_s: a * r.hold_s }
}

/// The metre's deviation at `pos` ticks into a bar `len` ticks long.
pub fn metre_lift(pos: i64, len: i64) -> f32 {
    let q = TICKS_PER_QUARTER;
    let bar = len as f64 / q as f64;
    let pos = pos.rem_euclid(len.max(1));
    let on = |ticks: i64| pos % ticks.max(1) == 0;
    let near = |quarters: f64| (pos as f64 / q as f64 - quarters).abs() < 1e-3;
    if pos == 0 {
        METRE_DOWN
    } else if ((bar - 4.0).abs() < 1e-3 && near(2.0)) || ((bar - 6.0).abs() < 1e-3 && near(3.0)) {
        METRE_MID
    } else if on(q) {
        if (bar - 3.0).abs() < 1e-3 { METRE_OFF * 0.5 } else { 0.0 }
    } else if on(q / 2) {
        METRE_OFF
    } else {
        METRE_FINE
    }
}

/// A hash of the seed and a note in [0, 1).
pub fn hash(seed: u64, start: i64, pitch: u8, salt: u64) -> f64 {
    let mut z = seed ^ (start as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ (u64::from(pitch) << 56) ^ salt.wrapping_mul(0xD1B5_4A32_D192_ED03);
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^= z >> 31;
    (z >> 11) as f64 / (1u64 << 53) as f64
}

/// What the notes around a note are: its onset's chord, the onsets before and after.
#[derive(Clone, Copy, Debug)]
struct Around {
    top: u8,
    bottom: u8,
    /// Distinct pitches at its onset.
    count: usize,
    /// Its place among the inner notes from the lowest (0 for the lowest inner note).
    inner_rank: usize,
    /// The previous onset: start, its top note's end.
    prev: Option<(i64, i64)>,
    /// The next onset: start, its top note's pitch.
    next: Option<(i64, u8)>,
    /// The next note of the same pitch's start.
    same_next: Option<i64>,
}

/// The top pitch at onset `at` and that note's end (the longest of them).
fn top_at<N: Written>(notes: &[N], at: i64) -> Option<(u8, i64)> {
    let mut best: Option<(u8, i64)> = None;
    for n in notes.iter().filter(|n| n.start() == at) {
        let end = n.start().saturating_add(n.length());
        best = match best {
            Some((p, e)) if p > n.pitch() || (p == n.pitch() && e >= end) => Some((p, e)),
            _ => Some((n.pitch(), end)),
        };
    }
    best
}

fn around<N: Written>(notes: &[N], start: i64, pitch: u8) -> Around {
    let (mut top, mut bottom) = (pitch, pitch);
    let (mut prev, mut next, mut same_next) = (None::<i64>, None::<i64>, None::<i64>);
    for n in notes {
        let s = n.start();
        if s == start {
            top = top.max(n.pitch());
            bottom = bottom.min(n.pitch());
        } else if s < start {
            prev = Some(prev.map_or(s, |p| p.max(s)));
        } else {
            next = Some(next.map_or(s, |x| x.min(s)));
            if n.pitch() == pitch {
                same_next = Some(same_next.map_or(s, |x| x.min(s)));
            }
        }
    }
    // Distinct pitches at the onset, and this one's place among the inner ones (bit set).
    let mut seen = [0u128; 1];
    for n in notes.iter().filter(|n| n.start() == start) {
        seen[0] |= 1u128 << (n.pitch() & 0x7F);
    }
    let count = seen[0].count_ones() as usize;
    let below = seen[0] & ((1u128 << (pitch & 0x7F)) - 1);
    let inner_rank = (below.count_ones() as usize).saturating_sub(1);
    Around {
        top,
        bottom,
        count,
        inner_rank,
        prev: prev.and_then(|p| top_at(notes, p).map(|(_, end)| (p, end))),
        next: next.and_then(|x| top_at(notes, x).map(|(p, _)| (x, p))),
        same_next,
    }
}

/// The contour of the line of tops at `start` (−1 … 1): where `pitch` is among the tops of the
/// onsets within [`CONTOUR_BEATS`] either side.
fn contour<N: Written>(notes: &[N], start: i64, pitch: u8) -> f32 {
    let reach = CONTOUR_BEATS * TICKS_PER_QUARTER;
    let mut tops = [(0i64, 0u8); WINDOW];
    let mut len = 0;
    for n in notes.iter().filter(|n| (n.start() - start).abs() <= reach) {
        match tops.iter_mut().take(len).find(|t| t.0 == n.start()) {
            Some(t) => t.1 = t.1.max(n.pitch()),
            None if len < WINDOW => {
                tops[len] = (n.start(), n.pitch());
                len += 1;
            }
            None => {}
        }
    }
    let tops = &tops[..len];
    if tops.is_empty() {
        return 0.0;
    }
    let (mut lo, mut hi, mut sum) = (u8::MAX, 0u8, 0.0f32);
    for t in tops {
        lo = lo.min(t.1);
        hi = hi.max(t.1);
        sum += f32::from(t.1);
    }
    let mean = sum / tops.len() as f32;
    let half = (f32::from(hi.saturating_sub(lo)) / 2.0).max(3.0);
    ((f32::from(pitch) - mean) / half).clamp(-1.0, 1.0)
}

/// Note `i` of `notes` read at 100 % (see the module text). `seed` makes the hash a track's own;
/// `horizon` is the tick where what plays ends (the clip's or a part window's end): nothing is
/// moved to or past it. Notes may be in any order. O(notes) for each note asked about; never
/// allocates.
pub fn read<N: Written>(notes: &[N], i: usize, clock: &impl Clock, seed: u64, horizon: i64) -> Reading {
    let Some(n) = notes.get(i) else { return Reading::default() };
    let (start, len, pitch) = (n.start(), n.length().max(1), n.pitch());
    let end = start.saturating_add(len);
    let q = TICKS_PER_QUARTER as f64;
    let secs = |a: i64, b: i64| (clock.seconds(b) - clock.seconds(a)).max(0.0);
    let ar = around(notes, start, pitch);
    let chord = ar.count >= 2;
    let is_top = pitch == ar.top;
    let is_bottom = chord && pitch == ar.bottom;
    let inner = ar.count >= 3 && !is_top && !is_bottom;
    let dur = secs(start, end);
    // Velocity.
    let mut t = 0.0f32;
    if chord && is_top {
        t += TOP_LIFT;
    }
    let (bar_start, bar_len) = clock.bar(start);
    t += metre_lift(start - bar_start, bar_len);
    let phrase_end = ar.next.is_none_or(|(s, _)| (s - end) as f64 / q >= PHRASE_REST);
    if is_top {
        t += CONTOUR * contour(notes, start, pitch);
        if phrase_end {
            t += PHRASE_END;
        }
    }
    t += LEN_STEP * ((dur.max(1e-3) / LEN_REF_S).log2().clamp(-2.0, 2.0) as f32);
    if inner {
        t += INNER;
    }
    t += (hash(seed, start, pitch, 0) as f32 * 2.0 - 1.0) * JITTER;
    // Onset.
    let mut lag = hash(seed, start, pitch, 7) * Lag::MICRO;
    if is_top {
        let breath = ar.prev.is_none_or(|(_, prev_end)| (start - prev_end) as f64 / q >= PHRASE_REST);
        if breath && start > 0 {
            lag += Lag::BREATH;
        }
    } else if is_bottom {
        lag += Lag::BOTTOM;
    } else {
        lag += Lag::INNER + (ar.inner_rank as f64 * Lag::ROLL).min(Lag::ROLL_MAX);
    }
    // Length.
    let mut hold = 0.0;
    if is_top && let Some((next, next_pitch)) = ar.next {
        if ((next - end) as f64 / q).abs() < LEGATO_BEATS && next_pitch != pitch {
            hold += LEGATO_S;
        }
    } else if inner {
        hold -= (1.0 - INNER_HOLD) * dur;
    }
    // The bounds, kept at every amount up to MAX_AMOUNT.
    let room = ar.next.map_or(horizon, |(s, _)| s.min(horizon)).min(end);
    let lag = lag.min(ROOM * secs(start, room) / MAX_AMOUNT).max(0.0);
    let hold = if hold > 0.0 {
        let limit = ar.same_next.map_or(horizon, |s| s.min(horizon));
        hold.min((secs(end, limit) - 0.001).max(0.0) / MAX_AMOUNT)
    } else {
        // Shorter, but still well after the delayed onset.
        hold.max(-((dur * (1.0 - ROOM) - 0.002).max(0.0) / MAX_AMOUNT))
    };
    Reading { touch: t, lag_s: lag, hold_s: if end >= horizon { hold.min(0.0) } else { hold } }
}

#[cfg(test)]
mod tests;
