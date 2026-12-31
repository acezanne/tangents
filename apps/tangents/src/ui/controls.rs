//! tangents' control vocabulary: one mark per kind of control, so it is always clear what can
//! be clicked and what it will do. Every clickable thing carries exactly one of these marks;
//! text with none is never clickable.
//!
//! - **toggle** (on or off by itself: monitor, click, snap …): a small LED before the label.
//!   Off, a hollow hairline ring and a dim label; on, a filled dot glowing in the accent (or the
//!   track's colour) and a bright label. No frame.
//! - **group** (one of a few: mono / stereo, a loop's bars …): the options in one shared
//!   hairline capsule, hairlines between them; the chosen one lit, the others dim. The shared
//!   frame says "one of these"; no LEDs.
//! - **tabs** (what is shown, not a setting): the mixer's pills, one per channel in its colour
//!   with its kind's icon; the current one filled and glowing, the others outlined.
//! - **action** (does something now: start, apply, export, fit …): an outlined pill of its own,
//!   brighter on hover, flashing on press; a panel's main action may wear the accent outline.
//!   Icon-only buttons keep their round shape.
//! - **stepper** (‹ 2 bars ›): the chevrons close against the value, one unit.
//! - **chooser** (opens a list): the label and a small caret.
//! - **readout** (status, values, names that do nothing): plain dim text, no mark, no hover.
//!
//! Shared: everything interactive brightens on hover and shows the pointer; disabled is about a
//! third as bright, with no hover and no pointer; a focused text field has the accent hairline.

use crate::ui::theme::Typeset as _;
use crate::ui::icons::{Icon, icon};
use crate::ui::theme::{self, accent, fade, ink, line_strong, surface, surface_3, text_dim, text_faint};
use iced::widget::{Row, button, container, row, space, text};
use iced::{Alignment, Background, Border, Color, Element, Length, Shadow, Theme, Vector};

/// The LED's diameter, and the gap after it.
pub const LED: f32 = 7.0;
const LED_GAP: f32 = 5.0;
/// Disabled controls: this much of their usual brightness.
pub const DISABLED: f32 = 0.33;

fn hot(s: button::Status) -> bool {
    matches!(s, button::Status::Hovered | button::Status::Pressed)
}

fn edge(color: Color, width: f32, radius: f32) -> Border {
    Border { color, width, radius: radius.into() }
}

/// The LED: a hollow ring when off, a glowing dot in `color` when on.
pub fn led<'a, M: 'a>(on: bool, color: Color, enabled: bool) -> Element<'a, M> {
    let a = if enabled { 1.0 } else { DISABLED };
    container(space())
        .width(LED)
        .height(LED)
        .style(move |_| container::Style {
            background: on.then(|| Background::Color(fade(color, a))),
            border: edge(if on { fade(color, a) } else { ink((150.0 * a) as u8) }, 1.0, LED / 2.0),
            shadow: if on && enabled { Shadow { color: fade(color, 0.7), offset: Vector::ZERO, blur_radius: 6.0 } } else { Shadow::default() },
            ..container::Style::default()
        })
        .into()
}

/// A bead's diameter, its ring's weight and brightness (alpha of white) when off.
pub const BEAD: f32 = LED + 1.0;
pub const BEAD_RING_W: f32 = 1.0;
pub const BEAD_RING: f32 = 150.0;

/// A bead on one of the mixer's wires (mute, solo): the LED, its hollow ring filled with the
/// panel's dark so the wire does not run through it. (The welcome wordmark's handles are drawn
/// as these too: see `ui::wordmark`.)
pub fn bead<'a, M: 'a>(on: bool, color: Color, dim: bool) -> Element<'a, M> {
    let a = if dim { 0.5 } else { 1.0 };
    container(space())
        .width(BEAD)
        .height(BEAD)
        .style(move |_| container::Style {
            background: Some(Background::Color(if on { fade(color, a) } else { theme::background() })),
            border: edge(if on { fade(color, a) } else { ink((BEAD_RING * a) as u8) }, BEAD_RING_W, BEAD / 2.0),
            shadow: if on { Shadow { color: fade(color, 0.7 * a), offset: Vector::ZERO, blur_radius: 6.0 } } else { Shadow::default() },
            ..container::Style::default()
        })
        .into()
}

/// A mute or solo ring's side (the canvas list's margin, the track headers').
pub const RING: f32 = 9.0;

/// A mute or solo ring in `color`: faint while off; a filled dot, lit, while on.
pub fn ring<'a, M: 'a>(on: bool, color: Color) -> Element<'a, M> {
    container(space().width(RING).height(RING))
        .style(move |_| container::Style {
            background: on.then_some(Background::Color(color)),
            border: edge(if on { color } else { fade(color, 0.6) }, 1.0, RING / 2.0),
            shadow: if on { Shadow { color: fade(color, 0.6), offset: Vector::ZERO, blur_radius: 5.0 } } else { Shadow::default() },
            ..container::Style::default()
        })
        .into()
}

/// A toggle's button: no frame; the label dim off, bright on, brighter on hover.
pub fn toggle_style(on: bool) -> impl Fn(&Theme, button::Status) -> button::Style {
    move |_, status| button::Style {
        background: hot(status).then(|| Background::Color(ink(10))),
        text_color: match status {
            button::Status::Disabled => fade(text_dim(), DISABLED),
            _ if on || hot(status) => theme::text(),
            _ => text_dim(),
        },
        border: edge(Color::TRANSPARENT, 0.0, 999.0),
        shadow: Shadow::default(),
        snap: true,
    }
}

/// [`toggle_style`] with what drives it marked (see [`Mark`]): driven, its label in the accent.
pub fn toggle_style_mark(on: bool, mark: Mark) -> impl Fn(&Theme, button::Status) -> button::Style {
    let base = toggle_style(on);
    move |t, status| {
        let mut s = base(t, status);
        if mark == Mark::Driven && status != button::Status::Disabled {
            s.text_color = accent();
        }
        s
    }
}

/// [`toggle`] with what drives it marked (see [`Mark`]).
pub fn toggle_marked<'a, M: Clone + 'a>(label: impl Into<String>, on: bool, press: Option<M>, mark: Mark) -> Element<'a, M> {
    let enabled = press.is_some();
    let content = row![led(on, accent(), enabled), text(label.into()).type_size(theme::CAPTION)].spacing(LED_GAP).align_y(Alignment::Center);
    button(content).padding([3, 6]).style(toggle_style_mark(on, mark)).on_press_maybe(press).into()
}

/// A toggle lit in the accent: an LED and its label; `press` none: disabled.
pub fn toggle<'a, M: Clone + 'a>(label: impl Into<String>, on: bool, press: Option<M>) -> Element<'a, M> {
    toggle_in(label, on, accent(), press)
}

/// [`toggle`] on a caption's line: no higher than its words.
pub fn toggle_low<'a, M: Clone + 'a>(label: impl Into<String>, on: bool, press: Option<M>) -> Element<'a, M> {
    let label = text(label.into()).type_size(theme::CAPTION).line_height(1.0);
    let content = row![led(on, accent(), press.is_some()), label].spacing(LED_GAP).align_y(Alignment::Center);
    button(content).padding([0, 6]).style(toggle_style(on)).on_press_maybe(press).into()
}

/// A toggle lit in `color` (a track's own).
pub fn toggle_in<'a, M: Clone + 'a>(label: impl Into<String>, on: bool, color: Color, press: Option<M>) -> Element<'a, M> {
    let enabled = press.is_some();
    let content = row![led(on, color, enabled), text(label.into()).type_size(theme::CAPTION)].spacing(LED_GAP).align_y(Alignment::Center);
    button(content).padding([3, 6]).style(toggle_style(on)).on_press_maybe(press).into()
}

/// The capsule around a group's options.
pub fn capsule(_theme: &Theme) -> container::Style {
    container::Style { border: edge(line_strong(), 1.0, 999.0), ..container::Style::default() }
}

/// One option of a group: lit when chosen (full white on a lit pill), dim when not.
pub fn option_style(on: bool) -> impl Fn(&Theme, button::Status) -> button::Style {
    option_style_in(on, true)
}

/// [`option_style`] in a group that is `live` (any option can be pressed). The chosen option of
/// a live group is often not pressable (choosing it again does nothing): it stays lit. A group
/// with nothing to press is disabled as a whole, its chosen option too.
pub fn option_style_in(on: bool, live: bool) -> impl Fn(&Theme, button::Status) -> button::Style {
    move |_, status| button::Style {
        background: match status {
            button::Status::Disabled if on && !live => Some(Background::Color(fade(surface_3(), DISABLED))),
            _ if on => Some(Background::Color(surface_3())),
            _ => hot(status).then(|| Background::Color(ink(12))),
        },
        text_color: match status {
            button::Status::Disabled if on && live => theme::text(),
            button::Status::Disabled => fade(text_dim(), DISABLED),
            _ if on || hot(status) => theme::text(),
            _ => text_dim(),
        },
        border: edge(Color::TRANSPARENT, 0.0, 999.0),
        shadow: Shadow::default(),
        snap: true,
    }
}

/// How a bound choice's option shows what drives it (see `app::bind`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Mark {
    /// As usual.
    #[default]
    None,
    /// The option as it sounds while something drives it (rows, a loop tried, a controller):
    /// lit, its label in the accent.
    Driven,
    /// Its own setting under them: a faint accent hairline.
    Own,
}

/// [`option_style_in`] with what drives it marked (see [`Mark`]).
pub fn option_style_mark(on: bool, live: bool, mark: Mark) -> impl Fn(&Theme, button::Status) -> button::Style {
    let base = option_style_in(on, live);
    move |t, status| {
        let mut s = base(t, status);
        match mark {
            Mark::None => {}
            Mark::Driven => s.text_color = accent(),
            Mark::Own => s.border = edge(fade(accent(), 0.45), 1.0, 999.0),
        }
        s
    }
}

/// The least padding round an option's words: with it every group is as high as an action beside
/// it (see [`action`]), and no word crowds a hairline or the capsule's round ends.
const OPTION_PAD: [f32; 2] = [2.75, 7.0];
/// The least where a line is lower than an action, or its width scarce (asked for with 1 point
/// above and below, with 5 or fewer beside).
const TIGHT_PAD: [f32; 2] = [1.25, 5.0];

/// A group's options' padding, asked for as `pad`: [`OPTION_PAD`] at the least, or
/// [`TIGHT_PAD`] where it is asked for.
pub fn option_pad(pad: [f32; 2]) -> [f32; 2] {
    let y = if pad[0] <= 1.0 { TIGHT_PAD[0] } else { pad[0].max(OPTION_PAD[0]) };
    let x = if pad[1] <= TIGHT_PAD[1] { TIGHT_PAD[1] } else { pad[1].max(OPTION_PAD[1]) };
    [y, x]
}

/// The hairline between two options: none (its place kept) beside the `lit` one, whose pill
/// parts them already.
fn between<'a, M: 'a>(lit: bool, size: f32) -> Element<'a, M> {
    let c = if lit { Color::TRANSPARENT } else { line_strong() };
    container(space()).width(1).height((theme::sz(size) * 0.9).round()).style(theme::hairline(c)).into()
}

/// One of a few: `options` (label, chosen, press) in one hairline capsule, hairlines between.
pub fn group<'a, M: Clone + 'a>(options: Vec<(String, bool, Option<M>)>) -> Element<'a, M> {
    group_padded(options, [2.0, 9.0])
}

/// [`group`] with its options' own padding (vertical, horizontal).
pub fn group_padded<'a, M: Clone + 'a>(options: Vec<(String, bool, Option<M>)>, pad: [f32; 2]) -> Element<'a, M> {
    group_marked(options, pad, &[])
}

/// [`group`] with its options' text at `size` (the settings', which keep a larger floor:
/// see `app::settings_panel`), its padding grown to match.
pub fn group_sm<'a, M: Clone + 'a>(options: Vec<(String, bool, Option<M>)>, size: f32) -> Element<'a, M> {
    group_sized(options, [3.0, 10.0], &[], size)
}

/// [`group_padded`] with each option's [`Mark`] (`marks[i]`, none past its end).
pub fn group_marked<'a, M: Clone + 'a>(options: Vec<(String, bool, Option<M>)>, pad: [f32; 2], marks: &[Mark]) -> Element<'a, M> {
    group_sized(options, pad, marks, theme::CAPTION)
}

fn group_sized<'a, M: Clone + 'a>(options: Vec<(String, bool, Option<M>)>, pad: [f32; 2], marks: &[Mark], size: f32) -> Element<'a, M> {
    group_with(options, pad, marks, size, |_, b| b)
}

/// [`group`], option `i`'s button wrapped by `around(i, button)` (a right click of its own).
pub fn group_around<'a, M: Clone + 'a>(options: Vec<(String, bool, Option<M>)>, around: impl Fn(usize, Element<'a, M>) -> Element<'a, M>) -> Element<'a, M> {
    group_with(options, [2.0, 9.0], &[], theme::CAPTION, around)
}

fn group_with<'a, M: Clone + 'a>(
    options: Vec<(String, bool, Option<M>)>,
    pad: [f32; 2],
    marks: &[Mark],
    size: f32,
    around: impl Fn(usize, Element<'a, M>) -> Element<'a, M>,
) -> Element<'a, M> {
    let n = options.len();
    let live = options.iter().any(|o| o.2.is_some());
    let lit: Vec<bool> = options.iter().map(|o| o.1).collect();
    let pad = option_pad(pad);
    let mut r = Row::new().align_y(Alignment::Center);
    for (i, (label, on, press)) in options.into_iter().enumerate() {
        let b = button(text(label).type_size(size).wrapping(text::Wrapping::None)).padding(pad);
        let mark = marks.get(i).copied().unwrap_or_default();
        r = r.push(around(i, b.style(option_style_mark(on, live, mark)).on_press_maybe(press).into()));
        if i + 1 < n {
            r = r.push(between(lit[i] || lit[i + 1], size));
        }
    }
    container(r).padding(1).style(capsule).into()
}

/// The width a [`group_padded`] of `labels` takes (its options, the hairlines between, its
/// frame).
pub fn group_width(labels: &[&str], pad_x: f32) -> f32 {
    let pad_x = option_pad([0.0, pad_x])[1];
    let options: f32 = labels.iter().map(|l| theme::text_w(l, theme::CAPTION) + 2.0 * pad_x).sum();
    options + labels.len().saturating_sub(1) as f32 + 2.0
}

/// A choice's name as a switch shows it: how many of something as its figure ("one" is "1").
pub fn short(name: &str) -> &str {
    match name {
        "one" => "1",
        "two" => "2",
        _ => name,
    }
}

/// How a group of `labels` is laid out in `room` points: the options per capsule, one capsule
/// under the other. One capsule when they fit; else as few as fit, the options shared out
/// evenly (six that do not fit in one go three and three), in order.
pub fn group_rows(labels: &[&str], pad_x: f32, room: f32) -> Vec<usize> {
    let n = labels.len();
    for k in 1..=n.max(1) {
        let per = n.div_ceil(k);
        let rows: Vec<usize> = (0..k).map(|i| per.min(n.saturating_sub(i * per))).filter(|c| *c > 0).collect();
        let mut at = 0;
        let fits = rows.iter().all(|c| {
            let w = group_width(&labels[at..at + c], pad_x);
            at += c;
            w <= room
        });
        if fits {
            return rows;
        }
    }
    vec![1; n]
}

/// [`group_padded`] with a tip under each option (label, chosen, press, tip; empty: none), in capsules one
/// under the other, `rows` options each (see [`group_rows`]).
pub fn group_tipped<'a, M: Clone + 'a>(options: Vec<(String, bool, Option<M>, String)>, pad: [f32; 2], rows: &[usize]) -> Element<'a, M> {
    group_tipped_marked(options, pad, rows, &[])
}

/// [`group_tipped`] with each option's [`Mark`] (`marks[i]`, none past its end).
pub fn group_tipped_marked<'a, M: Clone + 'a>(options: Vec<(String, bool, Option<M>, String)>, pad: [f32; 2], rows: &[usize], marks: &[Mark]) -> Element<'a, M> {
    group_tipped_marked_around(options, pad, rows, marks, |_, b| b)
}

/// [`group_tipped_marked`], option `i`'s button wrapped by `around(i, button)` (see [`group_around`]).
pub fn group_tipped_marked_around<'a, M: Clone + 'a>(
    options: Vec<(String, bool, Option<M>, String)>,
    pad: [f32; 2],
    rows: &[usize],
    marks: &[Mark],
    around: impl Fn(usize, Element<'a, M>) -> Element<'a, M>,
) -> Element<'a, M> {
    let live = options.iter().any(|o| o.2.is_some());
    let lit: Vec<bool> = options.iter().map(|o| o.1).collect();
    let pad = option_pad(pad);
    let mut options = options.into_iter().enumerate();
    let mut col = iced::widget::Column::new().spacing(4);
    for &count in rows {
        let mut r = Row::new().align_y(Alignment::Center);
        for (i, (k, (label, on, press, tip))) in options.by_ref().take(count).enumerate() {
            if i > 0 {
                r = r.push(between(lit[k - 1] || lit[k], theme::CAPTION));
            }
            let mark = marks.get(k).copied().unwrap_or_default();
            let b = button(text(label).type_size(theme::CAPTION).wrapping(text::Wrapping::None)).padding(pad).style(option_style_mark(on, live, mark)).on_press_maybe(press);
            let b = around(k, b.into());
            if tip.is_empty() {
                r = r.push(b);
                continue;
            }
            let words = container(text(tip).type_size(theme::CAPTION)).padding([4, 8]).max_width(280).style(theme::popover);
            r = r.push(iced::widget::tooltip(b, words, iced::widget::tooltip::Position::Bottom).gap(4));
        }
        col = col.push(container(r).padding(1).style(capsule));
    }
    col.into()
}

/// An action's pill: outlined, brighter on hover, a flash on press; the main one in the accent.
pub fn action_style(primary: bool) -> impl Fn(&Theme, button::Status) -> button::Style {
    move |_, status| {
        let rest = if primary { fade(accent(), 0.7) } else { line_strong() };
        let (fill, ink, line) = match status {
            button::Status::Disabled => (None, fade(text_dim(), DISABLED), fade(rest, DISABLED)),
            button::Status::Hovered => (Some(surface()), theme::text(), if primary { accent() } else { ink(90) }),
            button::Status::Pressed => (Some(ink(48)), theme::text(), if primary { accent() } else { ink(120) }),
            button::Status::Active => (None, if primary { theme::text() } else { text_dim() }, rest),
        };
        button::Style {
            background: fill.map(Background::Color),
            text_color: ink,
            border: edge(line, 1.0, 999.0),
            shadow: Shadow::default(),
            snap: true,
        }
    }
}

/// An action's padding: as high as a group's capsule.
const ACTION_PAD: [f32; 2] = [OPTION_PAD[0] + 1.0, 11.0];

/// An action: an outlined pill with `label`; `press` none: disabled.
pub fn action<'a, M: Clone + 'a>(label: impl Into<String>, press: Option<M>) -> Element<'a, M> {
    button(text(label.into()).type_size(theme::CAPTION).wrapping(text::Wrapping::None))
        .padding(ACTION_PAD)
        .style(action_style(false))
        .on_press_maybe(press)
        .into()
}

/// [`action`] with its text at `size` (the settings': see `app::settings_panel`).
pub fn action_sm<'a, M: Clone + 'a>(label: impl Into<String>, press: Option<M>, size: f32) -> Element<'a, M> {
    button(text(label.into()).type_size(size).wrapping(text::Wrapping::None))
        .padding([4, 12])
        .style(action_style(false))
        .on_press_maybe(press)
        .into()
}

/// [`action`] larger, where a page has the room (a session's); `primary`: in the accent outline.
pub fn action_lg<'a, M: Clone + 'a>(label: impl Into<String>, press: Option<M>, primary: bool) -> Element<'a, M> {
    button(text(label.into()).type_size(theme::TEXT_MD + 1.0).wrapping(text::Wrapping::None))
        .padding([7, 18])
        .style(action_style(primary))
        .on_press_maybe(press)
        .into()
}

/// A panel's main action, in the accent outline.
pub fn primary<'a, M: Clone + 'a>(label: impl Into<String>, press: Option<M>) -> Element<'a, M> {
    button(text(label.into()).type_size(theme::CAPTION).wrapping(text::Wrapping::None))
        .padding(ACTION_PAD)
        .style(action_style(true))
        .on_press_maybe(press)
        .into()
}

/// A stepper's chevron.
fn chevron<'a, M: Clone + 'a>(which: Icon, press: Option<M>) -> Element<'a, M> {
    let ink = if press.is_some() { text_dim() } else { fade(text_dim(), DISABLED) };
    button(container(icon(which, 10.0, ink)).center(Length::Fill))
        .width(16)
        .height(20)
        .padding(0)
        .style(theme::icon_button(false))
        .on_press_maybe(press)
        .into()
}

/// A stepper: ‹ value › as one unit, the value `w` wide.
pub fn stepper<'a, M: Clone + 'a>(value: impl Into<String>, w: f32, down: Option<M>, up: Option<M>) -> Element<'a, M> {
    let v = container(text(value.into()).type_size(theme::TEXT_SM).wrapping(text::Wrapping::None)).width(w).center_x(w);
    row![chevron(Icon::ChevronLeft, down), v, chevron(Icon::ChevronRight, up)].align_y(Alignment::Center).into()
}

/// A chooser's caret, after its label: down, and up while its popover is open.
pub fn caret<'a, M: 'a>(open: bool) -> Element<'a, M> {
    crate::ui::chevron::placed(open, 9.0, if open { theme::text() } else { text_faint() })
}

/// A chooser's content: `label` (an element) and the caret.
pub fn with_caret<'a, M: 'a>(label: impl Into<Element<'a, M>>, open: bool) -> Element<'a, M> {
    row![label.into(), caret(open)].spacing(4).align_y(Alignment::Center).into()
}

#[cfg(test)]
#[path = "controls/tests.rs"]
mod tests;
