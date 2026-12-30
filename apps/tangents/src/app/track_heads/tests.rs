//! The track headers' controls under the pointer (see `track_heads`).

use super::*;
use crate::app::Message;
use crate::look::Look;
use crate::ui::head_buttons::{CELL_ID, DELETE_ID, DUPLICATE_ID, REC_ID};
use iced::advanced::widget::{Id, Operation};
use iced::{Point, Rectangle};

#[test]
fn the_controls_follow_the_pointer_from_where_they_are_and_stay_while_a_popup_is_open() {
    let t0 = Instant::now();
    let mut h = TrackHeads { over: Some(1), ..TrackHeads::default() };
    h.follow(false, t0);
    assert_eq!(h.strength(1, t0), 0.0);
    let part = t0 + FADE_IN / 2;
    let half = h.strength(1, part);
    assert!(half > 0.0 && half < 1.0 && h.fading(part));
    // Off it half way: out from there, the next one in.
    h.over = Some(2);
    h.follow(false, part);
    assert!((h.strength(1, part) - half).abs() < 1e-6 && h.strength(2, part) == 0.0);
    let later = part + FADE_IN + FADE_OUT;
    h.follow(false, later);
    assert!(h.strength(1, later) == 0.0 && h.strength(2, later) == 1.0 && !h.fading(later));
    // A popup open: its track's stay with the pointer elsewhere, and go once it is closed.
    h.over = None;
    h.follow(true, later);
    assert_eq!(h.strength(2, later), 1.0);
    h.follow(false, later);
    assert!(h.fading(later) && h.strength(2, later + FADE_OUT) == 0.0);
}

struct Found(Vec<(&'static str, Rectangle)>);

impl Operation for Found {
    fn traverse(&mut self, operate: &mut dyn FnMut(&mut dyn Operation)) {
        operate(self);
    }
    fn container(&mut self, id: Option<&Id>, bounds: Rectangle) {
        for n in [DELETE_ID, DUPLICATE_ID, REC_ID, CELL_ID] {
            if id == Some(&Id::new(n)) {
                self.0.push((n, bounds));
            }
        }
    }
}

/// The headers' buttons, a header after another (each top to bottom), left to right.
fn headers(l: &mut Look) -> Vec<Vec<(&'static str, Rectangle)>> {
    let mut f = Found(Vec::new());
    l.operate(&mut f);
    let mut lines: Vec<Vec<(&'static str, Rectangle)>> = Vec::new();
    for b in f.0 {
        match lines.iter_mut().find(|l| (l[0].1.center_y() - b.1.center_y()).abs() <= 1.5) {
            Some(l) => l.push(b),
            None => lines.push(vec![b]),
        }
    }
    for l in &mut lines {
        l.sort_by(|a, b| a.1.x.total_cmp(&b.1.x));
    }
    lines.sort_by(|a, b| a[0].1.y.total_cmp(&b[0].1.y));
    lines
}

/// In the window, with an audio, a piano roll and the first drum track: each header ends in
/// delete, duplicate, record, solo, mute (the first drum track cannot go); the pointer over a
/// lane alone shows its header's controls, and nothing in the headers moves for it.
#[test]
fn in_the_window_a_lane_shows_its_headers_controls_and_nothing_moves() {
    let Ok(mut l) = Look::new(Tangents::boot(None)) else {
        eprintln!("no GPU: skipped");
        return;
    };
    l.step("size=1440x900").unwrap();
    let _ = l.app.update(Message::AddRollTrack);
    l.step("msg=rec").unwrap();
    l.step("move=5,5").unwrap();
    let at_rest = headers(&mut l);
    let names: Vec<Vec<&str>> = at_rest.iter().map(|h| h.iter().map(|b| b.0).collect()).collect();
    let all = vec![DELETE_ID, DUPLICATE_ID, REC_ID, CELL_ID, CELL_ID];
    assert_eq!(names, [all.clone(), all.clone(), all[1..].to_vec()]);
    let roll = l.app.studio.roll_tracks()[0].track.0;
    let drums = l.app.studio.base_drums.0;
    assert!(l.app.head_strength(roll) == 0.0 && l.app.head_strength(drums) == 0.0);
    // Just under the piano roll's header; then the drums', folded here.
    for (line, on, off) in [(1, roll, drums), (2, drums, roll)] {
        let head = at_rest[line][0].1;
        l.step(&format!("move={},{}", head.x - 200.0, head.center_y() + 20.0)).unwrap();
        assert_eq!(l.app.heads.over, Some(on));
        assert!(l.app.head_strength(on) == 1.0 && l.app.head_strength(off) == 0.0);
        assert_eq!(headers(&mut l), at_rest, "nothing moves");
    }
    // Off the tracks: at rest again.
    l.step("move=5,5").unwrap();
    assert!(l.app.heads.over.is_none() && l.app.head_strength(drums) == 0.0 && !l.app.heads_fading());
}

/// In the least window, a piano roll's header still has its record, solo and mute whole.
#[test]
fn in_a_narrow_window_record_solo_and_mute_keep_their_room() {
    let Ok(mut l) = Look::new(Tangents::boot(None)) else {
        eprintln!("no GPU: skipped");
        return;
    };
    let _ = l.app.update(Message::AddRollTrack);
    let mut sizes = Vec::new();
    for size in ["size=1440x900", "size=960x640"] {
        l.step(size).unwrap();
        let head = headers(&mut l).swap_remove(0);
        sizes.push(head.iter().filter(|b| [REC_ID, CELL_ID].contains(&b.0)).map(|b| b.1.size()).collect::<Vec<_>>());
    }
    assert!(sizes[0].len() == 3 && sizes[0] == sizes[1], "{sizes:?}");
}

/// A click on a header's duplicate copies that track.
#[test]
fn in_the_window_duplicate_copies_a_piano_roll_track() {
    let Ok(mut l) = Look::new(Tangents::boot(None)) else {
        eprintln!("no GPU: skipped");
        return;
    };
    l.step("size=1440x900").unwrap();
    let _ = l.app.update(Message::AddRollTrack);
    l.settle(&[]);
    let n = l.app.studio.roll_tracks().len();
    let b = headers(&mut l)[0].iter().find(|b| b.0 == DUPLICATE_ID).unwrap().1;
    let c: Point = b.center();
    l.step(&format!("click={},{}", c.x, c.y)).unwrap();
    assert_eq!(l.app.studio.roll_tracks().len(), n + 1);
}
