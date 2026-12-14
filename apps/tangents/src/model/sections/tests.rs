use super::*;
use crate::model::chords::Kind;

fn chord(degree: usize) -> Sounding {
    Sounding { pick: Some(Pick { degree, kind: Kind::Triad, mode: None, abs: None }), root: 0, mode: "major".into() }
}

fn off() -> Sounding {
    Sounding { pick: None, root: 0, mode: "major".into() }
}

fn step(at: f64, sound: Sounding) -> Step {
    Step { at, sound }
}

/// A capture of 4/4 bars from capture beat 0 on song beat `origin`, `end` beats long.
fn cap(origin: f64, end: f64) -> Capture {
    let mut c = Capture::new(1, [0.0; 2], origin, true, 16.0, 4.0, 1.0);
    c.push(0.0, [0.0; 2]);
    c.push(end, [0.0; 2]);
    c
}

#[test]
fn names_run_a_to_z_then_two_letters_and_take_the_first_free() {
    assert_eq!(letters(0), "A");
    assert_eq!(letters(25), "Z");
    assert_eq!(letters(26), "AA");
    assert_eq!(letters(27), "AB");
    assert_eq!(letters(51), "AZ");
    assert_eq!(letters(52), "BA");
    assert_eq!(next_name(&[]), "A");
    assert_eq!(next_name(&["A", "C"]), "B");
    let all: Vec<String> = (0..26).map(letters).collect();
    let names: Vec<&str> = all.iter().map(String::as_str).collect();
    assert_eq!(next_name(&names), "AA");
    assert_eq!(clean_name("  verse  "), Some("verse".into()));
    assert_eq!(clean_name("chorus two"), Some("chorus".into()));
    assert_eq!(clean_name("   "), None);
}

#[test]
fn a_take_inside_a_pick_starts_with_what_sounded_there_and_drops_repeats() {
    // Off, then I at 2, V at 6, V again (a key change that changed nothing) at 8, IV at 10.
    let take = vec![step(0.0, off()), step(2.0, chord(0)), step(6.0, chord(4)), step(8.0, chord(4)), step(10.0, chord(3))];
    let s = from_take(&take, Region { from: 4.0, to: 12.0, unit: 4.0 });
    assert_eq!(s, vec![step(0.0, chord(0)), step(2.0, chord(4)), step(6.0, chord(3))]);
    // A change right on the pick's start is its first step.
    let s = from_take(&take, Region { from: 2.0, to: 6.0, unit: 1.0 });
    assert_eq!(s, vec![step(0.0, chord(0))]);
    // A modulation is a change of its own.
    let mut d = chord(4);
    d.root = 2;
    let take = vec![step(0.0, chord(4)), step(4.0, d.clone())];
    assert_eq!(from_take(&take, Region { from: 0.0, to: 8.0, unit: 4.0 }), vec![step(0.0, chord(4)), step(4.0, d)]);
}

#[test]
fn the_default_pick_is_whole_bars_from_the_first_chord_to_the_nearest_bar_line() {
    // Begun half a bar in (song beat 2): bar lines at capture beats 2, 6, 10 …
    let c = cap(2.0, 13.5);
    // The first chord came in on the bar line at 2: bars 2 … 14 (13.5 is nearer 14).
    assert_eq!(default_pick(&c, Some(2.0)), Region { from: 2.0, to: 14.0, unit: 4.0 });
    // Stopped a little past a bar line: that bar line.
    let c = cap(2.0, 10.4);
    assert_eq!(default_pick(&c, Some(2.0)), Region { from: 2.0, to: 10.0, unit: 4.0 });
    // A chord coming in a hair late still starts its bar; at least a bar.
    let c = cap(0.0, 1.0);
    assert_eq!(default_pick(&c, Some(0.1)), Region { from: 0.0, to: 4.0, unit: 4.0 });
    // Stopped: no first chord on a bar line: the bar the take began in.
    let c = cap(0.0, 8.2);
    assert_eq!(default_pick(&c, None), Region { from: 0.0, to: 8.0, unit: 4.0 });
}

#[test]
fn a_run_loops_on_its_own_length_from_its_anchor() {
    let s = Section { id: 1, name: "A".into(), beats: 8.0, steps: vec![step(0.0, chord(0)), step(4.0, chord(4))] };
    // Anchored at song beat 12 (counted straight on).
    let r = Run::of(&s, 12.0);
    assert_eq!(r.at(12.0), Some(&chord(0)));
    assert_eq!(r.at(16.0), Some(&chord(4)));
    assert_eq!(r.at(19.9), Some(&chord(4)));
    assert_eq!(r.at(20.0), Some(&chord(0)), "the next cycle");
    assert_eq!(r.at(11.0), Some(&chord(4)), "before the anchor: the cycle before");
    assert!((r.next_change(13.0) - 16.0).abs() < 1e-9);
    assert!((r.next_change(16.0) - 20.0).abs() < 1e-9, "the cycle's end");
    let seg: Vec<(f64, f64)> = s.segments().iter().map(|g| (g.0, g.1)).collect();
    assert_eq!(seg, vec![(0.0, 4.0), (4.0, 8.0)]);
}

#[test]
fn a_section_is_saved_and_read_back() {
    let mut d = chord(1);
    d.mode = "dorian".into();
    let s = Section { id: 3, name: "B".into(), beats: 16.0, steps: vec![step(0.0, off()), step(4.0, d)] };
    let text = serde_json::to_string(&s).unwrap();
    assert!(!text.contains("\"pick\":null"), "off is left out: {text}");
    let back: Section = serde_json::from_str(&text).unwrap();
    assert_eq!(back, s);
}

#[test]
fn the_row_fits_its_room_on_one_line() {
    // Room to spare: as wide as they like.
    let f = fit(1200.0, 8, 3, 40.0);
    assert_eq!((f.chord, f.part, f.label), (CHORD_W, PART_W, Label::Full));
    // 960 × 640's canvas (about 470 points) with 7 chords, off and 8 parts: scaled down, still
    // one row within the room.
    let f = fit(470.0, 8, 8, 40.0);
    assert!(f.chord < CHORD_W && f.part < PART_W);
    assert!(f.width(8, 8, 40.0) <= 470.0 + 0.5, "{f:?} is {}", f.width(8, 8, 40.0));
    assert_ne!(f.label, Label::Full);
    // Narrower still: the labels go, the blocks keep their least.
    let f = fit(200.0, 8, 8, 40.0);
    assert_eq!((f.chord, f.part, f.label), (CHORD_MIN, PART_MIN, Label::None));
}

#[test]
fn a_mixdown_of_a_part_plays_loops_until_both_end_together_within_the_cap() {
    // A 3-bar part over a 4-bar arrangement: 12 bars, three loops, four cycles.
    assert_eq!(mixdown_loops(12.0, 16.0, 4.0), (3, true));
    // As long as the arrangement, or a whole number of it: one loop.
    assert_eq!(mixdown_loops(16.0, 16.0, 4.0), (1, true));
    assert_eq!(mixdown_loops(4.0, 16.0, 4.0), (1, true));
    // Longer than it, a multiple: as many loops as the part is long.
    assert_eq!(mixdown_loops(32.0, 8.0, 4.0), (4, true));
    // 5 bars over 16: the least common multiple, 80 bars, is past the cap (64): the fewest
    // loops holding a whole cycle, one; the part does not end with the file.
    assert_eq!(mixdown_loops(20.0, 64.0, 4.0), (1, false));
    // 7 bars over 9: 63 bars, just within.
    assert_eq!(mixdown_loops(28.0, 36.0, 4.0), (7, true));
    // 9 over 8: 72 bars, past it: two loops hold the 9 bars.
    assert_eq!(mixdown_loops(36.0, 32.0, 4.0), (2, false));
    // A part of a few beats (a pick freed from the bars): on the tick grid.
    assert_eq!(mixdown_loops(6.0, 16.0, 4.0), (3, true));
    // An arrangement longer than the cap: one loop still.
    assert_eq!(mixdown_loops(8.0, 320.0, 4.0), (1, true));
}

#[test]
fn a_parts_changes_over_a_mixdown_are_each_step_once_cycle_after_cycle() {
    let s = Section { id: 1, name: "A".into(), beats: 8.0, steps: vec![step(0.0, chord(0)), step(4.0, chord(4)), step(6.0, chord(4))] };
    let run = Run::of(&s, 0.0);
    let c = changes(&run, 24.0);
    let degrees: Vec<(f64, usize)> = c.iter().map(|(b, s)| (*b, s.pick.as_ref().map_or(99, |p| p.degree))).collect();
    // The same chord twice in a row is one; every cycle starts over with I.
    assert_eq!(degrees, vec![(0.0, 0), (4.0, 4), (8.0, 0), (12.0, 4), (16.0, 0), (20.0, 4)]);
    // A one-step part: one sounding, held.
    let one = Section { id: 2, name: "B".into(), beats: 4.0, steps: vec![step(0.0, chord(3))] };
    assert_eq!(changes(&Run::of(&one, 0.0), 32.0).len(), 1);
}
