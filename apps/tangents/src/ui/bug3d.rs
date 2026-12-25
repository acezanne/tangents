//! The bug: the owner's shiny bug, over everything in the window, on a plane of its own that is
//! not drawn. Held and turned as the floating object is (`ui::object3d`: its view, its hand), but
//! only on the bug itself: everywhere else the pointer is the app's. While the arrangement plays
//! it dances to the beat.
//!
//! - [`model`]: the shape and the dance (pure, tested);
//! - [`picture`]: what its chrome reflects, the project's content as glowing marks;
//! - [`star`]: the light out of sight that burns out on it now and then;
//! - [`gpu`]: the drawing, with `bug.wgsl`.
//!
//! The dance follows the transport's place, given at each view, and asks for no frames of its
//! own: the app draws every frame while it plays. The widget asks for frames only while the dance
//! fades in or out and while the view glides; stopped, the bug stands still. With its strength
//! turned down it also idles, on a clock of its own, playing or not: that asks for frames (a few,
//! [`IDLE_FRAME`] apart), while the window has the focus.

pub mod gpu;
pub mod model;
pub mod picture;
pub mod star;
#[cfg(test)]
mod tests;

use super::object3d::camera::{self, Camera, FOV_Y, HOME_DIST, mul};
use super::object3d;
use iced::widget::shader::{self, Action};
use iced::{Element, Length, Point, Rectangle, Size, keyboard, mouse, window};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// How wide the bug stands at first, points: about the mixer.
pub const WIDTH: f32 = 300.0;
/// Its first view: a little from the side, from above.
const YAW: f32 = -0.55;
const PITCH: f32 = 0.5;
/// How long the dance takes to fade in or out, seconds.
const FADE: f32 = 0.25;
/// How near a leg or an antenna the pointer is on it, points.
const NEAR: f32 = 6.0;
/// The idle motion's frames: it is slow, half the display's are plenty.
pub const IDLE_FRAME: Duration = Duration::from_millis(33);

/// The widget: where the transport is, how much it dances and what it reflects (the view, the
/// fade and the idle clock are its state).
#[derive(Clone, Debug)]
pub struct Bug {
    /// Beats from the arrangement's start, and to a bar.
    pub beat: f64,
    pub bar: f32,
    pub playing: bool,
    /// A picture taken as if playing: the dance in full at once.
    pub posed: bool,
    /// How much it dances: 1 in full, 0 not at all, only idling.
    pub strength: f32,
    pub picture: Arc<picture::Picture>,
    pub dark: bool,
}

/// How much of the dance shows, and where it was when the transport stopped.
#[derive(Debug, Default)]
pub struct Dance {
    amount: f32,
    beat: f64,
    last: Option<Instant>,
}

impl Dance {
    /// The dance at `now`: whether it is still fading (and wants another frame).
    pub fn step(&mut self, playing: bool, beat: f64, now: Instant) -> bool {
        if playing {
            self.beat = beat;
        }
        let to = if playing { 1.0 } else { 0.0 };
        if self.amount == to {
            self.last = None;
            return false;
        }
        let dt = self.last.map_or(0.0, |t| now.saturating_duration_since(t).as_secs_f32());
        self.last = Some(now);
        self.amount = if playing { (self.amount + dt / FADE).min(1.0) } else { (self.amount - dt / FADE).max(0.0) };
        self.amount != to
    }
}

/// The idle motion's clock: seconds idled, the last frame's time; stopped while the window is
/// not the one in use.
#[derive(Debug, Default)]
pub struct Idle {
    pub secs: f32,
    last: Option<Instant>,
    away: bool,
}

impl Idle {
    /// A frame at `now`, `on` while there is idling to see: when the next is due.
    pub fn step(&mut self, on: bool, now: Instant) -> Option<Instant> {
        if !on || self.away {
            self.last = None;
            return None;
        }
        // A long gap (the window hidden) is no jump.
        let dt = self.last.map_or(0.0, |t| now.saturating_duration_since(t).as_secs_f32().min(0.1));
        self.last = Some(now);
        self.secs += dt;
        Some(now + IDLE_FRAME)
    }
}

pub struct State {
    hand: object3d::State,
    dance: Dance,
    idle: Idle,
}

impl Default for State {
    fn default() -> Self {
        State { hand: object3d::State::new(Camera::homed(YAW, PITCH)), dance: Dance::default(), idle: Idle::default() }
    }
}

/// The bug, over all of what it is laid out in.
pub fn view<'a, M: 'a>(bug: Bug) -> Element<'a, M> {
    shader::Shader::new(bug).width(Length::Fill).height(Length::Fill).into()
}

/// The model's size in the view's units, so that it stands [`WIDTH`] points wide in a view
/// `height` points tall.
fn unit(height: f32) -> f32 {
    WIDTH / model::SPAN * 2.0 * HOME_DIST * (FOV_Y * 0.5).tan() / height.max(1.0)
}

/// The view's matrices at `size`: projection times view, and the model's.
fn matrices(cam: &Camera, size: Size) -> ([f32; 16], [f32; 16]) {
    let k = unit(size.height);
    let mut scale = camera::identity();
    (scale[0], scale[5], scale[10]) = (k, k, k);
    (cam.view_proj(size.width / size.height.max(1.0)), mul(&cam.model(), &scale))
}

/// `p` through `m`, in points from the view's corner.
fn on_screen(m: &[f32; 16], p: [f32; 3], size: Size) -> Point {
    let q = camera::apply(m, p);
    Point::new((0.5 + 0.5 * q[0]) * size.width, (0.5 - 0.5 * q[1]) * size.height)
}

/// Where the bug can be, however it dances: the box of a cube about it.
pub fn shows(cam: &Camera, size: Size) -> Rectangle {
    let r = model::RADIUS * unit(size.height);
    let vp = cam.view_proj(size.width / size.height.max(1.0));
    let (mut lo, mut hi) = (Point::new(f32::MAX, f32::MAX), Point::new(f32::MIN, f32::MIN));
    for k in 0..8 {
        let side = |bit: i32| if k & bit == 0 { -r } else { r };
        let p = on_screen(&vp, [cam.pan[0] + side(1), cam.pan[1] + side(2), side(4)], size);
        lo = Point::new(lo.x.min(p.x), lo.y.min(p.y));
        hi = Point::new(hi.x.max(p.x), hi.y.max(p.y));
    }
    Rectangle::new(lo, Size::new(hi.x - lo.x, hi.y - lo.y))
}

/// How far `p` is from the line `a` to `b`.
fn off_line(p: Point, a: Point, b: Point) -> f32 {
    let (d, q) = (b - a, p - a);
    let t = ((q.x * d.x + q.y * d.y) / (d.x * d.x + d.y * d.y).max(1e-6)).clamp(0.0, 1.0);
    p.distance(a + d * t)
}

/// Whether the triangle `t` holds `p` (either way round).
fn holds(t: [Point; 3], p: Point) -> bool {
    let side = |a: Point, b: Point| (b.x - a.x) * (p.y - a.y) - (b.y - a.y) * (p.x - a.x);
    let s = [side(t[0], t[1]), side(t[1], t[2]), side(t[2], t[0])];
    s.iter().all(|v| *v > 0.0) || s.iter().all(|v| *v < 0.0)
}

impl Bug {
    /// How it stands now, `idled` seconds of idling in.
    pub fn pose(&self, dance: &Dance, idled: f32) -> model::Pose {
        let (beat, amount, idled) = if self.posed {
            (self.beat, 1.0, 0.5 * self.beat as f32)
        } else {
            let a = dance.amount;
            (if self.playing { self.beat } else { dance.beat }, a * a * (3.0 - 2.0 * a), idled)
        };
        model::pose(&model::moves_at(self.strength, beat, self.bar, amount, idled))
    }

    /// Whether the point `p` of the window is on the bug.
    pub fn on(&self, state: &State, p: Point, bounds: Rectangle) -> bool {
        let (cam, size) = (&state.hand.camera, bounds.size());
        let p = Point::new(p.x - bounds.x, p.y - bounds.y);
        if !shows(cam, size).contains(p) {
            return false;
        }
        let pose = self.pose(&state.dance, state.idle.secs);
        let (view_proj, placed) = matrices(cam, size);
        let m = mul(&view_proj, &placed);
        if pose.lines.iter().any(|&(a, b)| off_line(p, on_screen(&m, a, size), on_screen(&m, b, size)) <= NEAR) {
            return true;
        }
        let mesh = model::mesh();
        let parts = pose.bones.map(|b| mul(&m, &b));
        let at: Vec<Point> = mesh.vertices.iter().map(|v| on_screen(&parts[v.bone], v.pos, size)).collect();
        mesh.indices.as_chunks::<3>().0.iter().any(|t| holds(t.map(|i| at[i as usize]), p))
    }

    /// A frame at `now`: the next one it wants, if any.
    fn frame<M>(&self, now: Instant, state: &mut State) -> Option<Action<M>> {
        let fading = !self.posed && state.dance.step(self.playing, self.beat, now);
        let gliding = state.hand.camera.moving();
        if gliding {
            state.hand.camera.step(now);
        }
        let idling = state.idle.step(!self.posed && self.strength < 1.0, now);
        if fading || gliding { Some(Action::request_redraw()) } else { idling.map(Action::request_redraw_at) }
    }
}

/// The bug's middle stays in the window, however far in the view is.
fn keep_in(cam: &mut Camera, size: Size) {
    let h = cam.distance() * (FOV_Y * 0.5).tan();
    cam.reach = [h * size.width / size.height.max(1.0), h];
    for k in 0..2 {
        cam.pan[k] = cam.pan[k].clamp(-cam.reach[k], cam.reach[k]);
    }
}

impl<M> shader::Program<M> for Bug {
    type State = State;
    type Primitive = gpu::Draw;

    fn update(&self, state: &mut State, event: &iced::Event, bounds: Rectangle, cursor: mouse::Cursor) -> Option<Action<M>> {
        let action = match event {
            iced::Event::Keyboard(keyboard::Event::ModifiersChanged(m)) => {
                state.hand.modifiers(*m);
                None
            }
            iced::Event::Window(window::Event::RedrawRequested(now)) => self.frame(*now, state),
            iced::Event::Window(window::Event::Unfocused) => {
                state.idle.away = true;
                None
            }
            iced::Event::Window(window::Event::Focused) => {
                state.idle.away = false;
                (self.strength < 1.0).then(Action::request_redraw)
            }
            iced::Event::Mouse(e) => {
                // Only a press or a scroll asks where the bug is.
                let asks = matches!(e, mouse::Event::ButtonPressed(_) | mouse::Event::WheelScrolled { .. });
                let over = cursor.position_over(bounds).filter(|p| asks && self.on(state, *p, bounds));
                object3d::mouse_event(&mut state.hand, e, bounds.height, over)
            }
            _ => None,
        };
        keep_in(&mut state.hand.camera, bounds.size());
        action
    }

    fn draw(&self, state: &State, _cursor: mouse::Cursor, bounds: Rectangle) -> gpu::Draw {
        let cam = &state.hand.camera;
        let (view_proj, model) = matrices(cam, bounds.size());
        let bones = self.pose(&state.dance, state.idle.secs).bones;
        gpu::Draw {
            hot: star::hot(&model, &bones, cam.eye()),
            unit: unit(bounds.height),
            picture: Arc::clone(&self.picture),
            frame: object3d::gpu::Frame {
                view_proj,
                model,
                eye: cam.eye(),
                // (Chrome: no colour of its own.)
                body: [1.0; 3],
                inlay: [1.0; 3],
                material: 0.0,
                dark: self.dark,
                shadow: [0.0; 6],
            },
            bones,
            shows: shows(cam, bounds.size()),
        }
    }

    fn mouse_interaction(&self, state: &State, bounds: Rectangle, cursor: mouse::Cursor) -> mouse::Interaction {
        state.hand.interaction(|| cursor.position_over(bounds).is_some_and(|p| self.on(state, p, bounds)))
    }
}
