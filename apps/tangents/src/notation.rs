//! Staff notation (a spike): a MIDI piece transcribed into a score a renderer can draw. Pure
//! data, no UI types, serde-serialisable (a web remote could receive the same model as JSON).
//!
//! **Model.** A [`Score`] is bars; a bar holds two staves (treble, bass: a grand staff); a staff
//! one voice (the spike draws one voice a staff); a voice events in time order, each a chord or a
//! rest with its notated duration ([`Dur`]: value, dots, triplet), its notes spelled ([`Pitch`]:
//! step, alteration, octave) with the accidental shown (if any) and ties; plus the voice's beam
//! groups and triplet groups. Times are in [`DIV`] units per quarter note (48: sixteenths,
//! thirty-seconds and eighth and sixteenth triplets are whole numbers).
//!
//! **Transcription** ([`transcribe`]), in steps:
//!
//! 1. *Grid* (`quantise`): each quarter of the piece gets a grid from the note onsets in it:
//!    sixteenths, eighth triplets or thirty-seconds, the simplest that fits (a finer one only
//!    when it fits clearly better). Onsets snap to their quarter's grid, ends to theirs.
//! 2. *Hands*: a file with two or more parts (track and channel pairs) puts each part on the
//!    staff its average pitch is nearer (two parts: the higher one treble); a one-part file is
//!    split by pitch: at or above G4 treble, at or below F3 bass, between them the hand whose
//!    last note is nearer (a little hysteresis around middle C).
//! 3. *Voice*: per staff, notes starting together are a chord; a chord lasts until its longest
//!    note ends or the next chord starts, whichever is first (one voice: an overlapping held note
//!    is cut short); gaps are rests.
//! 4. *Bars*: bar lines from the file's meters; anything crossing one is split and tied.
//! 5. *Durations* (`durations`): each piece of a bar is written as notatable values, largest
//!    first, values of a beat or longer only on a beat, shorter ones never across one; triplet
//!    quarters take triplet values; a rest filling the bar is a bar rest.
//! 6. *Spelling* (`spell`): the key from the file's key signature (its mode checked against
//!    the notes: files often say major for a minor piece), else estimated from the pitch
//!    classes; each pitch spelled as the name nearest the key on the line of fifths (minor keys
//!    lean sharp-wards: their raised sixth and seventh); accidentals shown against the key and
//!    what earlier notes of the bar set, per staff and octave.
//! 7. *Beams*: runs of eighths and shorter (no rests) within a beat (a half bar in 2/2, a
//!    dotted quarter in compound meters).

mod durations;
mod quantise;
mod spell;
#[cfg(test)]
mod tests;

use serde::{Deserialize, Serialize};

/// Time units per quarter note.
pub const DIV: i64 = 48;

/// A transcribed piece.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Score {
    pub key: Key,
    pub bars: Vec<Bar>,
    /// How the notes were shared between the hands.
    pub hands: Hands,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Hands {
    /// By the file's parts (tracks and channels).
    Parts,
    /// By pitch around middle C.
    Pitch,
}

/// A key signature: sharps (+) or flats (−), and whether minor.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Key {
    pub fifths: i8,
    pub minor: bool,
    /// Estimated (the file has no key signature).
    pub guessed: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Meter {
    pub num: u8,
    pub den: u8,
}

impl Meter {
    /// The bar's length in [`DIV`] units.
    pub fn bar_len(self) -> i64 {
        i64::from(self.num) * DIV * 4 / i64::from(self.den.max(1))
    }

    /// The beat: a dotted quarter in compound meters (6/8, 9/8, 12/8), a quarter in x/4, a
    /// half in x/2, an eighth otherwise.
    pub fn beat(self) -> i64 {
        match self.den {
            8 if self.num.is_multiple_of(3) && self.num > 3 => DIV * 3 / 2,
            d => DIV * 4 / i64::from(d.max(1)),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Bar {
    /// 1-based.
    pub number: u32,
    /// From the piece's start.
    pub start: i64,
    pub meter: Meter,
    /// Treble, bass.
    pub staves: Vec<Staff>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Clef {
    Treble,
    Bass,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Staff {
    pub clef: Clef,
    pub voices: Vec<Voice>,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct Voice {
    pub events: Vec<Event>,
    /// Beam groups: indices into `events`, two or more each.
    pub beams: Vec<Vec<usize>>,
    /// Triplet groups: indices into `events`.
    pub triplets: Vec<Vec<usize>>,
}

/// A chord, or a rest (no notes).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Event {
    /// From the bar's start.
    pub at: i64,
    pub dur: Dur,
    /// Low to high.
    pub notes: Vec<Note>,
    /// A rest filling the whole bar (drawn as a whole rest in its middle, whatever the meter).
    pub bar_rest: bool,
}

impl Event {
    pub fn is_rest(&self) -> bool {
        self.notes.is_empty()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum Value {
    Whole,
    Half,
    Quarter,
    Eighth,
    Sixteenth,
    ThirtySecond,
}

impl Value {
    /// Its length in [`DIV`] units (undotted, not a triplet).
    pub fn len(self) -> i64 {
        match self {
            Value::Whole => DIV * 4,
            Value::Half => DIV * 2,
            Value::Quarter => DIV,
            Value::Eighth => DIV / 2,
            Value::Sixteenth => DIV / 4,
            Value::ThirtySecond => DIV / 8,
        }
    }

    /// How many beams (or flags) it has.
    pub fn beams(self) -> u8 {
        match self {
            Value::Whole | Value::Half | Value::Quarter => 0,
            Value::Eighth => 1,
            Value::Sixteenth => 2,
            Value::ThirtySecond => 3,
        }
    }
}

/// A notated duration.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Dur {
    pub value: Value,
    pub dots: u8,
    /// Three in the time of two.
    pub triplet: bool,
}

impl Dur {
    pub fn len(self) -> i64 {
        let base = self.value.len();
        let dotted = match self.dots {
            0 => base,
            1 => base * 3 / 2,
            _ => base * 7 / 4,
        };
        if self.triplet { dotted * 2 / 3 } else { dotted }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum Step {
    C,
    D,
    E,
    F,
    G,
    A,
    B,
}

impl Step {
    pub const ALL: [Step; 7] = [Step::C, Step::D, Step::E, Step::F, Step::G, Step::A, Step::B];

    pub fn index(self) -> i32 {
        self as i32
    }
}

/// A spelled pitch.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Pitch {
    pub step: Step,
    /// Semitones: −2 … 2.
    pub alter: i8,
    /// Scientific: middle C is C4.
    pub octave: i8,
}

impl Pitch {
    /// Diatonic steps from C0 (a staff position).
    pub fn diatonic(self) -> i32 {
        i32::from(self.octave) * 7 + self.step.index()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Note {
    pub midi: u8,
    pub pitch: Pitch,
    /// The accidental shown: its alteration (0: a natural), none if not shown.
    pub accidental: Option<i8>,
    /// Tied to the same note in the voice's next event.
    pub tie: bool,
    /// Tied from the previous event.
    pub continued: bool,
}

// ---- input ---------------------------------------------------------------------------------

/// What [`transcribe`] reads: notes in the file's ticks, its meters and key.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Input {
    pub notes: Vec<InNote>,
    /// Ticks per quarter note.
    pub ppq: i64,
    /// `(tick, numerator, denominator)`; 4/4 if empty.
    pub meters: Vec<(i64, u8, u8)>,
    /// The file's key signature: sharps (+) / flats (−), minor.
    pub key: Option<(i8, bool)>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct InNote {
    pub start: i64,
    pub len: i64,
    pub pitch: u8,
    /// Its part (a track and channel pair).
    pub part: u16,
}

/// Reads a MIDI file's notes (but the drum channel's), meters and first key signature.
pub fn input_from_midi(bytes: &[u8]) -> Result<Input, String> {
    let read = soundcraft_midi::read_smf_lenient(bytes).map_err(|e| e.to_string())?;
    let smf = &read.smf;
    let mut keys: Vec<(usize, u8)> = Vec::new();
    let mut notes = Vec::new();
    for (ti, tr) in smf.tracks.iter().enumerate() {
        for n in tr.sequence.notes.iter().filter(|n| n.channel & 0x0f != 9) {
            let key = (ti, n.channel & 0x0f);
            let part = keys.iter().position(|k| *k == key).unwrap_or_else(|| {
                keys.push(key);
                keys.len() - 1
            });
            notes.push(InNote {
                start: n.start.max(0),
                len: n.length.max(1),
                pitch: n.pitch.min(127),
                part: u16::try_from(part).unwrap_or(u16::MAX),
            });
        }
    }
    if notes.is_empty() {
        return Err("no notes".into());
    }
    let mut meters = smf.meters.clone();
    meters.sort_by_key(|m| m.0);
    let key = smf.key_sigs.iter().min_by_key(|k| k.0).map(|k| (k.1.clamp(-7, 7), k.2));
    Ok(Input { notes, ppq: i64::from(soundcraft_midi::PPQ), meters, key })
}

/// A MIDI file's bytes, transcribed.
pub fn from_midi(bytes: &[u8]) -> Result<Score, String> {
    Ok(transcribe(&input_from_midi(bytes)?))
}

// ---- transcription -------------------------------------------------------------------------

/// A note after the grid and the hand split, in [`DIV`] units from the piece's start.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Placed {
    start: i64,
    end: i64,
    pitch: u8,
    staff: usize,
}

/// A stretch of one staff's line: a chord (its pitches) or a rest.
#[derive(Debug, Clone, PartialEq)]
struct Span {
    start: i64,
    end: i64,
    pitches: Vec<u8>,
}

/// `input` as a score (see the module text).
pub fn transcribe(input: &Input) -> Score {
    let grid = quantise::Grid::of(input);
    let (staff_of, hands) = split_hands(&input.notes);
    let placed: Vec<Placed> = input
        .notes
        .iter()
        .zip(staff_of)
        .map(|(n, staff)| {
            let start = grid.snap(n.start);
            let end = grid.snap(n.start + n.len).max(start + grid.step_at(start));
            Placed { start, end, pitch: n.pitch, staff }
        })
        .collect();
    let sounding: Vec<(u8, i64)> = placed.iter().map(|p| (p.pitch, p.end - p.start)).collect();
    // A file's major key may be its relative minor (files often say major whatever the mode).
    let key = match input.key {
        Some((fifths, minor)) => Key { fifths, minor: minor || spell::leans_minor(&sounding, fifths), guessed: false },
        None => spell::estimate(&sounding),
    };
    let end = placed.iter().map(|p| p.end).max().unwrap_or(0);
    let bars = bar_lines(input, end);
    // Each staff's line runs to the last bar line (rests fill the last bar).
    let end = bars.last().map_or(end, |b| b.0 + b.1.bar_len());
    let lines: Vec<Vec<Span>> = (0..2).map(|s| line_of(&placed, s, end)).collect();
    let mut out = Vec::with_capacity(bars.len());
    for (i, &(start, meter)) in bars.iter().enumerate() {
        let len = meter.bar_len();
        let staves = lines
            .iter()
            .enumerate()
            .map(|(s, line)| {
                let mut voice = durations::bar_voice(line, start, len, meter, &grid);
                spell::spell_bar(&mut voice.events, key);
                durations::group(&mut voice, meter);
                Staff { clef: if s == 0 { Clef::Treble } else { Clef::Bass }, voices: vec![voice] }
            })
            .collect();
        out.push(Bar { number: u32::try_from(i + 1).unwrap_or(u32::MAX), start, meter, staves });
    }
    Score { key, bars: out, hands }
}

/// Each note's staff (0 treble, 1 bass), and how they were chosen.
fn split_hands(notes: &[InNote]) -> (Vec<usize>, Hands) {
    let mut parts: Vec<u16> = notes.iter().map(|n| n.part).collect();
    parts.sort_unstable();
    parts.dedup();
    if parts.len() >= 2 {
        let mean = |p: u16| {
            let ps: Vec<f64> = notes.iter().filter(|n| n.part == p).map(|n| f64::from(n.pitch)).collect();
            ps.iter().sum::<f64>() / ps.len().max(1) as f64
        };
        let mut by_mean: Vec<(u16, f64)> = parts.iter().map(|&p| (p, mean(p))).collect();
        by_mean.sort_by(|a, b| b.1.total_cmp(&a.1));
        // Two parts: the higher is treble. More: by middle C, but never all on one staff.
        let treble: Vec<u16> = if by_mean.len() == 2 {
            vec![by_mean[0].0]
        } else {
            let t: Vec<u16> = by_mean.iter().filter(|m| m.1 >= 60.0).map(|m| m.0).collect();
            if t.is_empty() || t.len() == by_mean.len() { by_mean[..by_mean.len() / 2].iter().map(|m| m.0).collect() } else { t }
        };
        return (notes.iter().map(|n| usize::from(!treble.contains(&n.part))).collect(), Hands::Parts);
    }
    // One part: by pitch, with hysteresis: in the middle, the hand last nearer.
    let mut order: Vec<usize> = (0..notes.len()).collect();
    order.sort_by_key(|&i| (notes[i].start, notes[i].pitch));
    let (mut hi, mut lo) = (67i32, 50i32);
    let mut out = vec![0; notes.len()];
    for i in order {
        let p = i32::from(notes[i].pitch);
        let treble = if p >= 67 {
            true
        } else if p <= 53 {
            false
        } else if (p - hi).abs() != (p - lo).abs() {
            (p - hi).abs() < (p - lo).abs()
        } else {
            p >= 60
        };
        if treble {
            hi = p;
        } else {
            lo = p;
        }
        out[i] = usize::from(!treble);
    }
    (out, Hands::Pitch)
}

/// The bars (start, meter) covering `0..end`, from the file's meters (4/4 without one; a meter
/// change off a bar line starts a new bar there).
fn bar_lines(input: &Input, end: i64) -> Vec<(i64, Meter)> {
    let ppq = input.ppq.max(1);
    let mut meters: Vec<(i64, Meter)> = input
        .meters
        .iter()
        .filter(|m| m.1 > 0 && m.2.is_power_of_two() && m.2 <= 32)
        .map(|m| (m.0 * DIV / ppq, Meter { num: m.1, den: m.2 }))
        .collect();
    if meters.first().is_none_or(|m| m.0 > 0) {
        meters.insert(0, (0, Meter { num: 4, den: 4 }));
    }
    let mut bars = Vec::new();
    let mut at = 0;
    let mut k = 0;
    let end = end.max(1);
    while at < end && bars.len() < 10_000 {
        while k + 1 < meters.len() && meters[k + 1].0 <= at {
            k += 1;
        }
        let m = meters[k].1;
        let next_change = meters.get(k + 1).map(|c| c.0);
        let len = m.bar_len().max(1);
        let len = next_change.filter(|c| *c > at && *c < at + len).map_or(len, |c| c - at);
        bars.push((at, if len == m.bar_len() { m } else { Meter { num: u8::try_from(len * 8 / DIV / 4).unwrap_or(1).max(1), den: 8 } }));
        at += len;
    }
    bars
}

/// One staff's line over `0..end`: its chords (one voice) and the rests between.
fn line_of(placed: &[Placed], staff: usize, end: i64) -> Vec<Span> {
    let mut notes: Vec<&Placed> = placed.iter().filter(|p| p.staff == staff).collect();
    notes.sort_by_key(|p| (p.start, p.pitch));
    let mut onsets: Vec<i64> = notes.iter().map(|p| p.start).collect();
    onsets.dedup();
    let mut line = Vec::new();
    let mut at = 0;
    for (i, &on) in onsets.iter().enumerate() {
        let chord: Vec<&&Placed> = notes.iter().filter(|p| p.start == on).collect();
        let next = onsets.get(i + 1).copied().unwrap_or(i64::MAX);
        let stop = chord.iter().map(|p| p.end).max().unwrap_or(on + 1).min(next);
        if on > at {
            line.push(Span { start: at, end: on, pitches: Vec::new() });
        }
        let mut pitches: Vec<u8> = chord.iter().map(|p| p.pitch).collect();
        pitches.dedup();
        line.push(Span { start: on, end: stop, pitches });
        at = stop;
    }
    if at < end {
        line.push(Span { start: at, end, pitches: Vec::new() });
    }
    line
}
