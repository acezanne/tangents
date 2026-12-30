//! Two sections as tabs: a word (in capitals) at each side, and thin lines for the tabs' edges.
//! One line runs over the chosen tab, sweeps down in the middle and goes on under the other;
//! from where they cross a second, fainter, sweeps up and goes on over the other. So the other tab is
//! closed all round, on the secondary background, and the chosen one is open to what is under
//! it. Both sections shown side by side: each tab's line comes down to the crossing, no ground.
//!
//! A click anywhere on a tab, up to the crossing, chooses its side; with `Tabs::both` the middle
//! third chooses both. The lines are only drawn, from edge to edge of the room given. The words are the
//! one place the app's labels are not lowercase.
//!
//! One section over another ([`head`]): its word in the middle under a line across.
//!
//! More than two ([`many`]): the same lines, the chosen one's sweeping down on both its sides.
//!
//! Used by the inspector (`app::inspector_tabs`), the settings (`app::settings_panel`) and the piano room's panel
//! (`app::piano_room::panel`), with the same room over them ([`ABOVE`]).

use crate::ui::icons::{Icon, icon};
use crate::ui::theme::{self, Typeset as _};
use iced::widget::canvas::{self, Frame, Geometry, Path, Stroke};
use iced::widget::{button, container, row, space, text};
use iced::{Alignment, Element, Length, Padding, Point, Rectangle, Renderer, Theme, mouse};

/// The words' row's height, and their size (capitals: a little smaller than the text round them).
pub const HEIGHT: f32 = 26.0;
const WORDS: f32 = theme::TEXT_SM - 1.0;
/// The whole row's height.
const ROW_H: f32 = HEIGHT + 2.0 * PAD[0];
/// The room over the tabs.
pub const ABOVE: f32 = 2.0 * theme::CARD_GAP;
/// The row's padding round its words (above and below, at the ends).
const PAD: [f32; 2] = [1.0, 6.0];
/// How far from the crossing the lines are level.
const REACH: f32 = 28.0;
/// The id of [`over`]'s row (what the window's geometry tests measure).
pub const ROW_ID: &str = "section-tabs.row";
/// A word's mark's size, and the room before it.
const MARK: f32 = 12.0;
const MARK_GAP: f32 = 6.0;
/// A word's cell in [`over`] (its word centred in it).
const WORD_CELL: f32 = 96.0;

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
    /// An icon after the right one's word (which keeps its place).
    pub mark: Option<Icon>,
}

/// The tabs' words in thirds of the row: each centred in its own, the middle one between them.
/// `reach`: how far the tabs go on past the row's ends, as targets too.
pub fn thirds<'a, M: Clone + 'a>(t: Tabs<'a>, reach: (f32, f32), on: impl Fn(Rest) -> M) -> Element<'a, M> {
    if t.both {
        return container(parts(t, [(Length::FillPortion(1), 0.0); 2], on)).padding(PAD).into();
    }
    let cell = (Length::FillPortion(2), Length::FillPortion(1), 0.0);
    container(whole(&t, [cell; 2], (reach.0 + PAD[1], reach.1 + PAD[1]), on)).padding([0.0, PAD[1]]).into()
}

/// The two tabs, each a target over its whole half of the row and `reach` past its end. A word
/// is centred in its cell, `cells[i].0` wide, `cells[i].2` in from the row's end; the rest of its
/// half is `cells[i].1`.
fn whole<'a, M: Clone + 'a>(t: &Tabs<'a>, cells: [(Length, Length, f32); 2], reach: (f32, f32), on: impl Fn(Rest) -> M) -> Element<'a, M> {
    let half = |w: &str, r: Rest, (cell, rest, lead): (Length, Length, f32)| -> Element<'a, M> {
        let mark = t.mark.filter(|_| r == Rest::Right);
        let word = container(worded(w, ink(t, r), mark)).center_x(cell).center_y(Length::Fill);
        let (words, pad, out) = if r == Rest::Left {
            (row![word, space().width(rest)], Padding { left: reach.0 + lead, ..Padding::ZERO }, Padding { left: -reach.0, ..Padding::ZERO })
        } else {
            (row![space().width(rest), word], Padding { right: reach.1 + lead, ..Padding::ZERO }, Padding { right: -reach.1, ..Padding::ZERO })
        };
        let tab = button(words).padding(pad).width(Length::Fill).height(ROW_H).style(bare).on_press(on(r));
        container(tab).padding(out).width(Length::FillPortion(1)).into()
    };
    row![half(t.left, Rest::Left, cells[0]), half(t.right, Rest::Right, cells[1])].into()
}

/// A section's head where the sections stand one over the other: `w` (and its mark) in the
/// middle of the room between the `pad`s, a line across over it, the whole of it the target
/// `on` (None: none). As high as the tabs' row.
pub fn head<'a, M: Clone + 'a>(w: &str, mark: Option<Icon>, pad: (f32, f32), on: Option<M>) -> Element<'a, M> {
    let words = container(worded(w, theme::text(), mark)).center(Length::Fill);
    let b = button(words).padding(Padding { left: pad.0, right: pad.1, ..Padding::ZERO }).width(Length::Fill).height(ROW_H).style(bare).on_press_maybe(on);
    under(b.into(), Lines { n: 1, chosen: Some(0), pad: (0.0, 0.0) })
}

/// The tabs' words across two columns, `left` and `right` wide: each centred over its own.
/// `reach` as [`thirds`]'.
pub fn over<'a, M: Clone + 'a>(t: Tabs<'a>, left: f32, right: f32, reach: (f32, f32), on: impl Fn(Rest) -> M) -> Element<'a, M> {
    let lead = |col: f32| (col / 2.0 - WORD_CELL / 2.0).max(0.0);
    let cell = |col: f32| (Length::Fixed(WORD_CELL), Length::Fill, lead(col));
    container(whole(&t, [cell(left), cell(right)], reach, on)).width(Length::Fill).id(iced::advanced::widget::Id::new(ROW_ID)).into()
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
    let words = container(worded(w, ink(t, r), None)).center(Length::Fill);
    let pad = if r == Rest::Left { Padding { left: out, ..Padding::ZERO } } else { Padding { right: out, ..Padding::ZERO } };
    button(words).padding(pad).width(width).height(HEIGHT).style(bare).on_press(on(r)).into()
}

/// The other side's word dim (readable, not faint: it is a choice, not disabled).
fn ink(t: &Tabs<'_>, r: Rest) -> iced::Color {
    if t.rest == r || t.rest == Rest::Middle { theme::text() } else { theme::text_dim() }
}

/// A word, and `mark` after it (as much room before it: the word stays in the middle).
fn worded<'a, M: 'a>(w: &str, ink: iced::Color, mark: Option<Icon>) -> Element<'a, M> {
    let words = text(label(w)).type_size(WORDS).color(ink).wrapping(text::Wrapping::None);
    match mark {
        Some(m) => row![space().width(MARK), words, icon(m, MARK, theme::text_dim())].spacing(MARK_GAP).align_y(Alignment::Center).into(),
        None => words.into(),
    }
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
    let chosen = match rest {
        Rest::Left => Some(0),
        Rest::Middle => None,
        Rest::Right => Some(1),
    };
    under(inside, Lines { n: 2, chosen, pad })
}

fn under<'a, M: 'a>(inside: Element<'a, M>, lines: Lines) -> Element<'a, M> {
    iced::widget::stack![inside].push_under(canvas::Canvas::new(lines).width(Length::Fill).height(Length::Fill)).into()
}

/// Any number of tabs, equally wide, across the whole width, one of them `chosen`: the same lines
/// and words, these at `size` in `font`. The settings' (`app::settings_panel`).
pub fn many<'a, M: Clone + 'a>(words: &[&str], chosen: usize, size: f32, font: iced::Font, on: impl Fn(usize) -> M) -> Element<'a, M> {
    let cell = |(i, w): (usize, &&str)| -> Element<'a, M> {
        let ink = if i == chosen { theme::text() } else { theme::text_dim() };
        let words = text(label(w)).type_size(size).font(font).color(ink).wrapping(text::Wrapping::None);
        button(container(words).center(Length::Fill)).padding(0).width(Length::Fill).height(HEIGHT).style(bare).on_press(on(i)).into()
    };
    let cells = iced::widget::Row::from_iter(words.iter().enumerate().map(cell));
    under(container(cells).padding([PAD[0], 0.0]).into(), Lines { n: words.len(), chosen: Some(chosen), pad: (0.0, 0.0) })
}

/// The lines of `n` tabs, equally wide between the pads (none `chosen`: all side by side).
struct Lines {
    n: usize,
    chosen: Option<usize>,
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
        let mid = (top + foot) / 2.0;
        let stroke = Stroke::default().with_width(1.0).with_color(theme::line_tabs());
        // The crossing before tab `i` (none before the first nor after the last: the room's edges).
        let inner = bounds.width - self.pad.0 - self.pad.1;
        let cross = |i: usize| (i > 0 && i < self.n).then(|| Point::new(self.pad.0 + inner * i as f32 / self.n as f32, mid));
        // The line over tab `i`, left to right, from crossing to crossing.
        let over = |p: &mut canvas::path::Builder, i: usize| {
            match cross(i) {
                Some(m) => {
                    p.move_to(m);
                    sweep_out(p, m, Point::new(m.x + REACH, top));
                }
                None => p.move_to(Point::new(0.0, top)),
            }
            match cross(i + 1) {
                Some(m) => {
                    p.line_to(Point::new(m.x - REACH, top));
                    sweep_in(p, Point::new(m.x - REACH, top), m);
                }
                None => p.line_to(Point::new(bounds.width, top)),
            }
        };
        let Some(on) = self.chosen else {
            for i in 0..self.n {
                f.stroke(&Path::new(|p| over(p, i)), stroke);
            }
            return vec![f.into_geometry()];
        };
        for i in (0..self.n).filter(|i| *i != on) {
            let ground = Path::new(|p| {
                over(p, i);
                // Back along the foot: swept to the chosen tab's crossing, straight down to
                // another closed one's.
                match cross(i + 1) {
                    Some(m) if i + 1 == on => sweep_out(p, m, Point::new(m.x - REACH, foot)),
                    m => p.line_to(Point::new(m.map_or(bounds.width, |m| m.x), foot)),
                }
                match cross(i) {
                    Some(m) if i == on + 1 => {
                        p.line_to(Point::new(m.x + REACH, foot));
                        sweep_in(p, Point::new(m.x + REACH, foot), m);
                    }
                    m => p.line_to(Point::new(m.map_or(0.0, |m| m.x), foot)),
                }
                p.close();
            });
            f.fill(&ground, theme::secondary_bg());
        }
        // Along the foot, up over the chosen tab and down again.
        let along = Path::new(|p| {
            if let Some(m) = cross(on) {
                p.move_to(Point::new(0.0, foot));
                p.line_to(Point::new(m.x - REACH, foot));
                sweep_in(p, Point::new(m.x - REACH, foot), m);
            }
            over(p, on);
            if let Some(m) = cross(on + 1) {
                sweep_out(p, m, Point::new(m.x + REACH, foot));
                p.line_to(Point::new(bounds.width, foot));
            }
        });
        f.stroke(&along, stroke);
        // (The other tabs' own lines over them: only hinted at, their ground sets them apart.)
        for i in (0..self.n).filter(|i| *i != on) {
            f.stroke(&Path::new(|p| over(p, i)), stroke.with_color(theme::fade(theme::line_tabs(), 0.35)));
        }
        vec![f.into_geometry()]
    }
}
