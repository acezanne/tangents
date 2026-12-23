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

/// The grid tile's width.
pub const TILE_W: f32 = 249.0;
/// Each half's height of a grid tile: the picture above, the words below (five lines and their
/// padding).
pub const HALF_H: f32 = 124.0;
/// Every welcome tile's height (a project's, the new project's, the entries').
pub const GRID_H: f32 = 2.0 * HALF_H;
/// The padding round a tile's words.
pub const WORDS_PAD: f32 = 13.0;
/// The tile's hairline edge: the picture reaches to it, on three sides.
pub const EDGE: f32 = 1.0;
/// The picture's size in a card of the project panel (a tile with its picture inset).
pub const CARD_THUMB: Size = Size::new(218.0, 104.0);
/// The badges on a grid tile's picture (its tempo, when it was changed): how far in from the
/// tile's edge, and how high.
pub const BADGE_IN: f32 = 7.0;
pub const BADGE_H: f32 = 18.0;
/// Where a grid tile's picture begins, from its top: under the badges.
pub const THUMB_TOP: f32 = BADGE_IN + BADGE_H + 3.0;
/// How much of the root key's colour is in the ground behind a project's picture.
pub const TINT: f32 = 0.08;
/// Each welcome tile's frame, for the window's tests that measure them.
pub const GRID_ID: &str = "welcome.tile";
/// The dropdown row's picture.
pub const ROW_THUMB: Size = Size::new(112.0, 50.0);

/// The picture of a preview (none yet: an empty field).
#[derive(Default)]
pub struct Thumb<'a> {
    pub preview: Option<&'a Preview>,
    /// Dimmed: a damaged project's picture.
    pub dim: bool,
    /// Notes coloured by their pitch class (the app's note colours, as the editors colour them
    /// by note), and canvas shapes along their length by the notes they pass; otherwise, and
    /// for a preview saved without pitch classes, by their track.
    pub by_note: bool,
    /// The top corners' radius where the picture fills a tile's top half to its edges (0: it has
    /// a frame of its own): nothing is drawn outside them, and the first and last bar's lines
    /// are left to the tile's edge.
    pub corner: f32,
    /// The picture reaches the tile's sides (but not its corners): the first and last bar's lines
    /// are left to the tile's edge.
    pub flush: bool,
    /// The notes' colour when not by note, in place of their track's (a library piece's, which
    /// has no track).
    pub ink: Option<Color>,
    /// A place across it (0 … 1) marked with a hairline and a dot (where a search matched).
    pub mark: Option<f32>,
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
    /// See [`Thumb::corner`] and [`Thumb::ink`].
    pub corner: f32,
    pub ink: Option<Color>,
}

/// How far in from the side a round corner of radius `r` starts at `y` from the top.
pub fn corner_inset(r: f32, y: f32) -> f32 {
    if y >= r { 0.0 } else { r - (r * r - (r - y.max(0.0)).powi(2)).max(0.0).sqrt() }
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

    /// `x` at height `y`, kept `m` inside the round top corners.
    fn inside(&self, x: f32, y: f32, m: f32) -> f32 {
        let i = corner_inset(self.corner, y);
        if i <= 0.0 { x } else { x.clamp(i + m, (self.size.width - i - m).max(i + m)) }
    }

    /// A bar from `t`, `len` long (both 0 … 1), at height `y`: its left and width, inside the
    /// corners.
    fn bar(&self, t: f32, len: f32, y: f32) -> (f32, f32) {
        let x = self.x(t);
        let end = x + (len * (self.size.width - 2.0)).max(1.5);
        let (a, b) = (self.inside(x, y, 0.0), self.inside(end, y, 0.0));
        (a, b - a)
    }
}

impl<M> canvas::Program<M> for Thumb<'_> {
    type State = ();

    fn draw(&self, _state: &(), renderer: &Renderer, _theme: &Theme, bounds: Rectangle, _cursor: mouse::Cursor) -> Vec<Geometry> {
        let mut f = Frame::new(renderer, bounds.size());
        if let Some(p) = self.preview {
            bar_lines(&mut f, p, bounds.size(), self.flush || self.corner > 0.0);
            let strength = if self.dim { 0.35 } else { 1.0 };
            paint(&mut f, p, &Look { size: bounds.size(), strength, by_note: self.by_note, zoom: VZoom::default(), corner: self.corner, ink: self.ink });
        }
        if let Some(a) = self.mark {
            let (w, h) = (bounds.width, bounds.height);
            // (The dot keeps clear of the round corners.)
            let x = (a * w).clamp(1.0, w - 1.0);
            f.fill_rectangle(Point::new(x - 0.5, corner_inset(self.corner, x.min(w - x))), Size::new(1.0, h), fade(theme::text(), 0.85));
            f.fill(&Path::circle(Point::new(x.clamp(self.corner.max(2.5), w - self.corner.max(2.5)), 3.5), 2.5), theme::text());
        }
        vec![f.into_geometry()]
    }
}

/// The bars: a hairline at each (each fourth when they crowd), the first and last brighter, as
/// the editor's grid. `edge`: the tile's own edge stands for the first and the last.
fn bar_lines(f: &mut Frame, p: &Preview, size: Size, edge: bool) {
    let (w, h) = (size.width, size.height);
    let bars = p.bars.max(1);
    let every = (1..).map(|n: u32| 1 << n.min(10)).find(|&e| w / bars as f32 * e as f32 >= 9.0).map_or(1, |e| e / 2).max(1);
    for b in (0..=bars).step_by(every as usize).filter(|b| !edge || (*b > 0 && *b < bars)) {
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
            let (x, w) = l.bar(s[0], s[1], top);
            let at = Point::new(x, top);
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
                f.fill(&Path::circle(Point::new(l.inside(l.x(hit[0]), y, r), y), r), color(d.color, 0.85 * k));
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
                let (x, w) = l.bar(v[0], v[1], y);
                let ink = l.ink.filter(|_| !l.by_note).map_or_else(|| note_ink(n, i, l.by_note, 0.9 * k), |c| fade(c, 0.9 * k));
                f.fill_rectangle(Point::new(x, y), Size::new(w, bar), ink);
            }
        }
    }
    // Canvas shapes: thin glowing lines.
    for line in &p.lines {
        for (at, ink) in line_runs(line, p.degrees.filter(|_| l.by_note)) {
            let path = Path::new(|b| {
                for (i, pt) in at.iter().enumerate() {
                    let y = mel(pt[1]);
                    let at = Point::new(l.inside(l.x(pt[0]), y, 1.0), y);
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
    /// "124 bpm" (none: a project that cannot be read).
    pub bpm: Option<String>,
    /// "a minor · 8 bars".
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

/// A ground lit by `lit` (hover, the keyboard's highlight, a press), as opaque as it was.
fn lift(c: Color, lit: f32) -> Color {
    Color { a: c.a, ..theme::mix(c, Color::WHITE, lit) }
}

/// The two grounds of a tile in halves, top and bottom: the picture's on the secondary
/// background, the words' on the panels' (see `theme::tile_secondary`).
pub fn grounds(lit: f32) -> (Color, Color) {
    (lift(theme::tile_secondary(), lit), lift(theme::tile_panel(), lit))
}

/// The ground behind a project's picture: the secondary background, faintly in its root key's
/// colour (`tint`; none: its key is not known), as opaque as it was.
pub fn tinted(ground: Color, tint: Option<Color>) -> Color {
    tint.map_or(ground, |t| Color { a: ground.a, ..theme::mix(ground, t, TINT) })
}

/// The colour of a project's root key, as notes of that pitch are coloured in the note colours
/// chosen (`key`: "a minor", as a preview has it).
pub fn root_colour(key: &str) -> Option<Color> {
    crate::model::scales::parse_key(key).map(|(root, _)| crate::ui::note_colour::of(i32::from(root)))
}

/// A tile's frame over `ground`: a hairline edge, lit by hover, the keyboard's highlight an
/// accent edge with a soft glow, the open project a fine accent line; `shadow`: a soft one under
/// it.
fn framed(ground: Background, focused: bool, current: bool, hot: bool, shadow: bool) -> iced::widget::button::Style {
    let edge = if focused {
        theme::accent()
    } else if current {
        fade(theme::accent(), 0.45)
    } else if hot {
        ink(60)
    } else {
        ink(16)
    };
    let shadow = if focused {
        Shadow { color: fade(theme::accent(), 0.35), offset: Vector::ZERO, blur_radius: 14.0 }
    } else if shadow {
        let k = if theme::is_dark() { 0.38 } else { 0.14 };
        Shadow { color: Color::from_rgba(0.0, 0.0, 0.0, k), offset: Vector::new(0.0, 5.0), blur_radius: 16.0 }
    } else {
        Shadow::default()
    };
    iced::widget::button::Style {
        background: Some(ground),
        text_color: theme::text(),
        border: Border { color: edge, width: if focused { 1.5 } else { EDGE }, radius: RADIUS.into() },
        shadow,
        snap: true,
    }
}

/// How lit a tile is, and whether by the pointer.
fn lit(status: iced::widget::button::Status, focused: bool) -> (f32, bool) {
    use iced::widget::button::Status;
    match status {
        Status::Pressed => (0.12, true),
        Status::Hovered => (0.05, true),
        _ => (if focused { 0.05 } else { 0.0 }, false),
    }
}

/// A tile in halves (every tile on the welcome screen, a piece's in the piano room's library).
pub fn halves_skin(focused: bool, current: bool, shadow: bool) -> impl Fn(&Theme, iced::widget::button::Status) -> iced::widget::button::Style {
    project_skin(focused, current, shadow, None)
}

/// The same with the picture's ground tinted (see [`tinted`]).
pub fn project_skin(focused: bool, current: bool, shadow: bool, tint: Option<Color>) -> impl Fn(&Theme, iced::widget::button::Status) -> iced::widget::button::Style {
    move |_, status| {
        let (l, hot) = lit(status, focused);
        let (top, bottom) = grounds(l);
        framed(Background::Gradient(iced::Gradient::Linear(theme::step_down(0.5, tinted(top, tint), bottom))), focused, current, hot, shadow)
    }
}

/// A tile's inside in halves, each `half` high: the picture to the tile's edge on three sides,
/// the words padded under it. In a button with no padding, `2 * half` high, on
/// [`halves_skin`]'s grounds.
pub fn halves<'a, M: 'a>(picture: impl Into<Element<'a, M>>, words: impl Into<Element<'a, M>>, half: f32) -> Element<'a, M> {
    let top = container(picture).width(Length::Fill).height(half).padding(iced::Padding { top: EDGE, left: EDGE, right: EDGE, bottom: 0.0 });
    column![top, container(words).width(Length::Fill).height(half).padding(WORDS_PAD)].into()
}

/// A badge over a picture: a small pill of the panels' ground, translucent.
pub fn badge<'a, M: 'a>(words: String) -> Element<'a, M> {
    let t = text(words).type_size(CAPTION).color(theme::text()).wrapping(text::Wrapping::None);
    container(t).height(BADGE_H).padding([0, 7]).align_y(Alignment::Center).style(badge_ground).into()
}

/// A badge's ground (the buttons over a picture stand on it too).
pub fn badge_ground(_: &Theme) -> container::Style {
    container::Style {
        background: Some(Background::Color(fade(theme::panel_ground(), BADGE_ALPHA))),
        border: Border { color: ink(16), width: 1.0, radius: (BADGE_H / 2.0).into() },
        ..container::Style::default()
    }
}
/// How opaque a badge's ground is.
pub const BADGE_ALPHA: f32 = 0.8;

/// A project's top half: its picture under a little room, its tempo in a badge at the top left,
/// when it was changed at the top right.
pub fn thumb<'a, M: 'a>(picture: impl Into<Element<'a, M>>, face: &Face) -> Element<'a, M> {
    let picture = container(picture).width(Length::Fill).height(Length::Fill).padding(iced::Padding { top: THUMB_TOP - EDGE, ..iced::Padding::ZERO });
    let bpm = face.bpm.clone().map_or_else(|| space().width(0).into(), badge);
    let badges = row![bpm, space().width(Length::Fill), badge(face.when.clone())];
    iced::widget::stack![picture, container(badges).padding(BADGE_IN - EDGE)].into()
}

/// The radius of a picture's top corners inside the tile's edge.
pub const CORNER: f32 = RADIUS - EDGE;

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

/// A line of words in the middle of a tile's width.
pub fn centred<'a, M: 'a>(e: impl Into<Element<'a, M>>) -> Element<'a, M> {
    container(e).center_x(Length::Fill).into()
}

/// A project's name, the open one's with a dot.
fn name_row<'a, M: 'a>(face: &Face, max_name: usize) -> Element<'a, M> {
    let mut name = row![name_line(&face.name, max_name, if face.damaged { theme::text_dim() } else { theme::text() })].spacing(6).align_y(Alignment::Center);
    if face.current {
        name = name.push(container(space()).width(5).height(5).style(|_: &Theme| container::Style {
            background: Some(Background::Color(theme::accent())),
            border: Border { radius: 3.0.into(), ..Border::default() },
            ..container::Style::default()
        }));
    }
    name.into()
}

fn warning_line<'a, M: 'a>(w: &str) -> Element<'a, M> {
    text(format!("! {w}")).type_size(CAPTION).color(theme::error()).wrapping(text::Wrapping::None).into()
}

/// A grid tile's bottom half: its lines of text centred (the name, the facts, a version's
/// `lineage`, a warning), and at the foot, from the left, its rows of counters, two at most: the
/// recorded `sessions`, the tracks. For a `family` its line is one of the two, and the sessions
/// stand at the end of the tracks'.
pub fn grid_words<'a, M: 'a>(face: &Face, max_name: usize, lineage: Option<Element<'a, M>>, family: bool, sessions: Option<Element<'a, M>>) -> Element<'a, M> {
    let (text_line, row_line) = if family { (None, lineage) } else { (lineage.map(centred), None) };
    let (chip, sessions) = if family { (sessions, None) } else { (None, sessions) };
    let last = match &face.warning {
        Some(w) => centred(container(warning_line(w)).clip(true)),
        None => row![counts(face.counts, theme::text_dim()), made(face.artifacts, theme::text_dim()), space().width(Length::Fill)].push(chip).spacing(9).align_y(Alignment::Center).into(),
    };
    let top = [centred(name_row(face, max_name)), centred(facts_line(face.facts.clone()))].into_iter().chain(text_line);
    lines(top.chain([space().height(Length::Fill).into()]).chain(row_line).chain(sessions).chain([last]))
}

/// The face's words beside (a row) or under (a card) the picture, and a line of its own under
/// them (a version's lineage).
pub fn words<'a, M: 'a>(face: &Face, max_name: usize, extra: Option<Element<'a, M>>) -> Element<'a, M> {
    let facts = facts_line(face.bpm.iter().chain([&face.facts]).cloned().collect::<Vec<_>>().join(" · "));
    let mut last =
        row![counts(face.counts, theme::text_dim()), made(face.artifacts, theme::text_dim()), space().width(Length::Fill), when_text(face.when.clone())]
            .spacing(6)
            .align_y(Alignment::Center);
    if let Some(w) = &face.warning {
        last = row![warning_line(w), space().width(Length::Fill)]
            .push(when_text(face.when.clone()))
            .align_y(Alignment::Center);
    }
    lines([name_row(face, max_name), facts, last.into()].into_iter().chain(extra))
}

/// A tile's lines of words, one under the other, over its width.
pub fn lines<'a, M: 'a>(all: impl IntoIterator<Item = Element<'a, M>>) -> Element<'a, M> {
    all.into_iter().fold(iced::widget::Column::new().spacing(3).width(Length::Fill), iced::widget::Column::push).into()
}

/// A tile's name (cut at `max` characters), its facts, and when (at its last line's right end).
pub fn name_line<'a, M: 'a>(name: &str, max: usize, ink: Color) -> Element<'a, M> {
    text(short(name, max)).type_size(TEXT_SM + 1.0).color(ink).wrapping(text::Wrapping::None).into()
}
pub fn facts_line<'a, M: 'a>(facts: String) -> Element<'a, M> {
    text(facts).type_size(CAPTION).color(theme::text_dim()).wrapping(text::Wrapping::None).into()
}
pub fn when_text<'a, M: 'a>(when: String) -> Element<'a, M> {
    text(when).type_size(CAPTION).color(theme::text_dim()).wrapping(text::Wrapping::None).into()
}

#[cfg(test)]
#[path = "tile/tests.rs"]
mod tests;
