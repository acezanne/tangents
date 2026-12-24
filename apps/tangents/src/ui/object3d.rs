//! A real-time 3D object (a graphics experiment): a procedural glossy ribbon, lit by a
//! procedural studio, drawn on the GPU through iced's `shader` widget, spun by dragging,
//! zoomed by the wheel, panned with shift- or right-drag; a double click goes back home.
//!
//! - [`mesh`]: the shape, built in code;
//! - [`camera`]: the turntable, zoom glide, spin inertia (pure, tested);
//! - [`gpu`]: the wgpu pipeline (offscreen 4× multisampled targets with depth, composited over
//!   the app with premultiplied alpha), and `object.wgsl`, its shading.
//!
//! The widget asks for frames only while something moves (a spin coasting, a zoom gliding, a
//! reset going home); at rest it asks for none. Input outside its bounds is left to the app.

pub mod camera;
pub mod gpu;
pub mod mesh;
#[cfg(test)]
mod tests;

use camera::Camera;
use iced::widget::shader::{self, Action};
use iced::{Color, Element, Length, Point, Rectangle, Size, keyboard, mouse, window};
use std::sync::OnceLock;
use std::time::{Duration, Instant};

/// The surface's look.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Material {
    #[default]
    Glossy,
    Chrome,
    Glass,
}

impl Material {
    pub const ALL: [Material; 3] = [Material::Glossy, Material::Chrome, Material::Glass];

    pub fn name(self) -> &'static str {
        match self {
            Material::Glossy => "glossy",
            Material::Chrome => "chrome",
            Material::Glass => "glass",
        }
    }

    fn code(self) -> f32 {
        match self {
            Material::Glossy => 0.0,
            Material::Chrome => 1.0,
            Material::Glass => 2.0,
        }
    }
}

/// Two presses closer than this are a double click.
const DOUBLE: Duration = Duration::from_millis(350);

/// The widget: what to draw it with (its state, the view, is the widget's own).
#[derive(Clone, Copy, Debug)]
pub struct Object {
    pub material: Material,
    /// The body's and the inlay's colours (the theme's), and whether the theme is dark.
    pub body: Color,
    pub inlay: Color,
    pub dark: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Grip {
    Turn,
    Pan,
}

/// The widget's state: the view, and the hand on it.
#[derive(Default)]
pub struct State {
    pub camera: Camera,
    grip: Option<(Grip, Point)>,
    shift: bool,
    last_press: Option<(Instant, Point)>,
}

/// The object, `w` × `h` points.
pub fn view<'a, M: 'a>(object: Object, w: f32, h: f32) -> Element<'a, M> {
    shader::Shader::new(object).width(Length::Fixed(w)).height(Length::Fixed(h)).into()
}

/// The mesh's box (made once).
fn mesh_bounds() -> ([f32; 3], [f32; 3]) {
    static B: OnceLock<([f32; 3], [f32; 3])> = OnceLock::new();
    *B.get_or_init(|| mesh::bounds(&mesh::ribbon().vertices))
}

/// sRGB to linear, per channel.
fn linear(c: f32) -> f32 {
    if c <= 0.04045 { c / 12.92 } else { ((c + 0.055) / 1.055).powf(2.4) }
}

pub fn rgb(c: Color) -> [f32; 3] {
    [linear(c.r), linear(c.g), linear(c.b)]
}

/// The contact shadow under the object as the camera places it: centre (x, z), the ground just
/// under its lowest corner, strength, radii (x, z).
pub fn shadow(cam: &Camera) -> [f32; 6] {
    let (lo, hi) = mesh_bounds();
    let m = cam.model();
    let mut min = [f32::MAX; 3];
    let mut max = [f32::MIN; 3];
    for k in 0..8 {
        let p = [if k & 1 == 0 { lo[0] } else { hi[0] }, if k & 2 == 0 { lo[1] } else { hi[1] }, if k & 4 == 0 { lo[2] } else { hi[2] }];
        let q = camera::apply(&m, p);
        for a in 0..3 {
            min[a] = min[a].min(q[a]);
            max[a] = max[a].max(q[a]);
        }
    }
    let rx = 0.5 * (max[0] - min[0]);
    let rz = 0.5 * (max[2] - min[2]);
    // Flatter footprints (lying down) cast denser shadows than an object stood on its end.
    let height = max[1] - min[1];
    let strength = (0.75 - 0.15 * height).clamp(0.25, 0.6);
    [0.5 * (min[0] + max[0]), 0.5 * (min[2] + max[2]), min[1] - 0.04, strength, rx * 0.8, rz * 0.8]
}

impl Object {
    pub fn frame(&self, cam: &Camera, size: Size) -> gpu::Frame {
        gpu::Frame {
            view_proj: cam.view_proj(size.width / size.height.max(1.0)),
            model: cam.model(),
            eye: cam.eye(),
            body: rgb(self.body),
            inlay: rgb(self.inlay),
            material: self.material.code(),
            dark: self.dark,
            shadow: shadow(cam),
        }
    }
}

impl<M> shader::Program<M> for Object {
    type State = State;
    type Primitive = gpu::Draw;

    fn update(&self, state: &mut State, event: &iced::Event, bounds: Rectangle, cursor: mouse::Cursor) -> Option<Action<M>> {
        match event {
            iced::Event::Keyboard(keyboard::Event::ModifiersChanged(m)) => {
                state.modifiers(*m);
                None
            }
            iced::Event::Window(window::Event::RedrawRequested(now)) => {
                if !state.camera.moving() {
                    return None;
                }
                state.camera.step(*now);
                Some(Action::request_redraw())
            }
            iced::Event::Mouse(e) => mouse_event(state, e, bounds.height, cursor.position_over(bounds)),
            _ => None,
        }
    }

    fn draw(&self, state: &State, _cursor: mouse::Cursor, bounds: Rectangle) -> gpu::Draw {
        gpu::Draw(self.frame(&state.camera, bounds.size()))
    }

    fn mouse_interaction(&self, state: &State, bounds: Rectangle, cursor: mouse::Cursor) -> mouse::Interaction {
        state.interaction(|| cursor.is_over(bounds))
    }
}

impl State {
    /// A view of its own home.
    pub fn new(camera: Camera) -> State {
        State { camera, ..State::default() }
    }

    /// The pointer's shape, `over`: whether it is on the object.
    pub fn interaction(&self, over: impl FnOnce() -> bool) -> mouse::Interaction {
        match self.grip {
            Some((Grip::Turn, _)) => mouse::Interaction::Grabbing,
            Some((Grip::Pan, _)) => mouse::Interaction::Move,
            None if over() => mouse::Interaction::Grab,
            None => mouse::Interaction::None,
        }
    }

    pub fn modifiers(&mut self, m: keyboard::Modifiers) {
        self.shift = m.shift();
    }

    /// Whether shift is held (a drag pans).
    pub fn shift(&self) -> bool {
        self.shift
    }
}

/// The hand's controls, in a view `height` points tall; `over`: the pointer, if it is on the
/// object (a press or a scroll anywhere else is not the object's; a drag begun on it is).
pub fn mouse_event<M>(state: &mut State, e: &mouse::Event, height: f32, over: Option<Point>) -> Option<Action<M>> {
    let now = Instant::now();
    match e {
        mouse::Event::ButtonPressed(b @ (mouse::Button::Left | mouse::Button::Right)) => {
            let p = over?;
            if *b == mouse::Button::Left && state.last_press.is_some_and(|(t, q)| now.duration_since(t) < DOUBLE && p.distance(q) < 6.0) {
                state.last_press = None;
                state.grip = None;
                state.camera.reset();
                return Some(Action::request_redraw().and_capture());
            }
            state.last_press = (*b == mouse::Button::Left).then_some((now, p));
            let grip = if *b == mouse::Button::Right || state.shift { Grip::Pan } else { Grip::Turn };
            state.grip = Some((grip, p));
            state.camera.press();
            Some(Action::capture())
        }
        mouse::Event::CursorMoved { position } => {
            let (grip, from) = state.grip?;
            let (dx, dy) = (position.x - from.x, position.y - from.y);
            match grip {
                Grip::Turn => state.camera.drag(dx, dy, now),
                Grip::Pan => state.camera.pan_by(dx, dy, height),
            }
            state.grip = Some((grip, *position));
            Some(Action::request_redraw().and_capture())
        }
        mouse::Event::ButtonReleased(mouse::Button::Left | mouse::Button::Right) => {
            state.grip.take()?;
            state.camera.release(now);
            Some(if state.camera.moving() { Action::request_redraw().and_capture() } else { Action::capture() })
        }
        mouse::Event::WheelScrolled { delta } => {
            over?;
            let (dy, lines) = match delta {
                mouse::ScrollDelta::Lines { y, .. } => (-y * crate::model::zoom_glide::LINE_PX, true),
                mouse::ScrollDelta::Pixels { y, .. } => (-y, false),
            };
            state.camera.zoom(crate::model::zoom_glide::wheel_ln(dy, lines) * 4.0);
            Some(Action::request_redraw().and_capture())
        }
        _ => None,
    }
}
