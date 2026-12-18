//! The piano room (see `app::piano_room`): a wireframe room in the manner of warped golf's
//! clubhouse lobby, an upright piano in its middle with real-looking keys and two candles, drawn
//! on the GPU through iced's `shader` widget as `ui::object3d` is.
//!
//! - [`camera`]: the lobby's eye (look, pan, the wheel's travel, the security camera; pure,
//!   tested);
//! - [`scene`]: the geometry, the floor's planks, the keys' places and picking (pure, tested);
//! - [`gpu`]: the pipelines and `room.wgsl`, the shading.
//!
//! The app chooses the background and the lines' colour (the glow follows the lines); whether
//! the room is dark and the lines glow or are inked follows from the two.
//!
//! The widget keeps the eye (its state); the app gives it the keys' dips, the candles and the
//! flames' clock, and hears the keys pressed with the pointer ([`Input`]). It asks for frames
//! only while the eye moves; the flames move on the app's tick for the room (see
//! `Tangents::subscription`).

pub mod camera;
pub mod gpu;
pub mod scene;
#[cfg(test)]
mod tests;

use camera::{Eye, Preset};
use iced::widget::shader::{self, Action};
use iced::{Color, Element, Length, Point, Rectangle, keyboard, mouse, window};
use std::time::Instant;

/// What the pointer does to the piano.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Input {
    /// A key pressed (pitch, velocity).
    Down(u8, u8),
    /// A key let go.
    Up(u8),
}

/// The velocity of a key pressed with the pointer: firmer toward the key's front.
pub fn click_velocity(depth: f32) -> u8 {
    (64.0 + 48.0 * depth.clamp(0.0, 1.0)).round() as u8
}

/// The widget: what the app gives it.
#[derive(Clone, Copy, Debug)]
pub struct Room<M> {
    /// 88 keys then the three pedals, 0 … 1.
    pub dips: [f32; 92],
    /// The flames' clock, s.
    pub time: f32,
    /// The candles pad: across (warmth) and up (brightness), 0 … 1.
    pub candles: (f32, f32),
    /// The candles drawn (hidden, their light stays: the same light on the keys, the same pad).
    pub candles_shown: bool,
    /// A view to go to, once per new number.
    pub preset: (u32, Preset),
    /// The lines' colour (their glow is of it) and the room's background.
    pub ink: Color,
    pub bg: Color,
    pub on: fn(Input) -> M,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Grip {
    Look,
    Pan,
    /// Playing: the key under the pointer.
    Keys(Option<u8>),
}

#[derive(Default)]
pub struct State {
    pub eye: Eye,
    grip: Option<(Grip, Point)>,
    ctrl: bool,
    preset: u32,
    last_step: Option<Instant>,
}

pub fn view<'a, M: 'a>(room: Room<M>) -> Element<'a, M> {
    shader::Shader::new(room).width(Length::Fill).height(Length::Fill).into()
}

/// A background darker than this (relative luminance) makes a dark room.
const DARK_ROOM: f32 = 0.18;

fn linear(c: f32) -> f32 {
    if c <= 0.04045 { c / 12.92 } else { ((c + 0.055) / 1.055).powf(2.4) }
}

fn rgb(c: Color) -> [f32; 3] {
    [linear(c.r), linear(c.g), linear(c.b)]
}

/// The candles' light now: each flame's (it flickers, less when warmth is up) and its colour
/// and the flames' height, from the pad (`warmth` across, `brightness` up).
pub fn candle_light(time: f32, warmth: f32, brightness: f32) -> ([f32; 2], [f32; 3], f32) {
    let level = 0.28 + 0.9 * brightness;
    let flicker = 0.08 + 0.2 * (1.0 - warmth);
    let tick = (time * 12.0).floor();
    let wobble = |i: f32| {
        let a = (tick * 12.9898 + i * 78.233).sin() * 43_758.547;
        let n = a - a.floor();
        let slow = (time * 2.3 + i * 1.7).sin() * 0.5 + 0.5;
        1.0 - flicker * (0.6 * n + 0.4 * slow)
    };
    let cold = [1.0, 0.42, 0.10];
    let pale = [1.0, 0.74, 0.42];
    let col = [0, 1, 2].map(|k| cold[k] + (pale[k] - cold[k]) * warmth);
    ([level * wobble(0.0), level * wobble(1.0)], col, 0.8 + 0.45 * brightness)
}

impl<M> Room<M> {
    pub fn frame(&self, eye: &Eye, size: iced::Size) -> gpu::Frame {
        let aspect = size.width / size.height.max(1.0);
        let (lights, col, h) = candle_light(self.time, self.candles.0, self.candles.1);
        let w = scene::wicks();
        let mut dips = [0.0; 92];
        dips.copy_from_slice(&self.dips);
        let lum = crate::ui::theme::luminance;
        let r = &camera::ROOM;
        gpu::Frame {
            view_proj: eye.view_proj(aspect),
            eye: eye.pose().pos,
            time: self.time,
            ink: rgb(self.ink),
            bg: rgb(self.bg),
            dark: lum(self.bg) < DARK_ROOM,
            glow: lum(self.ink) > lum(self.bg),
            candles: self.candles_shown,
            floor: [r.half_w, 0.5 * (r.z1 - r.z0), 0.5 * (r.z0 + r.z1), scene::FADE_BEYOND],
            flames: [(w[0], lights[0]), (w[1], lights[1])],
            flame_col: col,
            flame_h: h,
            barrel: eye.barrel(),
            lens: eye.lens,
            warmth: self.candles.0,
            brightness: self.candles.1,
            grain: true,
            dips,
        }
    }
}

/// The ray under `p` in `bounds`.
fn ray_at(eye: &Eye, bounds: Rectangle, p: Point) -> ([f32; 3], [f32; 3]) {
    let nx = (p.x - bounds.x) / bounds.width.max(1.0) * 2.0 - 1.0;
    let ny = 1.0 - (p.y - bounds.y) / bounds.height.max(1.0) * 2.0;
    eye.ray(nx, ny, bounds.width / bounds.height.max(1.0))
}

/// The key under `p` (none while the security camera's lens is on), and how far toward its
/// front the pointer is (0 … 1).
pub fn key_at(eye: &Eye, bounds: Rectangle, p: Point) -> Option<(u8, f32)> {
    if eye.lens > 0.05 || eye.in_corner() {
        return None;
    }
    let (o, d) = ray_at(eye, bounds, p);
    let k = scene::pick_key(o, d)?;
    let (lo, hi) = scene::key_box(k);
    let t = scene::hit_box(o, d, lo, hi).unwrap_or(0.0);
    let z = o[2] + d[2] * t;
    Some((k, (z - lo[2]) / (hi[2] - lo[2]).max(1e-3)))
}

impl<M> shader::Program<M> for Room<M> {
    type State = State;
    type Primitive = gpu::Draw;

    fn update(&self, state: &mut State, event: &iced::Event, bounds: Rectangle, cursor: mouse::Cursor) -> Option<Action<M>> {
        if state.preset != self.preset.0 {
            state.preset = self.preset.0;
            state.eye.preset(self.preset.1);
            state.last_step = None;
        }
        match event {
            iced::Event::Keyboard(keyboard::Event::ModifiersChanged(m)) => {
                state.ctrl = m.control();
                None
            }
            iced::Event::Window(window::Event::RedrawRequested(now)) => {
                if !state.eye.moving() {
                    state.last_step = None;
                    return None;
                }
                let dt = state.last_step.map_or(1.0 / 60.0, |t| now.saturating_duration_since(t).as_secs_f32());
                state.last_step = Some(*now);
                state.eye.step(dt);
                Some(Action::request_redraw())
            }
            iced::Event::Mouse(e) => self.mouse(state, e, bounds, cursor),
            _ => None,
        }
    }

    fn draw(&self, state: &State, _cursor: mouse::Cursor, bounds: Rectangle) -> gpu::Draw {
        gpu::Draw(self.frame(&state.eye, bounds.size()))
    }

    fn mouse_interaction(&self, state: &State, bounds: Rectangle, cursor: mouse::Cursor) -> mouse::Interaction {
        match state.grip {
            Some((Grip::Look, _)) => mouse::Interaction::Grabbing,
            Some((Grip::Pan, _)) => mouse::Interaction::Move,
            Some((Grip::Keys(_), _)) => mouse::Interaction::Pointer,
            None => match cursor.position_over(bounds) {
                Some(p) if key_at(&state.eye, bounds, p).is_some() => mouse::Interaction::Pointer,
                Some(_) => mouse::Interaction::Grab,
                None => mouse::Interaction::None,
            },
        }
    }
}

impl<M> Room<M> {
    fn mouse(&self, state: &mut State, e: &mouse::Event, bounds: Rectangle, cursor: mouse::Cursor) -> Option<Action<M>> {
        let on = self.on;
        match e {
            mouse::Event::ButtonPressed(b @ (mouse::Button::Left | mouse::Button::Right)) => {
                let p = cursor.position_over(bounds)?;
                let right = *b == mouse::Button::Right || state.ctrl;
                if !right && let Some((k, depth)) = key_at(&state.eye, bounds, p) {
                    state.grip = Some((Grip::Keys(Some(k)), p));
                    return Some(Action::publish(on(Input::Down(k, click_velocity(depth)))).and_capture());
                }
                state.grip = Some((if right { Grip::Pan } else { Grip::Look }, p));
                state.last_step = None;
                Some(Action::capture())
            }
            mouse::Event::CursorMoved { position } => {
                let (grip, from) = state.grip?;
                let (dx, dy) = (position.x - from.x, position.y - from.y);
                match grip {
                    Grip::Look => state.eye.look(dx, dy),
                    Grip::Pan => state.eye.pan(dx, dy),
                    Grip::Keys(held) => {
                        // A glissando: the key under the pointer now sounds, the last one ends.
                        let now = key_at(&state.eye, bounds, *position);
                        let k = now.map(|k| k.0);
                        state.grip = Some((Grip::Keys(k), *position));
                        if k == held {
                            return Some(Action::capture());
                        }
                        return match (held, now) {
                            (Some(h), Some((n, d))) => {
                                // Both in one message is not possible: the old one ends now, the
                                // new one on the next move (moves come quickly).
                                state.grip = Some((Grip::Keys(None), *position));
                                let _ = (n, d);
                                Some(Action::publish(on(Input::Up(h))).and_capture())
                            }
                            (Some(h), None) => Some(Action::publish(on(Input::Up(h))).and_capture()),
                            (None, Some((n, d))) => Some(Action::publish(on(Input::Down(n, click_velocity(d)))).and_capture()),
                            (None, None) => Some(Action::capture()),
                        };
                    }
                }
                state.grip = Some((grip, *position));
                Some(Action::request_redraw().and_capture())
            }
            mouse::Event::ButtonReleased(mouse::Button::Left | mouse::Button::Right) => {
                let (grip, _) = state.grip.take()?;
                if let Grip::Keys(Some(k)) = grip {
                    return Some(Action::publish(on(Input::Up(k))).and_capture());
                }
                Some(if state.eye.moving() { Action::request_redraw().and_capture() } else { Action::capture() })
            }
            mouse::Event::WheelScrolled { delta } => {
                let p = cursor.position_over(bounds)?;
                let px = match delta {
                    mouse::ScrollDelta::Lines { y, .. } => -y * 100.0,
                    mouse::ScrollDelta::Pixels { y, .. } => -y,
                };
                let (_, d) = ray_at(&state.eye, bounds, p);
                state.eye.wheel(px, d);
                state.last_step = None;
                Some(Action::request_redraw().and_capture())
            }
            _ => None,
        }
    }
}
