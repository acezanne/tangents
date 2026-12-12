//! The toolbar's three hero buttons, drawn on canvases: play as a machined metal hi-fi transport
//! button, the add "+" on a candy swirl, and the modulation matrix as a ring with two jack plugs
//! patched into it, a cable with its plug dangling out of it for each connection (up to
//! [`MAX_CABLES`]).
//!
//! Each stays a real `button` (its message, its hit area); the canvas reads hover from the
//! pointer, keeps its own pressed look (it sees the press before the button does, and lets it
//! through), and caches its drawing until its look changes, so a playing transport does not
//! tessellate the metal every frame. Nothing animates on its own.
//!
//! Iced's canvas has linear gradients only: the metal's conic sheen and the swirl are built from
//! thin overlapping wedges whose colour turns with their angle, the brushing from hairline rings.

use crate::ui::theme;
use iced::widget::canvas::{self, Cache, Frame, Geometry, LineCap, LineJoin, Path, Stroke, gradient::Linear};
use iced::widget::{Space, button, container, stack};
use iced::{Alignment, Color, Element, Point, Radians, Rectangle, Renderer, Size, Theme, Vector, mouse};
use std::cell::Cell;
use std::f32::consts::{PI, TAU};

/// The most connections the matrix button shows as dangling cables (more would tangle it).
pub const MAX_CABLES: usize = 6;

/// How many dangling cables `connections` matrix rows show.
pub fn cables(connections: usize) -> usize {
    connections.min(MAX_CABLES)
}

/// A button with nothing of its own drawn: the canvas in it (or over it) is the look.
fn bare(_: &Theme, _: button::Status) -> button::Style {
    button::Style::default()
}

/// The transport's play/pause, `d` square (the metal a little inside, its shadow around it).
pub fn play<'a, M: Clone + 'a>(playing: bool, d: f32, press: M) -> Element<'a, M> {
    button(canvas::Canvas::new(Metal { playing }).width(d).height(d)).width(d).height(d).padding(0).style(bare).on_press(press).into()
}

/// The add "+", `d` across; `open` while its menu is.
pub fn add<'a, M: Clone + 'a>(open: bool, d: f32, press: M) -> Element<'a, M> {
    button(canvas::Canvas::new(Swirl { open }).width(d).height(d)).width(d).height(d).padding(0).style(bare).on_press(press).into()
}

/// The matrix window's button: a `d` round button centred in `w` by `h`, the drawing (its
/// cables reach past the ring) over it. `wrap` dresses the button (a tooltip): only the ring
/// takes clicks.
pub fn matrix<'a, M: Clone + 'a>(
    open: bool,
    connections: usize,
    (d, w, h): (f32, f32, f32),
    press: M,
    wrap: impl FnOnce(Element<'a, M>) -> Element<'a, M>,
) -> Element<'a, M> {
    let b = button(Space::new().width(d).height(d)).width(d).height(d).padding(0).style(bare).on_press(press);
    let under = container(wrap(b.into())).width(w).height(h).align_x(Alignment::Center).align_y(Alignment::Center);
    let over = canvas::Canvas::new(Patch { open, cables: cables(connections), d }).width(w).height(h);
    stack![under, over].width(w).height(h).into()
}

// ---- shared ---------------------------------------------------------------------------------

/// A canvas's own state: pressed (from the press to the release), and its drawing cached under
/// a key of what it shows.
#[derive(Default)]
pub struct State {
    pressed: bool,
    cache: Cache,
    key: Cell<Option<u64>>,
}

/// Tracks the press on `hit` (never capturing it: the button under or around still gets it).
fn track<M>(state: &mut State, event: &canvas::Event, hit: Rectangle, cursor: mouse::Cursor) -> Option<canvas::Action<M>> {
    match event {
        canvas::Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)) if cursor.is_over(hit) => {
            state.pressed = true;
            Some(canvas::Action::request_redraw())
        }
        canvas::Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)) if state.pressed => {
            state.pressed = false;
            Some(canvas::Action::request_redraw())
        }
        _ => None,
    }
}

/// The cached drawing for `flags` (with the palette's generation), drawn anew when they change.
fn cached(state: &State, renderer: &Renderer, size: Size, flags: u64, draw: impl FnOnce(&mut Frame)) -> Geometry {
    let key = flags | theme::generation() << 16;
    if state.key.get() != Some(key) {
        state.cache.clear();
        state.key.set(Some(key));
    }
    state.cache.draw(renderer, size, draw)
}

fn bits(flags: &[bool]) -> u64 {
    flags.iter().enumerate().fold(0, |acc, (i, &on)| acc | (u64::from(on) << i))
}

fn rgba(r: f32, g: f32, b: f32, a: f32) -> Color {
    Color { r, g, b, a }
}

fn white(a: f32) -> Color {
    rgba(1.0, 1.0, 1.0, a)
}

fn black(a: f32) -> Color {
    rgba(0.0, 0.0, 0.0, a)
}

/// A pie slice of the disc at `c`, from angle `a0` to `a1` (radians, clockwise on screen).
fn wedge(c: Point, r: f32, a0: f32, a1: f32) -> Path {
    Path::new(|b| {
        // (`arc` starts a subpath of its own at its start.)
        b.arc(canvas::path::Arc { center: c, radius: r, start_angle: Radians(a0), end_angle: Radians(a1) });
        b.line_to(c);
        b.close();
    })
}

fn line(width: f32, color: Color) -> Stroke<'static> {
    Stroke { width, line_cap: LineCap::Round, line_join: LineJoin::Round, ..Stroke::default() }.with_color(color)
}

/// `c` taken towards black until it has `ratio` against `on` (or as dark as it goes).
fn legible(c: Color, on: Color, ratio: f32) -> Color {
    let mut c = c;
    for _ in 0..16 {
        if theme::contrast(c, on) >= ratio {
            break;
        }
        c = theme::mix(c, Color::BLACK, 0.12);
    }
    c
}

/// A small, fixed scatter in 0..1 (the brushing's grain: the same every frame).
fn grain(i: u32) -> f32 {
    let x = i.wrapping_mul(2_654_435_761) ^ (i.wrapping_mul(40_503) >> 7);
    ((x >> 8) & 0xffff) as f32 / 65535.0
}

// ---- play: brushed metal --------------------------------------------------------------------

struct Metal {
    playing: bool,
}

/// Steel from dark (0) to polished (1), a hint cool.
fn steel(v: f32) -> Color {
    let v = v.clamp(0.0, 1.0);
    let (lo, hi) = ([0.20, 0.21, 0.235], [0.975, 0.98, 0.99]);
    rgba(lo[0] + (hi[0] - lo[0]) * v, lo[1] + (hi[1] - lo[1]) * v, lo[2] + (hi[2] - lo[2]) * v, 1.0)
}

/// The face's middle tone, which the glyph must read against.
const FACE_MID: f32 = 0.66;

impl<M> canvas::Program<M> for Metal {
    type State = State;

    fn update(&self, state: &mut State, event: &canvas::Event, bounds: Rectangle, cursor: mouse::Cursor) -> Option<canvas::Action<M>> {
        track(state, event, bounds, cursor)
    }

    fn draw(&self, state: &State, renderer: &Renderer, _theme: &Theme, bounds: Rectangle, cursor: mouse::Cursor) -> Vec<Geometry> {
        let hot = cursor.is_over(bounds);
        let pressed = state.pressed;
        let playing = self.playing;
        vec![cached(state, renderer, bounds.size(), bits(&[playing, hot, pressed]), |f| metal(f, bounds.size(), playing, hot, pressed))]
    }
}

fn metal(f: &mut Frame, size: Size, playing: bool, hot: bool, pressed: bool) {
    let c = Point::new(size.width / 2.0, size.height / 2.0);
    let r = size.width.min(size.height) / 2.0 - 1.75;
    // The shadow it casts (on the paper; lost on the night, where the glow and the rim carry it).
    for (k, a) in [64u8, 40, 22, 10].into_iter().enumerate() {
        let k = k as f32;
        let drop = if pressed { 0.4 } else { 0.9 };
        f.fill(&Path::circle(c + Vector::new(0.0, drop + 0.35 * k), r + 0.15 + 0.45 * k), theme::shade(a));
    }
    if playing {
        for (k, a) in [0.32, 0.16, 0.07].into_iter().enumerate() {
            f.stroke(&Path::circle(c, r + 0.5 + 0.55 * k as f32), line(1.1, theme::fade(theme::accent(), a * theme::glow())));
        }
    }
    // The bezel: a convex ring, lit from the top left (pressed: the light falls the other way).
    let bezel = Path::circle(c, r);
    let (hi, lo) = if pressed { (0.40, 0.86) } else { (0.99, 0.30) };
    let d = r * 0.72;
    f.fill(
        &bezel,
        Linear::new(c + Vector::new(-d, -d), c + Vector::new(d, d))
            .add_stop(0.0, steel(hi))
            .add_stop(0.45, steel((hi + lo) / 2.0 + 0.08))
            .add_stop(1.0, steel(lo)),
    );
    f.stroke(&bezel, line(0.8, black(0.5)));
    // The groove between bezel and face: dark, lit in the accent while playing.
    let groove = Path::circle(c, r - 2.3);
    f.stroke(&groove, line(1.4, black(0.55)));
    if playing {
        f.stroke(&groove, line(2.8, theme::fade(theme::accent(), 0.35 * theme::glow().max(0.6))));
        f.stroke(&groove, line(1.0, theme::accent()));
    }
    // The face: a conic sheen (bright to the top left and bottom right, darker bands between),
    // from thin overlapping wedges.
    let rf = r - 3.3;
    let n = 120;
    let step = TAU / n as f32;
    let turn = if pressed {
        -0.2
    } else if hot {
        0.3
    } else {
        0.0
    };
    for i in 0..n {
        let a = i as f32 * step;
        let mid = a + step / 2.0;
        let v = (2.0 * (mid - PI / 4.0 - turn)).cos();
        let mut b = 0.60 + 0.30 * v + 0.10 * v.max(0.0).powi(6) - 0.04 * mid.sin();
        if hot {
            b += 0.05;
        }
        if pressed {
            b -= 0.08;
        }
        f.fill(&wedge(c, rf, a, a + step * 1.7), steel(b));
    }
    // Concentric brushing: hairline rings, a little lighter or darker by turns.
    let mut i = 0u32;
    let mut rr = 0.9;
    while rr < rf - 0.3 {
        let a = 0.008 + 0.025 * grain(i);
        let ink = if i.is_multiple_of(2) { white(a * 1.2) } else { black(a) };
        f.stroke(&Path::circle(c, rr), Stroke::default().with_width(0.4).with_color(ink));
        rr += 0.55;
        i += 1;
    }
    // A soft bloom of light to the top left.
    for k in 0..5 {
        let k = k as f32;
        f.fill(&Path::circle(c + Vector::new(-rf * 0.30, -rf * 0.36), rf * (0.56 - 0.1 * k)), white(0.035));
    }
    // The face's lip, set into the bezel: in shadow at the top left, catching light at the
    // bottom right.
    let lip = Path::circle(c, rf);
    let e = rf * 0.72;
    let depth = if pressed { 0.7 } else { 0.5 };
    f.stroke(
        &lip,
        Stroke {
            style: canvas::Style::Gradient(
                Linear::new(c + Vector::new(-e, -e), c + Vector::new(e, e)).add_stop(0.0, black(depth)).add_stop(1.0, white(0.75)).into(),
            ),
            width: 1.1,
            ..Stroke::default()
        },
    );
    // The glyph, engraved: a lit lower edge, a shaded upper one; lit in the accent while playing.
    let at = c + Vector::new(0.0, if pressed { 0.5 } else { 0.0 });
    let g = r * 0.62;
    glyph(f, playing, at + Vector::new(0.0, 0.55), g, white(0.5));
    glyph(f, playing, at + Vector::new(0.0, -0.45), g, black(0.3));
    let ink = if playing { legible(theme::accent(), steel(FACE_MID), 3.2) } else { steel(0.14) };
    glyph(f, playing, at, g, ink);
}

/// Play (a triangle, nudged right to sit optically centred) or pause (two bars), `g` tall.
fn glyph(f: &mut Frame, pause: bool, c: Point, g: f32, color: Color) {
    if pause {
        let (w, gap) = (g * 0.27, g * 0.24);
        for x in [c.x - gap / 2.0 - w, c.x + gap / 2.0] {
            f.fill(&Path::rounded_rectangle(Point::new(x, c.y - g / 2.0), Size::new(w, g), (w * 0.3).into()), color);
        }
    } else {
        let x = c.x - g * 0.32;
        let tri = Path::new(|b| {
            b.move_to(Point::new(x, c.y - g / 2.0));
            b.line_to(Point::new(x + g * 0.88, c.y));
            b.line_to(Point::new(x, c.y + g / 2.0));
            b.close();
        });
        f.fill(&tri, color);
    }
}

// ---- add: a candy swirl ---------------------------------------------------------------------

struct Swirl {
    open: bool,
}

/// The swirl's colours, round the wheel: pink, tangerine, grape, cornflower, teal.
const SWIRL: [Color; 5] = [
    Color::from_rgb(1.0, 0.31, 0.60),
    Color::from_rgb(1.0, 0.50, 0.22),
    Color::from_rgb(0.66, 0.30, 1.0),
    Color::from_rgb(0.29, 0.45, 1.0),
    Color::from_rgb(0.08, 0.72, 0.78),
];

/// The swirl's colour at angle `a` (radians), darkened as needed so the white "+" keeps 3:1.
fn swirl_at(palette: &[Color; 5], a: f32) -> Color {
    let u = (a / TAU).rem_euclid(1.0) * palette.len() as f32;
    let i = (u as usize).min(palette.len() - 1);
    let t = u - i as f32;
    let t = t * t * (3.0 - 2.0 * t);
    theme::mix(palette[i], palette[(i + 1) % palette.len()], t)
}

impl<M> canvas::Program<M> for Swirl {
    type State = State;

    fn update(&self, state: &mut State, event: &canvas::Event, bounds: Rectangle, cursor: mouse::Cursor) -> Option<canvas::Action<M>> {
        track(state, event, bounds, cursor)
    }

    fn draw(&self, state: &State, renderer: &Renderer, _theme: &Theme, bounds: Rectangle, cursor: mouse::Cursor) -> Vec<Geometry> {
        let hot = self.open || cursor.is_over(bounds);
        let pressed = state.pressed;
        vec![cached(state, renderer, bounds.size(), bits(&[hot, pressed]), |f| swirl(f, bounds.size(), hot, pressed))]
    }
}

fn swirl(f: &mut Frame, size: Size, hot: bool, pressed: bool) {
    let c = Point::new(size.width / 2.0, size.height / 2.0);
    let r = size.width.min(size.height) / 2.0 - 1.0;
    // On the paper, a soft shadow under the sweet.
    for (k, a) in [44u8, 22, 10].into_iter().enumerate() {
        let k = k as f32;
        f.fill(&Path::circle(c + Vector::new(0.0, 0.7 + 0.3 * k), r + 0.1 + 0.4 * k), theme::shade(a));
    }
    // The palette for this look: brighter when hot, darker pressed; never too light for white.
    let palette = SWIRL.map(|s| {
        let s = if pressed {
            theme::mix(s, Color::BLACK, 0.14)
        } else if hot {
            theme::mix(s, Color::WHITE, 0.10)
        } else {
            s
        };
        legible(s, Color::WHITE, 3.1)
    });
    // Rings from the rim in, each a wheel of the colours turned a little further: a twirl.
    let turn = if hot { 0.7 } else { 0.0 };
    let (rings, n) = (20, 60);
    let step = TAU / n as f32;
    for k in 0..rings {
        let t = k as f32 / rings as f32;
        let rk = r * (1.0 - 0.94 * t);
        let twist = 4.4 * t + turn;
        for i in 0..n {
            let a = i as f32 * step;
            f.fill(&wedge(c, rk, a, a + step * 1.7), swirl_at(&palette, a + step / 2.0 + twist));
        }
    }
    // A glossy cap: light over the top, gone by the middle.
    let gloss = Path::new(|b| {
        b.ellipse(canvas::path::arc::Elliptical {
            center: c + Vector::new(0.0, -r * 0.42),
            radii: Vector::new(r * 0.74, r * 0.48),
            rotation: Radians(0.0),
            start_angle: Radians(0.0),
            end_angle: Radians(TAU),
        });
    });
    let shine = if pressed { 0.16 } else { 0.36 };
    f.fill(&gloss, Linear::new(c + Vector::new(0.0, -r), c + Vector::new(0.0, 0.0)).add_stop(0.0, white(shine)).add_stop(1.0, white(0.0)));
    // The rim: a hairline in the mode's ink, so the sweet sits on either paper.
    f.stroke(&Path::circle(c, r), line(1.0, theme::ink(60)));
    // The "+": white, with a soft shadow under it.
    let arm = r * 0.44;
    let plus = Path::new(|b| {
        b.move_to(c + Vector::new(-arm, 0.0));
        b.line_to(c + Vector::new(arm, 0.0));
        b.move_to(c + Vector::new(0.0, -arm));
        b.line_to(c + Vector::new(0.0, arm));
    });
    let w = (r * 0.19).max(2.2);
    f.with_save(|f| {
        f.translate(Vector::new(0.0, 0.7));
        f.stroke(&plus, line(w + 1.4, black(0.32)));
    });
    f.stroke(&plus, line(w, Color::WHITE));
}

// ---- matrix: jack plugs ---------------------------------------------------------------------

struct Patch {
    open: bool,
    cables: usize,
    /// The ring's diameter (the button's), centred in the canvas.
    d: f32,
}

impl Patch {
    fn hit(&self, bounds: Rectangle) -> Rectangle {
        let c = bounds.center();
        Rectangle::new(Point::new(c.x - self.d / 2.0, c.y - self.d / 2.0), Size::new(self.d, self.d))
    }
}

impl<M> canvas::Program<M> for Patch {
    type State = State;

    fn update(&self, state: &mut State, event: &canvas::Event, bounds: Rectangle, cursor: mouse::Cursor) -> Option<canvas::Action<M>> {
        track(state, event, self.hit(bounds), cursor)
    }

    fn draw(&self, state: &State, renderer: &Renderer, _theme: &Theme, bounds: Rectangle, cursor: mouse::Cursor) -> Vec<Geometry> {
        let hot = cursor.is_over(self.hit(bounds));
        let pressed = state.pressed;
        let flags = bits(&[self.open, hot, pressed]) | (self.cables as u64) << 4;
        vec![cached(state, renderer, bounds.size(), flags, |f| patch(f, bounds.size(), self.d, self.open, hot, pressed, self.cables))]
    }
}

/// A dangling cable, relative to the ring's centre, for a ring `d` across: where it leaves the
/// ring (inside it, so the ring passes over it), its curve's two handles, where its plug hangs,
/// and the plug's direction (radians, 0 to the right, a quarter turn straight down).
#[derive(Clone, Copy, Debug)]
pub struct Dangle {
    pub from: Vector,
    pub c1: Vector,
    pub c2: Vector,
    pub to: Vector,
    pub dir: f32,
}

/// A plug's length at scale 1 (back of the strain relief to the tip).
const PLUG_LEN: f32 = 11.4;
const DANGLE_SCALE: f32 = 0.7;

/// The `k`th dangling cable (the first ones lower down, later ones out to the sides): where it
/// leaves the ring (degrees, a quarter turn straight down), how far its plug hangs from there
/// (x, y, for a ring 30 across) and the plug's lean (degrees).
const SLOTS: [(f32, f32, f32, f32); MAX_CABLES] = [
    (116.0, -3.5, 6.0, 101.0),
    (64.0, 3.0, 5.0, 80.0),
    (146.0, -5.0, 7.5, 110.0),
    (34.0, 5.0, 7.0, 72.0),
    (90.0, 0.4, 3.4, 92.0),
    (6.0, 4.0, 4.5, 58.0),
];

/// The colours of the dangling cables (instrument colours, read for the mode's paper).
const CABLE_COLOURS: [usize; MAX_CABLES] = [0, 2, 1, 4, 3, 8];

pub fn dangle(k: usize, d: f32) -> Dangle {
    let s = d / 30.0;
    let (at, dx, dy, lean) = SLOTS[k % MAX_CABLES];
    let a = at.to_radians();
    let radial = Vector::new(a.cos(), a.sin());
    let from = radial * (d / 2.0 - 2.5);
    let to = from + Vector::new(dx, dy) * s;
    let dir = lean.to_radians();
    let axis = Vector::new(dir.cos(), dir.sin());
    Dangle { from, c1: from + radial * (3.5 * s), c2: to - axis * (3.0 * s), to, dir }
}

fn patch(f: &mut Frame, size: Size, d: f32, open: bool, hot: bool, pressed: bool, cables: usize) {
    let c = Point::new(size.width / 2.0, size.height / 2.0 + if pressed { 0.5 } else { 0.0 });
    let r = d / 2.0 - 0.75;
    let ink = if open || hot { theme::text() } else { theme::text_dim() };
    let ring = if open { theme::fade(theme::accent(), 0.9) } else { ink };
    if open || hot {
        f.fill(&Path::circle(c, r + 0.75), if pressed { theme::surface_2() } else { theme::surface() });
    }
    // The dangling cables, under the ring, their plugs after it.
    let hanging: Vec<(Dangle, Color)> =
        (0..cables).map(|k| (dangle(k, d), theme::track_ink(theme::instrument(CABLE_COLOURS[k % MAX_CABLES])))).collect();
    for (h, col) in &hanging {
        let path = Path::new(|b| {
            b.move_to(c + h.from);
            b.bezier_curve_to(c + h.c1, c + h.c2, c + h.to);
        });
        f.stroke(&path, line(1.8 * d / 30.0, *col));
    }
    f.stroke(&Path::circle(c, r), line(1.5, ring));
    let metal = theme::fade(ink, 0.8);
    for (h, col) in &hanging {
        plug(f, c + h.to, h.dir, DANGLE_SCALE * d / 30.0, *col, metal);
    }
    // The two main cables, in from the edges (faded in), to the plugs that face each other.
    let s = d / 30.0;
    let back = 12.6 * s;
    for side in [-1.0f32, 1.0] {
        let edge = Point::new(if side < 0.0 { 2.0 } else { size.width - 2.0 }, c.y + 0.5);
        let end = Point::new(c.x + side * back, c.y);
        let cable = Path::new(|b| {
            b.move_to(edge);
            b.bezier_curve_to(Point::new(edge.x - side * 3.5, edge.y + 2.6 * s), Point::new(end.x + side * 3.5, end.y), end);
        });
        let fade_to = Point::new(edge.x - side * 6.0, edge.y);
        f.stroke(
            &cable,
            Stroke {
                style: canvas::Style::Gradient(Linear::new(edge, fade_to).add_stop(0.0, theme::fade(ink, 0.0)).add_stop(1.0, ink).into()),
                width: 1.8 * s,
                line_cap: LineCap::Round,
                ..Stroke::default()
            },
        );
        plug(f, end, if side < 0.0 { 0.0 } else { PI }, s, ink, metal);
    }
    // Open: a little spark where the tips meet.
    if open {
        let spark = theme::accent();
        for (dx, dy) in [(0.0, -1.0), (0.0, 1.0), (0.7, -0.7), (-0.7, 0.7), (0.7, 0.7), (-0.7, -0.7)] {
            let u = Vector::new(dx, dy);
            let p = Path::line(c + u * (2.2 * s), c + u * (4.4 * s));
            f.stroke(&p, line(0.9, spark));
        }
    }
}

/// A 3.5 mm patch plug from `back` (where its cable comes in) towards `dir`: strain relief,
/// grip with two ridges, the metal sleeve, a gap of insulator, the tip.
fn plug(f: &mut Frame, back: Point, dir: f32, scale: f32, body: Color, metal: Color) {
    f.with_save(|f| {
        f.translate(Vector::new(back.x, back.y));
        f.rotate(Radians(dir));
        f.scale(scale);
        let relief = Path::new(|b| {
            b.move_to(Point::new(0.0, -1.0));
            b.line_to(Point::new(2.6, -1.7));
            b.line_to(Point::new(2.6, 1.7));
            b.line_to(Point::new(0.0, 1.0));
            b.close();
        });
        f.fill(&relief, body);
        f.fill(&Path::rounded_rectangle(Point::new(2.2, -2.5), Size::new(5.2, 5.0), 1.4.into()), body);
        for x in [4.1, 5.5] {
            f.stroke(
                &Path::line(Point::new(x, -2.5), Point::new(x, 2.5)),
                Stroke::default().with_width(0.6).with_color(theme::fade(theme::background(), 0.55)),
            );
        }
        f.fill(&Path::rectangle(Point::new(7.4, -1.2), Size::new(2.3, 2.4)), metal);
        let tip = Path::new(|b| {
            b.move_to(Point::new(10.2, -0.95));
            b.line_to(Point::new(10.7, -0.95));
            b.quadratic_curve_to(Point::new(PLUG_LEN, -0.95), Point::new(PLUG_LEN, 0.0));
            b.quadratic_curve_to(Point::new(PLUG_LEN, 0.95), Point::new(10.7, 0.95));
            b.line_to(Point::new(10.2, 0.95));
            b.close();
        });
        f.fill(&tip, metal);
    });
}

#[cfg(test)]
mod tests {
    use super::{DANGLE_SCALE, MAX_CABLES, PLUG_LEN, cables, dangle};

    /// The dangling plugs' length, for a ring `d` across.
    fn dangle_plug_len(d: f32) -> f32 {
        PLUG_LEN * DANGLE_SCALE * d / 30.0
    }

    #[test]
    fn cables_follow_the_connections_up_to_a_cap() {
        let mut last = 0;
        for n in 0..40 {
            let k = cables(n);
            assert!(k >= last && k <= n && k <= MAX_CABLES, "{n}: {k}");
            last = k;
        }
        assert_eq!(cables(0), 0, "no connections: the clean icon");
        assert!(cables(3) > cables(1));
    }

    #[test]
    fn dangling_plugs_stay_below_the_ring_and_inside_the_toolbar() {
        use crate::ui::theme;
        use crate::ui::toolbar::{CENTRE_COMPACT, CENTRE_FULL};
        for c in [CENTRE_FULL, CENTRE_COMPACT] {
            let reach = dangle_plug_len(c.round);
            for k in 0..MAX_CABLES {
                let h = dangle(k, c.round);
                let tip = h.to + iced::Vector::new(h.dir.cos(), h.dir.sin()) * reach;
                for p in [h.to, tip] {
                    assert!(p.y > 0.0, "cable {k} hangs down");
                    assert!(p.y + 1.5 < theme::TOOLBAR_H / 2.0, "cable {k} inside the toolbar: {p:?}");
                    assert!(p.x.abs() + 1.5 < c.matrix_w() / 2.0, "cable {k} inside its canvas: {p:?}");
                }
            }
        }
    }
}
