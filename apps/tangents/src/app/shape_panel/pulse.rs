//! The panel's pulse (see `model::pulse`): its line, and opened under it, from edge to edge,
//! "on note change", the grids, euclidean patterns, and two numbers for any other. It stays open
//! while patterns are tried; its line again, escape or a press outside the panel folds it.

use super::{HEAD_H, LINE_H, Rows, words};
use crate::app::draw_aids::Common;
use crate::app::tips::{ROW_GAP, TipMsg};
use crate::app::{Message, Tangents};
use crate::model::grid::GRIDS;
use crate::model::pulse::{Euclid, MOST, PICKS, Pulse};
use crate::state::Popup;
use crate::ui::controls;
use crate::ui::icons::{Icon, icon};
use crate::ui::shape_glyph::Steps;
use crate::ui::theme::{self, Typeset as _};
use iced::widget::{Column, Row, Space, button, container, row, text};
use iced::{Alignment, Element, Length};

/// A choice's height, choices to a line, the space between them.
const CHOICE_H: f32 = 20.0;
const A_LINE: usize = 3;
const CHOICE_GAP: f32 = 3.0;
/// The picture of the pattern's bar.
const BAR_H: f32 = 10.0;
/// A number's chevrons.
const CHEVRON_W: f32 = 14.0;
const CHEVRON_H: f32 = 11.0;
/// The lock beside the pulse's line.
const LOCK_W: f32 = 18.0;

/// A pulse in a word or two.
fn label(p: Pulse) -> String {
    match p {
        Pulse::Change => "on note change".into(),
        Pulse::Fixed(None) => "grid".into(),
        Pulse::Fixed(Some(g)) => g.label(),
        Pulse::Euclid(e) => e.label(),
    }
}

/// A pulse to pick, lit when it is the one.
fn choice<'a>(p: Pulse, now: Option<Pulse>) -> Element<'a, Message> {
    let words = text(label(p)).type_size(theme::CAPTION).wrapping(text::Wrapping::None);
    button(container(words).center(Length::Fill))
        .width(Length::Fill)
        .height(CHOICE_H)
        .padding(0)
        .style(controls::option_style(now == Some(p)))
        .on_press(Message::Tip(TipMsg::Pulse(p)))
        .into()
}

/// `picks` in lines of [`A_LINE`], and their height.
fn choices<'a>(picks: impl Iterator<Item = Pulse>, now: Option<Pulse>) -> (Element<'a, Message>, f32) {
    let picks: Vec<Pulse> = picks.collect();
    let lines = picks.chunks(A_LINE).map(|l| Row::with_children(l.iter().map(|p| choice(*p, now))).spacing(CHOICE_GAP).into());
    let n = picks.len().div_ceil(A_LINE) as f32;
    (Column::with_children(lines).spacing(CHOICE_GAP).into(), n * CHOICE_H + (n - 1.0) * CHOICE_GAP)
}

/// A number and its up and down chevrons (none: at its limit).
fn number<'a>(v: u8, up: Option<Pulse>, down: Option<Pulse>) -> Element<'a, Message> {
    let chevron = |which: Icon, to: Option<Pulse>| {
        let ink = if to.is_some() { theme::text_dim() } else { theme::fade(theme::text_dim(), controls::DISABLED) };
        button(container(icon(which, 9.0, ink)).center(Length::Fill))
            .width(CHEVRON_W)
            .height(CHEVRON_H)
            .padding(0)
            .style(theme::trigger(false))
            .on_press_maybe(to.map(|p| Message::Tip(TipMsg::Pulse(p))))
    };
    let digits = text(v.to_string()).type_size(theme::TEXT_SM).color(theme::text()).wrapping(text::Wrapping::None);
    row![container(digits).width(16).align_right(16), iced::widget::column![chevron(Icon::ChevronUp, up), chevron(Icon::ChevronDown, down)]]
        .spacing(1)
        .align_y(Alignment::Center)
        .into()
}

/// Screenshot steps (see `look`): `pulse-open` (the panel's pulse opened or folded),
/// `pulse-unlock` and `pulse-lock` (the selected shapes' pulse unlocked, locked again),
/// `pulse:<k>,<n>` (the selected shapes on that euclidean pulse). None: not one of these.
pub(in crate::app) fn look_step(app: &mut Tangents, name: &str) -> Option<bool> {
    if name == "pulse-unlock" || name == "pulse-lock" {
        app.set_pulse_locked(name == "pulse-lock");
        return Some(true);
    }
    if name == "pulse-open" {
        let _ = app.update(Message::Toggle(Popup::Pulse));
        return Some(true);
    }
    let (k, n) = name.strip_prefix("pulse:")?.split_once(',')?;
    let (Ok(k), Ok(n)) = (k.parse(), n.parse()) else { return Some(false) };
    app.set_shape_pulse(Pulse::Euclid(Euclid { k, n }));
    Some(true)
}

impl Tangents {
    /// Whether the pulse is open: as any dropdown (escape and a press elsewhere fold it).
    pub(in crate::app) fn pulse_open(&self) -> bool {
        self.view.popup == Some(Popup::Pulse) && self.shape_pulse().is_some()
    }

    pub(in crate::app) fn pulse_fold(&mut self) {
        if self.view.popup == Some(Popup::Pulse) {
            self.view.popup = None;
        }
    }

    /// The pulse's line: what it is now; a press opens it or folds it.
    pub(super) fn pulse_row(&self) -> Element<'_, Message> {
        let (now, open) = (self.shape_pulse(), self.pulse_open());
        let live = now.is_some();
        let value = match &now {
            // (Short: the lock is on the line too.)
            Some(Common::All(Pulse::Change)) => "note change".into(),
            Some(Common::All(p)) => label(*p),
            Some(Common::Mixed) => "mixed".into(),
            None => "–".into(),
        };
        // (Unlocked: kept for when it is locked again, without effect now.)
        let ink = if live && self.pulse_locked() != Some(false) { theme::text() } else { theme::text_faint() };
        let chevron = icon(if open { Icon::ChevronDown } else { Icon::ChevronRight }, 10.0, theme::text_faint());
        let line = row![words("pulse", theme::text_dim()), Space::new().width(Length::Fill), words(value, ink), chevron]
            .spacing(5)
            .align_y(Alignment::Center);
        let b = button(container(line).center_y(Length::Fill))
            .width(Length::Fill)
            .height(LINE_H)
            .padding(0)
            .style(|t, s| button::Style { background: None, border: Default::default(), ..theme::trigger(false)(t, s) })
            .on_press_maybe(live.then_some(Message::Toggle(Popup::Pulse)));
        let tip = match (live, self.pulse_locked()) {
            (false, _) => "not for these shapes: they play notes of their own",
            (true, Some(false)) => "where its notes begin again once it is locked",
            _ => "where its notes begin again",
        };
        let b = crate::app::tools::tipped(b, tip.into());
        let Some(locked) = self.pulse_locked() else { return b };
        // The lock: on as the shape was drawn, its notes where the pulse has them.
        let lock = button(
            container(icon(if locked { Icon::Lock } else { Icon::LockOpen }, 13.0, if locked { theme::accent() } else { theme::text_dim() }))
                .center(Length::Fill),
        )
        .width(LOCK_W)
        .height(LINE_H)
        .padding(0)
        .style(theme::icon_button(locked))
        .on_press(Message::Tip(TipMsg::PulseLock(!locked)));
        let about = if locked {
            "locked: the notes are where the pulse has them.\nclick: unlock, to drag each note freely in time and pitch,\ndelete it or begin one anywhere (double-click)"
        } else {
            "unlocked: the notes are where you put them.\nclick: lock, the notes on the pulse again\n(times set by hand are gone, the curve stays)"
        };
        row![b, crate::app::tools::tipped(lock, about.into())].spacing(2).align_y(Alignment::Center).height(LINE_H).into()
    }

    /// The pulse opened.
    pub(super) fn pulse_band(&self) -> Rows<'_> {
        let now = self.shape_pulse().and_then(|p| if let Common::All(p) = p { Some(p) } else { None });
        let mut rows = Rows::default();
        rows.push("on note change", choice(Pulse::Change, now), CHOICE_H);
        rows.push("fixed", words("fixed", theme::text_faint()), HEAD_H);
        let (grids, h) = choices(std::iter::once(None).chain(GRIDS.map(Some)).map(Pulse::Fixed), now);
        rows.push("grids", grids, h);
        rows.push("euclidean", words("euclidean", theme::text_faint()), HEAD_H);
        let (picks, h) = choices(PICKS.into_iter().map(Pulse::Euclid), now);
        rows.push("patterns", picks, h);
        // Any other, by its two numbers: the pattern it has, else the first offered.
        let own = if let Some(Pulse::Euclid(e)) = now { Some(e) } else { None };
        let e = own.unwrap_or(PICKS[0]);
        let to = |x: Euclid| (own.is_none() || x != e).then_some(Pulse::Euclid(x));
        let mark = |s: &str| words(s, theme::text_dim());
        let color = self
            .view
            .shape_sel
            .first()
            .and_then(|i| self.canvas.shapes.get(*i))
            .map_or_else(theme::accent, |s| theme::track_ink(self.inst_color(s.inst)));
        let numbers = row![
            words("notes, steps", theme::text_dim()),
            Space::new().width(Length::Fill),
            mark("("),
            number(e.k, to(e.notes(1)), to(e.notes(-1))),
            mark(","),
            number(e.n, to(e.steps(1)), to(e.steps(-1))),
            mark(")")
        ]
        .spacing(2)
        .align_y(Alignment::Center);
        let h = 2.0 * CHEVRON_H;
        rows.push("numbers", crate::app::tools::tipped(numbers, format!("notes spread evenly over the steps of each bar, up to {MOST}")), h);
        let color = if own.is_some() { color } else { theme::text_faint() };
        rows.push("bar", Steps { on: e.pattern(), color }.view(BAR_H), BAR_H + ROW_GAP);
        rows
    }
}
