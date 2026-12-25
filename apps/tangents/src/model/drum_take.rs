//! Playing and recording a drum track live, the arithmetic (pure, unit tested; the app side is
//! `app::drum_record`, the recording machinery it shares with the piano roll `app::rec_lane`,
//! `app::roll_record` and `model::rec_take`).
//!
//! **Notes to rows.** A note played on a MIDI input finds its row by the kit's own map first
//! (`DrumMap::row_of`), else by General MIDI's drum notes ([`gm_row`]): kick 35/36, snare 38/40,
//! rim 37, clap 39, toms 41/43/45, 47/48, 50, closed hat 42/44, open hat 46, ride 51/59, crash
//! 49/57, tambourine 54, shaker 70/82 (maracas, shaker), cowbell 56. A note with no row is not
//! played and not recorded. Every kit (tg-808 … tg-live, a custom kit, a hosted plugin) has the
//! same fourteen rows, each with its role, so the map is the same for all; a custom kit's pads
//! sit on those rows.
//!
//! **The computer keyboard** (the home row, by the keys' places, so any layout plays the same
//! shape): the strongest fingers on the pads played most. The left hand has the drums: f the
//! kick (index), d the snare (middle), s the clap, a the rim; g and h the low and mid toms
//! between the hands; the right hand has the metal: j the closed hat (index), k the open hat
//! (middle), l the high tom, ; the crash, ' the ride. Tambourine, shaker and cowbell have no key.
//! Velocity [`KEY_VELOCITY`], with shift [`ACCENT`].
//!
//! **Quantise** ([`quantise`]): a hit snaps to the step of the grid nearest to where it was
//! played, comparing where each step sounds (its shuffle and time warp applied); the difference is kept as the
//! hit's manual micro-timing offset (ms; it overrides the shuffle, see `soundcraft_mix::timing`),
//! unless the hit was played within a millisecond of where the step sounds: then none, and the
//! hit follows the shuffle as a drawn one does. "grid" timing drops every offset.
//!
//! **Kept** ([`kept`]): the take's hits in the piece picked (struck from a hair before its start
//! to as long before its end, as a piano roll take's), each on its step counted straight on from
//! the arrangement's start, folded onto the drum track's grid (the arrangement): a piece shorter
//! than the arrangement repeats across it (the "repeat" choice, adding; replacing it always
//! repeats, the track's new pattern), a longer one (several passes round the loop) folds every
//! pass onto the same bars, so a take that layered kick, then snare, then hats keeps all three.
//! Two hits of a row on one step in a take: the louder stays (equal: the later). A hit kept on a
//! step that already has one in that row (adding) takes its place: its velocity, offset and
//! variation are the take's.

use crate::model::drums::DrumMap;
use iced::keyboard::key::Code;

/// The computer keyboard's velocity, and with shift.
pub const KEY_VELOCITY: u8 = 100;
pub const ACCENT: u8 = 127;
/// The largest manual offset kept (ms; as the timing allows).
pub const MAX_MS: f64 = soundcraft_mix::timing::MAX_MS;

/// The row (see `model::drums::ROWS`) of a General MIDI drum note.
pub fn gm_row(note: u8) -> Option<usize> {
    Some(match note {
        35 | 36 => 0,
        38 | 40 => 1,
        37 => 2,
        39 => 3,
        41 | 43 | 45 => 4,
        47 | 48 => 5,
        50 => 6,
        42 | 44 => 7,
        46 => 8,
        51 | 59 => 9,
        49 | 57 => 10,
        54 => 11,
        70 | 82 => 12,
        56 => 13,
        _ => return None,
    })
}

/// The row a note played on an input strikes on a kit with `map` (see the module notes).
pub fn row_for_note(map: &DrumMap, note: u8) -> Option<usize> {
    map.row_of(note).or_else(|| gm_row(note))
}

/// The home row's keys, left to right, and the row each plays.
pub const KEYS: [(Code, char, usize); 11] = [
    (Code::KeyA, 'a', 2),
    (Code::KeyS, 's', 3),
    (Code::KeyD, 'd', 1),
    (Code::KeyF, 'f', 0),
    (Code::KeyG, 'g', 4),
    (Code::KeyH, 'h', 5),
    (Code::KeyJ, 'j', 7),
    (Code::KeyK, 'k', 8),
    (Code::KeyL, 'l', 6),
    (Code::Semicolon, ';', 10),
    (Code::Quote, '\'', 9),
];

/// The row a key (by its place) plays.
pub fn key_row(code: Code) -> Option<usize> {
    KEYS.iter().find(|k| k.0 == code).map(|k| k.2)
}

/// The letter of the key that plays `row`, if one does.
pub fn row_key(row: usize) -> Option<char> {
    KEYS.iter().find(|k| k.2 == row).map(|k| k.1)
}

/// A hit as played: its row, where it was struck (song ticks counted straight on, fractional)
/// and its velocity.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Struck {
    pub row: usize,
    pub at: f64,
    pub velocity: u8,
}

/// A hit on the grid: row, step start and length (song ticks), velocity, manual offset (ms).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Hit {
    pub row: usize,
    pub start: i64,
    pub len: i64,
    pub velocity: u8,
    pub ms: Option<f64>,
}

/// What quantising needs: the grid's steps, how the track plays around them (its shuffle, its time
/// warp), its rows' pitches, the ticks its loop goes round and a tick's length (ms).
#[derive(Clone, Copy, Debug)]
pub struct Grid<'a> {
    pub steps: crate::model::grid::Steps,
    pub groove: soundcraft_mix::Groove<'a>,
    pub map: &'a DrumMap,
    pub lap: (i64, i64),
    pub ms_per_tick: f64,
    /// Grid timing: offsets dropped.
    pub hard: bool,
}

impl Grid<'_> {
    /// Where a hit of `row` at tick `t` (counted straight on round the loop) sounds: with a manual
    /// offset (`nudged`, from there) it is not shuffled.
    fn sounds(&self, row: usize, t: i64, nudged: bool) -> f64 {
        let swing = if nudged { 0.0 } else { self.groove.swing };
        if self.groove.warp.is_none() {
            return soundcraft_mix::swung_tick(t as f64, swing);
        }
        let (a, b) = self.lap;
        let by = if t >= b && b > a { (t - a).div_euclid(b - a) * (b - a) } else { 0 };
        soundcraft_mix::Groove { swing, ..self.groove }.onset(Some(self.map.note(row)), (t - by) as f64) + by as f64
    }

    /// Where hit `h` sounds.
    pub fn heard(&self, h: &Hit) -> f64 {
        self.sounds(h.row, h.start, h.ms.is_some()) + h.ms.unwrap_or(0.0) / self.ms_per_tick
    }
}

/// `s` on the grid (see the module notes).
pub fn quantise(s: &Struck, g: &Grid<'_>) -> Hit {
    let steps = g.steps;
    let k0 = steps.index(s.at.floor() as i64);
    let sounds = |k: i64| g.sounds(s.row, steps.at(k), false);
    let k = (k0 - 1..=k0 + 1).min_by(|a, b| (sounds(*a) - s.at).abs().total_cmp(&(sounds(*b) - s.at).abs())).unwrap_or(k0);
    let start = steps.at(k);
    let off_swung = (s.at - sounds(k)) * g.ms_per_tick;
    let ms = (!g.hard && off_swung.abs() >= 1.0).then(|| ((s.at - g.sounds(s.row, start, true)) * g.ms_per_tick).clamp(-MAX_MS, MAX_MS));
    Hit { row: s.row, start, len: steps.len(k), velocity: s.velocity, ms }
}

/// Hits on one step of a row are one: the louder, the later where equal (in `hits`' order).
pub fn one_per_step(hits: &[Hit]) -> Vec<Hit> {
    let mut out: Vec<Hit> = Vec::new();
    for h in hits {
        match out.iter_mut().find(|o| o.row == h.row && o.start == h.start) {
            Some(o) if h.velocity >= o.velocity => *o = *h,
            Some(_) => {}
            None => out.push(*h),
        }
    }
    out.sort_by_key(|h| (h.start, h.row));
    out
}

/// The hits of a take (on the grid, starts counted straight on) kept from the piece `l` ticks
/// long from song tick `s0`, over an arrangement `total` ticks long; `early`: how early a hit
/// still belongs to the piece. `repeat`: a piece shorter than the arrangement repeats across
/// it (else once, where it was played). Starts within the arrangement.
pub fn kept(take: &[(Hit, f64)], (s0, l): (i64, i64), total: i64, early: f64, repeat: bool) -> Vec<Hit> {
    let (l, total) = (l.max(1), total.max(1));
    let mut out = Vec::new();
    for (h, _) in take.iter().filter(|(_, at)| *at >= (s0 as f64) - early && *at < (s0 + l) as f64 - early) {
        if l < total && repeat {
            let d = (h.start - s0).rem_euclid(l);
            let mut p = (s0 + d).rem_euclid(l);
            while p < total {
                out.push(Hit { start: p, ..*h });
                p += l;
            }
        } else {
            out.push(Hit { start: h.start.rem_euclid(total), ..*h });
        }
    }
    one_per_step(&out)
}

/// The track's hits `old` (row, start) with `new` kept: the old ones on a step a new hit takes
/// (in its row) go.
pub fn displaced(old: &[(usize, i64)], new: &[Hit]) -> Vec<(usize, i64)> {
    old.iter().filter(|o| new.iter().any(|n| n.row == o.0 && n.start == o.1)).copied().collect()
}

#[cfg(test)]
mod tests;
