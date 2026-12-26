//! Where things are, what the pointer is on, and that what moves comes to rest.

use super::gpu::{MAX_INDICES, MAX_VERTICES};
use super::scene::{Beater, Layout, build, lands, under};
use super::sim::{Feel, Motion, Sim};
use super::*;
use crate::ui::object3d::mesh::len;
use soundcraft_dsp::plugins::contraption::presets::PRESETS;
use soundcraft_dsp::plugins::contraption::{Body, Hold as Held, Joint, Spot as Place};

fn bounds() -> Rectangle {
    Rectangle { x: 0.0, y: 0.0, width: 1400.0, height: 900.0 }
}

/// Everything there can be, joined to each other in a ring.
fn full() -> Contraption {
    let mut c = PRESETS[1].contraption;
    c.bodies = [Body { size: 300.0, ..c.bodies[0] }; BODIES];
    for (i, j) in c.joints.iter_mut().enumerate() {
        *j = Joint { hold: Held::Spring, from: Place::on(i, 0.1, 0.9), to: Place::on((i + 1) % BODIES, 0.9, 0.1), ..Joint::NONE };
    }
    c
}

#[test]
fn every_contraption_fits_its_buffers_and_its_view() {
    for c in PRESETS.iter().map(|p| p.contraption).chain([full(), Contraption::EMPTY]) {
        let l = Layout::of(&c);
        let handles: Vec<Handle> = (0..14).map(|i| Handle { mark: crate::ui::place_pad::Mark::Exciter, body: i % BODIES, at: [0.5, 0.5] }).collect();
        let mesh = build(&c, &l, &[Motion::default(); BODIES], &handles, [0.0; 2], true);
        assert!(
            mesh.vertices.len() <= MAX_VERTICES && mesh.indices.len() <= MAX_INDICES,
            "{} vertices, {} indices",
            mesh.vertices.len(),
            mesh.indices.len()
        );
        assert!(mesh.indices.iter().all(|i| (*i as usize) < mesh.vertices.len()));
        assert!(mesh.vertices.iter().all(|v| v.pos.iter().chain(&v.normal).all(|x| x.is_finite())));
        assert!(len(l.max) < 1.8, "no larger than the hand can hold: {:?}", l.max);
    }
}

#[test]
fn what_stands_stands_and_what_hangs_hangs() {
    let stick = Layout::of(&PRESETS[0].contraption);
    let (foot, spot) = (stick.rest(1, [0.0, 0.5]).unwrap(), stick.rest(0, [0.38, 0.44]).unwrap());
    assert!(len([foot[0] - spot[0], foot[1] - spot[1], foot[2] - spot[2]]) < 1e-3, "the stick's foot is where it is mounted");
    let sheets = Layout::of(&PRESETS[4].contraption);
    let (a, b) = (sheets.rest(0, [0.85, 0.8]).unwrap(), sheets.rest(1, [0.3, 0.35]).unwrap());
    assert!((a[0] - b[0]).abs() < 1e-3 && (a[2] - b[2]).abs() < 1e-3 && a[1] > b[1] + 0.05, "one over the other: {a:?} {b:?}");
}

#[test]
fn the_place_under_the_pointer_is_the_place_pressed() {
    let cam = first();
    for p in &PRESETS {
        let l = Layout::of(&p.contraption);
        for (b, body) in p.contraption.bodies.iter().enumerate().filter(|(_, b)| b.kind != Kind::None) {
            for at in [[0.5, 0.5], [0.9, 0.2], [0.8, 0.9]] {
                let q = seen(&cam, bounds(), l.rest(b, at).unwrap());
                let s = sight(&cam, bounds(), q);
                let hit = lands(&l, b, &s).unwrap().at;
                assert!((hit[0] - at[0]).abs() < 0.02, "{} {b}: {hit:?} for {at:?}", p.name);
                if matches!(body.kind, Kind::Plate | Kind::Bar) {
                    assert!((hit[1] - at[1]).abs() < 0.02, "{} {b}: {hit:?} for {at:?}", p.name);
                }
                assert!(under(&l, &s, NEAR).is_some() && is_near(&l, &cam, bounds(), q));
            }
        }
        assert!(!is_near(&l, &cam, bounds(), Point::new(20.0, 450.0)), "the window's edge is the app's");
    }
}

#[test]
fn what_is_struck_moves_and_comes_to_rest() {
    for p in &PRESETS {
        let c = &p.contraption;
        let feel = Feel::of(c);
        let mut s = Sim::default();
        s.note(c, &feel, 60, 1.0);
        s.trigger(c, &feel, 1, 1.0);
        for b in 0..BODIES {
            s.knock(&feel, b, [0.2, 0.3], 1.0);
            s.shake(&feel, b, [0.4, 0.6], 1.0);
        }
        assert!(s.moving());
        let mut frames = 0;
        while s.moving() && frames < 60 * 60 {
            s.advance(1.0 / 60.0, &feel);
            frames += 1;
            let all = s.bodies.iter().flat_map(|m| m.bumps.iter().chain(&m.tilt).chain(&m.tip).chain([&m.lift]));
            assert!(all.into_iter().all(|x| x.at.is_finite() && x.at.abs() < 4.0), "{}", p.name);
        }
        assert!(frames > 20 && frames < 60 * 60, "{}: still after {frames} frames", p.name);
    }
}

/// An exciter waits close over the plate, a third of its head's width whatever its weight, and comes
/// down onto it, not through it.
#[test]
fn an_exciter_waits_close_over_the_plate_and_comes_down_to_it() {
    let mut c = PRESETS[0].contraption;
    for x in &mut c.exciters {
        *x = soundcraft_dsp::plugins::contraption::Exciter { way: soundcraft_dsp::plugins::contraption::Way::Strike, at: Place::on(0, 0.4, 0.5), ..*x };
    }
    let mut heads = Vec::new();
    for weight in [0.0, 0.5, 1.0] {
        c.exciters.iter_mut().for_each(|x| x.weight = weight);
        let under = |dip: f32| -> Vec<(f32, f32)> { Beater::all(&c, [dip; 2]).map(|b| (b.heights()[0] - b.head, b.head)).collect() };
        assert_eq!(under(0.0).len(), 2);
        for (gap, head) in under(0.0) {
            assert!((gap - 2.0 * head / 3.0).abs() < 1e-6, "{weight}: {gap} over the plate, its head {head} round");
            heads.push(head);
        }
        assert!(under(1.0).iter().all(|(gap, _)| gap.abs() < 1e-6), "{weight}: down it touches the plate");
        // Its spring is never squeezed to nothing and its rod always comes out over the collar.
        for dip in [-0.6, 0.0, 1.0] {
            for b in Beater::all(&c, [dip; 2]) {
                let [head, low, top, end] = b.heights();
                assert!(head < low && low + 0.05 < top && top < end, "{weight} {dip}: {:?}", b.heights());
            }
        }
    }
    assert!(heads.iter().any(|h| *h != heads[0]), "heavier ones are larger");
}
