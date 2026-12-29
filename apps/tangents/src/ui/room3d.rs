//! The piano room (see `app::piano_room`): a wireframe room in the manner of warped golf's
//! clubhouse lobby, an upright piano in its middle with real-looking keys and two candles, drawn
//! on the GPU through iced's `shader` widget as `ui::object3d` is.
//!
//! - [`camera`]: the eye, orbiting the floor under the pedals (orbit, pan, zoom, the
//!   security camera; pure, tested);
//! - [`scene`]: the geometry, the floor's planks, the keys' places and picking (pure, tested);
//! - [`upright`]: the mahogany upright's geometry;
//! - [`gpu`]: the pipelines and `room.wgsl`, the shading.
//!
//! The piano is the mahogany upright, drawn by two sliders the app keeps: its glowing feature
//! edges (`lines`) and its lit, polished surfaces (`textures`: from the room's own colour to
//! the wood's colour and gloss the app's), freely mixed. It is built once.
//!
//! The app chooses the background and the lines' colour (the glow follows the lines); whether
//! the room is dark and the lines glow or are inked follows from the two.
//!
//! The widget keeps the eye (its state); the app gives it the keys' dips, the candles and the
//! flames' clock, the candles' places and the floor's shape, and hears the keys pressed and the
//! candles moved with the pointer ([`Input`]): a candle is picked and dragged over the floor
//! (it never orbits the eye or plays a key), a double click on it sends it home; a double click
//! on the open floor sends the eye home. It asks for frames
//! only while the eye moves; the flames move on the app's tick for the room (see
//! `Tangents::subscription`).

pub mod camera;
pub mod gpu;
pub mod holo;
pub mod mechanism;
pub mod scene;
#[cfg(test)]
mod tests;
pub mod upright;

use camera::{Eye, Preset};
use iced::widget::shader::{self, Action};
use iced::{Color, Element, Length, Point, Rectangle, keyboard, mouse, window};
use std::time::Instant;

/// What the pointer does to the piano and the candles.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Input {
    /// A key pressed (pitch, velocity).
    Down(u8, u8),
    /// A key let go.
    Up(u8),
    /// A candle (0 left, 1 right) dragged to (x, z) on the floor (kept off the piano and on the
    /// lit floor).
    Candle(usize, [f32; 2]),
    /// A candle's drag let go.
    CandleDone,
    /// A candle double-clicked: back to its place at first.
    CandleReset(usize),
    /// The metronome dragged to (x, z) on the floor (kept as a candle is), let go; clicked (no
    /// drag): switched on or off.
    Metronome([f32; 2]),
    MetronomeDone,
    MetronomeToggle,
}

/// Two presses this close in time (and place) are a double click.
const DOUBLE_CLICK: std::time::Duration = std::time::Duration::from_millis(350);
const DOUBLE_SLOP: f32 = 6.0;

/// The velocity of a key pressed with the pointer: firmer toward the key's front.
pub fn click_velocity(depth: f32) -> u8 {
    (64.0 + 48.0 * depth.clamp(0.0, 1.0)).round() as u8
}

/// The roll mod: none, the roll mechanism let into the upper panel ([`mechanism`]), or the
/// holographic pane over the keys.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum RollMod {
    #[default]
    Off,
    Mechanical,
    Holographic,
}

impl RollMod {
    pub const ALL: [RollMod; 3] = [RollMod::Off, RollMod::Mechanical, RollMod::Holographic];

    pub fn label(self) -> &'static str {
        match self {
            RollMod::Off => "off",
            RollMod::Mechanical => "mechanical",
            RollMod::Holographic => "holographic",
        }
    }

    pub fn from_label(s: &str) -> Option<RollMod> {
        RollMod::ALL.into_iter().find(|m| m.label() == s)
    }

    pub fn index(self) -> f32 {
        match self {
            RollMod::Off => 0.0,
            RollMod::Mechanical => 1.0,
            RollMod::Holographic => 2.0,
        }
    }
}

/// The room's background, and the main screen's: one colour, or a gradient from the first to the second, top to
/// bottom or from the middle out to the corners.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Gradient {
    #[default]
    Plain,
    Horizontal,
    Circular,
}

impl Gradient {
    pub const ALL: [Gradient; 3] = [Gradient::Plain, Gradient::Horizontal, Gradient::Circular];

    pub fn label(self) -> &'static str {
        match self {
            Gradient::Plain => "plain",
            Gradient::Horizontal => "horizontal",
            Gradient::Circular => "circular",
        }
    }

    pub fn from_label(s: &str) -> Option<Gradient> {
        Gradient::ALL.into_iter().find(|g| g.label() == s)
    }

    fn index(self) -> f32 {
        match self {
            Gradient::Plain => 0.0,
            Gradient::Horizontal => 1.0,
            Gradient::Circular => 2.0,
        }
    }

    /// How far from the first colour toward the second the background is at `p` in a picture
    /// of `size` (pixels): 0 … 1 top to bottom, or the middle to the corners. The shader's
    /// `bg_at` is this; the main screen's backdrop is drawn from it (see `ui::backdrop`).
    pub fn at(self, p: [f32; 2], size: [f32; 2]) -> f32 {
        let (w, h) = (size[0].max(1.0), size[1].max(1.0));
        match self {
            Gradient::Plain => 0.0,
            Gradient::Horizontal => (p[1] / h).clamp(0.0, 1.0),
            Gradient::Circular => {
                let (x, y) = (p[0] / w * 2.0 - 1.0, p[1] / h * 2.0 - 1.0);
                ((x * x + y * y).sqrt() / std::f32::consts::SQRT_2).clamp(0.0, 1.0)
            }
        }
    }
}

/// The most marks the mechanism's paper carries.
pub const MAX_MARKS: usize = 256;
/// The marks' block's vectors (the shader's array): the paper's, or the pane's (see
/// [`holo::pack`]).
pub const MARK_VECS: usize = holo::LINE_VECS + 3 * holo::MAX_NOTES;

/// The holographic pane's look (the panel's settings): its colour, its lines' thickness, glow
/// and alpha; the notes' glow, depth and gloss; how far the piano dims what lies behind it; the
/// notes' tail opacity (all 0 … 1 but the colour); the half the notes travel on, the other
/// half shown too (the extension); how many notes and lines the marks hold (see [`holo::pack`]).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Holo {
    pub colour: Color,
    pub line: f32,
    pub glow: f32,
    pub alpha: f32,
    pub note_glow: f32,
    pub note_depth: f32,
    pub note_gloss: f32,
    pub behind: f32,
    pub tail: f32,
    pub travel: holo::Half,
    pub extension: bool,
    pub notes: usize,
    pub lines: usize,
}

impl Default for Holo {
    fn default() -> Self {
        Holo {
            colour: Color::WHITE,
            line: 0.35,
            glow: 0.5,
            alpha: 0.8,
            note_glow: 0.5,
            note_depth: 0.3,
            note_gloss: 0.5,
            behind: 0.4,
            tail: 0.35,
            travel: holo::Half::Back,
            extension: false,
            notes: 0,
            lines: 0,
        }
    }
}

impl Holo {
    /// Whether `half` is drawn: the notes' half, the other with the extension on.
    pub fn shows(&self, half: holo::Half) -> bool {
        half == self.travel || self.extension
    }

    /// The segments along each note (one when flat).
    pub fn segments(&self) -> u32 {
        if self.note_depth > 0.0 { holo::SEGMENTS } else { 1 }
    }
}

/// What the roll mod shows this frame: its mode, how far the paper has moved (metres; its spools
/// turn by it) and the marks: for the mechanism each a perforation (pitch, or
/// `mechanism::PEDAL`; its top's and its bottom's place along the paper's path, metres), at
/// most [`MAX_MARKS`].
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Marks {
    pub mode: RollMod,
    pub travel: f32,
    pub marks: Vec<[f32; 4]>,
    pub holo: Holo,
}

/// The widget: what the app gives it.
#[derive(Clone, Debug)]
pub struct Room<M> {
    /// 88 keys then the three pedals, 0 … 1.
    pub dips: [f32; 92],
    /// The flames' clock, s.
    pub time: f32,
    /// The candles pad: across (warmth) and up (brightness), 0 … 1.
    pub candles: (f32, f32),
    /// The candles drawn (hidden, their light stays: the same light on the keys, the same pad;
    /// they cannot be dragged).
    pub candles_shown: bool,
    /// The candles' places on the floor (x, z), as kept (see [`Room::candles_at`]).
    pub candle_at: [[f32; 2]; 2],
    /// The floor's shape (the floor pad).
    pub floor: scene::FloorShape,
    /// A view to go to, once per new number.
    pub preset: (u32, Preset),
    /// The lines' colour (their glow is of it) and the room's background.
    pub ink: Color,
    pub bg: Color,
    /// The piano's lines and textures (0 … 1 each, see the module's notes); its wood colour
    /// and gloss (0 … 1).
    pub lines: f32,
    pub textures: f32,
    pub wood: Color,
    pub gloss: f32,
    /// Tone drawn as pen hatching: on the piano's case, on the floor's shadows.
    pub hatch_piano: bool,
    pub hatch_floor: bool,
    /// The background's gradient and its second colour.
    pub gradient: Gradient,
    pub bg2: Color,
    /// The roll mod and what it shows.
    pub roll: Marks,
    /// The metronome's place on the floor (x, z, as kept) and its pendulum's angle (radians).
    pub metronome_at: [f32; 2],
    pub swing: f32,
    /// How far each layer has come in (0 … 1, the room's first entrance; see
    /// `app::entrance`): the floor (from the middle out), the piano, the things on the floor.
    pub reveal: [f32; 4],
    pub on: fn(Input) -> M,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Grip {
    Look,
    Pan,
    /// Playing: the key under the pointer.
    Keys(Option<u8>),
    /// A candle dragged, and the offset from the floor under the pointer to its place.
    Candle(usize, [f32; 2]),
    /// The metronome held: the offset from the floor under the pointer to its place, where it
    /// was pressed (on screen), whether it has been dragged.
    Metronome([f32; 2], Point, bool),
}

#[derive(Default)]
pub struct State {
    pub eye: Eye,
    grip: Option<(Grip, Point)>,
    ctrl: bool,
    preset: u32,
    last_step: Option<Instant>,
    /// The last press: when and where (for a double click).
    last_press: Option<(Instant, Point)>,
}

pub fn view<'a, M: 'a>(room: Room<M>) -> Element<'a, M> {
    shader::Shader::new(room).width(Length::Fill).height(Length::Fill).into()
}

/// A picture of `room` as one first sees it, standing still: from the arrival, no grain, its
/// corners cut by `corner`, twice as tall as the view it is framed by: the floor runs on under
/// that and fades into the room's own colour ([`STILL_FADE`]), quiet enough there for words. It hears nothing and asks for no frames (see `gpu`: rendered once,
/// then kept).
pub fn still<'a, M: 'a>(room: Room<M>, corner: f32) -> Element<'a, M> {
    shader::Shader::new(Still { room, corner }).width(Length::Fill).height(Length::Fill).into()
}

struct Still<M> {
    room: Room<M>,
    corner: f32,
}

impl<M> Still<M> {
    fn frame(&self, size: iced::Size) -> gpu::Frame {
        // Framed by the top half; the bottom one is what lies under the frame.
        let f = self.room.frame(&Eye::default(), iced::Size::new(size.width, size.height / 2.0));
        let view_proj = framed(f.view_proj, STILL_AT, [STILL_ZOOM, STILL_ZOOM / 2.0], [0.0, 0.5 - STILL_DOWN]);
        gpu::Frame { view_proj, fine: STILL_FINE, grain: false, corner: self.corner, fade: STILL_FADE, ..f }
    }
}

/// The piano's top and foot in a still `size` big, from its top.
#[cfg(test)]
pub fn still_piano(size: iced::Size) -> (f32, f32) {
    let m = Still { room: tests::dummy(), corner: 0.0 }.frame(size).view_proj;
    let (x, back, front) = upright::FOOTPRINT;
    let ys = [-x, x].into_iter().flat_map(|x| [back, front].map(|z| (x, z))).flat_map(|(x, z)| {
        // (The lid ends at the key slip's back: only the feet stand out in front.)
        let lid = if z > 0.0 { 0.0 } else { upright::HEIGHT };
        [0.0, lid].map(|y| {
            let r = |k: usize| m[k] * x + m[4 + k] * y + m[8 + k] * z + m[12 + k];
            (1.0 - r(1) / r(3)) * size.height / 2.0
        })
    });
    ys.fold((f32::MAX, f32::MIN), |(a, b), y| (a.min(y), b.max(y)))
}

/// What a still shows of the arrival's view: the middle of the piano and its candles (in the
/// view's −1 … 1, y up) enlarged this much, and its lines' weight against the room's (it is a
/// small picture of a large one).
const STILL_AT: [f32; 2] = [-0.12, -0.04];
const STILL_ZOOM: f32 = 1.35;
const STILL_FINE: f32 = 0.4;
/// How far down the picture it stands from the middle of the top half (the view's units: 2 the
/// picture's height): the piano midway between the welcome tile's top and its words.
const STILL_DOWN: f32 = 0.235;
/// Where the floor begins to fade and where it is gone, from the picture's top (0 … 1).
const STILL_FADE: [f32; 2] = [0.5, 0.86];

/// `m` (column by column) with the point `at` of its view brought to `to`, and what is round it
/// `zoom` times as large (each way).
fn framed(mut m: [f32; 16], at: [f32; 2], zoom: [f32; 2], to: [f32; 2]) -> [f32; 16] {
    for c in m.as_chunks_mut::<4>().0 {
        for k in 0..2 {
            c[k] = zoom[k] * (c[k] - at[k] * c[3]) + to[k] * c[3];
        }
    }
    m
}

impl<M> shader::Program<M> for Still<M> {
    type State = ();
    type Primitive = gpu::Draw;

    fn draw(&self, _: &(), _: mouse::Cursor, bounds: Rectangle) -> gpu::Draw {
        gpu::Draw { frame: self.frame(bounds.size()), still: true }
    }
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
    /// The candles' places as drawn: kept off the piano and on the lit floor of the floor's
    /// shape now (a candle left outside when the floor shrank is drawn at its edge).
    pub fn candles_at(&self) -> [[f32; 2]; 2] {
        self.candle_at.map(|p| scene::candle_kept(&camera::ROOM, self.floor, p))
    }

    /// The metronome's place as drawn (kept off the piano and on the lit floor).
    pub fn metronome_place(&self) -> [f32; 2] {
        scene::kept(&camera::ROOM, self.floor, self.metronome_at, scene::METRONOME_R)
    }

    /// The holographic pane's uniforms (see `holo0` … `holo5` in the shader).
    fn holo_frame(&self) -> [f32; 24] {
        let h = &self.roll.holo;
        let c = rgb(h.colour);
        let b = |x: bool| if x { 1.0 } else { 0.0 };
        [
            c[0],
            c[1],
            c[2],
            h.alpha.clamp(0.0, 1.0),
            h.line.clamp(0.0, 1.0),
            h.glow.clamp(0.0, 1.0),
            holo::behind(h.behind),
            h.tail.clamp(0.0, 1.0),
            h.note_glow.clamp(0.0, 1.0),
            h.note_depth.clamp(0.0, 1.0) * holo::NOTE_DEPTH,
            h.note_gloss.clamp(0.0, 1.0),
            h.notes.min(holo::MAX_NOTES) as f32,
            holo::FRONT[0],
            holo::FRONT[1],
            holo::BACK[0],
            holo::BACK[1],
            holo::FADE,
            scene::WHITE_W,
            scene::BOARD_W,
            h.lines.min(holo::MAX_LINES) as f32,
            b(h.shows(holo::Half::Front)),
            b(h.shows(holo::Half::Back)),
            h.segments() as f32,
            holo::SPEED,
        ]
    }

    pub fn frame(&self, eye: &Eye, size: iced::Size) -> gpu::Frame {
        let aspect = size.width / size.height.max(1.0);
        let (mut lights, col, h) = candle_light(self.time, self.candles.0, self.candles.1);
        // The first entrance: each layer as far as it has come in.
        let [floor_in, piano_in, things_in, _] = self.reveal.map(|k| k.clamp(0.0, 1.0));
        for l in &mut lights {
            *l *= things_in;
        }
        let w = scene::wicks(self.candles_at());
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
            candles: self.candles_shown && things_in > 0.0,
            floor: [r.half_w, 0.5 * (r.z1 - r.z0), 0.5 * (r.z0 + r.z1), self.floor.fade * floor_in],
            extent: self.floor.extent * floor_in,
            flames: [(w[0], lights[0]), (w[1], lights[1])],
            flame_col: col,
            flame_h: h,
            barrel: eye.barrel(),
            lens: eye.lens,
            warmth: self.candles.0,
            brightness: self.candles.1,
            grain: true,
            lines: self.lines.clamp(0.0, 1.0) * piano_in,
            textures: self.textures.clamp(0.0, 1.0) * piano_in,
            wood: rgb(self.wood),
            gloss: self.gloss.clamp(0.0, 1.0),
            hatch: [self.hatch_piano, self.hatch_floor],
            roll: self.roll.mode,
            travel: self.roll.travel,
            marks: self.roll.marks.iter().take(MARK_VECS).copied().collect(),
            holo: self.holo_frame(),
            holo_look: self.roll.holo,
            back: { let c = rgb(self.bg2); [c[0], c[1], c[2], self.gradient.index()] },
            metronome: { let m = self.metronome_place(); [m[0], m[1], self.swing] },
            dips,
            show: [floor_in > 0.0, piano_in > 0.0, things_in > 0.0],
            corner: 0.0,
            fade: [0.0; 2],
            fine: 1.0,
        }
    }
}

/// Where the hatching's two sets of strokes begin and how long each takes to come in, in tone
/// (0 in the light … 1 in the dark): the shader's `hatch_weights` (`room.wgsl`) is this, kept
/// here to be tested.
#[cfg(test)]
pub const HATCH_MID: (f32, f32) = (0.30, 0.15);
#[cfg(test)]
pub const HATCH_DARK: (f32, f32) = (0.62, 0.15);

/// The hatching at `tone` (0 lit … 1 dark): how far in each set of strokes is (0 none … 1
/// full): light is clean, the mid tones one set along the board, the dark cross-hatched.
#[cfg(test)]
pub fn hatch_weights(tone: f32) -> [f32; 2] {
    let s = |x: f32| {
        let t = x.clamp(0.0, 1.0);
        t * t * (3.0 - 2.0 * t)
    };
    [s((tone - HATCH_MID.0) / HATCH_MID.1), s((tone - HATCH_DARK.0) / HATCH_DARK.1)]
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
    pick_key_ray(o, d)
}

fn pick_key_ray(o: [f32; 3], d: [f32; 3]) -> Option<(u8, f32)> {
    let k = scene::pick_key(o, d)?;
    let (lo, hi) = scene::key_box(k);
    let t = scene::hit_box(o, d, lo, hi).unwrap_or(0.0);
    let z = o[2] + d[2] * t;
    Some((k, (z - lo[2]) / (hi[2] - lo[2]).max(1e-3)))
}

impl<M> Room<M> {
    /// The candle under `p` (none hidden, none through the security camera's lens), nearer
    /// than any key there.
    pub fn candle_at_point(&self, eye: &Eye, bounds: Rectangle, p: Point) -> Option<usize> {
        if !self.candles_shown || eye.lens > 0.05 || eye.in_corner() {
            return None;
        }
        let (o, d) = ray_at(eye, bounds, p);
        let (i, t) = scene::pick_candle(self.candles_at(), o, d)?;
        let key = scene::pick_key(o, d).and_then(|k| {
            let (lo, hi) = scene::key_box(k);
            scene::hit_box(o, d, lo, hi)
        });
        key.is_none_or(|tk| t <= tk).then_some(i)
    }

    /// Whether the metronome is under `p` (not through the security camera's lens), nearer than
    /// any key or candle there.
    pub fn metronome_at_point(&self, eye: &Eye, bounds: Rectangle, p: Point) -> bool {
        if eye.lens > 0.05 || eye.in_corner() {
            return false;
        }
        let (o, d) = ray_at(eye, bounds, p);
        let Some(t) = scene::pick_metronome(self.metronome_place(), o, d) else { return false };
        let key = scene::pick_key(o, d).and_then(|k| {
            let (lo, hi) = scene::key_box(k);
            scene::hit_box(o, d, lo, hi)
        });
        let candle = self.candles_shown.then(|| scene::pick_candle(self.candles_at(), o, d)).flatten().map(|c| c.1);
        key.is_none_or(|tk| t <= tk) && candle.is_none_or(|tc| t <= tc)
    }

    /// The floor under `p` (x, z).
    fn floor_at(eye: &Eye, bounds: Rectangle, p: Point) -> Option<[f32; 2]> {
        let (o, d) = ray_at(eye, bounds, p);
        scene::floor_hit(o, d)
    }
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
        gpu::Draw { frame: self.frame(&state.eye, bounds.size()), still: false }
    }

    fn mouse_interaction(&self, state: &State, bounds: Rectangle, cursor: mouse::Cursor) -> mouse::Interaction {
        match state.grip {
            Some((Grip::Look, _)) => mouse::Interaction::Grabbing,
            Some((Grip::Pan, _)) => mouse::Interaction::Move,
            Some((Grip::Keys(_), _)) => mouse::Interaction::Pointer,
            Some((Grip::Candle(..) | Grip::Metronome(..), _)) => mouse::Interaction::Grabbing,
            None => match cursor.position_over(bounds) {
                Some(p)
                    if self.candle_at_point(&state.eye, bounds, p).is_some()
                        || self.metronome_at_point(&state.eye, bounds, p)
                        || key_at(&state.eye, bounds, p).is_some() =>
                {
                    mouse::Interaction::Pointer
                }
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
                let now = Instant::now();
                let double = !right && state.last_press.is_some_and(|(t, q)| now.saturating_duration_since(t) < DOUBLE_CLICK && p.distance(q) < DOUBLE_SLOP);
                state.last_press = if right || double { None } else { Some((now, p)) };
                if !right && let Some(i) = self.candle_at_point(&state.eye, bounds, p) {
                    if double {
                        return Some(Action::publish(on(Input::CandleReset(i))).and_capture());
                    }
                    let at = self.candles_at()[i];
                    let off = Self::floor_at(&state.eye, bounds, p).map_or([0.0, 0.0], |f| [at[0] - f[0], at[1] - f[1]]);
                    state.grip = Some((Grip::Candle(i, off), p));
                    return Some(Action::capture());
                }
                if !right && self.metronome_at_point(&state.eye, bounds, p) {
                    let at = self.metronome_place();
                    let off = Self::floor_at(&state.eye, bounds, p).map_or([0.0, 0.0], |f| [at[0] - f[0], at[1] - f[1]]);
                    state.grip = Some((Grip::Metronome(off, p, false), p));
                    return Some(Action::capture());
                }
                if !right && let Some((k, depth)) = key_at(&state.eye, bounds, p) {
                    state.grip = Some((Grip::Keys(Some(k)), p));
                    return Some(Action::publish(on(Input::Down(k, click_velocity(depth)))).and_capture());
                }
                if double {
                    state.eye.go_home();
                    state.last_step = None;
                    return Some(Action::request_redraw().and_capture());
                }
                state.grip = Some((if right { Grip::Pan } else { Grip::Look }, p));
                state.last_step = None;
                Some(Action::capture())
            }
            mouse::Event::CursorMoved { position } => {
                let (grip, from) = state.grip?;
                let (dx, dy) = (position.x - from.x, position.y - from.y);
                match grip {
                    Grip::Candle(i, off) => {
                        // Over the floor under the pointer (kept as the app keeps it).
                        let f = Self::floor_at(&state.eye, bounds, *position)?;
                        let to = scene::candle_kept(&camera::ROOM, self.floor, [f[0] + off[0], f[1] + off[1]]);
                        state.grip = Some((grip, *position));
                        return Some(Action::publish(on(Input::Candle(i, to))).and_capture());
                    }
                    Grip::Metronome(off, p0, moved) => {
                        // A press that moves a few points is a drag (else a click).
                        if !moved && position.distance(p0) < DOUBLE_SLOP {
                            return Some(Action::capture());
                        }
                        state.grip = Some((Grip::Metronome(off, p0, true), *position));
                        let f = Self::floor_at(&state.eye, bounds, *position)?;
                        let to = scene::kept(&camera::ROOM, self.floor, [f[0] + off[0], f[1] + off[1]], scene::METRONOME_R);
                        return Some(Action::publish(on(Input::Metronome(to))).and_capture());
                    }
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
                if let Grip::Candle(..) = grip {
                    return Some(Action::publish(on(Input::CandleDone)).and_capture());
                }
                if let Grip::Metronome(_, _, moved) = grip {
                    return Some(Action::publish(on(if moved { Input::MetronomeDone } else { Input::MetronomeToggle })).and_capture());
                }
                Some(if state.eye.moving() { Action::request_redraw().and_capture() } else { Action::capture() })
            }
            mouse::Event::WheelScrolled { delta } => {
                cursor.position_over(bounds)?;
                let px = match delta {
                    mouse::ScrollDelta::Lines { y, .. } => -y * 100.0,
                    mouse::ScrollDelta::Pixels { y, .. } => -y,
                };
                state.eye.wheel(px);
                state.last_step = None;
                Some(Action::request_redraw().and_capture())
            }
            _ => None,
        }
    }
}
