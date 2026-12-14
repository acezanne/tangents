//! Chord diagrams on the fretted instruments of the key panel's tablature (see
//! `model::spelling::TabInstrument`): which string plays what, for the chord panel's info block.
//!
//! **Guitar, ukulele, banjo.** Every way of playing the chord's tones in a hand's reach is tried:
//! a window of four frets from fret 1 up to fret 12 (open strings in the first window only), each
//! string muted, open or fretted on a chord tone. A shape needs three strings sounding and at
//! most four fingers (a barre, the lowest fret held across the strings between its ends, is one).
//! Of those the cheapest wins, costs adding up: the highest fret (3 a fret: low positions first),
//! a muted string on the edge (4, the treble side 5; on the smaller instruments 12) or between
//! sounding ones (12), a chord tone
//! missing (15; the fifth only 6), on guitar a lowest note other than the root (20; elsewhere 2),
//! and a finger each. So the open shapes come out as players know them (C x32010, G 320003,
//! D xx0232, A x02220, E 022100, Am x02210, Em 022000, Dm xx0231, B7 x21202) and F as the barre
//! 133211. The banjo's short fifth string (from the fifth fret) is played open as the drone or
//! muted.
//!
//! **Bass.** A bass plays the root, the fifth and the octave ([`Shape::RootFifthOctave`]): the
//! root on the e or a string, wherever it is lower, the fifth a string up two frets on (the
//! chord's own fifth: diminished one fret, augmented three), the octave two strings up.

use crate::model::spelling::{Str, TabInstrument, fret_on};

/// The frets a hand reaches.
pub const SPAN: u8 = 4;
/// The highest window's first fret.
const TOP: u8 = 12;

/// What a diagram shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shape {
    /// The chord, strummed.
    Chord,
    /// A bass's root, fifth and octave.
    RootFifthOctave,
}

/// A chord diagram.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Diagram {
    /// Per string, in the instrument's order (`TabInstrument::strings`, lowest-tuned first):
    /// none muted, 0 open, else the fret (as the neck numbers it).
    pub frets: Vec<Option<u8>>,
    /// The first fret the diagram shows (1: at the nut).
    pub base: u8,
    /// A barre: its fret and the first and last string it holds.
    pub barre: Option<(u8, usize, usize)>,
    pub shape: Shape,
}

impl Diagram {
    /// As players write it, lowest string first: "x32010" (frets past 9 in parentheses).
    pub fn code(&self) -> String {
        self.frets
            .iter()
            .map(|f| match f {
                None => "x".to_string(),
                Some(f) if *f > 9 => format!("({f})"),
                Some(f) => f.to_string(),
            })
            .collect()
    }

    /// The pitches it sounds, lowest string first.
    #[cfg(test)]
    pub fn pitches(&self, strings: &[Str]) -> Vec<u8> {
        strings.iter().zip(&self.frets).filter_map(|(s, f)| f.map(|f| pitch_at(*s, f))).collect()
    }
}

/// The pitch fret `fret` plays on `s` (0: open; a short string's frets as the neck numbers them).
pub fn pitch_at(s: Str, fret: u8) -> u8 {
    if fret == 0 { s.open } else { s.open + fret.saturating_sub(s.nut) }
}

/// The diagram for a chord of `tones` (pitch classes, root first) on `inst`: none only when
/// nothing playable holds it (never for the app's chords; see the tests).
pub fn diagram(inst: TabInstrument, tones: &[u8]) -> Option<Diagram> {
    if tones.is_empty() {
        return None;
    }
    match inst {
        TabInstrument::Bass => Some(bass(inst.strings(), tones)),
        _ => chord(inst, tones),
    }
}

fn bass(strings: &[Str], tones: &[u8]) -> Diagram {
    let root = tones[0] % 12;
    let fifth = tones.iter().map(|t| (12 + t % 12 - root) % 12).find(|iv| (6..=8).contains(iv));
    // The root on the e or the a string, the lower fret.
    let on = |i: usize| (12 + i16::from(root) - i16::from(strings[i].open % 12)).rem_euclid(12) as u8;
    let (string, fret) = if on(0) <= on(1) { (0, on(0)) } else { (1, on(1)) };
    let mut frets: Vec<Option<u8>> = vec![None; strings.len()];
    frets[string] = Some(fret);
    if let Some(iv) = fifth
        && let Some(f) = frets.get_mut(string + 1)
    {
        // A string up is a fourth (five semitones) higher.
        *f = Some(fret + iv - 5);
    }
    if let Some(f) = frets.get_mut(string + 2) {
        *f = Some(fret + 2);
    }
    let base = base_of(&frets);
    Diagram { frets, base, barre: None, shape: Shape::RootFifthOctave }
}

/// The first fret shown: 1 when the shape reaches no higher than the fifth fret, else its lowest
/// fretted fret.
fn base_of(frets: &[Option<u8>]) -> u8 {
    let fretted = frets.iter().flatten().copied().filter(|f| *f > 0);
    let (lo, hi) = fretted.fold((u8::MAX, 0), |(lo, hi), f| (lo.min(f), hi.max(f)));
    if hi <= 5 || lo == u8::MAX { 1 } else { lo }
}

/// What one string may do in a window: mute, open, or the frets with chord tones.
fn options(s: Str, tones: &[u8], from: u8) -> Vec<Option<u8>> {
    let mut out = vec![None];
    if from == 1 && tones.contains(&(s.open % 12)) {
        out.push(Some(0));
    }
    for f in from..from + SPAN {
        if f > s.nut && tones.contains(&(pitch_at(s, f) % 12)) && fret_on(s, pitch_at(s, f)) == Some(f) {
            out.push(Some(f));
        }
    }
    out
}

/// The fingers a shape takes, and its barre: the lowest fret held on two strings or more, with
/// no open or muted string between them, is one finger.
fn fingers(frets: &[Option<u8>]) -> (usize, Option<(u8, usize, usize)>) {
    let fretted: Vec<(usize, u8)> = frets.iter().enumerate().filter_map(|(i, f)| f.filter(|f| *f > 0).map(|f| (i, f))).collect();
    let Some(low) = fretted.iter().map(|x| x.1).min() else { return (0, None) };
    let at_low: Vec<usize> = fretted.iter().filter(|x| x.1 == low).map(|x| x.0).collect();
    let (a, b) = (at_low[0], at_low[at_low.len() - 1]);
    if at_low.len() >= 2 && (a..=b).all(|i| frets[i].is_some_and(|f| f > 0)) {
        (1 + fretted.iter().filter(|x| x.1 > low).count(), Some((low, a, b)))
    } else {
        (fretted.len(), None)
    }
}

/// What a shape costs (see the module notes); none when it is not playable.
fn cost(inst: TabInstrument, strings: &[Str], tones: &[u8], frets: &[Option<u8>]) -> Option<u32> {
    let sounding: Vec<usize> = (0..frets.len()).filter(|i| frets[*i].is_some()).collect();
    if sounding.len() < 3.min(strings.len()) {
        return None;
    }
    let (n_fingers, _) = fingers(frets);
    if n_fingers > 4 {
        return None;
    }
    let (first, last) = (sounding[0], sounding[sounding.len() - 1]);
    let mut c = 3 * u32::from(frets.iter().flatten().copied().max().unwrap_or(0));
    // The banjo's short string muted costs little: a drone, played open when it is a chord tone.
    let skip = |i: usize| strings[i].nut > 0;
    for (i, f) in frets.iter().enumerate() {
        if f.is_none() && skip(i) {
            c += 3;
        } else if f.is_none() {
            c += if i > first && i < last {
                12
            } else if inst != TabInstrument::Guitar {
                // Four or five strings: every one counts.
                12
            } else if i < first {
                4
            } else {
                5
            };
        }
    }
    let pitches: Vec<u8> = strings.iter().zip(frets).filter_map(|(s, f)| f.map(|f| pitch_at(*s, f))).collect();
    let root = tones[0] % 12;
    for t in tones {
        if !pitches.iter().any(|p| p % 12 == *t % 12) {
            c += if (12 + t % 12 - root) % 12 == 7 { 6 } else { 15 };
        }
    }
    let lowest = pitches.iter().min().copied().unwrap_or(0);
    if lowest % 12 != root {
        c += if inst == TabInstrument::Guitar { 20 } else { 2 };
    }
    Some(c + n_fingers as u32)
}

fn chord(inst: TabInstrument, tones: &[u8]) -> Option<Diagram> {
    let strings = inst.strings();
    let tones: Vec<u8> = tones.iter().map(|t| t % 12).collect();
    let mut best: Option<(u32, Vec<Option<u8>>)> = None;
    for from in 1..=TOP {
        let opts: Vec<Vec<Option<u8>>> = strings.iter().map(|s| options(*s, &tones, from)).collect();
        let mut pick = vec![0usize; strings.len()];
        // Every combination, as an odometer over the strings' options.
        loop {
            let frets: Vec<Option<u8>> = pick.iter().zip(&opts).map(|(k, o)| o[*k]).collect();
            if let Some(c) = cost(inst, strings, &tones, &frets)
                && best.as_ref().is_none_or(|b| c < b.0)
            {
                best = Some((c, frets));
            }
            let mut i = 0;
            loop {
                if i == pick.len() {
                    break;
                }
                pick[i] += 1;
                if pick[i] < opts[i].len() {
                    break;
                }
                pick[i] = 0;
                i += 1;
            }
            if i == pick.len() {
                break;
            }
        }
    }
    let (_, frets) = best?;
    let (_, barre) = fingers(&frets);
    let base = base_of(&frets);
    Some(Diagram { frets, base, barre, shape: Shape::Chord })
}

#[cfg(test)]
mod tests;
