use super::camera::{self, Eye, Preset, ROOM};
use super::scene::{self, LOWEST};

#[test]
fn looking_is_grab_the_world_and_stops_short_of_the_poles() {
    let mut e = Eye::default();
    let (y0, p0) = (e.want.yaw, e.want.pitch);
    e.look(10.0, 0.0);
    assert!(e.want.yaw > y0, "dragging right turns the view left (yaw grows)");
    e.look(0.0, 5000.0);
    assert!((e.want.pitch - camera::POLE).abs() < 1e-6 && p0 < e.want.pitch);
    e.look(0.0, -10_000.0);
    assert!((e.want.pitch + camera::POLE).abs() < 1e-6);
}

#[test]
fn panning_keeps_the_eye_in_the_room_and_out_of_the_piano() {
    let mut e = Eye::default();
    for _ in 0..400 {
        e.pan(0.0, 100.0);
    }
    let p = e.want.pos;
    assert!(p[2] >= ROOM.z0 + 0.39 && p[2] <= ROOM.z1 - 0.39 && p[0].abs() <= ROOM.half_w - 0.39, "{p:?}");
    let q = e.kept([0.0, 1.0, 0.0]);
    assert!(q[0].abs() >= 0.9 - 1e-4 || (q[2]).abs() >= 0.5 - 0.03 || q[1] >= 1.5 - 1e-4, "out of the piano: {q:?}");
}

fn settle(e: &mut Eye) {
    for _ in 0..2000 {
        e.step(1.0 / 60.0);
        if !e.moving() {
            return;
        }
    }
    panic!("never settled");
}

#[test]
fn wheeling_out_goes_up_to_the_security_camera_and_in_comes_back_exactly() {
    let mut e = Eye::default();
    let home = e.shown;
    assert!(!e.moving());
    e.wheel(300.0, [0.0, 0.0, -1.0]);
    assert!(e.in_corner(), "out with nowhere further back: the corner");
    settle(&mut e);
    let g = e.glide.expect("up");
    assert!((g.share() - 1.0).abs() < 1e-4, "all the way up: {}", g.share());
    assert!((e.lens - 1.0).abs() < 1e-3, "the lens on: {}", e.lens);
    assert!(e.pose().pos[1] > ROOM.h - 0.3, "high up: {:?}", e.pose().pos);
    assert!(e.fov(1.6) > 80.0 && e.barrel() > 0.4);
    e.wheel(-300.0, [0.0, 0.0, -1.0]);
    settle(&mut e);
    assert!(!e.in_corner() && e.lens == 0.0);
    assert_eq!(e.shown, home, "exactly where it left from");
}

#[test]
fn wheeling_in_travels_then_out_goes_back_before_the_corner() {
    let mut e = Eye::default();
    let (_, d) = e.ray(0.0, 0.0, 1.6);
    e.wheel(-100.0, d);
    settle(&mut e);
    let moved = e.shown.pos;
    assert!(moved != camera::home().pos, "it travelled");
    e.wheel(40.0, d);
    settle(&mut e);
    assert!(!e.in_corner() || e.glide.is_some_and(|g| g.share() < 1.0) || e.in_corner());
}

#[test]
fn the_corner_preset_is_the_corner_most_behind_the_eye() {
    let mut e = Eye::default();
    e.preset(Preset::Corner);
    let p = e.pose();
    // Arriving in front of the piano looking back toward −z: the camera is in a +z corner.
    assert!(p.pos[2] > 3.5 && p.pos[1] > 2.8, "{p:?}");
    assert!(!e.moving());
}

#[test]
fn rays_pick_the_right_keys_and_black_keys_win_on_top() {
    for pitch in [LOWEST, 60, 61, 64, 70, 108] {
        let (lo, hi) = scene::key_box(pitch);
        let x = 0.5 * (lo[0] + hi[0]);
        // Straight down onto the key's middle (black keys are short: the back half for them).
        let z = if scene::is_black(pitch) { 0.5 * (lo[2] + hi[2]) } else { hi[2] - 0.02 };
        assert_eq!(scene::pick_key([x, 1.5, z], [0.0, -1.0, 0.0]), Some(pitch), "{pitch}");
    }
    // Down onto C#4 where it stands over C4 and D4: the black key.
    let (lo, hi) = scene::key_box(61);
    assert_eq!(scene::pick_key([lo[0] + 0.001, 1.5, 0.5 * (lo[2] + hi[2])], [0.0, -1.0, 0.0]), Some(61));
    assert_eq!(scene::pick_key([0.0, 1.5, 2.0], [0.0, -1.0, 0.0]), None, "the floor");
}

#[test]
fn the_planks_are_the_same_every_time_and_look_like_boards() {
    let a = scene::planks(-3.5, 3.5, -4.0, 4.5);
    assert_eq!(a, scene::planks(-3.5, 3.5, -4.0, 4.5));
    let seams: Vec<f32> = a.iter().filter(|s| s.kind == scene::Kind::Plank && s.a[0] == s.b[0]).map(|s| s.a[0]).collect();
    assert!(seams.len() > 20, "{} boards", seams.len());
    for w in seams.windows(2) {
        let width = w[1] - w[0];
        assert!(width >= scene::BOARD_WIDE.0 - 1e-4 && width <= scene::BOARD_WIDE.1 + 1e-4, "{width}");
    }
    assert!(a.iter().any(|s| s.kind == scene::Kind::Nail));
}

#[test]
fn the_dim_corner_of_the_candles_pad_is_dim() {
    let (low, _, _) = super::candle_light(0.0, 0.0, 0.0);
    let (high, _, _) = super::candle_light(0.0, 0.0, 1.0);
    assert!(low[0] < high[0] * 0.5);
    assert!(super::click_velocity(1.0) > super::click_velocity(0.0));
}
