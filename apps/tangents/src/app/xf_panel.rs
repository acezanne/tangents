//! The "transform" section of a canvas selection's panel (see `tips`): x offset, y offset,
//! x scale and y scale sliders and the scale's anchor (see `model::shape_xf`).
//!
//! - Folded (one quiet line, "transform") while every selected shape is as drawn; open while
//!   one is moved or scaled; a click on the line folds or opens it by hand (kept while the
//!   selection is the same).
//! - Sliders as the panel's others: a drag is one undo step; shift steps finer (a hundredth of
//!   a beat, a tenth of a semitone, a finer scale); cmd-click on a slider, or a double-click on
//!   its name or its value, puts it back (no offset, 100 %), one undo step. A drag sets every
//!   selected shape to the value; while they differ the readout shows their range.
//! - The anchor: nine dots beside the scale sliders, the box's corners, edges' middles and
//!   centre (the chosen one filled); the scales work about it. A click is one undo step.

use super::tips::{COL_GAP, ROW_H, TipMsg};
use super::{Message, Tangents};
use crate::model::shape_xf::{Field, Xf};
use crate::model::shapes::Shape;
use crate::ui::icons::{Icon, icon};
use crate::ui::theme;
use iced::widget::{button, column, container, mouse_area, row, slider, text};
use iced::{Alignment, Element, Length};

/// The section's readouts' width ("+0.25 beats").
pub(super) const XF_VALUE_W: f32 = 60.0;
/// The anchor picker's cell.
const DOT_CELL: f32 = 8.0;

/// The section's open state set by hand, for the selection it was set on (by shape ids).
#[derive(Clone, Debug, Default)]
pub struct XfFold {
    pub(super) on: Option<(Vec<u64>, bool)>,
}

/// The slider's step and finer step (shift) for field `f`, in slider units: offsets in their own
/// units, scales along the travel (0 … 1000).
fn steps(f: Field) -> (f32, f32) {
    match f {
        Field::Dx => (0.25, 0.01),
        Field::Dy => (1.0, 0.1),
        Field::Sx | Field::Sy => (5.0, 0.5),
    }
}

/// Field `f`'s value as the slider's position, and back (scales along their log travel, the
/// position in thousandths; 100 % has a detent).
fn to_slider(f: Field, v: f64) -> f32 {
    match f {
        Field::Dx | Field::Dy => v as f32,
        Field::Sx | Field::Sy => (f.norm(v) * 1000.0) as f32,
    }
}

pub(super) fn from_slider(f: Field, x: f32) -> f64 {
    match f {
        Field::Dx | Field::Dy => f64::from(x),
        Field::Sx | Field::Sy => {
            let v = f.value(f64::from(x) / 1000.0);
            if (v - 100.0).abs() < 1.5 { 100.0 } else { (v * 10.0).round() / 10.0 }
        }
    }
}

/// The readout of `vals` for field `f`: the value, or the range while they differ.
fn words(f: Field, vals: &[f64]) -> String {
    let lo = vals.iter().copied().fold(f64::INFINITY, f64::min);
    let hi = vals.iter().copied().fold(f64::NEG_INFINITY, f64::max);
    if vals.is_empty() {
        return String::new();
    }
    if (hi - lo).abs() < 1e-9 {
        return f.text(lo);
    }
    match f {
        Field::Sx | Field::Sy => format!("{}–{} %", lo.round() as i64, hi.round() as i64),
        Field::Dy => format!("{:+}–{:+} st", lo.round() as i64, hi.round() as i64),
        Field::Dx => format!("{lo:+.1}–{hi:+.1}"),
    }
}

impl Tangents {
    /// The selected shapes (in range).
    fn xf_selected(&self) -> Vec<&Shape> {
        self.view.shape_sel.iter().filter_map(|i| self.canvas.shapes.get(*i)).collect()
    }

    /// Whether the section is open: as set by hand for this selection, else while a selected
    /// shape is moved or scaled.
    pub(super) fn xf_open(&self) -> bool {
        let shapes = self.xf_selected();
        let ids: Vec<u64> = shapes.iter().map(|s| s.id).collect();
        match &self.tips.xf_fold.on {
            Some((on, open)) if *on == ids => *open,
            _ => shapes.iter().any(|s| !s.xf.is_neutral()),
        }
    }

    /// The section's rows: its line, then (open) the four sliders and the anchor; and how many
    /// panel rows they take.
    pub(super) fn xf_rows(&self) -> (Vec<Element<'_, Message>>, usize) {
        let shapes = self.xf_selected();
        let Some(first) = shapes.first() else { return (Vec::new(), 0) };
        if !self.xf_open() {
            return (Vec::new(), 0);
        }
        let chevron = icon(Icon::ChevronDown, 10.0, theme::text_faint());
        let head = row![chevron, text("transform").size(theme::CAPTION).color(theme::text_dim())].spacing(3).align_y(Alignment::Center);
        let head = button(head).padding([0, 2]).style(theme::icon_button(false)).on_press(Message::Tip(TipMsg::XfFold));
        let head: Element<'_, Message> = container(crate::ui::audio_header::tip(head.into(), "fold: offset and scale stay as they are"))
            .height(ROW_H)
            .align_y(Alignment::Center)
            .into();
        let vals = |f: Field| shapes.iter().map(|s| s.xf.get(f)).collect::<Vec<f64>>();
        let line = |f: Field, label: Element<'static, Message>, lead: f32| -> Element<'_, Message> {
            let (lo, hi, _) = f.range();
            let (step, fine) = steps(f);
            let at = to_slider(f, first.xf.get(f));
            let (a, b) = (to_slider(f, lo), to_slider(f, hi));
            let s = slider(a..=b, at, move |x| Message::Tip(TipMsg::Xf(f, x)))
                .step(step)
                .shift_step(fine)
                .default(to_slider(f, f.range().2))
                .on_release(Message::Tip(TipMsg::Done))
                .width(Length::Fill)
                .style(theme::thin_slider);
            let value = mouse_area(container(text(words(f, &vals(f))).size(theme::CAPTION).color(theme::text()).wrapping(text::Wrapping::None)).align_right(XF_VALUE_W))
                .on_double_click(Message::Tip(TipMsg::XfReset(f)));
            let mut r = row![label];
            if lead > 0.0 {
                r = r.push(iced::widget::Space::new().width(lead - COL_GAP));
            }
            r.push(container(self.pickable(s.into())).width(Length::Fill).align_y(Alignment::Center))
                .push(value)
                .spacing(COL_GAP)
                .align_y(Alignment::Center)
                .height(ROW_H)
                .into()
        };
        let name = |f: Field, w: f32| -> Element<'static, Message> {
            mouse_area(container(text(f.label()).size(theme::CAPTION).color(theme::text_dim()).wrapping(text::Wrapping::None)).width(w))
                .on_double_click(Message::Tip(TipMsg::XfReset(f)))
                .into()
        };
        // The scales' sliders start after the anchor picker (between their names and them).
        let lead = anchor_w() + COL_GAP;
        let label_w = super::tips::LABEL_W;
        let mut out = vec![head, line(Field::Dx, name(Field::Dx, label_w), 0.0), line(Field::Dy, name(Field::Dy, label_w), 0.0)];
        // The scales: their names, the anchor between them and the sliders, spanning both.
        let scales = column![line(Field::Sx, name(Field::Sx, label_w), lead), line(Field::Sy, name(Field::Sy, label_w), lead)].spacing(super::tips::ROW_GAP);
        let picker = container(self.anchor_picker(first.xf.anchor, shapes.iter().all(|s| s.xf.anchor == first.xf.anchor)))
            .height(2.0 * ROW_H + super::tips::ROW_GAP)
            .align_y(Alignment::Center);
        // The picker sits in the label column: the scales' names, then it, then the sliders.
        out.push(iced::widget::stack![scales, container(picker).padding(iced::Padding { left: label_w + COL_GAP, ..iced::Padding::ZERO })].into());
        (out, 5)
    }

    /// The section folded: "transform" and a chevron, quiet, for the panel's title line (a
    /// dot after it while a selected shape is moved or scaled). None while it is open.
    pub(super) fn xf_title_chip(&self) -> Option<Element<'_, Message>> {
        let shapes = self.xf_selected();
        if shapes.is_empty() || self.xf_open() {
            return None;
        }
        let moved = shapes.iter().any(|s| !s.xf.is_neutral());
        let mut body = row![text("transform").size(theme::CAPTION).color(theme::text_faint())].spacing(3).align_y(Alignment::Center);
        if moved {
            body = body.push(text("·").size(theme::CAPTION).color(theme::text()));
        }
        body = body.push(icon(Icon::ChevronRight, 10.0, theme::text_faint()));
        let b = button(body).padding([0, 2]).style(theme::icon_button(false)).on_press(Message::Tip(TipMsg::XfFold));
        Some(crate::ui::audio_header::tip(b.into(), "offset and scale: laid over the shape as drawn"))
    }

    /// The anchor picker: nine dots, `on` filled (none while the selection's differ: `same`).
    fn anchor_picker(&self, on: u8, same: bool) -> Element<'_, Message> {
        let dot = |i: u8| -> Element<'_, Message> {
            let chosen = same && i == on;
            let size = if chosen { 5.0 } else { 4.0 };
            let d = container(iced::widget::Space::new().width(size).height(size)).style(move |_| container::Style {
                background: chosen.then(|| theme::text().into()),
                border: iced::Border { color: if chosen { theme::text() } else { theme::text_faint() }, width: 1.0, radius: 3.0.into() },
                ..container::Style::default()
            });
            let cell = container(d).width(DOT_CELL).height(DOT_CELL).center_x(DOT_CELL).center_y(DOT_CELL);
            button(cell).padding(0).style(theme::icon_button(false)).on_press(Message::Tip(TipMsg::XfAnchor(i))).into()
        };
        let rows = (0..3u8).map(|r| iced::widget::Row::with_children((0..3u8).map(|c| dot(r * 3 + c))).spacing(1).into());
        let grid = iced::widget::Column::with_children(rows).spacing(1);
        crate::ui::audio_header::tip(grid.into(), "the scale's anchor: the point of the shape's box that stays put")
    }

    /// A transform slider moved to `x` (slider units): every selected shape gets the value, one
    /// undo step a drag (a cmd-click, which puts it back, is a step of its own).
    pub(super) fn xf_slide(&mut self, f: Field, x: f32) {
        let v = from_slider(f, x);
        if self.tips.drag_is_none() && (v - f.range().2).abs() < 1e-9 {
            self.xf_reset(f);
            return;
        }
        self.begin_xf_drag(f);
        let Some((key, mark, was)) = self.tips.drag_shapes() else { return };
        let mut shapes = self.canvas.shapes.clone();
        for (i, w) in self.view.shape_sel.iter().zip(&was) {
            if let Some(s) = shapes.get_mut(*i) {
                s.xf = w.xf.with(f, v);
            }
        }
        if shapes == self.canvas.shapes {
            return;
        }
        let r = self.commit(&key, mark, shapes);
        self.report(r);
    }

    fn begin_xf_drag(&mut self, f: Field) {
        if self.tips.drag_is_none() {
            let what = match f {
                Field::Dx => "x-offset",
                Field::Dy => "y-offset",
                Field::Sx => "x-scale",
                Field::Sy => "y-scale",
            };
            self.begin_canvas_panel_drag(what);
        }
    }

    /// Field `f` of the selected shapes back to neutral: one undo step.
    pub(super) fn xf_reset(&mut self, f: Field) {
        self.xf_set_all(|x| x.with(f, f.range().2), "transform-reset");
    }

    /// The selected shapes' anchor: one undo step.
    pub(super) fn xf_anchor(&mut self, a: u8) {
        self.xf_set_all(|x| Xf { anchor: a.min(8), ..*x }, "transform-anchor");
    }

    fn xf_set_all(&mut self, f: impl Fn(&Xf) -> Xf, what: &str) {
        let mut all = self.canvas.shapes.clone();
        for i in &self.view.shape_sel {
            if let Some(s) = all.get_mut(*i) {
                s.xf = f(&s.xf);
            }
        }
        if all != self.canvas.shapes {
            self.edit_shapes(what, all);
        }
    }

    /// Folds or opens the section by hand.
    pub(super) fn xf_fold(&mut self) {
        let open = self.xf_open();
        let ids: Vec<u64> = self.xf_selected().iter().map(|s| s.id).collect();
        self.tips.xf_fold.on = Some((ids, !open));
    }
}

/// Screenshot steps (see `look`): `xf-demo` (a curve on the canvas, moved and scaled about its
/// bottom left, selected: its ghost and the open transform section), `xf:<dx>,<dy>,<sx>,<sy>,
/// <anchor>` (the last shape given that transform, selected), `xf-fold` (the section folded or
/// opened by hand). None: not one of these.
pub(super) fn look_step(app: &mut Tangents, name: &str) -> Option<bool> {
    use crate::model::shapes::{Pt, smooth};
    if name == "xf-demo" {
        let _ = app.update(Message::SetEditor(crate::state::Editor::Canvas));
        let (v, h, w) = (app.canvas_view(), app.view.roll_size.height, app.view.roll_size.width);
        let (lo, hi) = (v.to_pt(0.0, h * 0.4).d.round(), v.to_pt(0.0, h * 0.18).d.round());
        let (t0, t1) = (v.to_pt(w * 0.5, 0.0).t.max(0.0), v.to_pt(w * 0.7, 0.0).t);
        let mid = (lo + hi) / 2.0;
        let pts = [Pt::new(t0, mid), Pt::new(t0 + (t1 - t0) * 0.3, hi), Pt::new(t0 + (t1 - t0) * 0.65, lo), Pt::new(t1, mid)];
        let s = Shape { xf: Xf { dx: 0.5, dy: -12.0, sx: 140.0, sy: 70.0, anchor: 6 }, ..Shape::new(app.studio.active, smooth(&pts)) };
        let mut all = app.canvas.shapes.clone();
        all.push(s);
        app.edit_shapes("look", all);
        let _ = app.update(Message::SetCanvasTool(crate::state::CanvasTool::Select));
        app.view.shape_sel = vec![app.canvas.shapes.len() - 1];
        app.view.anchor_sel = None;
        return Some(true);
    }
    if let Some(v) = name.strip_prefix("xf:") {
        let n: Vec<f64> = v.split(',').filter_map(|x| x.trim().parse().ok()).collect();
        let [dx, dy, sx, sy, a] = n.as_slice() else { return Some(false) };
        let i = app.canvas.shapes.len().checked_sub(1)?;
        let mut all = app.canvas.shapes.clone();
        all[i].xf = Xf { dx: *dx, dy: *dy, sx: *sx, sy: *sy, anchor: (*a as u8).min(8) };
        app.edit_shapes("look", all);
        app.view.shape_sel = vec![i];
        return Some(true);
    }
    // The last shape's y offset driven by a rising curve (-7 … +7 st), shown playing at 3/4.
    if name == "xf-auto" {
        let id = app.canvas.shapes.last()?.id;
        let f = crate::model::shape_xf::Field::Dy;
        app.edit_matrix("look", |m| {
            let c = m.add_curve();
            let stroke = Shape::new(0, vec![crate::model::shapes::Anchor::corner(Pt::new(0.0, f.norm(-7.0))), crate::model::shapes::Anchor::corner(Pt::new(1.0, f.norm(7.0)))]);
            if let Some(curve) = m.curve_mut(c) {
                curve.strokes = vec![stroke];
            }
            let t = crate::model::matrix::Target { track: 0, what: crate::model::matrix::What::ShapeXf { shape: id, field: f } };
            let _ = m.add_row(crate::model::matrix::Source::Curve { id: c }, vec![t]);
        });
        app.shot_play = Some(app.studio.total_ticks() * 3 / 4);
        return Some(true);
    }
    if name == "xf-fold" {
        app.xf_fold();
        return Some(true);
    }
    None
}

/// The anchor picker's width.
fn anchor_w() -> f32 {
    3.0 * DOT_CELL + 2.0
}


#[cfg(test)]
mod tests;
