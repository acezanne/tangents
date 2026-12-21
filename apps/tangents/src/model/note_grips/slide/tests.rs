use super::*;
use crate::model::grid::{CYCLE, Steps};
use crate::model::note_grips::grips;
use crate::model::render::render;
use crate::model::shapes::smooth;

const QT: i64 = soundcraft_time::TICKS_PER_QUARTER;
const TOTAL: i64 = 16 * QT;

fn beats() -> Steps {
    Steps::per_cycle(CYCLE / QT)
}

fn scale() -> ScaleMap {
    ScaleMap::new(0, "major")
}

/// A smooth rise of a line a beat over eight beats: a note on each beat.
fn rise() -> Shape {
    Shape::new(0, smooth(&[Pt::new(0.0, 0.0), Pt::new(4.0, 4.0), Pt::new(8.0, 8.0)]))
}

fn note_at(s: &Shape, t: f64) -> ShapeNote {
    *grips(s, &scale(), beats(), TOTAL).iter().find(|n| (n.from - t).abs() < 1e-9).unwrap()
}

#[test]
fn a_slide_is_kept_on_its_note_and_taken_off_again() {
    let s = rise();
    let n = note_at(&s, 4.0);
    let slid = with_slide(&s, n.from, SlideSide::Out, 1.5);
    assert_eq!(slides_at(&slid, 4.0), [0.0, 1.5]);
    assert_eq!(slides_at(&with_slide(&slid, 4.0, SlideSide::Out, 0.0), 4.0), [0.0; 2]);
    // Gone again, the shape is as it was (no empty mark left).
    assert_eq!(
        with_slide(&slid, 4.0, SlideSide::Out, 0.0).anchors.iter().filter(|a| a.note.is_some()).count(),
        s.anchors.iter().filter(|a| a.note.is_some()).count()
    );
    assert_eq!(slides_at(&with_slide(&s, 4.0, SlideSide::In, 99.0), 4.0), [MAX_BEATS, 0.0]);
}

#[test]
fn a_drag_is_on_the_grid_unless_free_and_back_at_the_note_is_none() {
    let s = rise();
    let n = note_at(&s, 4.0);
    assert_eq!(dragged_len(&n, SlideSide::Out, 5.3, 0.25, false), 1.25);
    assert!((dragged_len(&n, SlideSide::Out, 5.3, 0.25, true) - 1.3).abs() < 1e-9);
    assert_eq!(dragged_len(&n, SlideSide::In, 3.0, 0.25, false), 1.0);
    assert_eq!(dragged_len(&n, SlideSide::In, 4.5, 0.25, false), 0.0, "the wrong way: none");
    assert_eq!(dragged_len(&n, SlideSide::Out, 4.05, 0.25, false), 0.0, "back at the note: none");
}

#[test]
fn a_slide_into_a_note_starts_it_earlier_and_arrives_on_its_pitch_at_its_start() {
    let s = rise();
    let plain = note_at(&s, 4.0);
    let slid = with_slide(&s, 4.0, SlideSide::In, 1.0);
    let n = note_at(&slid, 4.0);
    assert_eq!(n.key.start, plain.key.start - QT, "struck a beat early");
    assert_eq!(n.onset(), plain.key.start, "on pitch where it was");
    assert_eq!(n.key.end(), plain.key.end());
    assert_eq!(n.key.pitch, plain.key.pitch);
    // The note before ends where the slide begins; nothing else moves.
    let rendered = render(std::slice::from_ref(&slid), &scale(), beats(), TOTAL);
    assert!(rendered.iter().all(|r| r.key.start >= n.key.start || r.key.end() <= n.key.start), "{rendered:?}");
    let b = bends(&slid, &n, &scale(), 12.0);
    assert_eq!(b.events.first().map(|e| e.0), Some(n.key.start));
    assert!(b.events.first().unwrap().1 < -50, "starts below (the curve rises): {:?}", b.events);
    assert_eq!(b.events.last(), Some(&(n.onset(), 0)), "arrives on pitch");
    // Rising all along it.
    assert!(b.events.windows(2).all(|w| w[0].1 <= w[1].1 && w[0].0 <= w[1].0));
}

#[test]
fn a_slide_out_follows_the_curve_holds_and_returns_to_zero_where_the_note_ends() {
    let s = rise();
    let slid = with_slide(&s, 2.0, SlideSide::Out, 2.0);
    let n = note_at(&slid, 2.0);
    assert_eq!(n.slide, [0.0, 2.0]);
    assert!(n.key.end() >= n.onset() + 2 * QT, "held through the stretch");
    let b = bends(&slid, &n, &scale(), 12.0);
    assert_eq!(b.events.first(), Some(&(n.onset(), 0)));
    assert_eq!(b.events.last(), Some(&(n.key.end(), 0)), "back to zero");
    // Each sample is the curve's pitch less the note's own.
    let home = curve_pitch(&slid, &scale(), n.from).unwrap();
    for (tick, cents) in &b.events[..b.events.len() - 1] {
        let want = ((curve_pitch(&slid, &scale(), *tick as f64 / Q).unwrap() - home) * 100.0).round() as i32;
        assert_eq!(*cents, want, "at {tick}");
    }
    // Two lines up the major scale from C over two beats: some 3 to 4 semitones.
    let top = b.events.iter().map(|e| e.1).max().unwrap();
    assert!((300..=500).contains(&top), "{top}");
    // Sampled finely but bounded.
    assert!(b.events.len() as i64 <= 2 * QT / STEP_TICKS + 3);
    assert!(b.clamped.is_empty());
}

#[test]
fn past_the_range_the_bend_is_held_and_that_part_is_marked() {
    let s = rise();
    let slid = with_slide(&s, 1.0, SlideSide::Out, 4.0);
    let n = note_at(&slid, 1.0);
    let b = bends(&slid, &n, &scale(), 2.0);
    assert!(b.events.iter().all(|e| e.1.abs() <= 200), "{:?}", b.events);
    assert_eq!(b.events.iter().map(|e| e.1).max(), Some(200));
    assert_eq!(b.clamped.len(), 1);
    let (a, c) = b.clamped[0];
    assert!(a > 1.0 && a < 3.0 && (c - 5.0).abs() < 1e-9, "{a}..{c}");
    // In a wide range nothing is.
    assert!(bends(&slid, &n, &scale(), 12.0).clamped.is_empty());
}

#[test]
fn the_tracks_events_merge_in_time_the_last_said_wins_and_repeats_go() {
    let a = vec![(0, 0), (10, 0), (20, 50), (30, 0)];
    let b = vec![(30, -100), (40, -100), (50, 0)];
    assert_eq!(merged([a, b]), vec![(0, 0), (20, 50), (30, -100), (50, 0)]);
    // A note's first event stays though it says what was said (it marks the strike).
    assert_eq!(merged([vec![(0, 0), (5, 0)], vec![(10, 0), (12, 0)]]), vec![(0, 0), (10, 0)]);
}

#[test]
fn overlaps_are_found_on_the_side_they_are() {
    let s = rise();
    let slid = with_slide(&with_slide(&s, 4.0, SlideSide::Out, 1.0), 4.0, SlideSide::In, 1.0);
    let n = note_at(&slid, 4.0);
    assert_eq!(overlaps(&n, &[]), [false, false]);
    assert_eq!(overlaps(&n, &[(n.onset() + QT / 2, n.onset() + QT)]), [false, true]);
    assert_eq!(overlaps(&n, &[(n.key.start - 10, n.key.start + 10)]), [true, false]);
}

#[test]
fn a_curve_without_slides_renders_exactly_as_before() {
    let s = rise();
    let a = render(std::slice::from_ref(&s), &scale(), beats(), TOTAL);
    // A slide put on and taken off again leaves it as it was.
    let back = with_slide(&with_slide(&s, 4.0, SlideSide::In, 1.0), 4.0, SlideSide::In, 0.0);
    assert_eq!(render(std::slice::from_ref(&back), &scale(), beats(), TOTAL), a);
    assert!(grips(&s, &scale(), beats(), TOTAL).iter().all(|n| n.slide == [0.0; 2] && n.onset() == n.key.start));
}

