//! The panel's derivatives (a lone shape's tangents, see `physics`): a line each, its curve
//! drawn small, what it is and where it goes; "+" makes another. A line opens its settings under
//! it, from edge to edge:
//!
//! - **based on** math (the curve itself, its first, second or third derivative, see
//!   `model::derive`) or physics (a ball, its four settings).
//! - **targets**, for both: the shape's own notes, then every control, each a matrix row of the
//!   derivative (so it is in the matrix window too): on or off, its name, which opens its range
//!   and gain (the matrix window's own), the target icon to aim it elsewhere, and its removal.

use super::{HEAD_H, LINE_H, ROUND, Rows, STACK_H, TITLE_H, line_row, well, words};
use crate::app::matrix_view::{gain_row, target_box};
use crate::app::matrix_window::MatrixMsg;
use crate::app::physics::{PhysMsg, tangent_color};
use crate::app::{Message, Tangents};
use crate::model::matrix::{Link, Row, Source};
use crate::model::physics::{self as phys, Tangent};
use crate::model::shapes::Shape;
use crate::ui::audio_header::tip;
use crate::ui::controls;
use crate::ui::icons::{Icon, icon};
use crate::ui::matrix::Trace;
use crate::ui::theme::{self, Typeset as _};
use iced::widget::{Space, button, column, container, row, text};
use iced::{Alignment, Color, Element, Length};

/// What math offers: the curve itself, then its derivatives by their order.
const ORDERS: [(&str, &str); 4] = [
    ("same", "congruent: the shape's curve itself"),
    ("1st", "first derivative: how steeply the curve rises or falls"),
    ("2nd", "second derivative: how it bends"),
    ("3rd", "third derivative: how its bend turns"),
];
/// A preview's size among [`ORDERS`], and a line's.
const ORDER_W: f32 = 33.0;
const ORDER_H: f32 = 22.0;
const LINE_W: f32 = 24.0;
/// The points a preview draws.
const POINTS: usize = 40;
/// A small button's side; the least room of the gain's name and readout beside its slider.
const SMALL: f32 = 20.0;
const GAIN_WORDS: f32 = 60.0;

/// A derivative's kind in a word.
fn kind(t: &Tangent) -> &'static str {
    match (&t.curve, t.math) {
        (Some(_), _) => "by hand",
        (None, Some(order)) => ORDERS[usize::from(order).min(3)].0,
        (None, None) => "physics",
    }
}

fn sketch(s: &Shape, t: &Tangent, color: Color, dim: bool, (w, h): (f32, f32)) -> Element<'static, Message> {
    let values = phys::sketch(s, t, POINTS).iter().map(|v| v.clamp(0.0, 1.0)).collect();
    Trace { values, dot: None, color, rails: false, dim }.view(w, h)
}

/// A small button: `glyph` in `ink`.
fn small<'a>(glyph: Icon, ink: Color, on: bool, m: Message) -> Element<'a, Message> {
    button(container(icon(glyph, 12.0, ink)).center(Length::Fill))
        .width(SMALL)
        .height(SMALL)
        .padding(0)
        .style(theme::icon_button(on))
        .on_press(m)
        .into()
}

/// A target's own switch: its LED.
fn switch<'a>(on: bool, color: Color, m: Message) -> Element<'a, Message> {
    let b = button(container(controls::led(on, color, true)).center(Length::Fill))
        .width(16)
        .height(SMALL)
        .padding(0)
        .style(theme::icon_button(false))
        .on_press(m);
    tip(b.into(), "on or off")
}

impl Tangents {
    /// The lone selected shape's derivative that is open: its shape, its place on it.
    pub(in crate::app) fn open_derivative(&self) -> Option<(usize, usize)> {
        let ([i], Some(id)) = (self.view.shape_sel.as_slice(), self.phys.open) else { return None };
        let k = self.canvas.shapes.get(*i)?.tangents.iter().position(|t| t.id == id)?;
        Some((*i, k))
    }

    /// Shape `i`'s derivatives: their head and lines, the open one's settings under its own.
    /// `alone`: only the open one (see the panel's notes on its height).
    pub(super) fn derivative_rows<'a>(&'a self, i: usize, alone: bool, rows: &mut Rows<'a>) {
        // A block chord plays its own notes: nothing to derive.
        let Some(s) = self.canvas.shapes.get(i).filter(|s| s.block.is_none() || !s.tangents.is_empty()) else { return };
        let open = self.open_derivative().filter(|_| !self.pulse_open() && !self.xf_shown()).map(|o| o.1);
        if !alone {
            let mut head = row![container(words("derivatives", theme::text_dim())).width(Length::Fill)].align_y(Alignment::Center).height(ROUND);
            if s.tangents.len() < phys::MAX_TANGENTS && s.block.is_none() {
                let plus = small(Icon::Plus, theme::text_dim(), false, Message::Phys(PhysMsg::Add));
                head = head.push(tip(plus, "a new derivative: a curve that follows from this shape,\nto play its notes or move controls"));
            }
            rows.push("derivatives", head.into(), ROUND);
        }
        for (k, t) in s.tangents.iter().enumerate().filter(|(k, _)| !alone || open == Some(*k)) {
            let here = open == Some(k);
            rows.push(if here { "open derivative" } else { "derivative" }, self.derivative_line(s, k, t, here), LINE_H);
            if here {
                rows.band(self.derivative_band(s, k, t), well());
            }
        }
    }

    /// A derivative's line: its curve, its kind and where it goes; open, its removal.
    fn derivative_line(&self, s: &Shape, k: usize, t: &Tangent, open: bool) -> Element<'_, Message> {
        let color = tangent_color(k);
        let what = format!("{} → {}", kind(t), self.tangent_target_word(t));
        let line = row![
            sketch(s, t, color, false, (LINE_W, LINE_H - 4.0)),
            container(words(what, if open { theme::text() } else { theme::text_dim() })).width(Length::Fill).clip(true),
            icon(if open { Icon::ChevronDown } else { Icon::ChevronRight }, 10.0, theme::text_faint())
        ]
        .spacing(4)
        .align_y(Alignment::Center);
        let b = button(container(line).center_y(Length::Fill))
            .width(Length::Fill)
            .height(LINE_H)
            .padding(0)
            .style(theme::trigger(false))
            .on_press(Message::Phys(PhysMsg::Open(t.id)));
        let trash: Element<'_, Message> = if open {
            tip(small(Icon::Trash, theme::text_dim(), false, Message::Phys(PhysMsg::Remove(t.id))), "delete this derivative and its targets")
        } else {
            Space::new().into()
        };
        row![b, trash].align_y(Alignment::Center).into()
    }

    /// A derivative opened.
    fn derivative_band<'a>(&'a self, s: &Shape, k: usize, t: &Tangent) -> Rows<'a> {
        let (id, color) = (t.id, tangent_color(k));
        let mut rows = Rows::default();
        let to = |m: Option<u8>| Some(Message::Phys(PhysMsg::Math(id, m)));
        let basis = controls::group_padded(
            vec![("math".into(), t.math.is_some(), to(Some(t.math.unwrap_or(0)))), ("physics".into(), t.math.is_none(), to(None))],
            [2.0, 7.0],
        );
        rows.push("based on", line_row("based on", basis, LINE_H), LINE_H);
        if t.math.is_some() {
            let h = ORDER_H + HEAD_H + 2.0;
            let picks = (0u8..).zip(ORDERS).map(|(order, (name, about))| {
                let on = t.math == Some(order) && t.curve.is_none();
                let shown = Tangent { math: Some(order), curve: None, ..t.clone() };
                let word = words(name, if on { theme::text() } else { theme::text_dim() });
                let body =
                    column![sketch(s, &shown, color, !on, (ORDER_W, ORDER_H)), container(word).center_x(Length::Fill).height(HEAD_H)].width(ORDER_W);
                tip(button(body).padding(1).height(h).style(theme::trigger(on)).on_press(Message::Phys(PhysMsg::Math(id, Some(order)))).into(), about)
            });
            rows.push("math", iced::widget::Row::with_children(picks).spacing(3).height(h).into(), h);
        } else {
            for p in soundcraft_mix::physics::Param::ALL {
                rows.push(p.name(), self.physics_slider(id, p), STACK_H);
            }
        }
        if t.curve.is_some() {
            let reset = small(Icon::Reset, theme::text_dim(), false, Message::Phys(PhysMsg::Reset(id)));
            let reset = tip(reset, "drawn by hand on the canvas: what it is based on is kept but moves nothing.\nclick: back to it");
            rows.push(
                "edited",
                row![container(words("edited by hand", color)).width(Length::Fill), reset].align_y(Alignment::Center).height(SMALL).into(),
                SMALL,
            );
        }
        rows.group();
        rows.push("targets", self.targets_head(t), ROUND);
        rows.push("to notes", self.notes_target(t, color), SMALL);
        for (r, n, l) in self.derivative_targets(id) {
            let open = self.phys.target == Some((r.id, n));
            rows.push("a target", self.target_line(id, r, n, l, color), SMALL);
            if open {
                rows.band(self.target_band(r, n, l, color), theme::surface());
            }
        }
        rows
    }

    /// Derivative `id`'s targets: its matrix rows' links.
    pub(in crate::app) fn derivative_targets(&self, id: u64) -> impl Iterator<Item = (&Row, usize, &Link)> {
        let rows = self.projects.meta.matrix.rows.iter().filter(move |r| r.source == (Source::Tangent { id }));
        rows.flat_map(|r| r.targets.iter().enumerate().map(move |(n, l)| (r, n, l)))
    }

    /// How much taller the open derivative's part may yet get: on physics, a target's sliders open.
    /// Counted in, so the panel keeps its form while these are tried (see `shape_panel`).
    pub(super) fn derivative_reserve(&self) -> f32 {
        let Some(t) = self.open_derivative().and_then(|(i, k)| self.canvas.shapes[i].tangents.get(k)) else { return 0.0 };
        let physics = if t.math.is_some() { 3.0 * STACK_H } else { 0.0 };
        let sliders =
            if self.derivative_targets(t.id).any(|(r, n, _)| self.phys.target == Some((r.id, n))) { 0.0 } else { 2.0 * STACK_H + super::BAND_PAD };
        physics + sliders
    }

    /// Whether pick mode aims derivative `id`: a new target (`at` none) or that one.
    fn aiming(&self, id: u64, at: Option<(u64, usize)>) -> bool {
        self.ctx.picking.is_some() && self.phys.picking == Some(id) && self.phys.retarget == at
    }

    fn aim(&self, id: u64, at: Option<(u64, usize)>) -> Element<'_, Message> {
        let on = self.aiming(id, at);
        small(Icon::Target, if on { theme::accent() } else { theme::text_dim() }, on, Message::Phys(PhysMsg::Pick(id, at)))
    }

    fn targets_head(&self, t: &Tangent) -> Element<'_, Message> {
        let add = tip(self.aim(t.id, None), "add a target: click this, then any control the matrix reaches,\nor a track to send its notes to");
        row![container(words("targets", theme::text_faint())).width(Length::Fill), add].align_y(Alignment::Center).height(ROUND).into()
    }

    /// The shape's own notes as a target: they follow the derivative while it is on (one of a
    /// shape's at most).
    fn notes_target(&self, t: &Tangent, color: Color) -> Element<'_, Message> {
        let ink = if t.notes { theme::text() } else { theme::text_dim() };
        row![switch(t.notes, color, Message::Phys(PhysMsg::Notes(t.id))), words("the shape's notes", ink)]
            .spacing(2)
            .align_y(Alignment::Center)
            .height(SMALL)
            .into()
    }

    fn target_line(&self, id: u64, r: &Row, n: usize, l: &Link, color: Color) -> Element<'_, Message> {
        let at = (r.id, n);
        let full = self.target_label(&l.target);
        // Its last word on the line, the whole of it in the tip.
        let word = full.rsplit(" · ").next().unwrap_or("").to_string();
        let missing = self.link_status(r, &l.target).is_some();
        let ink = match (missing, r.enabled) {
            (true, _) => theme::text_faint(),
            (_, true) => theme::text(),
            _ => theme::text_dim(),
        };
        let name = text(word).type_size(theme::CAPTION).color(ink).wrapping(text::Wrapping::None);
        let chevron = icon(if self.phys.target == Some(at) { Icon::ChevronDown } else { Icon::ChevronRight }, 9.0, theme::text_faint());
        let body = row![container(name).width(Length::Fill).clip(true), chevron].spacing(3).align_y(Alignment::Center);
        let b = button(container(body).center_y(Length::Fill))
            .width(Length::Fill)
            .height(SMALL)
            .padding([0, 2])
            .style(theme::trigger(false))
            .on_press(Message::Phys(PhysMsg::Target(at)));
        row![
            switch(r.enabled, color, Message::Matrix(MatrixMsg::Enable(r.id))),
            crate::app::tools::tipped(b, format!("{full}\nclick: its range and gain")),
            tip(self.aim(id, Some(at)), "aim it at another control"),
            tip(small(Icon::Trash, theme::text_dim(), false, Message::Phys(PhysMsg::Drop(at))), "remove this target")
        ]
        .align_y(Alignment::Center)
        .height(SMALL)
        .into()
    }

    /// A target's sliders: its range and its row's gain, the matrix window's own.
    fn target_band(&self, r: &Row, n: usize, l: &Link, color: Color) -> Rows<'_> {
        let w = self.shape_panel_w() - 2.0 * super::PANEL_PAD;
        let view = self.link_view(r, l, self.target_label(&l.target));
        let view =
            crate::app::matrix_window::LinkView { value: self.moved_target(&l.target).filter(|_| r.enabled && view.missing.is_none()), ..view };
        let mut rows = Rows::default();
        let h = TITLE_H + 1.0 + 20.0;
        rows.push("range", container(target_box((r.id, n), &view, color, !r.enabled, w, false)).height(h).into(), h);
        rows.push("gain", container(gain_row(r.id, r.standard().gain, w - GAIN_WORDS)).height(SMALL).align_y(Alignment::Center).into(), SMALL);
        rows
    }
}
