//! The performance panel: the project's xy pads and sliders (`model::matrix::PerfControl`),
//! floating inside the main window, to play the matrix's targets by hand.
//!
//! **Where.** At first at the left under the toolbar; moved by its header, resized by its corner
//! (within [`MIN`] … [`MAX`], and the window); kept inside the window when the window shrinks
//! (drawn there; its own place stays until it is moved again). Its place, whether it is open
//! and its controls' values are kept in the project (`model::project::Perf`), not as undo
//! steps. It opens by itself when a control is made or connected in the matrix; its close
//! button closes it; the toolbar's round button beside the matrix one (shown once a control
//! exists, lit while the panel is open) opens and closes it.
//!
//! **Controls.** Laid out in rows that wrap with the panel's width, each with its name (edit it
//! in place), its surface and the targets it drives (quietly). Dragging a surface sends its
//! value through the controls thread to the rows on it, as any controller does. Adding,
//! renaming and removing a control are undo steps; removing one leaves its rows showing it
//! gone, and an undo brings it back.

use crate::ui::theme::Typeset as _;
use super::{Message, Tangents};
use crate::controls::Control;
use crate::model::matrix::{PerfControl, PerfKind, Source};
use crate::ui::icons::{Icon, icon};
use crate::ui::perf::{Surface, SurfaceInput};
use crate::ui::theme;
use iced::widget::{Column, Row, container, mouse_area, opaque, pin, row, space, text, text_input};
use iced::{Alignment, Element, Length, Padding, Point, Size};
use std::cell::Cell;

/// The panel's size at first, its least and its most.
pub const DEFAULT: Size = Size::new(330.0, 296.0);
pub const MIN: Size = Size::new(200.0, 140.0);
pub const MAX: Size = Size::new(1000.0, 760.0);
const HEADER_H: f32 = 30.0;
/// A slider's width.
const SLIDER_W: f32 = 44.0;

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Grab {
    Move,
    Resize,
}

#[derive(Debug, Clone)]
pub enum PerfMsg {
    /// The toolbar's button: open or close.
    Toggle,
    Close,
    Add(PerfKind),
    /// The pointer over the header (where in it).
    Hover(Point),
    Grab(Grab),
    /// The pointer while the panel is held (in the window).
    Drag(Point),
    Release,
    Surface(u64, SurfaceInput),
    Name(u64, String),
    NameDone,
    Remove(u64),
}

#[derive(Default)]
pub struct PerfUi {
    hover: Point,
    /// Held: how, and where in the header (moving).
    grab: Option<(Grab, Point)>,
    /// The main window's area, as last laid out.
    pub area: Cell<Size>,
}

impl PerfUi {
    /// The panel (or one of its controls) is held.
    pub fn held(&self) -> bool {
        self.grab.is_some()
    }
}

/// The panel's place at first: at the left under the toolbar, beside the tool rail and below
/// the chord strip and the ruler, so it covers neither.
pub fn default_at() -> (f32, f32) {
    (theme::OUTER + theme::RAIL_W + theme::GAP, theme::TOOLBAR_TOP + theme::TOOLBAR_H + theme::GAP + UNDER_STRIP)
}

/// The chord strip and the ruler's height, under the toolbar.
const UNDER_STRIP: f32 = 48.0;

/// Place `at`, size `size` kept inside `area` (an unknown area keeps them): the size within
/// [`MIN`] … [`MAX`] and the area, then the place so the whole panel is in.
pub fn inside(at: (f32, f32), size: (f32, f32), area: Size) -> ((f32, f32), (f32, f32)) {
    let w = size.0.clamp(MIN.width, MAX.width);
    let h = size.1.clamp(MIN.height, MAX.height);
    if area.width <= 0.0 || area.height <= 0.0 {
        return (at, (w, h));
    }
    let (w, h) = (w.min(area.width).max(1.0), h.min(area.height).max(1.0));
    let x = at.0.clamp(0.0, (area.width - w).max(0.0));
    let y = at.1.clamp(0.0, (area.height - h).max(0.0));
    ((x, y), (w, h))
}

impl Tangents {
    /// Whether the panel shows: open, with a control.
    pub fn perf_shown(&self) -> bool {
        self.projects.meta.perf.open && !self.projects.meta.matrix.perf.is_empty()
    }

    /// The toolbar's button: None while there is no control, else whether the panel is open.
    pub fn perf_button(&self) -> Option<bool> {
        (!self.projects.meta.matrix.perf.is_empty()).then(|| self.perf_shown())
    }

    /// The panel's place and size now (inside the window).
    pub fn perf_place(&self) -> ((f32, f32), (f32, f32)) {
        // The phone's block, while it shows, adds to the height (the controls keep theirs).
        let p = &self.projects.meta.perf;
        let (w, h) = p.size.unwrap_or((DEFAULT.width, DEFAULT.height));
        let extra = self.phone_block_h();
        inside(p.at.unwrap_or_else(default_at), (w, h + extra), self.perf.area.get())
    }

    pub(super) fn open_perf(&mut self, open: bool) {
        let mut p = self.projects.meta.perf.clone();
        p.open = open;
        self.projects.set_perf(p);
    }

    pub(super) fn perf_msg(&mut self, m: PerfMsg) {
        match m {
            PerfMsg::Toggle => {
                let open = !self.perf_shown();
                self.open_perf(open);
            }
            PerfMsg::Close => {
                self.matrix_done();
                self.open_perf(false);
            }
            PerfMsg::Add(kind) => {
                self.edit_matrix("perf-add", |m| {
                    m.add_perf(kind);
                });
                self.open_perf(true);
            }
            PerfMsg::Hover(p) => self.perf.hover = p,
            PerfMsg::Grab(g) => self.perf.grab = Some((g, self.perf.hover)),
            PerfMsg::Drag(p) => {
                let Some((g, off)) = self.perf.grab else { return };
                let ((x, y), (w, h)) = self.perf_place();
                let (at, size) = match g {
                    Grab::Move => ((p.x - off.x, p.y - off.y), (w, h)),
                    Grab::Resize => ((x, y), (p.x - x, p.y - y)),
                };
                let (at, size) = inside(at, size, self.perf.area.get());
                let mut perf = self.projects.meta.perf.clone();
                (perf.at, perf.size) = (Some(at), Some(size));
                self.projects.set_perf(perf);
            }
            PerfMsg::Release => self.perf.grab = None,
            PerfMsg::Surface(id, input) => {
                // The hand on the control wins over curves driving it while it is held.
                let pad = self.projects.meta.matrix.perf_control(id).is_some_and(|c| c.kind == PerfKind::Pad);
                let hold = matches!(input, SurfaceInput::Set(_)) || self.movement.taking();
                for axis in if pad { 0..2u8 } else { 0..1 } {
                    self.matrix.slots.entry((id, axis)).or_default().hold(hold);
                }
                let v = match input {
                    // Taken before it gets here (see `movement`).
                    SurfaceInput::Context(_) => return,
                    SurfaceInput::Set(v) => v,
                    SurfaceInput::Reset => [0.5, 0.5],
                    SurfaceInput::End => return,
                };
                let mut perf = self.projects.meta.perf.clone();
                perf.values.insert(id, v);
                self.projects.set_perf(perf);
                self.set_panel_value(id, v);
            }
            PerfMsg::Name(id, name) => self.matrix_live("perf-name", |m| {
                if let Some(c) = m.perf.iter_mut().find(|c| c.id == id) {
                    c.name = name;
                }
            }),
            PerfMsg::NameDone => self.matrix_done(),
            PerfMsg::Remove(id) => {
                self.matrix_done();
                self.edit_matrix("perf-remove", |m| m.perf.retain(|c| c.id != id));
            }
        }
    }

    /// What control `id`'s axis `axis` drives: its rows' targets' labels.
    fn perf_targets(&self, id: u64, axis: u8) -> Vec<String> {
        let offers = self.matrix_offers();
        let mut out = Vec::new();
        for r in &self.projects.meta.matrix.rows {
            if r.source == (Source::Control { control: Control::Panel { id, axis } }) {
                for l in &r.targets {
                    let label =
                        offers.iter().find(|o| o.target == l.target).map_or_else(|| self.target_label(&l.target), super::matrix::Offer::label);
                    out.push(if r.enabled { label } else { format!("{label} (bypassed)") });
                }
            }
        }
        out
    }

    /// The panel as a layer over the main window (and, while it is held, a layer to follow the
    /// pointer anywhere in the window).
    pub(super) fn perf_layer(&self) -> Option<Element<'_, Message>> {
        if !self.perf_shown() {
            return None;
        }
        let layer = iced::widget::responsive(move |size| {
            self.perf.area.set(size);
            let ((x, y), (w, h)) = self.perf_place();
            let mut layers = iced::widget::Stack::new().width(Length::Fill).height(Length::Fill);
            layers = layers.push(pin(opaque(self.perf_panel(w, h))).x(x).y(y));
            if self.perf.grab.is_some() {
                let follow = mouse_area(space().width(Length::Fill).height(Length::Fill))
                    .on_move(|p| Message::Perf(PerfMsg::Drag(p)))
                    .on_release(Message::Perf(PerfMsg::Release))
                    .interaction(iced::mouse::Interaction::Grabbing);
                layers = layers.push(follow);
            }
            layers.into()
        });
        Some(layer.into())
    }

    fn perf_panel(&self, w: f32, h: f32) -> Element<'_, Message> {
        let msg = Message::Perf;
        let title = mouse_area(
            container(text("performance").type_size(theme::TEXT_SM).color(theme::text_dim()))
                .padding(Padding { left: 12.0, ..Padding::ZERO })
                .width(Length::Fill)
                .height(HEADER_H)
                .center_y(HEADER_H),
        )
        .on_move(|p| Message::Perf(PerfMsg::Hover(p)))
        .on_press(msg(PerfMsg::Grab(Grab::Move)))
        .interaction(iced::mouse::Interaction::Grab);
        let add = |label: &'static str, kind| crate::ui::controls::action(label, Some(msg(PerfMsg::Add(kind))));
        let close = crate::ui::menu::icon_button(Icon::Reset, 12.0, Some(msg(PerfMsg::Close)), false);
        let header = row![title, add("+ pad", PerfKind::Pad), add("+ slider", PerfKind::Slider), self.phone_button(), close]
            .spacing(4)
            .padding(Padding { right: 6.0, ..Padding::ZERO })
            .align_y(Alignment::Center)
            .height(HEADER_H);
        // Pads as big as two fit across (within reason); sliders as tall. The phone's block takes
        // its own height above them.
        let inner = w - 24.0;
        let room = h - self.phone_block_h();
        let side = ((inner - 12.0) / 2.0).clamp(90.0, 260.0).min(inner).min(room - HEADER_H - 64.0).max(60.0);
        let cells = self.projects.meta.matrix.perf.iter().map(|c| self.perf_cell(c, side));
        let body = Row::from_iter(cells).spacing(12).wrap().vertical_spacing(10);
        let body = theme::scroll(container(body).padding(Padding { left: 12.0, right: 12.0, bottom: 10.0, top: 2.0 }))
            .height(Length::Fill);
        let corner = mouse_area(container(icon(Icon::Expand, 10.0, theme::text_faint())).padding(3))
            .on_press(msg(PerfMsg::Grab(Grab::Resize)))
            .interaction(iced::mouse::Interaction::ResizingDiagonallyDown);
        let foot = row![space().width(Length::Fill), corner];
        let mut col = Column::new().push(header);
        if let Some(link) = self.phone_block() {
            col = col.push(container(link).padding(Padding { left: 12.0, right: 12.0, bottom: 8.0, top: 0.0 }));
        }
        container(col.push(body).push(foot)).width(w).height(h).style(theme::popover).into()
    }

    /// Where control `id` is now: as a curve drives it (each axis not held), else as set.
    pub(super) fn perf_now(&self, id: u64) -> [f32; 2] {
        let mut v = self.projects.meta.perf.value(id);
        for (axis, x) in v.iter_mut().enumerate() {
            if let Some(s) = self.matrix.slots.get(&(id, axis as u8)).filter(|_| self.player.is_playing()).and_then(|s| s.shown()) {
                *x = s;
            }
        }
        v
    }

    fn perf_cell(&self, c: &PerfControl, side: f32) -> Element<'_, Message> {
        let id = c.id;
        let pad = c.kind == PerfKind::Pad;
        let v = self.perf_now(id);
        let w = if pad { side } else { SLIDER_W.max(side * 0.3) };
        let name = text_input("name", &c.name)
            .on_input(move |s| Message::Perf(PerfMsg::Name(id, s)))
            .on_submit(Message::Perf(PerfMsg::NameDone))
            .type_size(theme::CAPTION)
            .padding([2, 4])
            .width(Length::Fill)
            .style(theme::field);
        let remove = crate::ui::menu::icon_button(Icon::Trash, 11.0, Some(Message::Perf(PerfMsg::Remove(id))), false);
        let head = row![name, remove].spacing(2).align_y(Alignment::Center);
        let route = if pad { self.perf_glide(id, v) } else { crate::ui::xy_path::Glide::default() };
        let surface = Surface { pad, value: v, color: theme::accent(), route }.view(w, side, move |i| Message::Perf(PerfMsg::Surface(id, i)));
        let readout = if pad { format!("{:.2} · {:.2}", v[0], v[1]) } else { format!("{:.2}", v[0]) };
        let mut col = Column::new().spacing(3).width(if pad { side } else { (w + 40.0).max(90.0) });
        col = col.push(head).push(surface).push(text(readout).type_size(theme::CAPTION).color(theme::text_faint()));
        let axes: &[(u8, &str)] = if pad { &[(0, "across"), (1, "up")] } else { &[(0, "")] };
        let mut any = false;
        for &(axis, word) in axes {
            for t in self.perf_targets(id, axis) {
                any = true;
                let s = if word.is_empty() { format!("→ {t}") } else { format!("{word} → {t}") };
                col = col.push(text(s).type_size(theme::CAPTION).color(theme::text_faint()).wrapping(text::Wrapping::WordOrGlyph));
            }
        }
        if !any {
            col = col.push(text("not connected: pick it in the matrix").type_size(theme::CAPTION).color(theme::fade(theme::text_faint(), 0.7)));
        }
        col.into()
    }
}

#[cfg(test)]
pub(crate) mod tests;
