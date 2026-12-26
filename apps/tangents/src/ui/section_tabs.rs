//! Two sections as tabs: a word (in capitals) at each side, and thin lines for the tabs' edges.
//! One line runs over the chosen tab, sweeps down in the middle and goes on under the other;
//! from where they cross a second, fainter, sweeps up and goes on over the other. So the other tab is
//! closed all round, on the secondary background, and the chosen one is open to what is under
//! it. Both sections shown side by side: each tab's line comes down to the crossing, no ground.
//!
//! A click on a word's third chooses its side; the middle one is only room, or (`Tabs::both`)
//! chooses both. The lines are only drawn, from edge to edge of the room given. The words are the
//! one place the app's labels are not lowercase.
//!
//! Used by the inspector (`app::inspector_tabs`) and the piano room's panel
//! (`app::piano_room::panel`), with the same room over them ([`ABOVE`]).

use crate::ui::theme::{self, Typeset as _};
use iced::widget::canvas::{self, Frame, Geometry, Path, Stroke};
use iced::widget::{button, container, row, space, text};
use iced::{Alignment, Element, Length, Padding, Point, Rectangle, Renderer, Theme, mouse};

/// The words' row's height, and their size (capitals: a little smaller than the text round them).
pub const HEIGHT: f32 = 26.0;
const WORDS: f32 = theme::TEXT_SM - 1.0;
/// The room over the tabs.
pub const ABOVE: f32 = 2.0 * theme::CARD_GAP;
/// The row's padding round its words (above and below, at the ends).
const PAD: [f32; 2] = [1.0, 6.0];
/// How far from the crossing the lines are level.
const REACH: f32 = 28.0;
/// The id of [`over`]'s row (what the window's geometry tests measure).
pub const ROW_ID: &str = "section-tabs.row";
/// A word's cell in [`over`] (its word centred in it).
const WORD_CELL: f32 = 72.0;

/// The side chosen.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Rest {
    #[default]
    Left,
    /// Both, side by side.
    Middle,
    Right,
}

/// The words and the side chosen (the middle: both).
#[derive(Clone, Copy, Debug)]
pub struct Tabs<'a> {
    pub left: &'a str,
    pub right: &'a str,
    pub rest: Rest,
    /// A click between the words chooses both.
    pub both: bool,
}

/// The tabs' words in thirds of the row: each centred in its own, the middle one between them.
pub fn thirds<'a, M: Clone + 'a>(t: Tabs<'a>, on: impl Fn(Rest) -> M) -> Element<'a, M> {
    container(parts(t, [(Length::FillPortion(1), 0.0); 2], on)).padding(PAD).into()
}

/// The tabs' words across two columns, `left` and `right` wide: each centred over its own. A
/// word's target runs from the row's end to the middle.
pub fn over<'a, M: Clone + 'a>(t: Tabs<'a>, left: f32, right: f32, on: impl Fn(Rest) -> M) -> Element<'a, M> {
    let lead = |col: f32| (col / 2.0 - WORD_CELL / 2.0).max(0.0);
    let cell = |col: f32| (Length::Fixed(lead(col) + WORD_CELL), lead(col));
    container(parts(t, [cell(left), cell(right)], on)).padding([PAD[0], 0.0]).width(Length::Fill).id(iced::advanced::widget::Id::new(ROW_ID)).into()
}

/// The tabs in a room `w` wide with their lines, crossing `cross` into it: a word each side of
/// there, centred in its side (where the two need more or less room than half).
pub fn split<'a, M: Clone + 'a>(t: Tabs<'a>, cross: f32, w: f32, on: impl Fn(Rest) -> M) -> Element<'a, M> {
    let cells = [(Length::FillPortion((cross * 10.0) as u16), 0.0), (Length::FillPortion(((w - cross) * 10.0) as u16), 0.0)];
    let gap = 2.0 * cross - w;
    let words = row![word(&t, t.left, Rest::Left, cells[0], &on), word(&t, t.right, Rest::Right, cells[1], &on)];
    lined(container(words).width(w).into(), t.rest, (gap.max(0.0), (-gap).max(0.0)))
}

/// The words (each a target `cells[i].0` wide, its word centred in what is left after
/// `cells[i].1` at the row's end) and the middle between them.
fn parts<'a, M: Clone + 'a>(t: Tabs<'a>, cells: [(Length, f32); 2], on: impl Fn(Rest) -> M) -> Element<'a, M> {
    let left = word(&t, t.left, Rest::Left, cells[0], &on);
    let right = word(&t, t.right, Rest::Right, cells[1], &on);
    let between = button(space()).padding(0).width(Length::FillPortion(1)).height(HEIGHT).style(bare).on_press_maybe(t.both.then(|| on(Rest::Middle)));
    row![left, between, right].align_y(Alignment::Center).into()
}

/// The word of side `r` in its cell.
fn word<'a, M: Clone + 'a>(t: &Tabs<'a>, w: &str, r: Rest, (width, out): (Length, f32), on: &impl Fn(Rest) -> M) -> Element<'a, M> {
    // The other side's word dim (readable, not faint: it is a choice, not disabled).
    let ink = if t.rest == r || t.rest == Rest::Middle { theme::text() } else { theme::text_dim() };
    let words = container(text(label(w)).type_size(WORDS).color(ink).wrapping(text::Wrapping::None)).center(Length::Fill);
    let pad = if r == Rest::Left { Padding { left: out, ..Padding::ZERO } } else { Padding { right: out, ..Padding::ZERO } };
    button(words).padding(pad).width(width).height(HEIGHT).style(bare).on_press(on(r)).into()
}

/// A word as shown: in capitals.
fn label(w: &str) -> String {
    w.to_uppercase()
}

/// A target with no ground in any state.
fn bare(_theme: &Theme, _status: button::Status) -> button::Style {
    button::Style::default()
}

/// `inside` (the tabs' row and what is beside it) over the tabs' lines, which fill its room;
/// `pad`: how far inside that room the tabs' row begins and ends (the lines cross in its middle).
pub fn lined<'a, M: 'a>(inside: Element<'a, M>, rest: Rest, pad: (f32, f32)) -> Element<'a, M> {
    let lines = canvas::Canvas::new(Lines { rest, pad }).width(Length::Fill).height(Length::Fill);
    iced::widget::stack![inside].push_under(lines).into()
}

struct Lines {
    rest: Rest,
    pad: (f32, f32),
}

/// Half an S from the crossing `m` out to `to`, level there.
fn sweep_out(p: &mut canvas::path::Builder, m: Point, to: Point) {
    let w = to.x - m.x;
    p.bezier_curve_to(Point::new(m.x + w * 0.25, (m.y + to.y) / 2.0), Point::new(m.x + w * 0.5, to.y), to);
}

/// [`sweep_out`] the other way: from `from` (level there) in to the crossing.
fn sweep_in(p: &mut canvas::path::Builder, from: Point, m: Point) {
    let w = from.x - m.x;
    p.bezier_curve_to(Point::new(m.x + w * 0.5, from.y), Point::new(m.x + w * 0.25, (m.y + from.y) / 2.0), m);
}

impl<M> canvas::Program<M> for Lines {
    type State = ();

    fn draw(&self, _state: &(), renderer: &Renderer, _theme: &Theme, bounds: Rectangle, _cursor: mouse::Cursor) -> Vec<Geometry> {
        let mut f = Frame::new(renderer, bounds.size());
        // The level lines on whole points of the window: crisp.
        let off = bounds.y.round() - bounds.y;
        let (top, foot) = (off + 0.5, off + bounds.height.round() - 0.5);
        let m = Point::new((self.pad.0 + bounds.width - self.pad.1) / 2.0, (top + foot) / 2.0);
        let stroke = Stroke::default().with_width(1.0).with_color(theme::line_tabs());
        // A side (-1 left, 1 right): its outer edge, and where its lines are level.
        let edge = |side: f32, y: f32| Point::new(if side < 0.0 { 0.0 } else { bounds.width }, y);
        let level = |side: f32, y: f32| Point::new(m.x + side * REACH, y);
        // The line over a chosen side, in to the crossing.
        let over = |p: &mut canvas::path::Builder, side: f32| {
            p.move_to(edge(side, top));
            p.line_to(level(side, top));
            sweep_in(p, level(side, top), m);
        };
        let on = match self.rest {
            Rest::Left => -1.0,
            Rest::Right => 1.0,
            Rest::Middle => {
                f.stroke(&Path::new(|p| over(p, -1.0)), stroke);
                f.stroke(&Path::new(|p| over(p, 1.0)), stroke);
                return vec![f.into_geometry()];
            }
        };
        let other = -on;
        let ground = Path::new(|p| {
            over(p, other);
            sweep_out(p, m, level(other, foot));
            p.line_to(edge(other, foot));
            p.close();
        });
        f.fill(&ground, theme::secondary_bg());
        let along = Path::new(|p| {
            over(p, on);
            sweep_out(p, m, level(other, foot));
            p.line_to(edge(other, foot));
        });
        f.stroke(&along, stroke);
        // (The other tab's own line over it: only hinted at, its ground sets it apart.)
        f.stroke(&Path::new(|p| over(p, other)), stroke.with_color(theme::fade(theme::line_tabs(), 0.35)));
        vec![f.into_geometry()]
    }
}
