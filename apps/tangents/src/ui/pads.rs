//! How the inspector lays out its xy pads (the tg- instruments' and effects', the built-in
//! synth's), so no panel drifts from the others. One builder for every row:
//!
//! - every pad sharing its row is **square**, its side what its row gives it ([`side`]): two
//!   pads side by side share the row ([`pair`]), [`PAD_GAP`] between them, never stacked; a row
//!   with a slider either side ([`flanked`]: slider · pad · pad · slider) gives them what the sliders' columns
//!   leave; no pad grows past [`MAX_SIDE`]. A pad alone in its row ([`alone`]: tg-brick's,
//!   tg-space's, tg-dub's, a drum track's variance) is as wide as the row and one pad side
//!   tall: a wide rectangle, its drawing laid out for the box it is given;
//! - over each pad its name (a caption), under it its two values: across at the left, up at the
//!   right ([`cell`]). The pad itself carries only its four axis words;
//! - a flanked row's sliders ([`fit_beside`]): each centred in its column, its track running exactly
//!   from the pad's top edge to its bottom edge, its label on the pads' values line.
//!
//! The row spans the inspector's content edge to edge (see [`inner`]).

use crate::ui::fader::{self, Fader};
use crate::ui::theme::Typeset as _;
use crate::ui::theme;
use iced::widget::{Row, column, container, row, space, text};
use iced::{Element, Length};

/// Between the pads of a row, and between a flanked row's columns.
pub const PAD_GAP: f32 = 8.0;
/// A pad's name and values lines (a caption's line, rounded up), and the room between them and
/// the pad.
pub const CAPTION_H: f32 = 14.0;
pub const CELL_GAP: f32 = 3.0;
/// A flanked row's slider column at its least.
pub const SIDE_W: f32 = 26.0;
/// The most a pad's side grows to (in a wide panel).
pub const MAX_SIDE: f32 = 160.0;
/// The inspector's content is the panel's width less this (its margins and scroll room).
pub const INSPECTOR_CHROME: f32 = 40.0;

/// The inspector's content width in a panel `pane_w` wide.
pub fn inner(pane_w: f32) -> f32 {
    pane_w - INSPECTOR_CHROME
}

/// A pad's side in a row `inner` wide: a pair's, or (`flanked`) a slider · pad · pad · slider
/// row's.
pub fn side(inner: f32, flanked: bool) -> f32 {
    let room = if flanked { inner - 2.0 * SIDE_W - 2.0 * PAD_GAP } else { inner };
    ((room - PAD_GAP) / 2.0).floor().clamp(40.0, MAX_SIDE)
}

/// A flanked row's slider columns' width (each), its pads `side` wide.
pub fn side_column(inner: f32, side: f32) -> f32 {
    ((inner - 2.0 * side - 3.0 * PAD_GAP) / 2.0).max(SIDE_W)
}

/// A caption line, its words in its middle.
fn line<'a, M: 'a>(e: impl Into<Element<'a, M>>) -> Element<'a, M> {
    container(e).height(CAPTION_H).center_y(CAPTION_H).into()
}

/// A pad `side` square with its name over it (none: no caption) and its two values (across, up)
/// under it.
pub fn cell<'a, M: 'a>(name: Option<&str>, pad: Element<'a, M>, values: (String, String), side: f32) -> Element<'a, M> {
    framed(name, pad, values, side, side)
}

/// A graph as wide as two pads `side` square and their gap, and as tall as one, with its name
/// and values lines (as [`cell`]): a flanked row's middle (see [`flanked_one`]).
pub fn wide<'a, M: 'a>(name: Option<&str>, graph: Element<'a, M>, values: (String, String), side: f32) -> Element<'a, M> {
    framed(name, graph, values, 2.0 * side + PAD_GAP, side)
}

/// A pad alone in its row: as wide as the row (its content edge to edge), as tall as a pad
/// `side` square, with its name and values lines (as [`cell`]).
pub fn alone<'a, M: 'a>(name: Option<&str>, pad: Element<'a, M>, values: (String, String), side: f32) -> Element<'a, M> {
    framed(name, pad, values, Length::Fill, side)
}

/// The id of an [`alone`] pad's box (what the window's geometry tests measure).
pub const ALONE_ID: &str = "pads.alone";

fn framed<'a, M: 'a>(name: Option<&str>, pad: Element<'a, M>, values: (String, String), side: impl Into<Length> + Copy, tall: f32) -> Element<'a, M> {
    let value = |s: String| text(s).type_size(theme::CAPTION).color(theme::text_dim()).wrapping(text::Wrapping::None);
    let under = row![value(values.0), space().width(Length::Fill), value(values.1)].spacing(4);
    let mut col = column![].spacing(CELL_GAP).width(side);
    if let Some(n) = name {
        col = col.push(line(text(n.to_string()).type_size(theme::CAPTION).color(theme::text_faint()).wrapping(text::Wrapping::None)));
    }
    let mut boxed = container(pad).width(side).height(tall);
    if side.into() == Length::Fill {
        boxed = boxed.id(iced::advanced::widget::Id::new(ALONE_ID));
    }
    col.push(boxed).push(container(line(under)).width(Length::Fill).clip(true)).into()
}

/// Two pads (see [`cell`]) side by side, spanning the row.
pub fn pair<'a, M: 'a>(a: Element<'a, M>, b: Element<'a, M>) -> Element<'a, M> {
    let r = Row::new().push(a).push(b).spacing(PAD_GAP);
    container(r).width(Length::Fill).center_x(Length::Fill).into()
}

/// A row `inner` wide: `left` (a slider, see [`fit_beside`]), two pads `side` square (see
/// [`cell`], named), `right` (a slider): each slider centred in its column, the columns and the
/// pads [`PAD_GAP`] apart.
pub fn flanked<'a, M: 'a>(inner: f32, side: f32, left: Element<'a, M>, a: Element<'a, M>, b: Element<'a, M>, right: Element<'a, M>) -> Element<'a, M> {
    let w = side_column(inner, side);
    // The fader's track starts `fader::PAD` under its top: its top that far over the pad's.
    let column = |e: Element<'a, M>| -> Element<'a, M> {
        column![space().height(CAPTION_H + CELL_GAP - fader::PAD), container(e).width(w).center_x(w)].width(w).into()
    };
    row![column(left), a, b, column(right)].spacing(PAD_GAP).width(Length::Fill).into()
}

/// The id of a pad's footer (see [`footed`]: what the window's geometry tests measure).
pub const FOOT_ID: &str = "pads.foot";
/// The room between a pad's values line and its footer.
pub const FOOT_GAP: f32 = 8.0;

/// A pad's cell (see [`cell`]) `side` wide with `foot` under it, in the pad's column: the pad's
/// own options (in a [`flanked`] row each pad may have its own; the row is as tall as the taller
/// of them, the side sliders unmoved).
pub fn footed<'a, M: 'a>(cell: Element<'a, M>, foot: Element<'a, M>, side: f32) -> Element<'a, M> {
    column![cell, container(foot).width(side).id(iced::advanced::widget::Id::new(FOOT_ID))].spacing(FOOT_GAP).width(side).into()
}

/// [`flanked`] with one graph (see [`wide`]) in the pads' place.
pub fn flanked_one<'a, M: 'a>(inner: f32, side: f32, left: Element<'a, M>, mid: Element<'a, M>, right: Element<'a, M>) -> Element<'a, M> {
    let w = side_column(inner, side);
    let column = |e: Element<'a, M>| -> Element<'a, M> {
        column![space().height(CAPTION_H + CELL_GAP - fader::PAD), container(e).width(w).center_x(w)].width(w).into()
    };
    row![column(left), mid, column(right)].spacing(PAD_GAP).width(Length::Fill).into()
}

/// `f` as a flanked row's slider beside pads `side` square: its track as tall as a pad, its
/// label's middle on the values line's.
pub fn fit_beside(f: &mut Fader, side: f32) {
    f.label_gap = label_gap();
    f.height = fader::PAD + side + f.label_gap + fader::LABEL_H;
}

/// A side slider's room between its track and label: its label's middle where the values line's
/// is (that line [`CELL_GAP`] under the pad, [`CAPTION_H`] tall).
fn label_gap() -> f32 {
    CELL_GAP + CAPTION_H / 2.0 - (fader::LABEL_H / 2.0 - 1.0)
}

/// Where a flanked row's parts are, down from the row's top, for pads `side` square (what
/// [`flanked`], [`cell`] and [`fit_beside`] lay out): the pad's top and foot, the values line's
/// middle, a slider's track top and foot and its label's middle.
#[cfg(test)]
pub fn geometry(side: f32) -> [f32; 6] {
    let pad_top = CAPTION_H + CELL_GAP;
    let pad_foot = pad_top + side;
    let values = pad_foot + CELL_GAP + CAPTION_H / 2.0;
    let mut f = Fader::new(0.5, String::new());
    f.label = Some("x".into());
    fit_beside(&mut f, side);
    let at = CAPTION_H + CELL_GAP - fader::PAD;
    let (top, foot) = f.track();
    [pad_top, pad_foot, values, at + top, at + foot, at + f.label_mid()]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pads_are_square_and_their_rows_span_the_inspector_at_every_width() {
        // The narrowest inspector (the panel at its least) to a wide one.
        for pane in [320.0, 344.0, 440.0, 600.0, 900.0] {
            let inner = inner(pane);
            let p = side(inner, false);
            assert!(p <= MAX_SIDE && (p == MAX_SIDE || (2.0 * p + PAD_GAP - inner).abs() <= 1.0), "{pane}: a pair spans it: {p}");
            let f = side(inner, true);
            let w = side_column(inner, f);
            assert!(w >= SIDE_W, "{pane}");
            assert!((2.0 * w + 2.0 * f + 3.0 * PAD_GAP - inner).abs() <= 1.0, "{pane}: a flanked row spans it ({w} · {f})");
        }
        assert_eq!(side(280.0, true), 102.0, "the narrowest flanked pads");
        assert_eq!(side(280.0, false), 136.0, "the narrowest pair");
    }

    #[test]
    fn a_side_sliders_track_spans_the_pad_and_its_label_sits_on_the_values_line() {
        for s in [102.0, 136.0, 160.0] {
            let [pad_top, pad_foot, values, top, foot, label] = geometry(s);
            assert!((pad_foot - pad_top - s).abs() < 0.01);
            assert!((top - pad_top).abs() <= 0.5 && (foot - pad_foot).abs() <= 0.5, "{s}: the track {top}..{foot}, the pad {pad_top}..{pad_foot}");
            assert!((label - values).abs() <= 0.5, "{s}: the label at {label}, the values at {values}");
        }
    }
}
