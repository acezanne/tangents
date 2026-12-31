use super::*;

fn ev(at: i64, status: u8, data1: u8, data2: u8) -> MidiTakeEvent {
    MidiTakeEvent { at, device: 0, status, data1, data2 }
}

fn wrap(at: i64) -> MidiTakeEvent {
    MidiTakeEvent { at, device: 0, status: MidiTakeEvent::WRAP, data1: 0, data2: 0 }
}

fn n(start: i64, pitch: u8) -> (NoteKey, u8) {
    (NoteKey { pitch, start, length: 10 }, 100)
}

/// A capture of 4/4 bars (a quarter-note beat) from capture beat 0 on song beat `origin`,
/// `end` beats long.
fn cap(origin: f64, end: f64) -> Capture {
    let mut c = Capture::new(1, [0.0; 2], origin, true, 16.0, 4.0, 1.0);
    c.push(0.0, [0.0; 2]);
    c.push(end, [0.0; 2]);
    c
}

#[test]
fn played_notes_run_straight_on_through_the_loop_going_round() {
    // A loop 1000 samples round: a key struck at 900, the loop wraps, let go at 100 (1100 on).
    let e = [ev(900, 0x90, 60, 90), wrap(0), ev(100, 0x80, 60, 0), ev(200, 0x90, 62, 80), ev(300, 0x90, 62, 0), ev(400, 0x90, 64, 70)];
    let p = played(&e, 1000, 1500);
    assert_eq!(
        p,
        vec![
            Played { start: 900, end: 1100, pitch: 60, velocity: 90 },
            Played { start: 1200, end: 1300, pitch: 62, velocity: 80 },
            Played { start: 1400, end: 1500, pitch: 64, velocity: 70 },
        ],
        "a key still down lasts until now"
    );
    let lost = [ev(0, 0x90, 60, 90), MidiTakeEvent { at: 50, device: u8::MAX, status: MidiTakeEvent::LOST, data1: 0, data2: 0 }];
    assert_eq!(played(&lost, 1000, 900)[0].end, 50, "lost input ends what it held");
}

#[test]
fn the_default_pick_is_the_whole_bars_played() {
    // Begun on song beat 2 (mid-bar), 13 beats long: notes from capture beat 2.9 (a hair before
    // the bar line at 2) to 9.5.
    let c = cap(2.0, 13.0);
    let r = default_pick(&c, Some(&[(1.9, 2.5), (5.0, 6.0), (9.5, 12.0)])).unwrap();
    assert_eq!((r.from, r.to, r.unit), (2.0, 10.0, 4.0), "the bar of the first (struck early) to the end of the last's");
    // Audio: the first bar line on to the last.
    let r = default_pick(&c, None).unwrap();
    assert_eq!((r.from, r.to), (2.0, 10.0));
    // Under a bar: whole beats; under a beat: nothing.
    let r = default_pick(&cap(2.0, 2.5 + 3.0), None).unwrap();
    assert_eq!((r.from, r.to, r.unit), (0.0, 5.0, 1.0));
    assert_eq!(default_pick(&cap(0.5, 0.4), None), None);
    // No notes played: as audio.
    assert_eq!(default_pick(&c, Some(&[])).map(|r| r.from), Some(2.0));
}

#[test]
fn a_selection_kept_as_a_part_sounds_where_it_was_played() {
    // Two bars (2 x 1920 ticks) from song tick 3840 + 960: a note on its start, one a hair early
    // (it belongs to the end of the loop), one past it (not in it).
    let (s0, l) = (4800, 3840);
    let all = [n(s0, 60), n(s0 - 5, 61), n(s0 + 1000, 62), n(s0 + l + 5, 63)];
    let sel = in_selection(&all, s0, l, 120);
    assert_eq!(sel.len(), 3);
    let p = replaced(&sel, s0, l, 2 * l);
    assert_eq!((p.len, p.anchor), (l, s0 % l));
    let starts: Vec<(i64, u8)> = p.notes.iter().map(|(k, _)| (k.start, k.pitch)).collect();
    assert_eq!(starts, vec![(0, 60), (1000, 62), (l - 5, 61)]);
    assert_eq!(p.notes[2].0.length, 5, "cut at the loop's end");
}

#[test]
fn a_longer_overdub_repeats_the_part_to_its_length_then_merges() {
    // A one-bar part (1920) from song tick 0, a note on its beat 2; a two-bar overdub from
    // song tick 1920 (bar 2), a note half a bar in.
    let old = [n(480, 60)];
    let p = overdub(&old, 1920, 0, &[n(1920 + 960, 72)], (1920, 3840), 3840, true);
    assert_eq!((p.len, p.anchor), (3840, 1920));
    let starts: Vec<(i64, u8)> = p.notes.iter().map(|(k, _)| (k.start, k.pitch)).collect();
    // The new part's start sounds on bar 2: the old note (on beat 2 of every bar) at 480 and
    // 1920 + 480, the new one at 960.
    assert_eq!(starts, vec![(480, 60), (960, 72), (2400, 60)]);
}

#[test]
fn a_shorter_overdub_repeats_across_the_part_or_merges_once() {
    // A two-bar part from song tick 0; a one-bar overdub on bar 2 with a note on its beat 3.
    let old = [n(0, 60)];
    let new = [n(1920 + 960, 72)];
    let rep = overdub(&old, 3840, 0, &new, (1920, 1920), 3840, true);
    assert_eq!(rep.len, 3840);
    let starts: Vec<(i64, u8)> = rep.notes.iter().map(|(k, _)| (k.start, k.pitch)).collect();
    assert_eq!(starts, vec![(0, 60), (960, 72), (2880, 72)], "once per bar across the part");
    let once = overdub(&old, 3840, 0, &new, (1920, 1920), 3840, false);
    let starts: Vec<(i64, u8)> = once.notes.iter().map(|(k, _)| (k.start, k.pitch)).collect();
    assert_eq!(starts, vec![(0, 60), (2880, 72)], "where it was played");
    // A three-beat overdub on a two-bar part does not divide it: once unless asked.
    assert!(repeat_applies(1440, 3840) && !repeats_by_default(1440, 3840) && repeats_by_default(1920, 3840));
    assert!(!repeat_applies(3840, 3840));
    // A part with a phase of its own (its start on song tick 480): the take lands where heard.
    let shifted = overdub(&[], 3840, 480, &[n(1000, 50)], (960, 960), 3840, false);
    assert_eq!(shifted.notes[0].0.start, 520);
}

/// The owner's project: a 16-bar take (4/4 at 960 ticks a quarter: 3840 a bar) over a 2-bar
/// arrangement, its selection begun 1.5 bars into the song. Anchored there, the top played
/// `(0 - 5760) mod 61440` = bar 14.5 of 16 (the part's tail) and then wrapped to its beginning;
/// now a part longer than the arrangement starts at the top.
#[test]
fn a_part_longer_than_the_arrangement_begins_at_the_top() {
    let (bar, total) = (3840, 2 * 3840);
    let (s0, l) = (5760, 16 * bar);
    let take = [n(s0, 69), n(s0 + 2 * bar, 62)];
    let p = replaced(&take, s0, l, total);
    assert_eq!((p.len, p.anchor), (l, 0));
    assert_eq!(p.notes.iter().map(|(k, _)| k.start).collect::<Vec<_>>(), vec![0, 2 * bar], "the take's beginning is the part's");
    // What plays from the top (clock 0) is the part's tick `(0 - anchor) mod len`.
    let at_top = |anchor: i64| (0 - anchor).rem_euclid(l);
    assert_eq!(at_top(s0.rem_euclid(l)), 55_680, "the old anchor: bar 14.5 of 16");
    assert_eq!(at_top(p.anchor), 0);
    // As long as the arrangement or shorter: where it was played (it repeats on its bars).
    assert_eq!(kept_anchor(s0, total, total), s0 % total);
    assert_eq!(kept_anchor(s0, bar, total), s0 % bar);
    assert_eq!(kept_anchor(s0, total + 1, total), 0);
    // A longer overdub over a one-bar part: the new part begins at the top, the old part's notes
    // where they were against the take (the take began half a bar into the old part).
    let old = [n(0, 50)];
    let o = overdub(&old, bar, 0, &[n(s0, 72)], (s0, l), total, true);
    assert_eq!((o.len, o.anchor), (l, 0));
    let starts: Vec<(i64, u8)> = o.notes.iter().take(3).map(|(k, _)| (k.start, k.pitch)).collect();
    assert_eq!(starts, vec![(0, 72), (bar / 2, 50), (bar + bar / 2, 50)]);
}

#[test]
fn audio_phases_and_short_loops() {
    assert_eq!(audio_phase(5.0, 2.0, 4.0), 1.0, "bar 5 on a 4-bar arrangement is its bar 1, odd in a 2-bar loop");
    assert_eq!(audio_phase(6.0, 8.0, 4.0), 0.0, "longer than the arrangement: from its beginning at the top");
    assert_eq!(audio_phase(1.0, 16.0, 2.0), 0.0, "begun on the arrangement's bar 2: still from its beginning");
    assert_eq!(audio_phase(1.5, 0.5, 4.0), 0.0);
    assert_eq!((audio_repeats(2.0), audio_repeats(0.25), audio_repeats(0.375)), (1, 2, 2));
}

#[test]
fn the_envelope_follows_the_loudest_channel() {
    let a = vec![0.0f32; 400];
    let mut b = vec![0.0f32; 400];
    b[250] = -0.8;
    let e = envelope(&[a, b], -1.0, 100.0, 1);
    assert_eq!(e.len(), 4);
    assert_eq!(e[0].0, -1.0);
    assert_eq!(e[2], (1.0, 0.8));
}

#[test]
fn the_last_complete_cycle_is_the_newest_with_notes_in_it() {
    // An arrangement of two bars; the take begins a bar in and runs 20 beats: rounds at 4, 12, 20.
    let mut c = Capture::new(1, [0.0; 2], 4.0, true, 8.0, 4.0, 1.0);
    c.push(0.0, [0.0; 2]);
    c.push(21.0, [0.0; 2]);
    let lap = Lap { from: 0.0, len: 8.0 };
    assert_eq!(lap.lines(&c), [4.0, 12.0, 20.0]);
    let of = |notes: Option<&[(f64, f64)]>| last_cycle(&c, lap, notes).map(|r| (r.from, r.to));
    assert_eq!(of(None), Some((12.0, 20.0)));
    assert_eq!(of(Some(&[(5.0, 6.0), (20.5, 21.0)])), Some((4.0, 12.0)), "the round begun at 20 is not over");
    assert_eq!(of(Some(&[(11.9, 13.0)])), Some((12.0, 20.0)), "a hair early belongs to it");
    assert_eq!(of(Some(&[(1.0, 2.0)])), None, "played before the first whole round");
    let one = Lap { from: 0.0, len: 4.0 };
    assert!(one.lines(&c).is_empty() && last_cycle(&c, one, None).is_none(), "a bar: whole bars as ever");
}
