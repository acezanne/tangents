//! The wordmark's outer handle leads a change of screen and stays on as the way back.
//!
//! Opening a project (the editor comes in from the right) the wordmark's right outer handle
//! (the s's far curl) goes first: it eases out to the window's right edge, the word bending
//! after it as a drag would bend it ([`LEAD`], ease in and out, along a gentle arc up to the
//! top). Then, as the editor slides in, it rides the editor's top left corner across and comes
//! to rest there as a dot about the size of a window button ([`DOT_D`]), what is left of the
//! stretched tube running from it off the edge, toward the word now out of sight. The piano
//! room, coming in from the left, is the mirror: the left outer handle (the crossbar's hook),
//! the left edge, its top right corner.
//!
//! The dot is the way back to the welcome screen (it replaces the toolbar's squiggle; in the
//! room the corner's three buttons stand left of it). Going back plays it all in reverse: the
//! screen slides out carrying the dot to the edge, then the handle eases back to where it was
//! in the word (wherever it had been dragged). Every way back (escape, the menus) slides so.
//!
//! **Pure.** Where the handle is, and so the word's bend, is a function of the slide's progress
//! alone ([`handle_pos`], [`bend_for`]): a slide turned round part way stays whole. The dot at
//! rest is drawn by the same code as the lead's last frame, so nothing jumps when it lands.
//!
//! While a lead runs, the welcome screen's own line and handles are away (its glow stays) and
//! the screens' dots are hidden: one canvas over all the screens draws the line, the other
//! handles and the travelling one ([`LeadView`]). Nothing animates at rest.

use super::Message;
use crate::ui::controls::BEAD;
use crate::ui::theme::{self, fade};
use crate::ui::wordmark::{self, Bend, LEFT_HANDLE, RIGHT_HANDLE};
use iced::widget::canvas::{self, Action, Cache, Event, Frame, Geometry, Path};
use iced::{Color, Point, Rectangle, Renderer, Size, Theme, Vector, mouse};
use std::cell::Cell;
use std::time::Duration;

/// How long the handle takes from the word to the edge (and back).
pub const LEAD: Duration = Duration::from_millis(240);
/// The dot's diameter: about a window button's.
pub const DOT_D: f32 = 12.0;
/// The piano room's way-back dot's slot at the corner's right end, and the room it takes from
/// the corner's buttons (they stand left of it in the room).
pub const ROOM_DOT_D: f32 = 30.0;
pub const ROOM_DOT_SLOT: f32 = ROOM_DOT_D + theme::ITEM_GAP / 2.0;
/// How far in from the edge the handle waits for the screen that carries it.
const EDGE_IN: f32 = DOT_D / 2.0 + 6.0;

/// Which side a lead goes to: the right (the editor's: the right outer handle) or the left (the
/// piano room's: the left outer handle).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Side {
    Right,
    Left,
}

impl Side {
    /// The wordmark's handle that leads.
    pub fn handle(self) -> usize {
        match self {
            Side::Right => RIGHT_HANDLE,
            Side::Left => LEFT_HANDLE,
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

/// A lead's two ends in the window: its width, the handle where the word has it (the welcome
/// screen at rest), the dot where its screen has it (that screen at rest).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Ends {
    pub w: f32,
    pub from: Point,
    pub dot: Point,
}

/// Ease in and out (cubic).
pub fn ease_io(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    if t < 0.5 { 4.0 * t * t * t } else { 1.0 - (-2.0 * t + 2.0).powi(3) / 2.0 }
}

/// Where the edge is that the handle goes to (at its dot's height).
pub fn edge(side: Side, e: Ends) -> Point {
    match side {
        Side::Right => Point::new(e.w - EDGE_IN, e.dot.y),
        Side::Left => Point::new(EDGE_IN, e.dot.y),
    }
}

/// Where the handle is: `lead` 0 (in the word) … 1 (at the edge), and the incoming screen's
/// left edge at `screen_x` (0: at rest). Out to the edge along a gentle arc, waiting there
/// until its screen comes by, then riding it to the dot.
pub fn handle_pos(side: Side, e: Ends, lead: f32, screen_x: f32) -> Point {
    let to = edge(side, e);
    if lead < 1.0 {
        let k = ease_io(lead);
        let c = Point::new(e.from.x + (to.x - e.from.x) * 0.85, e.from.y + (to.y - e.from.y) * 0.2);
        let u = 1.0 - k;
        return Point::new(u * u * e.from.x + 2.0 * u * k * c.x + k * k * to.x, u * u * e.from.y + 2.0 * u * k * c.y + k * k * to.y);
    }
    let ride = screen_x + e.dot.x;
    let x = match side {
        Side::Right => ride.min(to.x),
        Side::Left => ride.max(to.x),
    };
    Point::new(x, e.dot.y)
}

/// The word's bend with the leading handle at `at` (the window), the word drawn at `mark` (the
/// welcome screen at rest) and its screen `welcome_x` along.
pub fn bend_for(pre: &Bend, i: usize, mark: Rectangle, welcome_x: f32, at: Point) -> Bend {
    let mut b = *pre;
    wordmark::bend_to(&mut b, i, wordmark::design_of(Rectangle { x: mark.x + welcome_x, ..mark }, at));
    b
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

/// The line with the leading handle at `at`, the other handles as beads (`others`), and the
/// handle as its dot (`m`, see [`draw_dot`]); `f` in window coordinates.
#[allow(clippy::too_many_arguments)]
fn draw_thread(f: &mut Frame, side: Side, pre: &Bend, mark: Rectangle, welcome_x: f32, phase: f32, at: Point, m: f32, others: bool, hot: bool) {
    let i = side.handle();
    let bend = bend_for(pre, i, mark, welcome_x, at);
    f.with_save(|f| {
        f.translate(Vector::new(mark.x + welcome_x, mark.y));
        wordmark::draw_tube(f, mark.size(), &bend, phase, 1.0);
        if others {
            wordmark::draw_beads(f, mark.size(), &bend, Some(i));
        }
    });
    draw_dot(f, at, m, wordmark::handle_ink(phase, i), hot);
}

/// A lead under way, as the canvas over the screens draws it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Under {
    pub side: Side,
    /// 0 … 1, see [`handle_pos`].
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
    /// Where the handle is now, the ends as the screens were laid out.
    pub fn ends(&self, side: Side) -> Ends {
        let mark = mark_or_guess(self.mark.get(), self.window);
        Ends {
            w: self.window.width,
            from: wordmark::window_of(mark, wordmark::handle_at(&self.pre, side.handle())),
            dot: self.dots.of(side, self.window.width),
        }
    }
}

impl<M> canvas::Program<M> for LeadView<'_> {
    type State = ();

    fn draw(&self, _state: &(), renderer: &Renderer, _theme: &Theme, bounds: Rectangle, _cursor: mouse::Cursor) -> Vec<Geometry> {
        let Some(u) = self.under else { return Vec::new() };
        let mut f = Frame::new(renderer, bounds.size());
        f.translate(Vector::new(-bounds.x, -bounds.y));
        let e = self.ends(u.side);
        let at = handle_pos(u.side, e, u.lead, u.screen_x);
        let mark = mark_or_guess(self.mark.get(), self.window);
        draw_thread(&mut f, u.side, &self.pre, mark, u.welcome_x, self.phase, at, ease_io(u.lead), true, false);
        vec![f.into_geometry()]
    }
}

/// The way back: the dot at its screen's top corner, the tube running from it off the edge.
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
            draw_thread(f, self.side, &self.pre, mark, self.side.welcome_x(self.window.width), self.phase, at, 1.0, false, state.hot);
        })]
    }

    fn mouse_interaction(&self, _state: &DotState, bounds: Rectangle, cursor: mouse::Cursor) -> mouse::Interaction {
        if !self.hidden && cursor.is_over(bounds) { mouse::Interaction::Pointer } else { mouse::Interaction::default() }
    }
}

/// The dot as an element filling its slot, with its tip.
pub fn home_dot(dot: HomeDot<'_, Message>) -> iced::Element<'_, Message> {
    let tip = iced::widget::container(iced::widget::text("back to welcome").size(theme::CAPTION)).padding([4, 8]).style(theme::popover);
    iced::widget::tooltip(iced::widget::canvas(dot).width(iced::Length::Fill).height(iced::Length::Fill), tip, iced::widget::tooltip::Position::Bottom)
        .gap(4)
        .into()
}

#[cfg(test)]
mod tests;
