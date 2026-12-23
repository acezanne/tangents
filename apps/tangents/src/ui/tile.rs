//! A project's tile: a small honest picture of its arrangement (see `model::preview`) over its
//! name and a line of facts. One component in two densities: a grid tile on the welcome screen
//! and a row in the projects dropdown.

use crate::ui::theme::Typeset as _;
use crate::model::preview::Preview;
use crate::model::strips::VZoom;
use crate::ui::icons::{Icon, icon};
use crate::ui::theme::{self, CAPTION, TEXT_SM, fade, ink};
use iced::widget::canvas::{self, Frame, Geometry, Path, Stroke};
use iced::widget::{column, container, row, space, text};
use iced::{Alignment, Background, Border, Color, Element, Length, Point, Rectangle, Renderer, Shadow, Size, Theme, Vector, mouse};

/// The grid tile's width and its picture's height (2 : 1).
pub const TILE_W: f32 = 236.0;
pub const THUMB_H: f32 = 104.0;
/// Every welcome tile's height (a project's, the new project's, the entries'): a project's
/// picture, its four lines of words and its padding.
pub const GRID_H: f32 = 220.0;
/// Each welcome tile's frame, for the window's tests that measure them.
pub const GRID_ID: &str = "welcome.tile";
/// The dropdown row's picture.
pub const ROW_THUMB: Size = Size::new(112.0, 50.0);

/// The picture of a preview (none yet: an empty field, and `waiting` says why).
pub struct Thumb<'a> {
    pub preview: Option<&'a Preview>,
    /// Dimmed: a damaged project's picture.
    pub dim: bool,
    /// Notes coloured by their pitch class (the app's note colours, as the editors colour them
    /// by note), and canvas shapes along their length by the notes they pass; otherwise, and
    /// for a preview saved without pitch classes, by their track.
    pub by_note: bool,
}

fn color(c: [u8; 3], a: f32) -> Color {
    Color { a, ..crate::ui::theme::track_ink(Color::from_rgb8(c[0], c[1], c[2])) }
}

/// Note `i` of a track's notes `n` as drawn, `a` opaque: by its pitch class's colour (the app's
/// note colours) when `by_note` and the preview has them, else the track's.
pub fn note_ink(n: &crate::model::preview::Notes, i: usize, by_note: bool, a: f32) -> Color {
    match n.pcs.get(i).filter(|_| by_note && n.pcs.len() == n.notes.len()) {
        Some(pc) => Color { a, ..crate::ui::note_colour::of(i32::from(*pc)) },
        None => color(n.color, a),
    }
}

/// How a preview is painted (see [`paint`]).
#[derive(Clone, Copy)]
pub struct Look {
    pub size: Size,
    /// Colours at this strength (dimmed: less than 1).
    pub strength: f32,
    pub by_note: bool,
    /// Which part of its height shows (all of it on a tile).
    pub zoom: VZoom,
}

impl Look {
    /// Where height `y` of the unzoomed picture is.
    fn y(&self, y: f32) -> f32 {
        let h = self.size.height.max(1.0);
        self.zoom.y(1.0 - y / h, h)
    }

    /// A mark's thickness, a little more when zoomed in.
    fn thick(&self, d: f32) -> f32 {
        d * self.zoom.z.sqrt()
    }

    fn x(&self, t: f32) -> f32 {
        t * (self.size.width - 2.0) + 1.0
    }
}

impl<M> canvas::Program<M> for Thumb<'_> {
    type State = ();

    fn draw(&self, _state: &(), renderer: &Renderer, _theme: &Theme, bounds: Rectangle, _cursor: mouse::Cursor) -> Vec<Geometry> {
        let mut f = Frame::new(renderer, bounds.size());
        if let Some(p) = self.preview {
            bar_lines(&mut f, p, bounds.size());
            let strength = if self.dim { 0.35 } else { 1.0 };
            paint(&mut f, p, &Look { size: bounds.size(), strength, by_note: self.by_note, zoom: VZoom::default() });
        }
        vec![f.into_geometry()]
    }
}

/// The bars: a hairline at each (each fourth when they crowd), the first and last brighter, as
/// the editor's grid.
fn bar_lines(f: &mut Frame, p: &Preview, size: Size) {
    let (w, h) = (size.width, size.height);
    let bars = p.bars.max(1);
    let every = (1..).map(|n: u32| 1 << n.min(10)).find(|&e| w / bars as f32 * e as f32 >= 9.0).map_or(1, |e| e / 2).max(1);
    for b in (0..=bars).step_by(every as usize) {
        let x = (b as f32 / bars as f32 * (w - 1.0)).round() + 0.5;
        let a = if b == 0 || b == bars { 0.16 } else { 0.07 };
        f.stroke(&Path::line(Point::new(x, 0.0), Point::new(x, h)), Stroke::default().with_width(1.0).with_color(ink((255.0 * a) as u8)));
    }
}

/// What preview `p` holds over the size of `l`: a tile's picture, and a whole recorded
/// session's (see `model::session_map`).
pub fn paint(f: &mut Frame, p: &Preview, l: &Look) {
    let h = l.size.height;
    let k = l.strength;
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
    let mel_bottom = (h - drum_h - audio_h - pad).max(pad + 8.0);
    let mel = |y: f32| l.y(mel_bottom - y * (mel_bottom - pad));
    // Audio: each clip a quiet block with a bright top edge.
    let mut y0 = h - drum_h - audio_h;
    let lane = if p.audio.is_empty() { 0.0 } else { audio_h / p.audio.len() as f32 };
    for a in &p.audio {
        let (top, bottom) = (l.y(y0 + 1.5), l.y(y0 + 1.5 + (lane - 3.0).max(2.0)));
        for s in &a.spans {
            let at = Point::new(l.x(s[0]), top);
            let w = (s[1] * (l.size.width - 2.0)).max(1.5);
            f.fill_rectangle(at, Size::new(w, bottom - top), color(a.color, 0.22 * k));
            f.fill_rectangle(at, Size::new(w, 1.0), color(a.color, 0.8 * k));
        }
        y0 += lane;
    }
    // Drums: dots on a row per track, each pitch a little higher.
    let mut y0 = h - drum_h;
    let lane = if p.drums.is_empty() { 0.0 } else { drum_h / p.drums.len() as f32 };
    for d in &p.drums {
        let r = l.thick((lane * 0.06).clamp(0.7, 1.6));
        for hit in &d.hits {
            let y = l.y(y0 + lane - 2.5 - hit[1] * (lane - 5.0).max(0.0));
            if y > -r && y < h + r {
                f.fill(&Path::circle(Point::new(l.x(hit[0]), y), r), color(d.color, 0.85 * k));
            }
        }
        y0 += lane;
    }
    // Notes: short bars, by note or by track (see `by_note`).
    let bar = l.thick(1.6);
    for n in &p.notes {
        for (i, v) in n.notes.iter().enumerate() {
            let y = mel(v[2]) - bar / 2.0;
            if y > -bar && y < h {
                f.fill_rectangle(Point::new(l.x(v[0]), y), Size::new((v[1] * (l.size.width - 2.0)).max(1.5), bar), note_ink(n, i, l.by_note, 0.9 * k));
            }
        }
    }
    // Canvas shapes: thin glowing lines.
    for line in &p.lines {
        for (at, ink) in line_runs(line, p.degrees.filter(|_| l.by_note)) {
            let path = Path::new(|b| {
                for (i, pt) in at.iter().enumerate() {
                    let at = Point::new(l.x(pt[0]), mel(pt[1]));
                    if i == 0 { b.move_to(at) } else { b.line_to(at) }
                }
            });
            f.stroke(&path, Stroke::default().with_width(3.0).with_color(fade(ink, 0.14 * k)));
            f.stroke(&path, Stroke::default().with_width(1.2).with_color(fade(ink, 0.95 * k)));
        }
    }
}

/// How finely a line's colour follows its height: this many steps a scale degree.
const COLOUR_STEPS: f32 = 3.0;

/// A shape's line in runs of one colour: by the notes it passes (its degrees over the
/// preview's `degrees`, coloured as the editor's canvas colours them), else all of it the
/// track's.
pub fn line_runs(line: &crate::model::preview::Line, degrees: Option<[f32; 2]>) -> Vec<(Vec<[f32; 2]>, Color)> {
    if line.points.len() < 2 {
        return Vec::new();
    }
    let (Some([base, span]), Some((root, steps))) = (degrees, &line.scale) else {
        return vec![(line.points.clone(), color(line.color, 1.0))];
    };
    if steps.is_empty() {
        return vec![(line.points.clone(), color(line.color, 1.0))];
    }
    let scale = crate::model::render::ScaleMap { root: *root, steps: steps.clone() };
    let step_of = |y: f32| ((base + y * span) * COLOUR_STEPS).round() as i64;
    let mut inks: std::collections::HashMap<i64, Color> = std::collections::HashMap::new();
    let mut out: Vec<(Vec<[f32; 2]>, i64)> = Vec::new();
    for w in line.points.windows(2) {
        let (a, b) = (w[0], w[1]);
        let n = (step_of(b[1]) - step_of(a[1])).unsigned_abs().clamp(1, 96) as usize;
        let at = |i: usize| {
            let t = i as f32 / n as f32;
            [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t]
        };
        for i in 0..n {
            let (p, q) = (at(i), at(i + 1));
            let c = step_of(f32::midpoint(p[1], q[1]));
            match out.last_mut() {
                Some((run, own)) if *own == c => run.push(q),
                _ => out.push((vec![p, q], c)),
            }
        }
    }
    out.into_iter()
        .map(|(run, c)| {
            let ink = *inks.entry(c).or_insert_with(|| crate::ui::note_colour::at_degree(&scale, (c as f32 / COLOUR_STEPS).into()));
            (run, ink)
        })
        .collect()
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

/// How much of the backdrop the welcome tiles' glass hides at its top and bottom (0 … 1): the
/// glow and the wordmark behind show through the rest, dimmed. At 0.78 and more the primary
/// text keeps 4.5 : 1 even over pure white behind (see the tests).
pub const GLASS_TOP: f32 = 0.78;
pub const GLASS_BOTTOM: f32 = 0.86;

/// The glass of a welcome tile at its top and bottom edge: the ground tinted dark (in the dark
/// theme; a pale wash on paper), a little lighter at the top, partly transparent. `lit`: how
/// much brighter (hover, the keyboard's highlight, a press).
pub fn glass_fill(lit: f32) -> (Color, Color) {
    let bg = theme::background();
    let (top, bottom) = if theme::is_dark() { (0.07, 0.0) } else { (0.55, 0.30) };
    let lift = |k: f32, a: f32| Color { a, ..theme::mix(bg, Color::WHITE, (k + lit).min(1.0)) };
    (lift(top, GLASS_TOP), lift(bottom, GLASS_BOTTOM))
}

/// The tile's frame as the welcome screen draws it ([`glass`]) or the dropdown ([`frame`]).
pub fn skin(grid: bool, focused: bool, current: bool) -> impl Fn(&Theme, iced::widget::button::Status) -> iced::widget::button::Style {
    let (a, b) = (glass(focused, current), frame(focused, current));
    move |t, s| if grid { a(t, s) } else { b(t, s) }
}

/// A welcome tile: dark tinted glass. A faux one (nothing can be blurred behind it): a partly
/// transparent tint over the glow and the wordmark, a vertical gradient lighter at the top, a
/// hairline edge (its brighter top is [`glint`]) and a soft drop shadow. Hover lights it.
pub fn glass(focused: bool, current: bool) -> impl Fn(&Theme, iced::widget::button::Status) -> iced::widget::button::Style {
    use iced::widget::button::Status;
    move |_, status| {
        let hot = matches!(status, Status::Hovered | Status::Pressed);
        let lit = match status {
            Status::Pressed => 0.16,
            _ if hot || focused => 0.07,
            _ => 0.0,
        };
        let (top, bottom) = glass_fill(lit);
        let gradient = iced::gradient::Linear::new(iced::Radians(std::f32::consts::FRAC_PI_2)).add_stop(0.0, top).add_stop(1.0, bottom);
        let edge = if focused {
            theme::accent()
        } else if current {
            fade(theme::accent(), 0.45)
        } else if hot {
            ink(60)
        } else {
            ink(16)
        };
        let shade = if focused { fade(theme::accent(), 0.35) } else { Color::from_rgba(0.0, 0.0, 0.0, if theme::is_dark() { 0.38 } else { 0.14 }) };
        iced::widget::button::Style {
            background: Some(Background::Gradient(iced::Gradient::Linear(gradient))),
            text_color: theme::text(),
            border: Border { color: edge, width: if focused { 1.5 } else { 1.0 }, radius: RADIUS.into() },
            shadow: Shadow { color: shade, offset: if focused { Vector::ZERO } else { Vector::new(0.0, 5.0) }, blur_radius: if focused { 14.0 } else { 16.0 } },
            snap: true,
        }
    }
}

/// The bright line along a glass tile's top, just inside its border: it fades out towards the
/// corners, so the sides and the bottom keep the plain hairline. Laid over the tile.
pub fn glint<'a, M: 'a>() -> Element<'a, M> {
    let strength = if theme::is_dark() { 0.42 } else { 0.95 };
    let line = iced::gradient::Linear::new(iced::Radians(0.0))
        .add_stop(0.0, fade(Color::WHITE, 0.0))
        .add_stop(0.5, fade(Color::WHITE, strength))
        .add_stop(1.0, fade(Color::WHITE, 0.0));
    let line = container(space()).width(Length::Fill).height(1).style(move |_: &Theme| container::Style {
        background: Some(Background::Gradient(iced::Gradient::Linear(line))),
        ..container::Style::default()
    });
    container(line).width(Length::Fill).padding(iced::Padding { top: 1.0, left: RADIUS, right: RADIUS, bottom: 0.0 }).into()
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

#[cfg(test)]
mod glass_tests {
    use super::*;

    /// `over` seen through `glass` (a colour with alpha) onto `behind`.
    fn through(glass: Color, behind: Color) -> Color {
        theme::mix(behind, Color { a: 1.0, ..glass }, glass.a)
    }

    #[test]
    fn the_text_reads_on_the_glass_over_the_brightest_backdrop_in_both_themes() {
        for dark in [true, false] {
            theme::install(if dark { theme::Palette::DARK } else { theme::Palette::LIGHT });
            // The worst a tile can sit over: for the light ink, pure white behind (a wordmark
            // stroke); for the dark ink, pure black. Hover lights the glass a little more.
            let behind = if dark { Color::WHITE } else { Color::BLACK };
            for lit in [0.0, 0.07, 0.16] {
                let (top, bottom) = glass_fill(lit);
                for g in [top, bottom] {
                    let seen = through(g, behind);
                    let c = theme::contrast(theme::text(), seen);
                    eprintln!("{} lit {lit}: primary {c:.2} dim {:.2}", if dark { "dark" } else { "light" }, theme::contrast(through(theme::text_dim(), seen), seen));
                    assert!(c >= 4.5, "primary text over the glass: {c:.2}");
                }
            }
        }
        theme::install(theme::Palette::DARK);
    }

    #[test]
    fn the_glass_is_lighter_at_the_top_and_partly_transparent() {
        for dark in [true, false] {
            theme::install(if dark { theme::Palette::DARK } else { theme::Palette::LIGHT });
            let (top, bottom) = glass_fill(0.0);
            assert!(top.a < 1.0 && bottom.a < 1.0 && top.a < bottom.a);
            assert!(top.r + top.g + top.b > bottom.r + bottom.g + bottom.b);
        }
        theme::install(theme::Palette::DARK);
    }
}
