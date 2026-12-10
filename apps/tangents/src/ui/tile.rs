//! A project's tile: a small honest picture of its arrangement (see `model::preview`) over its
//! name and a line of facts. One component in two densities: a grid tile on the welcome screen
//! and a row in the projects dropdown.

use crate::model::preview::Preview;
use crate::ui::icons::{Icon, icon};
use crate::ui::theme::{self, CAPTION, TEXT_SM, fade, white};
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
    Color::from_rgba8(c[0], c[1], c[2], a)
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
            f.stroke(&Path::line(Point::new(x, 0.0), Point::new(x, h)), Stroke::default().with_width(1.0).with_color(white((255.0 * a) as u8)));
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
    /// Why it cannot be opened (a damaged project), or audio that is missing.
    pub warning: Option<String>,
    pub damaged: bool,
    /// The open project.
    pub current: bool,
}

/// The tile's frame: quiet; lit by hover; the keyboard's highlight an accent edge with a soft
/// glow; the open project a fine accent line.
pub fn frame(focused: bool, current: bool) -> impl Fn(&Theme, iced::widget::button::Status) -> iced::widget::button::Style {
    use iced::widget::button::Status;
    move |_, status| {
        let hot = matches!(status, Status::Hovered | Status::Pressed);
        let fill = match status {
            Status::Pressed => white(20),
            _ if hot || focused => white(10),
            _ => white(4),
        };
        let edge = if focused {
            theme::ACCENT
        } else if current {
            fade(theme::ACCENT, 0.45)
        } else if hot {
            white(60)
        } else {
            white(22)
        };
        iced::widget::button::Style {
            background: Some(Background::Color(fill)),
            text_color: theme::TEXT,
            border: Border { color: edge, width: if focused { 1.5 } else { 1.0 }, radius: 10.0.into() },
            shadow: if focused { Shadow { color: fade(theme::ACCENT, 0.35), offset: Vector::ZERO, blur_radius: 14.0 } } else { Shadow::default() },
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
            r = r.push(row![icon(glyph, 13.0, ink), text(n.to_string()).size(CAPTION).color(ink)].spacing(2).align_y(Alignment::Center));
        }
    }
    r.into()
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

/// The face's words under (grid) or beside (row) the picture.
pub fn words<'a, M: 'a>(face: &Face, max_name: usize) -> Element<'a, M> {
    let dim = face.damaged;
    let name_ink = if dim { theme::TEXT_DIM } else { theme::TEXT };
    let mut name = row![text(short(&face.name, max_name)).size(TEXT_SM + 1.0).color(name_ink).wrapping(text::Wrapping::None)]
        .spacing(6)
        .align_y(Alignment::Center);
    if face.current {
        name = name.push(container(space()).width(5).height(5).style(|_: &Theme| container::Style {
            background: Some(Background::Color(theme::ACCENT)),
            border: Border { radius: 3.0.into(), ..Border::default() },
            ..container::Style::default()
        }));
    }
    let facts = text(face.facts.clone()).size(CAPTION).color(theme::TEXT_DIM).wrapping(text::Wrapping::None);
    let mut last =
        row![counts(face.counts, theme::TEXT_DIM), space().width(Length::Fill), text(face.when.clone()).size(CAPTION).color(theme::TEXT_DIM)]
            .spacing(6)
            .align_y(Alignment::Center);
    if let Some(w) = &face.warning {
        last = row![text(format!("! {w}")).size(CAPTION).color(theme::ERROR).wrapping(text::Wrapping::None), space().width(Length::Fill)]
            .push(text(face.when.clone()).size(CAPTION).color(theme::TEXT_DIM))
            .align_y(Alignment::Center);
    }
    column![name, facts, last].spacing(3).width(Length::Fill).into()
}
