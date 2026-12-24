//! Linked copies on a drum grid or a piano roll lane (see `model::note_link`), drawn over it as
//! the canvas draws its linked shapes (`ui::links`): a faint outline round each copy, a dotted
//! line down from it, a dotted line that connects the copies, the scissors on the way that cut
//! one out. The lines meet in a strip under the grid ([`STRIP`]), there while the track has
//! links, so the scissors are never over a cell.
//!
//! Top right in each copy sits the pen (over a selection's corner, where there is room): on, an edit of one copy is an edit of all of them. What
//! a copy has of its own is marked: a note added there has a ring, a changed one a ring and a
//! dot, one deleted there is a hollow, struck out ghost; a click on it brings it back.
//!
//! The pointer goes through to the grid everywhere but on scissors, pens and ghosts.

use crate::model::note_link::{Note, Shown};
use crate::model::viewport::Viewport;
use crate::ui::icons::{self, Icon};
use crate::ui::links::{self, Group, Stem};
use crate::ui::theme::{self, fade};
use iced::widget::canvas::{self, Action, Event, Frame, Geometry, Path, Stroke};
use iced::{Color, Point, Rectangle, Renderer, Size, Theme, mouse};

/// The strip under a track with links.
pub const STRIP: f32 = 30.0;
/// The scissors' and the connecting lines' place in it, and the lines' stagger.
const CUT_AT: f32 = 10.0;
const LINE_AT: f32 = 20.0;
const STAGGER: (f32, usize) = (2.5, 4);
/// The pen's size, its place in from the corner, and how near the pointer takes it.
const PEN: f32 = 12.0;
const PEN_IN: f32 = 10.0;
const PEN_R: f32 = 8.0;
/// A copy narrower than this has no pen (zoomed far out).
const PEN_ROOM: f32 = 30.0;

/// What the pointer can take: a copy's scissors, a group's pen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Spot {
    Cut(u64, usize),
    Pen(u64),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum LinkInput {
    Press(Spot),
    Hover(Option<Spot>),
    /// The note deleted here back.
    Back(Note),
}

/// One copy as it is drawn.
#[derive(Clone, Debug, PartialEq)]
pub struct Region {
    pub group: u64,
    pub copy: usize,
    /// None: scrolled out of the lane.
    pub rect: Option<Rectangle>,
    pub pen: bool,
    pub pen_at: Option<Point>,
    pub added: Vec<Rectangle>,
    pub differs: Vec<Rectangle>,
    pub gone: Vec<(Rectangle, Note)>,
}

/// A track's links as they show.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct NoteLinks {
    pub regions: Vec<Region>,
    pub groups: Vec<Group>,
    /// The groups (by id) whose connectors are in the accent: the topmost, the selection's.
    pub accent: Vec<u64>,
}

/// Lays `shown` out over a grid `body` tall: `row` says where a lane is (top, height; none: not
/// shown), `wide` how wide a note is drawn.
pub fn layout(shown: &[Shown], vp: &Viewport, body: f32, row: impl Fn(u8) -> Option<(f32, f32)>, wide: impl Fn(&Note) -> f32) -> NoteLinks {
    let at = |n: &Note| {
        let (y, h) = row(n.lane)?;
        let r = Rectangle { x: vp.x_of(n.start), y, width: wide(n), height: h };
        (y + h > 1.0 && y < body - 1.0).then_some(r)
    };
    let mut regions = Vec::with_capacity(shown.len());
    let mut by: Vec<(u64, Vec<Stem>)> = Vec::new();
    for s in shown {
        let (y0, y1) = match s.lanes {
            None => (0.0, body),
            // As far as its lanes show.
            Some((lo, hi)) => {
                let on = (lo..=hi).filter_map(&row);
                on.fold((f32::INFINITY, f32::NEG_INFINITY), |a, (y, h)| (a.0.min(y - 2.0), a.1.max(y + h + 2.0)))
            }
        };
        let (y0, y1) = (y0.max(0.0), y1.min(body));
        let (x0, x1) = (vp.x_of(s.from), vp.x_of(s.to));
        let rect = (y1 - y0 > 2.0).then(|| Rectangle { x: x0 + 1.0, y: y0 + 1.0, width: (x1 - x0 - 2.0).max(2.0), height: y1 - y0 - 2.0 });
        let from = Point::new((x0 + x1) / 2.0, rect.map_or(body, |r| r.y + r.height));
        let stem = Stem { shape: regions.len(), from, scissors: Some(Point::new(from.x, body + CUT_AT)) };
        match by.iter_mut().find(|g| g.0 == s.group) {
            Some(g) => g.1.push(stem),
            None => by.push((s.group, vec![stem])),
        }
        regions.push(Region {
            group: s.group,
            copy: s.copy,
            rect,
            pen: s.pen,
            pen_at: rect.filter(|r| r.width >= PEN_ROOM).map(|r| {
                // Clear of the notes above a selection where there is room, else in its corner.
                let y = if s.lanes.is_some() && r.y > 2.0 * PEN_R { r.y - PEN_R - 1.0 } else { r.y + PEN_IN };
                Point::new(r.x + r.width - PEN_IN, y)
            }),
            added: s.added.iter().filter_map(at).collect(),
            differs: s.differs.iter().filter_map(at).collect(),
            gone: s.gone.iter().filter_map(|n| Some((at(n)?, *n))).collect(),
        });
    }
    let mut seen: Vec<Point> = Vec::new();
    let groups = by
        .into_iter()
        .enumerate()
        .map(|(nth, (_, mut stems))| {
            for s in &mut stems {
                // Side by side in the strip, whatever height they come from.
                let mut foot = Point::new(s.from.x, body);
                links::apart(&mut foot, &mut seen);
                s.from.x = foot.x;
                s.scissors = Some(Point::new(foot.x, body + CUT_AT));
            }
            stems.sort_by(|a, b| a.from.x.total_cmp(&b.from.x));
            Group { stems, y: body + LINE_AT + STAGGER.0 * (nth % STAGGER.1) as f32, nth }
        })
        .collect();
    NoteLinks { regions, groups, accent: Vec::new() }
}

impl NoteLinks {
    pub fn spot_at(&self, p: Point) -> Option<Spot> {
        if let Some(r) = links::scissors_at(&self.groups, p).and_then(|i| self.regions.get(i)) {
            return Some(Spot::Cut(r.group, r.copy));
        }
        self.regions.iter().find(|r| r.pen_at.is_some_and(|q| q.distance(p) <= PEN_R)).map(|r| Spot::Pen(r.group))
    }

    fn ghost_at(&self, p: Point) -> Option<Note> {
        self.regions.iter().flat_map(|r| &r.gone).find(|(r, _)| r.contains(p)).map(|(_, n)| *n)
    }

    /// The copy under `p` (the smallest): its group, its place in it.
    pub fn copy_at(&self, p: Point) -> Option<(u64, usize)> {
        let under = self.regions.iter().filter(|r| r.rect.is_some_and(|x| x.contains(p)));
        under.min_by(|a, b| width(a).total_cmp(&width(b))).map(|r| (r.group, r.copy))
    }

    /// Where `spot` is, for its tooltip (a pen's: the first copy's, or the one under `near`).
    pub fn rect_of(&self, spot: Spot, near: Option<Point>) -> Option<Rectangle> {
        match spot {
            Spot::Cut(g, c) => links::scissors_rect(&self.groups, self.regions.iter().position(|r| (r.group, r.copy) == (g, c))?),
            Spot::Pen(g) => {
                let far = |p: &Point| near.map_or(0.0, |n| n.distance(*p));
                let p = self.regions.iter().filter(|r| r.group == g).filter_map(|r| r.pen_at).min_by(|a, b| far(a).total_cmp(&far(b)))?;
                Some(Rectangle::new(Point::new(p.x - PEN / 2.0, p.y - PEN / 2.0), Size::new(PEN, PEN)))
            }
        }
    }
}

fn width(r: &Region) -> f32 {
    r.rect.map_or(f32::INFINITY, |r| r.width)
}

/// What is under the pointer: a spot, a ghost, the group whose copy it is over.
#[derive(Default)]
pub struct Pointer {
    spot: Option<Spot>,
    ghost: Option<Note>,
    group: Option<u64>,
}

fn grown(r: &Rectangle, by: f32) -> Path {
    Path::rounded_rectangle(Point::new(r.x - by, r.y - by), Size::new((r.width + 2.0 * by).max(1.0), (r.height + 2.0 * by).max(1.0)), 3.0.into())
}

fn stroke(w: f32, c: Color) -> Stroke<'static> {
    Stroke::default().with_width(w).with_color(c)
}

/// A copy's outline, its pen and its own notes' marks.
fn region(f: &mut Frame, r: &Region, lit: bool, hot: Option<Spot>) {
    let ink = |a: f32| fade(theme::text(), a);
    if let Some(x) = &r.rect {
        f.stroke(&grown(x, 0.0), stroke(1.0, ink(if lit { 0.5 } else { 0.22 })));
    }
    for x in &r.added {
        f.stroke(&grown(x, -0.5), stroke(1.5, ink(0.9)));
    }
    for x in &r.differs {
        f.stroke(&grown(x, -0.5), stroke(1.0, ink(0.65)));
        let c = Point::new(x.x + x.width - 1.5, x.y + 1.5);
        f.fill(&Path::circle(c, 3.6), theme::background());
        f.fill(&Path::circle(c, 2.4), ink(1.0));
    }
    for (x, _) in &r.gone {
        f.stroke(&grown(x, -1.5), stroke(1.0, ink(0.38)));
        let (cy, m) = (x.y + x.height / 2.0, 3.0_f32.min(x.width / 4.0));
        f.stroke(&Path::line(Point::new(x.x + m, cy), Point::new(x.x + x.width - m, cy)), stroke(1.0, ink(0.38)));
    }
    if let Some(p) = r.pen_at {
        let over = hot == Some(Spot::Pen(r.group));
        let a = match (r.pen, over, lit) {
            (true, ..) | (_, true, _) => 1.0,
            (_, _, true) => 0.7,
            _ => 0.35,
        };
        // On its own ground: it may sit over notes.
        f.fill(&Path::circle(p, PEN_R), if r.pen { theme::accent() } else { fade(theme::background(), 0.8) });
        let c = if r.pen { theme::on_accent() } else { ink(a) };
        icons::draw_weighted(f, Icon::Pencil, p, PEN, c, 1.2);
    }
}

impl canvas::Program<LinkInput> for NoteLinks {
    type State = Pointer;

    fn update(&self, state: &mut Pointer, event: &Event, bounds: Rectangle, cursor: mouse::Cursor) -> Option<Action<LinkInput>> {
        if self.regions.is_empty() && state.spot.is_none() {
            return None;
        }
        let at = cursor.position_in(bounds);
        match event {
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)) => {
                let p = at?;
                let m = match self.spot_at(p) {
                    Some(s) => LinkInput::Press(s),
                    None => LinkInput::Back(self.ghost_at(p)?),
                };
                Some(Action::publish(m).and_capture())
            }
            Event::Mouse(mouse::Event::CursorMoved { .. } | mouse::Event::CursorLeft) => {
                let (spot, ghost, group) = at.map_or((None, None, None), |p| (self.spot_at(p), self.ghost_at(p), self.copy_at(p).map(|c| c.0)));
                let same = state.spot == spot;
                let redraw = !same || state.group != group;
                *state = Pointer { spot, ghost, group };
                if !same {
                    return Some(Action::publish(LinkInput::Hover(spot)));
                }
                redraw.then(Action::request_redraw)
            }
            _ => None,
        }
    }

    fn draw(&self, state: &Pointer, renderer: &Renderer, _theme: &Theme, bounds: Rectangle, _cursor: mouse::Cursor) -> Vec<Geometry> {
        if self.regions.is_empty() {
            return Vec::new();
        }
        let mut f = Frame::new(renderer, bounds.size());
        let lit = |g: u64, pen: bool| pen || state.group == Some(g) || matches!(state.spot, Some(Spot::Cut(x, _) | Spot::Pen(x)) if x == g);
        for r in &self.regions {
            region(&mut f, r, lit(r.group, r.pen), state.spot);
        }
        let hot = self.regions.iter().position(|r| state.spot == Some(Spot::Cut(r.group, r.copy)));
        for g in &self.groups {
            let of = g.stems.first().and_then(|s| self.regions.get(s.shape));
            let on = of.is_some_and(|r| lit(r.group, r.pen));
            links::draw(&mut f, g, links::line_ink(of.is_some_and(|r| self.accent.contains(&r.group)), on), on, true, hot);
        }
        vec![f.into_geometry()]
    }

    fn mouse_interaction(&self, state: &Pointer, bounds: Rectangle, cursor: mouse::Cursor) -> mouse::Interaction {
        if cursor.is_over(bounds) && (state.spot.is_some() || state.ghost.is_some()) {
            return mouse::Interaction::Pointer;
        }
        mouse::Interaction::default()
    }
}
