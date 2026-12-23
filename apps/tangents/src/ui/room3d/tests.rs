use super::camera::{self, Eye, Preset, ROOM};
use super::scene::{self, LOWEST};

/// Where `p` shows in the view (−1 … 1, y up).
fn on_screen(e: &Eye, p: [f32; 3]) -> [f32; 2] {
    let q = crate::ui::object3d::camera::apply(&e.view_proj(1.6), p);
    [q[0], q[1]]
}

#[test]
fn the_arrival_looks_from_the_treble_end_a_little_above_at_the_floor_under_the_pedals() {
    let e = Eye::default();
    let o = e.shown;
    assert_eq!(o.pivot, camera::PIVOT);
    assert!(camera::PIVOT[1] == 0.0 && camera::PIVOT[0] == 0.0 && (0.03..0.14).contains(&camera::PIVOT[2]), "on the floor under the pedals");
    let p = e.pose();
    assert!(p.pos[0] > 0.0 && p.pos[2] > 0.0, "in front, off the keyboard's right (treble) end: {p:?}");
    let az = p.pos[0].atan2(p.pos[2] - camera::PIVOT[2]).to_degrees();
    assert!((28.0..37.0).contains(&az), "about a third of a right angle round: {az}");
    // The view's middle looks about 15–18° down.
    let (_, d) = e.ray(0.0, 0.0, 1.6);
    let down = -d[1].asin().to_degrees();
    assert!((15.0..18.0).contains(&down), "the middle of the view {down}° down");
    // The anchor shows where the lens shift puts it: below and left of the middle.
    let s = on_screen(&e, camera::PIVOT);
    assert!((s[0] - camera::SHIFT[0]).abs() < 1e-4 && (s[1] - camera::SHIFT[1]).abs() < 1e-4, "{s:?}");
    const { assert!(camera::SHIFT[0] < 0.0 && camera::SHIFT[1] < 0.0) };
    // The piano's top stands above the middle, the whole of it in view.
    let top = on_screen(&e, [0.0, 1.24, 0.0]);
    assert!(top[1] > 0.2 && top[1] < 0.95, "{top:?}");
    for c in [[-0.75, 1.24, -0.3], [0.75, 1.24, -0.3], [-0.75, 0.0, 0.33], [0.75, 0.0, 0.33]] {
        let q = on_screen(&e, c);
        assert!(q[0].abs() < 1.0 && q[1].abs() < 1.0, "{c:?} at {q:?}");
    }
    // The right foot is the nearer: lower on the screen than the left; the keyboard falls a
    // little from left to right.
    let (lf, rf) = (on_screen(&e, [-0.7, 0.0, 0.3]), on_screen(&e, [0.7, 0.0, 0.3]));
    assert!(rf[1] < lf[1] && rf[0] > lf[0], "{lf:?} {rf:?}");
    let (lk, rk) = (on_screen(&e, [-0.6, scene::KEY_TOP, scene::KEY_FRONT]), on_screen(&e, [0.6, scene::KEY_TOP, scene::KEY_FRONT]));
    assert!(rk[1] < lk[1], "{lk:?} {rk:?}");
    // The closest view: still from above the keys.
    let mut n = Eye::default();
    n.preset(Preset::Near);
    assert!(n.pose().pos[1] > scene::KEY_TOP + 0.05, "{:?}", n.pose());
}

#[test]
fn orbiting_and_zooming_keep_the_anchor_still_on_the_screen() {
    let mut e = Eye::default();
    // Orbiting alone: exactly where the arrival shows it.
    for (dx, dy) in [(120.0, 0.0), (0.0, 60.0), (-300.0, -40.0)] {
        e.look(dx, dy);
        settle(&mut e);
        let s = on_screen(&e, camera::PIVOT);
        assert!((s[0] - camera::SHIFT[0]).abs() < 1e-3 && (s[1] - camera::SHIFT[1]).abs() < 1e-3, "{s:?}");
    }
    for (dx, dy, px) in [(120.0, 0.0, 0.0), (0.0, 60.0, 0.0), (-300.0, -40.0, -400.0), (0.0, 0.0, 250.0)] {
        e.look(dx, dy);
        e.wheel(px);
        settle(&mut e);
        let s = on_screen(&e, camera::PIVOT);
        let want = e.shift();
        assert!((s[0] - want[0]).abs() < 1e-3 && (s[1] - want[1]).abs() < 1e-3, "{s:?} after {dx} {dy} {px}");
        assert_eq!(e.shown.pivot, camera::PIVOT, "the anchor stays put");
    }
    // Dragging right brings the eye round to the left (the world grabbed), down raises it.
    let mut e = Eye::default();
    e.look(10.0, 10.0);
    assert!(e.want.az > camera::HOME_AZ && e.want.el > camera::HOME_EL);
    e.look(0.0, 10_000.0);
    assert_eq!(e.want.el, camera::EL_RANGE.1);
    e.look(0.0, -10_000.0);
    assert_eq!(e.want.el, camera::EL_RANGE.0);
}

#[test]
fn the_zoom_stops_short_of_the_piano_and_at_its_far_limit() {
    let mut e = Eye::default();
    for _ in 0..40 {
        e.wheel(-500.0);
    }
    assert_eq!(e.want.dist, camera::NEAR, "no closer");
    assert!((0.45..0.55).contains(&(camera::NEAR / camera::HOME_DIST)), "about half the arrival's distance");
    settle(&mut e);
    // The pedals sit near the middle of the view, the eye out of the piano.
    let s = on_screen(&e, [0.0, 0.06, 0.1]);
    assert!(s[0].abs() < 0.25 && s[1].abs() < 0.25, "near the middle: {s:?}");
    // Every way round, at the closest, the eye stays out of the piano.
    for k in 0..24 {
        e.look(80.0, if k % 2 == 0 { 30.0 } else { -45.0 });
        settle(&mut e);
        let p = e.pose().pos;
        assert!(!(p[1] < 1.3 && p[0].abs() < 0.8 && p[2] > -0.35 && p[2] < 0.4), "in the piano: {p:?}");
        assert!(p[1] > 0.0);
    }
    let mut e = Eye::default();
    for _ in 0..12 {
        e.wheel(300.0);
        if e.in_corner() {
            break;
        }
        assert!(e.want.dist <= camera::FAR);
    }
    assert!(e.in_corner(), "past the far limit: the corner");
    let mut e = Eye::default();
    e.preset(Preset::Near);
    assert_eq!(e.shown.dist, camera::NEAR);
}

#[test]
fn panning_moves_the_anchor_on_the_floor_and_a_double_click_brings_it_home() {
    let mut e = Eye::default();
    for _ in 0..400 {
        e.pan(0.0, 100.0);
    }
    let p = e.want.pivot;
    assert_eq!(p[1], 0.0, "on the floor");
    let r = (p[0] * p[0] + (p[2] - camera::PIVOT[2]).powi(2)).sqrt();
    assert!((r - camera::PAN_R).abs() < 1e-3, "out to its reach, no further: {p:?}");
    e.go_home();
    settle(&mut e);
    assert_eq!(e.shown, camera::home());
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
    let mut e = Eye::at(camera::Orbit { dist: camera::FAR, ..camera::home() });
    let home = e.pose();
    assert!(!e.moving());
    e.wheel(300.0);
    assert!(e.in_corner(), "out with nowhere further back: the corner");
    settle(&mut e);
    let g = e.glide.expect("up");
    assert!((g.share() - 1.0).abs() < 1e-4, "all the way up: {}", g.share());
    assert!((e.lens - 1.0).abs() < 1e-3, "the lens on: {}", e.lens);
    assert!(e.pose().pos[1] > ROOM.h - 0.3, "high up: {:?}", e.pose().pos);
    assert!(e.fov(1.6) > 80.0 && e.barrel() > 0.4);
    assert_eq!(e.shift(), [0.0, 0.0], "the corner's view is centred");
    e.wheel(-300.0);
    settle(&mut e);
    assert!(!e.in_corner() && e.lens == 0.0);
    assert_eq!(e.pose(), home, "exactly where it left from");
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
    assert!(lines.iter().all(|s| matches!(s.kind, Kind::Plank | Kind::Nail | Kind::Piano | Kind::Fine | Kind::Spoke(_) | Kind::Metronome(_))));
    // Nothing stands up but the piano and the metronome: every other line lies on the floor.
    let raised = lines.iter().filter(|s| !matches!(s.kind, Kind::Piano | Kind::Fine | Kind::Spoke(_) | Kind::Metronome(_))).filter(|s| s.a[1] > 0.01 || s.b[1] > 0.01).count();
    assert_eq!(raised, 0, "no walls, no ceiling, no window, no door");
    let piano_top = lines.iter().filter(|s| matches!(s.kind, Kind::Piano | Kind::Fine)).map(|s| s.a[1].max(s.b[1])).fold(0.0f32, f32::max);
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
    // Made once, for the floor pad's widest and longest.
    let k = scene::EXTENT.1 + scene::FADE.1;
    assert!((x1 - r.half_w * k).abs() < 1e-4 && (x0 + x1).abs() < 1e-4);
    assert!((z1 - z0 - (r.z1 - r.z0) * k).abs() < 1e-3);
    let xs = floor.iter().flat_map(|s| [s.a[0], s.b[0]]);
    let (lo, hi) = xs.fold((f32::MAX, f32::MIN), |(lo, hi), x| (lo.min(x), hi.max(x)));
    assert!(lo < -r.half_w * (0.95 * k) && hi > r.half_w * (0.95 * k), "planks out to the widest fade's end: {lo} … {hi}");
    assert!(lo >= x0 - 1e-4 && hi <= x1 + 1e-4);
    // Bounded: a count the lines' pass draws at ease (instanced quads; past the fade they are
    // dropped in the vertex shader).
    assert!(floor.len() < 40_000, "{} lines", floor.len());
    let widest = scene::FloorShape { extent: scene::EXTENT.1, fade: scene::FADE.1 };
    for s in &floor {
        let m = [0.5 * (s.a[0] + s.b[0]), 0.0, 0.5 * (s.a[2] + s.b[2])];
        assert!([s.a, s.b, m].iter().any(|p| scene::floor_fade_of(r, widest, p[0], p[2]) > 0.0), "{s:?}");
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

#[test]
fn a_still_is_the_arrivals_view_enlarged_a_little_down_over_twice_its_height() {
    let size = iced::Size::new(247.0, 246.0);
    let still = super::Still { room: dummy(), corner: 9.0 }.frame(size);
    let whole = dummy().frame(&Eye::default(), iced::Size::new(247.0, 123.0));
    // Points from the picture's top left, for a view `h` high.
    let at = |m: &[f32; 16], p: [f32; 3], h: f32| {
        let r = |k: usize| m[k] * p[0] + m[4 + k] * p[1] + m[8 + k] * p[2] + m[12 + k];
        [(r(0) / r(3) + 1.0) * 123.5, (1.0 - r(1) / r(3)) * h / 2.0]
    };
    let ps = [[0.0, 0.0, 0.0], [0.7, 1.2, -0.2], [-1.0, 0.3, 0.8]];
    let (a, b) = (ps.map(|p| at(&whole.view_proj, p, 123.0)), ps.map(|p| at(&still.view_proj, p, 246.0)));
    for i in 1..3 {
        for k in 0..2 {
            // The same both ways: nothing is stretched.
            assert!(((b[i][k] - b[0][k]) - super::STILL_ZOOM * (a[i][k] - a[0][k])).abs() < 0.05, "{a:?} {b:?}");
        }
    }
    // The view's chosen point: the top half's middle, and so much down.
    let y = 61.5 - super::STILL_AT[1] * 61.5;
    let want = 61.5 + super::STILL_DOWN * 123.0;
    assert!((b[0][1] - (want + super::STILL_ZOOM * (a[0][1] - y))).abs() < 0.05, "{a:?} {b:?}");
    assert!(!still.grain && still.corner == 9.0 && whole.corner == 0.0);
    assert!(still.fade[0] >= 0.5 && still.fade[0] < still.fade[1] && still.fade[1] < 1.0 && whole.fade == [0.0; 2]);
}

pub fn dummy() -> super::Room<()> {
    dummy_on(|_| ())
}

fn dummy_on<M>(on: fn(super::Input) -> M) -> super::Room<M> {
    super::Room {
        dips: [0.0; 92],
        time: 0.0,
        candles: (0.0, 0.0),
        candles_shown: true,
        candle_at: scene::CANDLES_AT,
        floor: scene::FLOOR,
        preset: (0, Preset::Home),
        ink: iced::Color::WHITE,
        bg: iced::Color::BLACK,
        lines: 1.0,
        textures: 0.0,
        wood: iced::Color::from_rgb8(0x4c, 0x10, 0x0d),
        gloss: 0.85,
        hatch_piano: false,
        hatch_floor: false,
        gradient: Default::default(),
        bg2: iced::Color::BLACK,
        roll: Default::default(),
        metronome_at: crate::app::piano_room::METRONOME_AT,
        swing: 0.0,
        reveal: [1.0; 4],
        on,
    }
}

#[test]
fn the_first_entrance_reveals_the_floor_then_the_piano_then_the_things_on_it() {
    let eye = super::camera::Eye::default();
    let size = iced::Size::new(800.0, 500.0);
    let at = |reveal: [f32; 4]| super::Room { reveal, ..dummy() }.frame(&eye, size);
    let bare = at([0.0; 4]);
    assert_eq!(bare.show, [false; 3], "the room bare: nothing drawn");
    let floor = at([0.5, 0.0, 0.0, 0.0]);
    assert_eq!(floor.show, [true, false, false]);
    assert!(floor.extent > 0.0 && floor.extent < scene::FLOOR.extent, "the floor from the middle out");
    assert_eq!(floor.lines, 0.0);
    let piano = at([1.0, 0.5, 0.0, 0.0]);
    assert_eq!(piano.show, [true, true, false]);
    assert!((piano.lines - 0.5).abs() < 1e-6 && !piano.candles, "the piano's lines fading in, no candles yet");
    let all = at([1.0; 4]);
    assert_eq!(all.show, [true; 3]);
    assert!(all.candles && (all.lines - 1.0).abs() < 1e-6 && (all.extent - scene::FLOOR.extent).abs() < 1e-6);
}

#[test]
fn the_metronome_is_picked_dragged_over_the_floor_and_a_click_switches_it() {
    use super::Input;
    use iced::widget::shader::Program as _;
    use iced::{Point, Rectangle, mouse};
    let bounds = Rectangle::new(Point::ORIGIN, iced::Size::new(1440.0, 900.0));
    let room = dummy_on(|i| i);
    let eye = Eye::default();
    let at = room.metronome_place();
    assert_eq!(at, crate::app::piano_room::METRONOME_AT, "front right of the piano, clear of it");
    let s = on_screen_at(&eye, [at[0], 0.1, at[1] + 0.03], bounds);
    assert!(room.metronome_at_point(&eye, bounds, s));
    assert!(super::key_at(&eye, bounds, s).is_none() && room.candle_at_point(&eye, bounds, s).is_none());
    let ev = |e: mouse::Event| iced::Event::Mouse(e);
    let msg = |a: Option<iced::widget::shader::Action<Input>>| a.and_then(|a| a.into_inner().0);
    // A click: switched.
    let mut state = super::State::default();
    let _ = room.update(&mut state, &ev(mouse::Event::ButtonPressed(mouse::Button::Left)), bounds, mouse::Cursor::Available(s));
    assert!(matches!(state.grip, Some((super::Grip::Metronome(..), _))), "picked, not the eye's orbit");
    let up = room.update(&mut state, &ev(mouse::Event::ButtonReleased(mouse::Button::Left)), bounds, mouse::Cursor::Available(s));
    assert_eq!(msg(up), Some(Input::MetronomeToggle));
    // A drag: over the floor, kept where the pointer took it; let go, kept.
    let mut state = super::State::default();
    let _ = room.update(&mut state, &ev(mouse::Event::ButtonPressed(mouse::Button::Left)), bounds, mouse::Cursor::Available(s));
    let floor_then = on_screen_at(&eye, [at[0], 0.0, at[1]], bounds);
    let floor_now = on_screen_at(&eye, [at[0] + 0.3, 0.0, at[1] + 0.1], bounds);
    let to = Point::new(s.x + floor_now.x - floor_then.x, s.y + floor_now.y - floor_then.y);
    let moved = room.update(&mut state, &ev(mouse::Event::CursorMoved { position: to }), bounds, mouse::Cursor::Available(to));
    let Some(Input::Metronome(p)) = msg(moved) else { panic!("dragged") };
    assert!(p[0] > at[0] + 0.15 && p[1] > at[1], "over the floor: {p:?} from {at:?}");
    let up = room.update(&mut state, &ev(mouse::Event::ButtonReleased(mouse::Button::Left)), bounds, mouse::Cursor::Available(to));
    assert_eq!(msg(up), Some(Input::MetronomeDone), "a drag is not a click");
    assert_eq!(state.eye.want, camera::home(), "the eye did not move");
    // Kept off the piano; drawn where it stands with its pendulum's angle.
    let q = scene::kept(&ROOM, scene::FLOOR, [0.0, 0.1], scene::METRONOME_R);
    assert!(q[1] > 0.3, "out in front of the piano: {q:?}");
    let swung = super::Room::<()> { swing: 0.3, ..dummy() };
    let f = swung.frame(&eye, iced::Size::new(1440.0, 900.0));
    assert_eq!(f.metronome, [at[0], at[1], 0.3]);
    // Its solids: the case tagged −4, the pendulum −5; its lines tagged 5 and 6.
    let b = scene::build();
    let v = vertices_in(&b, b.metronome.clone());
    assert!(v.iter().any(|v| v.key == -4.0) && v.iter().any(|v| v.key == -5.0) && v.iter().all(|v| v.key == -4.0 || v.key == -5.0));
    assert!(v.iter().all(|v| v.pos[1] >= 0.0 && v.pos[1] <= scene::METRONOME_H + 1e-4));
    let lines = &b.segs[b.metronome_lines.start as usize..b.metronome_lines.end as usize];
    assert!(lines.len() >= 24 && lines.iter().all(|l| matches!(l.kind, scene::Kind::Metronome(_))));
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

#[test]
fn the_floor_pad_maps_to_extent_and_fade_and_its_default_is_todays_floor() {
    use scene::{FloorShape, floor_fade_of};
    assert_eq!(FloorShape::from_pad(scene::FLOOR_PAD), scene::FLOOR, "exactly today's");
    assert_eq!(scene::FLOOR, FloorShape { extent: 1.0, fade: scene::FADE_BEYOND });
    assert_eq!(FloorShape::from_pad((0.0, 0.0)), FloorShape { extent: scene::EXTENT.0, fade: scene::FADE.0 });
    assert_eq!(FloorShape::from_pad((1.0, 1.0)), FloorShape { extent: scene::EXTENT.1, fade: scene::FADE.1 });
    // Steadily more each way.
    let mut last = FloorShape::from_pad((0.0, 0.0));
    for i in 1..=20 {
        let t = i as f32 / 20.0;
        let f = FloorShape::from_pad((t, t));
        assert!(f.extent > last.extent && f.fade > last.fade);
        last = f;
    }
    // The default shape is the floor as it was: the same everywhere.
    let r = &ROOM;
    for (x, z) in [(0.0, 0.0), (3.6, 0.3), (4.5, 0.3), (5.5, 6.0), (2.0, -5.5), (7.0, 0.3)] {
        assert_eq!(floor_fade_of(r, scene::FLOOR, x, z), scene::floor_fade(r, x, z));
    }
    // Small: a patch round the piano and its candles, a hard edge.
    let small = FloorShape::from_pad((0.0, 0.0));
    assert_eq!(floor_fade_of(r, small, 0.9, 0.8), 1.0);
    assert_eq!(floor_fade_of(r, small, 1.2, 0.3), 0.0);
    // Large: far beyond today's.
    let large = FloorShape::from_pad((1.0, 1.0));
    assert_eq!(floor_fade_of(r, large, 8.0, 0.3), 1.0);
    // The frame carries it to the shader.
    let f = super::Room::<()> { floor: large, ..dummy() }.frame(&Eye::default(), iced::Size::new(800.0, 600.0));
    assert_eq!((f.extent, f.floor[3]), (large.extent, large.fade));
}

#[test]
fn candles_stand_on_the_floor_kept_off_the_piano_and_on_the_lit_floor() {
    use scene::{CANDLES_AT, candle_kept};
    let f = scene::FLOOR;
    for c in CANDLES_AT {
        assert_eq!(candle_kept(&ROOM, f, c), c, "their places at first are fine");
    }
    assert!(CANDLES_AT[0][0] < -0.75 && CANDLES_AT[1][0] > 0.75 && CANDLES_AT[0][1] > 0.33, "either side, in front of the feet");
    // Into the piano: out by the nearest side.
    let q = candle_kept(&ROOM, f, [0.0, 0.3]);
    assert!(q[1] > 0.33 + scene::CANDLE_R, "{q:?}");
    let q = candle_kept(&ROOM, f, [0.7, 0.0]);
    assert!(q[0] > 0.75 + scene::CANDLE_R, "{q:?}");
    // Far out: back on the lit floor, which follows the floor's shape.
    let q = candle_kept(&ROOM, f, [30.0, -30.0]);
    assert!(q[0] < ROOM.half_w && q[1] > ROOM.z0, "{q:?}");
    let small = scene::FloorShape::from_pad((0.0, 0.5));
    let q = candle_kept(&ROOM, small, [3.0, 0.8]);
    assert!(q[0] <= 1.0 + 1e-4, "{q:?}");
    // The wicks are where the candles stand, on the floor.
    let w = scene::wicks([[1.0, 2.0], [-1.0, 1.5]]);
    assert_eq!((w[0][0], w[0][2], w[1][0], w[1][2]), (1.0, 2.0, -1.0, 1.5));
    assert!(w[0][1] < 0.5, "low: on the floor, {}", w[0][1]);
    // The candlesticks are tagged to be moved by the shader.
    let s = scene::solids();
    let tags: std::collections::BTreeSet<i32> = s.indices[s.candles_at..].iter().map(|i| s.vertices[*i as usize].key as i32).collect();
    assert_eq!(tags.into_iter().collect::<Vec<_>>(), vec![-3, -2]);
}

#[test]
fn a_candle_is_picked_and_dragged_over_the_floor_not_the_keys_or_the_eye() {
    use iced::{Point, Rectangle, mouse};
    use iced::widget::shader::Program as _;
    let bounds = Rectangle::new(Point::ORIGIN, iced::Size::new(1440.0, 900.0));
    let room = dummy();
    let eye = Eye::default();
    // Where the left candle shows.
    let wick = scene::wicks(room.candles_at())[0];
    let s = on_screen_at(&eye, [wick[0], 0.15, wick[2]], bounds);
    assert_eq!(room.candle_at_point(&eye, bounds, s), Some(0));
    let hidden = super::Room::<()> { candles_shown: false, ..dummy() };
    assert_eq!(hidden.candle_at_point(&eye, bounds, s), None, "hidden candles cannot be picked");
    // A ray down onto the floor: where it lands.
    assert_eq!(scene::floor_hit([1.0, 2.0, 3.0], [0.0, -1.0, 0.0]), Some([1.0, 3.0]));
    assert_eq!(scene::floor_hit([1.0, 2.0, 3.0], [0.0, 1.0, 0.0]), None);
    let d = [0.6f32, -0.8, 0.0];
    let h = scene::floor_hit([0.0, 1.6, 0.0], d).unwrap();
    assert!((h[0] - 1.2).abs() < 1e-5 && h[1].abs() < 1e-6);
    // The keys are picked as before where no candle is.
    let key = on_screen_at(&eye, [0.0, scene::KEY_TOP, 0.2], bounds);
    assert_eq!(room.candle_at_point(&eye, bounds, key), None);
    assert!(super::key_at(&eye, bounds, key).is_some());
    // The drag through the widget: the candle follows, the eye stays, no key sounds.
    let mut state = super::State::default();
    let ev = |e: mouse::Event| iced::Event::Mouse(e);
    let _ = room.update(&mut state, &ev(mouse::Event::ButtonPressed(mouse::Button::Left)), bounds, mouse::Cursor::Available(s));
    assert!(matches!(state.grip, Some((super::Grip::Candle(0, _), _))));
    let to = Point::new(s.x - 120.0, s.y + 90.0);
    let _ = room.update(&mut state, &ev(mouse::Event::CursorMoved { position: to }), bounds, mouse::Cursor::Available(to));
    let _ = room.update(&mut state, &ev(mouse::Event::ButtonReleased(mouse::Button::Left)), bounds, mouse::Cursor::Available(to));
    assert_eq!(state.eye.shown, camera::home(), "the eye did not move");
    assert_eq!(state.eye.want, camera::home());
    assert!(state.grip.is_none());
}

/// The point of `bounds` where `p` shows.
fn on_screen_at(e: &Eye, p: [f32; 3], b: iced::Rectangle) -> iced::Point {
    let q = crate::ui::object3d::camera::apply(&e.view_proj(b.width / b.height), p);
    iced::Point::new(b.x + (q[0] + 1.0) * 0.5 * b.width, b.y + (1.0 - q[1]) * 0.5 * b.height)
}

// ---- the upright -------------------------------------------------------------------------

/// The vertices of the index range `r` of the built solids.
fn vertices_in(b: &scene::Built, r: std::ops::Range<u32>) -> Vec<scene::Vertex> {
    b.solids.indices[r.start as usize..r.end as usize].iter().map(|i| b.solids.vertices[*i as usize]).collect()
}

#[test]
fn the_mahogany_upright_has_the_pianos_measures() {
    use super::upright::{self, LEG_ANKLE, LEG_KNEE, leg_at};
    let b = scene::build();
    let shadow = f32::from(scene::Mat::Shadow as u8);
    let case: Vec<_> = vertices_in(&b, b.upright.clone()).into_iter().filter(|v| v.key < 0.0 && v.mat != shadow).collect();
    let (mut lo, mut hi) = ([f32::MAX; 3], [f32::MIN; 3]);
    // The case above the legs: its width, depth (key slip to back) and height.
    for v in case.iter().filter(|v| v.pos[1] > 0.63) {
        for i in 0..3 {
            lo[i] = lo[i].min(v.pos[i]);
            hi[i] = hi[i].max(v.pos[i]);
        }
    }
    let (w, h, d) = (hi[0] - lo[0], hi[1], hi[2] - lo[2]);
    assert!((w - 1.51).abs() < 0.01, "151 cm wide: {w}");
    assert!((h - 1.25).abs() < 0.005, "125 cm tall: {h}");
    assert!((d - 0.61).abs() < 0.02, "61 cm deep: {d}");
    assert!(case.iter().all(|v| v.pos[1] >= -1e-6 && v.pos[0].abs() <= upright::HALF_W + 1e-4));
    // The key bed's underside, the keys' tops; 88 keys (every model's).
    assert_eq!(upright::KEY_BED, 0.62);
    let keys = vertices_in(&b, b.keys.clone());
    let tags: std::collections::BTreeSet<i32> = keys.iter().filter(|v| v.key >= 0.0).map(|v| v.key as i32).collect();
    assert_eq!(tags.len(), scene::KEYS);
    let white_top = keys.iter().filter(|v| v.mat == f32::from(scene::Mat::Ivory as u8)).map(|v| v.pos[1]).fold(0.0f32, f32::max);
    assert!((white_top - 0.74).abs() < 1e-4, "{white_top}");
    // The keys sit between the cheek blocks, in front of the fallboard.
    let (k0, _) = scene::key_box(scene::LOWEST);
    let (_, k1) = scene::key_box(scene::LOWEST + 87);
    assert!(k0[0] > -0.62 && k1[0] < 0.62 && k1[2] < upright::SLIP_FRONT);
    // The leg: broad at the knee, tapering steadily to a slim ankle.
    let (_, knee, ..) = leg_at(LEG_KNEE);
    let (_, ankle, ..) = leg_at(LEG_ANKLE);
    assert!((knee - 0.09).abs() < 0.003 && (ankle - 0.045).abs() < 0.003, "{knee} {ankle}");
    let mut last = knee;
    for i in 1..=50 {
        let t = LEG_KNEE + (LEG_ANKLE - LEG_KNEE) * i as f32 / 50.0;
        let (_, s, ..) = leg_at(t);
        assert!(s <= last + 1e-6, "monotone taper at {t}: {last} → {s}");
        last = s;
    }
    // Its foot on the toe block, its knee under the key bed.
    assert!((leg_at(1.0).0 - upright::TOE_TOP).abs() < 1e-5 && (leg_at(0.0).0 - upright::KEY_BED).abs() < 1e-5);
}

#[test]
fn the_pedals_stand_over_the_anchor_and_the_lines_are_the_pianos_own() {
    let b = scene::build();
    let pedals: Vec<_> = vertices_in(&b, b.upright.clone()).into_iter().filter(|v| v.key >= scene::KEYS as f32).collect();
    assert!(!pedals.is_empty());
    let (x0, x1) = pedals.iter().fold((f32::MAX, f32::MIN), |a, v| (a.0.min(v.pos[0]), a.1.max(v.pos[0])));
    let (z0, z1) = pedals.iter().fold((f32::MAX, f32::MIN), |a, v| (a.0.min(v.pos[2]), a.1.max(v.pos[2])));
    let p = camera::PIVOT;
    assert!(x0 < p[0] && p[0] < x1 && z0 < p[2] && p[2] < z1, "the anchor under the pedals ({x0}…{x1}, {z0}…{z1})");
    // Its own lines (feature edges, not every triangle's).
    let up = (b.upright_lines.end - b.upright_lines.start) as usize;
    let tris = (b.upright.end - b.upright.start) as usize / 3;
    assert!(up > 200 && up < tris, "{up} lines for {tris} triangles");
    println!(
        "counts: upright {} tris, {} lines; keys {} tris; floor {} lines; {} vertices in all",
        tris,
        up,
        b.keys.len() / 3,
        b.floor_lines.len(),
        b.solids.vertices.len()
    );
}

#[test]
fn keys_are_picked_candles_kept_off_and_the_eye_kept_out_whatever_the_sliders() {
    use iced::widget::shader::Program as _;
    use iced::{Point, Rectangle, mouse};
    let bounds = Rectangle::new(Point::ORIGIN, iced::Size::new(1440.0, 900.0));
    let eye = Eye::default();
    let spots: Vec<Point> = [-0.5, -0.1, 0.0, 0.2, 0.55].iter().map(|x| on_screen_at(&eye, [*x, scene::KEY_TOP, 0.2], bounds)).collect();
    let picks = |lines: f32, textures: f32| -> Vec<Option<u8>> {
        let room = super::Room::<()> { lines, textures, ..dummy() };
        let mut state = super::State::default();
        // Through the widget, as the pointer does it.
        spots
            .iter()
            .map(|p| {
                let _ = room.update(&mut state, &iced::Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)), bounds, mouse::Cursor::Available(*p));
                let k = match state.grip {
                    Some((super::Grip::Keys(k), _)) => k,
                    _ => None,
                };
                let _ = room.update(&mut state, &iced::Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)), bounds, mouse::Cursor::Available(*p));
                k
            })
            .collect()
    };
    let wire = picks(1.0, 0.0);
    assert!(wire.iter().all(Option::is_some), "{wire:?}");
    assert_eq!(picks(0.0, 1.0), wire);
    assert_eq!(picks(0.0, 0.0), wire, "the keys stay, whatever the sliders");
    // The candles keep off the footprint (to the toe blocks).
    let (hx, back, front) = scene::FOOTPRINT;
    for p in [[0.7, 0.3], [0.0, 0.0], [-0.74, front - 0.01], [0.3, back + 0.02]] {
        let q = scene::candle_kept(&ROOM, scene::FLOOR, p);
        let inside = q[0].abs() < hx + scene::CANDLE_R && q[1] > back - scene::CANDLE_R && q[1] < front + scene::CANDLE_R;
        assert!(!inside, "{p:?} → {q:?}");
    }
    for c in scene::CANDLES_AT {
        assert_eq!(scene::candle_kept(&ROOM, scene::FLOOR, c), c, "the places at first stand");
    }
    // Close up the eye never ends inside the piano.
    let mut e = Eye::default();
    for _ in 0..40 {
        e.wheel(-500.0);
    }
    for k in 0..24 {
        e.look(80.0, if k % 2 == 0 { 30.0 } else { -45.0 });
        settle(&mut e);
        let p = e.pose().pos;
        assert!(!(p[1] < 1.27 && p[0].abs() < 0.78 && p[2] > -0.37 && p[2] < 0.34), "in the upright: {p:?}");
    }
}

#[test]
fn hatching_is_clean_in_the_light_one_set_in_the_mid_tones_and_crossed_in_the_dark() {
    use super::hatch_weights;
    assert_eq!(hatch_weights(0.0), [0.0, 0.0], "light: no strokes");
    assert_eq!(hatch_weights(0.25), [0.0, 0.0]);
    assert_eq!(hatch_weights(0.5), [1.0, 0.0], "mid: one set");
    assert_eq!(hatch_weights(0.9), [1.0, 1.0], "dark: crossed");
    // Each set comes in steadily as the tone deepens.
    let mut last = [0.0, 0.0];
    for i in 0..=100 {
        let w = hatch_weights(i as f32 / 100.0);
        assert!(w[0] >= last[0] && w[1] >= last[1] && w[1] <= w[0], "{i}: {w:?} after {last:?}");
        last = w;
    }
    // The frame carries both switches.
    let f = super::Room::<()> { hatch_floor: true, ..dummy() }.frame(&Eye::default(), iced::Size::new(800.0, 600.0));
    assert_eq!(f.hatch, [false, true]);
}

// ---- the holographic pane

#[test]
fn the_panes_two_halves_are_level_at_their_birth_lines_and_never_cover_the_keys() {
    use super::holo::{self, BACK, FRONT, Half};
    use super::upright::SLIP_FRONT;
    for d in [0.0, 0.5, 3.0, 18.0] {
        let f = holo::at(Half::Front, 0.1, d, 0.0);
        let b = holo::at(Half::Back, 0.1, d, 0.0);
        assert!((f[1] - FRONT[0]).abs() < 1e-6 && (b[1] - BACK[0]).abs() < 1e-6, "level: parallel to the floor");
        assert!((f[2] - (FRONT[1] + d)).abs() < 1e-6 && (b[2] - (BACK[1] - d)).abs() < 1e-6, "front out to the player, back through the piano");
    }
    // The front half starts at the keys' lower front edge, over the key slip; the back at the
    // felt's top front edge, which shows over the black keys.
    assert!((FRONT[0] - (scene::KEY_TOP - 0.022)).abs() < 1e-6 && FRONT[1] == SLIP_FRONT && FRONT[1] > scene::KEY_FRONT);
    assert!(BACK[1] == scene::KEY_BACK && BACK[0] > scene::key_box(61).1[1], "the felt stands over the black keys");
    for p in LOWEST..=108u8 {
        let (lo, hi) = scene::key_box(p);
        assert!((holo::lane_x(p) - 0.5 * (lo[0] + hi[0])).abs() < 1e-6, "lanes are the keys' middles");
    }
    // Whatever a note's place, nothing of it is drawn between the birth lines (over the keys).
    for half in [Half::Front, Half::Back] {
        for (onset, away) in [(0.0, true), (0.3, true), (-0.2, false), (0.05, false), (2.0, false)] {
            let n = holo::Note { pitch: 60, colour: [1.0; 3], half, onset, away, held: 1.5, sound: 1.5, velocity: 90, sounding: false };
            for depth in [false, true] {
                if let Some((a, b)) = n.shown(depth) {
                    for k in 0..=20 {
                        let d = n.d_at(a + (b - a) * k as f32 / 20.0);
                        assert!(d >= -1e-5, "{n:?}: {d}");
                        let z = holo::at(half, 0.0, d.max(0.0), 0.0)[2];
                        assert!(z >= FRONT[1] - 1e-5 || z <= BACK[1] + 1e-5, "over the keys: {z}");
                    }
                }
            }
        }
    }
    assert_eq!((holo::behind(0.0), holo::behind(1.0)), (1.0, 0.0));
    let mut last = holo::fade(0.0);
    for i in 1..200 {
        let f = holo::fade(i as f32 * 0.1);
        assert!(f < last && f > 0.0, "the fade falls steadily, no hard end");
        last = f;
    }
}

#[test]
fn a_notes_height_follows_its_sounds_envelope() {
    use super::holo::{env, peak, release};
    let at = |t: f32, p: u8, v: u8| env(t, p, v, 100.0);
    // Struck: up at once, then dying away steadily.
    assert!(at(0.03, 60, 100) > 0.8 * peak(100));
    let mut last = at(0.03, 60, 100);
    for k in 1..200 {
        let e = at(0.03 + k as f32 * 0.05, 60, 100);
        assert!(e < last && e > 0.0, "decays monotonically after the attack");
        last = e;
    }
    assert!(at(0.2, 60, 120) > at(0.2, 60, 60), "harder is taller");
    assert!(at(2.0, 36, 100) / at(0.03, 36, 100) > at(2.0, 84, 100) / at(0.03, 84, 100), "low notes ring longer");
    // Let go: the damper takes it down fast; the top keys have none.
    assert!(env(1.2, 60, 100, 1.0) < 0.2 * env(1.0, 60, 100, 1.0));
    let natural = |p: u8| env(1.2, p, 100, 1.0) / env(1.2, p, 100, 100.0);
    assert!(natural(60) < 0.2 && natural(96) > 0.99, "the damper cuts a middle note; the top keys ring on");
    assert!(release(60) < release(96));
    // Flat at depth 0: one segment, the key's length only.
    let flat = super::Holo { note_depth: 0.0, ..super::Holo::default() };
    assert_eq!((flat.segments(), super::Holo::default().segments()), (1, super::holo::SEGMENTS));
    let n = super::holo::Note { pitch: 60, colour: [1.0; 3], half: super::holo::Half::Back, onset: 1.0, away: true, held: 0.5, sound: 0.5, velocity: 90, sounding: false };
    assert_eq!(n.len(false), 0.5);
    assert!(n.len(true) > 0.5, "with depth its release shows too");
}

#[test]
fn the_tail_fades_long_notes_to_the_tail_opacity_and_spares_short_ones() {
    use super::holo::tail_alpha;
    assert_eq!(tail_alpha(0.0, 3.0, 0.2), 1.0, "full at the head");
    assert!((tail_alpha(1.0, 3.0, 0.2) - 0.2).abs() < 1e-6, "the tail's opacity at the far end");
    assert!((tail_alpha(0.5, 3.0, 0.2) - 0.6).abs() < 1e-6);
    assert_eq!(tail_alpha(1.0, 0.4, 0.0), 1.0, "short notes stay full");
    assert_eq!(tail_alpha(1.0, 3.0, 1.0), 1.0);
    assert!(tail_alpha(1.0, 0.75, 0.0) > 0.0 && tail_alpha(1.0, 0.75, 0.0) < 1.0, "eased in between");
}

#[test]
fn the_panes_marks_carry_lines_then_notes() {
    use super::holo::{self, Cross, Half, LINE_VECS};
    let n = holo::Note { pitch: 61, colour: [1.0, 0.0, 0.0], half: Half::Front, onset: 0.6, away: false, held: 1.0, sound: 1.2, velocity: 127, sounding: true };
    let lines = [Cross { half: Half::Back, d: 0.3, bar: true }, Cross { half: Half::Front, d: 0.15, bar: false }];
    let m = holo::pack(&[n], &lines);
    assert_eq!(m.len(), LINE_VECS + 3);
    assert!((m[0][0] + 1000.301).abs() < 1e-3 && (m[0][1] - 0.151).abs() < 1e-5 && m[0][2] == 0.0);
    let [a, b, c] = [m[LINE_VECS], m[LINE_VECS + 1], m[LINE_VECS + 2]];
    assert!(a[0] == holo::lane_x(61) && a[1] == 0.6 && a[2] == 1.0 && a[3] == -(255.0 * 65536.0 + 1.0), "{a:?}");
    assert!(b[0] == 1.0 && b[1] == 1.0 && b[2] == 1.0 && b[3] == holo::ring(61));
    assert!(c[0] == 1.2 && c[1] == 1.0 && c[3] == 61.0);
}

#[test]
fn the_holographic_pane_is_display_only_a_drag_over_it_orbits_the_eye() {
    use super::holo::BACK;
    use iced::widget::shader::Program as _;
    use iced::{Point, Rectangle, mouse};
    let bounds = Rectangle::new(Point::ORIGIN, iced::Size::new(1440.0, 900.0));
    let mut room = dummy();
    room.roll.mode = super::RollMod::Holographic;
    let eye = Eye::default();
    let s = on_screen_at(&eye, [0.3, BACK[0], BACK[1] - 0.6], bounds);
    assert!(super::key_at(&eye, bounds, s).is_none() && room.candle_at_point(&eye, bounds, s).is_none());
    let mut state = super::State::default();
    let ev = |e: mouse::Event| iced::Event::Mouse(e);
    let _ = room.update(&mut state, &ev(mouse::Event::ButtonPressed(mouse::Button::Left)), bounds, mouse::Cursor::Available(s));
    assert!(matches!(state.grip, Some((super::Grip::Look, _))), "over the pane: the eye's orbit, as anywhere else");
    let _ = room.update(&mut state, &ev(mouse::Event::ButtonReleased(mouse::Button::Left)), bounds, mouse::Cursor::Available(s));
    assert!(state.grip.is_none());
}
