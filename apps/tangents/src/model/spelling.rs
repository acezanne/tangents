//! A scale written out: its notes one octave up from the root (the octave included), each with a
//! letter name and an accidental, for the key panel's staff; and where those notes sit on a
//! fretted instrument's strings, for its tablature.
//!
//! **Spelling.** The tonic is the root's natural letter, or for a black key the sharp of the
//! letter below or the flat of the letter above, whichever writes the whole scale more simply
//! (a tie goes to the sharp, the name the app shows: f♯ major over g♭, d♯ minor over e♭). Each
//! later note takes a letter at or after the one before (the letters climb with the pitches) and
//! an accidental of at most two. Among those writings the simplest wins: a letter used twice
//! costs most (20), then a double accidental (8), a scale with both sharps and flats (4), a
//! single accidental (2), and a minor third written as a raised second where it is the scale's
//! only third (1). So a seven-note scale gets one letter per degree whenever it can (d harmonic
//! minor: d e f g a b♭ c♯), and the others follow the same rule: pentatonic scales skip letters
//! rather than repeat one and keep their minor third a third (f minor pentatonic: f a♭ b♭ c e♭),
//! a white key outside a seven-note scale is always written natural, so the blues' extra note
//! shares a letter with its neighbour (a minor blues: a c d d♯ e g), whole tone
//! uses sharps from a natural or sharp tonic (c d e f♯ g♯ a♯), and the chromatic scale climbs in
//! sharps, or in flats from a flat tonic. Equal writings keep the one with fewer flats.
//!
//! **Tablature.** The scale is moved by octaves so its root falls in the instrument's lowest
//! octave (from its lowest open string up), then played in the lowest position that holds every
//! note: a window of five frets (open strings too at the nut), each note on the string the one
//! before was on while it fits, else on the lowest-tuned string that has it there. Re-entrant
//! strings (the ukulele's high g, the banjo's short fifth string) are tried by their pitch, not
//! their place; the banjo's fifth string starts at the fifth fret, so it is fretted from the
//! sixth up (numbered as the neck's frets) or played open as the drone.

use crate::model::scales;

/// The natural notes' pitch classes, C D E F G A B.
const NAT: [u8; 7] = [0, 2, 4, 5, 7, 9, 11];
/// Their letters, lowercase.
pub const LETTERS: [char; 7] = ['c', 'd', 'e', 'f', 'g', 'a', 'b'];

/// The pitch the panel writes a scale's root at: its pitch class in the octave from middle c.
pub const ROOT_BASE: u8 = 60;

/// One written note.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Spelled {
    /// The letter, C = 0 … B = 6.
    pub letter: u8,
    /// Sharps (positive) or flats (negative), at most two.
    pub acc: i8,
    /// The pitch it sounds.
    pub midi: u8,
    /// Its place on the staff: octave × 7 + letter (middle c is 28).
    pub step: i32,
}

impl Spelled {
    /// "c", "f♯", "b♭", "e♭♭".
    pub fn name(&self) -> String {
        let mut s = String::from(LETTERS[usize::from(self.letter % 7)]);
        let sign = if self.acc > 0 { '♯' } else { '♭' };
        for _ in 0..self.acc.unsigned_abs() {
            s.push(sign);
        }
        s
    }
}

/// The accidental that takes letter `letter`'s natural to pitch class `pc`: −6 … 5.
fn acc_of(letter: u8, pc: u8) -> i8 {
    let d = (i16::from(pc) - i16::from(NAT[usize::from(letter % 7)])).rem_euclid(12);
    (if d > 5 { d - 12 } else { d }) as i8
}

/// What an accidental costs (None: more than two).
fn acc_cost(a: i8) -> Option<u32> {
    match a.unsigned_abs() {
        0 => Some(0),
        1 => Some(2),
        2 => Some(8),
        _ => None,
    }
}

const COLLISION: u32 = 20;
const MIXED: u32 = 4;
/// A minor third written as a raised second, in a scale whose only third it is.
const SECOND_FOR_THIRD: u32 = 1;

/// The best letters (offsets from the tonic's, 0..=6) for `steps` from a tonic of letter
/// `tonic`, and their cost; None when some note has no letter within two accidentals.
fn letters_for(root: u8, tonic: u8, tonic_acc: i8, steps: &[u8]) -> Option<(u32, Vec<u8>)> {
    // State: the letter offset of the note before, sharps used, flats used.
    #[derive(Clone)]
    struct Best {
        cost: u32,
        // Ties go to the writing with fewer flats.
        flats: u32,
        path: Vec<u8>,
    }
    let idx = |k: u8, s: bool, f: bool| usize::from(k) * 4 + usize::from(s) * 2 + usize::from(f);
    let mut table: Vec<Option<Best>> = vec![None; 7 * 4];
    let first = acc_cost(tonic_acc)?;
    let minor_third = steps.contains(&3) && !steps.contains(&4);
    // Outside seven-note scales a white key is always its own letter (no f♭ for e).
    let heptatonic = steps.len() == 7;
    table[idx(0, tonic_acc > 0, tonic_acc < 0)] = Some(Best { cost: first, flats: u32::from(tonic_acc < 0), path: vec![0] });
    for &s in steps.iter().skip(1) {
        let pc = (root + s) % 12;
        let mut next: Vec<Option<Best>> = vec![None; 7 * 4];
        for (i, cell) in table.iter().enumerate() {
            let Some(b) = cell else { continue };
            let (prev, sharp, flat) = ((i / 4) as u8, i % 4 >= 2, i % 2 == 1);
            for k in prev..7 {
                let a = acc_of(tonic + k, pc);
                let Some(c) = acc_cost(a) else { continue };
                if !heptatonic && a != 0 && NAT.contains(&pc) {
                    continue;
                }
                let third = if minor_third && s == 3 && k != 2 { SECOND_FOR_THIRD } else { 0 };
                let cost = b.cost + c + third + if k == prev { COLLISION } else { 0 };
                let j = idx(k, sharp || a > 0, flat || a < 0);
                let flats = b.flats + u32::from(a < 0);
                if next[j].as_ref().is_none_or(|n| (cost, flats) < (n.cost, n.flats)) {
                    let mut path = b.path.clone();
                    path.push(k);
                    next[j] = Some(Best { cost, flats, path });
                }
            }
        }
        table = next;
    }
    table
        .into_iter()
        .enumerate()
        .filter_map(|(i, b)| b.map(|b| (b.cost + if i % 4 == 3 { MIXED } else { 0 }, b.flats, b.path)))
        .fold(None, |best: Option<(u32, u32, Vec<u8>)>, c| if best.as_ref().is_none_or(|b| (c.0, c.1) < (b.0, b.1)) { Some(c) } else { best })
        .map(|(cost, _, path)| (cost, path))
}

/// Mode `mode` on `root` (pitch class) written out from [`ROOT_BASE`]'s octave: its notes up to
/// the octave, included. None for an unknown mode.
pub fn spell(root: u8, mode: &str) -> Option<Vec<Spelled>> {
    let steps = scales::steps(mode)?;
    Some(spell_steps(root % 12, &steps))
}

/// [`spell`] for the notes `steps` semitones above `root` (ascending, from 0).
pub fn spell_steps(root: u8, steps: &[u8]) -> Vec<Spelled> {
    let root = root % 12;
    let steps: Vec<u8> = if steps.first() == Some(&0) { steps.to_vec() } else { std::iter::once(0).chain(steps.iter().copied()).collect() };
    // The tonic's candidates: its natural letter; for a black key the sharp below (first: the
    // app's name) and the flat above.
    let candidates: Vec<(u8, i8)> = match NAT.iter().position(|n| *n == root) {
        Some(l) => vec![(l as u8, 0)],
        None => {
            let below = NAT.iter().rposition(|n| *n < root).unwrap_or(0) as u8;
            vec![(below, 1), ((below + 1) % 7, -1)]
        }
    };
    let mut best: Option<(u32, u8, i8, Vec<u8>)> = None;
    for (letter, acc) in candidates {
        if let Some((cost, path)) = letters_for(root, letter, acc, &steps)
            && best.as_ref().is_none_or(|b| cost < b.0)
        {
            best = Some((cost, letter, acc, path));
        }
    }
    // Every scale has a writing (each pitch class is within two of some letter); the plain
    // sharps are the fallback all the same.
    let (_, tonic, tonic_acc, path) = best.unwrap_or_else(|| (0, 0, 0, Vec::new()));
    if path.len() != steps.len() {
        return plain(root, &steps);
    }
    let m0 = i32::from(ROOT_BASE + root);
    let octave = (m0 - i32::from(tonic_acc) - i32::from(NAT[usize::from(tonic)])) / 12 - 1;
    let step0 = octave * 7 + i32::from(tonic);
    let mut out: Vec<Spelled> = steps
        .iter()
        .zip(&path)
        .map(|(s, k)| {
            let letter = (tonic + k) % 7;
            let midi = ROOT_BASE + root + s;
            Spelled { letter, acc: acc_of(letter, midi % 12), midi, step: step0 + i32::from(*k) }
        })
        .collect();
    let top = Spelled { midi: out[0].midi + 12, step: out[0].step + 7, ..out[0] };
    out.push(top);
    out
}

/// Sharps throughout (never reached in practice; see [`spell_steps`]).
fn plain(root: u8, steps: &[u8]) -> Vec<Spelled> {
    let mut out: Vec<Spelled> = steps
        .iter()
        .chain(std::iter::once(&12))
        .map(|s| {
            let midi = ROOT_BASE + root + s;
            let pc = midi % 12;
            let letter = NAT.iter().rposition(|n| *n <= pc).unwrap_or(0) as u8;
            Spelled { letter, acc: acc_of(letter, pc), midi, step: i32::from(midi / 12 - 1) * 7 + i32::from(letter) }
        })
        .collect();
    out.dedup_by_key(|s| s.midi);
    out
}

// ---- chords ---------------------------------------------------------------------------------

/// The letters (offsets from the root's) of a chord's stack by its kind: thirds for the stacked
/// kinds, sus2 1-2-5, sus4 1-4-5, a fifth 1-5, quartal 1-4-7, a cluster 1-2-3.
fn chord_letters(kind: crate::model::chords::Kind, n: usize) -> Vec<u8> {
    use crate::model::chords::Kind;
    match kind {
        Kind::Sus2 => vec![0, 1, 4],
        Kind::Sus4 => vec![0, 3, 4],
        Kind::Fifth => vec![0, 4],
        Kind::Quartal => vec![0, 3, 6],
        Kind::Cluster => vec![0, 1, 2],
        _ => (0..n as u8).map(|k| 2 * k).collect(),
    }
}

/// The letter offset an interval is written with when its kind's letters do not do (a stack
/// from a scale of another size).
fn letter_of_interval(iv: u8) -> u8 {
    [0, 1, 1, 2, 2, 3, 4, 4, 5, 5, 6, 6][usize::from(iv % 12)]
}

/// The chord `a`'s voiced tones written on the staff in the key of `key_root` `key_mode`: the
/// root as the key writes it when it is a note of the key (else the simpler of its sharp and
/// flat names), each tone on its letter in the chord's stack (thirds: c e g b d; sus4: c f g),
/// stacked upward from the root near middle c (lower when the stack is tall). Ascending.
pub fn spell_chord(key_root: u8, key_mode: &str, a: &crate::model::chords::Abs, voicing: crate::model::chords::Voicing) -> Vec<Spelled> {
    let full = a.full();
    let voiced = a.tones(voicing);
    let key = spell(key_root, key_mode).unwrap_or_default();
    // The root's candidates: the key's writing, else natural / sharp below / flat above.
    let root_pc = a.root % 12;
    let mut candidates: Vec<u8> = key.iter().filter(|n| n.midi % 12 == root_pc).map(|n| n.letter).take(1).collect();
    if candidates.is_empty() {
        candidates = match NAT.iter().position(|n| *n == root_pc) {
            Some(l) => vec![l as u8],
            None => {
                let below = NAT.iter().rposition(|n| *n < root_pc).unwrap_or(0) as u8;
                vec![below, (below + 1) % 7]
            }
        };
    }
    let by_kind = chord_letters(a.kind, full.len());
    let offsets = |use_kind: bool| -> Vec<u8> {
        a.stack
            .iter()
            .enumerate()
            .map(|(i, iv)| if use_kind { by_kind.get(i).copied().unwrap_or_else(|| letter_of_interval(*iv)) } else { letter_of_interval(*iv) })
            .collect()
    };
    let cost_of = |letter: u8, offs: &[u8]| -> Option<u32> { full.iter().zip(offs).map(|(pc, o)| acc_cost(acc_of(letter + o, *pc))).sum() };
    let mut best: Option<(u32, u8, Vec<u8>)> = None;
    for letter in &candidates {
        for use_kind in [true, false] {
            let offs = offsets(use_kind);
            if let Some(c) = cost_of(*letter, &offs)
                && best.as_ref().is_none_or(|b| c < b.0)
            {
                best = Some((c, *letter, offs));
            }
        }
    }
    let Some((_, letter, offs)) = best else { return Vec::new() };
    // The root near middle c; a tall stack (past an octave and a half) starts an octave lower.
    let span = offs.iter().copied().max().unwrap_or(0);
    let octave = if span > 9 && root_pc >= 5 { 3 } else { 4 };
    let root_step = octave * 7 + i32::from(letter);
    let mut out: Vec<Spelled> = full
        .iter()
        .zip(&offs)
        .filter(|(pc, _)| voiced.contains(pc))
        .map(|(pc, o)| {
            let step = root_step + i32::from(*o);
            let l = step.rem_euclid(7) as u8;
            let acc = acc_of(l, *pc);
            let midi = (12 * (step.div_euclid(7) + 1) + i32::from(NAT[usize::from(l)]) + i32::from(acc)).clamp(0, 127) as u8;
            Spelled { letter: l, acc, midi, step }
        })
        .collect();
    out.sort_by_key(|s| (s.step, s.midi));
    out.dedup_by_key(|s| s.step);
    out
}

// ---- tablature ------------------------------------------------------------------------------

/// A string: its label, its open pitch, and where it starts on the neck (0 at the nut; the
/// banjo's short fifth string at the fifth fret).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Str {
    pub label: &'static str,
    pub open: u8,
    pub nut: u8,
}

const fn s(label: &'static str, open: u8) -> Str {
    Str { label, open, nut: 0 }
}

/// The ways a scale is shown, where one shows at a time (the chord sheet's key).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Part {
    Keyboard,
    #[default]
    Staff,
    Tab,
}

/// The fretted instruments the tablature shows (an app-wide choice, kept in the prefs).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum TabInstrument {
    #[default]
    Guitar,
    Bass,
    Ukulele,
    Banjo,
}

/// Guitar, standard: e a d g b e.
const GUITAR: [Str; 6] = [s("e", 40), s("a", 45), s("d", 50), s("g", 55), s("b", 59), s("e", 64)];
/// Four-string bass: e a d g.
const BASS: [Str; 4] = [s("e", 28), s("a", 33), s("d", 38), s("g", 43)];
/// Ukulele, re-entrant: the high g, then c e a.
const UKULELE: [Str; 4] = [s("g", 67), s("c", 60), s("e", 64), s("a", 69)];
/// Five-string banjo in open g: the short fifth string (high g, from the fifth fret), then d g b d.
const BANJO: [Str; 5] = [Str { label: "g", open: 67, nut: 5 }, s("d", 50), s("g", 55), s("b", 59), s("d", 62)];

impl TabInstrument {
    pub const ALL: [TabInstrument; 4] = [TabInstrument::Guitar, TabInstrument::Bass, TabInstrument::Ukulele, TabInstrument::Banjo];

    pub fn name(self) -> &'static str {
        match self {
            TabInstrument::Guitar => "guitar",
            TabInstrument::Bass => "bass",
            TabInstrument::Ukulele => "ukulele",
            TabInstrument::Banjo => "banjo",
        }
    }

    pub fn parse(s: &str) -> Option<TabInstrument> {
        TabInstrument::ALL.into_iter().find(|t| t.name() == s)
    }

    /// The strings, from the one drawn lowest in the tab (the highest-numbered string) to the
    /// top line (the first string).
    pub fn strings(self) -> &'static [Str] {
        match self {
            TabInstrument::Guitar => &GUITAR,
            TabInstrument::Bass => &BASS,
            TabInstrument::Ukulele => &UKULELE,
            TabInstrument::Banjo => &BANJO,
        }
    }
}

/// The fret (as the neck numbers it) that plays `pitch` on `s`, if it can.
pub fn fret_on(s: Str, pitch: u8) -> Option<u8> {
    match pitch.checked_sub(s.open)? {
        0 => Some(0),
        d => Some(d + s.nut),
    }
}

/// The pitch fret `fret` plays on `s` (0: open).
#[cfg(test)]
pub fn pitch_at(s: Str, fret: u8) -> u8 {
    if fret == 0 { s.open } else { s.open + fret.saturating_sub(s.nut) }
}

/// How far `pitches` move so their first lies in the instrument's lowest octave (semitones).
pub fn shift_for(strings: &[Str], first: u8) -> i16 {
    let low = strings.iter().map(|s| s.open).min().unwrap_or(40);
    let mut shift = 0i16;
    while i16::from(first) + shift >= i16::from(low) + 12 {
        shift -= 12;
    }
    while i16::from(first) + shift < i16::from(low) {
        shift += 12;
    }
    shift
}

/// Frets for `pitches` (ascending, already in the instrument's range) on `strings`: (string
/// index, fret) each, in the lowest position that holds them all (see the module text).
pub fn frets(strings: &[Str], pitches: &[u8]) -> Vec<(usize, u8)> {
    for p in 0u8..=15 {
        if let Some(f) = in_position(strings, pitches, p) {
            return f;
        }
    }
    // Out of every position's reach: each note on the string with its lowest fret.
    pitches
        .iter()
        .map(|&n| strings.iter().enumerate().filter_map(|(i, s)| fret_on(*s, n).map(|f| (i, f))).min_by_key(|x| x.1).unwrap_or((0, 0)))
        .collect()
}

/// The notes in position `p` (frets `p` … `p + 4`; open strings while `p` is at most 2).
fn in_position(strings: &[Str], pitches: &[u8], p: u8) -> Option<Vec<(usize, u8)>> {
    let fits = |s: Str, n: u8| -> Option<u8> {
        let f = fret_on(s, n)?;
        let ok = if f == 0 { p <= 2 } else { f >= p.max(1) && f <= p + 4 && f > s.nut };
        ok.then_some(f)
    };
    let mut out: Vec<(usize, u8)> = Vec::with_capacity(pitches.len());
    for &n in pitches {
        let prev = out.last().map(|x| x.0);
        let stay = prev.and_then(|i| fits(strings[i], n).map(|f| (i, f)));
        let pick = stay.or_else(|| {
            let mut c: Vec<(usize, u8)> = strings.iter().enumerate().filter_map(|(i, s)| fits(*s, n).map(|f| (i, f))).collect();
            c.sort_by_key(|x| strings[x.0].open);
            let floor = prev.map_or(0, |i| strings[i].open);
            c.iter().copied().find(|x| strings[x.0].open >= floor).or_else(|| c.first().copied())
        })?;
        out.push(pick);
    }
    Some(out)
}

/// The scale's tab on `inst`: the notes' (string, fret) and the shift applied to their pitches.
pub fn tab(inst: TabInstrument, notes: &[Spelled]) -> Vec<(usize, u8)> {
    let strings = inst.strings();
    let Some(first) = notes.first() else { return Vec::new() };
    let shift = shift_for(strings, first.midi);
    let pitches: Vec<u8> = notes.iter().map(|n| (i16::from(n.midi) + shift).clamp(0, 127) as u8).collect();
    frets(strings, &pitches)
}

#[cfg(test)]
mod tests;
