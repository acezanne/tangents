use super::*;
use crate::app::Tangents;
use crate::app::gallery::GalleryMsg;
use crate::app::slide::{DURATION, ROOM_GLIDE, Slide, Toward};
use crate::ui::wordmark::{HANDLES, RIGHT_HANDLE};
use std::time::Instant;

fn dist(a: Point, b: Point) -> f32 {
    a.distance(b)
}

fn dpt(a: Pt, b: Pt) -> f32 {
    (a.0 - b.0).hypot(a.1 - b.1)
}

const MARK: Rectangle = Rectangle { x: 340.0, y: 28.0, width: 760.0, height: 230.0 };

/// A scene in a 1440 wide window, the word bent by the user: the tail dragged, another handle too.
fn scene(side: Side) -> Scene {
    let mut pre = Bend::default();
    let t = wordmark::handle_rest(TAIL_HANDLE);
    wordmark::bend_to(&mut pre, TAIL_HANDLE, (t.0 + 30.0, t.1 + 50.0));
    wordmark::bend_to(&mut pre, 2, (600.0, 420.0));
    let dot = match side {
        Side::Right => Point::new(34.0, 46.0),
        Side::Left => Point::new(1406.0, 45.0),
    };
    Scene { side, pre, mark: MARK, w: 1440.0, dot }
}

/// The s's height at rest (design units): what the flex is measured against.
fn s_height() -> f32 {
    let ys: Vec<f32> = wordmark::rest()[2].iter().filter(|p| p.0 >= 1080.0).map(|p| p.1).collect();
    ys.iter().copied().fold(f32::MIN, f32::max) - ys.iter().copied().fold(f32::MAX, f32::min)
}

/// How far along the growing stroke from its free end each of its points is (at rest).
fn from_end(side: Side) -> Vec<f32> {
    let (si, last) = side.stroke();
    let mut s = wordmark::rest()[si].clone();
    if last {
        s.reverse();
    }
    let mut d = vec![0.0];
    for w in s.windows(2) {
        d.push(d.last().unwrap() + dpt(w[0], w[1]));
    }
    if last {
        d.reverse();
    }
    d
}

#[test]
fn the_leading_handles_are_the_free_ends_of_strokes() {
    // The project's: the s's tail, the long line's last point; the room's: the crossbar's hook,
    // the first stroke's first point. Neither sits mid-stroke.
    assert_eq!(Side::Right.handle(), TAIL_HANDLE);
    assert_eq!(*wordmark::rest()[2].last().unwrap(), wordmark::handle_rest(TAIL_HANDLE));
    assert_eq!(Side::Left.handle(), LEFT_HANDLE);
    assert_eq!(wordmark::rest()[0][0], wordmark::handle_rest(LEFT_HANDLE));
    // The s's far curl stays a handle, an ordinary one.
    assert!(RIGHT_HANDLE != TAIL_HANDLE && RIGHT_HANDLE < HANDLES.len());
    // At the lead's start the tip is the end where the user left it.
    for side in [Side::Right, Side::Left] {
        let sc = scene(side);
        let end = wordmark::window_of(MARK, wordmark::handle_at(&sc.pre, side.handle()));
        assert!(dist(handle_pos(&sc, 0.0, 1440.0, 0.0), end) < 1e-3, "{side:?}");
    }
}

#[test]
fn the_line_grows_from_the_end_and_the_word_barely_flexes() {
    let limit = 0.06 * s_height();
    for side in [Side::Right, Side::Left] {
        let sc = scene(side);
        let pre = wordmark::bent(&sc.pre);
        let (si, _) = side.stroke();
        let along = from_end(side);
        let mut most: f32 = 0.0;
        for k in 0..=100 {
            let th = thread(&sc, k as f32 / 100.0, 1440.0, 0.0);
            for (j, (a, b)) in th.word.iter().zip(&pre).enumerate() {
                for (n, (p, q)) in a.iter().zip(b).enumerate() {
                    let d = dpt(*p, *q);
                    if j != si {
                        assert_eq!(p, q, "{side:?} {k}: the other strokes as they were");
                    } else {
                        most = most.max(d);
                        assert!(d <= limit, "{side:?} {k}: bounded: {d} > {limit}");
                        // Only near the end: far along the stroke the word is its own.
                        if along[n] > 6.0 * FLEX_REACH {
                            assert!(d < 0.05, "{side:?} {k}: point {n} ({} along) moved {d}", along[n]);
                        }
                    }
                }
            }
        }
        assert!(most > 0.5 * FLEX && most <= FLEX + 1e-3, "{side:?}: a little flex: {most}");
        // At the edge (and riding) the word is unflexed.
        assert_eq!(thread(&sc, 1.0, 900.0, -300.0).word, pre);
    }
    // It settles with a slight follow-through: a small swing the other way before the edge.
    let ks: Vec<f32> = (0..=100).map(|i| flex_at(i as f32 / 100.0)).collect();
    let lo = ks.iter().copied().fold(0.0, f32::min);
    assert!(lo < -0.05 && lo > -0.3, "{lo}");
    assert!(ks.iter().all(|k| k.abs() <= 1.0) && ks[0] == 0.0 && ks[100].abs() < 1e-6);
}

#[test]
fn the_grown_line_carries_the_stroke_on_in_place_and_direction() {
    for side in [Side::Right, Side::Left] {
        let sc = scene(side);
        let (si, last) = side.stroke();
        for (k, sx, wx) in [(0.15, 1440.0, 0.0), (0.5, 1440.0, 0.0), (0.9, 1440.0, 0.0), (1.0, 700.0, -500.0), (1.0, 0.0, -1440.0)] {
            let (sx, wx) = if side == Side::Left { (-sx, -wx) } else { (sx, wx) };
            let th = thread(&sc, k, sx, wx);
            let mark = Rectangle { x: MARK.x + wx, ..MARK };
            let s = &th.word[si];
            let (end, before) = if last { (s[s.len() - 1], s[s.len() - 2]) } else { (s[0], s[1]) };
            let (end, before) = (wordmark::window_of(mark, end), wordmark::window_of(mark, before));
            assert!(dist(th.grown[0], end) < 1e-3, "{side:?} {k}: from the end");
            let a = unit(end - before);
            let g = &th.grown;
            let b = unit(g[1] - g[0]);
            assert!(a.x * b.x + a.y * b.y > 0.995, "{side:?} {k}: along the stroke's own direction: {a:?} {b:?}");
            // Smooth all the way: no kinks, no bend tighter than a 10 px radius.
            for w in g.windows(3) {
                let (l0, l1) = (dist(w[0], w[1]), dist(w[1], w[2]));
                if l0 > 0.5 && l1 > 0.5 {
                    let (p, q) = (unit(w[1] - w[0]), unit(w[2] - w[1]));
                    let turn = (p.x * q.x + p.y * q.y).clamp(-1.0, 1.0).acos();
                    assert!(turn / ((l0 + l1) / 2.0) < 0.1, "{side:?} {k}: smooth ({turn} over {l0} {l1})");
                }
            }
            assert_eq!(*g.last().unwrap(), th.tip);
        }
    }
}

#[test]
fn the_tip_goes_out_to_the_edge_then_rides_its_screen_to_the_dot() {
    let sc = scene(Side::Right);
    let at_edge = handle_pos(&sc, 1.0, 1440.0, 0.0);
    assert!(dist(at_edge, Point::new(1440.0 - EDGE_IN, 46.0)) < 1e-3, "{at_edge:?}");
    // On the way: no jumps, out toward the edge.
    let path: Vec<Point> = (0..=100).map(|k| handle_pos(&sc, k as f32 / 100.0, 1440.0, 0.0)).collect();
    assert!(path.windows(2).all(|w| dist(w[0], w[1]) < 20.0), "smooth");
    assert!(path[50].x > path[0].x && path[100].x > path[50].x);
    // Riding: it waits at the edge until the screen comes by, then goes with it to the dot.
    let ride: Vec<Point> = (0..=100).map(|k| handle_pos(&sc, 1.0, 1440.0 * (1.0 - k as f32 / 100.0), -1440.0 * k as f32 / 100.0)).collect();
    assert!(dist(ride[0], at_edge) < 1e-3 && dist(ride[100], sc.dot) < 1e-3);
    assert!(ride.windows(2).all(|w| w[1].x <= w[0].x && dist(w[0], w[1]) <= 14.5));
    // The room's: the mirror.
    let room = scene(Side::Left);
    assert!((handle_pos(&room, 1.0, -1440.0, 0.0).x - EDGE_IN).abs() < 1e-3);
    assert!(dist(handle_pos(&room, 1.0, 0.0, 1440.0), room.dot) < 1e-3);
    // A pure function: the same each time it is asked.
    for k in [0.0, 0.2, 0.6, 1.0] {
        assert_eq!(thread(&sc, k, 300.0, -1000.0), thread(&sc, k, 300.0, -1000.0));
    }
}

#[test]
fn one_line_leaves_the_resting_dot() {
    for side in [Side::Right, Side::Left] {
        let sc = scene(side);
        let wx = side.welcome_x(1440.0);
        let th = thread(&sc, 1.0, 0.0, wx);
        assert!(dist(th.tip, sc.dot) < 1e-3);
        // Near the dot only the grown line's last stretch: one strand, no loop coming back.
        let near: Vec<usize> = (0..th.grown.len()).filter(|i| dist(th.grown[*i], sc.dot) < 3.0 * DOT_D).collect();
        assert!(!near.is_empty() && near.windows(2).all(|w| w[1] == w[0] + 1) && *near.last().unwrap() == th.grown.len() - 1, "{side:?}: {near:?}");
        let mark = Rectangle { x: MARK.x + wx, ..MARK };
        assert!(th.word.iter().flatten().all(|p| dist(wordmark::window_of(mark, *p), sc.dot) > 3.0 * DOT_D), "{side:?}: the word is off screen");
        // It leaves level, toward the screen it came from.
        let n = th.grown.len();
        let d = unit(th.grown[n - 1] - th.grown[n - 2]);
        assert!(d.y.abs() < 0.1 && (d.x > 0.0) == (side == Side::Right), "{side:?}: {d:?}");
    }
}

/// An app on the welcome screen with its word laid out (as a frame would), the tail dragged
/// by the user.
fn welcome() -> Tangents {
    let mut a = Tangents::boot_welcome(None);
    a.view.window_w = 1440.0;
    a.view.window_h = 900.0;
    a.gallery.mark.drawn.set(MARK);
    let h = wordmark::handle_rest(TAIL_HANDLE);
    let _ = a.update(Message::Gallery(GalleryMsg::Bend(wordmark::Moved { handle: TAIL_HANDLE, to: (h.0 + 30.0, h.1 + 60.0) })));
    a.dots.editor.set(Some(Point::new(34.0, 46.0)));
    a.dots.room.set(Some(Point::new(1406.0, 45.0)));
    a
}

/// The lead at progress `p` of `a`'s slide (held there).
fn at(a: &mut Tangents, toward: Toward, p: f32) -> Thread {
    a.freeze_slide(toward, p);
    let u = a.lead_under(1440.0).expect("a lead");
    let view = LeadView { under: Some(u), pre: a.gallery.mark.bend, mark: &a.gallery.mark.drawn, phase: 0.0, window: Size::new(1440.0, 900.0), dots: &a.dots };
    thread(&view.scene(u.side), u.lead, u.screen_x, u.welcome_x)
}

#[test]
fn opening_a_project_the_tail_leads_and_lands_top_left_and_going_back_it_goes_home() {
    let mut a = welcome();
    let from = wordmark::window_of(MARK, wordmark::handle_at(&a.gallery.mark.bend, TAIL_HANDLE));
    let word = wordmark::bent(&a.gallery.mark.bend);
    for p in [0.0, 0.1, 0.3, 0.5, 0.8, 1.0] {
        assert_eq!(at(&mut a, Toward::Main, p), at(&mut a, Toward::Main, p), "pure");
    }
    let start = at(&mut a, Toward::Main, 0.0);
    assert!(dist(start.tip, from) < 0.05 && start.grown.len() == 1, "from where the user left it, nothing grown yet");
    let lead_end = LEAD.as_secs_f32() / (LEAD + DURATION).as_secs_f32();
    let edge = at(&mut a, Toward::Main, lead_end);
    assert!(edge.tip.x > 1400.0 && edge.tip.y < 60.0, "first to the right edge, at the top: {:?}", edge.tip);
    assert_eq!(edge.word, word, "the word intact");
    let done = at(&mut a, Toward::Main, 1.0);
    assert!(dist(done.tip, Point::new(34.0, 46.0)) < 1e-3, "the dot at the top left: {:?}", done.tip);
    // Back: the reverse, ending exactly where it was before (the user's tail kept).
    assert_eq!(at(&mut a, Toward::Welcome, 0.0), done);
    let home = at(&mut a, Toward::Welcome, 1.0);
    assert_eq!(home.word, word);
    assert!(dist(home.tip, from) < 1e-3 && home.grown.len() == 1, "drawn back into the tail");
    assert_eq!(home, start);
    let mid = at(&mut a, Toward::Welcome, 0.5);
    assert!(mid.tip.y < 60.0, "the screen carries the dot along the top first: {:?}", mid.tip);
}

#[test]
fn the_piano_room_takes_the_hook_to_the_top_right() {
    let mut a = welcome();
    let from = wordmark::window_of(MARK, wordmark::handle_at(&a.gallery.mark.bend, LEFT_HANDLE));
    assert!(dist(at(&mut a, Toward::Room, 0.0).tip, from) < 0.05);
    let done = at(&mut a, Toward::Room, 1.0);
    assert!(dist(done.tip, Point::new(1406.0, 45.0)) < 1e-3, "the dot at the top right: {:?}", done.tip);
    assert_eq!(at(&mut a, Toward::RoomBack, 1.0), at(&mut a, Toward::Room, 0.0), "and home again");
    // The first entrance and the plain re-entry both lead with it.
    let first = a.slide_for(Toward::Room, Instant::now());
    assert!(crate::app::entrance::is_entrance(&first) && first.toward.side() == Some(Side::Left));
    a.room.entered = true;
    let again = a.slide_for(Toward::Room, Instant::now());
    assert!(!crate::app::entrance::is_entrance(&again) && again.glide == ROOM_GLIDE);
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
            assert!((a.lead - b.lead).abs() < 1e-3, "{toward:?} at {k}: the line where it was {a:?} {b:?}");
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
