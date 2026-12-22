use super::model::{Moves, mesh, moves, pose};
use super::*;
use std::time::Duration;

const WINDOW: Size = Size::new(1440.0, 900.0);

fn bug(beat: f64, playing: bool) -> Bug {
    Bug { beat, bar: 4.0, playing, posed: false, body: Color::WHITE, inlay: Color::WHITE, dark: true }
}

#[test]
fn it_dips_on_each_beat_and_the_feet_step_between() {
    for n in 0..4 {
        let (on, off) = (moves(f64::from(n), 4.0, 1.0), moves(f64::from(n) + 0.5, 4.0, 1.0));
        assert!(on.bob < -0.1 && off.bob > 0.0, "beat {n}: down on it, up between");
        assert!(on.nod > off.nod + 0.2);
        assert!(on.feet.iter().all(|y| *y < 1e-5), "every foot down on the beat: {:?}", on.feet);
        let up: Vec<usize> = (0..6).filter(|&i| off.feet[i] > 0.1).collect();
        assert_eq!(up, if n % 2 == 0 { vec![0, 3, 4] } else { vec![1, 2, 5] }, "beat {n}: the other three each time");
        assert_eq!(on.sway > 0.0, n % 2 == 0, "to one side, then the other");
    }
}

/// The dance is the beat's alone: the same in every round of four bars, no jump at a bar's line.
#[test]
fn the_dance_repeats_every_four_bars_without_a_jump() {
    let near = |a: Moves, b: Moves| {
        let (a, b) = (pose(&a), pose(&b));
        a.bones.iter().flatten().zip(b.bones.iter().flatten()).all(|(x, y)| (x - y).abs() < 0.03)
    };
    for bar in [3.0f32, 4.0] {
        let round = f64::from(bar) * 4.0;
        for k in 0..32 {
            let beat = round * f64::from(k) / 32.0 + 0.13;
            assert!(near(moves(beat, bar, 1.0), moves(beat + 2.0 * round, bar, 1.0)), "beat {beat} of {bar}");
        }
        for b in 0..=(round as i32) {
            let b = f64::from(b);
            assert!(near(moves(b - 0.001, bar, 1.0), moves(b + 0.001, bar, 1.0)), "beat {b} of {bar}");
        }
    }
    assert!(moves(14.9, 4.0, 1.0).spin > 0.5 && moves(10.9, 4.0, 1.0).spin == 0.0, "a spin at the fourth bar's end only");
}

#[test]
fn stopped_it_comes_to_rest_and_asks_for_no_more() {
    let t0 = Instant::now();
    let at = |ms: u64| t0 + Duration::from_millis(ms);
    let mut d = Dance::default();
    assert!(!d.step(false, 0.0, at(0)), "still at first");
    d.step(true, 2.0, at(0));
    d.step(true, 2.5, at(300));
    assert!(!d.step(true, 2.6, at(316)), "in full: the app's own frames carry it");
    assert_eq!(bug(2.6, true).pose(&d), pose(&moves(2.6, 4.0, 1.0)), "where the transport is");
    let mut frames = 0;
    while d.step(false, 0.0, at(330 + 16 * frames)) {
        frames += 1;
        assert!(frames < 40, "it stops");
    }
    assert!(frames > 5, "it fades");
    assert_eq!(bug(9.5, false).pose(&d), pose(&Moves::default()), "at rest, wherever the transport is");
}

/// Every part, in every pose and view, inside the square the picture is cut to.
#[test]
fn the_picture_holds_all_of_it() {
    for (yaw, pitch, zoom) in [(YAW, PITCH, 0.0), (2.0, -1.2, 5.0), (0.9, 1.4, -5.0)] {
        let mut cam = Camera::homed(yaw, pitch);
        cam.zoom(zoom);
        let mut t = Instant::now();
        while cam.moving() {
            t += Duration::from_millis(16);
            cam.step(t);
        }
        cam.reach = [9.0, 9.0];
        cam.pan_by(200.0, -90.0, WINDOW.height);
        let (view_proj, placed) = matrices(&cam, WINDOW);
        let room = shows(&cam, WINDOW);
        for k in 0..64 {
            let pose = pose(&moves(f64::from(k) * 0.25 + 0.06, 4.0, 1.0));
            for v in &mesh().vertices {
                let p = on_screen(&mul(&view_proj, &mul(&placed, &pose.bones[v.bone])), v.pos, WINDOW);
                assert!(room.contains(p), "{p:?} outside {room:?} (beat {k}/4)");
            }
        }
    }
}

#[test]
fn it_stands_as_wide_as_asked_in_any_window() {
    for size in [WINDOW, Size::new(960.0, 640.0)] {
        let cam = Camera::homed(0.0, 0.0);
        let (view_proj, placed) = matrices(&cam, size);
        let m = mul(&view_proj, &placed);
        let xs: Vec<f32> = pose(&Moves::default()).lines.iter().flat_map(|l| [l.0, l.1]).map(|p| on_screen(&m, p, size).x).collect();
        let (lo, hi) = xs.iter().fold((f32::MAX, f32::MIN), |(l, h), x| (l.min(*x), h.max(*x)));
        assert!((hi - lo - WIDTH).abs() < 25.0, "{} points wide in {size:?}", hi - lo);
        assert!(((hi + lo) / 2.0 - size.width / 2.0).abs() < 2.0, "in the middle");
    }
}

#[test]
fn the_picture_is_in_steps_and_the_crop_lines_up() {
    let size = Size::new(2880, 1800);
    let at = gpu::picture(Rectangle::new(Point::new(500.3, 200.7), Size::new(300.0, 280.0)), 2.0, size).unwrap();
    assert_eq!((at.width % 64, at.height % 64), (0, 0));
    assert!(gpu::picture(Rectangle::new(Point::new(-500.0, 0.0), Size::new(300.0, 300.0)), 2.0, size).is_none());
    // A point lands on the same pixel of the window drawn whole and drawn cropped.
    let (view_proj, _) = matrices(&Camera::default(), WINDOW);
    let p = [-0.4, 0.3, 0.2];
    let whole = on_screen(&view_proj, p, Size::new(2880.0, 1800.0));
    let part = on_screen(&gpu::cropped(&view_proj, at, size), p, Size::new(at.width as f32, at.height as f32));
    assert!((whole.x - at.x as f32 - part.x).abs() < 0.1 && (whole.y - at.y as f32 - part.y).abs() < 0.1, "{whole:?} {part:?} {at:?}");
}

#[test]
fn only_the_bug_itself_is_the_bug() {
    let (b, state, bounds) = (bug(0.0, false), State::default(), Rectangle::with_size(WINDOW));
    assert!(b.on(&state, Point::new(720.0, 430.0), bounds), "its shell");
    let room = shows(&state.hand.camera, WINDOW);
    assert!(!b.on(&state, room.position() + iced::Vector::new(6.0, 6.0), bounds), "the corner of its square");
    assert!(!b.on(&state, Point::new(40.0, 40.0), bounds));
}
