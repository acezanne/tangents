//! Any contraption (tg-plate's, tg-workshop's) floating over the whole window, drawn from its config
//! and played by hand.
//!
//! The view has no frame: it is as large as the window, and the wheel brings the contraption as
//! near as it fills it. Only what is on or close round the contraption is its own; a press or a
//! scroll anywhere else goes to the app under it.
//! - A press on a plate or a bar knocks it there, harder the faster the pointer came (softly with
//!   alt held); on a string it plucks it.
//! - A stick is taken, pulled and let go.
//! - What is placed on a body (the transducer, a pickup, an exciter, a damper, a joint's end) is
//!   dragged along it: the same two parameters its pad moves. A right click on it is its pad's.
//! - A press on an exciter's spring sets it off, as a note does, harder the faster the pointer came.
//! - Beside the bodies a drag turns the view, a right or shift drag pans it, a double click goes
//!   home. With cmd or ctrl held all of that, and the wheel's nearer and farther, is done over them too.
//!
//! **A cymbal is played with the mouse** wherever the pointer is on it: a press strikes it there and, held,
//! goes on striking on the device's pulse wherever the pointer is taken; the wheel is how hard the stick is
//! pushed back down as it bounces (up: harder); the right button grabs it, which damps it for as long as it is
//! held.
//!
//! The app round it and round its controls is dimmed as far as [`View::aura`] says, inside
//! [`View::room`]. Its controls lie under it wherever it is turned or scaled to (see [`float`]). [`still`] is a small picture of it, and
//! [`wire`] one in lines.
//!
//! - [`scene`]: the shape as it stands, and what the pointer is on;
//! - [`sim`]: what it is seen to do, and [`waves`]: the rings running out from its transducer;
//! - [`mesh`] and [`gpu`]: how it is drawn, and `contraption.wgsl`, its surfaces and their light.
//!
//! **The microphones** about it, where they are on, are taken by their holder, near or far (see [`mics`]).
//!
//! Frames are asked for only while something moves.

pub mod float;
pub mod gpu;
pub mod mesh;
pub mod mics;
pub mod scene;
pub mod sim;
#[cfg(test)]
mod tests;
pub mod waves;

use crate::ui::knob::Spot;
use crate::ui::object3d::camera::{self, Camera, Eye, FOV_Y};
use crate::ui::object3d::gpu::Frame;
use crate::ui::object3d::{self, rgb};
use crate::ui::place_pad::Mark;
use crate::ui::pop3d::knock_strength;
use crate::ui::pop3d::scene::Sight;
use crate::ui::xy::XyInput;
use gpu::{Aura, Draw, Scene};
use iced::widget::canvas;
use iced::widget::shader::{self, Action};
use iced::{Color, Element, Length, Point, Rectangle, Renderer, Size, Theme, keyboard, mouse, window};
use mics::{Grip, Holder, Seen};
pub use scene::Handle;
use scene::{Beater, Layout, Moves};
use sim::{Feel, Sim};
use soundcraft_dsp::plugins::contraption::mics::Mics;
use soundcraft_dsp::plugins::contraption::{BODIES, Contraption, ContraptionReading, EXCITERS, Kind, RESTS, SEEN};
use std::time::{Duration, Instant};
use waves::Waves;

/// What the hand did.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Hand {
    /// Took hold of a stick (it stops ringing).
    Grab,
    /// Let go where it stood: nothing sounds.
    Drop,
    /// Struck body `body` at `at` (0 … 1 each way).
    Knock {
        body: usize,
        at: [f32; 2],
        strength: f32,
    },
    /// Pulled a string there and let it go.
    Twang {
        body: usize,
        at: [f32; 2],
        strength: f32,
    },
    /// Let go of a stick pulled `pull` along and across what it stands on (length 1 at most),
    /// held at `height` (0 … 1).
    Pull {
        body: usize,
        pull: [f32; 2],
        height: f32,
    },
    /// Set exciter `exciter` off by its spring.
    Trigger {
        exciter: usize,
        strength: f32,
    },
    /// Struck there as [`Hand::Knock`], and the hand stays: it goes on striking until [`Hand::Rest`].
    Play {
        body: usize,
        at: [f32; 2],
        strength: f32,
    },
    /// The hand that plays is over there now.
    Aim {
        body: usize,
        at: [f32; 2],
    },
    Rest,
    /// Rolls that exciter with its stick pressed so much (0: no more).
    Roll {
        exciter: usize,
        press: f32,
        strength: f32,
    },
    /// Holds these exciters down, which go on striking as hard (a gamepad's bumpers; none: lets go).
    Held {
        on: [bool; EXCITERS],
        strength: f32,
    },
}

/// What the hand does with the microphones: the part it has hold of, what it does there, and what the parameters
/// of that part ([`Grip::ids`]) are to be.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Air {
    pub grip: Grip,
    pub input: XyInput,
    pub values: [f32; 3],
}

/// The widget: the contraption, what is placed on it, and what to say when the hand does something.
pub struct View<'a, M> {
    pub contraption: Contraption,
    /// Whether the springs under its bodies are drawn.
    pub springs: bool,
    pub body: Color,
    pub inlay: Color,
    pub dark: bool,
    pub handles: Vec<Handle>,
    /// What it did as it sounded, if it has yet: its transducer shakes it, and what notes struck is
    /// struck here too, if `animate` says so.
    pub sounds: Option<ContraptionReading>,
    pub animate: bool,
    /// Its bodies are drawn moving a share as far as they do ([`CALM`]): reduced motion. What
    /// it does and how it sounds are the same.
    pub calm: bool,
    /// How often a gamepad has set off each exciter, and how hard the last time: struck here too.
    pub set_off: [(u32, f32); EXCITERS],
    /// How far the app round it is dimmed (0 … 1), how far in from the window's edges that is kept
    /// (left, top, right, bottom), and what it fades to.
    pub aura: f32,
    pub room: [f32; 4],
    pub back: Color,
    /// Where how it stands is kept, if it is.
    pub eye: Option<&'a Eye>,
    pub on_hand: fn(Hand) -> M,
    /// A drag on `handles[i]`, as its pad says one.
    pub on_mark: Box<dyn Fn(usize, XyInput) -> M + 'a>,
    /// The wheel over a cymbal ([`Wheel::Push`]) or the microphones' knot, so many of a knob's steps up or down,
    /// finely with shift held.
    pub on_wheel: Box<dyn Fn(Wheel, i8, bool) -> M + 'a>,
    /// The microphones moved.
    pub on_air: Box<dyn Fn(Air) -> M + 'a>,
}

/// What the wheel moves, by what it is over.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Wheel {
    /// How hard the hand's stick is pushed back down.
    Push,
    /// How far off the microphones are.
    Far,
}

impl Wheel {
    /// The parameter.
    pub fn id(self) -> &'static str {
        match self {
            Wheel::Push => "exciter1_rebound",
            Wheel::Far => "mic_far",
        }
    }
}

/// Where the view starts, and goes home to; how near and far the eye goes.
const HOME_YAW: f32 = -0.5;
const HOME_PITCH: f32 = 0.52;
const RANGE: [f32; 2] = [1.3, camera::MAX_DIST];
/// How near (points) a press takes hold of what is placed, and how near (in the contraption's
/// units) of a stick or a string.
const MARK_NEAR: f32 = 15.0;
const NEAR: f32 = 0.06;
/// A pull shorter than this is no pluck.
const LEAST_PULL: f32 = 0.03;
/// How far round the contraption is still its own: a share of its size, and points.
const ROUND: f32 = 1.2;
const ROUND_PX: f32 = 28.0;
/// The share of its motion a body is drawn with under reduced motion.
const CALM: f32 = 0.2;
/// Quieter than this the sound does not shake it (see [`loudness`]).
const LEAST_SHAKE: f32 = 0.02;
/// More strikes than this between two frames are another device's count, or one begun again.
const MOST_STRUCK: u32 = 64;
/// The floating view's key among the drawn ones (the small pictures have others).
const FLOATING: u64 = 0;

/// A notch of the wheel over a cymbal, in a knob's steps: from nothing to all of it in a turn or so.
const PUSH: i8 = 3;

/// What the hand has hold of.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Hold {
    /// Stick `body`, at that height, pulled so far.
    Stick { body: usize, height: f32, pull: [f32; 2] },
    /// `handles[i]`, on `body`, and where the pointer's sight last landed.
    Mark { i: usize, body: usize, last: Option<[f32; 2]> },
    /// Cymbal `body`, struck on and on at `at`.
    Cymbal { body: usize, at: [f32; 2] },
    /// That part of the microphones' holder, which stood like this when the pointer took it there.
    Air { grip: Grip, was: Holder, from: (Sight, Point) },
}

/// Two presses on the same part within this are one to put it back.
const TWICE: Duration = Duration::from_millis(350);

pub struct State {
    pub view: object3d::State,
    pub sim: Sim,
    hold: Option<Hold>,
    pub waves: Waves,
    /// What was last seen of its sound (none yet: whatever was struck before the view came up is not
    /// played back).
    seen: Option<ContraptionReading>,
    /// As much of [`View::set_off`].
    set_off: Option<[(u32, f32); EXCITERS]>,
    last: Option<(Instant, Point)>,
    pace: f32,
    alt: bool,
    /// Cmd or ctrl is held: the pointer moves the view, whatever it is over.
    command: bool,
    /// The right button holds a cymbal.
    grabs: bool,
    /// The wheel's turn not yet passed on.
    wheel: f32,
    /// The part of the holder under the pointer, and the one pressed last.
    over: Option<Grip>,
    pressed: Option<(Instant, Grip)>,
    /// Where its controls lie within the view (set as they are laid out, see [`float`]).
    bar: Rectangle,
}

/// The view's first camera.
fn first() -> Camera {
    let mut cam = Camera::homed(HOME_YAW, HOME_PITCH);
    cam.range = RANGE;
    // (The microphones may be far away.)
    cam.far = 4000.0;
    cam
}

impl Default for State {
    fn default() -> Self {
        State {
            view: object3d::State::new(first()),
            sim: Sim::default(),
            waves: Waves::default(),
            hold: None,
            seen: None,
            set_off: None,
            last: None,
            pace: 0.0,
            alt: false,
            command: false,
            grabs: false,
            wheel: 0.0,
            over: None,
            pressed: None,
            bar: Rectangle::with_size(Size::ZERO),
        }
    }
}

/// How many strikes a count that was `old` has gone on by.
fn since(now: u32, old: u32) -> u32 {
    Some(now.wrapping_sub(old)).filter(|n| *n <= MOST_STRUCK).unwrap_or(0)
}

/// The contraption over all of what it is given.
pub fn view<'a, M: 'a>(v: View<'a, M>) -> Element<'a, M> {
    shader::Shader::new(v).width(Length::Fill).height(Length::Fill).into()
}

/// Where a point of the contraption is seen in `bounds` as `cam` has it.
fn seen(cam: &Camera, bounds: Rectangle, p: [f32; 3]) -> Point {
    let m = camera::mul(&cam.view_proj(bounds.width / bounds.height.max(1.0)), &cam.model());
    let q = camera::apply(&m, p);
    Point::new(bounds.x + (q[0] + 1.0) * 0.5 * bounds.width, bounds.y + (1.0 - q[1]) * 0.5 * bounds.height)
}

/// Where the place `at` of body `body` is seen from the view's home.
#[cfg(test)]
pub fn seen_from_home(c: &Contraption, bounds: Rectangle, body: usize, at: [f32; 2]) -> Point {
    seen(&first(), bounds, Layout::of(c).rest(body, at).unwrap_or_default())
}

/// Where the middle of exciter `e`'s spring is seen from the view's home.
#[cfg(test)]
pub fn spring_from_home(c: &Contraption, bounds: Rectangle, e: usize) -> Point {
    let (l, x) = (Layout::of(c), c.exciters[e].at);
    let h = Handle { mark: Mark::Exciter, body: x.body.unwrap_or(0), at: [x.x, x.y] };
    let beater = Beater::all(c, [0.0; 2]).find(|b| b.exciter == e);
    let [_, low, top] = beater.and_then(|b| scene::beater_axis(&l, &h, &b)).unwrap_or_default();
    seen(&first(), bounds, [low[0], 0.5 * (low[1] + top[1]), low[2]])
}

/// The line of sight through `p`, in the contraption's own space.
fn sight(cam: &Camera, bounds: Rectangle, p: Point) -> Sight {
    let (w, h) = (bounds.width.max(1.0), bounds.height.max(1.0));
    let t = (FOV_Y * 0.5).tan();
    let x = ((p.x - bounds.x) / w * 2.0 - 1.0) * t * (w / h);
    let y = (1.0 - (p.y - bounds.y) / h * 2.0) * t;
    // The placement undone: the pan, the pitch, the turn.
    let back = camera::mul(&camera::rot_y(-cam.yaw), &camera::rot_x(-cam.pitch));
    let eye = cam.eye();
    let from = camera::apply(&back, [eye[0] - cam.pan[0], eye[1] - cam.pan[1], eye[2]]);
    let dir = camera::apply(&back, [x, y, -1.0]);
    let l = (dir[0] * dir[0] + dir[1] * dir[1] + dir[2] * dir[2]).sqrt().max(1e-9);
    Sight { from, dir: dir.map(|v| v / l) }
}

/// How far a sound of that peak moves what is seen (0 … 1): a quiet one more than its share.
fn loudness(peak: f32) -> f32 {
    peak / (peak + 0.25)
}

/// The corners of a contraption's box at rest.
fn corners(l: &Layout) -> impl Iterator<Item = [f32; 3]> + '_ {
    (0..8).map(|k| {
        [if k & 1 == 0 { l.min[0] } else { l.max[0] }, if k & 2 == 0 { l.min[1] } else { l.max[1] }, if k & 4 == 0 { l.min[2] } else { l.max[2] }]
    })
}

/// The box round the contraption as it is seen in `bounds`.
fn seen_box(l: &Layout, cam: &Camera, bounds: Rectangle) -> Rectangle {
    let (mut lo, mut hi) = (Point::new(f32::MAX, f32::MAX), Point::new(f32::MIN, f32::MIN));
    for q in corners(l).map(|c| seen(cam, bounds, c)) {
        lo = Point::new(lo.x.min(q.x), lo.y.min(q.y));
        hi = Point::new(hi.x.max(q.x), hi.y.max(q.y));
    }
    Rectangle { x: lo.x, y: lo.y, width: hi.x - lo.x, height: hi.y - lo.y }
}

/// Whether `p` is on the contraption or close round it: what is the view's own.
fn is_near(l: &Layout, cam: &Camera, bounds: Rectangle, p: Point) -> bool {
    let b = seen_box(l, cam, bounds);
    let half = |side: f32| 0.5 * side * ROUND + ROUND_PX;
    let (dx, dy) = ((p.x - b.center_x()) / half(b.width), (p.y - b.center_y()) / half(b.height));
    dx * dx + dy * dy <= 1.0
}

/// What the studio needs to know of a view `size` large.
fn frame(cam: &Camera, size: Size, inks: [Color; 2], dark: bool) -> Frame {
    Frame {
        view_proj: cam.view_proj(size.width / size.height.max(1.0)),
        model: cam.model(),
        eye: cam.eye(),
        body: rgb(inks[0]),
        inlay: rgb(inks[1]),
        material: 0.0,
        dark,
        shadow: [0.0; 6],
    }
}

/// How the eye of `cam` sees what is drawn in a view `size` large.
fn eye_of(cam: &Camera, size: Size) -> Seen {
    let middle = Rectangle::with_size(size);
    let from = sight(cam, middle, middle.center()).from;
    Seen { eye: from, point: 2.0 * (FOV_Y * 0.5).tan() / size.height.max(1.0) }
}

/// Shift held: a tenth of the way.
const FINE: f32 = crate::ui::knob::FINE;

/// From `a` a share `by` of the way to `b` (an angle the short way).
fn finely(a: [f32; 3], b: [f32; 3], by: f32) -> [f32; 3] {
    std::array::from_fn(|k| a[k] + by * (b[k] - a[k]))
}

impl State {
    /// The wheel's turn added up: the steps it has come to, if it has.
    fn wheeled(&mut self, delta: &mouse::ScrollDelta) -> Option<i8> {
        // (With shift held some systems turn the wheel's way.)
        let by = match *delta {
            mouse::ScrollDelta::Lines { x, y } => {
                if y == 0.0 {
                    x
                } else {
                    y
                }
            }
            mouse::ScrollDelta::Pixels { x, y } => (if y == 0.0 { x } else { y }) / 16.0,
        };
        self.wheel = if self.wheel * by < 0.0 { by } else { self.wheel + by };
        if self.wheel.abs() < 1.0 {
            return None;
        }
        let dir = if self.wheel > 0.0 { PUSH } else { -PUSH };
        self.wheel = 0.0;
        Some(dir)
    }

    fn moved(&mut self, p: Point, now: Instant) {
        if let Some((t, q)) = self.last {
            let dt = now.saturating_duration_since(t).as_secs_f32().clamp(0.004, 0.25);
            self.pace = 0.5 * self.pace + 0.5 * p.distance(q) / dt;
        }
        self.last = Some((now, p));
    }

    /// The pace now: a pointer that has stood still a while comes slowly.
    fn pace_at(&self, now: Instant) -> f32 {
        self.last.filter(|(t, _)| now.saturating_duration_since(*t).as_secs_f32() < 0.12).map_or(0.0, |_| self.pace)
    }
}

impl<M> View<'_, M> {
    /// How near and far the eye goes: far enough to see the microphones.
    fn range(&self, l: &Layout) -> [f32; 2] {
        let reach = Holder::of(&self.contraption, l).map_or(0.0, |h| h.reach());
        [RANGE[0], RANGE[1].max(3.2 * reach)]
    }

    /// The part of the microphones' holder at `p`.
    fn grip_at(&self, l: &Layout, cam: &Camera, bounds: Rectangle, p: Point) -> Option<Grip> {
        let m = camera::mul(&cam.view_proj(bounds.width / bounds.height.max(1.0)), &cam.model());
        let to = |q: [f32; 3]| {
            let before = m[3] * q[0] + m[7] * q[1] + m[11] * q[2] + m[15] > 0.05;
            before.then(|| {
                let q = camera::apply(&m, q);
                Point::new(bounds.x + (q[0] + 1.0) * 0.5 * bounds.width, bounds.y + (1.0 - q[1]) * 0.5 * bounds.height)
            })
        };
        Holder::of(&self.contraption, l)?.grip_at(&eye_of(cam, bounds.size()), p, to)
    }

    /// The pointer on the microphones' holder, before anything else it may be over.
    fn air(&self, state: &mut State, e: &mouse::Event, bounds: Rectangle, cursor: mouse::Cursor) -> Option<Action<M>> {
        let say = |grip: Grip, input: XyInput, values: [f32; 3]| (self.on_air)(Air { grip, input, values });
        let own = |grip: Grip| grip.values(&self.contraption.mics);
        if let Some(Hold::Air { grip, was, from: (sight_then, then) }) = state.hold {
            return match *e {
                mouse::Event::CursorMoved { position } => {
                    let now = sight(&state.view.camera, bounds, position);
                    let fine = if state.view.shift() && grip != Grip::Bar { FINE } else { 1.0 };
                    let to = was.dragged(
                        grip,
                        &eye_of(&state.view.camera, bounds.size()),
                        [&sight_then, &now],
                        [position.x - then.x, position.y - then.y],
                        state.view.shift(),
                    );
                    let Some(to) = to else { return Some(Action::capture()) };
                    let to = if fine < 1.0 { finely(grip.values(&was.mics), to, fine) } else { to };
                    Some(Action::publish(say(grip, XyInput::Drag { dx: 0.0, dy: 0.0, fine: false }, to)).and_capture())
                }
                mouse::Event::ButtonReleased(mouse::Button::Left) => {
                    state.hold = None;
                    Some(Action::publish(say(grip, XyInput::End, own(grip))).and_capture())
                }
                _ => None,
            };
        }
        if state.hold.is_some() || !self.contraption.mics.on {
            state.over = None;
            return None;
        }
        let p = cursor.position_over(bounds).filter(|_| !state.command);
        let l = Layout::of(&self.contraption);
        let over = p.and_then(|p| self.grip_at(&l, &state.view.camera, bounds, p));
        let changed = std::mem::replace(&mut state.over, over) != over;
        let (Some(grip), Some(p)) = (over, p) else {
            return (changed && matches!(e, mouse::Event::CursorMoved { .. })).then(Action::request_redraw);
        };
        match e {
            mouse::Event::ButtonPressed(mouse::Button::Left) => {
                let now = Instant::now();
                if state.pressed.replace((now, grip)).is_some_and(|(t, g)| g == grip && now.saturating_duration_since(t) < TWICE) {
                    state.pressed = None;
                    return Some(Action::publish(say(grip, XyInput::Reset, grip.values(&Mics::USUAL))).and_capture());
                }
                let was = Holder::of(&self.contraption, &l)?;
                state.hold = Some(Hold::Air { grip, was, from: (sight(&state.view.camera, bounds, p), p) });
                Some(Action::publish(say(grip, XyInput::Begin(None), own(grip))).and_capture())
            }
            mouse::Event::ButtonPressed(mouse::Button::Right) => {
                let r = Rectangle { x: p.x - MARK_NEAR, y: p.y - MARK_NEAR, width: 2.0 * MARK_NEAR, height: 2.0 * MARK_NEAR };
                Some(Action::publish(say(grip, XyInput::Context(Spot { at: p, bounds: r }), own(grip))).and_capture())
            }
            mouse::Event::WheelScrolled { delta } => {
                // (Up is away, as the stick's push is more.)
                let Some(dir) = state.wheeled(delta) else { return Some(Action::capture()) };
                Some(Action::publish((self.on_wheel)(Wheel::Far, dir, state.view.shift())).and_capture())
            }
            mouse::Event::CursorMoved { .. } if changed => Some(Action::request_redraw()),
            _ => None,
        }
    }

    /// The handle at `p`: the nearest one's number. An exciter is taken by its head too, over the
    /// place it hits.
    fn handle_at(&self, l: &Layout, cam: &Camera, bounds: Rectangle, p: Point) -> Option<usize> {
        let mut beaters = Beater::all(&self.contraption, [0.0; 2]);
        let far = |h: &Handle| {
            let foot = seen(cam, bounds, l.rest(h.body, h.at)?);
            let beater = if h.mark == Mark::Exciter { beaters.next() } else { None };
            let head = beater.and_then(|b| scene::beater_axis(l, h, &b)).map(|[head, _, _]| seen(cam, bounds, head));
            Some(head.map_or(f32::MAX, |q| q.distance(p)).min(foot.distance(p)))
        };
        let all: Vec<Option<f32>> = self.handles.iter().map(far).collect();
        let near = all.into_iter().enumerate().filter_map(|(i, d)| Some((i, d?))).filter(|(_, d)| *d <= MARK_NEAR);
        // (The last drawn of two on one spot is on top.)
        near.reduce(|a, b| if b.1 <= a.1 { b } else { a }).map(|(i, _)| i)
    }

    /// The exciter whose spring is at `p`.
    fn spring_at(&self, l: &Layout, cam: &Camera, bounds: Rectangle, p: Point) -> Option<usize> {
        let exciters = self.handles.iter().copied().filter(|h| h.mark == Mark::Exciter);
        // (A few points wide at least, however far away it is.)
        let near = 6.0 * 2.0 * cam.distance() * (FOV_Y * 0.5).tan() / bounds.height.max(1.0);
        scene::spring_under(l, &sight(cam, bounds, p), exciters.zip(Beater::all(&self.contraption, [0.0; 2])), near)
    }

    fn press(&self, state: &mut State, bounds: Rectangle, p: Point, now: Instant) -> Option<Action<M>> {
        let l = Layout::of(&self.contraption);
        let cam = state.view.camera;
        let sight = sight(&cam, bounds, p);
        let strength = knock_strength(state.pace_at(now), state.alt);
        let feel = Feel::of(&self.contraption);
        if let Some(exciter) = self.spring_at(&l, &cam, bounds, p) {
            state.sim.trigger(&self.contraption, &feel, exciter, strength);
            return Some(Action::publish((self.on_hand)(Hand::Trigger { exciter, strength })).and_capture());
        }
        if let Some(i) = self.handle_at(&l, &cam, bounds, p) {
            let body = self.handles[i].body;
            state.hold = Some(Hold::Mark { i, body, last: scene::lands(&l, body, &sight).map(|h| h.at) });
            return Some(Action::publish((self.on_mark)(i, XyInput::Begin(None))).and_capture());
        }
        let (body, at) = scene::under(&l, &sight, NEAR)?;
        let hand = match self.contraption.bodies[body].kind {
            Kind::Stick => {
                let height = at[0].max(0.2);
                state.hold = Some(Hold::Stick { body, height, pull: [0.0; 2] });
                state.sim.hold(body, [0.0; 2], height);
                Hand::Grab
            }
            Kind::String => {
                state.sim.twang(&feel, body, at, strength);
                Hand::Twang { body, at, strength }
            }
            Kind::Cymbal => {
                state.sim.knock(&feel, body, at, strength);
                state.hold = Some(Hold::Cymbal { body, at });
                Hand::Play { body, at, strength }
            }
            _ => {
                state.sim.knock(&feel, body, at, strength);
                Hand::Knock { body, at, strength }
            }
        };
        Some(Action::publish((self.on_hand)(hand)).and_capture())
    }

    /// The pointer at `p` with something in hand.
    fn drag(&self, state: &mut State, bounds: Rectangle, p: Point) -> Option<Action<M>> {
        let l = Layout::of(&self.contraption);
        let sight = sight(&state.view.camera, bounds, p);
        match state.hold? {
            Hold::Stick { body, height, .. } => {
                let pull = scene::pull(&l, body, &sight, height);
                state.hold = Some(Hold::Stick { body, height, pull });
                state.sim.hold(body, pull, height);
                Some(Action::request_redraw().and_capture())
            }
            Hold::Cymbal { body, at } => {
                // (Off it, it goes on where it left.)
                let now = scene::under(&l, &sight, NEAR).filter(|(b, now)| *b == body && *now != at);
                let Some((_, at)) = now else { return Some(Action::capture()) };
                state.hold = Some(Hold::Cymbal { body, at });
                Some(Action::publish((self.on_hand)(Hand::Aim { body, at })).and_capture())
            }
            Hold::Air { .. } => None,
            Hold::Mark { i, body, last } => {
                let now = scene::lands(&l, body, &sight).map(|h| h.at);
                state.hold = Some(Hold::Mark { i, body, last: now.or(last) });
                let (Some(a), Some(b)) = (last, now) else { return Some(Action::capture()) };
                // (A pad's drag is down positive.)
                let (dx, dy) = ((b[0] - a[0]).clamp(-1.0, 1.0), (a[1] - b[1]).clamp(-1.0, 1.0));
                Some(Action::publish((self.on_mark)(i, XyInput::Drag { dx, dy, fine: state.view.shift() })).and_capture())
            }
        }
    }

    fn let_go(&self, state: &mut State) -> Option<Action<M>> {
        let done = match state.hold.take()? {
            Hold::Mark { i, .. } => (self.on_mark)(i, XyInput::End),
            Hold::Cymbal { .. } => (self.on_hand)(Hand::Rest),
            // (Let go where it is moved, see `air`.)
            Hold::Air { .. } => return None,
            Hold::Stick { body, height, pull } => {
                state.sim.release(body);
                let far = (pull[0] * pull[0] + pull[1] * pull[1]).sqrt();
                // (Across is away from the eye, as a place's second share is.)
                (self.on_hand)(if far < LEAST_PULL { Hand::Drop } else { Hand::Pull { body, pull: [pull[0], -pull[1]], height } })
            }
        };
        Some(Action::publish(done).and_capture())
    }

    /// Whether a cymbal is at `p`, nothing placed on it nearer.
    fn cymbal_at(&self, cam: &Camera, bounds: Rectangle, p: Point) -> bool {
        let l = Layout::of(&self.contraption);
        scene::under(&l, &sight(cam, bounds, p), NEAR).is_some_and(|(b, _)| self.contraption.bodies[b].kind == Kind::Cymbal)
    }

    /// The wheel and the right button on a cymbal, whatever else the hand does.
    fn play(&self, state: &mut State, e: &mouse::Event, bounds: Rectangle, cursor: mouse::Cursor) -> Option<Action<M>> {
        if let mouse::Event::ButtonReleased(mouse::Button::Right) = e {
            return std::mem::take(&mut state.grabs).then(|| Action::publish((self.on_hand)(Hand::Drop)).and_capture());
        }
        let p = cursor.position_over(bounds).filter(|_| !state.command)?;
        match e {
            mouse::Event::ButtonPressed(mouse::Button::Right) if self.cymbal_at(&state.view.camera, bounds, p) => {
                // (A right click on what is placed on it is its pad's menu.)
                if state.hold.is_none() && self.handle_at(&Layout::of(&self.contraption), &state.view.camera, bounds, p).is_some() {
                    return None;
                }
                state.grabs = true;
                Some(Action::publish((self.on_hand)(Hand::Grab)).and_capture())
            }
            mouse::Event::WheelScrolled { delta }
                if matches!(state.hold, Some(Hold::Cymbal { .. })) || self.cymbal_at(&state.view.camera, bounds, p) =>
            {
                let Some(dir) = state.wheeled(delta) else { return Some(Action::capture()) };
                Some(Action::publish((self.on_wheel)(Wheel::Push, dir, state.view.shift())).and_capture())
            }
            _ => None,
        }
    }

    /// The exciters whose counts went from `old` to `now` are set off here.
    fn set_off(&self, state: &mut State, feel: &[Feel; BODIES], now: [(u32, f32); EXCITERS], old: [(u32, f32); EXCITERS]) {
        for (e, ((count, hard), (before, _))) in now.into_iter().zip(old).enumerate() {
            if since(count, before) > 0 {
                state.sim.trigger(&self.contraption, feel, e, hard);
            }
        }
    }

    /// What notes and a gamepad struck since the last frame is struck here.
    fn struck(&self, state: &mut State, feel: &[Feel; BODIES], now: &ContraptionReading) {
        if let Some(old) = state.set_off.replace(self.set_off) {
            self.set_off(state, feel, self.set_off, old);
        }
        let Some(old) = state.seen.replace(*now).filter(|_| self.animate) else { return };
        self.set_off(state, feel, now.exciters, old.exciters);
        for back in (1..=since(now.places, old.places).min(SEEN as u32)).rev() {
            let (at, hard) = now.struck[now.places.wrapping_sub(back) as usize % SEEN];
            if let Some(b) = at.body {
                state.sim.knock(feel, b, [at.x, at.y], hard);
            }
        }
    }

    /// A frame: what notes struck is taken up, the sound shakes it, and whatever moves goes on.
    fn redraw(&self, state: &mut State, now: Instant) -> Option<Action<M>> {
        let feel = Feel::of(&self.contraption);
        let sounds = self.sounds.unwrap_or_default();
        self.struck(state, &feel, &sounds);
        let (t, shake) = (&self.contraption.transducer.at, loudness(sounds.shake));
        if let (true, Some(b)) = (shake > LEAST_SHAKE, t.body) {
            state.sim.shake(&feel, b, [t.x, t.y], shake);
        }
        state.waves.step(now, shake);
        let (camera, sim) = (state.view.camera.moving(), state.sim.moving());
        if camera {
            state.view.camera.step(now);
        }
        if let Some(eye) = self.eye {
            let mut first = first();
            first.range = self.range(&Layout::of(&self.contraption));
            eye.frame(&mut state.view.camera, first);
        }
        if sim {
            state.sim.step(now, &feel);
        }
        let rattles = sounds.chain.iter().any(|high| *high > 0.0);
        (camera || sim || rattles || state.waves.moving()).then(Action::request_redraw)
    }

    fn mouse(&self, state: &mut State, e: &mouse::Event, bounds: Rectangle, cursor: mouse::Cursor) -> Option<Action<M>> {
        let now = Instant::now();
        // A move is where the pointer is, as a press reads it. (In a plugin's window the event's
        // own place is counted in pixels and the pointer's in points: taken from the event, what
        // was pressed jumped on the first move wherever a point is not a pixel.)
        let moved = match (e, cursor.position()) {
            (mouse::Event::CursorMoved { .. }, Some(position)) => Some(mouse::Event::CursorMoved { position }),
            _ => None,
        };
        let e = moved.as_ref().unwrap_or(e);
        state.view.camera.range = self.range(&Layout::of(&self.contraption));
        if let Some(action) = self.air(state, e, bounds, cursor) {
            return Some(action);
        }
        if let Some(action) = self.play(state, e, bounds, cursor) {
            return Some(action);
        }
        match e {
            mouse::Event::CursorMoved { position } => {
                state.moved(*position, now);
                if state.hold.is_some() {
                    return self.drag(state, bounds, *position);
                }
            }
            mouse::Event::ButtonReleased(mouse::Button::Left) if state.hold.is_some() => return self.let_go(state),
            _ => {}
        }
        if state.hold.is_some() {
            return None;
        }
        let l = Layout::of(&self.contraption);
        let over = cursor.position_over(bounds).filter(|p| is_near(&l, &state.view.camera, bounds, *p));
        if let Some(p) = over.filter(|_| !state.command) {
            match e {
                mouse::Event::ButtonPressed(mouse::Button::Left) if !state.view.shift() => {
                    if let Some(action) = self.press(state, bounds, p, now) {
                        return Some(action);
                    }
                }
                mouse::Event::ButtonPressed(mouse::Button::Right) => {
                    if let Some(i) = self.handle_at(&l, &state.view.camera, bounds, p) {
                        let r = Rectangle { x: p.x - MARK_NEAR, y: p.y - MARK_NEAR, width: 2.0 * MARK_NEAR, height: 2.0 * MARK_NEAR };
                        return Some(Action::publish((self.on_mark)(i, XyInput::Context(Spot { at: p, bounds: r }))).and_capture());
                    }
                }
                _ => {}
            }
        }
        object3d::mouse_event(&mut state.view, e, bounds.height, over)
    }
}

impl<M> shader::Program<M> for View<'_, M> {
    type State = State;
    type Primitive = Draw;

    fn update(&self, state: &mut State, event: &iced::Event, bounds: Rectangle, cursor: mouse::Cursor) -> Option<Action<M>> {
        match event {
            iced::Event::Keyboard(keyboard::Event::ModifiersChanged(m)) => {
                state.view.modifiers(*m);
                state.alt = m.alt();
                state.command = m.logo() || m.control();
                None
            }
            iced::Event::Window(window::Event::RedrawRequested(now)) => self.redraw(state, *now),
            iced::Event::Mouse(e) => self.mouse(state, e, bounds, cursor),
            _ => None,
        }
    }

    fn draw(&self, state: &State, _cursor: mouse::Cursor, bounds: Rectangle) -> Draw {
        let l = Layout::of(&self.contraption);
        let cam = &state.view.camera;
        let inside = Rectangle::with_size(bounds.size());
        let [left, top, right, bottom] = self.room;
        let room = Rectangle { x: left, y: top, width: (bounds.width - left - right).max(0.0), height: (bounds.height - top - bottom).max(0.0) };
        let back = [self.back.r, self.back.g, self.back.b];
        let aura = Aura { amount: self.aura, about: seen_box(&l, cam, inside), bar: state.bar, room, back };
        let tamed = state.sim.bodies.map(|m| if self.calm { m.tamed(CALM) } else { m });
        let (poses, handles) = (&tamed, &self.handles);
        let from = scene::transducer(&l, poses, handles).filter(|_| state.waves.moving());
        let thrown = self.sounds.map_or([0.0; RESTS], |s| s.chain).map(|high| if self.calm { CALM * high } else { high });
        let moves = Moves { dips: state.sim.dips.map(|d| d.at), cone: state.waves.cone(), thrown };
        let waves = from.map(|(at, r)| state.waves.floats(at, r)).unwrap_or_default();
        let held = if let Some(Hold::Air { grip, .. }) = state.hold { Some(grip) } else { state.over };
        let air = Holder::of(&self.contraption, &l).map(|h| (h, eye_of(cam, bounds.size()), held));
        let shape = Shape { c: &self.contraption, l: &l, poses, handles, moves, waves, springs: self.springs, air };
        shape.draw(FLOATING, frame(cam, bounds.size(), [self.body, self.inlay], self.dark), aura)
    }

    fn mouse_interaction(&self, state: &State, bounds: Rectangle, cursor: mouse::Cursor) -> mouse::Interaction {
        if state.hold.is_some() {
            return mouse::Interaction::Grabbing;
        }
        if state.over.is_some() && !state.command && cursor.is_over(bounds) {
            return mouse::Interaction::Grab;
        }
        let cam = &state.view.camera;
        let l = Layout::of(&self.contraption);
        let Some(p) = cursor.position_over(bounds).filter(|p| is_near(&l, cam, bounds, *p)) else { return state.view.interaction(|| false) };
        if state.command {
            return state.view.interaction(|| true);
        }
        if self.spring_at(&l, cam, bounds, p).is_some() {
            return mouse::Interaction::Pointer;
        }
        if self.handle_at(&l, cam, bounds, p).is_some() {
            return mouse::Interaction::Grab;
        }
        match scene::under(&l, &sight(cam, bounds, p), NEAR) {
            Some((b, _)) if self.contraption.bodies[b].kind == Kind::Stick => mouse::Interaction::Grab,
            Some(_) => mouse::Interaction::Pointer,
            None => state.view.interaction(|| true),
        }
    }
}

/// A contraption as it stands, ready to be drawn.
struct Shape<'a> {
    c: &'a Contraption,
    l: &'a Layout,
    poses: &'a [sim::Motion; BODIES],
    handles: &'a [Handle],
    moves: Moves,
    waves: [f32; gpu::WAVE_FLOATS],
    springs: bool,
    /// Its microphones, how the eye sees them, and what of them is taken hold of.
    air: Option<(Holder, Seen, Option<Grip>)>,
}

impl Shape<'_> {
    fn draw(&self, key: u64, frame: Frame, aura: Aura) -> Draw {
        let mut mesh = scene::build(self.c, self.l, self.poses, self.handles, self.moves, self.springs);
        if let Some((holder, seen, held)) = &self.air {
            holder.draw(&mut mesh, seen, *held);
        }
        let lights = scene::lights(self.c, self.l, self.poses, self.handles, self.moves.dips, self.springs);
        let scene = Scene { aura, waves: self.waves, ..lights };
        Draw::new(key, frame, scene, &mesh)
    }
}

/// The contraption small, as it stands at rest: a picture, no more.
pub struct Still {
    pub contraption: Contraption,
    pub springs: bool,
    pub body: Color,
    pub inlay: Color,
    pub dark: bool,
    pub handles: Vec<Handle>,
    /// This picture's own among those seen at once (not 0).
    pub key: u64,
}

/// The camera a picture `size` large of `l` is taken with: home, as near as lets it all in.
fn portrait(l: &Layout, size: Size) -> Camera {
    let mut cam = first();
    let bounds = Rectangle::with_size(size);
    // (More than once: how large it is seen is not quite as one over the distance.)
    for _ in 0..4 {
        let b = seen_box(l, &cam, bounds);
        // The beaters stand over the box: room for them.
        let k = (b.width / (0.90 * size.width.max(1.0))).max((b.height + 0.16 * b.width) / (0.90 * size.height.max(1.0)));
        cam = cam.at_distance((cam.distance() * k).clamp(0.5, 60.0));
        // It stands at the bottom, in the middle.
        let b = seen_box(l, &cam, bounds);
        let point = 2.0 * cam.distance() * (FOV_Y * 0.5).tan() / size.height.max(1.0);
        cam.pan[0] += (0.5 * size.width - b.center_x()) * point;
        cam.pan[1] += (b.y + b.height - 0.95 * size.height) * point;
    }
    cam
}

/// A small picture of the contraption, filling what it is given.
pub fn still<'a, M: 'a>(s: Still) -> Element<'a, M> {
    shader::Shader::new(s).width(Length::Fill).height(Length::Fill).into()
}

impl<M> shader::Program<M> for Still {
    type State = ();
    type Primitive = Draw;

    fn draw(&self, _state: &(), _cursor: mouse::Cursor, bounds: Rectangle) -> Draw {
        let l = Layout::of(&self.contraption);
        let still = [sim::Motion::default(); BODIES];
        let shape = Shape {
            c: &self.contraption,
            l: &l,
            poses: &still,
            handles: &self.handles,
            moves: Moves::default(),
            waves: Default::default(),
            springs: self.springs,
            // (As far as they may be, they are for the large picture.)
            air: None,
        };
        shape.draw(self.key, frame(&portrait(&l, bounds.size()), bounds.size(), [self.body, self.inlay], self.dark), Aura::default())
    }
}

/// The same in lines of colour `ink`.
pub fn wire<'a, M: 'a>(contraption: Contraption, handles: Vec<Handle>, ink: Color) -> Element<'a, M> {
    canvas::Canvas::new(Wire { contraption, handles, ink }).width(Length::Fill).height(Length::Fill).into()
}

struct Wire {
    contraption: Contraption,
    handles: Vec<Handle>,
    ink: Color,
}

impl<M> canvas::Program<M> for Wire {
    type State = ();

    fn draw(&self, _state: &(), renderer: &Renderer, _theme: &Theme, bounds: Rectangle, _cursor: mouse::Cursor) -> Vec<canvas::Geometry> {
        let l = Layout::of(&self.contraption);
        let own = Rectangle::with_size(bounds.size());
        let cam = portrait(&l, bounds.size());
        let mut f = canvas::Frame::new(renderer, bounds.size());
        let wires: Vec<Vec<Point>> =
            scene::wires(&self.contraption, &l, &self.handles).iter().map(|line| line.iter().map(|q| seen(&cam, own, *q)).collect()).collect();
        // In the middle of its place, whatever the view makes of it: by what is drawn.
        let all = || wires.iter().flatten();
        let span = |of: fn(&Point) -> f32| all().map(of).fold((f32::MAX, f32::MIN), |(lo, hi), v| (lo.min(v), hi.max(v)));
        let ((left, right), (top, bottom)) = (span(|p| p.x), span(|p| p.y));
        let shift = if left <= right {
            iced::Vector::new((bounds.width - left - right) * 0.5, (bounds.height - top - bottom) * 0.5)
        } else {
            iced::Vector::ZERO
        };
        let lines = canvas::Path::new(|p| {
            for line in &wires {
                for (i, q) in line.iter().map(|q| *q + shift).enumerate() {
                    if i == 0 { p.move_to(q) } else { p.line_to(q) }
                }
            }
        });
        f.stroke(&lines, canvas::Stroke::default().with_width(0.75).with_color(self.ink));
        vec![f.into_geometry()]
    }
}
