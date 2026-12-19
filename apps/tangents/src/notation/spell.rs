//! Pitch spelling, accidentals and the key estimate, on the line of fifths: a letter's place on
//! it (F −1, C 0, G 1 … B 5) plus seven for each sharp; a key of `k` fifths holds the places
//! `k − 1 ..= k + 5`.

use super::{Event, Key, Pitch, Step};
use std::collections::HashMap;

/// The letters' places on the line of fifths and their pitch classes, by [`Step`].
const PLACE: [i32; 7] = [0, 2, 4, -1, 1, 3, 5];
const NATURAL: [i32; 7] = [0, 2, 4, 5, 7, 9, 11];

/// The alteration `key` gives `step`.
pub(super) fn key_alter(step: Step, fifths: i8) -> i8 {
    let p = PLACE[step.index() as usize];
    let k = i32::from(fifths);
    // The `a` putting p + 7a into k − 1 ..= k + 5.
    i8::try_from((k - 1 - p).div_euclid(7) + i32::from((k - 1 - p).rem_euclid(7) != 0)).unwrap_or(0)
}

/// `midi` spelled in `key`: the name nearest the key's centre on the line of fifths (a little
/// sharp-wards in minor, for the raised sixth and seventh), fewer accidentals on a tie.
pub(super) fn spell(midi: u8, key: Key) -> Pitch {
    let pc = i32::from(midi) % 12;
    let centre = i32::from(key.fifths) + if key.minor { 3 } else { 2 };
    let mut best: Option<(i32, i32, Step, i8)> = None;
    for step in Step::ALL {
        for alter in -2i8..=2 {
            if (NATURAL[step.index() as usize] + i32::from(alter)).rem_euclid(12) != pc {
                continue;
            }
            let place = PLACE[step.index() as usize] + 7 * i32::from(alter);
            let cand = ((place - centre).abs(), i32::from(alter).abs(), step, alter);
            if best.is_none_or(|b| (cand.0, cand.1) < (b.0, b.1)) {
                best = Some(cand);
            }
        }
    }
    let (_, _, step, alter) = best.unwrap_or((0, 0, Step::C, 0));
    let octave = (i32::from(midi) - NATURAL[step.index() as usize] - i32::from(alter)).div_euclid(12) - 1;
    Pitch { step, alter, octave: i8::try_from(octave).unwrap_or(4) }
}

/// Spells a bar's notes and sets the accidentals shown: against the key and what the bar's
/// earlier notes set, per letter and octave; a tied-over note shows none and sets nothing.
pub(super) fn spell_bar(events: &mut [Event], key: Key) {
    let mut state: HashMap<(Step, i8), i8> = HashMap::new();
    for ev in events {
        for n in &mut ev.notes {
            n.pitch = spell(n.midi, key);
            if n.continued {
                continue;
            }
            let slot = (n.pitch.step, n.pitch.octave);
            let now = state.get(&slot).copied().unwrap_or_else(|| key_alter(n.pitch.step, key.fifths));
            if now != n.pitch.alter {
                n.accidental = Some(n.pitch.alter);
                state.insert(slot, n.pitch.alter);
            }
        }
    }
}

/// Sounding time per pitch class of `(pitch, length)` pairs.
fn weights(notes: &[(u8, i64)]) -> [i64; 12] {
    let mut w = [0i64; 12];
    for &(p, len) in notes {
        w[usize::from(p % 12)] += len.max(1);
    }
    w
}

/// Whether a key of `fifths` sounds minor in `notes`: its relative minor's tonic sounds longer
/// than its major tonic.
pub(super) fn leans_minor(notes: &[(u8, i64)], fifths: i8) -> bool {
    let w = weights(notes);
    let tonic = (i32::from(fifths) * 7).rem_euclid(12) as usize;
    w[(tonic + 9) % 12] > w[tonic]
}

/// The key the pitch classes suggest (`(pitch, length)` pairs): the major scale holding the
/// most sounding time (fewer accidentals on a tie), minor when it [`leans_minor`].
pub(super) fn estimate(notes: &[(u8, i64)]) -> Key {
    let w = weights(notes);
    let scale = |k: i8| Step::ALL.map(|s| (NATURAL[s.index() as usize] + i32::from(key_alter(s, k))).rem_euclid(12) as usize);
    let fifths = (-6i8..=6).max_by_key(|&k| (scale(k).iter().map(|&pc| w[pc]).sum::<i64>(), -i32::from(k.abs()))).unwrap_or(0);
    Key { fifths, minor: leans_minor(notes, fifths), guessed: true }
}
