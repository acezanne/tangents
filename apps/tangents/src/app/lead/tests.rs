use super::*;
use crate::app::Tangents;
use crate::app::gallery::GalleryMsg;
use crate::app::slide::{DURATION, ROOM_GLIDE, Slide, Toward};
use std::time::Instant;

fn dist(a: Point, b: Point) -> f32 {
    a.distance(b)
}

const ENDS: Ends = Ends { w: 1440.0, from: Point { x: 1180.0, y: 210.0 }, dot: Point { x: 34.0, y: 46.0 } };

#[test]
fn the_handle_goes_out_to_the_edge_then_rides_its_screen_to_the_dot() {
    // In the word at first, at the right edge at its dot's height once the lead is over.
    assert!(dist(handle_pos(Side::Right, ENDS, 0.0, 1440.0), ENDS.from) < 1e-3);
    let at_edge = handle_pos(Side::Right, ENDS, 1.0, 1440.0);
    assert!((at_edge.x - (1440.0 - EDGE_IN)).abs() < 1e-3 && (at_edge.y - 46.0).abs() < 1e-3);
    // On the way: always nearer the edge, no jumps.
    let path: Vec<Point> = (0..=100).map(|k| handle_pos(Side::Right, ENDS, k as f32 / 100.0, 1440.0)).collect();
    assert!(path.windows(2).all(|w| w[1].x >= w[0].x - 1e-3 && dist(w[0], w[1]) < 30.0), "smooth, toward the edge");
    // Riding: it waits at the edge until the screen comes by, then goes with it to the dot.
    let ride: Vec<Point> = (0..=100).map(|k| handle_pos(Side::Right, ENDS, 1.0, 1440.0 * (1.0 - k as f32 / 100.0))).collect();
    assert!(dist(ride[0], at_edge) < 1e-3 && dist(ride[100], ENDS.dot) < 1e-3);
    assert!(ride.windows(2).all(|w| w[1].x <= w[0].x && dist(w[0], w[1]) <= 14.5));
    // The room's: the mirror (the room's left edge from -w to 0, its dot at the top right).
    let room = Ends { from: Point::new(260.0, 200.0), dot: Point::new(1406.0, 45.0), ..ENDS };
    assert!((handle_pos(Side::Left, room, 1.0, -1440.0).x - EDGE_IN).abs() < 1e-3);
    assert!(dist(handle_pos(Side::Left, room, 1.0, 0.0), room.dot) < 1e-3);
}

#[test]
fn the_bend_puts_the_handle_where_the_lead_has_it_and_nowhere_else() {
    let mark = Rectangle { x: 300.0, y: 30.0, width: 840.0, height: 240.0 };
    let mut pre = Bend::default();
    // A bend of the user's, on the other handle.
    wordmark::bend_to(&mut pre, 2, (600.0, 420.0));
    for (side, wx) in [(Side::Right, -1440.0), (Side::Left, 1440.0), (Side::Right, -300.0)] {
        let at = Point::new(500.0, 40.0);
        let b = bend_for(&pre, side.handle(), mark, wx, at);
        let got = wordmark::window_of(Rectangle { x: mark.x + wx, ..mark }, wordmark::handle_at(&b, side.handle()));
        assert!(dist(got, at) < 0.05, "{side:?}: {got:?}");
    }
    // At its own place: the bend as it was.
    let home = wordmark::window_of(mark, wordmark::handle_at(&pre, RIGHT_HANDLE));
    let b = bend_for(&pre, RIGHT_HANDLE, mark, 0.0, home);
    assert!(b.iter().zip(pre.iter()).all(|(a, b)| (a.0 - b.0).abs() < 1e-2 && (a.1 - b.1).abs() < 1e-2));
}

/// An app on the welcome screen with its word laid out (as a frame would), the right handle
/// dragged by the user.
fn welcome() -> Tangents {
    let mut a = Tangents::boot_welcome(None);
    a.view.window_w = 1440.0;
    a.view.window_h = 900.0;
    a.gallery.mark.drawn.set(Rectangle { x: 340.0, y: 28.0, width: 760.0, height: 230.0 });
    let h = wordmark::handle_rest(RIGHT_HANDLE);
    let _ = a.update(Message::Gallery(GalleryMsg::Bend(wordmark::Moved { handle: RIGHT_HANDLE, to: (h.0 + 30.0, h.1 + 60.0) })));
    a.dots.editor.set(Some(Point::new(34.0, 46.0)));
    a.dots.room.set(Some(Point::new(1406.0, 45.0)));
    a
}

/// Where the handle is at progress `p` of `a`'s slide (held there).
fn at(a: &mut Tangents, toward: Toward, p: f32) -> Point {
    a.freeze_slide(toward, p);
    let u = a.lead_under(1440.0).expect("a lead");
    let view = LeadView { under: Some(u), pre: a.gallery.mark.bend, mark: &a.gallery.mark.drawn, phase: 0.0, window: Size::new(1440.0, 900.0), dots: &a.dots };
    handle_pos(u.side, view.ends(u.side), u.lead, u.screen_x)
}

#[test]
fn opening_a_project_the_right_handle_leads_and_lands_top_left_and_going_back_it_goes_home() {
    let mut a = welcome();
    let from = wordmark::window_of(a.gallery.mark.drawn.get(), wordmark::handle_at(&a.gallery.mark.bend, RIGHT_HANDLE));
    // A pure function of progress: the same place each time it is asked.
    for p in [0.0, 0.1, 0.3, 0.5, 0.8, 1.0] {
        assert_eq!(at(&mut a, Toward::Main, p), at(&mut a, Toward::Main, p));
    }
    assert!(dist(at(&mut a, Toward::Main, 0.0), from) < 0.05, "from where the user left it");
    let lead_end = LEAD.as_secs_f32() / (LEAD + DURATION).as_secs_f32();
    let edge = at(&mut a, Toward::Main, lead_end);
    assert!(edge.x > 1400.0 && edge.y < 60.0, "first to the right edge, at the top: {edge:?}");
    let done = at(&mut a, Toward::Main, 1.0);
    assert!(dist(done, Point::new(34.0, 46.0)) < 1e-3, "the dot at the top left: {done:?}");
    // Back: the reverse, ending exactly where it was before (the user's bend kept).
    assert!(dist(at(&mut a, Toward::Welcome, 0.0), done) < 1e-3);
    assert!(dist(at(&mut a, Toward::Welcome, 1.0), from) < 0.05);
    let mid = at(&mut a, Toward::Welcome, 0.5);
    assert!(mid.y < 60.0, "the screen carries the dot along the top first: {mid:?}");
}

#[test]
fn the_piano_room_takes_the_left_handle_to_the_top_right() {
    let mut a = welcome();
    let from = wordmark::window_of(a.gallery.mark.drawn.get(), wordmark::handle_at(&a.gallery.mark.bend, LEFT_HANDLE));
    assert!(dist(at(&mut a, Toward::Room, 0.0), from) < 0.05);
    let done = at(&mut a, Toward::Room, 1.0);
    assert!(dist(done, Point::new(1406.0, 45.0)) < 1e-3, "the dot at the top right: {done:?}");
    assert!(dist(at(&mut a, Toward::RoomBack, 1.0), from) < 0.05, "and home again");
}

#[test]
fn a_slide_turned_round_part_way_carries_on_from_where_it_is() {
    let t0 = Instant::now();
    for toward in [Toward::Main, Toward::Welcome, Toward::Room, Toward::RoomBack] {
        let s = Slide::new(toward, t0);
        for k in 1..10 {
            let now = t0 + s.total().mul_f32(k as f32 / 10.0);
            let p = s.progress(now);
            let back = s.turned(now).expect("turns");
            assert_eq!(back.toward, toward.reverse().unwrap());
            let (a, b) = (s.phase(p), back.phase(back.progress(now)));
            assert!((a.lead - b.lead).abs() < 1e-3, "{toward:?} at {k}: the handle where it was {a:?} {b:?}");
            assert!((a.e - (1.0 - b.e)).abs() < 2e-3, "{toward:?} at {k}: the screens where they were {a:?} {b:?}");
        }
    }
}

#[test]
fn the_dot_goes_back_to_welcome_and_the_room_to_editor_hand_over_needs_no_lead() {
    let mut a = welcome();
    let _ = a.update(Message::Gallery(GalleryMsg::New));
    a.finish_slide();
    assert!(a.gallery.welcome.is_none());
    // The dot's press: home, the reverse lead under way.
    let _ = a.update(Message::Gallery(GalleryMsg::Home));
    assert_eq!(a.slide.map(|s| s.toward), Some(Toward::Welcome));
    assert!(a.lead_away(), "the word's line is the lead's meanwhile");
    // From the room to the editor each screen carries its own dot: no lead, both drawn.
    let s = Slide::new(Toward::RoomMain, Instant::now());
    assert!(s.lead.is_zero() && s.toward.side().is_none());
    a.slide = Some(s);
    assert!(a.lead_under(1440.0).is_none() && !a.lead_away());
    // The room's slides are twice the project's.
    assert_eq!(Slide::new(Toward::Room, Instant::now()).glide, ROOM_GLIDE);
    assert_eq!(ROOM_GLIDE, DURATION * 2);
}
