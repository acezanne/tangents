//! The drum grid canvas: fourteen rows (kick at the bottom) on the shared time axis, row names in
//! the gutter, hits as small pink pills. Rows the current drum instrument cannot play yet are
//! drawn faint, with a dash after their name. A muted row has its name faint and struck through
//! and its hits drawn hollow. While the pointer is over a row's name, a small speaker at the
//! gutter's right edge plays the row. Collapsed, it is a thin overview strip.
//!
//! Like the piano roll it only draws and reports the pointer ([`DrumInput`]); the app decides.

use crate::model::drums::{AUDITION_W, DrumMap, GutterZone, OVERVIEW_H, ROW_H, ROWS, RowMutes, body_h, gutter_zone, row_at, row_top};
use crate::model::viewport::GUTTER;
use crate::ui::icons::{self, Icon};
use crate::ui::piano_roll::{Layer, label};
use crate::ui::theme::{self, fade, white};
use crate::ui::timeline::{self, Head, Time, hair_h, rounded};
use iced::keyboard;
use iced::widget::canvas::{self, Action, Event, Frame, Geometry};
use iced::widget::canvas::{Path, Stroke};
use iced::widget::text::Alignment;
use iced::{Point, Rectangle, Renderer, Size, Theme, mouse};
use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum DrumInput {
    Press { at: Point },
    Drag { at: Point },
    Release,
    Wheel { at: Point, dx: f32, dy: f32, zoom: bool },
    Resized(Size),
}

#[derive(Default)]
pub struct Caches {
    pub grid: Layer,
    pub hits: Layer,
}

pub struct DrumGrid<'a> {
    pub hits: &'a [(usize, i64)],
    pub map: &'a DrumMap,
    pub time: Time,
    pub head: Head,
    pub collapsed: bool,
    pub muted: bool,
    /// The row being played from the gutter.
    pub sounding: Option<usize>,
    pub row_mutes: RowMutes,
    /// Screenshots only: a gutter cell drawn as if the pointer were over it.
    pub fake_hover: Option<(usize, GutterZone)>,
    pub caches: &'a Caches,
}

/// The row under the pointer and the part of its gutter cell (none: on the grid).
type Hover = (usize, Option<GutterZone>);

#[derive(Default)]
pub struct Pointer {
    pressed: bool,
    hover: Option<Hover>,
    zoom: bool,
    size: Size,
}

impl DrumGrid<'_> {
    fn draw_grid(&self, f: &mut Frame, size: Size, hover: Option<Hover>) {
        let h = size.height.min(body_h());
        let area = timeline::body(size.width, 0.0, h);
        f.with_clip(area, |f| {
            for row in 0..ROWS.len() {
                let y = row_top(row);
                if !self.map.sounds(row) {
                    f.fill_rectangle(Point::new(GUTTER, y), Size::new(area.width, ROW_H), theme::rgba(0, 0, 0, 30));
                }
                if hover.is_some_and(|(r, _)| r == row) {
                    f.fill_rectangle(Point::new(GUTTER, y), Size::new(area.width, ROW_H), white(8));
                }
                hair_h(f, y + ROW_H, GUTTER, size.width, theme::GRID_ROW);
            }
            timeline::grid(f, &self.time, 0.0, h, size.width);
        });
    }

    fn draw_hits(&self, f: &mut Frame, size: Size) {
        let h = size.height.min(body_h());
        let area = timeline::body(size.width, 0.0, h);
        let vp = &self.time.vp;
        let w = (vp.width_of(self.time.step) - 2.0).max(3.0);
        f.with_clip(area, |f| {
            for &(row, start) in self.hits {
                let x = vp.x_of(start) + 1.0;
                if x > size.width || x + w < GUTTER {
                    continue;
                }
                let alpha = if self.muted { 0.4 } else { 0.9 } * if self.map.sounds(row) { 1.0 } else { 0.45 };
                let pill = Rectangle { x, y: row_top(row) + 2.5, width: w, height: ROW_H - 5.0 };
                if self.row_muted(row) {
                    // Muted: an outline, still there to edit.
                    let r = Rectangle { x: pill.x + 0.5, y: pill.y + 0.5, width: pill.width - 1.0, height: pill.height - 1.0 };
                    let path = Path::rounded_rectangle(r.position(), r.size(), 2.5.into());
                    f.stroke(&path, Stroke::default().with_width(1.0).with_color(fade(theme::DRUM, alpha * 0.6)));
                } else {
                    rounded(f, pill, 3.0, fade(theme::DRUM, alpha));
                }
            }
        });
        timeline::gutter(f, 0.0, h);
        for (row, name) in ROWS.iter().enumerate() {
            let y = row_top(row);
            if self.sounding == Some(row) {
                f.fill_rectangle(Point::new(0.0, y), Size::new(GUTTER - 1.0, ROW_H), theme::rgba(255, 158, 214, 46));
            }
            let sounds = self.map.sounds(row);
            let muted = self.row_muted(row);
            let color = if muted {
                white(80)
            } else if self.sounding == Some(row) {
                theme::TEXT
            } else if sounds {
                theme::TEXT_DIM
            } else {
                white(80)
            };
            label(f, name, Point::new(12.0, y + ROW_H / 2.0 + 0.5), 10.5, color, Alignment::Left);
            if muted {
                // Struck through: about the name's width (two or three lowercase letters).
                let w = name.len() as f32 * 5.5 + 2.0;
                f.fill_rectangle(Point::new(11.0, (y + ROW_H / 2.0).round()), Size::new(w, 1.0), theme::TEXT_FAINT);
            }
            if !sounds {
                // "no sound yet": a short dash after the name.
                f.fill_rectangle(Point::new(36.0, (y + ROW_H / 2.0).round()), Size::new(8.0, 1.0), white(80));
            }
        }
    }

    fn draw_overview(&self, f: &mut Frame, size: Size) {
        let area = timeline::body(size.width, 0.0, size.height);
        let vp = &self.time.vp;
        f.with_clip(area, |f| {
            timeline::grid(f, &self.time, 0.0, size.height, size.width);
            for &(row, start) in self.hits {
                let x = vp.x_of(start);
                if x < GUTTER - 2.0 || x > size.width {
                    continue;
                }
                // The low rows (kick, snare) carry the rhythm: brighter. Muted rows barely show.
                let a = if self.muted { 0.35 } else { 0.85 }
                    * (1.0 - row as f32 / ROWS.len() as f32 * 0.6)
                    * if self.row_muted(row) { 0.25 } else { 1.0 };
                f.fill_rectangle(Point::new(x.round() + 1.0, 2.0), Size::new(2.0, size.height - 4.0), fade(theme::DRUM, a));
            }
        });
        timeline::gutter(f, 0.0, size.height);
    }

    fn row_muted(&self, row: usize) -> bool {
        self.row_mutes.get(row).copied().unwrap_or(false)
    }

    /// The speaker of the row whose gutter cell the pointer is over (or that is being played),
    /// right-aligned in the gutter: brighter over the speaker itself.
    fn draw_audition(&self, f: &mut Frame, hover: Option<Hover>) {
        let (row, lit) = match (self.sounding, hover) {
            (Some(r), _) => (r, true),
            (None, Some((r, Some(zone)))) => (r, zone == GutterZone::Audition),
            _ => return,
        };
        let at = Point::new(GUTTER - AUDITION_W / 2.0, row_top(row) + ROW_H / 2.0);
        if lit {
            f.fill_rectangle(Point::new(GUTTER - AUDITION_W, row_top(row) + 1.0), Size::new(AUDITION_W - 1.0, ROW_H - 2.0), white(14));
        }
        icons::draw(f, Icon::Audition, at, 15.0, if lit { theme::TEXT } else { theme::TEXT_DIM });
    }
}

impl canvas::Program<DrumInput> for DrumGrid<'_> {
    type State = Pointer;

    fn update(&self, state: &mut Pointer, event: &Event, bounds: Rectangle, cursor: mouse::Cursor) -> Option<Action<DrumInput>> {
        let size = bounds.size();
        if state.size != size {
            state.size = size;
            return Some(Action::publish(DrumInput::Resized(size)));
        }
        let at = cursor.position_in(bounds);
        match event {
            Event::Keyboard(keyboard::Event::ModifiersChanged(m)) => {
                state.zoom = m.command() || m.control();
                None
            }
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)) if !self.collapsed => {
                let at = at.filter(|p| p.x <= timeline::right(size.width))?;
                state.pressed = true;
                Some(Action::publish(DrumInput::Press { at }).and_capture())
            }
            Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)) if state.pressed => {
                state.pressed = false;
                Some(Action::publish(DrumInput::Release).and_capture())
            }
            Event::Mouse(mouse::Event::CursorMoved { .. }) if state.pressed => {
                let p = cursor.position()?;
                Some(Action::publish(DrumInput::Drag { at: Point::new(p.x - bounds.x, p.y - bounds.y) }).and_capture())
            }
            Event::Mouse(mouse::Event::CursorMoved { .. } | mouse::Event::CursorLeft) => {
                let hover = if self.collapsed {
                    None
                } else {
                    at.filter(|p| p.x <= timeline::right(size.width)).and_then(|p| row_at(p.y).map(|r| (r, gutter_zone(p.x))))
                };
                (hover != state.hover).then(|| {
                    state.hover = hover;
                    Action::request_redraw()
                })
            }
            Event::Mouse(mouse::Event::WheelScrolled { delta }) => {
                let at = at?;
                let (dx, dy) = match *delta {
                    mouse::ScrollDelta::Lines { x, y } => (-x * 16.0, -y * 16.0),
                    mouse::ScrollDelta::Pixels { x, y } => (-x, -y),
                };
                Some(Action::publish(DrumInput::Wheel { at, dx, dy, zoom: state.zoom }).and_capture())
            }
            _ => None,
        }
    }

    fn draw(&self, state: &Pointer, renderer: &Renderer, _theme: &Theme, bounds: Rectangle, _cursor: mouse::Cursor) -> Vec<Geometry> {
        let size = bounds.size();
        let key = |extra: &dyn Fn(&mut DefaultHasher)| {
            let mut h = DefaultHasher::new();
            size.width.to_bits().hash(&mut h);
            size.height.to_bits().hash(&mut h);
            self.time.hash_into(&mut h);
            (self.collapsed, self.map.name).hash(&mut h);
            extra(&mut h);
            h.finish()
        };
        let hover = self.fake_hover.map(|(r, z)| (r, Some(z))).or(if state.pressed { None } else { state.hover });
        let mut out = Vec::with_capacity(3);
        if self.collapsed {
            out.push(
                self.caches.hits.draw(renderer, size, key(&|h| (self.hits, self.muted, self.row_mutes).hash(h)), |f| self.draw_overview(f, size)),
            );
        } else {
            out.push(self.caches.grid.draw(renderer, size, key(&|h| hover.hash(h)), |f| self.draw_grid(f, size, hover)));
            out.push(
                self.caches
                    .hits
                    .draw(renderer, size, key(&|h| (self.hits, self.muted, self.sounding, self.row_mutes).hash(h)), |f| self.draw_hits(f, size)),
            );
        }
        let mut live = Frame::new(renderer, size);
        if !self.collapsed {
            self.draw_audition(&mut live, hover);
        }
        let h = if self.collapsed { size.height } else { size.height.min(body_h()) };
        timeline::playhead(&mut live, &self.time, Head { marker: false, ..self.head }, (0.0, h), size.width);
        out.push(live.into_geometry());
        out
    }

    fn mouse_interaction(&self, state: &Pointer, bounds: Rectangle, cursor: mouse::Cursor) -> mouse::Interaction {
        if self.collapsed || (cursor.position_in(bounds).is_none() && !state.pressed) {
            return mouse::Interaction::default();
        }
        match state.hover {
            Some((_, Some(_))) => mouse::Interaction::Pointer,
            Some((_, None)) => mouse::Interaction::Crosshair,
            None => mouse::Interaction::default(),
        }
    }
}

/// The drum body's height.
pub fn height(collapsed: bool) -> f32 {
    if collapsed { OVERVIEW_H } else { body_h() }
}
