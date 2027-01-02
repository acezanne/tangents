//! Where things are, what the pointer is on, and that what moves comes to rest.

use super::gpu::{MAX_INDICES, MAX_VERTICES};
use super::scene::{Beater, Layout, build, lands, under};
use super::sim::{Feel, Motion, Sim};
use super::*;
use crate::ui::object3d::mesh::len;
use soundcraft_dsp::plugins::contraption::chain::{Chain, LENGTHS};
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
        let mesh = build(&c, &l, &[Motion::default(); BODIES], &handles, Moves::default(), true);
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
                if body.kind.lies() {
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
        s.trigger(c, &feel, 0, 1.0);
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

/// What a view told.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Did {
    Hand(Hand),
    Mark,
    Wheel(Wheel, i8),
    Air(Air),
}

fn watched(sounds: ContraptionReading, animate: bool) -> View<'static, Did> {
    let contraption = PRESETS[1].contraption;
    let t = contraption.transducer.at;
    View {
        contraption,
        springs: false,
        body: Color::WHITE,
        inlay: Color::WHITE,
        dark: true,
        handles: vec![Handle { mark: Mark::Transducer, body: t.body.unwrap(), at: [t.x, t.y] }],
        sounds: Some(sounds),
        animate,
        calm: false,
        set_off: Default::default(),
        aura: 0.0,
        room: [0.0; 4],
        back: Color::BLACK,
        eye: None,
        on_hand: Did::Hand,
        on_mark: Box::new(|_, _| Did::Mark),
        on_wheel: Box::new(|wheel, dir, _| Did::Wheel(wheel, dir)),
        on_air: Box::new(Did::Air),
    }
}

/// Every strike by a note since the last frame is seen, once; not those before the first, nor a count
/// begun again, nor any while they are to be left still.
#[test]
fn what_notes_strike_is_seen_to_be_struck() {
    let now = Instant::now();
    let mut r = ContraptionReading::default();
    r.exciters[0] = (u32::MAX, 0.8);
    let mut state = State::default();
    watched(r, true).redraw(&mut state, now);
    assert!(!state.sim.moving(), "struck before it was looked at");
    r.exciters[0].0 = 1;
    watched(r, true).redraw(&mut state, now);
    assert!(state.sim.dips[0].at > 0.0 && state.sim.dips[1].at == 0.0 && state.sim.bodies[0].lift.speed != 0.0);
    // Two by place at once: as far as both push it.
    let pushed = |places: u32| {
        let mut state = State::default();
        let mut r = ContraptionReading { places: 6, struck: [(Place::on(0, 0.3, 0.3), 1.0); SEEN], ..Default::default() };
        watched(r, true).redraw(&mut state, now);
        r.places += places;
        watched(r, true).redraw(&mut state, now);
        assert_eq!(state.sim.dips[0].at, 0.0);
        state.sim.bodies[0].lift.speed.abs()
    };
    assert!(pushed(1) > 0.0 && pushed(2) > 1.5 * pushed(1) && pushed(100_000) == 0.0);
    let mut still = State::default();
    watched(r, false).redraw(&mut still, now);
    r.exciters[0].0 = 9;
    watched(r, false).redraw(&mut still, now);
    assert!(!still.sim.moving(), "left still");
    watched(r, true).redraw(&mut still, now);
    assert!(!still.sim.moving(), "and not made up for later");
}

/// So is what a gamepad's bumpers set off, whether or not the notes are left still.
#[test]
fn what_a_gamepad_sets_off_is_seen_to_be_struck() {
    let now = Instant::now();
    let mut state = State::default();
    let mut frame = |count: u32| {
        View { set_off: [(0, 0.0), (count, 0.8)], ..watched(ContraptionReading::default(), false) }.redraw(&mut state, now);
        [0, 1].map(|e| state.sim.dips[e].at > 0.0)
    };
    assert_eq!([frame(3), frame(3)], [[false; 2]; 2], "set off before it was looked at");
    assert_eq!(frame(4), [false, true]);
}

/// While the transducer plays rings run out from it, the loudest where it was loud; then all is still.
#[test]
fn rings_run_out_from_the_transducer_and_die_away() {
    let mut now = Instant::now();
    let mut state = State::default();
    let mut frame = |state: &mut State, shake: f32| {
        now += std::time::Duration::from_millis(16);
        watched(ContraptionReading { shake, ..Default::default() }, true).redraw(state, now).is_some()
    };
    assert!(!frame(&mut state, 0.0));
    (0..12).for_each(|_| assert!(frame(&mut state, 0.5)));
    // (The levels follow eight numbers about where they are.)
    let far = |s: &State| s.waves.floats([0.0; 3], 0.1)[8..].iter().rposition(|l| *l > 0.0);
    let near = far(&state);
    (0..12).for_each(|_| assert!(frame(&mut state, 0.0)));
    assert!(far(&state) > near && state.waves.floats([0.0; 3], 0.1)[8] == 0.0, "on their way, and none after them");
    let v = watched(ContraptionReading::default(), true);
    let l = Layout::of(&v.contraption);
    let (at, r) = scene::transducer(&l, &[Motion::default(); BODIES], &v.handles).unwrap();
    assert!(r > 0.0 && (0..3).all(|k| at[k] >= l.min[k] - 1e-3 && at[k] <= l.max[k] + 1e-3), "{at:?} in {:?} {:?}", l.min, l.max);
    let frames = (0..60 * 60).take_while(|_| frame(&mut state, 0.0)).count();
    assert!(frames < 60 * 60 && !state.waves.moving());
}

/// An exciter waits close over the plate, a third of its head's width whatever its weight, and comes
/// down onto it, not through it.
#[test]
fn an_exciter_waits_close_over_the_plate_and_comes_down_to_it() {
    let mut c = PRESETS[0].contraption;
    for x in &mut c.exciters {
        *x = soundcraft_dsp::plugins::contraption::Exciter {
            way: soundcraft_dsp::plugins::contraption::Way::Strike,
            at: Place::on(0, 0.4, 0.5),
            ..*x
        };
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

/// A drag goes by where the pointer is, not by the place a move's event names: in a plugin's
/// window on a screen of two pixels a point the two differ, and what was pressed must not jump.
#[test]
fn a_drag_goes_by_the_pointer_whatever_the_moves_event_says() {
    let view = watched(ContraptionReading::default(), false);
    let (from, to) = (Point::new(700.0, 450.0), Point::new(730.0, 470.0));
    let dragged = |said: Point| {
        let mut state = State::default();
        let _ = view.mouse(&mut state, &mouse::Event::ButtonPressed(mouse::Button::Right), bounds(), mouse::Cursor::Available(from));
        let _ = view.mouse(&mut state, &mouse::Event::CursorMoved { position: said }, bounds(), mouse::Cursor::Available(to));
        state.view.camera.pan
    };
    let (same, doubled) = (dragged(to), dragged(Point::new(2.0 * to.x, 2.0 * to.y)));
    assert_ne!(same, State::default().view.camera.pan, "the drag moved the view");
    assert_eq!(same, doubled);
}

/// A place close to it that is not on it.
fn beside(v: &View<Did>) -> Point {
    let (l, cam) = (Layout::of(&v.contraption), first());
    let mut down = (0..450).map(|y| Point::new(700.0, y as f32)).filter(|p| is_near(&l, &cam, bounds(), *p));
    down.find(|p| !v.cymbal_at(&cam, bounds(), *p)).expect("room over it")
}

/// A cymbal is played where the pointer is on it: struck and held, its stick pushed by the wheel, grabbed by
/// the right button, the two hands apart. With cmd or ctrl held the pointer moves the view there, as it does
/// beside it.
#[test]
fn a_cymbal_is_played_with_the_mouse_and_cmd_moves_the_view_over_it() {
    use iced::widget::shader::Program;
    use mouse::Button::{Left, Right};
    let mut v = View { handles: Vec::new(), ..watched(ContraptionReading::default(), false) };
    v.contraption.bodies[0].kind = Kind::Cymbal;
    let on = |at| seen_from_home(&v.contraption, bounds(), 0, at);
    let (here, there, beside) = (on([0.5, 0.8]), on([0.7, 0.6]), beside(&v));
    assert!(!v.cymbal_at(&first(), bounds(), beside));
    let mut state = State::default();
    let home = |s: &State| (s.view.camera.yaw, s.view.camera.pitch) == (first().yaw, first().pitch);
    let mut told = |state: &mut State, e: mouse::Event, p: Point| {
        v.update(state, &iced::Event::Mouse(e), bounds(), mouse::Cursor::Available(p)).and_then(|a| a.into_inner().0)
    };
    let to = |position| mouse::Event::CursorMoved { position };
    let wheel = |y| mouse::Event::WheelScrolled { delta: mouse::ScrollDelta::Lines { x: 0.0, y } };
    let (down, up) = (mouse::Event::ButtonPressed, mouse::Event::ButtonReleased);

    let Some(Did::Hand(Hand::Play { body: 0, at, .. })) = told(&mut state, down(Left), here) else { panic!("struck") };
    assert!((at[0] - 0.5).abs() < 0.03 && (at[1] - 0.8).abs() < 0.03, "{at:?}");
    let Some(Did::Hand(Hand::Aim { at, .. })) = told(&mut state, to(there), there) else { panic!("it goes along") };
    assert!((at[0] - 0.7).abs() < 0.03 && (at[1] - 0.6).abs() < 0.03, "{at:?}");
    assert!(matches!(told(&mut state, wheel(1.0), there), Some(Did::Wheel(Wheel::Push, d)) if d > 0), "up is more");
    assert_eq!(told(&mut state, down(Right), there), Some(Did::Hand(Hand::Grab)));
    assert_eq!(told(&mut state, up(Left), there), Some(Did::Hand(Hand::Rest)));
    assert!(matches!(told(&mut state, wheel(-1.0), there), Some(Did::Wheel(Wheel::Push, d)) if d < 0));
    assert_eq!(told(&mut state, up(Right), beside), Some(Did::Hand(Hand::Drop)), "wherever it is let go");
    assert!(home(&state), "the view was left alone");

    let drag = |state: &mut State, told: &mut dyn FnMut(&mut State, mouse::Event, Point) -> Option<Did>, from: Point| {
        let to_ = Point::new(from.x + 60.0, from.y);
        [told(state, down(Left), from), told(state, to(to_), to_), told(state, up(Left), to_), told(state, wheel(1.0), to_)]
    };
    assert_eq!(drag(&mut state, &mut told, beside), [None; 4]);
    assert!(!home(&state), "beside it the view turns");
    for held in [keyboard::Modifiers::LOGO, keyboard::Modifiers::CTRL] {
        let mut state = State::default();
        let _ = v.update(&mut state, &iced::Event::Keyboard(keyboard::Event::ModifiersChanged(held)), bounds(), mouse::Cursor::Unavailable);
        assert_eq!(drag(&mut state, &mut told, here), [None; 4], "{held:?}");
        assert!(!home(&state), "{held:?}: over it too");
    }
}

/// The microphones' holder is taken wherever it stands and goes with the pointer: after a drag the part taken is
/// where the pointer is, and the next drag begins from there.
#[test]
fn the_microphones_go_where_their_holder_is_dragged() {
    use mouse::Button::Left;
    let mut v = View { handles: Vec::new(), ..watched(ContraptionReading::default(), false) };
    v.contraption.bodies[0].kind = Kind::Cymbal;
    v.contraption.mics = Mics { on: true, angles: [-30.0, 40.0], apart: 0.5, ..Mics::USUAL };
    let find = |v: &View<Did>, grip: Grip| {
        let l = Layout::of(&v.contraption);
        let cam = first();
        let all = (0..225).flat_map(|y| (0..350).map(move |x| Point::new(4.0 * x as f32, 4.0 * y as f32)));
        let of: Vec<Point> = all.filter(|p| v.grip_at(&l, &cam, bounds(), *p) == Some(grip)).collect();
        let n = of.len().max(1) as f32;
        (!of.is_empty()).then(|| Point::new(of.iter().map(|p| p.x).sum::<f32>() / n, of.iter().map(|p| p.y).sum::<f32>() / n))
    };
    for grip in [Grip::Knot, Grip::Clamp(0), Grip::Clamp(1), Grip::Front(0), Grip::Front(1)] {
        let from = find(&v, grip).unwrap_or_else(|| panic!("{grip:?} is to be seen"));
        let mut state = State::default();
        let mut told = |e: mouse::Event, p: Point| {
            use iced::widget::shader::Program;
            v.update(&mut state, &iced::Event::Mouse(e), bounds(), mouse::Cursor::Available(p)).and_then(|a| a.into_inner().0)
        };
        let Some(Did::Air(Air { grip: g, input: XyInput::Begin(_), .. })) = told(mouse::Event::ButtonPressed(Left), from) else {
            panic!("{grip:?} is taken")
        };
        assert_eq!(g, grip);
        // (Away from the middle, where there is room for it.)
        let way = if matches!(grip, Grip::Clamp(0) | Grip::Front(0)) { -1.0 } else { 1.0 };
        let to = Point::new(from.x + 24.0 * way, from.y);
        let Some(Did::Air(Air { values, .. })) = told(mouse::Event::CursorMoved { position: to }, to) else { panic!("{grip:?} goes along") };
        assert!(matches!(told(mouse::Event::ButtonReleased(Left), to), Some(Did::Air(Air { input: XyInput::End, .. }))));
        let was = v.contraption.mics;
        let m = &mut v.contraption.mics;
        match grip {
            Grip::Knot => [m.turn, m.up, m.far] = values,
            Grip::Clamp(_) => m.apart = values[0],
            Grip::Front(i) => m.angles[i] = values[0],
            Grip::Bar => {}
        }
        let now = find(&v, grip).unwrap_or_else(|| panic!("{grip:?} is still there"));
        let goes = match grip {
            // (A front only turns: the way of the pointer, on its arc.)
            Grip::Front(_) => (now.x - from.x) * way > 0.0,
            _ => now.distance(to) < 0.5 * from.distance(to),
        };
        assert!(goes, "{grip:?}: from {from:?} to {to:?}, it is at {now:?}");
        v.contraption.mics = was;
    }
}

/// However far off they are there is room for all of their holder, and the eye goes far enough back to see them.
#[test]
fn the_farthest_microphones_fit_and_are_seen() {
    let mut v = watched(ContraptionReading::default(), false);
    v.contraption = full();
    v.contraption.mics = Mics { on: true, far: 20.0, up: 10.0, apart: 3.0, ..Mics::USUAL };
    let l = Layout::of(&v.contraption);
    let holder = Holder::of(&v.contraption, &l).expect("they are on");
    let mut cam = first();
    cam.range = v.range(&l);
    assert!(cam.range[1] > holder.reach());
    let handles: Vec<Handle> = (0..14).map(|i| Handle { mark: Mark::Exciter, body: i % BODIES, at: [0.5, 0.5] }).collect();
    let mut mesh = build(&v.contraption, &l, &[Motion::default(); BODIES], &handles, Moves::default(), true);
    let before = mesh.indices.len();
    holder.draw(&mut mesh, &eye_of(&cam, bounds().size()), Some(Grip::Knot));
    assert!(mesh.indices.len() > before);
    assert!(mesh.vertices.len() <= MAX_VERTICES && mesh.indices.len() <= MAX_INDICES, "{} {}", mesh.vertices.len(), mesh.indices.len());
    assert!(mesh.vertices.iter().all(|v| v.pos.iter().chain(&v.normal).all(|x| x.is_finite())));
}

/// A chain lies on a cymbal, on no sheet; its links rise as they are thrown, and what is longer hangs under the rim.
/// The finest and longest fits.
#[test]
fn a_chain_lies_on_a_cymbal_and_hangs_over_its_rim() {
    let mut c =
        Contraption { bodies: [Body { kind: Kind::Cymbal, ..PRESETS[1].contraption.bodies[0] }, Body::NONE, Body::NONE], ..Contraption::EMPTY };
    let drawn = |c: &Contraption, high: f32| {
        let moves = Moves { thrown: [high; RESTS], ..Moves::default() };
        build(c, &Layout::of(c), &[Motion::default(); BODIES], &[], moves, false).vertices
    };
    let bare = drawn(&c, 0.0).len();
    let lowest = |v: &[crate::ui::contraption3d::mesh::Vertex]| v.iter().map(|v| v.pos[1]).fold(f32::MAX, f32::min);
    c.chain = Chain { on: true, length: LENGTHS[0], links: 0.0, weight: 0.0, ..Chain::NONE };
    let short = drawn(&c, 0.0);
    assert!(short.len() > bare);
    c.chain.length = LENGTHS[1];
    let long = drawn(&c, 0.0);
    assert!(lowest(&long) < lowest(&short) - 0.1);
    assert!(long.len() < MAX_VERTICES / 2 && long.iter().all(|v| v.pos.iter().chain(&v.normal).all(|x| x.is_finite())));
    let height = |v: &[crate::ui::contraption3d::mesh::Vertex]| v[bare..].iter().map(|v| v.pos[1]).sum::<f32>();
    assert!(height(&drawn(&c, 0.01)) > height(&long));
    c.bodies[0].kind = Kind::Plate;
    let sheet = drawn(&c, 0.0).len();
    c.chain.on = false;
    assert_eq!(drawn(&c, 0.0).len(), sheet);
}
