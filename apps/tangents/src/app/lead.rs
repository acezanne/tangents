//! The wordmark's outer end leads a change of screen and stays on as the way back.
//!
//! Opening a project (the editor comes in from the right) the s's tail (the free end of its
//! inner curl, [`TAIL_HANDLE`]) goes first: the stroke grows on from it ([`LEAD`], eased in
//! and out), a new length of the same tube (its width, glow and gradient carried on past the
//! end) leaving the end along its own direction and sweeping up to the window's right edge at
//! the top ([`sweep`]: a short arc carrying the curl on where the end points away, then a cubic
//! Hermite from there and its tangent to the edge, arriving level).
//! The word keeps its shape: only the last stretch of the s flexes a little toward the pull and
//! settles with a slight follow-through ([`flex_at`], at most [`FLEX`] design units, fading
//! within [`FLEX_REACH`] along the stroke). Then, as the editor slides in, the tip rides the
//! editor's top left corner across and comes to rest there as a dot about the size of a window
//! button ([`DOT_D`]), one line trailing from it off the edge, toward the word now out of
//! sight. The piano room, coming in from the left, is the mirror: the crossbar's hook (the
//! first stroke's free end, [`LEFT_HANDLE`]), the left edge, its top right corner.
//!
//! The dot is the way back to the welcome screen (it replaces the toolbar's squiggle; in the
//! room the corner's three buttons stand left of it). Going back plays it all in reverse: the
//! screen slides out carrying the dot to the edge, then the line draws back into the end it
//! grew from (wherever that end had been dragged). Every way back (escape, the menus) slides so.
//!
//! **Pure.** The line, its tip and the flex are a function of the slide's progress alone
//! ([`thread`]): a slide turned round part way stays whole. The dot at rest is drawn by the
//! same code as the lead's last frame, so nothing jumps when it lands.
//!
//! While a lead runs, the welcome screen's own line and handles are away (its glow stays) and
//! the screens' dots are hidden: one canvas over all the screens draws the line, the other
//! handles and the travelling one ([`LeadView`]). Nothing animates at rest.

use super::Message;
use crate::ui::controls::BEAD;
use crate::ui::theme::{self, fade};
use crate::ui::wordmark::{self, Bend, LEFT_HANDLE, Pt, TAIL_HANDLE};
use iced::widget::canvas::{self, Action, Cache, Event, Frame, Geometry, Path};
use iced::{Color, Point, Rectangle, Renderer, Size, Theme, Vector, mouse};
use std::cell::Cell;
use std::time::Duration;

/// How long the line takes to grow from the word to the edge (and back), at the designed pace.
pub const LEAD: Duration = Duration::from_millis(240);
/// The dot's diameter: about a window button's.
pub const DOT_D: f32 = 12.0;
/// The piano room's way-back dot's slot at the corner's right end, and the room it takes from
/// the corner's buttons (they stand left of it in the room).
pub const ROOM_DOT_D: f32 = 30.0;
pub const ROOM_DOT_SLOT: f32 = ROOM_DOT_D + theme::ITEM_GAP / 2.0;
/// How far in from the edge the tip waits for the screen that carries it.
const EDGE_IN: f32 = DOT_D / 2.0 + 6.0;
/// The flex's most (design units: about 4.5 % of the s's height), and how far along the stroke
/// from its end it fades (to a third).
pub const FLEX: f32 = 8.0;
pub const FLEX_REACH: f32 = 36.0;
/// The grown line's points.
const SAMPLES: usize = 96;
/// The sweep's tangents, of its chord: leaving the turn, and arriving at the tip (level).
const LEAVE: f32 = 0.6;
const ARRIVE: f32 = 0.75;

/// Which side a lead goes to: the right (the editor's: the s's tail) or the left (the piano
/// room's: the crossbar's hook).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Side {
    Right,
    Left,
}

impl Side {
    /// The wordmark's handle that leads: a stroke's free end.
    pub fn handle(self) -> usize {
        match self {
            Side::Right => TAIL_HANDLE,
            Side::Left => LEFT_HANDLE,
        }
    }

    /// The stroke that grows, and whether from its last point (else its first).
    fn stroke(self) -> (usize, bool) {
        match self {
            Side::Right => (2, true),
            Side::Left => (0, false),
        }
    }

    /// Which way the line arrives at its tip: toward its edge.
    fn arrive(self) -> Vector {
        match self {
            Side::Right => Vector::new(1.0, 0.0),
            Side::Left => Vector::new(-1.0, 0.0),
        }
    }

    /// Where the welcome screen is, seen from the screen at rest (its left edge): the editor's
    /// to its left, the room's to its right.
    pub fn welcome_x(self, w: f32) -> f32 {
        match self {
            Side::Right => -w,
            Side::Left => w,
        }
    }
}

/// What a lead is drawn from: its side, the word's bend (the user's) and its canvas (the
/// welcome screen at rest), the window's width, and the dot where its screen has it (that
/// screen at rest).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Scene {
    pub side: Side,
    pub pre: Bend,
    pub mark: Rectangle,
    pub w: f32,
    pub dot: Point,
}

/// Where the edge is that the line grows to (at its dot's height).
pub fn edge(sc: &Scene) -> Point {
    match sc.side {
        Side::Right => Point::new(sc.w - EDGE_IN, sc.dot.y),
        Side::Left => Point::new(EDGE_IN, sc.dot.y),
    }
}

/// Where the tip is once the line has reached the edge: waiting there until its screen
/// (its left edge at `screen_x`, 0 at rest) comes by, then riding it to the dot.
pub fn ride(sc: &Scene, screen_x: f32) -> Point {
    let to = edge(sc);
    let x = screen_x + sc.dot.x;
    let x = match sc.side {
        Side::Right => x.min(to.x),
        Side::Left => x.max(to.x),
    };
    Point::new(x, sc.dot.y)
}

/// The flex's strength at the lead's (eased) `k`: it builds as the line pulls, eases off as it
/// reaches the edge with a slight follow-through the other way, and is gone at both ends
/// (-1 … 1 of [`FLEX`]).
pub fn flex_at(k: f32) -> f32 {
    let k = k.clamp(0.0, 1.0);
    let g = (1.6 * std::f32::consts::PI * k).sin() * (-2.2 * k).exp() * (1.0 - k.powi(4));
    (g / 0.58).clamp(-1.0, 1.0)
}

/// A cubic Hermite from `a` (tangent `ta`) to `b` (tangent `tb`), at `t`.
fn hermite(a: Point, ta: Vector, b: Point, tb: Vector, t: f32) -> Point {
    let (t2, t3) = (t * t, t * t * t);
    let (h00, h10, h01, h11) = (2.0 * t3 - 3.0 * t2 + 1.0, t3 - 2.0 * t2 + t, -2.0 * t3 + 3.0 * t2, t3 - t2);
    Point::new(h00 * a.x + h10 * ta.x + h01 * b.x + h11 * tb.x, h00 * a.y + h10 * ta.y + h01 * b.y + h11 * tb.y)
}

fn unit(v: Vector) -> Vector {
    let l = v.x.hypot(v.y);
    if l > 1e-6 { Vector::new(v.x / l, v.y / l) } else { Vector::new(1.0, 0.0) }
}

/// `v` turned by `a` (radians; positive: toward +y from +x).
fn rot(v: Vector, a: f32) -> Vector {
    let (s, c) = a.sin_cos();
    Vector::new(c * v.x - s * v.y, s * v.x + c * v.y)
}

/// The turn's radius (window points), and how near the target's direction the turn brings the
/// line before the sweep takes over.
const TURN_R: f32 = 36.0;
const AIM: f32 = std::f32::consts::FRAC_PI_4;

/// The line grown from `from` (leaving along `dir`, a unit) to `to`, arriving level toward
/// `side`'s edge, `from` first: where the end points away from the target, first a short arc
/// carrying the stroke on (a circle of [`TURN_R`], turning toward it until it is within
/// [`AIM`]), then a cubic Hermite from there, its tangent kept, to the target. Continuous in
/// the target: the arc's length is solved for, not stepped.
pub fn sweep(side: Side, from: Point, dir: Vector, to: Point) -> Vec<Point> {
    let v = to - from;
    let s = if dir.x * v.y - dir.y * v.x >= 0.0 { 1.0 } else { -1.0 };
    let r = TURN_R.min(from.distance(to) / 3.0).max(1.0);
    let c = from + Vector::new(-dir.y * s, dir.x * s) * r;
    let at = |th: f32| (c + rot(from - c, s * th), rot(dir, s * th));
    let off = |th: f32| {
        let (p, h) = at(th);
        let u = unit(to - p);
        (h.x * u.x + h.y * u.y).clamp(-1.0, 1.0).acos()
    };
    let th = if off(0.0) <= AIM {
        0.0
    } else if off(std::f32::consts::PI) > AIM {
        std::f32::consts::PI
    } else {
        let (mut lo, mut hi) = (0.0_f32, std::f32::consts::PI);
        for _ in 0..32 {
            let mid = (lo + hi) / 2.0;
            if off(mid) > AIM { lo = mid } else { hi = mid }
        }
        (lo + hi) / 2.0
    };
    let n = (th * r / 2.0).ceil() as usize;
    let mut out: Vec<Point> = (0..n).map(|i| at(th * i as f32 / n as f32).0).collect();
    let (p, h) = at(th);
    let l = p.distance(to).max(1.0);
    let (ta, tb) = (h * (LEAVE * l), side.arrive() * (ARRIVE * l));
    out.extend((0..=SAMPLES).map(|i| hermite(p, ta, to, tb, i as f32 / SAMPLES as f32)));
    out
}

/// The first `k` (0 … 1, of its length) of a line.
fn prefix(pts: &[Point], k: f32) -> Vec<Point> {
    let total: f32 = pts.windows(2).map(|w| w[0].distance(w[1])).sum();
    let mut left = total * k.clamp(0.0, 1.0);
    let mut out = vec![pts[0]];
    if left <= 0.0 {
        return out;
    }
    for w in pts.windows(2) {
        let d = w[0].distance(w[1]);
        if d >= left {
            let t = if d > 0.0 { left / d } else { 0.0 };
            out.push(Point::new(w[0].x + (w[1].x - w[0].x) * t, w[0].y + (w[1].y - w[0].y) * t));
            return out;
        }
        left -= d;
        out.push(w[1]);
    }
    out
}

/// A lead's drawing at one moment: the word (design units; the growing stroke flexed), the line
/// grown from its end (the window, the end first) and its tip (the handle's dot).
#[derive(Debug, Clone, PartialEq)]
pub struct Thread {
    pub word: Vec<Vec<Pt>>,
    pub grown: Vec<Point>,
    pub tip: Point,
}

/// The word's canvas with its screen `welcome_x` along.
fn shifted(mark: Rectangle, welcome_x: f32) -> Rectangle {
    Rectangle { x: mark.x + welcome_x, ..mark }
}

/// The lead at its (eased) `lead` 0 (in the word) … 1 (at the edge), the incoming screen's left
/// edge at `screen_x` (0: at rest) and the welcome screen's at `welcome_x`. Before the edge the
/// line grows along the sweep to it (the flex pulling the word's end a little); after, it runs
/// from the end, wherever the word has gone, to the tip riding its screen.
pub fn thread(sc: &Scene, lead: f32, screen_x: f32, welcome_x: f32) -> Thread {
    let mut word = wordmark::bent(&sc.pre);
    let (si, last) = sc.side.stroke();
    let mark = shifted(sc.mark, welcome_x);
    let to = edge(sc);
    let k = lead.clamp(0.0, 1.0);
    // The stroke from its growing end inward.
    let s = &mut word[si];
    if last {
        s.reverse();
    }
    let flex = FLEX * if k < 1.0 { flex_at(k) } else { 0.0 };
    if flex != 0.0 {
        let end = wordmark::window_of(mark, s[0]);
        let pull = unit(to - end);
        let mut along = 0.0;
        let rest = s.clone();
        for (j, p) in s.iter_mut().enumerate() {
            if j > 0 {
                along += ((rest[j].0 - rest[j - 1].0).powi(2) + (rest[j].1 - rest[j - 1].1).powi(2)).sqrt();
            }
            let w = flex * (-along / FLEX_REACH).exp();
            *p = (p.0 + pull.x * w, p.1 + pull.y * w);
        }
    }
    let from = wordmark::window_of(mark, s[0]);
    let dir = unit(from - wordmark::window_of(mark, s[1]));
    if last {
        s.reverse();
    }
    let grown = if k < 1.0 { prefix(&sweep(sc.side, from, dir, to), k) } else { sweep(sc.side, from, dir, ride(sc, screen_x)) };
    let tip = *grown.last().unwrap_or(&from);
    Thread { word, grown, tip }
}

/// Where the handle is (see [`thread`]).
#[cfg(test)]
pub fn handle_pos(sc: &Scene, lead: f32, screen_x: f32, welcome_x: f32) -> Point {
    thread(sc, lead, screen_x, welcome_x).tip
}

/// Where the word is drawn when the welcome screen has not been seen in a window this size: a
/// guess as its layout would put it (the top third, centred).
pub fn mark_guess(window: Size) -> Rectangle {
    let w = window.width.min(760.0);
    let h = ((window.height - 46.0) / 3.0 - theme::TITLEBAR_CLEAR - 24.0).max(60.0);
    Rectangle { x: (window.width - w) / 2.0, y: theme::TITLEBAR_CLEAR, width: w, height: h }
}

/// The word's canvas as last drawn, or the guess.
pub fn mark_or_guess(mark: Rectangle, window: Size) -> Rectangle {
    if mark.width > 1.0 && mark.height > 1.0 { mark } else { mark_guess(window) }
}

/// The handle's dot: `m` 0 (a bead, as the word's handles are at rest) … 1 (the dot, filled in
/// its ink and glowing); `hot`: under the pointer, brighter.
fn draw_dot(f: &mut Frame, at: Point, m: f32, c: Color, hot: bool) {
    let c = if theme::is_dark() { c } else { theme::deepen(c) };
    let r = BEAD / 2.0 + (DOT_D / 2.0 - BEAD / 2.0) * m;
    let glow = if hot { 1.8 } else { 1.0 };
    f.fill(&Path::circle(at, r + 6.0), fade(c, (0.08 * glow * m).min(1.0)));
    f.fill(&Path::circle(at, r + 2.5), fade(c, (0.22 * glow * m).min(1.0)));
    f.fill(&Path::circle(at, r), theme::mix(theme::background(), c, m));
    if m < 1.0 {
        let ring = iced::widget::canvas::Stroke { width: 1.0, ..Default::default() }.with_color(fade(theme::ink(150), 1.0 - m));
        f.stroke(&Path::circle(at, r - 0.5), ring);
    }
    if hot {
        f.fill(&Path::circle(at, r * 0.45), fade(Color::WHITE, 0.55));
    }
}

/// The word with its grown line (one tube: the line is the stroke carried on, its gradient
/// too), the other handles as beads (`others`), the tip as its dot (`m`, see [`draw_dot`]);
/// `f` in window coordinates.
#[allow(clippy::too_many_arguments)]
fn draw_thread(f: &mut Frame, sc: &Scene, th: &Thread, welcome_x: f32, phase: f32, m: f32, others: bool, hot: bool) {
    let mark = shifted(sc.mark, welcome_x);
    let (mut runs, total) = wordmark::runs(&th.word);
    let mut line = th.word.clone();
    let ext: Vec<Pt> = th.grown.iter().map(|p| wordmark::design_of(mark, *p)).collect();
    let len = wordmark::length(&ext);
    let (si, last) = sc.side.stroke();
    let tip_along = if last {
        line[si].extend(ext.into_iter().skip(1));
        runs[si] + wordmark::length(&line[si])
    } else {
        let mut s: Vec<Pt> = ext.into_iter().skip(1).rev().collect();
        s.extend(line[si].iter().copied());
        line[si] = s;
        runs[si] -= len;
        runs[si]
    };
    let i = sc.side.handle();
    f.with_save(|f| {
        f.translate(Vector::new(mark.x, mark.y));
        wordmark::draw_strokes(f, mark.size(), &line, &runs, total, phase, 1.0);
        if others {
            wordmark::draw_beads(f, mark.size(), &sc.pre, Some(i));
        }
    });
    draw_dot(f, th.tip, m, wordmark::ink_along(phase, tip_along, total), hot);
}

/// A lead under way, as the canvas over the screens draws it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Under {
    pub side: Side,
    /// 0 … 1, eased (see [`thread`]).
    pub lead: f32,
    /// The incoming (or outgoing) screen's left edge, and the welcome screen's.
    pub screen_x: f32,
    pub welcome_x: f32,
}

/// The canvas over the screens: the line and the handles while a lead runs; nothing otherwise.
pub struct LeadView<'a> {
    pub under: Option<Under>,
    pub pre: Bend,
    /// The word's canvas, the welcome screen at rest (see `gallery::mark`).
    pub mark: &'a Cell<Rectangle>,
    pub phase: f32,
    pub window: Size,
    /// The dots where their screens drew them (at rest): the editor's, the room's.
    pub dots: &'a Dots,
}

/// Where each screen's dot was last laid out (its centre in the window, the screen at rest).
#[derive(Default)]
pub struct Dots {
    pub editor: Cell<Option<Point>>,
    pub room: Cell<Option<Point>>,
}

impl Dots {
    /// The dot of `side`'s screen in a window `w` wide, or where it would be.
    pub fn of(&self, side: Side, w: f32) -> Point {
        match side {
            Side::Right => self.editor.get().unwrap_or(Point::new(34.0, 46.0)),
            Side::Left => self.room.get().unwrap_or(Point::new(w - 34.0, theme::TOOLBAR_TOP + theme::TOOLBAR_H / 2.0)),
        }
    }
}

impl LeadView<'_> {
    /// What `side`'s lead is drawn from, the screens as they were laid out.
    pub fn scene(&self, side: Side) -> Scene {
        Scene { side, pre: self.pre, mark: mark_or_guess(self.mark.get(), self.window), w: self.window.width, dot: self.dots.of(side, self.window.width) }
    }
}

impl<M> canvas::Program<M> for LeadView<'_> {
    type State = ();

    fn draw(&self, _state: &(), renderer: &Renderer, _theme: &Theme, bounds: Rectangle, _cursor: mouse::Cursor) -> Vec<Geometry> {
        let Some(u) = self.under else { return Vec::new() };
        let mut f = Frame::new(renderer, bounds.size());
        f.translate(Vector::new(-bounds.x, -bounds.y));
        let sc = self.scene(u.side);
        let th = thread(&sc, u.lead, u.screen_x, u.welcome_x);
        draw_thread(&mut f, &sc, &th, u.welcome_x, self.phase, u.lead, true, false);
        vec![f.into_geometry()]
    }
}

/// The way back: the dot at its screen's top corner, the one line running from it off the edge.
/// Its slot is the canvas; the dot sits at its centre and the line may reach anywhere in the
/// window. A press sends `on`; under the pointer it brightens and the pointer is a hand.
pub struct HomeDot<'a, M> {
    pub side: Side,
    pub pre: Bend,
    pub mark: Rectangle,
    pub phase: f32,
    pub window: Size,
    /// Drawn by the lead meanwhile (only laid out, its place noted).
    pub hidden: bool,
    pub seen: Option<&'a Cell<Option<Point>>>,
    pub on: M,
}

#[derive(Default)]
pub struct DotState {
    hot: bool,
    cache: Cache,
    key: Cell<Option<(Bend, [u32; 4], [u32; 4], u32, bool, u64)>>,
}

/// A rectangle's bits (for a cache's key).
fn bits(r: Rectangle) -> [u32; 4] {
    [r.x.to_bits(), r.y.to_bits(), r.width.to_bits(), r.height.to_bits()]
}

impl<M: Clone> canvas::Program<M> for HomeDot<'_, M> {
    type State = DotState;

    fn update(&self, state: &mut DotState, event: &Event, bounds: Rectangle, cursor: mouse::Cursor) -> Option<Action<M>> {
        if self.hidden {
            return None;
        }
        match event {
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)) if cursor.is_over(bounds) => Some(Action::publish(self.on.clone()).and_capture()),
            Event::Mouse(mouse::Event::CursorMoved { .. } | mouse::Event::CursorLeft) => {
                let hot = cursor.is_over(bounds);
                (hot != state.hot).then(|| {
                    state.hot = hot;
                    Action::request_redraw()
                })
            }
            _ => None,
        }
    }

    fn draw(&self, state: &DotState, renderer: &Renderer, _theme: &Theme, bounds: Rectangle, _cursor: mouse::Cursor) -> Vec<Geometry> {
        let at = bounds.center();
        if let Some(c) = self.seen {
            c.set(Some(at));
        }
        if self.hidden {
            return Vec::new();
        }
        let mark = mark_or_guess(self.mark, self.window);
        let window = Rectangle::new(Point::ORIGIN, self.window);
        let key = (self.pre, bits(mark), bits(bounds), self.phase.to_bits(), state.hot, theme::generation() ^ u64::from(self.window.width.to_bits()));
        if state.key.get() != Some(key) {
            state.cache.clear();
            state.key.set(Some(key));
        }
        let room =
            Rectangle { x: -bounds.x, y: -bounds.y, width: window.width.max(bounds.x + bounds.width), height: window.height.max(bounds.y + bounds.height) };
        vec![state.cache.draw_with_bounds(renderer, room, |f| {
            f.translate(Vector::new(-bounds.x, -bounds.y));
            let sc = Scene { side: self.side, pre: self.pre, mark, w: self.window.width, dot: at };
            let wx = self.side.welcome_x(self.window.width);
            // The lead's last frame: at the edge, its screen at rest.
            draw_thread(f, &sc, &thread(&sc, 1.0, 0.0, wx), wx, self.phase, 1.0, false, state.hot);
        })]
    }

    fn mouse_interaction(&self, _state: &DotState, bounds: Rectangle, cursor: mouse::Cursor) -> mouse::Interaction {
        if !self.hidden && cursor.is_over(bounds) { mouse::Interaction::Pointer } else { mouse::Interaction::default() }
    }
}

/// The dot as an element filling its slot, with its tip.
pub fn home_dot(dot: HomeDot<'_, Message>) -> iced::Element<'_, Message> {
    let tip = iced::widget::container(iced::widget::text(super::nav::HOME_TIP).size(theme::CAPTION)).padding([4, 8]).style(theme::popover);
    iced::widget::tooltip(iced::widget::canvas(dot).width(iced::Length::Fill).height(iced::Length::Fill), tip, iced::widget::tooltip::Position::Bottom)
        .gap(4)
        .into()
}

#[cfg(test)]
mod tests;
