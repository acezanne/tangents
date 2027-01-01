//! The parts of the bar under a floating plate, for the app and for the plugins' window: the
//! plate's materials as a slider of small previews (a corner of the plate in each material,
//! seen from above, hanging from the bar's top edge, each over its neighbour and the chosen one
//! in front), an exciter's head materials as balls on a line, and
//! the frame they stand in. A press or a drag along either chooses the nearest.
//!
//! The colours are the 3D views' (`contraption3d`'s surfaces), matched by eye.

use crate::ui::theme::{self, Typeset as _};
use iced::widget::canvas::{self, Action, Frame, Path, Stroke, gradient};
use iced::widget::{Column, Row, container};
use iced::{Color, Element, Event, Length, Point, Rectangle, Renderer, Theme, mouse};

/// The row of the plate's previews: they hang from the bar's top edge, inside it.
const ROW_H: f32 = 48.0;
const TILE_W: f32 = 62.0;
/// How far down a preview's face reaches at its left, at the corner it shows, and at its right
/// (above the bar's edge at the sides: little more than the corner looks in), and how thick the
/// plate's edge is under it.
const FACE: [f32; 3] = [-4.0, 20.0, 0.0];
const EDGE: f32 = 5.0;
/// Where along a preview its corner is.
const CORNER_AT: f32 = 0.68;
/// How far the chosen preview comes forward of the others.
const LIFT: f32 = 5.0;
/// How much of a preview its neighbour covers.
const OVERLAP: f32 = 15.0;
const LABEL_W: f32 = 76.0;
/// The bar's corners: only just not square.
pub const CORNER: f32 = 2.0;
const BALL_R: f32 = 8.0;
const BALLS_H: f32 = 30.0;

/// A material's colour and its gleam, by its name among the devices' choices (none: no such
/// material is drawn). Plastic takes the accent, as it takes its channel's colour in the app.
pub fn look(name: &str) -> Option<[Color; 2]> {
    let c = |a: u32, b: u32| {
        let of = |v: u32| Color::from_rgb8((v >> 16) as u8, (v >> 8) as u8, v as u8);
        Some([of(a), of(b)])
    };
    match name {
        "rubber" => c(0x2a2a2e, 0x4a4a50),
        "plastic" => Some([theme::accent(), theme::mix(theme::accent(), Color::WHITE, 0.45)]),
        "wood" => c(0xa26b3b, 0xcf9d66),
        "glass" => c(0x86bfb3, 0xdff3ee),
        "steel" => c(0x86878b, 0xd9dadd),
        "copper" => c(0xc4724b, 0xf6b594),
        "aluminum" => c(0xb4b7bc, 0xf0f1f3),
        "gold" => c(0xd39c38, 0xffe494),
        "cork" => c(0xa07a52, 0xc8a47a),
        "bell bronze" => c(0xa8783e, 0xe8c088),
        "light bronze" => c(0xb87b4e, 0xf2c39c),
        "brass" => c(0xb89a45, 0xf6e39a),
        "nickel silver" => c(0xa39e90, 0xe6e2d6),
        "metal" => c(0x9fa1a5, 0xf2f2f4),
        "felt" => c(0x8a8a8c, 0xb4b4b6),
        _ => None,
    }
}

/// Which of `n` things set `step` apart from `first` is nearest `x`.
fn nearest(x: f32, first: f32, step: f32, n: usize) -> usize {
    (((x - first) / step.max(1.0)).round().max(0.0) as usize).min(n.saturating_sub(1))
}

/// A press, or a drag begun on it, publishes what `at` says of where the pointer is.
fn dragged<M: Clone>(held: &mut bool, event: &Event, bounds: Rectangle, cursor: mouse::Cursor, at: impl Fn(Point) -> Option<M>) -> Option<Action<M>> {
    match event {
        Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)) => {
            let m = at(cursor.position_in(bounds)?)?;
            *held = true;
            Some(Action::publish(m).and_capture())
        }
        Event::Mouse(mouse::Event::CursorMoved { .. }) if *held => {
            let p = cursor.position()?;
            at(Point::new(p.x - bounds.x, p.y - bounds.y)).map(|m| Action::publish(m).and_capture())
        }
        Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)) => {
            *held = false;
            None
        }
        _ => None,
    }
}

/// The plate's materials: a preview each, on a line with a handle under the chosen one.
struct Tiles<M> {
    label: &'static str,
    /// Each material's name and what choosing it says.
    options: Vec<(&'static str, M)>,
    chosen: usize,
    /// The one set, while something drives it to another (none: nothing does).
    own: Option<usize>,
}

impl<M> Tiles<M> {
    /// The left edge of the first preview, and how far apart they are.
    fn run(&self, width: f32) -> (f32, f32) {
        let room = width - LABEL_W - 32.0;
        let step = (TILE_W - OVERLAP).min((room - TILE_W) / self.options.len().saturating_sub(1).max(1) as f32);
        (LABEL_W, step.max(8.0))
    }

    /// One preview: a corner of the plate in its material, seen from well above, hanging from
    /// the bar's top edge on the bar's own ground. `forward`: how far it comes down towards the
    /// eye; `ring`: the line round it (the chosen one's, or the faint one of what is set).
    fn tile(&self, f: &mut Frame, x: f32, name: &str, ring: Option<Color>, forward: f32) {
        let Some([base, gleam]) = look(name) else { return };
        let w = TILE_W;
        let top = Point::new(x, 0.0);
        let rim = [Point::new(x, FACE[0] + forward), Point::new(x + w * CORNER_AT, FACE[1] + forward), Point::new(x + w, FACE[2] + forward)];
        let under = |p: Point| Point::new(p.x, p.y + EDGE);
        // (Its shadow on what lies behind it, so that two of one colour still part.)
        let all = Path::new(|p| {
            p.move_to(top);
            p.line_to(Point::new(x + w, 0.0));
            p.line_to(under(rim[2]));
            p.line_to(under(rim[1]));
            p.line_to(under(rim[0]));
            p.close();
        });
        f.with_save(|f| {
            f.translate(iced::Vector::new(0.0, 2.0));
            f.fill(&all, theme::fade(Color::BLACK, if theme::is_dark() { 0.35 } else { 0.16 }));
        });
        let face = Path::new(|p| {
            p.move_to(top);
            p.line_to(Point::new(x + w, 0.0));
            p.line_to(rim[2]);
            p.line_to(rim[1]);
            p.line_to(rim[0]);
            p.close();
        });
        let sheen = gradient::Linear::new(top, Point::new(x + w, FACE[1])).add_stop(0.0, base).add_stop(0.5, gleam).add_stop(1.0, base);
        f.fill(&face, sheen);
        let mut side = |a: Point, b: Point, shade: f32| {
            let strip = Path::new(|p| {
                p.move_to(a);
                p.line_to(b);
                p.line_to(under(b));
                p.line_to(under(a));
                p.close();
            });
            f.fill(&strip, theme::mix(base, Color::BLACK, shade));
        };
        side(rim[0], rim[1], 0.34);
        side(rim[1], rim[2], 0.52);
        f.stroke(&Path::line(rim[0], rim[1]), Stroke::default().with_width(1.0).with_color(theme::fade(gleam, 0.85)));
        if let Some(ink) = ring {
            f.stroke(&all, Stroke::default().with_width(1.0).with_color(ink));
        }
    }
}

impl<M: Clone> canvas::Program<M> for Tiles<M> {
    type State = bool;

    fn update(&self, held: &mut bool, event: &Event, bounds: Rectangle, cursor: mouse::Cursor) -> Option<Action<M>> {
        let (first, step) = self.run(bounds.width);
        dragged(held, event, bounds, cursor, |p| {
            let i = nearest(p.x, first + TILE_W * 0.5, step, self.options.len());
            (i != self.chosen).then(|| self.options.get(i).map(|o| o.1.clone())).flatten()
        })
    }

    fn draw(&self, _held: &bool, renderer: &Renderer, _theme: &Theme, bounds: Rectangle, _cursor: mouse::Cursor) -> Vec<canvas::Geometry> {
        let mut f = Frame::new(renderer, bounds.size());
        let (first, step) = self.run(bounds.width);
        let x_of = |i: usize| first + step * i as f32;
        // From both ends towards the chosen one, each over the one before it: the chosen one is
        // in front of both its neighbours, and they of theirs.
        let n = self.options.len();
        let behind = (0..self.chosen.min(n)).chain((self.chosen + 1..n).rev());
        for i in behind {
            self.tile(&mut f, x_of(i), self.options[i].0, (self.own == Some(i)).then(theme::text_faint), 0.0);
        }
        if let Some((name, _)) = self.options.get(self.chosen) {
            self.tile(&mut f, x_of(self.chosen), name, Some(theme::text()), LIFT);
        }
        // A hairline under them, and a small bead on it under the chosen one.
        let y = ROW_H - 8.5;
        let rail = Path::line(Point::new(LABEL_W, y), Point::new(bounds.width - 16.0, y));
        f.stroke(&rail, Stroke::default().with_width(1.0).with_color(theme::fade(theme::text(), 0.28)));
        let bead = Point::new(x_of(self.chosen) + TILE_W * 0.5, y);
        f.fill(&Path::circle(bead, 4.5), ground());
        f.stroke(&Path::circle(bead, 4.5), Stroke::default().with_width(1.0).with_color(theme::text()));
        f.fill(&Path::circle(bead, 1.8), theme::accent());
        let words = |s: &str, y: f32, ink: Color| canvas::Text {
            content: s.to_string(),
            position: Point::new(16.0, y),
            color: ink,
            size: theme::CAPTION.into(),
            font: theme::body(),
            ..canvas::Text::default()
        };
        f.fill_text(words(self.label, 8.0, theme::text_faint()));
        if let Some((name, _)) = self.options.get(self.chosen) {
            f.fill_text(words(name, 22.0, theme::text()));
        }
        vec![f.into_geometry()]
    }

    fn mouse_interaction(&self, held: &bool, bounds: Rectangle, cursor: mouse::Cursor) -> mouse::Interaction {
        if *held || cursor.is_over(bounds) { mouse::Interaction::Pointer } else { mouse::Interaction::default() }
    }
}

/// The plate's materials as a slider of previews: `options` each with what choosing it says,
/// `chosen` the one it is (or is driven to), `own` the one set while something drives it. The
/// top row of the bar, on the bar's ground.
pub fn tiles<'a, M: Clone + 'a>(label: &'static str, options: Vec<(&'static str, M)>, chosen: usize, own: Option<usize>) -> Element<'a, M> {
    canvas::Canvas::new(Tiles { label, options, chosen, own }).width(Length::Fill).height(ROW_H).into()
}

/// An exciter's head materials as balls on a line.
struct Balls<M> {
    options: Vec<(&'static str, M)>,
    chosen: usize,
    own: Option<usize>,
    /// The exciter is there: else they are faint and cannot be chosen.
    there: bool,
}

impl<M> Balls<M> {
    fn run(&self, width: f32) -> (f32, f32) {
        let n = self.options.len().max(2) as f32;
        (BALL_R + 5.0, ((width - 2.0 * (BALL_R + 5.0)) / (n - 1.0)).min(26.0))
    }
}

impl<M: Clone> canvas::Program<M> for Balls<M> {
    type State = bool;

    fn update(&self, held: &mut bool, event: &Event, bounds: Rectangle, cursor: mouse::Cursor) -> Option<Action<M>> {
        if !self.there {
            return None;
        }
        let (first, step) = self.run(bounds.width);
        dragged(held, event, bounds, cursor, |p| {
            let i = nearest(p.x, first, step, self.options.len());
            (i != self.chosen).then(|| self.options.get(i).map(|o| o.1.clone())).flatten()
        })
    }

    fn draw(&self, _held: &bool, renderer: &Renderer, _theme: &Theme, bounds: Rectangle, _cursor: mouse::Cursor) -> Vec<canvas::Geometry> {
        let mut f = Frame::new(renderer, bounds.size());
        let (first, step) = self.run(bounds.width);
        let (y, dim) = (bounds.height * 0.5, if self.there { 1.0 } else { 0.35 });
        let last = first + step * self.options.len().saturating_sub(1) as f32;
        let rail = Path::line(Point::new(first - BALL_R, y), Point::new(last + BALL_R, y));
        f.stroke(&rail, Stroke::default().with_width(1.0).with_color(theme::fade(theme::text(), 0.28 * dim)));
        for (i, (name, _)) in self.options.iter().enumerate() {
            let Some([base, gleam]) = look(name) else { continue };
            let c = Point::new(first + step * i as f32, y);
            // A ball: darker below, a gleam up and to the left.
            f.fill(&Path::circle(c, BALL_R), theme::fade(theme::mix(base, Color::BLACK, 0.3), dim));
            f.fill(&Path::circle(Point::new(c.x - 0.6, c.y - 0.8), BALL_R - 1.2), theme::fade(base, dim));
            f.fill(&Path::circle(Point::new(c.x - 2.2, c.y - 2.4), BALL_R * 0.36), theme::fade(gleam, 0.9 * dim));
            let ring = if i == self.chosen {
                Some((1.0, theme::text()))
            } else if self.own == Some(i) {
                Some((1.0, theme::text_faint()))
            } else {
                None
            };
            if let Some((width, ink)) = ring {
                f.stroke(&Path::circle(c, BALL_R + 3.0), Stroke::default().with_width(width).with_color(theme::fade(ink, dim)));
            }
        }
        vec![f.into_geometry()]
    }

    fn mouse_interaction(&self, held: &bool, bounds: Rectangle, cursor: mouse::Cursor) -> mouse::Interaction {
        if self.there && (*held || cursor.is_over(bounds)) { mouse::Interaction::Pointer } else { mouse::Interaction::default() }
    }
}

/// An exciter's head materials as balls on a line, the chosen one ringed and named after them
/// (`own`: the one set while something drives it to another; `there`: the exciter is on).
pub fn balls<'a, M: Clone + 'a>(options: Vec<(&'static str, M)>, chosen: usize, own: Option<usize>, there: bool) -> Element<'a, M> {
    let named = options.get(chosen).map_or("", |o| o.0);
    let width = 2.0 * (BALL_R + 5.0) + 26.0 * options.len().saturating_sub(1) as f32;
    let said = quiet(if there { named } else { "" }, theme::text());
    let balls = canvas::Canvas::new(Balls { options, chosen, own, there }).width(width).height(BALLS_H);
    Row::new().spacing(6).align_y(iced::Alignment::Center).push(balls).push(container(said).width(40)).into()
}

/// An exciter's line in the bar: its name with its `on` switch under it, then its [`balls`].
pub fn exciter<'a, M: 'a>(name: &str, on: Element<'a, M>, balls: Element<'a, M>) -> Element<'a, M> {
    let head = Column::new().spacing(3).width(LABEL_W - 20.0).push(quiet(name, theme::text_faint())).push(on);
    Row::new().spacing(6).align_y(iced::Alignment::Center).push(head).push(balls).into()
}

fn quiet<'a>(s: &str, ink: Color) -> iced::widget::Text<'a> {
    iced::widget::text(s.to_string()).type_size(theme::CAPTION).color(ink).wrapping(iced::widget::text::Wrapping::None)
}

fn ground() -> Color {
    theme::popover_fill()
}

fn line() -> Color {
    theme::fade(theme::text(), 0.16)
}
/// The bar: `top` (the previews, which hang from its top edge) over `rest`, `width` wide, on
/// one ground inside one hairline, its corners only just rounded.
pub fn frame<'a, M: 'a>(top: Element<'a, M>, rest: Element<'a, M>, width: f32) -> Element<'a, M> {
    let look = |_: &Theme| container::Style {
        background: Some(ground().into()),
        border: iced::Border { radius: CORNER.into(), width: 1.0, color: line() },
        ..container::Style::default()
    };
    let rest = container(rest).padding(iced::Padding { top: 2.0, right: 15.0, bottom: 8.0, left: 15.0 }).width(Length::Fill);
    container(Column::new().push(top).push(rest)).padding(1).width(width).style(look).clip(true).into()
}

/// A floating bar that is not made of [`frame`] (the workshop's): the popover's look with the
/// same corners.
pub fn plain(theme: &Theme) -> container::Style {
    let style = theme::popover(theme);
    container::Style { border: iced::Border { radius: CORNER.into(), ..style.border }, ..style }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_press_anywhere_along_the_line_chooses_one_that_is_there() {
        let (first, step, n) = (40.0, 26.0, 6);
        assert_eq!(nearest(-500.0, first, step, n), 0);
        assert_eq!(nearest(5000.0, first, step, n), n - 1);
        let (a, b) = (nearest(first + step * 2.4, first, step, n), nearest(first + step * 2.6, first, step, n));
        assert!(a < b, "nearer the next one, it is the next one");
    }

    #[test]
    fn every_material_the_plate_and_its_heads_can_be_of_has_a_look() {
        let info = soundcraft_dsp::plugin_info("tg-plate").unwrap();
        for id in ["material", "exciter1_material", "exciter2_material"] {
            for name in info.param(id).unwrap().choices {
                assert!(look(name).is_some(), "{id}: {name} would be left out of the bar");
            }
        }
    }
}
