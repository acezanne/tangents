//! What a cymbal is made like, as tg-plate's panel (and its plugin's window) has it: its form in three lanes one
//! over the other, from its middle at the left to its rim at the right, and the boxes its two alloys are picked from.
//!
//! - **shape**: how high it stands, drawn as wide as it is high. Round the curve is the cymbal itself, cut through:
//!   as thick as the thickness lane says and as far off the curve as the offset lane says (both drawn thicker than they
//!   are, or there would be nothing to see).
//! - **thickness**: shares of the cymbal's own.
//! - **offset**: how far over or under the curve the metal lies, in thicknesses.
//!
//! A point of the shape is dragged both ways, and the two under it go along sideways; the first and the last stay the
//! middle and the rim. The points of the other two lanes go up and down. Each is its own parameters ([`moves`]): the
//! caller makes a bound control of every one.

use super::brick;
use super::fader::DRAG_RANGE_PX;
use super::knob::{KnobInput, Spot};
use super::plate_bar;
use super::puck::{self, Ring};
use super::theme;
use super::xy::XyInput;
use iced::widget::canvas::{self, Action, Frame, Path, Stroke};
use iced::{Color, Element, Event, Length, Point, Rectangle, Renderer, Size, Theme, keyboard, mouse};
use soundcraft_dsp::plugins::contraption::formed::{Formed, POINTS, THINNEST, in_order};
use std::time::{Duration, Instant};

/// The cymbal's own lanes, from the top.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Lane {
    Shape,
    Thick,
    Offset,
}

/// A point of a lane, counted from the middle.
pub type Grab = (Lane, usize);

/// The parameters a point moves.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Moves {
    /// Across and up.
    Both(&'static [&'static str; 2]),
    Up(&'static str),
}

static BOTH: [[&str; 2]; POINTS - 2] = [["r2", "s2"], ["r3", "s3"], ["r4", "s4"], ["r5", "s5"], ["r6", "s6"], ["r7", "s7"], ["r8", "s8"]];
static ENDS: [&str; 2] = ["s1", "s9"];
static THICK: [&str; POINTS] = ["t1", "t2", "t3", "t4", "t5", "t6", "t7", "t8", "t9"];
static OFFSET: [&str; POINTS] = ["o1", "o2", "o3", "o4", "o5", "o6", "o7", "o8", "o9"];

pub fn moves((lane, i): Grab) -> Moves {
    let i = i.min(POINTS - 1);
    match lane {
        Lane::Shape if i == 0 => Moves::Up(ENDS[0]),
        Lane::Shape if i == POINTS - 1 => Moves::Up(ENDS[1]),
        Lane::Shape => Moves::Both(&BOTH[i - 1]),
        Lane::Thick => Moves::Up(THICK[i]),
        Lane::Offset => Moves::Up(OFFSET[i]),
    }
}

/// A point's drag as a fader's, for one that only goes up and down: it stays under the pointer.
pub fn upright(input: XyInput) -> KnobInput {
    match input {
        XyInput::Begin(_) => KnobInput::Begin,
        XyInput::Drag { dy, fine, .. } => KnobInput::Drag { dy: dy * DRAG_RANGE_PX, fine },
        XyInput::End => KnobInput::End,
        XyInput::Reset => KnobInput::Reset,
        XyInput::Context(spot) => KnobInput::Context(spot),
    }
}

/// The highest a lane goes (and the lowest: the thickness' parameters end over 0).
const HIGH: f32 = 40.0;
const THICKEST: [f32; 2] = [0.1, 3.0];
const FARTHEST: f32 = 2.0;

const SIDE: f32 = 12.0;
const LANE_H: f32 = 44.0;
const GAP: f32 = 5.0;
/// Over and under what a lane's points reach.
const INSET: f32 = 9.0;
/// The line under it all that says which end is which.
const FOOT: f32 = 14.0;
const HIT_R: f32 = 12.0;
const DOUBLE_CLICK: Duration = Duration::from_millis(350);

/// What is drawn: the form as it sounds, a thickness of 1 as it is drawn (a share of the radius) and as it is
/// (millimetres), what the metal looks like, the points' colour, and which of them something else moves.
pub struct Look {
    pub formed: Formed,
    pub thin: f32,
    pub millimetres: f32,
    pub metal: [Color; 2],
    pub ink: Color,
    pub automated: [[bool; POINTS]; 3],
}

#[derive(Default)]
pub struct State {
    held: Option<Grab>,
    last: Point,
    over: Option<Grab>,
    shift: bool,
    pressed: Option<(Instant, Grab)>,
}

/// How thick a cymbal `millimetres` thick and `size` centimetres wide is drawn: far thicker than it is, and a thin one
/// not as much thinner.
pub fn drawn(millimetres: f32, size: f32) -> f32 {
    (0.35 * (millimetres / (5.0 * size.max(1.0))).max(0.0).sqrt()).clamp(0.008, 0.05)
}

/// How high the lanes are in a place `width` wide.
pub fn height(width: f32) -> f32 {
    shape_h(width) + 2.0 * (LANE_H + GAP) + FOOT
}

/// (As wide as it is high: a cymbal's radius is the lane's width.)
fn shape_h(width: f32) -> f32 {
    (width - 2.0 * SIDE).max(1.0) * 0.01 * HIGH + 2.0 * INSET
}

/// A lane's card in a place `size` large.
fn card(size: Size, lane: Lane) -> Rectangle {
    let shape = shape_h(size.width);
    let (y, h) = match lane {
        Lane::Shape => (0.0, shape),
        Lane::Thick => (shape + GAP, LANE_H),
        Lane::Offset => (shape + LANE_H + 2.0 * GAP, LANE_H),
    };
    Rectangle::new(Point::new(0.0, y), Size::new(size.width, h))
}

/// Where its points can be.
fn field(size: Size, lane: Lane) -> Rectangle {
    let c = card(size, lane);
    Rectangle::new(Point::new(SIDE, c.y + INSET), Size::new((c.width - 2.0 * SIDE).max(1.0), (c.height - 2.0 * INSET).max(1.0)))
}

const LANES: [Lane; 3] = [Lane::Shape, Lane::Thick, Lane::Offset];

impl Look {
    /// A lane's value as travel, 0 … 1 up.
    fn travel(lane: Lane, v: f32) -> f32 {
        match lane {
            Lane::Shape => v / HIGH,
            Lane::Thick => (v - THICKEST[0]) / (THICKEST[1] - THICKEST[0]),
            Lane::Offset => 0.5 + 0.5 * v / FARTHEST,
        }
    }

    fn values(&self, lane: Lane) -> &[f32; POINTS] {
        match lane {
            Lane::Shape => &self.formed.shape,
            Lane::Thick => &self.formed.thick,
            Lane::Offset => &self.formed.offset,
        }
    }

    fn place(size: Size, lane: Lane, r: f32, v: f32) -> Point {
        let fl = field(size, lane);
        Point::new(fl.x + fl.width * r, fl.y + fl.height * (1.0 - Self::travel(lane, v)))
    }

    /// Where a point's handle is.
    pub fn handle(&self, size: Size, (lane, i): Grab) -> Point {
        Self::place(size, lane, in_order(&self.formed.out)[i], self.values(lane)[i])
    }

    /// The point a press at `p` takes: in the shape's lane the one under it, in the others the nearest across.
    fn grab(&self, size: Size, p: Point) -> Option<Grab> {
        let lane = LANES.into_iter().find(|l| card(size, *l).contains(p))?;
        let off = |i: &usize| {
            let h = self.handle(size, (lane, *i));
            if lane == Lane::Shape { h.distance(p) } else { (h.x - p.x).abs() }
        };
        let near = (0..POINTS).min_by(|a, b| off(a).total_cmp(&off(b)))?;
        (off(&near) <= HIT_R || lane != Lane::Shape && off(&near) <= 2.0 * HIT_R).then_some((lane, near))
    }

    /// What point `(lane, i)` says while it is held or under the pointer.
    fn words(&self, (lane, i): Grab) -> String {
        let (v, out) = (self.values(lane)[i], 100.0 * in_order(&self.formed.out)[i]);
        let says = match lane {
            Lane::Shape => format!("{v:.1}% high"),
            Lane::Thick => format!("{:.2} mm", v * self.millimetres),
            Lane::Offset => format!("{v:+.2} thick"),
        };
        format!("{says} · {out:.0}% out")
    }

    /// The cymbal cut through, from its middle to its rim: its top and its under side.
    fn cut(&self, size: Size) -> [Vec<Point>; 2] {
        let (shape, thick, offset) = self.formed.curves();
        let fl = field(size, Lane::Shape);
        let steps = (fl.width / 2.0) as usize + 1;
        let at = |k: usize, up: f32| {
            let r = k as f32 / steps as f32;
            let thin = self.thin * fl.width;
            // (Never thinner than a line.)
            let deep = (thick.value(r).max(THINNEST as f32) * thin).max(1.6);
            let p = Self::place(size, Lane::Shape, r, shape.value(r));
            Point::new(p.x, p.y - offset.value(r) * thin - 0.5 * up * deep)
        };
        [1.0, -1.0].map(|up| (0..=steps).map(|k| at(k, up)).collect())
    }

    fn line(&self, size: Size, lane: Lane) -> Vec<Point> {
        let (shape, thick, offset) = self.formed.curves();
        let curve = match lane {
            Lane::Shape => shape,
            Lane::Thick => thick,
            Lane::Offset => offset,
        };
        let steps = (size.width / 2.0) as usize + 1;
        (0..=steps).map(|k| k as f32 / steps as f32).map(|r| Self::place(size, lane, r, curve.value(r))).collect()
    }

    fn lane(&self, f: &mut Frame, size: Size, lane: Lane, hot: Option<Grab>, held: bool) {
        let (c, fl) = (card(size, lane), field(size, lane));
        f.with_save(|f| {
            f.translate(iced::Vector::new(c.x, c.y));
            brick::draw_plate(f, c.size(), hot.is_some_and(|h| h.0 == lane));
        });
        let hair = |a: u8| Stroke::default().with_width(1.0).with_color(theme::ink(a));
        // Each point's own line down through all three.
        for (i, r) in in_order(&self.formed.out).into_iter().enumerate() {
            let x = (fl.x + fl.width * r).round() + 0.5;
            f.stroke(
                &Path::line(Point::new(x, c.y + 1.0), Point::new(x, c.y + c.height - 1.0)),
                hair(if hot.is_some_and(|h| h.1 == i) { 46 } else { 14 }),
            );
        }
        let trace = |p: &mut canvas::path::Builder, points: &[Point], begun: bool| {
            for (k, q) in points.iter().enumerate() {
                // (What goes past the lane's edge goes along it.)
                let q = Point::new(q.x, q.y.clamp(c.y + 1.0, c.y + c.height - 1.0));
                if k == 0 && !begun { p.move_to(q) } else { p.line_to(q) }
            }
        };
        let line = self.line(size, lane);
        if lane == Lane::Shape {
            let [top, mut under] = self.cut(size);
            let edge = |f: &mut Frame, points: &[Point], a: f32| {
                f.stroke(&Path::new(|p| trace(p, points, false)), Stroke::default().with_width(1.0).with_color(theme::fade(theme::text(), a)));
            };
            let [base, gleam] = self.metal;
            under.reverse();
            let body = Path::new(|p| {
                trace(p, &top, false);
                trace(p, &under, true);
                p.close();
            });
            let sheen = canvas::gradient::Linear::new(Point::new(fl.x, 0.0), Point::new(fl.x + fl.width, 0.0));
            f.fill(&body, sheen.add_stop(0.0, base).add_stop(0.45, gleam).add_stop(1.0, base));
            edge(f, &top, 0.55);
            edge(f, &under, 0.35);
        } else {
            // From where it says nothing: no thickness, no offset.
            let rest = if lane == Lane::Thick { fl.y + fl.height } else { fl.y + 0.5 * fl.height };
            let (first, last) = (fl.x, fl.x + fl.width);
            let body = Path::new(|p| {
                p.move_to(Point::new(first, rest));
                trace(p, &line, true);
                p.line_to(Point::new(last, rest));
                p.close();
            });
            f.fill(&body, theme::fade(self.ink, 0.20));
            f.stroke(&Path::line(Point::new(first, rest), Point::new(last, rest)), hair(40));
        }
        f.stroke(&Path::new(|p| trace(p, &line, false)), Stroke::default().with_width(1.4).with_color(self.ink));
        let n = lane as usize;
        for i in 0..POINTS {
            let at = self.handle(size, (lane, i));
            let on = hot == Some((lane, i));
            brick::draw_puck(f, at, Ring::of(on && held, on), self.automated[n][i], self.ink);
        }
        let (words, ink) = match hot.filter(|h| h.0 == lane) {
            Some(h) => (self.words(h), theme::text()),
            None => (["shape", "thickness", "offset"][n].to_string(), theme::text_faint()),
        };
        f.fill_text(word(words, Point::new(c.x + c.width - 6.0, c.y + 3.0), ink, iced::alignment::Horizontal::Right));
    }
}

fn word(content: String, position: Point, color: Color, align: iced::alignment::Horizontal) -> canvas::Text {
    canvas::Text { content, position, color, size: theme::CAPTION.into(), font: theme::body(), align_x: align.into(), ..canvas::Text::default() }
}

impl canvas::Program<(Grab, XyInput)> for Look {
    type State = State;

    fn update(&self, s: &mut State, event: &Event, bounds: Rectangle, cursor: mouse::Cursor) -> Option<Action<(Grab, XyInput)>> {
        let size = bounds.size();
        let say = |g: Grab, input| Some(Action::publish((g, input)).and_capture());
        let here = || cursor.position_in(bounds).and_then(|p| self.grab(size, p));
        match event {
            Event::Keyboard(keyboard::Event::ModifiersChanged(m)) => {
                s.shift = m.shift();
                None
            }
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Right)) => {
                let (g, at) = (here()?, cursor.position()?);
                say(g, XyInput::Context(Spot { at, bounds }))
            }
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)) => {
                let (g, now) = (here()?, Instant::now());
                if s.pressed.take().is_some_and(|(t, was)| was == g && now.duration_since(t) < DOUBLE_CLICK) {
                    return say(g, XyInput::Reset);
                }
                (s.pressed, s.held, s.last) = (Some((now, g)), Some(g), cursor.position()?);
                say(g, XyInput::Begin(None))
            }
            Event::Mouse(mouse::Event::CursorMoved { .. }) if s.held.is_some() => {
                let (g, p) = (s.held?, cursor.position()?);
                let fl = field(size, g.0);
                let (dx, dy) = ((p.x - s.last.x) / fl.width, (p.y - s.last.y) / fl.height);
                s.last = p;
                if dx == 0.0 && dy == 0.0 { None } else { say(g, XyInput::Drag { dx, dy, fine: s.shift }) }
            }
            Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)) => say(s.held.take()?, XyInput::End),
            Event::Mouse(mouse::Event::CursorMoved { .. } | mouse::Event::CursorLeft) => {
                let over = here();
                (over != s.over).then(|| {
                    s.over = over;
                    Action::request_redraw()
                })
            }
            _ => None,
        }
    }

    fn draw(&self, s: &State, renderer: &Renderer, _theme: &Theme, bounds: Rectangle, cursor: mouse::Cursor) -> Vec<canvas::Geometry> {
        let (mut f, size) = (Frame::new(renderer, bounds.size()), bounds.size());
        let hot = s.held.or_else(|| cursor.position_in(bounds).and_then(|p| self.grab(size, p)));
        for lane in LANES {
            self.lane(&mut f, size, lane, hot, s.held.is_some());
        }
        let y = size.height - FOOT + 2.0;
        f.fill_text(word("middle".into(), Point::new(2.0, y), theme::text_faint(), iced::alignment::Horizontal::Left));
        f.fill_text(word("rim".into(), Point::new(size.width - 2.0, y), theme::text_faint(), iced::alignment::Horizontal::Right));
        vec![f.into_geometry()]
    }

    fn mouse_interaction(&self, s: &State, bounds: Rectangle, cursor: mouse::Cursor) -> mouse::Interaction {
        let on = cursor.position_in(bounds).is_some_and(|p| self.grab(bounds.size(), p).is_some());
        puck::interaction(s.held.is_some(), on, cursor.is_over(bounds), mouse::Interaction::default())
    }
}

/// The three lanes in a place `width` wide; `on`: which point, and what is done with it.
pub fn view<'a, M: 'a>(look: Look, width: f32, on: impl Fn(Grab, XyInput) -> M + 'a) -> Element<'a, M> {
    let e: Element<'a, (Grab, XyInput)> = canvas::Canvas::new(look).width(Length::Fill).height(height(width)).into();
    e.map(move |(g, input)| on(g, input))
}

// ---- what it is made of --------------------------------------------------------------------------

/// The materials in the order of their boxes: what cymbals are made of first.
pub const BOXES: [usize; 13] = [9, 10, 11, 12, 4, 5, 6, 7, 3, 2, 1, 0, 8];
const BIG: f32 = 34.0;
const IN_LINE: usize = 7;
const NAME_H: f32 = 15.0;

/// The look of a metal `blend` (0 … 1) of the way from material `a` to `b`.
pub fn molten(a: &str, b: &str, blend: f32) -> [Color; 2] {
    let of = |n: &str| plate_bar::look(n).unwrap_or([theme::text_dim(), theme::text()]);
    let ([a0, a1], [b0, b1]) = (of(a), of(b));
    [theme::mix(a0, b0, blend), theme::mix(a1, b1, blend)]
}

struct Boxes<M> {
    options: Vec<(&'static str, M)>,
    chosen: usize,
    own: Option<usize>,
    /// The chosen one's large box is at the right.
    right: bool,
}

impl<M> Boxes<M> {
    /// The large box, and the small one of `options[BOXES[k]]`.
    fn large(&self, size: Size) -> Rectangle {
        Rectangle::new(Point::new(if self.right { size.width - BIG } else { 0.0 }, 0.0), Size::new(BIG, BIG))
    }

    fn small(&self, size: Size, k: usize) -> Rectangle {
        const GAP: f32 = 3.0;
        let side = ((size.width - BIG - 8.0 + GAP) / IN_LINE as f32 - GAP).clamp(6.0, 0.5 * (BIG - GAP));
        let (line, col) = (k / IN_LINE, k % IN_LINE);
        let from = BIG + 8.0 + (side + GAP) * col as f32;
        let x = if self.right { (size.width - from - side).max(0.0) } else { from };
        Rectangle::new(Point::new(x, (side + GAP) * line as f32), Size::new(side, side))
    }

    fn under(&self, size: Size, p: Point) -> Option<usize> {
        BOXES.iter().enumerate().find(|(k, _)| self.small(size, *k).expand(1.5).contains(p)).map(|(_, i)| *i).filter(|i| *i < self.options.len())
    }
}

impl<M: Clone> canvas::Program<M> for Boxes<M> {
    type State = Option<usize>;

    fn update(&self, over: &mut Option<usize>, event: &Event, bounds: Rectangle, cursor: mouse::Cursor) -> Option<Action<M>> {
        let here = || cursor.position_in(bounds).and_then(|p| self.under(bounds.size(), p));
        match event {
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)) => {
                let i = here().filter(|i| *i != self.chosen)?;
                self.options.get(i).map(|o| Action::publish(o.1.clone()).and_capture())
            }
            Event::Mouse(mouse::Event::CursorMoved { .. } | mouse::Event::CursorLeft) => {
                let now = here();
                (now != *over).then(|| {
                    *over = now;
                    Action::request_redraw()
                })
            }
            _ => None,
        }
    }

    fn draw(&self, _over: &Option<usize>, renderer: &Renderer, _theme: &Theme, bounds: Rectangle, cursor: mouse::Cursor) -> Vec<canvas::Geometry> {
        let (mut f, size) = (Frame::new(renderer, bounds.size()), bounds.size());
        let over = cursor.position_in(bounds).and_then(|p| self.under(size, p));
        let name = |i: usize| self.options.get(i).map_or("", |o| o.0);
        let fill = |f: &mut Frame, r: Rectangle, i: usize, ring: Option<Color>| {
            let Some([base, gleam]) = plate_bar::look(name(i)) else { return };
            let path = Path::rounded_rectangle(r.position(), r.size(), 2.0.into());
            let sheen = canvas::gradient::Linear::new(r.position(), Point::new(r.x + r.width, r.y + r.height));
            f.fill(&path, sheen.add_stop(0.0, base).add_stop(0.45, gleam).add_stop(1.0, base));
            f.stroke(&path, Stroke::default().with_width(1.0).with_color(ring.unwrap_or(theme::ink(50))));
        };
        fill(&mut f, self.large(size), self.chosen, Some(theme::text()));
        for (k, i) in BOXES.into_iter().enumerate() {
            let ring = if i == self.chosen || over == Some(i) { Some(theme::text()) } else { (self.own == Some(i)).then(theme::text_faint) };
            fill(&mut f, self.small(size, k), i, ring);
        }
        let (x, align) = if self.right { (size.width, iced::alignment::Horizontal::Right) } else { (0.0, iced::alignment::Horizontal::Left) };
        let ink = if over.is_some_and(|o| o != self.chosen) { theme::text_dim() } else { theme::text() };
        f.fill_text(word(name(over.unwrap_or(self.chosen)).to_string(), Point::new(x, BIG + 3.0), ink, align));
        vec![f.into_geometry()]
    }

    fn mouse_interaction(&self, _over: &Option<usize>, bounds: Rectangle, cursor: mouse::Cursor) -> mouse::Interaction {
        let on = cursor.position_in(bounds).is_some_and(|p| self.under(bounds.size(), p).is_some());
        if on { mouse::Interaction::Pointer } else { mouse::Interaction::default() }
    }
}

/// One of its two alloys: the one it is in a large box at the outer end (`right`: that is the right one), all it can
/// be in small ones beside it, and its name under them. `own`: the one set while something drives it to another.
pub fn boxes<'a, M: Clone + 'a>(options: Vec<(&'static str, M)>, chosen: usize, own: Option<usize>, right: bool) -> Element<'a, M> {
    canvas::Canvas::new(Boxes { options, chosen, own, right }).width(Length::Fill).height(BIG + NAME_H).into()
}

#[cfg(test)]
mod tests {
    use super::*;
    use soundcraft_dsp::plugins::plate::{CYMBALS, PLATE_INFO};

    const SIZE: Size = Size::new(280.0, 400.0);

    fn look(formed: Formed) -> Look {
        Look { formed, thin: 0.03, millimetres: 1.5, metal: [Color::WHITE; 2], ink: Color::WHITE, automated: [[false; POINTS]; 3] }
    }

    #[test]
    fn every_point_of_every_preset_is_taken_where_it_is_and_moves_parameters_there_are() {
        for c in &CYMBALS {
            let l = look(c.formed);
            for lane in LANES {
                for i in 0..POINTS {
                    let at = l.handle(SIZE, (lane, i));
                    assert!(card(SIZE, lane).contains(at), "{} {lane:?} {i}: outside its lane", c.name);
                    assert_eq!(l.grab(SIZE, at), Some((lane, i)), "{}", c.name);
                    let ids = match moves((lane, i)) {
                        Moves::Both(ids) => ids.to_vec(),
                        Moves::Up(id) => vec![id],
                    };
                    assert!(ids.iter().all(|id| PLATE_INFO.param(id).is_some()), "{ids:?}");
                }
            }
        }
    }

    #[test]
    fn the_cut_follows_all_three_lanes() {
        let mut f = Formed::USUAL;
        let of = |f: Formed| look(f).cut(SIZE);
        let (rim, deep) = (|c: &[Vec<Point>; 2]| c[0].last().unwrap().y, |c: &[Vec<Point>; 2]| c[1].last().unwrap().y - c[0].last().unwrap().y);
        let was = of(f);
        f.thick[POINTS - 1] = 3.0;
        let thicker = of(f);
        assert!(deep(&thicker) > deep(&was) + 1.0);
        f.offset[POINTS - 1] = 1.0;
        let over = of(f);
        assert!(rim(&over) < rim(&thicker) - 1.0 && (deep(&over) - deep(&thicker)).abs() < 1e-3, "over the line, and as thick");
        f.shape[POINTS - 1] = 20.0;
        assert!(rim(&of(f)) < rim(&over) - 10.0);
    }

    #[test]
    fn every_material_has_a_box_of_its_own() {
        let n = PLATE_INFO.param("material2").unwrap().choices.len();
        let mut all = BOXES.to_vec();
        all.sort_unstable();
        assert_eq!(all, (0..n).collect::<Vec<_>>());
        for right in [false, true] {
            let b = Boxes { options: vec![("", ()); n], chosen: 0, own: None, right };
            let size = Size::new(134.0, 50.0);
            for (k, i) in BOXES.into_iter().enumerate() {
                let r = b.small(size, k);
                assert!(r.x >= 0.0 && r.x + r.width <= size.width + 1e-3 && !r.intersects(&b.large(size)), "{k} {right}: {r:?}");
                assert_eq!(b.under(size, r.center()), Some(i));
            }
        }
    }
}
