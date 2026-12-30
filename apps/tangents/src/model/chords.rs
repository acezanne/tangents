//! The chord field: chords built from a track's scale, and how a chosen one re-pitches what
//! the instrument tracks play, live.
//!
//! A scale of N notes gives N columns (its degrees, as roman numerals) and rows of chord kinds:
//! the basic row stacks every other scale note (1-3-5), the others add the 7th, 9th, 11th and
//! 13th (guitar-style shell voicings by default), sus2 and sus4, the open fifth, quartal stacks
//! and clusters. Rows that degenerate for a scale size, or repeat another row, are left out.
//! The chord panel's grid shows the kinds of [`Kind::GRID`], then three rows of chords from
//! outside the scale (see [`off`]); the other kinds are in the super matrix.
//!
//! A chosen chord ([`Pick`]) re-pitches a track by a map from written to sounding pitch
//! ([`maps`]): "snap" moves each note to the nearest chord tone, "shift" moves it along the
//! scale by the chord's degree, and "shift + snap strong" shifts every note and snaps those on a
//! beat or a beat long (the engine tells them apart, so this has two maps: weak and strong). A
//! track's role can make it play the chord's bass tone only, or leave it as written. Nothing
//! here knows about time: a later stored stream of chord changes can drive the same maps.

pub mod off;

use crate::model::scales;
use serde::{Deserialize, Serialize};

/// The chord kinds, one row each, in the order the field shows them.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Triad,
    Seventh,
    Ninth,
    Eleventh,
    Thirteenth,
    Sus2,
    Sus4,
    Fifth,
    Quartal,
    Cluster,
}

impl Kind {
    pub const ALL: [Kind; 10] = [Kind::Triad, Kind::Seventh, Kind::Ninth, Kind::Eleventh, Kind::Thirteenth, Kind::Sus2, Kind::Sus4, Kind::Fifth, Kind::Quartal, Kind::Cluster];

    /// The kinds with a row in the chord panel's grid.
    pub const GRID: [Kind; 7] = [Kind::Triad, Kind::Seventh, Kind::Ninth, Kind::Eleventh, Kind::Thirteenth, Kind::Sus2, Kind::Sus4];

    /// Notes stacked in thirds (every other scale note) for the stacked kinds, else none.
    fn stack(self) -> Option<usize> {
        match self {
            Kind::Triad => Some(3),
            Kind::Seventh => Some(4),
            Kind::Ninth => Some(5),
            Kind::Eleventh => Some(6),
            Kind::Thirteenth => Some(7),
            _ => None,
        }
    }
}

/// How the 9th, 11th and 13th rows are voiced.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Voicing {
    /// Guitar-style shells: 9th = root, 3rd, 7th, 9th; 11th = root, 7th, 9th, 11th (major 3rd)
    /// or root, 3rd, 7th, 11th (minor 3rd); 13th = root, 3rd, 7th, 13th.
    #[default]
    Shell,
    /// Every note of the stack.
    Full,
}

/// How a following track's notes move to the chord.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Rule {
    /// Each note to the nearest chord tone (ties down).
    #[default]
    Snap,
    /// Each note along the scale by the chord's degree (its contour kept).
    Shift,
    /// Shift, then snap the strong notes (on a beat, or a beat long or longer).
    ShiftSnap,
}

/// What an instrument track does with the chord.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Role {
    /// The rule.
    #[default]
    Follow,
    /// Every note plays the chord's bass tone, in its own octave.
    Root,
    /// As written.
    Ignore,
}

/// When a chosen chord comes in while playing.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Timing {
    Now,
    Beat,
    #[default]
    Bar,
}

/// How a chord change is approached while playing (see [`lead_window`]): not at all, from an
/// eighth or a quarter note before it, or from a length of one's own ([`Field::lead_custom`]).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum LeadIn {
    Off,
    #[default]
    Eighth,
    Quarter,
    Custom,
}

/// The lengths a custom lead-in steps through, beats: 1/32 to a bar (of 4/4).
pub const LEAD_CUSTOM: [f64; 10] = [0.125, 0.25, 0.375, 0.5, 0.75, 1.0, 1.5, 2.0, 3.0, 4.0];
/// A custom lead-in's length when none was set: a dotted eighth.
pub const LEAD_CUSTOM_DEFAULT: f64 = 0.75;
/// A lead-in's step: a sixteenth note.
pub const LEAD_STEP: f64 = 0.25;

/// A lead-in length in beats as a note value: "1/32" … "3/4", "1 bar" for four beats.
pub fn lead_words(beats: f64) -> String {
    if (beats - 4.0).abs() < 1e-9 {
        return "1 bar".into();
    }
    // In 32nd notes, reduced.
    let n = (beats * 8.0).round().max(1.0) as i64;
    let mut d = 32;
    let mut n2 = n;
    while n2 % 2 == 0 && d > 1 {
        n2 /= 2;
        d /= 2;
    }
    format!("{n2}/{d}")
}

/// A custom lead-in length `beats` moved `by` places along [`LEAD_CUSTOM`] (snapped to the
/// nearest first).
pub fn lead_stepped(beats: f64, by: i32) -> f64 {
    let i = LEAD_CUSTOM.iter().enumerate().min_by(|a, b| (a.1 - beats).abs().total_cmp(&(b.1 - beats).abs())).map_or(0, |(i, _)| i);
    let j = (i as i64 + i64::from(by)).clamp(0, LEAD_CUSTOM.len() as i64 - 1) as usize;
    LEAD_CUSTOM[j]
}

/// The lead-in before a change at `since` beats after the change before it, for a lead-in
/// `beats` long, at `spb` samples a beat: how many samples before the change it starts (never
/// before the change before) and its steps (sixteenths, at least one); none when off.
pub fn lead_window(beats: f64, since: f64, spb: f64) -> Option<(i64, u8)> {
    let eff = beats.min(since);
    if eff.is_nan() || eff <= 1e-6 {
        return None;
    }
    let len = (eff * spb).round() as i64;
    let steps = (eff / LEAD_STEP).round().clamp(1.0, 64.0) as u8;
    (len >= 1).then_some((len, steps))
}

/// The chosen chord: a cell of the field.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Pick {
    /// The scale degree, from 0.
    pub degree: usize,
    pub kind: Kind,
    /// The mode it was borrowed from (none: each track's own scale).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mode: Option<String>,
    /// An absolute chord (a scratchpad chord, see [`Abs`]): it sounds as itself in any key; the
    /// degree and mode are then unused (0, none).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub abs: Option<Abs>,
}

impl Pick {
    /// A pick of absolute chord `a`.
    pub fn of_abs(a: Abs) -> Pick {
        Pick { degree: 0, kind: a.kind, mode: None, abs: Some(a) }
    }

    /// The chord this pick plays as an absolute chord, on a track in key `root`, `mode`.
    pub fn absolute(&self, root: u8, mode: &str, voicing: Voicing) -> Option<Abs> {
        match &self.abs {
            Some(a) => Some(a.clone()),
            None => realise(self, root, mode, voicing).map(|(_, c)| Abs::of(&c)),
        }
    }
}

/// A chord in absolute terms: its root's pitch class, its kind, and its stack (every note,
/// voiced or not) as semitones above the root, in stack order. It keeps its identity whatever
/// the key: the chord scratchpad holds these (see `app::chord_panel`).
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Abs {
    pub root: u8,
    pub kind: Kind,
    pub stack: Vec<u8>,
    /// The scale it brings with it (a chord from outside the key, see [`off`]): shifting moves
    /// notes into it. None: along the track's own scale.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub implied: Option<Implied>,
}

/// The scale an off-scale chord implies: a mode on a root (pitch class).
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Implied {
    pub root: u8,
    pub mode: String,
}

impl Implied {
    pub fn of(root: u8, mode: &str) -> Implied {
        Implied { root: root % 12, mode: mode.into() }
    }

    pub fn scale(&self) -> Option<Scale> {
        Scale::of(self.root, &self.mode)
    }
}

impl Abs {
    /// No chord at all, where a row of them has a gap (a song part's "off").
    pub fn rest() -> Abs {
        Abs { root: 0, kind: Kind::Triad, stack: Vec::new(), implied: None }
    }

    pub fn is_rest(&self) -> bool {
        self.stack.is_empty()
    }

    /// A chord of a scale made absolute.
    pub fn of(c: &Chord) -> Abs {
        let root = c.full.first().copied().unwrap_or(0) % 12;
        Abs { root, kind: c.kind, stack: c.full.iter().map(|t| (12 + t % 12 - root) % 12).collect(), implied: None }
    }

    /// Whether it is the same chord as `o`, whatever scale either brings with it.
    pub fn same(&self, o: &Abs) -> bool {
        self.root == o.root && self.stack == o.stack
    }

    /// Its name with its root written as the key of `root` `mode` writes it, on the staff too
    /// (see `spelling::spell_chord`); without a conventional name, its tones.
    pub fn name_in(&self, root: u8, mode: &str) -> String {
        let Some(n) = self.name() else { return self.symbol() };
        let written = crate::model::spelling::spell_chord(root, mode, self, Voicing::Full).into_iter().find(|t| t.midi % 12 == self.root % 12 && t.acc.abs() <= 1);
        let Some(t) = written else { return n };
        let letter = crate::model::spelling::LETTERS[usize::from(t.letter % 7)].to_ascii_uppercase();
        let sign = match t.acc {
            1 => "#",
            -1 => "b",
            _ => "",
        };
        format!("{letter}{sign}{}", n.get(scales::NOTE_NAMES[usize::from(self.root % 12)].len()..).unwrap_or(""))
    }

    /// Its stack's pitch classes, root first.
    pub fn full(&self) -> Vec<u8> {
        self.stack.iter().map(|s| (self.root + s) % 12).collect()
    }

    /// Its tones as voiced (pitch classes, root first): the 9th, 11th and 13th as shells (see
    /// [`Voicing::Shell`]) from their stack, as a scale's chord would be.
    pub fn tones(&self, voicing: Voicing) -> Vec<u8> {
        let full = self.full();
        let major = self.stack.get(1) == Some(&4);
        let shell: Option<&[usize]> = match (self.kind, voicing) {
            (Kind::Ninth, Voicing::Shell) => Some(&[0, 1, 3, 4]),
            (Kind::Eleventh, Voicing::Shell) if major => Some(&[0, 3, 4, 5]),
            (Kind::Eleventh, Voicing::Shell) => Some(&[0, 1, 3, 5]),
            (Kind::Thirteenth, Voicing::Shell) => Some(&[0, 1, 3, 6]),
            _ => None,
        };
        match shell {
            Some(idx) => {
                let t = dedup(idx.iter().filter_map(|i| full.get(*i).copied()));
                if t.len() >= 3 { t } else { full }
            }
            None => full,
        }
    }

    /// Its conventional name ("G7", "Am"), if it has one.
    pub fn name(&self) -> Option<String> {
        // Its root as players name chords outside a key: Db, Eb, F#, Ab, Bb.
        const ROOTS: [&str; 12] = ["C", "Db", "D", "Eb", "E", "F", "F#", "G", "Ab", "A", "Bb", "B"];
        let n = name(self.root, self.kind, &self.full())?;
        let sharp = scales::NOTE_NAMES[usize::from(self.root % 12)];
        Some(format!("{}{}", ROOTS[usize::from(self.root % 12)], &n[sharp.len()..]))
    }

    /// Its name, else its tones ("c f b").
    pub fn symbol(&self) -> String {
        self.name().unwrap_or_else(|| self.full().iter().map(|t| scales::NOTE_NAMES[usize::from(*t)].to_lowercase()).collect::<Vec<_>>().join(" "))
    }

    /// The degree of `scale` its root is on (none: outside the scale).
    pub fn degree_in(&self, scale: &Scale) -> Option<usize> {
        (0..scale.len()).find(|d| scale.pc(*d as i64) == self.root)
    }

    /// As a chord of `scale` (for the maps): on its root's degree, or on the scale note under
    /// its root when the root is outside the scale (shifting moves by that).
    pub fn chord(&self, scale: &Scale, voicing: Voicing) -> Chord {
        let below = |d: &usize| (i16::from(self.root) - i16::from(scale.pc(*d as i64))).rem_euclid(12);
        let degree = self.degree_in(scale).unwrap_or_else(|| (0..scale.len()).min_by_key(below).unwrap_or(0));
        Chord { degree, kind: self.kind, tones: self.tones(voicing), full: self.full(), name: self.name(), implied: self.implied.as_ref().and_then(Implied::scale) }
    }

    /// Its roman numeral in `scale` ("V7", "vi", "ii°", "viiø7"), when its root is a degree of
    /// the scale and it has a name; none otherwise.
    pub fn numeral(&self, scale: &Scale) -> Option<String> {
        const ROMAN: [&str; 12] = ["I", "II", "III", "IV", "V", "VI", "VII", "VIII", "IX", "X", "XI", "XII"];
        let d = self.degree_in(scale)?;
        let name = self.name()?;
        let suffix = name.get(scales::NOTE_NAMES[usize::from(self.root)].len()..).unwrap_or("");
        let r = ROMAN.get(d).copied().unwrap_or("?");
        let lower = r.to_lowercase();
        Some(match suffix {
            "m7b5" => format!("{lower}ø7"),
            "dim" => format!("{lower}°"),
            "dim7" => format!("{lower}°7"),
            "aug" => format!("{r}+"),
            s if s.starts_with('m') && !s.starts_with("maj") => format!("{lower}{}", &s[1..]),
            s => format!("{r}{s}"),
        })
    }
}

/// The field's state, saved with the project. Choosing is not an undo step.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Field {
    /// None: off, every note as written.
    pub pick: Option<Pick>,
    /// The modulation: the key and scale (root pitch class, mode) the tracks in the project's key
    /// are moved to, with the chord or without one. None: the project's own.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub key: Option<(u8, String)>,
    /// Which chord tone is lowest: 0 root position, 1 first inversion, …
    pub inversion: usize,
    /// The mode the matrix borrows from (none: the track's own).
    pub borrow: Option<String>,
    pub rule: Rule,
    pub voicing: Voicing,
    /// The lowest instrument track plays the bass tone (off by default).
    pub pin_lowest: bool,
    pub timing: Timing,
    /// How a change is approached while playing (off by default; a file that does not say was
    /// made when an eighth was the default, and keeps it: see [`Field::unsaid`]).
    #[serde(default = "unsaid_lead")]
    pub lead: LeadIn,
    /// The custom lead-in's length, beats (one of [`LEAD_CUSTOM`]).
    pub lead_custom: f64,
    /// Notes already sounding move through the lead-in too, struck again on each step (off by
    /// default: pads and basses hold, the moving notes walk).
    pub lead_held: bool,
    /// How many of the notes the chord moves do move, and their dimming (see `model::depth`);
    /// changing it is an undo step.
    #[serde(flatten)]
    pub depth: crate::model::depth::Depth,
    /// These settings hold for every chord, also where one in a part has its own transition
    /// (see `chord_params::Own`; those are kept, and count again once this is off).
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub everywhere: bool,
}

fn unsaid_lead() -> LeadIn {
    LeadIn::Eighth
}

impl Field {
    /// The settings of a file that says none (it was saved with what was the default then).
    pub fn unsaid() -> Field {
        Field { lead: unsaid_lead(), ..Field::default() }
    }
}

impl Default for Field {
    fn default() -> Self {
        Field {
            pick: None,
            key: None,
            inversion: 0,
            borrow: None,
            rule: Rule::Snap,
            voicing: Voicing::Shell,
            pin_lowest: false,
            timing: Timing::Bar,
            lead: LeadIn::Off,
            lead_custom: LEAD_CUSTOM_DEFAULT,
            lead_held: false,
            depth: crate::model::depth::Depth::default(),
            everywhere: false,
        }
    }
}

#[cfg(test)]
impl Field {
    /// The lead-in's length as set, beats (0: off).
    pub fn lead_beats(&self) -> f64 {
        crate::model::chord_params::Set::of(self).lead_beats()
    }
}

/// A scale on a root.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Scale {
    /// Pitch class of the root, C = 0.
    pub root: u8,
    /// Semitones above the root, ascending from 0.
    pub steps: Vec<u8>,
}

impl Scale {
    /// `mode` on `root` (none for an unknown mode).
    pub fn of(root: u8, mode: &str) -> Option<Scale> {
        let steps = scales::steps(mode).filter(|s| s.first() == Some(&0))?;
        Some(Scale { root: root % 12, steps })
    }

    pub fn len(&self) -> usize {
        self.steps.len()
    }

    pub fn is_empty(&self) -> bool {
        self.steps.is_empty()
    }

    /// Semitones above the root of scale index `i` (any integer: other octaves).
    fn at(&self, i: i64) -> i64 {
        let n = self.len().max(1) as i64;
        let step = self.steps.get(i.rem_euclid(n) as usize).copied().unwrap_or(0);
        i64::from(step) + 12 * i.div_euclid(n)
    }

    /// Pitch class of scale index `i`.
    pub fn pc(&self, i: i64) -> u8 {
        (i64::from(self.root) + self.at(i)).rem_euclid(12) as u8
    }

    /// Note names of the scale's degrees.
    pub fn note_name(&self, degree: usize) -> &'static str {
        scales::NOTE_NAMES[usize::from(self.pc(degree as i64))]
    }

    /// The chord of `kind` on `degree` (none when it degenerates in this scale).
    pub fn chord(&self, degree: usize, kind: Kind, voicing: Voicing) -> Option<Chord> {
        if degree >= self.len() {
            return None;
        }
        let d = degree as i64;
        let full = self.full_stack(d, kind)?;
        let tones = match (kind, voicing) {
            (Kind::Ninth | Kind::Eleventh | Kind::Thirteenth, Voicing::Shell) => {
                let major = (12 + i32::from(self.pc(d + 2)) - i32::from(self.pc(d))) % 12 == 4;
                let shell: &[i64] = match kind {
                    Kind::Ninth => &[0, 2, 6, 8],
                    Kind::Eleventh if major => &[0, 6, 8, 10],
                    Kind::Eleventh => &[0, 2, 6, 10],
                    _ => &[0, 2, 6, 12],
                };
                let tones = dedup(shell.iter().map(|o| self.pc(d + o)));
                if tones.len() >= 3 { tones } else { full.clone() }
            }
            _ => full.clone(),
        };
        let name = name(self.pc(d), kind, &full);
        Some(Chord { degree, kind, tones, full, name, implied: None })
    }

    /// The chord's notes as stacked: stacked kinds as far as the scale allows without repeating
    /// a pitch class, the others whole or not at all.
    fn full_stack(&self, d: i64, kind: Kind) -> Option<Vec<u8>> {
        if let Some(count) = kind.stack() {
            let mut tones = Vec::new();
            for k in 0..count as i64 {
                let pc = self.pc(d + 2 * k);
                if tones.contains(&pc) {
                    break;
                }
                tones.push(pc);
            }
            return (tones.len() >= 3).then_some(tones);
        }
        let offsets: &[i64] = match kind {
            Kind::Sus2 => &[0, 1, 4],
            Kind::Sus4 => &[0, 3, 4],
            Kind::Fifth => &[0, 4],
            Kind::Quartal => &[0, 3, 6],
            _ => &[0, 1, 2],
        };
        let tones = dedup(offsets.iter().map(|o| self.pc(d + o)));
        (tones.len() == offsets.len()).then_some(tones)
    }

    /// The grid's in-scale rows: every kind of [`Kind::GRID`] that does not degenerate, without
    /// repeats.
    pub fn matrix(&self, voicing: Voicing) -> Vec<Row> {
        let n = self.len();
        let mut rows: Vec<Row> = Vec::new();
        let mut last_stack = 0;
        for kind in Kind::GRID {
            let cells: Vec<Option<Chord>> = (0..n).map(|d| self.chord(d, kind, voicing)).collect();
            if cells.iter().any(Option::is_none) {
                continue;
            }
            // A stacked row the scale cannot make longer than the last one repeats it.
            let stacked = cells.iter().flatten().map(|c| c.full.len()).max().unwrap_or(0);
            if kind.stack().is_some() {
                if stacked <= last_stack {
                    continue;
                }
                last_stack = stacked;
            }
            let same = |r: &Row| r.cells.iter().zip(&cells).all(|(a, b)| a.as_ref().map(Chord::set) == b.as_ref().map(Chord::set));
            if rows.iter().any(same) {
                continue;
            }
            let label = row_label(kind, n, stacked);
            rows.push(Row { kind, label, cells });
        }
        rows
    }

    /// The roman numeral of `degree`: upper case for a major (or augmented, "+") basic chord,
    /// lower case for a minor (or diminished, "°") one, plain upper case otherwise.
    pub fn numeral(&self, degree: usize) -> String {
        const ROMAN: [&str; 12] = ["I", "II", "III", "IV", "V", "VI", "VII", "VIII", "IX", "X", "XI", "XII"];
        let r = ROMAN.get(degree).copied().unwrap_or("?");
        let iv = self.chord(degree, Kind::Triad, Voicing::Full).map(|c| intervals(&c.full));
        match iv.as_deref() {
            Some([0, 4, 7]) => r.to_string(),
            Some([0, 3, 7]) => r.to_lowercase(),
            Some([0, 3, 6]) => format!("{}°", r.to_lowercase()),
            Some([0, 4, 8]) => format!("{r}+"),
            _ => r.to_string(),
        }
    }

    /// Its pitch classes, a bit each (bit 0: C).
    pub fn mask(&self) -> u16 {
        (0..self.len() as i64).fold(0, |m, i| m | 1 << self.pc(i))
    }

    /// Whether every note of the scale is a tone of `chord` (snapping then changes nothing).
    pub fn covered_by(&self, chord: &Chord) -> bool {
        (0..self.len() as i64).all(|i| chord.tones.contains(&self.pc(i)))
    }
}

/// One row of the field.
#[derive(Clone, Debug, PartialEq)]
pub struct Row {
    pub kind: Kind,
    pub label: String,
    /// One per degree.
    pub cells: Vec<Option<Chord>>,
}

/// A chord of the field.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Chord {
    pub degree: usize,
    pub kind: Kind,
    /// Its tones as voiced (pitch classes, root first, in stack order): what snapping lands on.
    pub tones: Vec<u8>,
    /// Every note of its stack, voiced or not (pitch classes).
    pub full: Vec<u8>,
    /// A conventional name ("G13", "Am7", "Bdim") where its intervals make one.
    pub name: Option<String>,
    /// The scale it brings with it (see [`Abs::implied`]).
    pub implied: Option<Scale>,
}

impl Chord {
    /// Written pitch `p` of `scale` shifted to the chord: along the scale by its degree, or into
    /// the scale it brings with it.
    fn shifted(&self, p: u8, scale: &Scale) -> u8 {
        match &self.implied {
            Some(to) => off::shift_into(p, scale, to, self.full.first().copied().unwrap_or(0)),
            None => shift(p, scale, self.degree),
        }
    }

    /// The tone in the bass for `inversion` (0: the root).
    pub fn bass(&self, inversion: usize) -> u8 {
        self.tones.get(inversion % self.tones.len().max(1)).copied().unwrap_or(0)
    }

    fn set(&self) -> [bool; 12] {
        let mut s = [false; 12];
        for t in &self.tones {
            s[usize::from(t % 12)] = true;
        }
        s
    }
}

fn dedup(pcs: impl Iterator<Item = u8>) -> Vec<u8> {
    let mut out = Vec::new();
    for p in pcs {
        if !out.contains(&p) {
            out.push(p);
        }
    }
    out
}

/// Semitones of each tone above the first, sorted.
fn intervals(tones: &[u8]) -> Vec<u8> {
    let root = tones.first().copied().unwrap_or(0);
    let mut iv: Vec<u8> = tones.iter().map(|t| (12 + t - root) % 12).collect();
    iv.sort_unstable();
    iv
}

fn row_label(kind: Kind, n: usize, stacked: usize) -> String {
    match kind {
        Kind::Triad if n == 7 => "triad".into(),
        Kind::Seventh if n == 7 => "7th".into(),
        Kind::Ninth if n == 7 => "9th".into(),
        Kind::Eleventh if n == 7 => "11th".into(),
        Kind::Thirteenth if n == 7 => "13th".into(),
        Kind::Sus2 => "sus2".into(),
        Kind::Sus4 => "sus4".into(),
        Kind::Fifth => "fifth".into(),
        Kind::Quartal => "quartal".into(),
        Kind::Cluster => "cluster".into(),
        // Other scale sizes: by the notes stacked.
        _ => format!("{stacked} notes"),
    }
}

/// The conventional name of a chord on `root` whose stack is `full`, if it has one.
fn name(root: u8, kind: Kind, full: &[u8]) -> Option<String> {
    let at = |k: usize| full.get(k).map(|t| (12 + t - root) % 12);
    let quality = || match (at(1)?, at(2)?, at(3)?) {
        (4, 7, 10) => Some(""),
        (4, 7, 11) => Some("maj"),
        (3, 7, 10) => Some("m"),
        _ => None,
    };
    let suffix: String = match kind {
        Kind::Ninth if full.len() == 5 && at(4)? == 2 => format!("{}9", quality()?),
        Kind::Eleventh if full.len() == 6 && at(4)? == 2 && at(5)? == 5 => format!("{}11", quality()?),
        Kind::Thirteenth if full.len() == 7 && at(4)? == 2 && at(6)? == 9 => format!("{}13", quality()?),
        Kind::Ninth | Kind::Eleventh | Kind::Thirteenth => return None,
        _ => {
            let s = match intervals(full).as_slice() {
                [0, 4, 7] => "",
                [0, 3, 7] => "m",
                [0, 3, 6] => "dim",
                [0, 4, 8] => "aug",
                [0, 4, 7, 10] => "7",
                [0, 4, 7, 11] => "maj7",
                [0, 3, 7, 10] => "m7",
                [0, 3, 6, 10] => "m7b5",
                [0, 3, 6, 9] => "dim7",
                [0, 3, 7, 11] => "mmaj7",
                [0, 2, 7] => "sus2",
                [0, 5, 7] => "sus4",
                [0, 7] => "5",
                [0, 4, 7, 9] => "6",
                [0, 3, 7, 9] => "m6",
                [0, 2, 4, 7] => "add9",
                _ => return None,
            };
            s.to_string()
        }
    };
    Some(format!("{}{suffix}", scales::NOTE_NAMES[usize::from(root % 12)]))
}

/// The pick as track with key `root` and scale `mode` plays it: its scale (borrowed or the
/// track's own) and chord. None when it does not exist there (a degree past the scale's end).
pub fn realise(pick: &Pick, root: u8, mode: &str, voicing: Voicing) -> Option<(Scale, Chord)> {
    let scale = Scale::of(root, pick.mode.as_deref().unwrap_or(mode))?;
    if let Some(a) = &pick.abs {
        let chord = a.chord(&scale, voicing);
        return Some((scale, chord));
    }
    let chord = scale.chord(pick.degree, pick.kind, voicing)?;
    Some((scale, chord))
}

/// The written pitch `p` moved to the nearest pitch whose class is in `tones` (ties go down).
pub fn snap(p: u8, tones: &[u8]) -> u8 {
    if tones.is_empty() {
        return p;
    }
    for d in 0..=6i16 {
        for q in [i16::from(p) - d, i16::from(p) + d] {
            if (0..128).contains(&q) && tones.contains(&((q % 12) as u8)) {
                return q as u8;
            }
        }
    }
    p
}

/// The written pitch `p` moved `degrees` steps along `scale` (a note outside the scale keeps its
/// distance above the scale note under it).
pub fn shift(p: u8, scale: &Scale, degrees: usize) -> u8 {
    if scale.is_empty() {
        return p;
    }
    let rel = i64::from(p) - i64::from(scale.root);
    let (oct, r) = (rel.div_euclid(12), rel.rem_euclid(12));
    let k = scale.steps.iter().rposition(|s| i64::from(*s) <= r).unwrap_or(0);
    let rest = r - i64::from(scale.steps.get(k).copied().unwrap_or(0));
    let j = oct * scale.len() as i64 + k as i64;
    into_range(i64::from(scale.root) + scale.at(j + degrees as i64) + rest)
}

/// The bass tone `bass` (a pitch class) in the octave of `p`.
pub fn bass_in_octave(p: u8, bass: u8) -> u8 {
    into_range(i64::from(p / 12) * 12 + i64::from(bass % 12))
}

/// A modulation: each written pitch of key `from` moved to its place in key `to`, the root the
/// nearer way round the octave (a tritone goes down); a scale of the same size degree for
/// degree, another to the nearest note of it. A note outside the scale keeps its distance above
/// the scale note under it.
pub fn modulation(from: &Scale, to: &Scale) -> [u8; 128] {
    let d = (i64::from(to.root) - i64::from(from.root)).rem_euclid(12);
    let d = if d >= 6 { d - 12 } else { d };
    let tones: Vec<u8> = (0..to.len() as i64).map(|i| to.pc(i)).collect();
    std::array::from_fn(|i| {
        let p = i as i64;
        if from.is_empty() || to.is_empty() {
            return into_range(p + d);
        }
        let rel = p - i64::from(from.root);
        let (oct, r) = (rel.div_euclid(12), rel.rem_euclid(12));
        let k = from.steps.iter().rposition(|s| i64::from(*s) <= r).unwrap_or(0);
        let step = i64::from(from.steps.get(k).copied().unwrap_or(0));
        let base = i64::from(from.root) + d + 12 * oct;
        match to.steps.get(k).filter(|_| from.len() == to.len()) {
            Some(s) => into_range(base + i64::from(*s) + r - step),
            None => into_range(i64::from(snap(into_range(base + step), &tones)) + r - step),
        }
    })
}

impl Maps {
    /// These maps played after `first` (a modulation): a note moved by `first`, then by these.
    pub fn after(&self, first: &[u8; 128]) -> Maps {
        let at = |m: &[u8; 128], p: usize| m[usize::from(first[p] & 0x7F)];
        Maps { weak: std::array::from_fn(|p| at(&self.weak, p)), strong: std::array::from_fn(|p| at(&self.strong, p)) }
    }
}

fn into_range(mut p: i64) -> u8 {
    while p > 127 {
        p -= 12;
    }
    while p < 0 {
        p += 12;
    }
    p as u8
}

/// A track's two maps from written to sounding pitch: for weak notes and strong ones.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Maps {
    pub weak: [u8; 128],
    pub strong: [u8; 128],
}

impl Maps {
    pub fn identity() -> Maps {
        let id: [u8; 128] = std::array::from_fn(|i| i as u8);
        Maps { weak: id, strong: id }
    }

    pub fn is_identity(&self) -> bool {
        *self == Maps::identity()
    }

    /// Whether a note starting at tick `start` and `length` long is strong (see [`Self::heard`]).
    pub fn strong(start: i64, length: i64) -> bool {
        let q = soundcraft_time::TICKS_PER_QUARTER;
        start.rem_euclid(q) == 0 || length >= q
    }

    /// The pitch a note written at `pitch`, starting at tick `start` and `length` long, sounds
    /// at: strong notes (on a beat, or a beat long or longer, as the player tells them) take the
    /// strong map.
    pub fn heard(&self, pitch: u8, start: i64, length: i64) -> u8 {
        let i = usize::from(pitch & 0x7F);
        if Maps::strong(start, length) { self.strong[i] } else { self.weak[i] }
    }
}

/// What a track with `role` plays of `chord` (on `scale`), by `rule`, with `inversion`.
pub fn maps(scale: &Scale, chord: &Chord, inversion: usize, rule: Rule, role: Role) -> Maps {
    let each = |f: &dyn Fn(u8) -> u8| -> [u8; 128] { std::array::from_fn(|i| f(i as u8)) };
    match role {
        Role::Ignore => Maps::identity(),
        Role::Root => {
            let b = chord.bass(inversion);
            let m = each(&|p| bass_in_octave(p, b));
            Maps { weak: m, strong: m }
        }
        Role::Follow => {
            let snapped = each(&|p| snap(p, &chord.tones));
            let shifted = each(&|p| chord.shifted(p, scale));
            match rule {
                Rule::Snap => Maps { weak: snapped, strong: snapped },
                Rule::Shift => Maps { weak: shifted, strong: shifted },
                Rule::ShiftSnap => Maps { weak: shifted, strong: each(&|p| snap(chord.shifted(p, scale), &chord.tones)) },
            }
        }
    }
}

/// The role a track plays by: pinned as the lowest track, following becomes the bass tone.
pub fn role_of(role: Role, pinned: bool) -> Role {
    if pinned && role == Role::Follow { Role::Root } else { role }
}

/// Of `tracks` (id, its written pitches), the one with the lowest median pitch (the lower
/// middle one for an even count; ties: the first). Tracks without notes are left out.
pub fn lowest(tracks: &[(u64, Vec<u8>)]) -> Option<u64> {
    let median = |p: &[u8]| {
        let mut v = p.to_vec();
        v.sort_unstable();
        v.get((v.len().max(1) - 1) / 2).copied()
    };
    tracks.iter().filter_map(|(id, p)| Some((median(p)?, *id))).min_by_key(|(m, _)| *m).map(|(_, id)| id)
}

/// Ticks from `tick` until a change chosen there comes in, by `timing` (`beat` and `bar` in
/// ticks), on an arrangement that loops at `end`: the next beat or bar line after `tick`, or the
/// loop's wrap if that comes first (the wrap is a bar line too).
pub fn landing(timing: Timing, tick: i64, beat: i64, bar: i64, end: i64) -> i64 {
    let every = match timing {
        Timing::Now => return 0,
        Timing::Beat => beat.max(1),
        Timing::Bar => bar.max(1),
    };
    let next = (tick.div_euclid(every) + 1) * every;
    let next = if end > tick { next.min(end) } else { next };
    next - tick
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_note_sounds_through_the_map_its_place_picks() {
        let mut m = super::Maps::identity();
        m.weak[60] = 62;
        m.strong[60] = 64;
        assert_eq!(m.heard(60, 960, 240), 64, "on a beat: strong");
        assert_eq!(m.heard(60, 240, 960), 64, "a beat long: strong");
        assert_eq!(m.heard(60, 240, 240), 62, "off the beat, short: weak");
        assert_eq!(m.heard(61, 240, 240), 61);
    }

    use super::*;

    fn names(pcs: &[u8]) -> String {
        pcs.iter().map(|p| scales::NOTE_NAMES[usize::from(*p)]).collect::<Vec<_>>().join(" ")
    }

    fn cell(s: &Scale, d: usize, k: Kind, v: Voicing) -> (String, Option<String>) {
        let c = s.chord(d, k, v).unwrap();
        (names(&c.tones), c.name)
    }

    fn row_names(s: &Scale, k: Kind, v: Voicing) -> Vec<String> {
        (0..s.len()).map(|d| s.chord(d, k, v).and_then(|c| c.name).unwrap_or_else(|| "-".into())).collect()
    }

    #[test]
    fn c_major_spelled_out() {
        let s = Scale::of(0, "major").unwrap();
        let numerals: Vec<String> = (0..7).map(|d| s.numeral(d)).collect();
        assert_eq!(numerals, ["I", "ii", "iii", "IV", "V", "vi", "vii°"]);
        assert_eq!(row_names(&s, Kind::Triad, Voicing::Shell), ["C", "Dm", "Em", "F", "G", "Am", "Bdim"]);
        assert_eq!(row_names(&s, Kind::Seventh, Voicing::Shell), ["Cmaj7", "Dm7", "Em7", "Fmaj7", "G7", "Am7", "Bm7b5"]);
        assert_eq!(cell(&s, 0, Kind::Triad, Voicing::Shell).0, "C E G");
        assert_eq!(cell(&s, 4, Kind::Seventh, Voicing::Shell).0, "G B D F");
        // 9ths: shell root 3rd 7th 9th; full the whole stack. Names follow the stack either way.
        assert_eq!(cell(&s, 4, Kind::Ninth, Voicing::Shell), ("G B F A".into(), Some("G9".into())));
        assert_eq!(cell(&s, 4, Kind::Ninth, Voicing::Full), ("G B D F A".into(), Some("G9".into())));
        assert_eq!(cell(&s, 1, Kind::Ninth, Voicing::Shell), ("D F C E".into(), Some("Dm9".into())));
        assert_eq!(cell(&s, 0, Kind::Ninth, Voicing::Shell), ("C E B D".into(), Some("Cmaj9".into())));
        // 11ths: major 3rd: root 7th 9th 11th; minor 3rd: root 3rd 7th 11th.
        assert_eq!(cell(&s, 0, Kind::Eleventh, Voicing::Shell), ("C B D F".into(), Some("Cmaj11".into())));
        assert_eq!(cell(&s, 1, Kind::Eleventh, Voicing::Shell), ("D F C G".into(), Some("Dm11".into())));
        assert_eq!(cell(&s, 4, Kind::Eleventh, Voicing::Shell), ("G F A C".into(), Some("G11".into())));
        assert_eq!(cell(&s, 4, Kind::Eleventh, Voicing::Full), ("G B D F A C".into(), Some("G11".into())));
        // 13ths: root 3rd 7th 13th.
        assert_eq!(cell(&s, 4, Kind::Thirteenth, Voicing::Shell), ("G B F E".into(), Some("G13".into())));
        assert_eq!(cell(&s, 4, Kind::Thirteenth, Voicing::Full), ("G B D F A C E".into(), Some("G13".into())));
        assert_eq!(cell(&s, 1, Kind::Thirteenth, Voicing::Shell), ("D F C B".into(), Some("Dm13".into())));
        assert_eq!(cell(&s, 0, Kind::Thirteenth, Voicing::Shell), ("C E B A".into(), Some("Cmaj13".into())));
        // E phrygian 9th has a flat 9: no conventional name.
        assert_eq!(cell(&s, 2, Kind::Ninth, Voicing::Shell), ("E G D F".into(), None));
        assert_eq!(cell(&s, 0, Kind::Sus2, Voicing::Shell), ("C D G".into(), Some("Csus2".into())));
        assert_eq!(cell(&s, 0, Kind::Sus4, Voicing::Shell), ("C F G".into(), Some("Csus4".into())));
        assert_eq!(cell(&s, 0, Kind::Fifth, Voicing::Shell), ("C G".into(), Some("C5".into())));
        assert_eq!(cell(&s, 0, Kind::Quartal, Voicing::Shell), ("C F B".into(), None));
        assert_eq!(cell(&s, 0, Kind::Cluster, Voicing::Shell), ("C D E".into(), None));
        // A full 13th holds every scale note: snapping would change nothing.
        assert!(s.covered_by(&s.chord(4, Kind::Thirteenth, Voicing::Full).unwrap()));
        assert!(!s.covered_by(&s.chord(4, Kind::Thirteenth, Voicing::Shell).unwrap()));
        let labels: Vec<String> = s.matrix(Voicing::Shell).into_iter().map(|r| r.label).collect();
        assert_eq!(labels, ["triad", "7th", "9th", "11th", "13th", "sus2", "sus4"], "the open fifth, quartal and cluster are in the super matrix");
    }

    #[test]
    fn a_minor_spelled_out() {
        let s = Scale::of(9, "minor").unwrap();
        let numerals: Vec<String> = (0..7).map(|d| s.numeral(d)).collect();
        assert_eq!(numerals, ["i", "ii°", "III", "iv", "v", "VI", "VII"]);
        assert_eq!(row_names(&s, Kind::Triad, Voicing::Full), ["Am", "Bdim", "C", "Dm", "Em", "F", "G"]);
        assert_eq!(cell(&s, 0, Kind::Seventh, Voicing::Full), ("A C E G".into(), Some("Am7".into())));
        assert_eq!(cell(&s, 0, Kind::Eleventh, Voicing::Shell), ("A C G D".into(), Some("Am11".into())));
        // The minor tonic's 13th has a flat 13: no name; its shell still sounds.
        assert_eq!(cell(&s, 0, Kind::Thirteenth, Voicing::Shell), ("A C G F".into(), None));
        assert_eq!(cell(&s, 3, Kind::Thirteenth, Voicing::Shell), ("D F C B".into(), Some("Dm13".into())));
        assert_eq!(s.note_name(0), "A");
    }

    #[test]
    fn a_pentatonic_stacks_as_far_as_it_goes() {
        // C major pentatonic: C D E G A.
        let s = Scale::of(0, "major pentatonic").unwrap();
        assert_eq!(cell(&s, 0, Kind::Triad, Voicing::Full), ("C E A".into(), None));
        assert_eq!(cell(&s, 3, Kind::Triad, Voicing::Full), ("G C E".into(), None));
        assert_eq!(cell(&s, 1, Kind::Seventh, Voicing::Full).0, "D G C E");
        // The longest stack is the whole scale; 11ths and 13ths would only repeat it.
        assert_eq!(cell(&s, 0, Kind::Thirteenth, Voicing::Full).0, "C E A D G");
        let rows = s.matrix(Voicing::Full);
        let labels: Vec<&str> = rows.iter().map(|r| r.label.as_str()).collect();
        // sus2 = C D A; sus4 = C G A: distinct here.
        assert_eq!(labels, ["3 notes", "4 notes", "5 notes", "sus2", "sus4"]);
        // Shell 9th: positions root, 3rd, 7th, 9th = C E D G (the 7th wraps to the 2nd).
        assert_eq!(cell(&s, 0, Kind::Ninth, Voicing::Shell).0, "C E D G");
        assert_eq!(s.numeral(0), "I", "plain: C E A is no conventional triad");
        assert_eq!((0..5).map(|d| s.numeral(d)).collect::<Vec<_>>(), ["I", "II", "III", "IV", "V"]);
    }

    #[test]
    fn an_unusual_scale_hungarian_minor() {
        // A hungarian minor: A B C D# E F G#.
        let s = Scale::of(9, "hungarian minor").unwrap();
        assert_eq!(s.len(), 7);
        let numerals: Vec<String> = (0..7).map(|d| s.numeral(d)).collect();
        assert_eq!(numerals, ["i", "II", "III+", "IV", "V", "VI", "vii"]);
        assert_eq!(cell(&s, 0, Kind::Seventh, Voicing::Full), ("A C E G#".into(), Some("Ammaj7".into())));
        assert_eq!(cell(&s, 4, Kind::Seventh, Voicing::Full), ("E G# B D#".into(), Some("Emaj7".into())));
        assert_eq!(cell(&s, 4, Kind::Thirteenth, Voicing::Shell), ("E G# D# C".into(), None));
        // Every row stands for a seven-note scale.
        assert_eq!(s.matrix(Voicing::Shell).len(), 7);
        // A six-note scale: whole tone. Its triads are augmented.
        let w = Scale::of(0, "whole tone").unwrap();
        assert_eq!(cell(&w, 0, Kind::Triad, Voicing::Full), ("C E G#".into(), Some("Caug".into())));
        let labels: Vec<String> = w.matrix(Voicing::Full).into_iter().map(|r| r.label).collect();
        assert_eq!(labels, ["3 notes", "sus2", "sus4"]);
    }

    #[test]
    fn snap_moves_to_the_nearest_chord_tone_ties_down() {
        let tones = [0, 4, 7]; // C E G
        assert_eq!(snap(60, &tones), 60);
        assert_eq!(snap(62, &tones), 60, "D: C and E are both two away, down wins");
        assert_eq!(snap(65, &tones), 64);
        assert_eq!(snap(66, &tones), 67);
        assert_eq!(snap(71, &tones), 72, "B: C above, in its own octave region");
        assert_eq!(snap(60, &[]), 60);
    }

    #[test]
    fn shift_moves_along_the_scale() {
        let s = Scale::of(0, "major").unwrap();
        // By a fifth (V): C D E -> G A B; B -> F an octave up.
        assert_eq!([60, 62, 64, 71].map(|p| shift(p, &s, 4)), [67, 69, 71, 77]);
        // C# (outside) keeps its distance above C.
        assert_eq!(shift(61, &s, 4), 68);
        assert_eq!(shift(60, &s, 0), 60);
        assert_eq!(shift(127, &s, 6), 125, "kept in range by octaves");
        // In A minor, by iv: A -> D, C -> F.
        let m = Scale::of(9, "minor").unwrap();
        assert_eq!([57, 60].map(|p| shift(p, &m, 3)), [62, 65]);
    }

    #[test]
    fn maps_by_rule_and_role_with_inversion() {
        let s = Scale::of(0, "major").unwrap();
        let g = s.chord(4, Kind::Triad, Voicing::Full).unwrap(); // G B D
        let snap_m = maps(&s, &g, 0, Rule::Snap, Role::Follow);
        assert_eq!((snap_m.weak[60], snap_m.weak[64], snap_m.strong[65]), (59, 62, 67));
        let shift_m = maps(&s, &g, 0, Rule::Shift, Role::Follow);
        assert_eq!((shift_m.weak[60], shift_m.strong[65]), (67, 72));
        // Shift + snap strong: E shifts to B either way; F shifts to C, a weak C stays, a strong
        // one snaps to B (the nearest of G B D, ties down).
        let both = maps(&s, &g, 0, Rule::ShiftSnap, Role::Follow);
        assert_eq!((both.weak[65], both.strong[65], both.weak[64]), (72, 71, 71));
        // Root only: the bass tone in each note's octave; inversions pick the bass.
        let root = maps(&s, &g, 0, Rule::Snap, Role::Root);
        assert_eq!((root.weak[36], root.weak[47], root.strong[60]), (43, 43, 67));
        assert_eq!(maps(&s, &g, 1, Rule::Snap, Role::Root).weak[36], 47, "first inversion: B");
        assert_eq!(maps(&s, &g, 2, Rule::Snap, Role::Root).weak[36], 38, "second: D");
        assert_eq!(maps(&s, &g, 3, Rule::Snap, Role::Root).weak[36], 43, "wraps");
        assert!(maps(&s, &g, 0, Rule::Snap, Role::Ignore).is_identity());
        assert_eq!(role_of(Role::Follow, true), Role::Root);
        assert_eq!(role_of(Role::Ignore, true), Role::Ignore);
        assert_eq!(role_of(Role::Follow, false), Role::Follow);
    }

    #[test]
    fn a_borrowed_pick_plays_its_own_mode_on_the_tracks_root() {
        // iv borrowed from minor in C major: F Ab C.
        let pick = Pick { degree: 3, kind: Kind::Triad, mode: Some("minor".into()), abs: None };
        let (scale, chord) = realise(&pick, 0, "major", Voicing::Shell).unwrap();
        assert_eq!((names(&chord.tones), chord.name.as_deref()), ("F G# C".into(), Some("Fm")));
        assert_eq!(scale.steps, Scale::of(0, "minor").unwrap().steps);
        // Not borrowed: each track's own scale and root.
        let own = Pick { degree: 3, kind: Kind::Triad, mode: None, abs: None };
        assert_eq!(realise(&own, 2, "dorian", Voicing::Shell).unwrap().1.name.as_deref(), Some("G"));
        // A degree past a five-note scale's end: the track plays as written.
        assert!(realise(&Pick { degree: 6, kind: Kind::Triad, mode: None, abs: None }, 0, "minor pentatonic", Voicing::Shell).is_none());
    }

    #[test]
    fn changes_land_on_the_next_beat_or_bar() {
        // 4/4 at 480 ticks a beat; a 4-bar loop (7680 ticks).
        assert_eq!(landing(Timing::Now, 1000, 480, 1920, 7680), 0);
        assert_eq!(landing(Timing::Beat, 1000, 480, 1920, 7680), 440);
        assert_eq!(landing(Timing::Bar, 1000, 480, 1920, 7680), 920);
        assert_eq!(landing(Timing::Bar, 1920, 480, 1920, 7680), 1920, "on a bar line: the next one");
        // The loop wraps first: at its end.
        assert_eq!(landing(Timing::Bar, 7000, 480, 1920, 7200), 200);
    }

    #[test]
    fn the_lowest_track_by_median() {
        let tracks = vec![(1, vec![60, 64, 67]), (2, vec![36, 80, 81, 82]), (3, vec![40, 41, 43]), (4, vec![])];
        assert_eq!(lowest(&tracks), Some(3), "track 2's median is 80 for all its low note");
        assert_eq!(lowest(&[]), None);
    }

    #[test]
    fn the_field_saves_and_reads_back() {
        let f = Field {
            everywhere: true,
            key: Some((7, "major".into())),
            pick: Some(Pick { degree: 4, kind: Kind::Thirteenth, mode: Some("minor".into()), abs: None }),
            inversion: 1,
            borrow: Some("minor".into()),
            rule: Rule::ShiftSnap,
            voicing: Voicing::Full,
            pin_lowest: false,
            timing: Timing::Now,
            lead: LeadIn::Custom,
            lead_custom: 1.5,
            lead_held: true,
            depth: crate::model::depth::Depth::default().at(40.0),
        };
        let text = serde_json::to_string(&f).unwrap();
        assert!(text.contains("\"shift-snap\"") && text.contains("\"thirteenth\""), "{text}");
        assert_eq!(serde_json::from_str::<Field>(&text).unwrap(), f);
        assert_eq!(serde_json::from_str::<Field>("{}").unwrap(), Field::unsaid());
    }

    #[test]
    fn pin_lowest_is_off_by_default_and_a_saved_choice_is_kept() {
        assert!(!Field::default().pin_lowest, "a new project leaves the bass to the rule");
        let on = Field { pin_lowest: true, ..Field::default() };
        let text = serde_json::to_string(&on).unwrap();
        assert!(serde_json::from_str::<Field>(&text).unwrap().pin_lowest, "a project that saved it on keeps it on");
        assert!(serde_json::from_str::<Field>(r#"{"pin_lowest":true}"#).unwrap().pin_lowest);
        assert!(!serde_json::from_str::<Field>(r#"{"pin_lowest":false}"#).unwrap().pin_lowest);
    }

    #[test]
    fn a_modulation_moves_each_note_to_its_place_in_the_new_key() {
        let c = Scale::of(0, "major").unwrap();
        let d = Scale::of(2, "major").unwrap();
        let m = modulation(&c, &d);
        // C E G B (and C#, outside the scale) in C major: D F# A C# (and D#).
        assert_eq!([m[60], m[64], m[67], m[71], m[61]], [62, 66, 69, 73, 63]);
        // C major to C minor: the 3rd, 6th and 7th come down.
        let cm = Scale::of(0, "minor").unwrap();
        let m = modulation(&c, &cm);
        assert_eq!([m[60], m[64], m[67], m[69], m[71]], [60, 63, 67, 68, 70]);
        // Up a tritone goes down: C to F#.
        let fs = Scale::of(6, "major").unwrap();
        assert_eq!(modulation(&c, &fs)[60], 54);
        // Into a pentatonic: the nearest of its notes.
        let p = Scale::of(0, "major pentatonic").unwrap();
        let m = modulation(&c, &p);
        assert_eq!([m[60], m[62], m[64], m[65]], [60, 62, 64, 64]);
        // A chord map after a modulation.
        let mut up = Maps::identity();
        up.weak[62] = 99;
        assert_eq!(up.after(&modulation(&c, &d)).weak[60], 99);
    }

    #[test]
    fn the_lead_in_is_off_by_default_and_old_files_keep_their_eighth() {
        let d = Field::default();
        assert_eq!((d.lead, d.lead_beats(), d.lead_held), (LeadIn::Off, 0.0, false));
        assert_eq!(serde_json::from_str::<Field>(&serde_json::to_string(&d).unwrap()).unwrap(), d, "off is said");
        // A file that says none: an eighth, as it was saved with (held notes stay).
        let old: Field = serde_json::from_str(r#"{"timing":"beat","pin_lowest":true}"#).unwrap();
        assert_eq!((old.lead, old.lead_beats(), old.lead_held, old.timing), (LeadIn::Eighth, 0.5, false, Timing::Beat));
        let f = Field { lead: LeadIn::Custom, lead_custom: 0.375, lead_held: true, ..Field::default() };
        let text = serde_json::to_string(&f).unwrap();
        assert!(text.contains(r#""lead":"custom""#), "{text}");
        assert_eq!(serde_json::from_str::<Field>(&text).unwrap(), f);
        assert_eq!(Field { lead: LeadIn::Off, ..f.clone() }.lead_beats(), 0.0);
        assert_eq!(Field { lead: LeadIn::Quarter, ..f.clone() }.lead_beats(), 1.0);
        assert_eq!(f.lead_beats(), 0.375);
    }

    #[test]
    fn custom_lead_ins_snap_to_note_values() {
        let words: Vec<String> = LEAD_CUSTOM.iter().map(|b| lead_words(*b)).collect();
        assert_eq!(words, ["1/32", "1/16", "3/32", "1/8", "3/16", "1/4", "3/8", "1/2", "3/4", "1 bar"]);
        assert_eq!(lead_stepped(0.5, 1), 0.75);
        assert_eq!(lead_stepped(0.5, -1), 0.375);
        assert_eq!(lead_stepped(0.13, -5), 0.125, "the least");
        assert_eq!(lead_stepped(4.0, 3), 4.0, "the most");
        assert_eq!(lead_stepped(0.6, 0), 0.5, "snapped to the nearest");
    }

    #[test]
    fn a_lead_in_is_clamped_to_the_time_since_the_change_before() {
        // At 24000 samples a beat: an eighth is 12000 samples in two sixteenth steps.
        assert_eq!(lead_window(0.5, 8.0, 24_000.0), Some((12_000, 2)));
        assert_eq!(lead_window(1.0, 8.0, 24_000.0), Some((24_000, 4)));
        // Only a quarter since the last change: a quarter, one step.
        assert_eq!(lead_window(1.0, 0.25, 24_000.0), Some((6_000, 1)));
        assert_eq!(lead_window(0.125, 4.0, 24_000.0), Some((3_000, 1)), "a 32nd: one step");
        assert_eq!(lead_window(0.0, 4.0, 24_000.0), None, "off");
        assert_eq!(lead_window(0.5, 0.0, 24_000.0), None, "no time since");
        let c = Scale::of(0, "major").unwrap();
        assert_eq!(c.mask(), 0b1010_1011_0101);
    }
}
