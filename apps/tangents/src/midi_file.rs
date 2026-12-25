//! Dropped Standard MIDI Files, read and laid out for the arrangement: pure and unit tested (the
//! app side, the drop, the dialog and the one undo step, is `app::midi_drop`).
//!
//! # Reading
//!
//! The bytes go through craft-midi's reader (`soundcraft_midi`), the one SoundCraft imports MIDI
//! files with: formats 0 and 1, running status, every division, a tempo map and meters; damaged
//! files are read leniently (what makes sense is kept, the rest is said in warnings) and nothing
//! in a file can make it panic. A format 2 file (independent patterns, not one song) is refused,
//! as is one past the reader's limits. Ticks come out at the reader's PPQ and are brought to the
//! session's ticks per quarter note.
//!
//! What the import needs is then gathered per MIDI channel (not per file track: a format 0 file
//! has every channel in one track, and channel 10 means drums whatever track it is in): its notes
//! (start, length, pitch, velocity), a name and whether it is the drum channel. The name is the
//! track's when one track holds all of the channel's notes and names it (not the song: a format 0
//! file's only track is named after the song), else the track's instrument name, else the General
//! MIDI program's, else "channel n"; always lowercase.
//!
//! # Length
//!
//! The file is whole bars long, in the meter it is laid into: to its End of Track, unless that
//! lies more than a bar past the last note's end (then to the bar of the last note). A note
//! hanging less than a sixteenth of a bar past a bar line adds no bar; it is cut there.
//!
//! # Fitting into the arrangement ([`place`])
//!
//! - *Fill*: a file shorter than the arrangement repeats, whole repeats, the last one cut at the
//!   arrangement's end; each repeat's notes are cut at the repeat's end, so a held note never
//!   overlaps the next repeat. A file as long or longer is cut at the arrangement's end.
//! - *Expand*: the arrangement takes the file's length and the file plays once.
//! - *Section*: the arrangement keeps its length and plays that many bars of the file from a
//!   chosen bar; notes starting before it are left out, those sounding past its end are cut.
//!
//! # Drums
//!
//! Channel 10's notes are General MIDI drum sounds; each becomes a hit on the drum grid row
//! nearest in sound ([`drum_row`]): the kit's own fourteen rows take their GM notes, and the
//! rest fold onto the closest row (the floor toms to the low tom, the pedal hat to the closed
//! hat, splash and Chinese cymbals to the crash, congas and bongos to the toms, …), velocities
//! kept. Two sounds folding onto one row at the same moment are one hit, the louder.

use crate::model::drums::ROWS;
use crate::model::notes::NoteKey;
use soundcraft_midi::{CtrlKind, MidiError, PPQ};
use std::collections::BTreeMap;

/// MIDI channel 10, the General MIDI drum channel, 0-based as the file stores it.
pub const DRUM_CHANNEL: u8 = 9;
/// A file with at most this many used channels…
pub const AUTO_MAX_CHANNELS: usize = 12;
/// …and at most this many bars is imported into an untouched project without the dialog.
pub const AUTO_MAX_BARS: i64 = 64;
/// The longest arrangement (the toolbar's bar count stops there too).
pub const MAX_BARS: i64 = 999;
/// The largest file read.
pub const MAX_BYTES: u64 = 16 * 1024 * 1024;
/// The longest name kept for a track.
pub const NAME_LEN: usize = 24;

/// A note of the file, in session ticks.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct FileNote {
    pub start: i64,
    pub pitch: u8,
    pub length: i64,
    pub velocity: u8,
}

impl FileNote {
    pub fn key(&self) -> NoteKey {
        NoteKey { pitch: self.pitch, start: self.start, length: self.length }
    }

    fn end(&self) -> i64 {
        self.start.saturating_add(self.length)
    }
}

/// The notes of one MIDI channel.
#[derive(Clone, Debug, PartialEq)]
pub struct Channel {
    /// 0-based (channel 10 is 9).
    pub channel: u8,
    pub name: String,
    /// Sorted by start, then pitch.
    pub notes: Vec<FileNote>,
}

impl Channel {
    pub fn is_drums(&self) -> bool {
        self.channel == DRUM_CHANNEL
    }

    /// The lowest and highest pitch.
    pub fn range(&self) -> Option<(u8, u8)> {
        let lo = self.notes.iter().map(|n| n.pitch).min()?;
        let hi = self.notes.iter().map(|n| n.pitch).max()?;
        Some((lo, hi))
    }

    /// Its notes as the piano roll holds them: key and velocity.
    pub fn keyed(notes: &[FileNote]) -> Vec<(NoteKey, u8)> {
        notes.iter().map(|n| (n.key(), n.velocity)).collect()
    }
}

/// A MIDI file, as the import sees it.
#[derive(Clone, Debug, PartialEq)]
pub struct MidiFile {
    /// The used channels, in channel order.
    pub channels: Vec<Channel>,
    /// The tempo at the start, if the file sets one.
    pub bpm: Option<f64>,
    /// How many times the tempo changes after that (the import keeps beats, not these).
    pub later_tempos: usize,
    /// The meter at the start, if the file sets one.
    pub meter: Option<(u32, u32)>,
    /// The End of Track furthest out (session ticks).
    pub eot: i64,
    /// What could not be read, from a damaged file.
    pub warnings: Vec<String>,
}

/// Whether `bytes` start like a Standard MIDI File.
pub fn is_smf(bytes: &[u8]) -> bool {
    bytes.starts_with(b"MThd")
}

/// Whether `path` names a MIDI file by its extension (.mid, .midi, .smf, any case).
pub fn has_midi_extension(path: &std::path::Path) -> bool {
    path.extension().and_then(|e| e.to_str()).is_some_and(|e| ["mid", "midi", "smf"].iter().any(|m| e.eq_ignore_ascii_case(m)))
}

/// Session ticks from the reader's.
fn ticks(t: i64) -> i64 {
    let tpq = soundcraft_time::TICKS_PER_QUARTER;
    if tpq == i64::from(PPQ) { t } else { i64::try_from(i128::from(t) * i128::from(tpq) / i128::from(PPQ)).unwrap_or(i64::MAX) }
}

/// Reads a MIDI file's bytes (see the module text).
pub fn read(bytes: &[u8]) -> Result<MidiFile, String> {
    let read = soundcraft_midi::read_smf_lenient(bytes).map_err(|e| match e {
        MidiError::NotSmf => "not a midi file".to_string(),
        e => format!("could not read this midi file: {e}"),
    })?;
    if read.over_limit {
        return Err("this midi file is too large to import".into());
    }
    let smf = &read.smf;
    if smf.format == 2 {
        return Err("this is a format 2 midi file (separate patterns, not one song): only formats 0 and 1 can be imported".into());
    }
    let mut tempos: Vec<(i64, f64)> = smf.tempos.iter().copied().filter(|(_, b)| b.is_finite() && *b > 0.0).collect();
    tempos.sort_by_key(|t| t.0);
    // Microseconds per quarter rarely give a round tempo back (90 bpm is 666 667 µs): to 1/1000.
    let bpm = tempos.first().map(|t| (t.1 * 1000.0).round() / 1000.0);
    let later_tempos = tempos.windows(2).filter(|w| (w[1].1 - w[0].1).abs() > 0.01).count();
    let meter = smf.meters.iter().min_by_key(|m| m.0).map(|m| (u32::from(m.1), u32::from(m.2)));

    // Notes per channel, and per channel the tracks they are in.
    let mut notes: BTreeMap<u8, Vec<FileNote>> = BTreeMap::new();
    let mut tracks_of: BTreeMap<u8, Vec<usize>> = BTreeMap::new();
    let mut program: BTreeMap<u8, u8> = BTreeMap::new();
    for (i, tr) in smf.tracks.iter().enumerate() {
        for n in &tr.sequence.notes {
            let ch = n.channel & 0x0f;
            notes.entry(ch).or_default().push(FileNote {
                start: ticks(n.start.max(0)),
                pitch: n.pitch.min(127),
                length: ticks(n.length).max(1),
                velocity: n.velocity.clamp(1, 127),
            });
            let t = tracks_of.entry(ch).or_default();
            if !t.contains(&i) {
                t.push(i);
            }
        }
        let mut firsts: Vec<_> = tr.sequence.ctrls.iter().filter(|c| c.kind == CtrlKind::Program).collect();
        firsts.sort_by_key(|c| c.tick);
        for c in firsts {
            program.entry(c.channel & 0x0f).or_insert(u8::try_from(c.value.clamp(0, 127)).unwrap_or(0));
        }
    }
    let mut channels = Vec::new();
    let mut taken: Vec<String> = Vec::new();
    for (ch, mut list) in notes {
        list.sort_unstable();
        list.dedup();
        // The track holding all of this channel's notes, if one does and holds no other channel's.
        let own = match tracks_of.get(&ch).map(Vec::as_slice) {
            Some(&[t]) if smf.tracks.get(t).is_some_and(|tr| tr.sequence.notes.iter().all(|n| n.channel & 0x0f == ch)) => Some(t),
            _ => None,
        };
        let name = own
            .filter(|_| smf.format != 0)
            .and_then(|t| smf.tracks.get(t).and_then(|tr| clean(&tr.name)))
            .or_else(|| own.and_then(|t| read.instruments.get(t).and_then(|s| clean(s))))
            .or_else(|| (ch == DRUM_CHANNEL).then(|| "drums".to_string()))
            .or_else(|| program.get(&ch).and_then(|p| clean(soundcraft_midi::gm_program_name(*p))))
            .unwrap_or_else(|| format!("channel {}", ch + 1));
        let name = unique(name, &taken);
        taken.push(name.clone());
        channels.push(Channel { channel: ch, name, notes: list });
    }
    Ok(MidiFile { channels, bpm, later_tempos, meter, eot: ticks(read.end.max(0)), warnings: read.warnings })
}

/// A name fit for a track: trimmed, single-spaced, lowercase, not too long; none if empty or
/// one that names nothing ("no name", "untitled", "track 3", …).
fn clean(s: &str) -> Option<String> {
    let s = tidy(s)?;
    let generic = ["no name", "noname", "untitled", "unnamed", "new track", "track", "midi", "instrument"];
    let stem = s.trim_end_matches(|c: char| c.is_ascii_digit() || c == ' ' || c == '-' || c == '#');
    (!generic.contains(&stem) && !stem.is_empty()).then_some(s)
}

/// Trimmed, single-spaced, lowercase, not too long; none if empty.
pub fn tidy(s: &str) -> Option<String> {
    let s: String = s.split_whitespace().collect::<Vec<_>>().join(" ").to_lowercase();
    let s: String = s.chars().filter(|c| !c.is_control()).take(NAME_LEN).collect();
    let s = s.trim().to_string();
    (!s.is_empty()).then_some(s)
}

/// `name`, or "name 2", "name 3", … if `taken` has it.
pub fn unique(name: String, taken: &[String]) -> String {
    if !taken.contains(&name) {
        return name;
    }
    (2..).map(|k| format!("{name} {k}")).find(|n| !taken.contains(n)).unwrap_or(name)
}

impl MidiFile {
    /// The last note's end.
    pub fn note_end(&self) -> i64 {
        self.channels.iter().flat_map(|c| c.notes.iter().map(FileNote::end)).max().unwrap_or(0)
    }

    /// Whole bars of `tpb` ticks the file lasts (see the module text), at least one.
    pub fn bars(&self, tpb: i64) -> i64 {
        let tpb = tpb.max(1);
        let tol = tpb / 16;
        let whole = |t: i64| ((t - tol).max(0) + tpb - 1) / tpb;
        let by_notes = whole(self.note_end());
        let by_eot = whole(self.eot);
        let bars = if by_eot >= by_notes && by_eot - by_notes <= 1 { by_eot } else { by_notes };
        bars.max(1)
    }

    /// Whether the file is small enough to import without asking (see the `AUTO_` limits).
    pub fn reasonable(&self, tpb: i64) -> bool {
        self.channels.len() <= AUTO_MAX_CHANNELS && self.bars(tpb) <= AUTO_MAX_BARS
    }

    /// Ticks per bar of the file's own meter (4/4 if it sets none).
    pub fn own_tpb(&self) -> i64 {
        let (num, den) = self.meter.filter(|&(n, d)| meter_ok(n, d)).unwrap_or((4, 4));
        soundcraft_time::TICKS_PER_QUARTER * 4 * i64::from(num) / i64::from(den)
    }

    /// The channel of `ch` (0-based), if used.
    pub fn channel(&self, ch: u8) -> Option<&Channel> {
        self.channels.iter().find(|c| c.channel == ch)
    }
}

/// Whether a meter is one the arrangement can take.
pub fn meter_ok(num: u32, den: u32) -> bool {
    (1..=32).contains(&num) && [1, 2, 4, 8, 16, 32].contains(&den)
}

/// How the file goes into the arrangement (see the module text).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fit {
    Fill,
    Expand,
    /// From this bar of the file (0-based).
    Section(i64),
}

/// The notes as they land in an arrangement `arr` ticks long, from a file `file` ticks long
/// (whole bars of `tpb`); with [`Fit::Expand`] `arr` is the file's length.
pub fn place(notes: &[FileNote], file: i64, arr: i64, fit: Fit, tpb: i64) -> Vec<FileNote> {
    let (file, arr) = (file.max(1), arr.max(1));
    let cut = |n: &FileNote, shift: i64, end: i64| -> Option<FileNote> {
        let start = n.start - shift;
        (start >= 0 && start < end).then(|| FileNote { start, length: n.length.min(end - start).max(1), ..*n })
    };
    let mut out = Vec::new();
    match fit {
        Fit::Expand => out.extend(notes.iter().filter_map(|n| cut(n, 0, file))),
        Fit::Section(bar) => {
            let from = bar.clamp(0, MAX_BARS).saturating_mul(tpb.max(1));
            out.extend(notes.iter().filter_map(|n| cut(n, from, arr)));
        }
        Fit::Fill => {
            let mut at = 0;
            while at < arr {
                let end = (arr - at).min(file);
                out.extend(notes.iter().filter_map(|n| cut(n, 0, end)).map(|n| FileNote { start: n.start + at, ..n }));
                at += file;
            }
        }
    }
    out.sort_unstable();
    out
}

/// The drum grid row (see [`ROWS`]) a General MIDI drum note plays on (see the module text).
pub fn drum_row(pitch: u8) -> usize {
    let row = |name: &str| ROWS.iter().position(|r| *r == name).unwrap_or(0);
    match pitch {
        35 | 36 => row("bd"),
        38 | 40 => row("sd"),
        37 | 31 | 33 | 75..=77 => row("rim"),
        39 => row("cp"),
        41 | 43 | 45 | 64 | 66 => row("lt"),
        47 | 48 | 62 | 63 | 65 => row("mt"),
        50 | 60 | 61 | 78 | 79 => row("ht"),
        42 | 44 => row("hh"),
        46 => row("oh"),
        51 | 53 | 59 | 80 | 81 => row("rd"),
        49 | 52 | 55 | 57 => row("cr"),
        54 | 58 => row("tb"),
        69 | 70 | 73 | 74 | 82 => row("sh"),
        56 | 67 | 68 | 34 => row("cb"),
        71 | 72 => row("sh"),
        // High Q, slap, scratches, sticks, square click and anything off the GM map.
        _ => row("rim"),
    }
}

/// The row each of the kit's own rows has its GM note on, for saying what was folded.
const OWN: [u8; 14] = [36, 38, 37, 39, 41, 47, 50, 42, 46, 51, 49, 54, 70, 56];

/// A drum hit for the grid: row, start, length, velocity.
pub type Hit = (usize, i64, i64, u8);

/// Channel 10's notes as hits on the grid's rows, and what was folded onto a row not its own:
/// (GM sound, row name, how many).
pub fn drum_hits(notes: &[FileNote]) -> (Vec<Hit>, Vec<(String, &'static str, usize)>) {
    let mut hits: BTreeMap<(usize, i64), Hit> = BTreeMap::new();
    let mut folded: BTreeMap<u8, usize> = BTreeMap::new();
    for n in notes {
        let row = drum_row(n.pitch);
        if OWN.get(row) != Some(&n.pitch) && n.pitch != 35 {
            *folded.entry(n.pitch).or_default() += 1;
        }
        let h = hits.entry((row, n.start)).or_insert((row, n.start, n.length, n.velocity));
        if n.velocity > h.3 {
            *h = (row, n.start, n.length, n.velocity);
        }
    }
    let folded = folded
        .into_iter()
        .map(|(p, k)| {
            let name = soundcraft_midi::gm_drum_name(p).map_or_else(|| format!("note {p}"), str::to_lowercase);
            (name, ROWS.get(drum_row(p)).copied().unwrap_or("rim"), k)
        })
        .collect();
    (hits.into_values().collect(), folded)
}

#[cfg(test)]
pub(crate) mod tests;
