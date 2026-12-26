use super::*;
use crate::model::chords::{Kind, Pick};

fn sound(d: Option<usize>, root: u8) -> Sounding {
    Sounding { pick: d.map(|degree| Pick { degree, kind: Kind::Triad, mode: None, abs: None }), root, mode: "major".into(), own: None }
}

fn idle(secs: f64) -> Now {
    Now { secs, bpm: 120.0, bar: 4.0, song: None }
}

fn playing(secs: f64, pos: f64, len: f64) -> Now {
    Now { secs, bpm: 120.0, bar: 4.0, song: Some((pos, len)) }
}

#[test]
fn a_ring_keeps_order_drops_the_oldest_at_its_cap_and_expires_by_wall_time() {
    let mut r: Ring<u32> = Ring::new(3);
    r.push(1.0, 0.0, 1);
    r.push(3.0, 1.0, 3);
    r.push(2.0, 2.0, 2);
    assert_eq!(r.iter().map(|s| s.v).collect::<Vec<_>>(), vec![1, 2, 3], "in beat order");
    r.push(4.0, 3.0, 4);
    assert_eq!(r.len(), 3);
    assert_eq!(r.iter().map(|s| s.v).collect::<Vec<_>>(), vec![2, 3, 4], "the oldest dropped at the cap");
    assert!(!r.expire(MEMORY_SECS), "nothing older than the reach");
    assert!(r.expire(MEMORY_SECS + 1.5));
    assert_eq!(r.iter().map(|s| s.v).collect::<Vec<_>>(), vec![2, 4], "what came in before the reach is gone");
}

#[test]
fn a_ring_answers_a_range_and_what_was_in_force() {
    let mut r: Ring<u32> = Ring::new(16);
    for i in 0..8 {
        r.push(f64::from(i), 0.0, i);
    }
    assert_eq!(r.range(2.0, 5.0).map(|s| s.v).collect::<Vec<_>>(), vec![2, 3, 4]);
    assert_eq!(r.at_or_before(4.5).map(|s| s.v), Some(4));
    assert_eq!(r.at_or_before(-1.0).map(|s| s.v), None);
    r.cut_from(6.0);
    assert_eq!(r.last().map(|s| s.v), Some(5));
}

#[test]
fn the_clock_runs_on_the_tempo_while_stopped_and_on_the_song_while_playing() {
    let mut c = Clock::default();
    assert_eq!(c.beat(idle(10.0)), 0.0, "a stopped stretch begins at 0");
    assert!((c.beat(idle(11.0)) - 2.0).abs() < 1e-9, "120 bpm: two beats a second");
    // Playing from song beat 1 (a beat into a bar): the stretch begins on the next capture
    // beat that is a beat into a bar, so the grid holds.
    let b = c.beat(playing(11.5, 1.0, 16.0));
    assert!((b - 5.0).abs() < 1e-9, "{b}");
    assert!((c.beat(playing(12.0, 3.0, 16.0)) - 7.0).abs() < 1e-9);
    // The loop wraps: straight on.
    assert!((c.beat(playing(16.0, 15.0, 16.0)) - 19.0).abs() < 1e-9);
    assert!((c.beat(playing(16.5, 1.0, 16.0)) - 21.0).abs() < 1e-9);
    // Stopped: the next stretch begins on the next bar line.
    let s = c.beat(idle(17.0));
    assert!((s - 24.0).abs() < 1e-9, "{s}");
    assert!((c.beat(idle(18.0)) - 26.0).abs() < 1e-9);
}

#[test]
fn the_clock_never_goes_back() {
    let mut c = Clock::default();
    c.beat(playing(0.0, 0.0, 64.0));
    let a = c.beat(playing(1.0, 10.0, 64.0));
    // A jump back of less than half the loop: a new stretch, from where it was.
    let b = c.beat(playing(1.1, 6.0, 64.0));
    assert!(b >= a, "{a} {b}");
    assert!((b - 10.0).abs() < 1e-9, "{b}: where 6 is within a bar of 4, from 10 on");
    assert!((c.beat(playing(1.2, 7.0, 64.0)) - 11.0).abs() < 1e-9, "and on from there");
}

#[test]
fn the_window_ends_on_the_bar_after_the_newest() {
    assert_eq!(window(0.0, 4.0), (4.0 - VIEW_BARS * 4.0, 4.0));
    assert_eq!(window(9.5, 4.0), (12.0 - VIEW_BARS * 4.0, 12.0));
    assert_eq!(window(12.0, 4.0), (12.0 - VIEW_BARS * 4.0, 12.0));
}

#[test]
fn chords_are_kept_as_a_take_keeps_them_and_a_loop_makes_a_part() {
    let mut m = Chords::default();
    // V chosen at beat 1, in at the bar (4); I chosen at 6, then IV instead, in at 8.
    m.chord(1.0, 4.0, 0.0, sound(Some(4), 0), sound(None, 0));
    m.chord(6.0, 8.0, 0.0, sound(Some(0), 0), sound(Some(4), 0));
    m.chord(7.0, 8.0, 0.0, sound(Some(3), 0), sound(Some(4), 0));
    let got: Vec<(f64, Option<usize>)> = m.ring.iter().map(|s| (s.at, s.v.pick.as_ref().map(|p| p.degree))).collect();
    assert_eq!(got, vec![(1.0, None), (4.0, Some(4)), (8.0, Some(3))]);
    // To A minor at 10: IV goes on in it.
    m.key(10.0, 0.0, 9, "minor");
    assert_eq!(m.ring.last().map(|s| (s.at, s.v.root, s.v.mode.clone())), Some((10.0, 9, "minor".to_string())));
    // The loop 4 … 12: V from 0, IV from 4, the modulation from 6.
    let part = m.part(Region { from: 4.0, to: 12.0, unit: 4.0 });
    let got: Vec<(f64, Option<usize>, u8)> = part.iter().map(|s| (s.at, s.sound.pick.as_ref().map(|p| p.degree), s.sound.root)).collect();
    assert_eq!(got, vec![(0.0, Some(4), 0), (4.0, Some(3), 0), (6.0, Some(3), 9)]);
    // A loop inside one chord: that chord.
    let part = m.part(Region { from: 5.0, to: 7.0, unit: 1.0 });
    assert_eq!(part.len(), 1);
    assert_eq!(part[0].sound.pick.as_ref().map(|p| p.degree), Some(4));
    assert!(Chords::default().part(Region { from: 0.0, to: 4.0, unit: 4.0 }).is_empty(), "nothing kept: nothing");
}

#[test]
fn switching_a_category_off_forgets_it_and_the_memory_expires() {
    let mut m = EventMemory::default();
    m.chords.chord(0.0, 0.0, 0.0, sound(Some(0), 0), sound(None, 0));
    assert!(!m.is_empty());
    assert!(m.expire(MEMORY_SECS * 2.0));
    assert!(m.is_empty());
    m.chords.chord(0.0, 0.0, 0.0, sound(Some(0), 0), sound(None, 0));
    m.set_on(Cat::Chords, false);
    assert!(m.is_empty() && !m.is_on(Cat::Chords));
}

#[test]
fn notes_close_on_their_key_hold_their_cap_and_a_loop_takes_those_struck_in_it() {
    let n = |pitch: u8, port: u8| Note { pitch, vel: 100, ch: 0, port, len: None, song: Some(8.0), knock: None };
    let mut m = Notes::default();
    m.on(0.0, 0.0, n(60, 1));
    m.on(1.0, 0.0, n(60, 2));
    assert!(m.off(2.0, 1, 0, 60), "port 1's");
    assert!(!m.off(2.0, 1, 0, 61));
    let lens: Vec<Option<f64>> = m.ring.iter().map(|s| s.v.len).collect();
    assert_eq!(lens, vec![Some(2.0), None]);
    // A key struck again while held: the first ends there.
    m.on(3.0, 0.0, n(60, 2));
    assert_eq!(m.ring.iter().nth(1).and_then(|s| s.v.len), Some(2.0));
    let r = Region { from: 1.0, to: 3.0, unit: 1.0 };
    let got = m.in_loop(r, 0.25, 5.0, |_| true);
    assert_eq!(got, vec![(0.0, 2.0, 60, 100)], "struck at 1 (the one at 0 is before, at 3 after)");
    assert_eq!(m.song_at(r, 0.25), Some(8.0));
    for i in 0..NOTES_CAP + 5 {
        m.on(10.0 + i as f64, 0.0, n((i % 100) as u8, 3));
    }
    assert_eq!(m.ring.len(), NOTES_CAP, "the cap holds");
}

#[test]
fn curves_are_thinned_and_their_caps_hold() {
    let p = |v: f32| CurvePoint { v, song: None };
    let mut c: Curves<u32> = Curves::default();
    // Closer than the epsilon: the last takes its place.
    c.push(&1, 0.0, 0.0, p(0.1));
    c.push(&1, BEAT_EPS / 2.0, 0.0, p(0.2));
    assert_eq!(c.total(), 1);
    // A flat stretch is two points.
    for i in 1..100 {
        c.push(&1, f64::from(i), 0.0, p(0.5));
    }
    assert_eq!(c.total(), 3, "{:?}", c.curves[0].ring.iter().map(|s| (s.at, s.v.v)).collect::<Vec<_>>());
    assert_eq!(c.curves[0].value_at(50.0), Some(0.5));
    for i in 0..(CURVE_CAP + 10) {
        c.push(&2, i as f64, 0.0, p((i % 2) as f32));
    }
    assert_eq!(c.curves[1].ring.len(), CURVE_CAP, "a curve's cap");
    for k in 3..(MAX_CURVES as u32 + 10) {
        c.push(&k, 1e6, 0.0, p(0.0));
    }
    assert_eq!(c.curves.len(), MAX_CURVES, "the curves' cap");
    for k in 0..10u32 {
        for i in 0..CURVE_CAP {
            c.push(&(1000 + k), 2e6 + i as f64, 0.0, p((i % 2) as f32));
        }
    }
    assert!(c.total() <= CURVES_TOTAL, "the total cap: {}", c.total());
    assert!(c.expire(MEMORY_SECS + 1.0) && c.curves.is_empty(), "all too old");
}
