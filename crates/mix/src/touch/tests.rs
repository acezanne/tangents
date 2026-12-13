use super::*;
use soundcraft_midi::Note;

const Q: i64 = TICKS_PER_QUARTER;
const CLOCK: Steady = Steady { bpm: 120.0, quarters: 4.0 };

fn note(start: i64, length: i64, pitch: u8, velocity: u8) -> Note {
    Note { pitch, velocity, release_velocity: 64, channel: 0, start, length }
}

/// Two bars: a chord on each beat under a melody of eighths, a held chord, a rest, a phrase again.
fn piece() -> Vec<Note> {
    let mut v = Vec::new();
    for beat in 0..4 {
        for p in [48u8, 55, 60, 64] {
            v.push(note(beat * Q, Q, p, 80));
        }
    }
    for (i, p) in [72u8, 74, 76, 77, 79, 77, 76, 74].iter().enumerate() {
        v.push(note(i as i64 * Q / 2 + 4 * Q, Q / 2, *p, 90));
    }
    v.push(note(8 * Q, 2 * Q, 67, 70));
    v.push(note(12 * Q, Q, 69, 100));
    v
}

fn all(notes: &[Note], seed: u64) -> Vec<Reading> {
    let horizon = 16 * Q;
    (0..notes.len()).map(|i| read(notes, i, &CLOCK, seed, horizon)).collect()
}

#[test]
fn at_zero_every_note_is_as_written() {
    let notes = piece();
    for (n, r) in notes.iter().zip(all(&notes, 7)) {
        assert_eq!(play(n.velocity, &r, 0.0), Played { velocity: n.velocity, lag_s: 0.0, hold_s: 0.0 });
    }
    for v in 1..=127u8 {
        assert_eq!(play(v, &Reading::default(), 1.0).velocity, v, "no deviation: the written velocity");
    }
}

#[test]
fn at_full_the_reading_is_within_its_bounds_and_the_same_every_time() {
    let notes = piece();
    let a = all(&notes, 7);
    assert_eq!(a, all(&notes, 7), "deterministic");
    assert_ne!(a, all(&notes, 8), "the hash is the track's own");
    for (n, r) in notes.iter().zip(&a) {
        assert!((0.0..=Lag::MAX.max(Lag::BREATH + Lag::MICRO)).contains(&r.lag_s), "{n:?}: lag {}", r.lag_s);
        assert!(r.hold_s <= LEGATO_S && r.hold_s > -0.2, "{n:?}: hold {}", r.hold_s);
        assert!(r.touch.abs() < 0.35, "{n:?}: touch {}", r.touch);
    }
    // Not all alike: it is a reading, not a constant.
    assert!(a.iter().any(|r| r.lag_s > 0.009) && a.iter().any(|r| r.lag_s < 0.004));
}

#[test]
fn the_rules_as_ported() {
    let notes = piece();
    let r = all(&notes, 3);
    let at = |start: i64, pitch: u8| notes.iter().position(|n| n.start == start && n.pitch == pitch).map(|i| r[i]).unwrap();
    // A chord: the top on the beat (only the micro-timing), the bottom a hair late, the inner
    // notes later, rolled from the lowest up; the top firmer than the inner notes.
    let (bottom, low, high, top) = (at(Q, 48), at(Q, 55), at(Q, 60), at(Q, 64));
    assert!(top.lag_s <= Lag::MICRO);
    assert!(bottom.lag_s >= Lag::BOTTOM && bottom.lag_s <= Lag::BOTTOM + Lag::MICRO);
    assert!(low.lag_s >= Lag::INNER && high.lag_s >= Lag::INNER + Lag::ROLL);
    assert!(top.touch > low.touch + 0.04 && top.touch > high.touch + 0.04, "{top:?} {low:?}");
    assert!(low.hold_s < 0.0 && top.hold_s == 0.0, "inner notes let go sooner");
    // The metre: the bar's downbeat over its third beat over an off-beat (same line, length).
    assert!(metre_lift(0, 4 * Q) > metre_lift(2 * Q, 4 * Q) && metre_lift(2 * Q, 4 * Q) > metre_lift(Q, 4 * Q));
    assert!(metre_lift(Q, 4 * Q) > metre_lift(Q / 2, 4 * Q) && metre_lift(Q / 2, 4 * Q) > metre_lift(Q / 4, 4 * Q));
    // The melody's legato line overlaps; its rising run's high note firmer than its first.
    let first = at(4 * Q, 72);
    assert!((first.hold_s - LEGATO_S).abs() < 1e-9);
    assert!(at(4 * Q + 2 * Q, 79).touch > at(4 * Q + Q / 2, 74).touch - (METRE_OFF - METRE_MID).abs());
    // A phrase's first note after a rest breathes; the very first note of all does not.
    assert!(at(12 * Q, 69).lag_s >= Lag::BREATH);
    assert!(at(0, 64).lag_s <= Lag::MICRO);
    // A held note is firmer than a short one of the same place in the bar.
    let long = read(&[note(0, 4 * Q, 60, 80)], 0, &CLOCK, 1, 16 * Q);
    let short = read(&[note(0, Q / 4, 60, 80)], 0, &CLOCK, 1, 16 * Q);
    assert!(long.touch > short.touch + 0.05);
}

#[test]
fn two_hundred_is_the_same_reading_doubled() {
    let notes = piece();
    let r = all(&notes, 5);
    let spread = |amount: f64| -> f64 {
        notes.iter().zip(&r).map(|(n, r)| (f64::from(play(n.velocity, r, amount).velocity) - f64::from(n.velocity)).abs()).sum()
    };
    assert!(spread(2.0) > 1.6 * spread(1.0) && spread(1.0) > 0.0);
    for (n, r) in notes.iter().zip(&r) {
        let (one, two) = (play(n.velocity, r, 1.0), play(n.velocity, r, 2.0));
        assert!((two.lag_s - 2.0 * one.lag_s).abs() < 1e-12 && (two.hold_s - 2.0 * one.hold_s).abs() < 1e-12);
    }
}

/// Onsets and ends (s) of `notes` played at `amount`.
fn played(notes: &[Note], amount: f64, horizon: i64) -> Vec<(f64, f64)> {
    (0..notes.len())
        .map(|i| {
            let n = &notes[i];
            let p = play(n.velocity, &read(notes, i, &CLOCK, 11, horizon), amount);
            (CLOCK.seconds(n.start) + p.lag_s, CLOCK.seconds(n.start + n.length) + p.hold_s)
        })
        .collect()
}

#[test]
fn nothing_is_reordered_early_or_pushed_past_the_end_even_at_two_hundred() {
    // Fast figures (32nds at 180 bpm), repeated keys, chords, a note on the last tick before
    // the end and one on the very first.
    let fast = Steady { bpm: 180.0, quarters: 4.0 };
    let mut notes = Vec::new();
    for i in 0..64 {
        notes.push(note(i * Q / 8, Q / 8, if i % 3 == 0 { 60 } else { 62 + (i % 5) as u8 }, 90));
        if i % 8 == 0 {
            notes.extend([note(i * Q / 8, Q, 48, 70), note(i * Q / 8, Q, 52, 70), note(i * Q / 8, Q, 55, 70)]);
        }
    }
    let horizon = 8 * Q;
    notes.push(note(horizon - Q / 8, Q / 8, 72, 100));
    for amount in [1.0, 2.0] {
        let p: Vec<(f64, f64)> = (0..notes.len())
            .map(|i| {
                let n = &notes[i];
                let r = read(&notes, i, &fast, 11, horizon);
                let pl = play(n.velocity, &r, amount);
                (fast.seconds(n.start) + pl.lag_s, fast.seconds(n.start + n.length) + pl.hold_s)
            })
            .collect();
        for (i, a) in notes.iter().enumerate() {
            assert!(p[i].0 >= fast.seconds(a.start), "never early");
            assert!(p[i].0 < p[i].1, "starts before it ends");
            assert!(p[i].0 < fast.seconds(horizon) && p[i].1 <= fast.seconds(horizon) + 1e-9, "not past the end");
            for (j, b) in notes.iter().enumerate() {
                if a.start < b.start {
                    assert!(p[i].0 < p[j].0, "{a:?} before {b:?} at {amount}");
                    if a.pitch == b.pitch {
                        assert!(p[i].1 <= p[j].0, "the same key: {a:?} ends before {b:?} starts");
                    }
                }
            }
        }
        assert_eq!(p[0].0, 0.0f64.max(p[0].0));
    }
    // At the very start: never before it.
    let first = played(&piece(), 2.0, 16 * Q);
    assert!(first.iter().all(|(on, _)| *on >= 0.0));
}

#[test]
fn notes_in_any_order_read_the_same() {
    let notes = piece();
    let mut rev = notes.clone();
    rev.reverse();
    for (i, n) in notes.iter().enumerate() {
        let j = rev.iter().position(|m| m == n).unwrap();
        assert_eq!(read(&notes, i, &CLOCK, 4, 16 * Q), read(&rev, j, &CLOCK, 4, 16 * Q));
    }
}
