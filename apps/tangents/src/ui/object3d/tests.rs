use super::camera::{self, Camera, HOME_DIST, HOME_PITCH, HOME_YAW, MAX_DIST, MIN_DIST, PITCH_LIMIT};
use super::mesh::{self, cross, dot, len};
use std::time::{Duration, Instant};

#[test]
fn the_ribbon_has_a_few_thousand_triangles_and_no_stray_indices() {
    let m = mesh::ribbon();
    let n = m.triangles();
    assert!((4000..12000).contains(&n), "{n} triangles");
    assert_eq!(m.vertices.len(), mesh::RINGS * mesh::profile().len());
    assert!(m.indices.iter().all(|&i| (i as usize) < m.vertices.len()));
    assert_eq!(m.vertex_bytes().len() as u64, m.vertices.len() as u64 * mesh::STRIDE);
}

#[test]
fn every_normal_is_unit_length() {
    for v in mesh::ribbon().vertices {
        assert!((len(v.normal) - 1.0).abs() < 1e-4, "{:?}", v);
    }
}

#[test]
fn the_ribbon_is_centred_and_about_as_long_as_planned() {
    let (lo, hi) = mesh::bounds(&mesh::ribbon().vertices);
    for k in 0..3 {
        assert!((lo[k] + hi[k]).abs() < 1e-4, "centred on axis {k}: {lo:?} {hi:?}");
    }
    let length = hi[0] - lo[0];
    // The path's length, plus a little where the banked ends reach past it.
    assert!(length > mesh::LENGTH && length < mesh::LENGTH + 2.0 * mesh::HALF_W, "length {length}");
    // Its waves and banking stay inside a box the view frames.
    assert!(hi[1] < 0.75 && hi[2] < 0.85, "{hi:?}");
}

#[test]
fn every_triangle_faces_out() {
    let m = mesh::ribbon();
    let mut faced = 0;
    for t in m.indices.chunks(3) {
        let [a, b, c] = [t[0], t[1], t[2]].map(|k| m.vertices[k as usize]);
        let g =
            cross([b.pos[0] - a.pos[0], b.pos[1] - a.pos[1], b.pos[2] - a.pos[2]], [c.pos[0] - a.pos[0], c.pos[1] - a.pos[1], c.pos[2] - a.pos[2]]);
        if len(g) < 1e-7 {
            continue;
        }
        let n = [a.normal, b.normal, c.normal].iter().fold([0.0; 3], |s, n| [s[0] + n[0], s[1] + n[1], s[2] + n[2]]);
        assert!(dot(g, n) > 0.0, "a triangle faces in: {t:?} g {g:?} {a:?} {b:?} {c:?}");
        faced += 1;
    }
    assert!(faced > m.triangles() * 9 / 10);
}

#[test]
fn the_inlay_is_marked_on_the_top_face_only() {
    let p = mesh::profile();
    let top: Vec<_> = p.iter().filter(|q| q.2 == 1.0).collect();
    assert!(top.len() >= 20);
    assert!(top.iter().any(|q| q.0.abs() < mesh::CHANNEL_HW));
    // The top face sits above the middle; its channels dip below its ridges.
    let ridge = top.iter().map(|q| q.1).fold(f32::MIN, f32::max);
    let floor = top.iter().map(|q| q.1).fold(f32::MAX, f32::min);
    assert!(ridge > floor + 0.02 && floor > 0.0);
}

#[test]
fn a_turn_of_a_quarter_brings_the_front_to_the_right() {
    let mut cam = Camera::default();
    cam.yaw = std::f32::consts::FRAC_PI_2;
    cam.pitch = 0.0;
    let p = camera::apply(&cam.model(), [0.0, 0.0, 1.0]);
    assert!((p[0] - 1.0).abs() < 1e-5 && p[2].abs() < 1e-5, "{p:?}");
    // Pitch: the front tips down.
    let mut cam = Camera::default();
    cam.yaw = 0.0;
    cam.pitch = 0.3;
    let p = camera::apply(&cam.model(), [0.0, 0.0, 1.0]);
    assert!(p[1] < 0.0);
}

#[test]
fn the_origin_projects_to_the_middle_in_front_of_the_eye() {
    let cam = Camera::default();
    let p = camera::apply(&cam.view_proj(1.5), [0.0, 0.0, 0.0]);
    assert!(p[0].abs() < 1e-5 && p[1].abs() < 1e-5);
    assert!(p[2] > 0.0 && p[2] < 1.0, "depth {}", p[2]);
}

fn settle(cam: &mut Camera, from: Instant) -> Duration {
    let mut t = from;
    for _ in 0..2000 {
        if !cam.moving() {
            return t - from;
        }
        t += Duration::from_millis(16);
        cam.step(t);
    }
    panic!("still moving after 32 s: {cam:?}");
}

#[test]
fn zoom_stays_within_its_limits_and_glides_there() {
    let mut cam = Camera::default();
    for _ in 0..200 {
        cam.zoom(0.5);
    }
    assert!((cam.target_distance() - MIN_DIST).abs() < 1e-3);
    let took = settle(&mut cam, Instant::now());
    assert!((cam.distance() - MIN_DIST).abs() < 1e-3);
    assert!(took < Duration::from_millis(600), "{took:?}");
    for _ in 0..200 {
        cam.zoom(-0.5);
    }
    settle(&mut cam, Instant::now());
    assert!((cam.distance() - MAX_DIST).abs() < 1e-2);
}

#[test]
fn a_flick_spins_on_and_stops_in_finite_time() {
    let mut cam = Camera::default();
    let t0 = Instant::now();
    cam.press();
    for k in 1..=5 {
        cam.drag(30.0, 4.0, t0 + Duration::from_millis(16 * k));
    }
    let up = t0 + Duration::from_millis(16 * 5 + 5);
    cam.release(up);
    assert!(cam.moving(), "a flick carries on");
    let yaw = cam.yaw;
    let took = settle(&mut cam, up);
    assert!(cam.yaw > yaw + 0.5, "it coasted on: {} → {}", yaw, cam.yaw);
    assert!(took < Duration::from_secs(4), "{took:?}");
    assert!(cam.pitch.abs() <= PITCH_LIMIT);
}

#[test]
fn a_hold_before_letting_go_does_not_spin() {
    let mut cam = Camera::default();
    let t0 = Instant::now();
    cam.press();
    cam.drag(30.0, 0.0, t0);
    cam.drag(30.0, 0.0, t0 + Duration::from_millis(16));
    cam.release(t0 + Duration::from_millis(400));
    assert!(!cam.moving());
}

#[test]
fn pitch_stops_short_of_the_poles() {
    let mut cam = Camera::default();
    cam.press();
    cam.drag(0.0, 10_000.0, Instant::now());
    assert!((cam.pitch - PITCH_LIMIT).abs() < 1e-6);
}

#[test]
fn a_reset_glides_home_from_anywhere() {
    let mut cam = Camera::default();
    cam.press();
    cam.drag(900.0, -120.0, Instant::now());
    cam.release(Instant::now() + Duration::from_secs(1));
    cam.pan_by(80.0, 40.0, 400.0);
    cam.zoom(0.8);
    settle(&mut cam, Instant::now());
    cam.reset();
    let took = settle(&mut cam, Instant::now());
    assert!(took < Duration::from_secs(2), "{took:?}");
    assert_eq!((cam.yaw, cam.pitch, cam.pan), (HOME_YAW, HOME_PITCH, [0.0, 0.0]));
    assert!((cam.distance() - HOME_DIST).abs() < 1e-3);
}

#[test]
fn the_shadow_sits_under_the_object() {
    let cam = Camera::default();
    let s = super::shadow(&cam);
    let (lo, hi) = mesh::bounds(&mesh::ribbon().vertices);
    let r = (0..3).map(|k| hi[k].max(-lo[k])).fold(0.0, f32::max);
    assert!(s[2] < 0.0 && s[2] > -r - 0.5, "ground {}", s[2]);
    assert!(s[3] > 0.0 && s[4] > 0.0 && s[5] > 0.0);
}
