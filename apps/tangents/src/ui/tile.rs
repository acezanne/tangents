//! A project's tile: a small honest picture of its arrangement (see `model::preview`) over its
//! name and a line of facts. One component in two densities: a grid tile on the welcome screen
//! and a row in the projects dropdown.

use crate::ui::theme::Typeset as _;
use crate::model::preview::Preview;
use crate::ui::icons::{Icon, icon};
use crate::ui::theme::{self, CAPTION, TEXT_SM, fade, ink};
use iced::widget::canvas::{self, Frame, Geometry, Path, Stroke};
use iced::widget::{column, container, row, space, text};
use iced::{Alignment, Background, Border, Color, Element, Length, Point, Rectangle, Renderer, Shadow, Size, Theme, Vector, mouse};

/// The grid tile's width and its picture's height (2 : 1).
pub const TILE_W: f32 = 236.0;
pub const THUMB_H: f32 = 104.0;
/// The dropdown row's picture.
pub const ROW_THUMB: Size = Size::new(112.0, 50.0);

/// The picture of a preview (none yet: an empty field, and `waiting` says why).
pub struct Thumb<'a> {
    pub preview: Option<&'a Preview>,
    /// Dimmed: a damaged project's picture.
    pub dim: bool,
}

fn color(c: [u8; 3], a: f32) -> Color {
    Color { a, ..crate::ui::theme::track_ink(Color::from_rgb8(c[0], c[1], c[2])) }
}

impl<M> canvas::Program<M> for Thumb<'_> {
    type State = ();

    fn draw(&self, _state: &(), renderer: &Renderer, _theme: &Theme, bounds: Rectangle, _cursor: mouse::Cursor) -> Vec<Geometry> {
        let mut f = Frame::new(renderer, bounds.size());
        let (w, h) = (bounds.width, bounds.height);
        let k = if self.dim { 0.35 } else { 1.0 };
        let Some(p) = self.preview else {
            return vec![f.into_geometry()];
        };
        // The bars: a hairline at each (each fourth when they crowd), the first and last
        // brighter, as the editor's grid.
        let bars = p.bars.max(1);
        let every = (1..).map(|n: u32| 1 << n.min(10)).find(|&e| w / bars as f32 * e as f32 >= 9.0).map_or(1, |e| e / 2).max(1);
        for b in (0..=bars).step_by(every as usize) {
            let x = (b as f32 / bars as f32 * (w - 1.0)).round() + 0.5;
            let a = if b == 0 || b == bars { 0.16 } else { 0.07 };
            f.stroke(&Path::line(Point::new(x, 0.0), Point::new(x, h)), Stroke::default().with_width(1.0).with_color(ink((255.0 * a) as u8)));
        }
        // Bands from the bottom: a row per drum track, a strip per audio track, the rest melodic.
        let pad = 4.0;
        // Drums alone take the height.
        let melodic = !p.lines.is_empty() || !p.notes.is_empty();
        let drum_h = match (p.drums.is_empty(), melodic || !p.audio.is_empty()) {
            (true, _) => 0.0,
            (false, true) => (h * 0.32).min(10.0 * p.drums.len() as f32 + 4.0),
            (false, false) => (h - 2.0 * pad).min(28.0 * p.drums.len() as f32 + 4.0),
        };
        let audio_h = if p.audio.is_empty() { 0.0 } else { (h * 0.22).min(8.0 * p.audio.len() as f32 + 2.0) };
        let mel_top = pad;
        let mel_bottom = (h - drum_h - audio_h - pad).max(mel_top + 8.0);
        let mel = |y: f32| mel_bottom - y * (mel_bottom - mel_top);
        let x = |t: f32| t * (w - 2.0) + 1.0;
        // Audio: each clip a quiet block with a bright top edge.
        let mut y0 = h - drum_h - audio_h;
        let lane = if p.audio.is_empty() { 0.0 } else { audio_h / p.audio.len() as f32 };
        for a in &p.audio {
            for s in &a.spans {
                let r = Rectangle { x: x(s[0]), y: y0 + 1.5, width: (s[1] * (w - 2.0)).max(1.5), height: (lane - 3.0).max(2.0) };
                f.fill_rectangle(r.position(), r.size(), color(a.color, 0.22 * k));
                f.fill_rectangle(r.position(), Size::new(r.width, 1.0), color(a.color, 0.8 * k));
            }
            y0 += lane;
        }
        // Drums: dots on a row per track, each pitch a little higher.
        let mut y0 = h - drum_h;
        let lane = if p.drums.is_empty() { 0.0 } else { drum_h / p.drums.len() as f32 };
        for d in &p.drums {
            let r = (lane * 0.06).clamp(0.7, 1.6);
            for hit in &d.hits {
                let y = y0 + lane - 2.5 - hit[1] * (lane - 5.0).max(0.0);
                f.fill(&Path::circle(Point::new(x(hit[0]), y), r), color(d.color, 0.85 * k));
            }
            y0 += lane;
        }
        // Notes: short bars.
        for n in &p.notes {
            for v in &n.notes {
                let r = Rectangle { x: x(v[0]), y: mel(v[2]) - 0.8, width: (v[1] * (w - 2.0)).max(1.5), height: 1.6 };
                f.fill_rectangle(r.position(), r.size(), color(n.color, 0.9 * k));
            }
        }
        // Canvas shapes: thin glowing lines.
        for l in &p.lines {
            if l.points.len() < 2 {
                continue;
            }
            let path = Path::new(|b| {
                for (i, pt) in l.points.iter().enumerate() {
                    let at = Point::new(x(pt[0]), mel(pt[1]));
                    if i == 0 { b.move_to(at) } else { b.line_to(at) }
                }
            });
            f.stroke(&path, Stroke::default().with_width(3.0).with_color(color(l.color, 0.14 * k)));
            f.stroke(&path, Stroke::default().with_width(1.2).with_color(color(l.color, 0.95 * k)));
        }
        vec![f.into_geometry()]
    }
}

/// What a tile shows.
pub struct Face {
    pub name: String,
    /// "124 bpm · a minor · 8 bars".
    pub facts: String,
    /// "2 h ago".
    pub when: String,
    /// Track counts: canvas, piano roll, drums, audio.
    pub counts: [u16; 4],
    /// Files made from it (mixdowns; see `model::artifacts`): a disc and the number after the
    /// track counts, none at 0.
    pub artifacts: u16,
    /// Why it cannot be opened (a damaged project), or audio that is missing.
    pub warning: Option<String>,
    pub damaged: bool,
    /// The open project.
    pub current: bool,
}

/// A tile's corner radius.
pub const RADIUS: f32 = 10.0;

/// The tile's frame: quiet; lit by hover; the keyboard's highlight an accent edge with a soft
/// glow; the open project a fine accent line.
pub fn frame(focused: bool, current: bool) -> impl Fn(&Theme, iced::widget::button::Status) -> iced::widget::button::Style {
    use iced::widget::button::Status;
    move |_, status| {
        let hot = matches!(status, Status::Hovered | Status::Pressed);
        let fill = match status {
            Status::Pressed => ink(20),
            _ if hot || focused => ink(10),
            _ => ink(4),
        };
        let edge = if focused {
            theme::accent()
        } else if current {
            fade(theme::accent(), 0.45)
        } else if hot {
            ink(60)
        } else {
            ink(22)
        };
        iced::widget::button::Style {
            background: Some(Background::Color(fill)),
            text_color: theme::text(),
            border: Border { color: edge, width: if focused { 1.5 } else { 1.0 }, radius: RADIUS.into() },
            shadow: if focused { Shadow { color: fade(theme::accent(), 0.35), offset: Vector::ZERO, blur_radius: 14.0 } } else { Shadow::default() },
            snap: true,
        }
    }
}

/// The track counts as glyph and number pairs (kinds with none left out).
pub fn counts<'a, M: 'a>(c: [u16; 4], ink: Color) -> Element<'a, M> {
    let kinds = [Icon::Canvas, Icon::Keys, Icon::Pads, Icon::Wave];
    let mut r = row![].spacing(9).align_y(Alignment::Center);
    for (n, glyph) in c.iter().zip(kinds) {
        if *n > 0 {
            r = r.push(row![icon(glyph, 13.0, ink), text(n.to_string()).type_size(CAPTION).color(ink)].spacing(2).align_y(Alignment::Center));
        }
    }
    r.into()
}

/// The files made from a project: a disc and their number, set apart from the track counts
/// (nothing at 0; the tile's tooltip says what they are, "2 mixdowns").
pub fn made<'a, M: 'a>(n: u16, ink: Color) -> Element<'a, M> {
    if n == 0 {
        return space().width(0).into();
    }
    row![icon(Icon::Mixdown, 13.0, ink), text(n.to_string()).type_size(CAPTION).color(ink)].spacing(2).align_y(Alignment::Center).into()
}

/// The name, cut at the end with an ellipsis past `max` characters.
pub fn short(name: &str, max: usize) -> String {
    if name.chars().count() <= max {
        return name.to_string();
    }
    let mut s: String = name.chars().take(max.saturating_sub(1)).collect();
    s = s.trim_end().to_string();
    s.push('…');
    s
}

/// A family of versions drawn small: each version a dot, lines from each to the versions made
/// from it (down, then across), one dot lit (the tile's own). Tree order: see `model::family`.
pub struct FamilyGlyph {
    /// Each node's depth and its parent's index.
    pub nodes: Vec<(usize, Option<usize>)>,
    pub lit: usize,
}

/// The glyph's steps: across per generation, down per version (squeezed into `HEIGHT`).
const GLYPH_DX: f32 = 7.0;
const GLYPH_DY: f32 = 5.0;
pub const GLYPH_H: f32 = 16.0;

impl FamilyGlyph {
    pub fn width(&self) -> f32 {
        let deepest = self.nodes.iter().map(|n| n.0).max().unwrap_or(0);
        deepest as f32 * GLYPH_DX + 6.0
    }

    fn at(&self, i: usize) -> Point {
        let n = self.nodes.len().max(2) - 1;
        let dy = GLYPH_DY.min((GLYPH_H - 5.0) / n as f32);
        let depth = self.nodes.get(i).map_or(0, |n| n.0);
        Point::new(3.0 + depth as f32 * GLYPH_DX, 2.5 + i as f32 * dy)
    }

    pub fn view<'a, M: 'a>(self) -> Element<'a, M> {
        let w = self.width();
        canvas::Canvas::new(self).width(w).height(GLYPH_H).into()
    }
}

impl<M> canvas::Program<M> for FamilyGlyph {
    type State = ();

    fn draw(&self, _: &(), renderer: &Renderer, _: &Theme, bounds: Rectangle, _: mouse::Cursor) -> Vec<Geometry> {
        let mut f = Frame::new(renderer, bounds.size());
        let lines = Path::new(|b| {
            for (i, (_, parent)) in self.nodes.iter().enumerate() {
                if let Some(p) = parent {
                    let (a, z) = (self.at(*p), self.at(i));
                    b.move_to(a);
                    b.line_to(Point::new(a.x, z.y));
                    b.line_to(z);
                }
            }
        });
        f.stroke(&lines, Stroke::default().with_width(1.0).with_color(ink(70)));
        for i in 0..self.nodes.len() {
            let lit = i == self.lit;
            let dot = Path::circle(self.at(i), if lit { 2.3 } else { 1.6 });
            f.fill(&dot, if lit { theme::accent() } else { ink(150) });
        }
        vec![f.into_geometry()]
    }
}

/// The edge of a tile behind a tile: a family's versions folded under the one standing for it.
/// Drawn over the tile's corner area: its right and bottom edges, `STACK` beyond the tile's.
pub struct StackEdge;

/// How far the folded versions peek out.
pub const STACK: f32 = 4.0;

impl<M> canvas::Program<M> for StackEdge {
    type State = ();

    fn draw(&self, _: &(), renderer: &Renderer, _: &Theme, bounds: Rectangle, _: mouse::Cursor) -> Vec<Geometry> {
        let mut f = Frame::new(renderer, bounds.size());
        let (w, h, r) = (bounds.width - 0.5, bounds.height - 0.5, 10.0);
        let edge = Path::new(|b| {
            b.move_to(Point::new(w, STACK + r + 4.0));
            b.line_to(Point::new(w, h - r));
            b.arc_to(Point::new(w, h), Point::new(w - r, h), r);
            b.line_to(Point::new(STACK + r + 4.0, h));
        });
        f.stroke(&edge, Stroke::default().with_width(1.0).with_color(ink(34)));
        vec![f.into_geometry()]
    }
}

/// The face's words under (grid) or beside (row) the picture, and a line of its own under them
/// (a version's lineage).
pub fn words<'a, M: 'a>(face: &Face, max_name: usize, extra: Option<Element<'a, M>>) -> Element<'a, M> {
    let dim = face.damaged;
    let name_ink = if dim { theme::text_dim() } else { theme::text() };
    let mut name = row![text(short(&face.name, max_name)).type_size(TEXT_SM + 1.0).color(name_ink).wrapping(text::Wrapping::None)]
        .spacing(6)
        .align_y(Alignment::Center);
    if face.current {
        name = name.push(container(space()).width(5).height(5).style(|_: &Theme| container::Style {
            background: Some(Background::Color(theme::accent())),
            border: Border { radius: 3.0.into(), ..Border::default() },
            ..container::Style::default()
        }));
    }
    let facts = text(face.facts.clone()).type_size(CAPTION).color(theme::text_dim()).wrapping(text::Wrapping::None);
    let mut last =
        row![counts(face.counts, theme::text_dim()), made(face.artifacts, theme::text_dim()), space().width(Length::Fill), text(face.when.clone()).type_size(CAPTION).color(theme::text_dim())]
            .spacing(6)
            .align_y(Alignment::Center);
    if let Some(w) = &face.warning {
        last = row![text(format!("! {w}")).type_size(CAPTION).color(theme::error()).wrapping(text::Wrapping::None), space().width(Length::Fill)]
            .push(text(face.when.clone()).type_size(CAPTION).color(theme::text_dim()))
            .align_y(Alignment::Center);
    }
    let mut c = column![name, facts, last].spacing(3).width(Length::Fill);
    if let Some(e) = extra {
        c = c.push(e);
    }
    c.into()
}
