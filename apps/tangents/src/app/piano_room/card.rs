//! The room panel's small drawings: the key as one octave (scale notes lit, the root ringed; a
//! click on a key makes it the root), the bar's beats as dots (the sounding one lit), the
//! pendulum (the metronome's switch), the roll mod's and the background's tiles, and the
//! panel's grips (its top bar to move it, its left and bottom edges and their corner to resize
//! it). Lines in the app's thin style, in the theme's inks.

use crate::ui::edge_handle::HandleInput;
use crate::ui::room3d::{Gradient, RollMod};
use crate::ui::theme::{self, fade};
use iced::widget::canvas::{self, Action, Event, Frame, Geometry, LineCap, Path, Stroke};
use iced::{Color, Element, Length, Point, Rectangle, Renderer, Size, Theme, Vector, mouse};
use std::time::{Duration, Instant};

fn hair(w: f32, c: Color) -> Stroke<'static> {
    Stroke { line_cap: LineCap::Round, ..Stroke::default().with_width(w).with_color(c) }
}

// ---- the key ---------------------------------------------------------------------------------

/// The octave's size.
pub const OCTAVE_W: f32 = 92.0;
pub const OCTAVE_H: f32 = 26.0;
/// The white keys' pitch classes, and where each black one stands (after which white key).
const WHITE: [u8; 7] = [0, 2, 4, 5, 7, 9, 11];
const BLACK: [(u8, usize); 5] = [(1, 0), (3, 1), (6, 3), (8, 4), (10, 5)];

pub struct Octave {
    pub root: u8,
    pub lit: [bool; 12],
}

impl Octave {
    /// Each pitch class's key: its rectangle, and whether it is black.
    fn keys() -> Vec<(u8, Rectangle, bool)> {
        let kw = OCTAVE_W / 7.0;
        let mut out: Vec<(u8, Rectangle, bool)> =
            WHITE.iter().enumerate().map(|(i, &pc)| (pc, Rectangle::new(Point::new(i as f32 * kw, 0.0), Size::new(kw, OCTAVE_H)), false)).collect();
        for (pc, after) in BLACK {
            let bw = kw * 0.62;
            out.push((pc, Rectangle::new(Point::new((after as f32 + 1.0) * kw - bw / 2.0, 0.0), Size::new(bw, OCTAVE_H * 0.58)), true));
        }
        out
    }

    /// The pitch class under `p` (black keys first: they lie on top).
    pub fn at(p: Point) -> Option<u8> {
        let keys = Octave::keys();
        keys.iter().rev().find(|k| k.1.contains(p)).map(|k| k.0)
    }
}

impl canvas::Program<u8> for Octave {
    type State = ();

    fn update(&self, _: &mut (), event: &Event, bounds: Rectangle, cursor: mouse::Cursor) -> Option<Action<u8>> {
        match event {
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)) => {
                let p = cursor.position_in(bounds)?;
                Octave::at(p).map(|pc| Action::publish(pc).and_capture())
            }
            _ => None,
        }
    }

    fn draw(&self, _: &(), renderer: &Renderer, _theme: &Theme, bounds: Rectangle, _cursor: mouse::Cursor) -> Vec<Geometry> {
        let mut f = Frame::new(renderer, bounds.size());
        let line = theme::line_strong();
        for (pc, r, black) in Octave::keys() {
            let rect = Path::rectangle(Point::new(r.x.round() + 0.5, r.y + 0.5), Size::new(r.width.round() - 1.0, r.height - 1.0));
            if black {
                f.fill(&rect, theme::over(theme::panel_fill(), theme::background()));
            }
            f.stroke(&rect, hair(1.0, line));
            let c = Point::new(r.x + r.width / 2.0, r.y + r.height - if black { 5.0 } else { 5.5 });
            if pc == self.root % 12 {
                f.stroke(&Path::circle(c, 3.6), hair(1.2, theme::text()));
            }
            if self.lit[usize::from(pc)] {
                f.fill(&Path::circle(c, 2.0), theme::accent());
            }
        }
        vec![f.into_geometry()]
    }

    fn mouse_interaction(&self, _: &(), bounds: Rectangle, cursor: mouse::Cursor) -> mouse::Interaction {
        if cursor.is_over(bounds) { mouse::Interaction::Pointer } else { mouse::Interaction::default() }
    }
}

// ---- the time --------------------------------------------------------------------------------

/// The bar's beats: `num` dots, the one sounding (1-based; 0: none) lit.
pub struct Beats {
    pub num: u8,
    pub now: u32,
}

pub const DOT_STEP: f32 = 8.0;

impl Beats {
    pub fn width(num: u8) -> f32 {
        f32::from(num.clamp(1, 12)) * DOT_STEP + 2.0
    }
}

impl canvas::Program<()> for Beats {
    type State = ();

    fn draw(&self, _: &(), renderer: &Renderer, _theme: &Theme, bounds: Rectangle, _cursor: mouse::Cursor) -> Vec<Geometry> {
        let mut f = Frame::new(renderer, bounds.size());
        let y = bounds.height / 2.0;
        for i in 0..u32::from(self.num.clamp(1, 12)) {
            let c = Point::new(1.0 + DOT_STEP / 2.0 + i as f32 * DOT_STEP, y);
            if i + 1 == self.now {
                f.fill(&Path::circle(c, 2.6), theme::accent());
            } else {
                f.stroke(&Path::circle(c, 2.2), hair(1.0, if i == 0 { theme::text_dim() } else { theme::text_faint() }));
            }
        }
        vec![f.into_geometry()]
    }
}

/// The metronome as its switch: a pyramid's outline, its arm (still while off, swinging with the
/// click while on: `swing`, −1 … 1).
pub struct Pendulum {
    pub on: bool,
    pub swing: f32,
}

pub const PENDULUM_W: f32 = 16.0;
pub const PENDULUM_H: f32 = 20.0;

impl canvas::Program<()> for Pendulum {
    type State = ();

    fn draw(&self, _: &(), renderer: &Renderer, _theme: &Theme, bounds: Rectangle, cursor: mouse::Cursor) -> Vec<Geometry> {
        let mut f = Frame::new(renderer, bounds.size());
        let (w, h) = (bounds.width, bounds.height);
        let ink = if self.on {
            theme::accent()
        } else if cursor.is_over(bounds) {
            theme::text()
        } else {
            theme::text_faint()
        };
        let body = Path::new(|p| {
            p.move_to(Point::new(w * 0.36, 1.5));
            p.line_to(Point::new(w * 0.64, 1.5));
            p.line_to(Point::new(w - 1.5, h - 1.5));
            p.line_to(Point::new(1.5, h - 1.5));
            p.close();
        });
        if self.on {
            f.fill(&body, fade(theme::accent(), 0.16));
        }
        f.stroke(&body, hair(1.0, ink));
        let pivot = Point::new(w / 2.0, h - 4.5);
        let a = self.swing.clamp(-1.0, 1.0) * 0.45;
        let tip = Point::new(pivot.x + a.sin() * (h - 6.0), pivot.y - a.cos() * (h - 6.0));
        f.stroke(&Path::line(pivot, tip), hair(1.3, if self.on { theme::text() } else { ink }));
        vec![f.into_geometry()]
    }

    fn mouse_interaction(&self, _: &(), bounds: Rectangle, cursor: mouse::Cursor) -> mouse::Interaction {
        if cursor.is_over(bounds) { mouse::Interaction::Pointer } else { mouse::Interaction::default() }
    }
}

// ---- the look's tiles -----------------------------------------------------------------------

pub const TILE_H: f32 = 30.0;

/// A tile's picture: the roll mod drawn small, or the background painted.
pub enum Tile {
    Roll(RollMod),
    Ground { g: Gradient, bg: Color, bg2: Color, lines: Color },
}

impl canvas::Program<()> for Tile {
    type State = ();

    fn draw(&self, _: &(), renderer: &Renderer, _theme: &Theme, bounds: Rectangle, _cursor: mouse::Cursor) -> Vec<Geometry> {
        let mut f = Frame::new(renderer, bounds.size());
        let (w, h) = (bounds.width, bounds.height);
        match *self {
            Tile::Roll(m) => {
                // The upright from the front: its case, the keys' bed; the mechanism's window
                // with its paper, or the pane standing over the keys.
                let ink = theme::text_dim();
                let cx = w / 2.0;
                let (bw, top, keys) = (34.0f32.min(w - 8.0), 6.0, h - 9.0);
                let case = Path::rectangle(Point::new(cx - bw / 2.0, top), Size::new(bw, keys - top));
                f.stroke(&case, hair(1.0, ink));
                f.stroke(&Path::line(Point::new(cx - bw / 2.0 - 3.0, keys), Point::new(cx + bw / 2.0 + 3.0, keys)), hair(1.0, ink));
                f.stroke(
                    &Path::line(Point::new(cx - bw / 2.0 - 3.0, keys + 3.0), Point::new(cx + bw / 2.0 + 3.0, keys + 3.0)),
                    hair(1.0, fade(ink, 0.6)),
                );
                match m {
                    RollMod::Off => {}
                    RollMod::Mechanical => {
                        let win = Rectangle::new(Point::new(cx - bw * 0.32, top + 3.0), Size::new(bw * 0.64, 7.0));
                        f.stroke(&Path::rectangle(win.position(), win.size()), hair(1.0, ink));
                        for k in 0..5 {
                            let x = win.x + 3.0 + k as f32 * (win.width - 6.0) / 4.0;
                            f.stroke(&Path::line(Point::new(x, win.y + 2.0), Point::new(x, win.y + 5.0)), hair(1.2, theme::accent()));
                        }
                    }
                    RollMod::Holographic => {
                        let pane = Path::new(|p| {
                            p.move_to(Point::new(cx - bw / 2.0 + 2.0, keys - 2.0));
                            p.line_to(Point::new(cx - bw / 2.0 + 6.0, top - 3.0));
                            p.line_to(Point::new(cx + bw / 2.0 - 6.0, top - 3.0));
                            p.line_to(Point::new(cx + bw / 2.0 - 2.0, keys - 2.0));
                        });
                        f.stroke(&pane, hair(1.0, fade(theme::accent(), 0.9)));
                        for (x, y) in [(-6.0, 5.0), (2.0, 9.0), (7.0, 3.0)] {
                            f.stroke(&Path::line(Point::new(cx + x, top + y), Point::new(cx + x, top + y + 4.0)), hair(1.6, theme::accent()));
                        }
                    }
                }
            }
            Tile::Ground { g, bg, bg2, lines } => {
                let mix = |t: f32| theme::mix(bg, bg2, t.clamp(0.0, 1.0));
                f.fill_rectangle(Point::ORIGIN, bounds.size(), bg);
                match g {
                    Gradient::Plain => {}
                    Gradient::Horizontal => {
                        let n = 16;
                        for i in 0..n {
                            let t = i as f32 / (n - 1) as f32;
                            f.fill_rectangle(Point::new(0.0, h * i as f32 / n as f32), Size::new(w, h / n as f32 + 0.5), mix(t));
                        }
                    }
                    Gradient::Circular => {
                        let r0 = (w * w + h * h).sqrt() / 2.0;
                        let n = 14;
                        for i in 0..n {
                            let t = i as f32 / (n - 1) as f32;
                            f.fill(&Path::circle(Point::new(w / 2.0, h / 2.0), r0 * (1.0 - t)), mix(1.0 - t));
                        }
                    }
                }
                // A line of the room's lines' colour across its foot.
                f.stroke(&Path::line(Point::new(4.0, h - 5.5), Point::new(w - 4.0, h - 5.5)), hair(1.0, fade(lines, 0.8)));
            }
        }
        vec![f.into_geometry()]
    }
}

/// A tile's canvas.
pub fn tile<'a>(t: Tile) -> Element<'a, ()> {
    canvas::Canvas::new(t).width(Length::Fill).height(TILE_H).into()
}

// ---- the grips ------------------------------------------------------------------------------

/// Which grip: the top bar (moves the panel), an edge or the corner (resize it).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GripKind {
    Bar,
    Left,
    Bottom,
    Corner,
}

/// A grip: invisible but for the bar's short line (and the corner's mark while it can resize);
/// `live` false: inert (the edges of a condensed panel), its place kept.
pub struct Grip {
    pub kind: GripKind,
    pub live: bool,
}

const DOUBLE: Duration = Duration::from_millis(350);

#[derive(Default)]
pub struct GripState {
    hover: bool,
    press: Option<Point>,
    last: Option<Instant>,
}

/// A grip's canvas `w` × `h`.
pub fn grip<'a>(kind: GripKind, live: bool, w: Length, h: Length) -> Element<'a, HandleInput> {
    canvas::Canvas::new(Grip { kind, live }).width(w).height(h).into()
}

impl canvas::Program<HandleInput> for Grip {
    type State = GripState;

    fn update(&self, state: &mut GripState, event: &Event, bounds: Rectangle, cursor: mouse::Cursor) -> Option<Action<HandleInput>> {
        if !self.live {
            return None;
        }
        match event {
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)) => {
                let p = cursor.position_over(bounds)?;
                let now = Instant::now();
                if state.last.is_some_and(|t| now.duration_since(t) <= DOUBLE) {
                    (state.last, state.press) = (None, None);
                    return Some(Action::publish(HandleInput::Reset).and_capture());
                }
                (state.last, state.press) = (Some(now), Some(p));
                Some(Action::publish(HandleInput::Press).and_capture())
            }
            Event::Mouse(mouse::Event::CursorMoved { position }) => {
                if let Some(from) = state.press {
                    return Some(Action::publish(HandleInput::Drag(*position - from)).and_capture());
                }
                let hover = cursor.is_over(bounds);
                (hover != state.hover).then(|| {
                    state.hover = hover;
                    Action::request_redraw()
                })
            }
            Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)) if state.press.is_some() => {
                state.press = None;
                Some(Action::publish(HandleInput::Release).and_capture())
            }
            _ => None,
        }
    }

    fn draw(&self, state: &GripState, renderer: &Renderer, _theme: &Theme, bounds: Rectangle, _cursor: mouse::Cursor) -> Vec<Geometry> {
        let mut f = Frame::new(renderer, bounds.size());
        let lit = state.hover || state.press.is_some();
        let ink = if lit { theme::text_dim() } else { theme::line_strong() };
        match self.kind {
            GripKind::Bar => {
                let c = Point::new((bounds.width / 2.0).round(), (bounds.height / 2.0).round() + 0.5);
                f.stroke(&Path::line(c - Vector::new(12.0, 0.0), c + Vector::new(12.0, 0.0)), hair(2.0, ink));
            }
            GripKind::Corner if self.live => {
                let (x, y) = (4.5, bounds.height - 4.5);
                let mark = Path::new(|p| {
                    p.move_to(Point::new(x, y - 6.0));
                    p.line_to(Point::new(x, y));
                    p.line_to(Point::new(x + 6.0, y));
                });
                f.stroke(&mark, hair(1.0, ink));
            }
            GripKind::Left | GripKind::Bottom if lit => {
                let line = if self.kind == GripKind::Left {
                    Path::line(Point::new(1.5, 18.0), Point::new(1.5, bounds.height - 18.0))
                } else {
                    Path::line(Point::new(18.0, bounds.height - 1.5), Point::new(bounds.width - 18.0, bounds.height - 1.5))
                };
                f.stroke(&line, hair(1.0, fade(theme::text(), 0.3)));
            }
            _ => {}
        }
        vec![f.into_geometry()]
    }

    fn mouse_interaction(&self, state: &GripState, bounds: Rectangle, cursor: mouse::Cursor) -> mouse::Interaction {
        if !self.live || (state.press.is_none() && !cursor.is_over(bounds)) {
            return mouse::Interaction::None;
        }
        match self.kind {
            GripKind::Bar if state.press.is_some() => mouse::Interaction::Grabbing,
            GripKind::Bar => mouse::Interaction::Grab,
            GripKind::Left => mouse::Interaction::ResizingHorizontally,
            GripKind::Bottom => mouse::Interaction::ResizingVertically,
            GripKind::Corner => mouse::Interaction::ResizingDiagonallyUp,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{OCTAVE_H, OCTAVE_W, Octave};
    use iced::Point;

    #[test]
    fn a_click_on_the_octave_names_its_key_black_keys_on_top() {
        let kw = OCTAVE_W / 7.0;
        assert_eq!(Octave::at(Point::new(kw * 0.5, OCTAVE_H - 3.0)), Some(0));
        assert_eq!(Octave::at(Point::new(kw * 1.0, 4.0)), Some(1), "c sharp, over c and d");
        assert_eq!(Octave::at(Point::new(kw * 6.5, OCTAVE_H - 3.0)), Some(11));
        assert_eq!(Octave::at(Point::new(kw * 6.0, 4.0)), Some(10));
        assert_eq!(Octave::at(Point::new(kw * 3.0 + 0.5, 4.0)), Some(5), "no black key between e and f");
    }
}
