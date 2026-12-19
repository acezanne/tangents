//! A bar of one staff's line written as notatable durations (ties where a sound is split), and
//! its beam and triplet groups.

use super::quantise::Grid;
use super::{DIV, Dur, Event, Meter, Note, Pitch, Span, Step, Value, Voice};

/// The straight values, longest first.
const STRAIGHT: [(Value, u8); 10] = [
    (Value::Whole, 0),
    (Value::Half, 1),
    (Value::Half, 0),
    (Value::Quarter, 1),
    (Value::Quarter, 0),
    (Value::Eighth, 1),
    (Value::Eighth, 0),
    (Value::Sixteenth, 1),
    (Value::Sixteenth, 0),
    (Value::ThirtySecond, 0),
];

/// The triplet values, longest first.
const TRIPLET: [Value; 3] = [Value::Quarter, Value::Eighth, Value::Sixteenth];

/// The bar `start .. start + len` of `line` as one voice's events (beams not yet grouped).
pub(super) fn bar_voice(line: &[Span], start: i64, len: i64, meter: Meter, grid: &Grid) -> Voice {
    let end = start + len;
    let mut events = Vec::new();
    for span in line.iter().filter(|s| s.end > start && s.start < end) {
        let (s, e) = (span.start.max(start), span.end.min(end));
        if span.pitches.is_empty() && s == start && e == end {
            events.push(Event { at: 0, dur: Dur { value: Value::Whole, dots: 0, triplet: false }, notes: Vec::new(), bar_rest: true });
            continue;
        }
        let pieces = pieces(s, e, start, meter, grid, span.pitches.is_empty());
        let n = pieces.len();
        for (k, (at, dur)) in pieces.into_iter().enumerate() {
            let notes = span
                .pitches
                .iter()
                .map(|&midi| Note {
                    midi,
                    pitch: Pitch { step: Step::C, alter: 0, octave: 4 },
                    accidental: None,
                    tie: k + 1 < n || span.end > end,
                    continued: k > 0 || span.start < start,
                })
                .collect();
            events.push(Event { at: at - start, dur, notes, bar_rest: false });
        }
    }
    Voice { events, beams: Vec::new(), triplets: Vec::new() }
}

/// `s .. e` (inside the bar from `bar`) as notatable durations: (start, duration) pairs.
/// Rests longer than a beat start on a multiple of their length (no half rest on beat two of
/// 4/4).
fn pieces(s: i64, e: i64, bar: i64, meter: Meter, grid: &Grid, rest: bool) -> Vec<(i64, Dur)> {
    let beat = meter.beat();
    let mut out = Vec::new();
    let mut p = s;
    while p < e && out.len() < 64 {
        let q = p.div_euclid(DIV);
        let qs = q * DIV;
        let in_triplet = grid.triplet(q) && !(p == qs && e >= qs + DIV);
        let found = if in_triplet {
            let stop = e.min(qs + DIV);
            TRIPLET.iter().map(|&v| Dur { value: v, dots: 0, triplet: true }).find(|d| p + d.len() <= stop)
        } else {
            STRAIGHT.iter().map(|&(value, dots)| Dur { value, dots, triplet: false }).find(|d| fits(p, *d, e, (bar, beat), grid, rest))
        };
        let dur = found.unwrap_or(Dur { value: Value::ThirtySecond, dots: 0, triplet: false });
        out.push((p, dur));
        p += if found.is_some() { dur.len() } else { (e - p).min(DIV / 8) };
    }
    out
}

/// Whether the straight `d` can start at `p` (sounding until `e` at least), in the bar from
/// `bar` with beats `beat` long.
fn fits(p: i64, d: Dur, e: i64, (bar, beat): (i64, i64), grid: &Grid, rest: bool) -> bool {
    let rel = p - bar;
    let len = d.len();
    // A rest longer than a beat: on a multiple of its own length, dotted only in compound
    // meters (no dotted quarter rest across beat two of 4/4).
    let rest_ok = !rest || len <= beat || (rel % len == 0 && (d.dots == 0 || beat == DIV * 3 / 2));
    let on_grid = if len >= beat { rel % beat == 0 && rest_ok } else { rel % beat + len <= beat };
    let stop = p + len;
    // A straight value never ends inside a quarter in triplets.
    let into_triplet = grid.triplet(stop.div_euclid(DIV)) && stop % DIV != 0;
    stop <= e && on_grid && !into_triplet
}

/// What one beam group spans: a quarter in x/4, a dotted quarter in compound eighths, a half in
/// x/2, else the beat.
fn beam_span(m: Meter) -> i64 {
    match m.den {
        4 => DIV,
        8 if m.num.is_multiple_of(3) => DIV * 3 / 2,
        8 => DIV,
        _ => m.beat(),
    }
}

/// The voice's beam groups (eighths and shorter, no rests, within a span) and triplet groups.
pub(super) fn group(voice: &mut Voice, meter: Meter) {
    let span = beam_span(meter).max(1);
    let mut beams: Vec<Vec<usize>> = Vec::new();
    let mut cur: Vec<usize> = Vec::new();
    for (i, ev) in voice.events.iter().enumerate() {
        let beamable = !ev.is_rest() && ev.dur.value.beams() > 0;
        let same = cur.last().is_some_and(|&j| voice.events[j].at / span == ev.at / span);
        if !(beamable && same) && cur.len() >= 2 {
            beams.push(std::mem::take(&mut cur));
        } else if !(beamable && same) {
            cur.clear();
        }
        if beamable {
            cur.push(i);
        }
    }
    if cur.len() >= 2 {
        beams.push(cur);
    }
    let mut triplets: Vec<Vec<usize>> = Vec::new();
    let (mut cur, mut total) = (Vec::new(), 0);
    for (i, ev) in voice.events.iter().enumerate() {
        if !ev.dur.triplet {
            cur.clear();
            total = 0;
            continue;
        }
        cur.push(i);
        total += ev.dur.len();
        if total >= DIV {
            triplets.push(std::mem::take(&mut cur));
            total = 0;
        }
    }
    voice.beams = beams;
    voice.triplets = triplets;
}
