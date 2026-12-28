//! The toolbar's hero buttons, drawn on canvases: play as a flat disc of machined metal with a
//! sharp cut edge, the add "+" on a candy swirl, and the modulation matrix as a ring of small
//! jacks, a slack patch cord between two of them for each connection (up to [`MAX_CABLES`]); and
//! the chord sheet beside it, a small grid of short lines in the note colours on the same ground.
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
use iced::widget::button;
use iced::{Color, Element, Point, Radians, Rectangle, Renderer, Size, Theme, Vector, mouse};
use std::cell::Cell;
use std::f32::consts::{PI, TAU};

/// The most connections the matrix button draws as cords (more would tangle it; past it a hub
/// where the cords meet stands for the rest).
pub const MAX_CABLES: usize = 6;

/// A button with nothing of its own drawn: the canvas in it (or over it) is the look.
fn bare(_: &Theme, _: button::Status) -> button::Style {
    button::Style::default()
}

/// The transport's play/pause, `d` square (the metal a little inside, its shadow around it).
pub fn play<'a, M: Clone + 'a>(playing: bool, d: f32, press: M) -> Element<'a, M> {
    button(canvas::Canvas::new(Metal { playing }).width(d).height(d)).width(d).height(d).padding(0).style(bare).on_press(press).into()
}

/// The add "+", its button `d` across, the swirl as big as the matrix' ring in one ([`RING_R`]);
/// `open` while its menu is.
pub fn add<'a, M: Clone + 'a>(open: bool, d: f32, press: M) -> Element<'a, M> {
    button(canvas::Canvas::new(Swirl { open }).width(d).height(d)).width(d).height(d).padding(0).style(bare).on_press(press).into()
}

/// The matrix window's button, `d` round: its rows' cords on the ring of jacks; `open` while the
/// window is.
pub fn matrix<'a, M: Clone + 'a>(open: bool, cables: Vec<Cable>, d: f32, press: M) -> Element<'a, M> {
    button(canvas::Canvas::new(Jacks { open, cables }).width(d).height(d)).width(d).height(d).padding(0).style(bare).on_press(press).into()
}

/// The chord sheet window's button, `d` round: four chords of four notes as short lines in their
/// colours; `open` while the window is.
pub fn sheet<'a, M: Clone + 'a>(open: bool, d: f32, press: M) -> Element<'a, M> {
    button(canvas::Canvas::new(Lines { open, inks: chord_inks() }).width(d).height(d)).width(d).height(d).padding(0).style(bare).on_press(press).into()
}

/// The plugin wall's button, `d` round: a few tiles of different sizes packed together; `open`
/// while the wall is.
pub fn wall<'a, M: Clone + 'a>(open: bool, d: f32, press: M) -> Element<'a, M> {
    button(canvas::Canvas::new(Tiles { open }).width(d).height(d)).width(d).height(d).padding(0).style(bare).on_press(press).into()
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
    // The shadow it casts (on the paper; lost on the night, where the glow carries it).
    for (k, a) in [56u8, 34, 18, 8].into_iter().enumerate() {
        let k = k as f32;
        let drop = if pressed { 0.4 } else { 0.9 };
        f.fill(&Path::circle(c + Vector::new(0.0, drop + 0.35 * k), r + 0.1 + 0.45 * k), theme::shade(a));
    }
    // Playing: a soft halo of the accent round it (a haze, not a ring).
    if playing {
        for k in 0..4 {
            f.fill(&Path::circle(c, r + 0.4 + 0.5 * k as f32), theme::fade(theme::accent(), 0.11 * theme::glow()));
        }
    }
    // One flat disc of metal to its edge: a conic sheen (bright to the top left and bottom
    // right, darker bands between), from thin overlapping wedges.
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
        let mut b = 0.60 + 0.28 * v + 0.10 * v.max(0.0).powi(6) - 0.04 * mid.sin();
        if hot {
            b += 0.05;
        }
        if pressed {
            b -= 0.08;
        }
        f.fill(&wedge(c, r, a, a + step * 1.7), steel(b));
    }
    // Concentric brushing: hairline rings, a little lighter or darker by turns.
    let mut i = 0u32;
    let mut rr = 0.9;
    while rr < r - 0.4 {
        let a = 0.008 + 0.025 * grain(i);
        let ink = if i.is_multiple_of(2) { white(a * 1.2) } else { black(a) };
        f.stroke(&Path::circle(c, rr), Stroke::default().with_width(0.4).with_color(ink));
        rr += 0.55;
        i += 1;
    }
    // A soft bloom of light to the top left.
    for k in 0..5 {
        let k = k as f32;
        f.fill(&Path::circle(c + Vector::new(-r * 0.30, -r * 0.36), r * (0.56 - 0.1 * k)), white(0.03));
    }
    // The cut edge: a hairline catching the light at the top left and falling dark at the
    // bottom right, as a machined disc's sharp edge does (no rim, no bevel).
    let e = r * 0.72;
    let (lit, dark) = if pressed { (0.35, 0.55) } else { (0.9, 0.45) };
    f.stroke(
        &Path::circle(c, r - 0.3),
        Stroke {
            style: canvas::Style::Gradient(
                Linear::new(c + Vector::new(-e, -e), c + Vector::new(e, e))
                    .add_stop(0.0, white(lit))
                    .add_stop(0.5, white(0.12))
                    .add_stop(1.0, black(dark))
                    .into(),
            ),
            width: 0.7,
            ..Stroke::default()
        },
    );
    // The glyph, engraved: a lit lower edge, a shaded upper one; lit in the accent while playing.
    let at = c + Vector::new(0.0, if pressed { 0.5 } else { 0.0 });
    let g = r * 0.6;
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
    let r = size.width.min(size.height) * RING_R;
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
    let w = (r * 0.19).max(1.8);
    f.with_save(|f| {
        f.translate(Vector::new(0.0, 0.7));
        f.stroke(&plus, line(w + 1.4, black(0.32)));
    });
    f.stroke(&plus, line(w, Color::WHITE));
}

// ---- matrix: a ring of jacks ----------------------------------------------------------------

/// One matrix connection as the button draws it: its row's id (which dots it joins), its colour
/// (the matrix window's colour for the row) and whether it is on.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Cable {
    pub id: u64,
    pub color: Color,
    pub enabled: bool,
}

/// The dots round the ring (0 at the top, then clockwise).
pub const DOTS: usize = 8;

/// The dots the empty matrix's one dashed cable hangs between: left and right.
pub const EMPTY_PAIR: (usize, usize) = (6, 2);

/// The pairs of dots a cable may join: at least two apart round the ring, so each one sags
/// across it rather than hugging its edge (20 for 8 dots).
pub fn pairs() -> Vec<(usize, usize)> {
    let mut v = Vec::new();
    for a in 0..DOTS {
        for b in a + 2..DOTS {
            if b - a <= DOTS - 2 {
                v.push((a, b));
            }
        }
    }
    v
}

/// A fixed scramble of a row id (splitmix64): the same id, the same pair, every frame and run.
fn scramble(id: u64) -> u64 {
    let mut z = id.wrapping_add(0x9e37_79b9_7f4a_7c15);
    z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    z ^ (z >> 31)
}

/// The dots each of the first [`MAX_CABLES`] rows `ids` joins, in order: a pair picked from the
/// row's id, or the next one round the list when an earlier cord has it, or (while there are
/// such) has either of its dots, so no two cords lie on each other and they share jacks only
/// once the ring is full.
pub fn endpoints(ids: &[u64]) -> Vec<(usize, usize)> {
    let all = pairs();
    let mut taken = vec![false; all.len()];
    let mut used = [false; DOTS];
    let mut out = Vec::new();
    for &id in ids.iter().take(MAX_CABLES) {
        let start = (scramble(id) % all.len() as u64) as usize;
        let order = || (0..all.len()).map(|i| (start + i) % all.len()).filter(|&k| !taken[k]);
        let k = order().find(|&k| !used[all[k].0] && !used[all[k].1]).or_else(|| order().next()).unwrap_or(start);
        taken[k] = true;
        used[all[k].0] = true;
        used[all[k].1] = true;
        out.push(all[k]);
    }
    out
}

/// Dot `i`'s place on a ring of radius `r` round `c`.
fn dot_at(c: Point, r: f32, i: usize) -> Point {
    let a = -PI / 2.0 + TAU * i as f32 / DOTS as f32;
    Point::new(c.x + r * a.cos(), c.y + r * a.sin())
}

/// A slack cable from `a` to `b` on a ring round `c`: a quadratic whose handle is drawn in
/// towards the centre and let down by a part of its length, as a patch cord hangs.
pub fn sag(c: Point, a: Point, b: Point) -> Point {
    let m = Point::new((a.x + b.x) / 2.0, (a.y + b.y) / 2.0);
    let len = a.distance(b);
    Point::new(m.x + (c.x - m.x) * 0.7, m.y + (c.y - m.y) * 0.7 + 0.28 * len)
}

/// How far the matrix' ring of jacks reaches from its button's middle (a part of the button's
/// size): the making group's three drawings are all this big.
const RING_R: f32 = RING + 1.55 / 30.0;
/// The jacks' own circle.
const RING: f32 = 0.34;

struct Jacks {
    open: bool,
    cables: Vec<Cable>,
}

impl Jacks {
    fn key(&self, hot: bool, pressed: bool) -> u64 {
        use std::hash::{Hash, Hasher};
        let mut h = std::collections::hash_map::DefaultHasher::new();
        (self.open, hot, pressed, theme::generation(), self.cables.len()).hash(&mut h);
        for c in self.cables.iter().take(MAX_CABLES) {
            (c.id, c.enabled, [c.color.r, c.color.g, c.color.b, c.color.a].map(f32::to_bits)).hash(&mut h);
        }
        h.finish()
    }
}

impl<M> canvas::Program<M> for Jacks {
    type State = State;

    fn update(&self, state: &mut State, event: &canvas::Event, bounds: Rectangle, cursor: mouse::Cursor) -> Option<canvas::Action<M>> {
        track(state, event, bounds, cursor)
    }

    fn draw(&self, state: &State, renderer: &Renderer, _theme: &Theme, bounds: Rectangle, cursor: mouse::Cursor) -> Vec<Geometry> {
        let hot = cursor.is_over(bounds);
        let pressed = state.pressed;
        let key = self.key(hot, pressed);
        if state.key.get() != Some(key) {
            state.cache.clear();
            state.key.set(Some(key));
        }
        vec![state.cache.draw(renderer, bounds.size(), |f| jacks(f, bounds.size(), self.open, hot, pressed, &self.cables))]
    }
}

/// Under the pointer or open: the round ground the other round buttons get; open, its ring.
fn ground(f: &mut Frame, c: Point, d: f32, open: bool, hot: bool, pressed: bool) {
    if open || hot {
        f.fill(&Path::circle(c, d / 2.0 - 0.5), if pressed { theme::surface_2() } else { theme::surface() });
    }
    if open {
        f.stroke(&Path::circle(c, d / 2.0 - 1.0), line(1.0, theme::fade(theme::accent(), 0.55)));
    }
}

/// A window button's plain ink: dim, the text's when hot, the accent's when open.
fn plain_ink(open: bool, hot: bool) -> Color {
    if open {
        theme::accent()
    } else if hot {
        theme::text()
    } else {
        theme::text_dim()
    }
}

fn jacks(f: &mut Frame, size: Size, open: bool, hot: bool, pressed: bool, cables: &[Cable]) {
    let d = size.width.min(size.height);
    let c = Point::new(size.width / 2.0, size.height / 2.0 + if pressed { 0.4 } else { 0.0 });
    ground(f, c, d, open, hot, pressed);
    let r = d * RING;
    let s = d / 30.0;
    let ends = endpoints(&cables.iter().map(|k| k.id).collect::<Vec<_>>());
    // The dots' inks: plain ones dim (the text's when hot, the accent's when open), a patched
    // one in its cable's colour.
    let plain = plain_ink(open, hot);
    let mut inks: [Option<Color>; DOTS] = [None; DOTS];
    let cord = |f: &mut Frame, (a, b): (usize, usize), stroke: Stroke<'_>| {
        let (pa, pb) = (dot_at(c, r, a), dot_at(c, r, b));
        let h = sag(c, pa, pb);
        f.stroke(
            &Path::new(|p| {
                p.move_to(pa);
                p.quadratic_curve_to(h, pb);
            }),
            stroke,
        );
    };
    if cables.is_empty() {
        // Nothing patched: one faint dashed cord, waiting.
        let dash = [2.0 * s, 2.2 * s];
        let stroke = Stroke { line_dash: canvas::LineDash { segments: &dash, offset: 0 }, ..line(1.0, theme::fade(plain, 0.55)) };
        cord(f, EMPTY_PAIR, stroke);
    }
    for (k, ends) in cables.iter().zip(&ends) {
        if k.enabled {
            cord(f, *ends, line(1.25 * s.max(0.85), k.color));
        } else {
            // Bypassed: its cord dashed and quieter.
            let dash = [1.6 * s, 1.8 * s];
            cord(f, *ends, Stroke { line_dash: canvas::LineDash { segments: &dash, offset: 0 }, ..line(1.1, theme::fade(k.color, 0.55)) });
        }
        inks[ends.0] = Some(if k.enabled { k.color } else { theme::fade(k.color, 0.7) });
        inks[ends.1] = inks[ends.0];
    }
    for (i, ink) in inks.iter().enumerate() {
        let p = dot_at(c, r, i);
        match ink {
            Some(col) => f.fill(&Path::circle(p, 1.55 * s), *col),
            None => f.fill(&Path::circle(p, 1.25 * s), plain),
        }
    }
    // More rows than cords: a small hub where the cords meet stands for the rest.
    if cables.len() > MAX_CABLES {
        let hub = c + Vector::new(0.0, 0.3 * r);
        f.fill(&Path::circle(hub, 1.6 * s), theme::background());
        f.stroke(&Path::circle(hub, 1.6 * s), line(1.0, theme::text()));
    }
}

// ---- chord sheet: chords as lines -----------------------------------------------------------

/// The roots of the four columns, by fifths, and a chord's notes up a column: a major seventh.
const ROOTS: [u8; 4] = [0, 7, 2, 9];
const NOTES: [u8; 4] = [0, 4, 7, 11];

/// The pitch class of the line in column `x`, `y` rows down: a chord a column, its root lowest.
fn line_pc(x: usize, y: usize) -> u8 {
    (ROOTS[x % 4] + NOTES[3 - y % 4]) % 12
}

/// The sixteen lines' colours, row by row, in the note colours in force.
fn chord_inks() -> [Color; 16] {
    let table = crate::ui::note_colour::table();
    std::array::from_fn(|i| table[usize::from(line_pc(i % 4, i / 4))])
}

struct Lines {
    open: bool,
    inks: [Color; 16],
}

impl<M> canvas::Program<M> for Lines {
    type State = State;

    fn update(&self, state: &mut State, event: &canvas::Event, bounds: Rectangle, cursor: mouse::Cursor) -> Option<canvas::Action<M>> {
        track(state, event, bounds, cursor)
    }

    fn draw(&self, state: &State, renderer: &Renderer, _theme: &Theme, bounds: Rectangle, cursor: mouse::Cursor) -> Vec<Geometry> {
        // (Another scheme of note colours moves the theme's generation on, see `cached`.)
        let (open, hot, pressed) = (self.open, cursor.is_over(bounds), state.pressed);
        vec![cached(state, renderer, bounds.size(), bits(&[open, hot, pressed]), |f| lines(f, bounds.size(), &self.inks, open, hot, pressed))]
    }
}

/// Four by four short lines, gaps between them, as wide and high as the matrix' ring.
fn lines(f: &mut Frame, size: Size, inks: &[Color; 16], open: bool, hot: bool, pressed: bool) {
    let d = size.width.min(size.height);
    let c = Point::new(size.width / 2.0, size.height / 2.0 + if pressed { 0.4 } else { 0.0 });
    ground(f, c, d, open, hot, pressed);
    let side = 2.0 * d * RING_R * 0.92;
    let gap = side * 0.08;
    let (w, h) = ((side - 3.0 * gap) / 4.0, side * 0.085);
    let down = (side - h) / 3.0;
    for (i, ink) in inks.iter().enumerate() {
        let (x, y) = ((i % 4) as f32, (i / 4) as f32);
        let at = Point::new(c.x - side / 2.0 + x * (w + gap), c.y - side / 2.0 + y * down);
        f.fill(&Path::rounded_rectangle(at, Size::new(w, h), (h / 2.0).into()), *ink);
    }
}

// ---- the plugin wall: tiles -------------------------------------------------------------------

struct Tiles {
    open: bool,
}

impl<M> canvas::Program<M> for Tiles {
    type State = State;

    fn update(&self, state: &mut State, event: &canvas::Event, bounds: Rectangle, cursor: mouse::Cursor) -> Option<canvas::Action<M>> {
        track(state, event, bounds, cursor)
    }

    fn draw(&self, state: &State, renderer: &Renderer, _theme: &Theme, bounds: Rectangle, cursor: mouse::Cursor) -> Vec<Geometry> {
        let (open, hot, pressed) = (self.open, cursor.is_over(bounds), state.pressed);
        vec![cached(state, renderer, bounds.size(), bits(&[open, hot, pressed]), |f| tiles(f, bounds.size(), open, hot, pressed))]
    }
}

/// Two columns of two tiles, split at different heights, as wide and high as the chord sheet's
/// lines.
fn tiles(f: &mut Frame, size: Size, open: bool, hot: bool, pressed: bool) {
    let d = size.width.min(size.height);
    let c = Point::new(size.width / 2.0, size.height / 2.0 + if pressed { 0.4 } else { 0.0 });
    ground(f, c, d, open, hot, pressed);
    let side = 2.0 * d * RING_R * 0.82;
    let gap = side * 0.12;
    let ink = plain_ink(open, hot);
    let (left, top) = (c.x - side / 2.0, c.y - side / 2.0);
    let (w0, w1) = (side * 0.56 - gap / 2.0, side * 0.44 - gap / 2.0);
    // (x, y, w, h) in the square of `side`.
    let boxes = [
        (0.0, 0.0, w0, side * 0.62 - gap / 2.0),
        (0.0, side * 0.62 + gap / 2.0, w0, side * 0.38 - gap / 2.0),
        (w0 + gap, 0.0, w1, side * 0.36 - gap / 2.0),
        (w0 + gap, side * 0.36 + gap / 2.0, w1, side * 0.64 - gap / 2.0),
    ];
    for (x, y, w, h) in boxes {
        f.stroke(&Path::rounded_rectangle(Point::new(left + x, top + y), Size::new(w, h), (d / 30.0).into()), line(1.0, ink));
    }
}

#[cfg(test)]
mod tests {
    use super::{DOTS, EMPTY_PAIR, MAX_CABLES, endpoints, line_pc, pairs};

    /// How many cords `connections` matrix rows show.
    fn cables(connections: usize) -> usize {
        endpoints(&(0..connections as u64).collect::<Vec<_>>()).len()
    }

    #[test]
    fn the_chord_sheets_lines_are_many_notes_and_no_two_neighbours_alike() {
        let all: std::collections::BTreeSet<u8> = (0..16).map(|i| line_pc(i % 4, i / 4)).collect();
        assert!(all.len() >= 9, "{all:?}");
        for (x, y) in (0..4).flat_map(|x| (0..4).map(move |y| (x, y))) {
            assert!((x == 3 || line_pc(x, y) != line_pc(x + 1, y)) && (y == 3 || line_pc(x, y) != line_pc(x, y + 1)), "{x} {y}");
        }
    }

    #[test]
    fn cables_follow_the_connections_up_to_a_cap() {
        let mut last = 0;
        for n in 0..40 {
            let k = cables(n);
            assert!(k >= last && k <= n && k <= MAX_CABLES, "{n}: {k}");
            last = k;
        }
        assert_eq!(cables(0), 0, "no connections: the one dashed cord");
        assert!(cables(3) > cables(1));
        let ids: Vec<u64> = (1..=30).collect();
        assert_eq!(endpoints(&ids).len(), MAX_CABLES, "no more cords than the cap");
    }

    #[test]
    fn a_cords_dots_come_from_its_row_and_differ() {
        assert_eq!(pairs().len(), 20);
        let ids = [7_u64, 3, 1_000_001, 42, 9, 12, 99, 5];
        let first = endpoints(&ids);
        // The same rows, the same dots: every frame and every run (nothing random, no clock).
        assert_eq!(first, endpoints(&ids));
        for (a, b) in &first {
            assert!(a < b && *b < DOTS, "two distinct dots on the ring: {a} {b}");
            assert!(b - a >= 2 && b - a <= DOTS - 2, "never two neighbours: {a} {b}");
        }
        // No two cords on the same pair of dots.
        let mut seen = first.clone();
        seen.sort_unstable();
        seen.dedup();
        assert_eq!(seen.len(), first.len());
        // The first three share no jack (always possible on eight dots).
        let mut jacks: Vec<usize> = first[..3].iter().flat_map(|&(a, b)| [a, b]).collect();
        jacks.sort_unstable();
        jacks.dedup();
        assert_eq!(jacks.len(), 6);
        // A row keeps its cord when rows are added after it.
        assert_eq!(endpoints(&ids[..3]), first[..3].to_vec());
        // The empty cord joins two distinct dots too.
        assert_ne!(EMPTY_PAIR.0, EMPTY_PAIR.1);
    }
}
