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
//! - Beside the bodies a drag turns the view, a right or shift drag pans it, a double click goes
//!   home.
//!
//! - [`scene`]: the shape as it stands, and what the pointer is on;
//! - [`sim`]: what it is seen to do. Drawn by `ui::pop3d::gpu`.
//!
//! Frames are asked for only while something moves.

pub mod scene;
pub mod sim;
#[cfg(test)]
mod tests;

use crate::ui::knob::Spot;
use crate::ui::object3d::camera::{self, Camera, FOV_Y};
use crate::ui::object3d::gpu::Frame;
use crate::ui::object3d::{self, rgb};
use crate::ui::pop3d::gpu::Draw;
use crate::ui::pop3d::knock_strength;
use crate::ui::pop3d::scene::Sight;
use crate::ui::xy::XyInput;
use iced::widget::shader::{self, Action};
use iced::{Color, Element, Length, Point, Rectangle, Size, keyboard, mouse, window};
pub use scene::Handle;
use scene::Layout;
use sim::{Feel, Sim};
use soundcraft_dsp::plugins::contraption::{BODIES, Contraption, Kind};
use std::time::Instant;

/// What the hand did.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Hand {
    /// Took hold of a stick (it stops ringing).
    Grab,
    /// Let go where it stood: nothing sounds.
    Drop,
    /// Struck body `body` at `at` (0 … 1 each way).
    Knock { body: usize, at: [f32; 2], strength: f32 },
    /// Pulled a string there and let it go.
    Twang { body: usize, at: [f32; 2], strength: f32 },
    /// Let go of a stick pulled `pull` along and across what it stands on (length 1 at most),
    /// held at `height` (0 … 1).
    Pull { body: usize, pull: [f32; 2], height: f32 },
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
    /// The newest note: when, and its velocity (0 … 1).
    pub kick: Option<(Instant, f32)>,
    /// How loud the sound shaking it is (0 … 1).
    pub shake: f32,
    pub on_hand: fn(Hand) -> M,
    /// A drag on `handles[i]`, as its pad says one.
    pub on_mark: Box<dyn Fn(usize, XyInput) -> M + 'a>,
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
/// Quieter than this the sound does not shake it.
const LEAST_SHAKE: f32 = 0.02;

/// What the hand has hold of.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Hold {
    /// Stick `body`, at that height, pulled so far.
    Stick { body: usize, height: f32, pull: [f32; 2] },
    /// `handles[i]`, on `body`, and where the pointer's sight last landed.
    Mark { i: usize, body: usize, last: Option<[f32; 2]> },
}

pub struct State {
    pub view: object3d::State,
    pub sim: Sim,
    hold: Option<Hold>,
    /// The last note seen (none yet: whatever was struck before the view came up is not played
    /// back).
    seen: Option<Option<Instant>>,
    last: Option<(Instant, Point)>,
    pace: f32,
    alt: bool,
}

/// The view's first camera.
fn first() -> Camera {
    let mut cam = Camera::homed(HOME_YAW, HOME_PITCH);
    cam.range = RANGE;
    cam
}

impl Default for State {
    fn default() -> Self {
        State { view: object3d::State::new(first()), sim: Sim::default(), hold: None, seen: None, last: None, pace: 0.0, alt: false }
    }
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

/// The corners of a contraption's box at rest.
fn corners(l: &Layout) -> impl Iterator<Item = [f32; 3]> + '_ {
    (0..8).map(|k| {
        [if k & 1 == 0 { l.min[0] } else { l.max[0] }, if k & 2 == 0 { l.min[1] } else { l.max[1] }, if k & 4 == 0 { l.min[2] } else { l.max[2] }]
    })
}

/// Whether `p` is on the contraption or close round it: what is the view's own.
fn is_near(l: &Layout, cam: &Camera, bounds: Rectangle, p: Point) -> bool {
    let (mut lo, mut hi) = (Point::new(f32::MAX, f32::MAX), Point::new(f32::MIN, f32::MIN));
    for q in corners(l).map(|c| seen(cam, bounds, c)) {
        lo = Point::new(lo.x.min(q.x), lo.y.min(q.y));
        hi = Point::new(hi.x.max(q.x), hi.y.max(q.y));
    }
    let half = |a: f32, b: f32| 0.5 * (b - a) * ROUND + ROUND_PX;
    let (dx, dy) = ((p.x - 0.5 * (lo.x + hi.x)) / half(lo.x, hi.x), (p.y - 0.5 * (lo.y + hi.y)) / half(lo.y, hi.y));
    dx * dx + dy * dy <= 1.0
}

/// The contact shadow under it as `object3d::shadow` says one: fainter, for it floats.
fn shadow(l: &Layout, model: &[f32; 16]) -> [f32; 6] {
    let (mut min, mut max) = ([f32::MAX; 3], [f32::MIN; 3]);
    for q in corners(l).map(|c| camera::apply(model, c)) {
        for a in 0..3 {
            min[a] = min[a].min(q[a]);
            max[a] = max[a].max(q[a]);
        }
    }
    [0.5 * (min[0] + max[0]), 0.5 * (min[2] + max[2]), min[1] - 0.45, 0.34, 0.5 * (max[0] - min[0]) * 0.75, 0.5 * (max[2] - min[2]) * 0.75]
}

impl State {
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
    fn frame(&self, l: &Layout, cam: &Camera, size: Size) -> Frame {
        let model = cam.model();
        Frame {
            view_proj: cam.view_proj(size.width / size.height.max(1.0)),
            model,
            eye: cam.eye(),
            body: rgb(self.body),
            inlay: rgb(self.inlay),
            material: 0.0,
            dark: self.dark,
            shadow: shadow(l, &model),
        }
    }

    /// The handle at `p`: the nearest one's number.
    fn handle_at(&self, l: &Layout, cam: &Camera, bounds: Rectangle, p: Point) -> Option<usize> {
        let far = |h: &Handle| l.rest(h.body, h.at).map(|q| seen(cam, bounds, q).distance(p));
        let near = self.handles.iter().enumerate().filter_map(|(i, h)| Some((i, far(h)?))).filter(|(_, d)| *d <= MARK_NEAR);
        // (The last drawn of two on one spot is on top.)
        near.reduce(|a, b| if b.1 <= a.1 { b } else { a }).map(|(i, _)| i)
    }

    fn press(&self, state: &mut State, bounds: Rectangle, p: Point, now: Instant) -> Option<Action<M>> {
        let l = Layout::of(&self.contraption);
        let cam = state.view.camera;
        let sight = sight(&cam, bounds, p);
        if let Some(i) = self.handle_at(&l, &cam, bounds, p) {
            let body = self.handles[i].body;
            state.hold = Some(Hold::Mark { i, body, last: scene::lands(&l, body, &sight).map(|h| h.at) });
            return Some(Action::publish((self.on_mark)(i, XyInput::Begin(None))).and_capture());
        }
        let (body, at) = scene::under(&l, &sight, NEAR)?;
        let strength = knock_strength(state.pace_at(now), state.alt);
        let feel = Feel::of(&self.contraption);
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
            Hold::Stick { body, height, pull } => {
                state.sim.release(body);
                let far = (pull[0] * pull[0] + pull[1] * pull[1]).sqrt();
                // (Across is away from the eye, as a place's second share is.)
                (self.on_hand)(if far < LEAST_PULL { Hand::Drop } else { Hand::Pull { body, pull: [pull[0], -pull[1]], height } })
            }
        };
        Some(Action::publish(done).and_capture())
    }

    /// A frame: a note is taken up, the sound shakes it, and whatever moves goes on.
    fn redraw(&self, state: &mut State, now: Instant) -> Option<Action<M>> {
        let feel = Feel::of(&self.contraption);
        let when = self.kick.map(|k| k.0);
        if state.seen != Some(when) {
            if let (Some(_), Some((_, velocity))) = (state.seen, self.kick) {
                state.sim.note(&self.contraption, &feel, velocity);
            }
            state.seen = Some(when);
        }
        let t = &self.contraption.transducer.at;
        if let (true, Some(b)) = (self.shake > LEAST_SHAKE, t.body) {
            state.sim.shake(&feel, b, [t.x, t.y], self.shake);
        }
        let (camera, sim) = (state.view.camera.moving(), state.sim.moving());
        if camera {
            state.view.camera.step(now);
        }
        if sim {
            state.sim.step(now, &feel);
        }
        (camera || sim).then(Action::request_redraw)
    }

    fn mouse(&self, state: &mut State, e: &mouse::Event, bounds: Rectangle, cursor: mouse::Cursor) -> Option<Action<M>> {
        let now = Instant::now();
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
        if let Some(p) = over {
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
                None
            }
            iced::Event::Window(window::Event::RedrawRequested(now)) => self.redraw(state, *now),
            iced::Event::Mouse(e) => self.mouse(state, e, bounds, cursor),
            _ => None,
        }
    }

    fn draw(&self, state: &State, _cursor: mouse::Cursor, bounds: Rectangle) -> Draw {
        let l = Layout::of(&self.contraption);
        let poses: &[sim::Motion; BODIES] = &state.sim.bodies;
        let mesh = scene::build(&self.contraption, &l, poses, &self.handles, state.sim.dips.map(|d| d.at), self.springs);
        Draw::new(self.frame(&l, &state.view.camera, bounds.size()), &mesh)
    }

    fn mouse_interaction(&self, state: &State, bounds: Rectangle, cursor: mouse::Cursor) -> mouse::Interaction {
        if state.hold.is_some() {
            return mouse::Interaction::Grabbing;
        }
        let cam = &state.view.camera;
        let l = Layout::of(&self.contraption);
        let Some(p) = cursor.position_over(bounds).filter(|p| is_near(&l, cam, bounds, *p)) else { return state.view.interaction(|| false) };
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
