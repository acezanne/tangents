//! The look & feel colour picker: a hue strip over a lightness × chroma field (OKLCH, see
//! `theme_rules`). The field shows the colours themselves where they may be picked; where the
//! rules forbid them they are dimmed and hatched, and outside sRGB there is nothing. A press or
//! a drag publishes the pointer's place; the app asks `theme_rules::pick` for the allowed colour
//! nearest it, so a drag into the hatched part slides along its edge.
//!
//! The same picker serves a free colour (no rules: see [`Subject::Free`], the piano room's
//! background and lines): its field is every lightness and up to [`FREE_CHROMA`], all of it
//! open, and [`pick_free`] gives the colour under the pointer.

use super::oklch::{Oklch, quantize};
use super::theme::{self, Palette, ink};
use super::theme_rules::{self, Cell as FieldCell, Role};
use iced::widget::canvas;
use iced::widget::canvas::{Action, Event, Frame, Geometry, Path, Stroke};
use iced::{Color, Point, Rectangle, Renderer, Size, Theme, mouse};
use std::cell::Cell;

pub const WIDTH: f32 = 264.0;
const STRIP_H: f32 = 12.0;
const GAP: f32 = 8.0;
/// The field's cells (square) and their count.
const CELL: f32 = 6.0;
const COLS: usize = 44;
const ROWS: usize = 22;
const FIELD_H: f32 = CELL * ROWS as f32;
pub const HEIGHT: f32 = STRIP_H + GAP + FIELD_H;

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum PickerInput {
    /// The hue strip, at this hue (degrees).
    Hue(f32),
    /// The field at this point (chroma across, lightness up; 0–1 each).
    Field(f32, f32),
    /// Let go: keep what was picked.
    Release,
}

/// What a picker picks: one of the theme's colours (kept to its rules) or a free colour (any,
/// the one now given).
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Subject {
    Theme(Role),
    Free(Color),
}

/// A free colour's field: chroma from 0 to this (as the accent's).
pub const FREE_CHROMA: f32 = theme_rules::ACCENT_CHROMA;

pub struct Picker {
    pub palette: Palette,
    pub subject: Subject,
    /// The picker's hue (kept by the app: a grey has none of its own).
    pub hue: f32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum Drag {
    #[default]
    None,
    Hue,
    Field,
}

#[derive(Default)]
pub struct State {
    drag: Drag,
    field: canvas::Cache,
    key: Cell<Option<(Subject, u32, Palette)>>,
}

fn hue_at(x: f32) -> f32 {
    (x / WIDTH).clamp(0.0, 1.0) * 360.0
}

fn field_at(p: Point) -> (f32, f32) {
    ((p.x / WIDTH).clamp(0.0, 1.0), (1.0 - (p.y - STRIP_H - GAP) / FIELD_H).clamp(0.0, 1.0))
}

impl canvas::Program<PickerInput> for Picker {
    type State = State;

    fn update(&self, state: &mut State, event: &Event, bounds: Rectangle, cursor: mouse::Cursor) -> Option<Action<PickerInput>> {
        let publish = |input| Some(Action::publish(input).and_capture());
        match event {
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)) => {
                let p = cursor.position_in(bounds)?;
                if p.y <= STRIP_H + GAP / 2.0 {
                    state.drag = Drag::Hue;
                    publish(PickerInput::Hue(hue_at(p.x)))
                } else {
                    state.drag = Drag::Field;
                    let (x, y) = field_at(p);
                    publish(PickerInput::Field(x, y))
                }
            }
            Event::Mouse(mouse::Event::CursorMoved { .. }) if state.drag != Drag::None => {
                let p = cursor.position_from(bounds.position())?;
                match state.drag {
                    Drag::Hue => publish(PickerInput::Hue(hue_at(p.x))),
                    _ => {
                        let (x, y) = field_at(p);
                        publish(PickerInput::Field(x, y))
                    }
                }
            }
            Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)) if state.drag != Drag::None => {
                state.drag = Drag::None;
                publish(PickerInput::Release)
            }
            _ => None,
        }
    }

    fn draw(&self, state: &State, renderer: &Renderer, _theme: &Theme, bounds: Rectangle, _cursor: mouse::Cursor) -> Vec<Geometry> {
        let key = (self.subject, self.hue.to_bits(), self.palette);
        if state.key.get() != Some(key) {
            state.field.clear();
            state.key.set(Some(key));
        }
        let field = state.field.draw(renderer, bounds.size(), |f| self.draw_field(f));
        let mut f = Frame::new(renderer, bounds.size());
        // The hue strip: the hues at one vivid lightness and chroma, the picker's hue marked.
        let n = 72;
        let w = WIDTH / n as f32;
        for i in 0..n {
            let h = (i as f32 + 0.5) / n as f32 * 360.0;
            f.fill_rectangle(Point::new(i as f32 * w, 2.0), Size::new(w + 0.5, STRIP_H - 4.0), Oklch::new(0.7, 0.13, h).clamped());
        }
        let x = self.hue / 360.0 * WIDTH;
        f.stroke(&Path::rounded_rectangle(Point::new(x - 3.0, 0.5), Size::new(6.0, STRIP_H - 1.0), 2.0.into()), Stroke::default().with_width(1.5).with_color(theme::text()));
        // The colour now: a ring where it sits in the field.
        let (c, cap, y) = match self.subject {
            Subject::Theme(role) => {
                let c = Oklch::of(role.get(&self.palette));
                (c, role.max_chroma(), theme_rules::y_of(self.palette.mode, role, c.l))
            }
            Subject::Free(now) => {
                let c = Oklch::of(now);
                (c, FREE_CHROMA, c.l.clamp(0.0, 1.0))
            }
        };
        let at = Point::new((c.c / cap).clamp(0.0, 1.0) * WIDTH, STRIP_H + GAP + (1.0 - y) * FIELD_H);
        f.stroke(&Path::circle(at, 5.5), Stroke::default().with_width(2.0).with_color(theme::background()));
        f.stroke(&Path::circle(at, 5.5), Stroke::default().with_width(1.2).with_color(theme::text()));
        vec![field, f.into_geometry()]
    }

    fn mouse_interaction(&self, state: &State, bounds: Rectangle, cursor: mouse::Cursor) -> mouse::Interaction {
        if state.drag != Drag::None || cursor.is_over(bounds) { mouse::Interaction::Crosshair } else { mouse::Interaction::default() }
    }
}

impl Picker {
    /// The lightness × chroma field: allowed colours as they are, forbidden ones dimmed and
    /// hatched, outside sRGB left empty.
    fn draw_field(&self, f: &mut Frame) {
        let top = STRIP_H + GAP;
        let cells = match self.subject {
            Subject::Theme(role) => theme_rules::field(&self.palette, role, self.hue, COLS, ROWS),
            Subject::Free(_) => free_field(self.hue, COLS, ROWS),
        };
        let bg = theme::popover_fill();
        let hatch = Stroke::default().with_width(1.0).with_color(ink(70));
        for (i, cell) in cells.iter().enumerate() {
            let (r, k) = (i / COLS, i % COLS);
            let p = Point::new(k as f32 * CELL, top + r as f32 * CELL);
            match cell {
                FieldCell::Out => {}
                FieldCell::Open(c) => f.fill_rectangle(p, Size::new(CELL + 0.3, CELL + 0.3), *c),
                FieldCell::Blocked(c) => {
                    f.fill_rectangle(p, Size::new(CELL + 0.3, CELL + 0.3), theme::mix(*c, bg, 0.72));
                    f.stroke(&Path::line(Point::new(p.x, p.y + CELL), Point::new(p.x + CELL, p.y)), hatch);
                }
            }
        }
        f.stroke(
            &Path::rounded_rectangle(Point::new(0.5, top + 0.5), Size::new(WIDTH - 1.0, FIELD_H - 1.0), 3.0.into()),
            Stroke::default().with_width(1.0).with_color(theme::line_strong()),
        );
    }
}

/// The picker for `role` of `palette` at `hue`, publishing through `on`.
pub fn view<'a, M: 'a>(palette: Palette, role: Role, hue: f32, on: impl Fn(PickerInput) -> M + 'a) -> iced::Element<'a, M> {
    iced::Element::from(canvas(Picker { palette, subject: Subject::Theme(role), hue }).width(WIDTH).height(HEIGHT)).map(on)
}

/// The picker for a free colour, `now` at `hue`, publishing through `on`.
pub fn view_free<'a, M: 'a>(palette: Palette, now: Color, hue: f32, on: impl Fn(PickerInput) -> M + 'a) -> iced::Element<'a, M> {
    iced::Element::from(canvas(Picker { palette, subject: Subject::Free(now), hue }).width(WIDTH).height(HEIGHT)).map(on)
}

/// A free colour's field at `hue`: every lightness (top row lightest), chroma up to
/// [`FREE_CHROMA`] rightwards, all open (outside sRGB: nothing).
pub fn free_field(hue: f32, cols: usize, rows: usize) -> Vec<FieldCell> {
    let mut out = Vec::with_capacity(cols * rows);
    for r in 0..rows {
        let l = 1.0 - (r as f32 + 0.5) / rows as f32;
        for k in 0..cols {
            let c = (k as f32 + 0.5) / cols as f32 * FREE_CHROMA;
            out.push(Oklch::new(l, c, hue).color().map_or(FieldCell::Out, |c| FieldCell::Open(quantize(c))));
        }
    }
    out
}

/// The free colour at a point of the field (`x` chroma, `y` lightness, 0–1 from the bottom
/// left) at `hue`: the colour there, its chroma lowered into sRGB if it must be, as bytes.
pub fn pick_free(hue: f32, x: f32, y: f32) -> Color {
    quantize(Oklch::new(y.clamp(0.0, 1.0), x.clamp(0.0, 1.0) * FREE_CHROMA, hue).clamped())
}

/// A free colour `now` at a new hue (its lightness and chroma kept as far as sRGB allows).
pub fn pick_free_hue(now: Color, hue: f32) -> Color {
    let o = Oklch::of(now);
    quantize(Oklch { h: hue, c: o.c.min(FREE_CHROMA), ..o }.clamped())
}

/// A colour's hue for the picker: its own, or `fallback` for a grey.
pub fn hue_of(c: Color, fallback: f32) -> f32 {
    let o = Oklch::of(c);
    if o.c < 0.004 { fallback } else { o.h }
}
