//! The contraption's shape, what the pointer is on, and its motion (time is stepped by hand).

use super::scene::{self, Look, Pose, Sight};
use super::sim::{Feel, Sim};
use super::{HOME_PITCH, HOME_YAW, knock_strength};
use crate::ui::object3d::camera::{self, Camera};
use crate::ui::object3d::mesh::len;
use iced::{Point, Rectangle};

fn look() -> Look {
    Look::of([10.0, 6.0], [1.3, 2.0], [0.38, 0.44], [0.3, 0.3], false, 0.2)
}

fn feel() -> Feel {
    Feel::of(300.0, 0.02, 20.0, 0.01, 2000.0)
}

fn bounds() -> Rectangle {
    Rectangle { x: 100.0, y: 50.0, width: 800.0, height: 500.0 }
}

/// Where a point of the contraption is seen in `bounds`.
fn seen(look: &Look, cam: &Camera, p: [f32; 3]) -> Point {
    let b = bounds();
    let m = camera::mul(&cam.view_proj(b.width / b.height), &look.model(cam));
    let q = camera::apply(&m, p);
    Point::new(b.x + (q[0] + 1.0) * 0.5 * b.width, b.y + (1.0 - q[1]) * 0.5 * b.height)
}

#[test]
fn the_shape_is_sound_however_it_stands() {
    let poses = [
        Pose::default(),
        Pose { tip: [1.2, -0.7], grab: 0.4, tilt: [0.2, -0.15], lift: -0.1 },
        Pose { tip: [-1.3, 1.3], grab: 1.0, tilt: [-0.2, 0.2], lift: 0.16 },
    ];
    for on_stick in [false, true] {
        let look = Look { on_stick, ..look() };
        for pose in poses {
            let m = scene::build(&look, &pose);
            assert!(m.vertices.len() <= super::gpu::MAX_VERTICES && m.indices.len() <= super::gpu::MAX_INDICES, "it fits its buffers");
            assert_eq!(m.indices.len() % 3, 0);
            assert!(m.indices.iter().all(|i| (*i as usize) < m.vertices.len()), "every corner is a vertex");
            for v in &m.vertices {
                assert!(v.pos.iter().chain(&v.normal).all(|x| x.is_finite()), "finite");
                assert!((len(v.normal) - 1.0).abs() < 1e-3, "unit normals: {:?}", v.normal);
            }
        }
    }
}

#[test]
fn every_size_the_sliders_allow_stays_within_its_box() {
    for stick in [[3.0, 1.0], [40.0, 20.0], [40.0, 1.0]] {
        for mount in [[0.0, 0.0], [1.0, 1.0], [0.5, 0.5]] {
            let look = Look::of(stick, [3.0, 10.0], mount, [0.9, 0.9], false, 0.45);
            let reach = look.reach();
            let m = scene::build(&look, &Pose { tip: [reach, -reach], grab: 0.3, tilt: [scene::MAX_TILT; 2], lift: scene::MAX_LIFT });
            let (lo, hi) = look.bounds();
            for v in &m.vertices {
                for a in 0..3 {
                    assert!(v.pos[a] > lo[a] - 0.6 && v.pos[a] < hi[a] + 0.6, "{:?} outside {lo:?} … {hi:?}", v.pos);
                }
            }
        }
    }
}

#[test]
fn the_bent_stick_keeps_its_length_and_its_foot() {
    let look = look();
    let straight = scene::centre_line(&look, &Pose::default());
    let bent = scene::centre_line(&look, &Pose { tip: [1.1, 0.5], ..Pose::default() });
    let long = |l: &[[f32; 3]]| l.windows(2).map(|w| len([w[1][0] - w[0][0], w[1][1] - w[0][1], w[1][2] - w[0][2]])).sum::<f32>();
    assert!((long(&straight) - look.length).abs() < 1e-3);
    assert!((long(&bent) - look.length).abs() < 1e-3, "bending does not stretch it");
    assert_eq!(bent[0], straight[0], "the foot stays where it is clamped");
    let (tip, top) = (bent[bent.len() - 1], straight[straight.len() - 1]);
    assert!(tip[0] > top[0] + 0.5 && tip[2] > top[2] + 0.2 && tip[1] < top[1], "the tip goes with the pull, and down a little");
}

#[test]
fn the_pointer_finds_the_stick_and_the_plate_from_any_side() {
    let look = look();
    for (yaw, pitch) in [(HOME_YAW, HOME_PITCH), (2.4, 0.9), (-2.0, 0.15)] {
        let cam = Camera::homed(yaw, pitch);
        // Half way up the stick.
        let foot = look.foot();
        let p = seen(&look, &cam, [foot[0], 0.5 * look.length, foot[2]]);
        let sight = look.sight(&cam, bounds(), p);
        let h = scene::on_stick(&sight, &look, super::NEAR).expect("the pointer is on the stick");
        assert!((h - 0.5).abs() < 0.03, "at its height: {h}");
        // A place on the plate away from the stick.
        let p = seen(&look, &cam, look.on_plate([0.8, 0.2]));
        let sight = look.sight(&cam, bounds(), p);
        let at = scene::on_plate(&sight, &look).expect("the pointer is on the plate");
        assert!((at[0] - 0.8).abs() < 0.01 && (at[1] - 0.2).abs() < 0.01, "at its place: {at:?}");
        // Far beside it: neither.
        let sight = look.sight(&cam, bounds(), Point::new(105.0, 60.0));
        assert!(scene::on_stick(&sight, &look, super::NEAR).is_none() && scene::on_plate(&sight, &look).is_none());
    }
}

#[test]
fn a_pull_follows_the_pointer_and_ends_at_the_longest() {
    let look = look();
    let cam = Camera::homed(0.0, 0.5);
    let foot = look.foot();
    let held = [foot[0], 0.8 * look.length, foot[2]];
    let at = |dx: f32| scene::pull(&look.sight(&cam, bounds(), Point::new(seen(&look, &cam, held).x + dx, seen(&look, &cam, held).y)), &look, 0.8);
    let none = at(0.0);
    assert!(none[0].abs() < 0.02 && none[1].abs() < 0.02, "no move, no pull: {none:?}");
    let (little, more) = (at(20.0), at(40.0));
    assert!(more[0] > little[0] && little[0] > 0.0, "to the right is along the plate, seen from the front: {little:?} {more:?}");
    let far = at(4000.0);
    assert!((far[0] * far[0] + far[1] * far[1]).sqrt() <= 1.0 + 1e-5, "never longer than the longest: {far:?}");
    assert_eq!(at(-40.0)[0].signum(), -1.0, "and to the left, back");
}

#[test]
fn a_pluck_swings_back_and_comes_to_rest() {
    let feel = feel();
    let mut sim = Sim::default();
    assert!(!sim.moving(&feel), "still at first");
    sim.hold([0.8, -0.3], 0.7);
    assert!(sim.moving(&feel), "the plate leans with the pull");
    for _ in 0..600 {
        sim.advance(1.0 / 60.0, &feel);
    }
    assert!(!sim.moving(&feel), "held still, it stops");
    assert_eq!(sim.tip[0].at, 0.8, "the tip is where the hand has it");
    assert!(sim.plate().0[0] > 0.0, "the plate leaning with it");
    sim.release();
    assert!(sim.moving(&feel));
    let mut crossed = false;
    let mut frames = 0;
    while sim.moving(&feel) && frames < 60 * 60 {
        sim.advance(1.0 / 60.0, &feel);
        crossed |= sim.tip[0].at < -0.05;
        assert!(sim.tip[0].at.abs() <= 0.8 + 1e-4, "never farther than it was pulled");
        frames += 1;
    }
    assert!(crossed, "it swings through and past");
    assert!(!sim.moving(&feel) && frames > 30, "it rests in the end (after {frames} frames), not at once");
    assert_eq!((sim.tip[0].at, sim.tip[1].at, sim.plate()), (0.0, 0.0, ([0.0, 0.0], 0.0)), "exactly at rest");
}

#[test]
fn a_knock_dips_the_plate_where_it_lands_then_rests() {
    let feel = feel();
    let mut sim = Sim::default();
    sim.knock([0.9, 0.5], 1.0, &feel);
    assert!(sim.moving(&feel));
    sim.advance(0.03, &feel);
    let (tilt, lift) = sim.plate();
    assert!(lift < 0.0 && tilt[0] > 0.0 && tilt[1].abs() < 1e-6, "down, and down most at the knocked side: {tilt:?} {lift}");
    let mut soft = Sim::default();
    soft.knock([0.9, 0.5], 0.2, &feel);
    soft.advance(0.03, &feel);
    assert!(soft.plate().1.abs() < lift.abs(), "a softer knock moves it less");
    let mut frames = 0;
    while sim.moving(&feel) && frames < 60 * 60 {
        sim.advance(1.0 / 60.0, &feel);
        frames += 1;
    }
    assert!(!sim.moving(&feel), "it rests");
}

#[test]
fn the_instruments_settings_show_in_how_it_moves() {
    let stiff = Feel::of(1200.0, 0.002, 60.0, 0.01, 50_000.0);
    let soft = Feel::of(60.0, 0.2, 6.0, 0.3, 200.0);
    assert!(stiff.stick_hz > soft.stick_hz && stiff.plate_hz > soft.plate_hz, "stiffer swings faster");
    assert!(stiff.stick_tau > soft.stick_tau && stiff.plate_tau > soft.plate_tau, "lossier dies sooner");
    assert!(soft.give > stiff.give, "softer springs give more");
}

#[test]
fn a_faster_pointer_knocks_harder_and_alt_softly() {
    assert!(knock_strength(0.0, false) < knock_strength(400.0, false) && knock_strength(400.0, false) < knock_strength(5000.0, false));
    assert!(knock_strength(5000.0, false) <= 1.0 && knock_strength(0.0, false) > 0.0);
    assert!(knock_strength(5000.0, true) < knock_strength(0.0, false));
}

#[test]
fn the_sight_through_the_middle_runs_from_the_eye_at_the_middle() {
    let look = look();
    let cam = Camera::homed(0.3, 0.2);
    let b = bounds();
    let Sight { from, dir } = look.sight(&cam, b, Point::new(b.x + 0.5 * b.width, b.y + 0.5 * b.height));
    // The middle of what is drawn is on it.
    let c = [0.0, 0.5 * (look.length - scene::DROP), 0.0];
    let to = [c[0] - from[0], c[1] - from[1], c[2] - from[2]];
    let along = to[0] * dir[0] + to[1] * dir[1] + to[2] * dir[2];
    let off = len([to[0] - along * dir[0], to[1] - along * dir[1], to[2] - along * dir[2]]);
    assert!(off < 1e-3 && along > 0.0, "off by {off}");
}
