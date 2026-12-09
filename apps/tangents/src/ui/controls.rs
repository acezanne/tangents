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
//! - **tabs** (what is shown, not a setting): labels on a shared hairline, the current one bright
//!   with a short glowing underline. No frame.
//! - **action** (does something now: start, apply, export, fit …): an outlined pill of its own,
//!   brighter on hover, flashing on press; a panel's main action may wear the accent outline.
//!   Icon-only buttons keep their round shape.
//! - **stepper** (‹ 2 bars ›): the chevrons close against the value, one unit.
//! - **chooser** (opens a list): the label and a small caret.
//! - **readout** (status, values, names that do nothing): plain dim text, no mark, no hover.
//!
//! Shared: everything interactive brightens on hover and shows the pointer; disabled is about a
//! third as bright, with no hover and no pointer; a focused text field has the accent hairline.

use crate::ui::icons::{Icon, icon};
use crate::ui::theme::{self, ACCENT, LINE_STRONG, SURFACE, SURFACE_3, TEXT, TEXT_DIM, TEXT_FAINT, fade, white};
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
            border: edge(if on { fade(color, a) } else { white((150.0 * a) as u8) }, 1.0, LED / 2.0),
            shadow: if on && enabled { Shadow { color: fade(color, 0.7), offset: Vector::ZERO, blur_radius: 6.0 } } else { Shadow::default() },
            ..container::Style::default()
        })
        .into()
}

/// A toggle's button: no frame; the label dim off, bright on, brighter on hover.
pub fn toggle_style(on: bool) -> impl Fn(&Theme, button::Status) -> button::Style {
    move |_, status| button::Style {
        background: hot(status).then(|| Background::Color(white(10))),
        text_color: match status {
            button::Status::Disabled => fade(TEXT_DIM, DISABLED),
            _ if on || hot(status) => TEXT,
            _ => TEXT_DIM,
        },
        border: edge(Color::TRANSPARENT, 0.0, 999.0),
        shadow: Shadow::default(),
        snap: true,
    }
}

/// A toggle lit in the accent: an LED and its label; `press` none: disabled.
pub fn toggle<'a, M: Clone + 'a>(label: impl Into<String>, on: bool, press: Option<M>) -> Element<'a, M> {
    toggle_in(label, on, ACCENT, press)
}

/// A toggle lit in `color` (a track's own).
pub fn toggle_in<'a, M: Clone + 'a>(label: impl Into<String>, on: bool, color: Color, press: Option<M>) -> Element<'a, M> {
    let enabled = press.is_some();
    let content = row![led(on, color, enabled), text(label.into()).size(theme::CAPTION)].spacing(LED_GAP).align_y(Alignment::Center);
    button(content).padding([3, 6]).style(toggle_style(on)).on_press_maybe(press).into()
}

/// The capsule around a group's options.
pub fn capsule(_theme: &Theme) -> container::Style {
    container::Style { border: edge(LINE_STRONG, 1.0, 999.0), ..container::Style::default() }
}

/// One option of a group: lit when chosen.
pub fn option_style(on: bool) -> impl Fn(&Theme, button::Status) -> button::Style {
    move |_, status| button::Style {
        background: if on { Some(Background::Color(SURFACE_3)) } else { hot(status).then(|| Background::Color(white(12))) },
        text_color: match status {
            button::Status::Disabled => fade(TEXT_FAINT, DISABLED),
            _ if on || hot(status) => TEXT,
            _ => TEXT_FAINT,
        },
        border: edge(Color::TRANSPARENT, 0.0, 999.0),
        shadow: Shadow::default(),
        snap: true,
    }
}

/// One of a few: `options` (label, chosen, press) in one hairline capsule, hairlines between.
pub fn group<'a, M: Clone + 'a>(options: Vec<(String, bool, Option<M>)>) -> Element<'a, M> {
    group_padded(options, [2.0, 9.0])
}

/// [`group`] with its options' own padding (vertical, horizontal).
pub fn group_padded<'a, M: Clone + 'a>(options: Vec<(String, bool, Option<M>)>, pad: [f32; 2]) -> Element<'a, M> {
    let n = options.len();
    let mut r = Row::new().align_y(Alignment::Center);
    for (i, (label, on, press)) in options.into_iter().enumerate() {
        r = r
            .push(button(text(label).size(theme::CAPTION).wrapping(text::Wrapping::None)).padding(pad).style(option_style(on)).on_press_maybe(press));
        if i + 1 < n {
            r = r.push(container(space()).width(1).height(10).style(theme::hairline(LINE_STRONG)));
        }
    }
    container(r).padding(1).style(capsule).into()
}

/// A tab's own look: no frame; hover brightens behind it. Its mark is [`underline`].
pub fn tab_style(_on: bool) -> impl Fn(&Theme, button::Status) -> button::Style {
    move |_, status| {
        let fill = match status {
            button::Status::Hovered | button::Status::Pressed => Some(Background::Color(white(14))),
            _ => None,
        };
        button::Style { background: fill, text_color: TEXT, border: edge(Color::TRANSPARENT, 0.0, 3.0), shadow: Shadow::default(), snap: true }
    }
}

/// A tab's underline, 2 px high, as wide as its tab: the current one's glows in `color`; the
/// others show the shared baseline (a hairline along its bottom).
pub fn underline<'a, M: 'a>(on: bool, color: Color) -> Element<'a, M> {
    let mark = if on {
        container(space()).width(Length::Fill).height(2).style(move |_| container::Style {
            background: Some(Background::Color(color)),
            shadow: Shadow { color: fade(color, 0.7), offset: Vector::ZERO, blur_radius: 6.0 },
            ..container::Style::default()
        })
    } else {
        container(space()).width(Length::Fill).height(1).style(theme::hairline(LINE_STRONG))
    };
    container(mark).width(Length::Fill).height(2).align_bottom(2).into()
}

/// An action's pill: outlined, brighter on hover, a flash on press; the main one in the accent.
pub fn action_style(primary: bool) -> impl Fn(&Theme, button::Status) -> button::Style {
    move |_, status| {
        let rest = if primary { fade(ACCENT, 0.7) } else { LINE_STRONG };
        let (fill, ink, line) = match status {
            button::Status::Disabled => (None, fade(TEXT_DIM, DISABLED), fade(rest, DISABLED)),
            button::Status::Hovered => (Some(SURFACE), TEXT, if primary { ACCENT } else { white(90) }),
            button::Status::Pressed => (Some(white(48)), TEXT, if primary { ACCENT } else { white(120) }),
            button::Status::Active => (None, if primary { TEXT } else { TEXT_DIM }, rest),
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

/// An action: an outlined pill with `label`; `press` none: disabled.
pub fn action<'a, M: Clone + 'a>(label: impl Into<String>, press: Option<M>) -> Element<'a, M> {
    button(text(label.into()).size(theme::CAPTION).wrapping(text::Wrapping::None))
        .padding([2, 10])
        .style(action_style(false))
        .on_press_maybe(press)
        .into()
}

/// A panel's main action, in the accent outline.
pub fn primary<'a, M: Clone + 'a>(label: impl Into<String>, press: Option<M>) -> Element<'a, M> {
    button(text(label.into()).size(theme::CAPTION).wrapping(text::Wrapping::None))
        .padding([2, 10])
        .style(action_style(true))
        .on_press_maybe(press)
        .into()
}

/// A stepper's chevron.
fn chevron<'a, M: Clone + 'a>(which: Icon, press: Option<M>) -> Element<'a, M> {
    let ink = if press.is_some() { TEXT_DIM } else { fade(TEXT_DIM, DISABLED) };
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
    let v = container(text(value.into()).size(theme::TEXT_SM).wrapping(text::Wrapping::None)).width(w).center_x(w);
    row![chevron(Icon::ChevronLeft, down), v, chevron(Icon::ChevronRight, up)].align_y(Alignment::Center).into()
}

/// A chooser's caret, after its label.
pub fn caret<'a, M: 'a>(open: bool) -> Element<'a, M> {
    icon(Icon::ChevronDown, 9.0, if open { TEXT } else { TEXT_FAINT })
}

/// A chooser's content: `label` (an element) and the caret.
pub fn with_caret<'a, M: 'a>(label: impl Into<Element<'a, M>>, open: bool) -> Element<'a, M> {
    row![label.into(), caret(open)].spacing(4).align_y(Alignment::Center).into()
}
