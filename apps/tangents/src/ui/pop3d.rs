//! tg-pop's contraption in 3D: a stick standing on a plate that rides on four springs, drawn in
//! the sample object's studio (`ui::object3d`: its camera, targets, lights and shadow) and played
//! by hand. Take the stick, pull it and let go: a pluck, as far and whichever way it was pulled.
//! Press on the plate: a knock there, harder the faster the pointer came (softly with alt held).
//! While the stick is held, a right click or `b` stores the bend for the notes to come.
//!
//! The view turns by dragging beside the contraption, pans with a right or shift drag, zooms by
//! the wheel and goes home on a double click, as the object's does; a press on the stick or the
//! plate is never the camera's.
//!
//! - [`scene`]: the shape as it stands (built for each frame drawn) and what the pointer is on;
//! - [`sim`]: what it is seen to do when plucked and knocked (a slowed-down likeness, pure);
//! - [`gpu`]: the pipeline, and `pop.wgsl`, the parts' surfaces.
//!
//! Frames are asked for only while something moves (the stick swinging back, the plate settling,
//! the camera coasting); at rest none are.

pub mod gpu;
pub mod scene;
pub mod sim;
#[cfg(test)]
mod tests;

use crate::ui::object3d::camera::{self, Camera, Eye, FOV_Y};
use crate::ui::object3d::gpu::Frame;
use crate::ui::object3d::{self, rgb};
use iced::widget::shader::{self, Action};
use iced::{Color, Element, Length, Point, Rectangle, Size, keyboard, mouse, window};
use scene::{Look, Pose, Sight};
use sim::{Feel, Sim};
use std::time::Instant;

/// What the hand did.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Hand {
    /// Took hold of the stick (it stops ringing).
    Grab,
    /// Let go where it stood: nothing sounds.
    Drop,
    /// Let go of a pull: `pull` along and across the plate (length 1 at most), held at
    /// `height` (0 … 1 up the stick).
    Pluck { pull: [f32; 2], height: f32 },
    /// Knocked on the plate at `at` (0 … 1 along each side), `strength` 0 … 1.
    Knock { at: [f32; 2], strength: f32 },
    /// Asked to keep the bend it is holding.
    Store { pull: [f32; 2], height: f32 },
}

/// The widget: what it looks like and how it moves (from the instrument's settings), the
/// theme's colours, and what to say when the hand does something.
pub struct Pop<'a, M> {
    pub look: Look,
    pub feel: Feel,
    pub body: Color,
    pub inlay: Color,
    pub dark: bool,
    /// The newest pluck from elsewhere (a note played): when, and its pull.
    pub kick: Option<(Instant, [f32; 2])>,
    /// Where how it stands is kept.
    pub eye: &'a Eye,
    pub on: fn(Hand) -> M,
}

impl<M> Clone for Pop<'_, M> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<M> Copy for Pop<'_, M> {}

/// Where the view starts, and goes home to.
const HOME_YAW: f32 = -0.62;
const HOME_PITCH: f32 = 0.42;
/// How near the stick (in the contraption's units) a press takes hold of it.
const NEAR: f32 = 0.085;
/// A pull shorter than this is no pluck.
const LEAST_PULL: f32 = 0.03;
/// The pointer's pace (points a second) at which a knock is as hard as it gets, the softest a
/// knock at a standstill is, and one with alt held.
const FAST: f32 = 1400.0;
const SLOW_KNOCK: f32 = 0.4;
const SOFT_KNOCK: f32 = 0.2;

/// The widget's state: the view and the camera's hand, the motion, and the hand on the stick.
pub struct State {
    pub view: object3d::State,
    pub sim: Sim,
    /// The stick held: the height, and the pull so far.
    pub grab: Option<(f32, [f32; 2])>,
    /// The last note's pluck seen (see [`Pop::kick`]; none yet: whatever was struck before the
    /// view came up is not played back).
    seen: Option<Option<Instant>>,
    /// The pointer's last place and time, and its pace (points a second).
    last: Option<(Instant, Point)>,
    pace: f32,
    alt: bool,
}

/// The view's first camera.
fn first() -> Camera {
    Camera::homed(HOME_YAW, HOME_PITCH)
}

impl Default for State {
    fn default() -> Self {
        State { view: object3d::State::new(first()), sim: Sim::default(), grab: None, seen: None, last: None, pace: 0.0, alt: false }
    }
}

/// The contraption, `w` × `h` points.
pub fn view<'a, M: 'a>(pop: Pop<'a, M>, w: f32, h: f32) -> Element<'a, M> {
    shader::Shader::new(pop).width(Length::Fixed(w)).height(Length::Fixed(h)).into()
}

/// Where a point of the contraption is seen in `bounds`, from the view's home.
#[cfg(test)]
pub fn seen_from_home(look: &Look, bounds: Rectangle, p: [f32; 3]) -> Point {
    let cam = first();
    let m = camera::mul(&cam.view_proj(bounds.width / bounds.height), &look.model(&cam));
    let q = camera::apply(&m, p);
    Point::new(bounds.x + (q[0] + 1.0) * 0.5 * bounds.width, bounds.y + (1.0 - q[1]) * 0.5 * bounds.height)
}

/// How hard a knock is with the pointer coming at `pace` points a second (`soft`: alt held).
pub fn knock_strength(pace: f32, soft: bool) -> f32 {
    if soft { SOFT_KNOCK } else { SLOW_KNOCK + (1.0 - SLOW_KNOCK) * (pace / FAST).clamp(0.0, 1.0).sqrt() }
}

impl Look {
    /// How far up the middle of what is drawn lies (the view turns about it).
    fn centre(&self) -> f32 {
        0.5 * (self.length - scene::DROP)
    }

    /// The contraption's placement in the view `cam` has.
    pub fn model(&self, cam: &Camera) -> [f32; 16] {
        camera::mul(&cam.model(), &camera::translate(0.0, -self.centre(), 0.0))
    }

    /// The line of sight through `p`, a point of the view `bounds` as `cam` has it, in the
    /// contraption's own space.
    pub fn sight(&self, cam: &Camera, bounds: Rectangle, p: Point) -> Sight {
        let (w, h) = (bounds.width.max(1.0), bounds.height.max(1.0));
        let t = (FOV_Y * 0.5).tan();
        let x = ((p.x - bounds.x) / w * 2.0 - 1.0) * t * (w / h);
        let y = (1.0 - (p.y - bounds.y) / h * 2.0) * t;
        // The placement undone: the pan, the pitch, the turn, then the drop to the middle.
        let back = camera::mul(&camera::rot_y(-cam.yaw), &camera::rot_x(-cam.pitch));
        let eye = cam.eye();
        let from = camera::apply(&back, [eye[0] - cam.pan[0], eye[1] - cam.pan[1], eye[2]]);
        let dir = camera::apply(&back, [x, y, -1.0]);
        let l = (dir[0] * dir[0] + dir[1] * dir[1] + dir[2] * dir[2]).sqrt().max(1e-9);
        Sight { from: [from[0], from[1] + self.centre(), from[2]], dir: dir.map(|v| v / l) }
    }

    /// The contact shadow under it as the view has it (as `object3d::shadow`): centre (x, z),
    /// the ground just under its lowest corner, strength, radii (x, z).
    pub fn shadow(&self, model: &[f32; 16]) -> [f32; 6] {
        // The base's box: what stands on the ground.
        let (hx, hz) = (self.half[0] + 0.06, self.half[1] + 0.06);
        let mut min = [f32::MAX; 3];
        let mut max = [f32::MIN; 3];
        for k in 0..8 {
            let p = [if k & 1 == 0 { -hx } else { hx }, if k & 2 == 0 { -scene::DROP - 0.05 } else { 0.0 }, if k & 4 == 0 { -hz } else { hz }];
            let q = camera::apply(model, p);
            for a in 0..3 {
                min[a] = min[a].min(q[a]);
                max[a] = max[a].max(q[a]);
            }
        }
        [0.5 * (min[0] + max[0]), 0.5 * (min[2] + max[2]), min[1] - 0.04, 0.5, 0.5 * (max[0] - min[0]) * 0.8, 0.5 * (max[2] - min[2]) * 0.8]
    }
}

impl State {
    /// How it stands now.
    pub fn pose(&self, look: &Look) -> Pose {
        let (tilt, lift) = self.sim.plate();
        let reach = look.reach();
        Pose {
            tip: [self.sim.tip[0].at * reach, self.sim.tip[1].at * reach],
            grab: self.sim.held.map_or(1.0, |(_, h)| h),
            tilt: tilt.map(|t| t * scene::MAX_TILT),
            lift: lift * scene::MAX_LIFT,
        }
    }

    /// The pointer moved to `p` at `now`: its pace is kept (for a knock's strength).
    fn moved(&mut self, p: Point, now: Instant) {
        if let Some((t, q)) = self.last {
            let dt = now.saturating_duration_since(t).as_secs_f32().clamp(0.004, 0.25);
            self.pace = 0.5 * self.pace + 0.5 * p.distance(q) / dt;
        }
        self.last = Some((now, p));
    }

    /// The pace now: a pointer that has stood still a while comes slowly.
    fn pace_at(&self, now: Instant) -> f32 {
        match self.last {
            Some((t, _)) if now.saturating_duration_since(t).as_secs_f32() < 0.12 => self.pace,
            _ => 0.0,
        }
    }
}

impl<M> Pop<'_, M> {
    pub fn frame(&self, cam: &Camera, size: Size) -> Frame {
        let model = self.look.model(cam);
        Frame {
            view_proj: cam.view_proj(size.width / size.height.max(1.0)),
            model,
            eye: cam.eye(),
            body: rgb(self.body),
            inlay: rgb(self.inlay),
            material: 0.0,
            dark: self.dark,
            shadow: self.look.shadow(&model),
        }
    }

    /// A left press at `p`: on the stick it takes hold, on the plate it knocks; anywhere else it
    /// is the camera's (none).
    fn press(&self, state: &mut State, bounds: Rectangle, p: Point, now: Instant) -> Option<Action<M>> {
        let sight = self.look.sight(&state.view.camera, bounds, p);
        if let Some(height) = scene::on_stick(&sight, &self.look, NEAR) {
            let height = height.max(0.2);
            state.grab = Some((height, [0.0; 2]));
            state.sim.hold([0.0; 2], height);
            return Some(Action::publish((self.on)(Hand::Grab)).and_capture());
        }
        let at = scene::on_plate(&sight, &self.look)?;
        let strength = knock_strength(state.pace_at(now), state.alt);
        state.sim.knock(at, strength, &self.feel);
        Some(Action::publish((self.on)(Hand::Knock { at, strength })).and_capture())
    }

    /// The pointer at `p` with the stick held: the stick follows.
    fn drag(&self, state: &mut State, bounds: Rectangle, p: Point) -> Option<Action<M>> {
        let (height, _) = state.grab?;
        let pull = scene::pull(&self.look.sight(&state.view.camera, bounds, p), &self.look, height);
        state.grab = Some((height, pull));
        state.sim.hold(pull, height);
        Some(Action::request_redraw().and_capture())
    }

    /// The stick let go: a pluck, if it was pulled at all.
    fn let_go(&self, state: &mut State) -> Option<Action<M>> {
        let (height, pull) = state.grab.take()?;
        state.sim.release();
        let far = (pull[0] * pull[0] + pull[1] * pull[1]).sqrt();
        let hand = if far < LEAST_PULL { Hand::Drop } else { Hand::Pluck { pull, height } };
        Some(Action::publish((self.on)(hand)).and_capture())
    }

    /// The bend held now, asked to be kept (none when nothing is held or pulled).
    fn store(&self, state: &State) -> Option<Action<M>> {
        let (height, pull) = state.grab?;
        let far = (pull[0] * pull[0] + pull[1] * pull[1]).sqrt();
        (far >= LEAST_PULL).then(|| Action::publish((self.on)(Hand::Store { pull, height })).and_capture())
    }

    /// A frame: a note's pluck is taken up, and whatever moves goes on.
    fn redraw(&self, state: &mut State, now: Instant) -> Option<Action<M>> {
        let when = self.kick.map(|k| k.0);
        if state.seen != Some(when) {
            if let (Some(_), None, Some((_, pull))) = (state.seen, state.grab, self.kick) {
                state.sim.pluck(pull);
            }
            state.seen = Some(when);
        }
        let (camera, sim) = (state.view.camera.moving(), state.sim.moving(&self.feel));
        if camera {
            state.view.camera.step(now);
        }
        self.eye.frame(&mut state.view.camera, first());
        if sim {
            state.sim.step(now, &self.feel);
        }
        (camera || sim).then(Action::request_redraw)
    }

    fn mouse(&self, state: &mut State, e: &mouse::Event, bounds: Rectangle, cursor: mouse::Cursor) -> Option<Action<M>> {
        let now = Instant::now();
        let over = cursor.position_over(bounds);
        match e {
            mouse::Event::CursorMoved { position } => {
                state.moved(*position, now);
                if state.grab.is_some() {
                    return self.drag(state, bounds, *position);
                }
            }
            mouse::Event::ButtonPressed(mouse::Button::Left) if !state.view.shift() => {
                if let Some(action) = over.and_then(|p| self.press(state, bounds, p, now)) {
                    return Some(action);
                }
            }
            mouse::Event::ButtonPressed(mouse::Button::Right) if state.grab.is_some() => {
                // Stored or not, the press is the stick's (never a pan with the stick in hand).
                return Some(self.store(state).unwrap_or_else(Action::capture));
            }
            mouse::Event::ButtonReleased(mouse::Button::Left) if state.grab.is_some() => return self.let_go(state),
            _ => {}
        }
        if state.grab.is_some() {
            return None;
        }
        object3d::mouse_event(&mut state.view, e, bounds.height, over)
    }
}

impl<M> shader::Program<M> for Pop<'_, M> {
    type State = State;
    type Primitive = gpu::Draw;

    fn update(&self, state: &mut State, event: &iced::Event, bounds: Rectangle, cursor: mouse::Cursor) -> Option<Action<M>> {
        match event {
            iced::Event::Keyboard(keyboard::Event::ModifiersChanged(m)) => {
                state.view.modifiers(*m);
                state.alt = m.alt();
                None
            }
            iced::Event::Keyboard(keyboard::Event::KeyPressed { key: keyboard::Key::Character(c), .. }) if c.as_str() == "b" => self.store(state),
            iced::Event::Window(window::Event::RedrawRequested(now)) => self.redraw(state, *now),
            iced::Event::Mouse(e) => self.mouse(state, e, bounds, cursor),
            _ => None,
        }
    }

    fn draw(&self, state: &State, _cursor: mouse::Cursor, bounds: Rectangle) -> gpu::Draw {
        let mesh = scene::build(&self.look, &state.pose(&self.look));
        gpu::Draw::new(self.frame(&state.view.camera, bounds.size()), &mesh)
    }

    fn mouse_interaction(&self, state: &State, bounds: Rectangle, cursor: mouse::Cursor) -> mouse::Interaction {
        if state.grab.is_some() {
            return mouse::Interaction::Grabbing;
        }
        let on = cursor.position_over(bounds).map(|p| self.look.sight(&state.view.camera, bounds, p));
        match on {
            Some(s) if scene::on_stick(&s, &self.look, NEAR).is_some() => mouse::Interaction::Grab,
            Some(s) if scene::on_plate(&s, &self.look).is_some() => mouse::Interaction::Pointer,
            _ => state.view.interaction(|| false),
        }
    }
}
