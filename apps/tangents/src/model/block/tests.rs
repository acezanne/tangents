use super::{Block, Held, STEPS_MAX, TURN_SNAP, degree_at};
use crate::model::grid::Steps;
use crate::model::notes::NoteKey;
use crate::model::render::ScaleMap;
use crate::model::shapes::Pt;
use crate::model::transform::Affine;

const Q: i64 = 960;

fn c_major() -> ScaleMap {
    ScaleMap::new(0, "major")
}

fn sixteenths() -> Steps {
    Steps::per_cycle(16)
}

fn block(d0: f64, d1: f64) -> Block {
    Block::new(Pt::new(0.0, d0), Pt::new(4.0, d1))
}

#[test]
fn the_bottom_and_top_are_notes_and_the_steps_lie_evenly_between_on_the_scale() {
    let s = c_major();
    // An octave, c3 to c4: two steps at a third and two thirds of the way (degrees 2.33, 4.67).
    assert_eq!(block(0.0, 7.0).pitches(&s), vec![48, 52, 57, 60]);
    assert_eq!(block(0.0, 7.0).with_steps(0).pitches(&s), vec![48, 60], "no steps: the ends");
    assert_eq!(block(7.0, 0.0).pitches(&s), vec![48, 52, 57, 60], "drawn either way");
    for n in 0..=STEPS_MAX {
        let p = block(0.0, 14.0).with_steps(n).pitches(&s);
        assert_eq!(p.len(), usize::from(n) + 2, "two octaves have room for {n} steps");
        assert_eq!((p[0], *p.last().unwrap()), (48, 72));
    }
    // Eight steps in an octave: nine notes would want the same lines twice; each plays once.
    let p = block(0.0, 7.0).with_steps(8).pitches(&s);
    assert_eq!(p, vec![48, 50, 52, 53, 55, 57, 59, 60]);
    // Off the lines: on the nearest ones.
    assert_eq!(block(0.3, 4.4).with_steps(0).pitches(&s), vec![48, 55]);
    // A flat block: one note.
    assert_eq!(block(2.0, 2.0).pitches(&s), vec![52]);
    // Another scale moves them, not the box.
    assert_eq!(block(0.0, 7.0).pitches(&ScaleMap::new(0, "minor")), vec![48, 51, 56, 60]);
}

#[test]
fn its_notes_span_the_box_on_the_grid() {
    let s = c_major();
    let b = Block::new(Pt::new(1.02, 0.0), Pt::new(2.98, 4.0)).with_steps(1);
    let notes = b.notes(&s, sixteenths(), 16 * Q);
    assert_eq!(
        notes,
        vec![
            NoteKey { pitch: 48, start: Q, length: 2 * Q },
            NoteKey { pitch: 52, start: Q, length: 2 * Q },
            NoteKey { pitch: 55, start: Q, length: 2 * Q }
        ]
    );
    // Cut at the arrangement's end.
    let late = Block::new(Pt::new(3.0, 0.0), Pt::new(6.0, 0.0));
    assert_eq!(late.notes(&s, sixteenths(), 4 * Q), vec![NoteKey { pitch: 48, start: 3 * Q, length: Q }]);
}

#[test]
fn turning_leans_the_starts_and_ends_together_and_keeps_the_pitches() {
    let s = c_major();
    let up = Block { skew: 0.25, ..block(0.0, 7.0) };
    let notes = up.notes(&s, sixteenths(), 64 * Q);
    let pitches: Vec<u8> = notes.iter().map(|n| n.pitch).collect();
    assert_eq!(pitches, block(0.0, 7.0).pitches(&s), "the pitches do not change");
    let by_pitch = |p: u8| *notes.iter().find(|n| n.pitch == p).unwrap();
    // A quarter beat later each degree up: c at 0, e (degree 2) half a beat later, c4 at 1.75.
    assert_eq!(by_pitch(48).start, 0);
    assert_eq!(by_pitch(52).start, Q / 2);
    assert_eq!(by_pitch(60).start, 7 * Q / 4);
    assert!(notes.iter().all(|n| n.length == 4 * Q), "every note as long as the block");
    // Leaning the other way: the top first, and still from the block's start.
    let down = Block { skew: -0.25, ..block(0.0, 7.0) };
    let notes = down.notes(&s, sixteenths(), 64 * Q);
    assert_eq!(notes.iter().find(|n| n.pitch == 60).map(|n| n.start), Some(0));
    assert_eq!(notes.iter().find(|n| n.pitch == 48).map(|n| n.start), Some(7 * Q / 4));
    // The outline is the parallelogram.
    let c = up.corners();
    assert_eq!((c[0], c[3]), (Pt::new(0.0, 0.0), Pt::new(1.75, 7.0)));
    // A turn made on the screen, snapping softly upright; its angle read back.
    let aspect = 12.0 / 96.0;
    let t = block(0.0, 7.0).turned(30.0, aspect);
    assert!((t.angle(aspect) - 30.0).abs() < 1e-9 && t.skew > 0.0);
    assert_eq!(block(0.0, 7.0).turned(TURN_SNAP - 0.5, aspect).skew, 0.0, "near upright: upright");
    assert_eq!(block(0.0, 7.0).turned(-TURN_SNAP + 0.5, aspect).skew, 0.0);
    assert!(block(0.0, 7.0).turned(-89.0, aspect).angle(aspect) >= -super::TURN_MAX - 1e-9, "held short of flat");
}

#[test]
fn the_roll_strums_up_or_down_and_the_ends_stay() {
    let s = c_major();
    let up = Block { roll: 0.5, ..block(0.0, 7.0) };
    let notes = up.notes(&s, sixteenths(), 64 * Q);
    let starts: Vec<i64> = notes.iter().map(|n| n.start).collect();
    // Half a sixteenth (120 ticks) a note, from the lowest up.
    assert_eq!(starts, vec![0, 120, 240, 360]);
    assert!(notes.iter().all(|n| n.end() == 4 * Q), "the ends stay");
    let down = Block { roll: -0.5, ..block(0.0, 7.0) };
    let starts: Vec<i64> = down.notes(&s, sixteenths(), 64 * Q).iter().map(|n| n.start).collect();
    assert_eq!(starts, vec![360, 240, 120, 0], "negative: from the top down");
}

#[test]
fn stretching_and_mirroring_go_through_its_box() {
    let s = c_major();
    let b = Block { skew: 0.25, ..block(0.0, 7.0) };
    // Twice as long from its start, twice as tall from its bottom.
    let m = Affine::scale_about(2.0, 2.0, 0.0, 0.0);
    let big = b.mapped(&m);
    assert_eq!((big.t0, big.t1, big.d0, big.d1), (0.0, 8.0, 0.0, 14.0));
    assert!((big.skew - 0.25).abs() < 1e-12, "the lean stays a lean of the same angle in its box");
    // Mirrored in time: an up-arpeggio becomes a down one, in place.
    let m = Affine::scale_about(-1.0, 1.0, 2.875, 0.0);
    let back = b.mapped(&m);
    assert!(back.skew < 0.0 && (back.t0 - b.t0).abs() < 1e-9, "{back:?}");
    let notes = back.notes(&s, sixteenths(), 64 * Q);
    assert_eq!(notes.iter().find(|n| n.pitch == 60).map(|n| n.start), Some(0), "the top first");
    // Turned with other shapes: it moves with its middle, upright as it was.
    let turned = b.mapped(&Affine::rotate_about(0.3, 0.0, 0.0));
    assert_eq!((turned.t1 - turned.t0, turned.d1 - turned.d0, turned.skew), (4.0, 7.0, 0.25));
}

#[test]
fn a_held_chord_keeps_its_tones_moves_by_its_bottom_line_and_becomes_steps_when_stretched() {
    let s = c_major();
    // A d minor seventh, a chord tone off nothing: d3 f3 a3 c4.
    let dm7 = [50, 53, 57, 60];
    let b = Block::of_chord(0.0, 4.0, &dm7, &s);
    assert_eq!(b.pitches(&s), dm7.to_vec());
    assert_eq!((b.d0, b.d1, b.steps), (1.0, 7.0, 2));
    // Up an octave (7 degrees): the same chord an octave up.
    assert_eq!(b.shifted(0.0, 7.0).pitches(&s), vec![62, 65, 69, 72]);
    // Up a degree: its bottom from d to e, two semitones: the chord's quality kept.
    assert_eq!(b.shifted(0.0, 1.0).pitches(&s), vec![52, 55, 59, 62]);
    // A chromatic chord (e major in c: g# off the scale) sits between the lines.
    let e = Block::of_chord(0.0, 4.0, &[52, 56, 59], &s);
    assert_eq!(e.pitches(&s), vec![52, 56, 59]);
    assert!((degree_at(&s, 56) - 4.5).abs() < 1e-9, "g# halfway from g to a");
    // Stretched in pitch: steps again, through the box.
    let tall = b.mapped(&Affine::scale_about(1.0, 2.0, 0.0, 1.0));
    assert!(tall.chord.is_none() && tall.steps == 2);
    // Moved by a map: held still.
    assert!(b.mapped(&Affine { f: 7.0, ..Affine::IDENTITY }).chord.is_some_and(|h| h.at == 8.0));
    assert_eq!(b.with_steps(3).chord, None, "other steps: an ordinary block");
    assert!(matches!(b.chord, Some(Held { at, .. }) if at == 1.0));
}

#[test]
fn blocks_round_trip_and_older_shapes_have_none() {
    let b = Block { skew: 0.1, roll: -0.25, ..Block::of_chord(1.0, 3.0, &[48, 52, 55], &c_major()) };
    let text = serde_json::to_string(&b).unwrap();
    assert_eq!(serde_json::from_str::<Block>(&text).unwrap(), b);
    let plain = serde_json::to_string(&block(0.0, 7.0)).unwrap();
    assert!(!plain.contains("skew") && !plain.contains("roll") && !plain.contains("chord"), "{plain}");
    let old: crate::model::shapes::Shape = serde_json::from_str(r#"{"inst":0,"anchors":[{"at":{"t":0.0,"d":0.0}}]}"#).unwrap();
    assert!(old.block.is_none() && !old.mod_curve);
}
