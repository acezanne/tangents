//! A small two-bar sketch (C minor, 124 bpm): a bassline and a melody on the synth, a four-on-the-
//! floor groove on the drums. Used by `--smoke`, `--probe` and the populated screenshots, so they
//! show and sound like a real project. One undo step.

use crate::model::notes::NoteKey;
use crate::studio::{Res, Studio};

const Q: i64 = 960;
const S: i64 = Q / 4;

/// (pitch, start in sixteenths, length in sixteenths).
const NOTES: [(u8, i64, i64); 18] = [
    // bass
    (48, 0, 3),
    (48, 4, 2),
    (60, 6, 1),
    (51, 8, 3),
    (51, 12, 2),
    (55, 14, 2),
    (53, 16, 3),
    (53, 20, 2),
    (56, 24, 3),
    (55, 28, 4),
    // melody
    (67, 0, 2),
    (70, 2, 2),
    (72, 4, 4),
    (75, 10, 2),
    (74, 12, 4),
    (72, 18, 2),
    (70, 20, 4),
    (67, 26, 6),
];

/// Drum rows (see `model::drums::ROWS`) and the sixteenths they hit within each bar.
const GROOVE: [(usize, &[i64]); 5] = [(0, &[0, 4, 8, 12]), (3, &[4, 12]), (7, &[2, 6, 10, 14]), (8, &[14]), (1, &[12])];

pub fn notes() -> Vec<NoteKey> {
    NOTES.iter().map(|&(pitch, s, l)| NoteKey { pitch, start: s * S, length: l * S }).collect()
}

pub fn fill(studio: &mut Studio) -> Res<()> {
    studio.action("demo", |s, k| {
        s.set_tempo(k, 124.0)?;
        s.set_bars(k, 2)?;
        for n in notes() {
            s.add_note(k, &n)?;
        }
        for bar in 0..2 {
            for (row, steps) in GROOVE {
                for st in steps {
                    s.set_drum_hit(k, row, bar * 16 * S + st * S, S, true)?;
                }
            }
        }
        s.set_param(k, "cutoff", 1400.0)?;
        s.set_param(k, "resonance", 35.0)?;
        Ok(())
    })
}
