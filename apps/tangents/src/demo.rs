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

/// Canvas shapes for the canvas screenshots, over two bars in three instruments (0 the synth, 1
/// and 2 added): a smooth bass wave, a held pad that steps up, an arpeggio of rising lines and a
/// curve. Degrees: 0 is c3 in C minor.
pub fn shapes() -> Vec<crate::model::shapes::Shape> {
    use crate::model::shapes::{Anchor, Pt, Shape, smooth};
    let line = |inst: usize, a: (f64, f64), b: (f64, f64)| Shape {
        nudge_ms: None, block: None, mod_curve: false, group: Vec::new(),
        tangents: Vec::new(),
        wave: None,
        env: None,
        velocity: None,
        tidy: None,
        ink: None,
        inst,
        anchors: vec![Anchor::corner(Pt::new(a.0, a.1)), Anchor::corner(Pt::new(b.0, b.1))],
        ..Default::default()
    };
    let wave: Vec<Pt> = [(0.0, -3.0), (1.0, -1.0), (2.0, -3.0), (3.0, 0.0), (4.0, -3.0), (5.0, -1.0), (6.0, 1.0), (7.0, -2.0), (8.0, -3.0)]
        .iter()
        .map(|&(t, d)| Pt::new(t, d))
        .collect();
    let curve = Shape {
        nudge_ms: None, block: None, mod_curve: false, group: Vec::new(),
        tangents: Vec::new(),
        wave: None,
        env: None,
        velocity: None,
        tidy: None,
        ink: None,
        inst: 2,
        anchors: vec![
            Anchor { at: Pt::new(4.0, 8.0), h_in: None, h_out: Some(Pt::new(0.8, 4.0)), note: None },
            Anchor { at: Pt::new(6.0, 11.0), h_in: Some(Pt::new(-0.8, 0.0)), h_out: Some(Pt::new(0.8, 0.0)), note: None },
            Anchor { at: Pt::new(7.75, 7.0), h_in: Some(Pt::new(-0.6, 2.0)), h_out: None, note: None },
        ],
        ..Default::default()
    };
    vec![
        Shape { nudge_ms: None, block: None, mod_curve: false, group: Vec::new(), tangents: Vec::new(), wave: None, env: None, velocity: None, tidy: None, ink: None, inst: 0, anchors: smooth(&wave), ..Default::default() },
        line(1, (0.0, 4.0), (4.0, 4.0)),
        line(1, (4.0, 5.0), (8.0, 5.0)),
        line(2, (0.5, 7.0), (1.5, 11.0)),
        line(2, (2.0, 9.0), (3.0, 13.0)),
        curve,
    ]
}
