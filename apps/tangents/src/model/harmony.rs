//! What notes spell: the name of a chord from its pitch classes and its bass, spelled in the
//! key, and which stretches of a piano roll are labelled with one. One naming function serves
//! the live display and the roll's labels.
//!
//! # The labels' rule (the "complexity limit")
//!
//! The labels would rather say nothing than be wrong or noisy. Over the notes:
//!
//! 1. Time is cut at every note start and end. A stretch is a **block chord** when 3 or more
//!    pitch classes sound together (or exactly 2 a fifth apart: a power chord) and they make a
//!    chord [`name`] knows, for at least a 16th (`MIN_SPAN`, a quarter of a beat), or a 64th
//!    (`MIN_STAB`) for a stab: notes struck together (within a 64th, `STAB_SPREAD`).
//! 2. Notes not under a block chord, grouped by beat (`ARP_WINDOW`), are an **arpeggio** when the
//!    group has 3 to 8 notes, they make a known chord, and they are not a run: not 4 or more
//!    notes faster than 8ths that move mostly by step (`is_run`).
//! 3. Neighbouring labels of the same chord are one (a gap of up to two beats between them; the
//!    bass may change: "am" and "am/c" are one "am").
//! 4. A **long single note** is named ("e2") when it lasts a beat or more, nothing else sounds
//!    meanwhile, and its bar has at most 2 notes.
//! 5. A bar with more than `MAX_PER_BAR` labels after that is too busy: it gets none.
//!
//! When they are drawn, longer labels win the room; one that would touch another is left out
//! (see [`lay_out`]).

use crate::model::notes::NoteKey;
use crate::model::scales::{self, NOTE_NAMES};

/// Note names in flat keys.
const FLAT_NAMES: [&str; 12] = ["C", "Db", "D", "Eb", "E", "F", "Gb", "G", "Ab", "A", "Bb", "B"];

/// The shortest block chord labelled, in ticks (a 16th).
pub const MIN_SPAN: i64 = soundcraft_time::TICKS_PER_QUARTER / 4;
/// The shortest stab labelled (a 64th): a chord whose notes were struck together.
pub const MIN_STAB: i64 = soundcraft_time::TICKS_PER_QUARTER / 16;
/// Notes starting this close together (a 64th) are struck together.
pub const STAB_SPREAD: i64 = soundcraft_time::TICKS_PER_QUARTER / 16;
/// Two labels of one chord this close (two beats) are one.
pub const MERGE_GAP: i64 = 2 * soundcraft_time::TICKS_PER_QUARTER;
/// Arpeggios are gathered by beat.
pub const ARP_WINDOW: i64 = soundcraft_time::TICKS_PER_QUARTER;
/// More labels than this in a bar: the bar is too busy, and gets none.
pub const MAX_PER_BAR: usize = 4;

/// Chord shapes, intervals above the root, simplest first: the first that fits names it.
const SHAPES: [(&[u8], &str); 24] = [
    (&[0, 4, 7], ""),
    (&[0, 3, 7], "m"),
    (&[0, 7], "5"),
    (&[0, 5, 7], "sus4"),
    (&[0, 2, 7], "sus2"),
    (&[0, 3, 6], "dim"),
    (&[0, 4, 8], "aug"),
    (&[0, 4, 7, 10], "7"),
    (&[0, 3, 7, 10], "m7"),
    (&[0, 4, 7, 11], "maj7"),
    (&[0, 4, 7, 9], "6"),
    (&[0, 3, 7, 9], "m6"),
    (&[0, 3, 6, 10], "m7b5"),
    (&[0, 3, 6, 9], "dim7"),
    (&[0, 3, 7, 11], "mmaj7"),
    (&[0, 5, 7, 10], "7sus4"),
    (&[0, 2, 4, 7], "add9"),
    (&[0, 2, 3, 7], "madd9"),
    (&[0, 4, 10], "7"),
    (&[0, 3, 10], "m7"),
    (&[0, 4, 11], "maj7"),
    (&[0, 2, 4, 7, 10], "9"),
    (&[0, 2, 3, 7, 10], "m9"),
    (&[0, 2, 4, 7, 11], "maj9"),
];

/// Whether the key of `root` in `mode` is written with flats: a major-like mode (a major third
/// above the root) on f, b♭, e♭, a♭, d♭; a minor-like one on d, g, c, f, b♭, e♭.
pub fn flat_key(root: u8, mode: &str) -> bool {
    let major = scales::pitch_classes(root, mode)[usize::from((root + 4) % 12)];
    let r = root % 12;
    if major { matches!(r, 5 | 10 | 3 | 8 | 1) } else { matches!(r, 2 | 7 | 0 | 5 | 10 | 3) }
}

/// Pitch class `pc`'s name in the key, lowercase.
pub fn pc_name(pc: u8, flats: bool) -> String {
    let names = if flats { &FLAT_NAMES } else { &NOTE_NAMES };
    names[usize::from(pc % 12)].to_lowercase()
}

/// The pitch class a label's words start from: a chord's root ("am7" a, "c/e" c, "bb" b♭), a
/// note's own ("f#3" f#); none for other words.
pub fn root_of(words: &str) -> Option<u8> {
    let mut chars = words.chars();
    let base: u8 = match chars.next()? {
        'c' => 0,
        'd' => 2,
        'e' => 4,
        'f' => 5,
        'g' => 7,
        'a' => 9,
        'b' => 11,
        _ => return None,
    };
    Some(match chars.next() {
        Some('#') => (base + 1) % 12,
        Some('b') => (base + 11) % 12,
        _ => base,
    })
}

/// The chord a label's words name, as the chord field's kinds have it (an absolute chord, see
/// `model::chords::Abs`): triads, sevenths, ninths, sus, fifths; none for a note's name ("e2")
/// or a shape without a kind (6, add9, 7sus4). The bass after a slash is left out.
pub fn abs_of(words: &str) -> Option<crate::model::chords::Abs> {
    use crate::model::chords::{Abs, Kind};
    let root = root_of(words)?;
    let head = words.split('/').next().unwrap_or("");
    let skip = if matches!(head.chars().nth(1), Some('#' | 'b')) { 2 } else { 1 };
    let suffix: String = head.chars().skip(skip).collect();
    let (kind, stack): (Kind, &[u8]) = match suffix.as_str() {
        "" => (Kind::Triad, &[0, 4, 7]),
        "m" => (Kind::Triad, &[0, 3, 7]),
        "dim" => (Kind::Triad, &[0, 3, 6]),
        "aug" => (Kind::Triad, &[0, 4, 8]),
        "7" => (Kind::Seventh, &[0, 4, 7, 10]),
        "m7" => (Kind::Seventh, &[0, 3, 7, 10]),
        "maj7" => (Kind::Seventh, &[0, 4, 7, 11]),
        "m7b5" => (Kind::Seventh, &[0, 3, 6, 10]),
        "dim7" => (Kind::Seventh, &[0, 3, 6, 9]),
        "mmaj7" => (Kind::Seventh, &[0, 3, 7, 11]),
        "5" => (Kind::Fifth, &[0, 7]),
        "sus4" => (Kind::Sus4, &[0, 5, 7]),
        "sus2" => (Kind::Sus2, &[0, 2, 7]),
        "9" => (Kind::Ninth, &[0, 4, 7, 10, 2]),
        "m9" => (Kind::Ninth, &[0, 3, 7, 10, 2]),
        "maj9" => (Kind::Ninth, &[0, 4, 7, 11, 2]),
        _ => return None,
    };
    Some(Abs { root, kind, stack: stack.to_vec(), implied: None })
}

/// Whether a label's words name a single note ("e2", "f#3"), not a chord.
pub fn is_note(words: &str) -> bool {
    words.chars().last().is_some_and(|c| c.is_ascii_digit()) && abs_of(words).is_none() && !words.contains(' ')
}

/// A pitch's name with its octave ("e2"; c4 is 60), in the key.
pub fn note_name(pitch: u8, flats: bool) -> String {
    format!("{}{}", pc_name(pitch % 12, flats), i32::from(pitch / 12) - 1)
}

/// The set of pitch classes of `pitches` (bit `n` for class `n`).
pub fn mask(pitches: impl IntoIterator<Item = u8>) -> u16 {
    pitches.into_iter().fold(0, |m, p| m | 1 << (p % 12))
}

fn shape_mask(root: u8, shape: &[u8]) -> u16 {
    shape.iter().fold(0, |m, i| m | 1 << ((root + i) % 12))
}

/// The chord the pitch classes `set` make over `bass` (a pitch class in the set), named as
/// "am7", "c/e", "d5", "dsus4"; none when they make none of the shapes it knows. Of two names
/// that fit (am7 and c6), the one on the bass wins; else the simpler shape. A bass that is not
/// the root is written after a slash.
pub fn name(set: u16, bass: u8, flats: bool) -> Option<String> {
    let set = set & 0xFFF;
    if set.count_ones() < 2 {
        return None;
    }
    let bass = bass % 12;
    let mut best: Option<(bool, usize, u8)> = None;
    for (rank, (shape, _)) in SHAPES.iter().enumerate() {
        for root in 0..12u8 {
            if set & 1 << root == 0 || shape_mask(root, shape) != set {
                continue;
            }
            let on_bass = root == bass;
            if best.is_none_or(|(b, r, _)| (on_bass && !b) || (on_bass == b && rank < r)) {
                best = Some((on_bass, rank, root));
            }
        }
    }
    let (_, rank, root) = best?;
    let suffix = SHAPES[rank].1;
    let base = format!("{}{suffix}", pc_name(root, flats));
    Some(if root == bass { base } else { format!("{base}/{}", pc_name(bass, flats)) })
}

/// What the live display says for the pitches held: one note's name with its octave, else
/// the chord they make, else their names ("c e f#"); none for none.
pub fn held_words(pitches: &[u8], flats: bool) -> Option<String> {
    let mut p: Vec<u8> = pitches.to_vec();
    p.sort_unstable();
    p.dedup();
    match p.as_slice() {
        [] => None,
        [one] => Some(note_name(*one, flats)),
        [low, ..] => name(mask(p.iter().copied()), *low, flats).or_else(|| {
            // Their classes from the lowest up, each once.
            let mut seen: Vec<u8> = Vec::new();
            for pc in p.iter().map(|x| x % 12) {
                if !seen.contains(&pc) {
                    seen.push(pc);
                }
            }
            Some(seen.iter().map(|pc| pc_name(*pc, flats)).collect::<Vec<_>>().join(" "))
        }),
    }
}

/// A label over the roll: what sounds from `start` for `length` ticks.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Label {
    pub start: i64,
    pub length: i64,
    pub text: String,
}

/// Whether `notes` (by start) are a run: 4 or more, each starting less than an 8th after the
/// last, none overlapping the next, mostly (3 in 4) a step or two apart.
pub fn is_run(notes: &[NoteKey]) -> bool {
    if notes.len() < 4 {
        return false;
    }
    let pairs: Vec<(&NoteKey, &NoteKey)> = notes.iter().zip(notes.iter().skip(1)).collect();
    let fast = pairs.iter().all(|(a, b)| b.start - a.start < ARP_WINDOW / 2 && a.start + a.length <= b.start);
    let steps = pairs.iter().filter(|(a, b)| a.pitch.abs_diff(b.pitch) <= 2).count();
    fast && steps * 4 >= pairs.len() * 3
}

/// A chord's name without its bass ("am" of "am/e").
fn base(name: &str) -> &str {
    name.split('/').next().unwrap_or(name)
}

/// The labels of `notes` in an arrangement with bars `bar` ticks long (see the module text).
pub fn labels(notes: &[NoteKey], bar: i64, flats: bool) -> Vec<Label> {
    let bar = bar.max(1);
    let mut cuts: Vec<i64> = notes.iter().flat_map(|n| [n.start, n.start + n.length]).collect();
    cuts.sort_unstable();
    cuts.dedup();
    // 1. Block chords: the notes sounding over each stretch between two cuts.
    let mut by_start: Vec<&NoteKey> = notes.iter().collect();
    by_start.sort_by_key(|n| n.start);
    let mut out: Vec<Label> = Vec::new();
    let mut covered: Vec<(i64, i64)> = Vec::new();
    let mut active: Vec<&NoteKey> = Vec::new();
    let mut next = 0;
    for w in cuts.windows(2) {
        let (a, b) = (w[0], w[1]);
        active.retain(|n| n.end() > a);
        while let Some(n) = by_start.get(next).filter(|n| n.start <= a) {
            if n.end() > a {
                active.push(n);
            }
            next += 1;
        }
        let set = mask(active.iter().map(|n| n.pitch));
        let Some(bass) = active.iter().map(|n| n.pitch).min() else { continue };
        // A stab (its notes struck together) may be short; anything else lasts a 16th.
        let struck = active.iter().all(|n| n.start >= a - STAB_SPREAD && n.start <= a);
        if b - a < if struck { MIN_STAB } else { MIN_SPAN } || set.count_ones() < 2 {
            continue;
        }
        let Some(text) = name(set, bass, flats) else { continue };
        // Two classes only as a power chord.
        if set.count_ones() == 2 && !text.split('/').next().is_some_and(|t| t.ends_with('5')) {
            continue;
        }
        covered.push((a, b));
        out.push(Label { start: a, length: b - a, text });
    }
    // 2. Arpeggios, beat by beat, of the notes no block chord covers.
    let mut beats: std::collections::BTreeMap<i64, Vec<NoteKey>> = std::collections::BTreeMap::new();
    for n in by_start {
        let i = covered.partition_point(|(_, e)| *e <= n.start);
        if covered.get(i).is_some_and(|(s, _)| *s < n.end()) {
            continue;
        }
        beats.entry(n.start.div_euclid(ARP_WINDOW)).or_default().push(*n);
    }
    for group in beats.values() {
        if !(3..=8).contains(&group.len()) || is_run(group) {
            continue;
        }
        let set = mask(group.iter().map(|n| n.pitch));
        let Some(bass) = group.iter().map(|n| n.pitch).min() else { continue };
        if set.count_ones() < 3 {
            continue;
        }
        if let Some(text) = name(set, bass, flats) {
            let start = group[0].start;
            let end = group.iter().map(NoteKey::end).max().unwrap_or(start);
            out.push(Label { start, length: end - start, text });
        }
    }
    out.sort_by_key(|l| l.start);
    // 3. One label for a chord that goes on (a beat's gap at most).
    let mut merged: Vec<Label> = Vec::new();
    for l in out {
        match merged.last_mut() {
            // The same chord over another bass is the same chord going on; it is named as it
            // stands on its root, when it does somewhere.
            Some(last) if base(&last.text) == base(&l.text) && l.start - (last.start + last.length) <= MERGE_GAP => {
                last.length = (l.start + l.length - last.start).max(last.length);
                if !l.text.contains('/') {
                    last.text = l.text;
                }
            }
            _ => merged.push(l),
        }
    }
    // 4. Long single notes, alone in a quiet bar.
    let mut per_bar: std::collections::HashMap<i64, usize> = std::collections::HashMap::new();
    for n in notes {
        *per_bar.entry(n.start.div_euclid(bar)).or_default() += 1;
    }
    for n in notes {
        if n.length < ARP_WINDOW || per_bar.get(&n.start.div_euclid(bar)).is_none_or(|c| *c > 2) {
            continue;
        }
        let alone = !notes.iter().any(|o| o != n && o.start < n.end() && o.end() > n.start);
        if alone && !merged.iter().any(|l| l.start <= n.start && l.start + l.length > n.start) {
            merged.push(Label { start: n.start, length: n.length, text: note_name(n.pitch, flats) });
        }
    }
    merged.sort_by_key(|l| l.start);
    // 5. Busy bars say nothing.
    let mut count: std::collections::HashMap<i64, usize> = std::collections::HashMap::new();
    for l in &merged {
        *count.entry(l.start.div_euclid(bar)).or_default() += 1;
    }
    merged.retain(|l| count.get(&l.start.div_euclid(bar)).is_some_and(|c| *c <= MAX_PER_BAR));
    merged
}

/// Which labels fit, at `x_of(tick)` across, each `width(text)` wide plus `gap`: the longest
/// lasting first; one that would touch a kept one is left out. Returns the kept ones' indices,
/// left to right.
pub fn lay_out(labels: &[Label], x_of: impl Fn(i64) -> f32, width: impl Fn(&str) -> f32, gap: f32) -> Vec<usize> {
    let mut order: Vec<usize> = (0..labels.len()).collect();
    order.sort_by_key(|i| std::cmp::Reverse(labels[*i].length));
    let mut kept: Vec<(usize, f32, f32)> = Vec::new();
    for i in order {
        let x = x_of(labels[i].start);
        let w = width(&labels[i].text);
        if kept.iter().all(|(_, a, b)| x + w + gap <= *a || x >= *b + gap) {
            kept.push((i, x, x + w));
        }
    }
    kept.sort_by(|a, b| a.1.total_cmp(&b.1));
    kept.into_iter().map(|k| k.0).collect()
}

/// The pitch each written pitch sounds at with snap to scale on `root` in `mode`: the nearest
/// pitch of the scale, ties going down (see `chords::snap`).
pub fn snap_map(root: u8, mode: &str) -> [u8; 128] {
    let pcs = scales::pitch_classes(root, mode);
    let tones: Vec<u8> = (0..12u8).filter(|p| pcs[usize::from(*p)]).collect();
    std::array::from_fn(|p| crate::model::chords::snap(p as u8, &tones))
}

#[cfg(test)]
mod tests;
