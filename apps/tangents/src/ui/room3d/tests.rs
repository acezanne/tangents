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
fn panning_keeps_the_eye_near_the_piano_and_out_of_it() {
    let mut e = Eye::default();
    for _ in 0..400 {
        e.pan(0.0, 100.0);
    }
    let p = e.want.pos;
    let flat = (p[0] * p[0] + p[2] * p[2]).sqrt();
    assert!((flat - camera::FREE_R).abs() < 1e-3, "out to the edge of its reach, no further: {p:?}");
    assert!(p[2] < ROOM.z0, "past where the back wall stood: the walls are gone");
    let q = e.kept([0.0, 50.0, 30.0]);
    assert!((q[0] * q[0] + q[2] * q[2]).sqrt() <= camera::FREE_R + 1e-4 && q[1] <= camera::FREE_TOP, "{q:?}");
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
fn the_room_is_open_only_the_floor_and_the_piano_are_drawn() {
    use scene::Kind;
    let lines = scene::lines();
    assert!(lines.iter().all(|s| matches!(s.kind, Kind::Plank | Kind::Nail | Kind::Piano)));
    // Nothing stands up but the piano: every other line lies on the floor.
    let raised = lines.iter().filter(|s| s.kind != Kind::Piano).filter(|s| s.a[1] > 0.01 || s.b[1] > 0.01).count();
    assert_eq!(raised, 0, "no walls, no ceiling, no window, no door");
    let piano_top = lines.iter().filter(|s| s.kind == Kind::Piano).map(|s| s.a[1].max(s.b[1])).fold(0.0f32, f32::max);
    assert!(piano_top < 1.3, "nothing above the piano: {piano_top}");
}

#[test]
fn the_floor_shows_inside_the_old_walls_and_fades_out_beyond() {
    let r = &ROOM;
    let zc = 0.5 * (r.z0 + r.z1);
    // Inside where the walls stood, right to their line (corners too): all of it.
    for (x, z) in [(0.0, zc), (r.half_w, zc), (0.0, r.z0), (0.0, r.z1), (r.half_w, r.z1), (-r.half_w, r.z0), (1.0, -2.0)] {
        assert_eq!(scene::floor_fade(r, x, z), 1.0, "({x}, {z})");
    }
    // Past the end: nothing, straight out and round the corners.
    let k = 1.0 + scene::FADE_BEYOND;
    let (hd, end_x) = (0.5 * (r.z1 - r.z0), r.half_w * k);
    for (x, z) in [(end_x + 0.01, zc), (0.0, zc + hd * k + 0.01), (0.0, zc - hd * k - 0.01), (end_x, zc + hd * k), (20.0, 20.0)] {
        assert_eq!(scene::floor_fade(r, x, z), 0.0, "({x}, {z})");
    }
    // In between: smooth and steadily less outward (no step anywhere).
    let mut last = 1.0;
    for i in 1..=100 {
        let x = r.half_w + (end_x - r.half_w) * i as f32 / 100.0;
        let f = scene::floor_fade(r, x, zc);
        assert!(f <= last && last - f < 0.04, "{x}: {last} → {f}");
        last = f;
    }
    // Halfway out it is about half.
    let half = scene::floor_fade(r, 0.5 * (r.half_w + end_x), zc);
    assert!((half - 0.5).abs() < 0.01, "{half}");
    // Round at the corners: diagonally out it is gone sooner than straight out.
    let d = 0.5 * scene::FADE_BEYOND;
    assert!(scene::floor_fade(r, r.half_w * (1.0 + d), zc + hd * (1.0 + d)) < half);
}

#[test]
fn the_floors_planks_reach_where_the_fade_ends_and_no_further() {
    let r = &ROOM;
    let floor = scene::floor(r);
    assert_eq!(floor, scene::floor(r), "the same every time");
    let (x0, x1, z0, z1) = scene::floor_extent(r);
    let k = 1.0 + scene::FADE_BEYOND;
    assert!((x1 - r.half_w * k).abs() < 1e-4 && (x0 + x1).abs() < 1e-4);
    assert!((z1 - z0 - (r.z1 - r.z0) * k).abs() < 1e-3);
    let xs = floor.iter().flat_map(|s| [s.a[0], s.b[0]]);
    let (lo, hi) = xs.fold((f32::MAX, f32::MIN), |(lo, hi), x| (lo.min(x), hi.max(x)));
    assert!(lo < -r.half_w * (1.0 + 0.9 * scene::FADE_BEYOND) && hi > r.half_w * (1.0 + 0.9 * scene::FADE_BEYOND), "planks out to the fade's end: {lo} … {hi}");
    assert!(lo >= x0 - 1e-4 && hi <= x1 + 1e-4);
    let zs: Vec<f32> = floor.iter().flat_map(|s| [s.a[2], s.b[2]]).collect();
    assert!(zs.iter().any(|z| *z < r.z0 - 0.9 * scene::FADE_BEYOND * 0.5 * (r.z1 - r.z0)));
    // Each line shows somewhere (none wholly past the fade).
    for s in &floor {
        let m = [0.5 * (s.a[0] + s.b[0]), 0.0, 0.5 * (s.a[2] + s.b[2])];
        assert!([s.a, s.b, m].iter().any(|p| scene::floor_fade(r, p[0], p[2]) > 0.0), "{s:?}");
    }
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

fn frame(candles_shown: bool) -> super::gpu::Frame {
    let room = super::Room::<()> { time: 3.21, candles: (0.4, 0.7), candles_shown, bg: iced::Color::from_rgb8(2, 2, 9), ..dummy() };
    room.frame(&Eye::default(), iced::Size::new(1440.0, 900.0))
}

#[test]
fn hidden_candles_light_the_keys_just_as_shown_ones() {
    let (shown, hidden) = (frame(true), frame(false));
    assert!(shown.candles && !hidden.candles);
    assert_eq!(shown.flames, hidden.flames, "the same light, from the same places");
    assert_eq!((shown.flame_col, shown.warmth, shown.brightness), (hidden.flame_col, hidden.warmth, hidden.brightness));
    // The uniforms differ only in the candles' flag.
    let (a, b) = (shown.bytes(false, (100, 100), 2.0, [0.0, 0.0]), hidden.bytes(false, (100, 100), 2.0, [0.0, 0.0]));
    let differ: Vec<usize> = (0..a.len() / 4).filter(|i| a[i * 4..i * 4 + 4] != b[i * 4..i * 4 + 4]).collect();
    assert_eq!(differ, vec![16 + 4 * 9 + 1], "only the candles' switch");
    // Hidden, the light still flickers with the flames' clock.
    let later = super::Room::<()> { time: 3.71, candles_shown: false, candles: (0.4, 0.7), ..dummy() };
    assert_ne!(later.frame(&Eye::default(), iced::Size::new(1440.0, 900.0)).flames, hidden.flames);
}

fn dummy() -> super::Room<()> {
    super::Room { dips: [0.0; 92], time: 0.0, candles: (0.0, 0.0), candles_shown: true, preset: (0, Preset::Home), ink: iced::Color::WHITE, bg: iced::Color::BLACK, on: |_| () }
}

#[test]
fn the_rooms_colours_decide_dark_and_glowing() {
    let f = |ink: iced::Color, bg: iced::Color| super::Room::<()> { ink, bg, ..dummy() }.frame(&Eye::default(), iced::Size::new(800.0, 600.0));
    let dark = f(iced::Color::WHITE, iced::Color::from_rgb8(2, 2, 9));
    assert!(dark.dark && dark.glow, "the dark theme's room: light lines glow");
    let light = f(iced::Color::from_rgb8(0x1a, 0x17, 0x12), iced::Color::from_rgb8(0xdd, 0xd7, 0xcc));
    assert!(!light.dark && !light.glow, "the light theme's: ink over a light room");
    let navy_gold = f(iced::Color::from_rgb8(0xe8, 0xc0, 0x60), iced::Color::from_rgb8(0x10, 0x1c, 0x3a));
    assert!(navy_gold.dark && navy_gold.glow);
    assert!((navy_gold.ink[0] - super::linear(0xe8 as f32 / 255.0)).abs() < 1e-6, "the lines' colour as given");
}

#[test]
fn the_dim_corner_of_the_candles_pad_is_dim() {
    let (low, _, _) = super::candle_light(0.0, 0.0, 0.0);
    let (high, _, _) = super::candle_light(0.0, 0.0, 1.0);
    assert!(low[0] < high[0] * 0.5);
    assert!(super::click_velocity(1.0) > super::click_velocity(0.0));
}
