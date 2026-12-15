//! The rows of the add menus (the toolbar's "+" and the arrangement's context menu): a larger
//! line drawing for each kind of track, its name, and a short line under it on what it is for.
//!
//! The drawings are one family on the icons' 24-unit grid, in thin vector strokes: the dim ink
//! for the structure (a frame, keys, pads, a baseline) and one part in the kind's own colour
//! from the track palettes (the drawn curve, the notes, the struck pad, the wave), read for the
//! mode's paper. At their limit a row's drawing and name go faint and the line under says why.

use crate::ui::theme::Typeset as _;
use crate::app::Message;
use crate::ui::theme::{self, CAPTION, TEXT_SM};
use iced::widget::canvas::{self, Frame, Geometry, LineCap, LineJoin, Path, Stroke, path::Builder};
use iced::widget::{button, column, container, row, text};
use iced::{Alignment, Color, Element, Length, Point, Rectangle, Renderer, Size, Theme, Vector, mouse};

/// The drawings' size in a row.
pub const GLYPH: f32 = 32.0;

/// What a row adds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// A canvas shape instrument: a curve drawn with the pen, its anchors and a handle.
    Canvas,
    /// A piano roll instrument: a few keys, notes stepping up beside them.
    Roll,
    /// Drums: four pads, one struck.
    Drums,
    /// Audio: a wave dying away along its baseline.
    Audio,
    /// Tracks from another version of this project: a stem, a branch off it.
    Version,
    /// Tracks from another project: a folder, a track coming out of it.
    Project,
}

impl Kind {
    /// The track kinds, in the menus' order.
    pub const TRACKS: [Kind; 4] = [Kind::Canvas, Kind::Roll, Kind::Drums, Kind::Audio];
    #[cfg(test)]
    pub const ALL: [Kind; 6] = [Kind::Canvas, Kind::Roll, Kind::Drums, Kind::Audio, Kind::Version, Kind::Project];

    pub fn name(self) -> &'static str {
        match self {
            Kind::Canvas => "canvas shape instrument",
            Kind::Roll => "piano roll instrument",
            Kind::Drums => "drums",
            Kind::Audio => "audio",
            Kind::Version => "from another version…",
            Kind::Project => "from another project…",
        }
    }

    /// The line under the name: what it is for (short enough for the context menu's width).
    pub fn help(self) -> &'static str {
        match self {
            Kind::Canvas => "draw lines and curves that play",
            Kind::Roll => "notes on a grid, drawn or played in",
            Kind::Drums => "step patterns on a kit's pads",
            Kind::Audio => "a recording or a dropped sound file",
            Kind::Version => "bring tracks back from a branch",
            Kind::Project => "bring tracks over from your projects",
        }
    }

    /// Its colour: a kind's own from the track palettes, the accent for bringing tracks over.
    fn colour(self) -> Color {
        match self {
            Kind::Canvas => theme::track_ink(theme::INSTRUMENTS[11]),
            Kind::Roll => theme::track_ink(theme::INSTRUMENTS[2]),
            Kind::Drums => theme::track_ink(theme::DRUMS[1]),
            Kind::Audio => theme::track_ink(theme::AUDIO[0]),
            Kind::Version | Kind::Project => theme::accent(),
        }
    }
}

/// A row: the drawing, the name and its line; `press` (none: at its limit, `why` says so).
pub fn entry<'a>(kind: Kind, press: Option<Message>, why: Option<String>) -> Element<'a, Message> {
    let off = press.is_none();
    let (ink, tint) = if off { (theme::text_faint(), theme::text_faint()) } else { (theme::text_dim(), kind.colour()) };
    let name = text(kind.name()).type_size(TEXT_SM).color(if off { theme::text_faint() } else { theme::text() });
    let under: Element<'a, Message> = match why {
        Some(w) => text(w).type_size(CAPTION).color(theme::text_faint()).into(),
        None => text(kind.help()).type_size(CAPTION).color(if off { theme::text_faint() } else { theme::text_dim() }).into(),
    };
    let words = column![name, under].spacing(1);
    let line = row![glyph(kind, GLYPH, ink, tint), words].spacing(12).align_y(Alignment::Center);
    let b = button(line).padding([5, 8]).width(Length::Fill).style(theme::menu_item(false));
    b.on_press_maybe(press).into()
}

/// A drawing of `kind`, `size` square: its structure in `ink`, its one coloured part in `tint`.
pub fn glyph<'a, M: 'a>(kind: Kind, size: f32, ink: Color, tint: Color) -> Element<'a, M> {
    container(canvas::Canvas::new(Glyph { kind, ink, tint }).width(size).height(size)).into()
}

struct Glyph {
    kind: Kind,
    ink: Color,
    tint: Color,
}

impl<M> canvas::Program<M> for Glyph {
    type State = ();

    fn draw(&self, _state: &(), renderer: &Renderer, _theme: &Theme, bounds: Rectangle, _cursor: mouse::Cursor) -> Vec<Geometry> {
        let mut f = Frame::new(renderer, bounds.size());
        let size = bounds.width.min(bounds.height);
        f.with_save(|f| {
            let scale = size / 24.0;
            f.translate(Vector::new((bounds.width - size) / 2.0, (bounds.height - size) / 2.0));
            f.scale(scale);
            draw(f, self.kind, scale, self.ink, self.tint);
        });
        vec![f.into_geometry()]
    }
}

fn p(x: f32, y: f32) -> Point {
    Point::new(x, y)
}

/// The drawings' strokes: [`HAIR`] screen pixels whatever the size, round ends.
const HAIR: f32 = 1.2;

fn pen(scale: f32, color: Color) -> Stroke<'static> {
    Stroke { width: HAIR / scale.max(0.1), line_cap: LineCap::Round, line_join: LineJoin::Round, ..Stroke::default() }.with_color(color)
}

fn path(build: impl FnOnce(&mut Builder)) -> Path {
    Path::new(build)
}

fn draw(f: &mut Frame, kind: Kind, scale: f32, ink: Color, tint: Color) {
    let s = |c| pen(scale, c);
    match kind {
        Kind::Canvas => {
            // The pen's curve, two square anchors, a handle out of each to a small round end.
            let curve = path(|b| {
                b.move_to(p(4.5, 18.0));
                b.bezier_curve_to(p(8.5, 6.0), p(15.5, 18.0), p(19.5, 6.0));
            });
            f.stroke(&curve, s(tint));
            let handles = path(|b| {
                b.move_to(p(4.5, 18.0));
                b.line_to(p(8.5, 6.0));
                b.move_to(p(19.5, 6.0));
                b.line_to(p(15.5, 18.0));
            });
            f.stroke(&handles, s(theme::fade(ink, 0.6)));
            for (x, y) in [(8.5, 6.0), (15.5, 18.0)] {
                f.fill(&Path::circle(p(x, y), 1.1), ink);
            }
            for (x, y) in [(4.5, 18.0), (19.5, 6.0)] {
                f.fill(&Path::rectangle(p(x - 1.7, y - 1.7), Size::new(3.4, 3.4)), theme::background());
                f.stroke(&Path::rectangle(p(x - 1.7, y - 1.7), Size::new(3.4, 3.4)), s(ink));
            }
        }
        Kind::Roll => {
            // Keys on the left (a strip, its black keys), notes stepping up on the grid.
            let keys = path(|b| {
                b.rounded_rectangle(p(3.5, 3.5), Size::new(5.0, 17.0), 1.2.into());
                for y in [7.0, 10.5, 15.5] {
                    b.move_to(p(3.5, y));
                    b.line_to(p(6.3, y));
                }
            });
            f.stroke(&keys, s(ink));
            let grid = path(|b| {
                for y in [7.5, 12.0, 16.5] {
                    b.move_to(p(11.0, y));
                    b.line_to(p(21.5, y));
                }
            });
            f.stroke(&grid, s(theme::fade(ink, 0.3)));
            let notes = path(|b| {
                for (x, y, w) in [(11.0, 16.5, 5.0), (14.5, 12.0, 4.0), (17.0, 7.5, 4.5)] {
                    b.rounded_rectangle(p(x, y - 1.5), Size::new(w, 3.0), 1.5.into());
                }
            });
            f.stroke(&notes, s(tint));
        }
        Kind::Drums => {
            // Four pads; the struck one in the colour, a dot of light in it, the hit's ticks.
            let pads = path(|b| {
                for (x, y) in [(13.0, 4.0), (4.0, 13.0), (13.0, 13.0)] {
                    b.rounded_rectangle(p(x, y), Size::new(7.0, 7.0), 1.8.into());
                }
            });
            f.stroke(&pads, s(ink));
            f.stroke(&Path::rounded_rectangle(p(4.0, 4.0), Size::new(7.0, 7.0), 1.8.into()), s(tint));
            f.fill(&Path::circle(p(7.5, 7.5), 1.3), tint);
            let ticks = path(|b| {
                b.move_to(p(2.6, 2.6));
                b.line_to(p(1.6, 1.6));
                b.move_to(p(7.5, 2.0));
                b.line_to(p(7.5, 0.9));
                b.move_to(p(2.0, 7.5));
                b.line_to(p(0.9, 7.5));
            });
            f.stroke(&ticks, s(theme::fade(tint, 0.7)));
        }
        Kind::Audio => {
            // A baseline, a sound's wave on it: a sharp start dying away, the ends marked.
            f.stroke(&Path::line(p(2.5, 12.0), p(21.5, 12.0)), s(theme::fade(ink, 0.45)));
            let ends = path(|b| {
                for x in [2.5, 21.5] {
                    b.move_to(p(x, 9.5));
                    b.line_to(p(x, 14.5));
                }
            });
            f.stroke(&ends, s(ink));
            let wave = path(|b| {
                let n = 64;
                for i in 0..=n {
                    let t = i as f32 / n as f32;
                    let x = 4.5 + 15.0 * t;
                    let attack = (t / 0.06).min(1.0);
                    let amp = 8.0 * attack * (-2.6 * t).exp();
                    let y = 12.0 - amp * (t * 3.5 * std::f32::consts::TAU).sin();
                    if i == 0 { b.move_to(p(x, y)) } else { b.line_to(p(x, y)) }
                }
            });
            f.stroke(&wave, s(tint));
        }
        Kind::Version => {
            // A stem with a branch off it; the branch's end, the version to bring from, lit.
            let stem = path(|b| {
                b.move_to(p(7.0, 3.5));
                b.line_to(p(7.0, 20.5));
                b.move_to(p(7.0, 15.0));
                b.bezier_curve_to(p(7.0, 11.0), p(11.0, 9.0), p(15.0, 9.0));
            });
            f.stroke(&stem, s(ink));
            for y in [3.5, 20.5] {
                f.fill(&Path::circle(p(7.0, y), 1.3), ink);
            }
            f.fill(&Path::circle(p(17.5, 9.0), 2.6), theme::background());
            f.stroke(&Path::circle(p(17.5, 9.0), 2.6), s(tint));
            f.fill(&Path::circle(p(17.5, 9.0), 0.9), tint);
        }
        Kind::Project => {
            // A folder, a track (a short bar) lifting out of it towards the top right.
            let folder = path(|b| {
                b.move_to(p(3.0, 9.0));
                b.line_to(p(3.0, 6.5));
                b.line_to(p(4.5, 5.0));
                b.line_to(p(8.5, 5.0));
                b.line_to(p(10.5, 7.0));
                b.line_to(p(15.0, 7.0));
                b.move_to(p(3.0, 9.0));
                b.line_to(p(3.0, 19.0));
                b.line_to(p(18.0, 19.0));
                b.line_to(p(18.0, 15.5));
            });
            f.stroke(&folder, s(ink));
            let out = path(|b| {
                b.move_to(p(9.0, 14.5));
                b.bezier_curve_to(p(12.0, 14.5), p(15.0, 12.0), p(19.0, 6.5));
                b.move_to(p(15.6, 6.4));
                b.line_to(p(19.0, 6.5));
                b.line_to(p(19.6, 9.8));
            });
            f.stroke(&out, s(tint));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::Kind;

    #[test]
    fn every_add_option_has_a_short_lowercase_help_line() {
        for k in Kind::ALL {
            let h = k.help();
            assert!(!h.trim().is_empty(), "{k:?} has a help line");
            assert_eq!(h, h.to_lowercase(), "{k:?}: lowercase");
            assert!(!h.ends_with('.'), "{k:?}: no full stop");
            // One line in the context menu's width (captions are about 5.2 points a letter).
            assert!(h.chars().count() <= 36, "{k:?}: short: {h}");
            assert_ne!(h, k.name());
        }
        let mut helps: Vec<&str> = Kind::ALL.iter().map(|k| k.help()).collect();
        helps.sort_unstable();
        helps.dedup();
        assert_eq!(helps.len(), Kind::ALL.len(), "each its own");
    }
}
