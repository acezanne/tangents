//! The drum grid canvas: fourteen rows (kick at the bottom) on the shared time axis, row names in
//! the gutter, hits as small pills in the drum track's pink. Rows the current drum instrument cannot play yet are
//! drawn faint, with a dash after their name. A muted row has its name faint, its LED a dark ring,
//! and its hits drawn hollow. While the pointer is over a row's name, a small speaker at the
//! gutter's right edge plays the row. Collapsed, it is a thin overview strip. With "hide unused"
//! only some rows show (`rows`), closed up. Over the grid the pointer shows where a click puts a
//! hit (a faint ghost of one, in the cell under it); over a hit, the hit is outlined instead, as
//! a click takes it away.
//!
//! Like the piano roll it only draws and reports the pointer ([`DrumInput`]); the app decides.

use crate::model::drums::{AUDITION_W, DrumMap, GutterZone, OVERVIEW_H, ROWS, RowMutes, gutter_zone, row_at_in, row_top_in};
use crate::model::viewport::GUTTER;

/// Where a row name's LED sits (its centre), before the name.
const LED_X: f32 = 6.0;
use crate::ui::icons::{self, Icon};
use crate::ui::piano_roll::{Layer, label};
use crate::ui::theme::{self, fade, white};
use crate::ui::timeline::{self, Head, Time, hair_h, rounded};
use iced::keyboard;
use iced::widget::canvas::{self, Action, Event, Frame, Geometry};
use iced::widget::canvas::{Path, Stroke};
use iced::widget::text::Alignment;
use iced::{Color, Point, Rectangle, Renderer, Size, Theme, mouse};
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

/// One layer of a grid: through its cache, or (no cache of its own) drawn afresh.
fn layer(renderer: &Renderer, size: Size, cache: Option<&Layer>, key: u64, draw: impl FnOnce(&mut Frame)) -> Geometry {
    match cache {
        Some(c) => c.draw(renderer, size, key, draw),
        None => {
            let mut f = Frame::new(renderer, size);
            draw(&mut f);
            f.into_geometry()
        }
    }
}

#[derive(Default)]
pub struct Caches {
    pub grid: Layer,
    pub hits: Layer,
}

pub struct DrumGrid<'a> {
    pub hits: &'a [(usize, i64)],
    /// The hits a code pattern made, in the pass sounding now: (row, start, length), drawn as
    /// dotted outlines with a solid onset mark (read only).
    pub generated: Vec<(usize, i64, i64)>,
    /// The rows shown, bottom to top (all of them unless unused ones are hidden), and their
    /// height (the vertical zoom's).
    pub rows: Vec<usize>,
    pub row_h: f32,
    /// The track's colour (a tint of the drum pink).
    pub color: Color,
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
    /// Screenshots only: the pointer as if over this point of the grid (the ghost hit).
    pub fake_point: Option<Point>,
    /// The track's own layers; none yet: drawn afresh (a grid never shares another's).
    pub caches: Option<&'a Caches>,
}

/// The row under the pointer and the part of its gutter cell (none: on the grid).
type Hover = (usize, Option<GutterZone>);

#[derive(Default)]
pub struct Pointer {
    pressed: bool,
    hover: Option<Hover>,
    /// Where the pointer is over the grid (for the ghost hit).
    at: Option<Point>,
    zoom: bool,
    size: Size,
}

impl DrumGrid<'_> {
    fn body_h(&self) -> f32 {
        self.rows.len() as f32 * self.row_h
    }

    fn top(&self, row: usize) -> Option<f32> {
        row_top_in(&self.rows, row, self.row_h)
    }

    fn draw_grid(&self, f: &mut Frame, size: Size, hover: Option<Hover>) {
        let h = size.height.min(self.body_h());
        let area = timeline::body(size.width, 0.0, h);
        f.with_clip(area, |f| {
            for &row in &self.rows {
                let Some(y) = self.top(row) else { continue };
                if !self.map.sounds(row) {
                    f.fill_rectangle(Point::new(GUTTER, y), Size::new(area.width, self.row_h), theme::rgba(0, 0, 0, 30));
                }
                if hover.is_some_and(|(r, _)| r == row) {
                    f.fill_rectangle(Point::new(GUTTER, y), Size::new(area.width, self.row_h), white(8));
                }
                hair_h(f, y + self.row_h, GUTTER, size.width, theme::GRID_ROW);
            }
            timeline::grid(f, &self.time, 0.0, h, size.width);
        });
    }

    fn draw_hits(&self, f: &mut Frame, size: Size) {
        let h = size.height.min(self.body_h());
        let area = timeline::body(size.width, 0.0, h);
        let vp = &self.time.vp;
        let steps = self.time.steps;
        f.with_clip(area, |f| {
            for &(row, start, len) in &self.generated {
                let x = vp.x_of(start) + 1.0;
                let w = (vp.width_of(len.min(steps.len(steps.index(start)))) - 2.0).max(4.0);
                let Some(top) = self.top(row) else { continue };
                if x > size.width || x + w < GUTTER {
                    continue;
                }
                let alpha = if self.muted || self.row_muted(row) { 0.4 } else { 0.95 } * if self.map.sounds(row) { 1.0 } else { 0.45 };
                crate::ui::code::generated_note(f, Rectangle { x, y: top + 1.0, width: w, height: self.row_h - 2.0 }, self.color, alpha);
            }
            for &(row, start) in self.hits {
                // A hit is drawn where it is, as wide as the step it starts in (off-grid hits too).
                let w = (vp.width_of(steps.len(steps.index(start))) - 2.0).max(3.0);
                let x = vp.x_of(start) + 1.0;
                let Some(top) = self.top(row) else { continue };
                if x > size.width || x + w < GUTTER {
                    continue;
                }
                let alpha = if self.muted { 0.4 } else { 0.9 } * if self.map.sounds(row) { 1.0 } else { 0.45 };
                let pill = Rectangle { x, y: top + 2.5, width: w, height: self.row_h - 5.0 };
                if self.row_muted(row) {
                    // Muted: an outline, still there to edit.
                    let r = Rectangle { x: pill.x + 0.5, y: pill.y + 0.5, width: pill.width - 1.0, height: pill.height - 1.0 };
                    let path = Path::rounded_rectangle(r.position(), r.size(), 2.5.into());
                    f.stroke(&path, Stroke::default().with_width(1.0).with_color(fade(self.color, alpha * 0.6)));
                } else {
                    rounded(f, pill, 3.0, fade(self.color, alpha));
                }
            }
        });
        timeline::gutter(f, 0.0, h);
        for (row, name) in ROWS.iter().enumerate() {
            let Some(y) = self.top(row) else { continue };
            if self.sounding == Some(row) {
                f.fill_rectangle(Point::new(0.0, y), Size::new(GUTTER - 1.0, self.row_h), theme::rgba(255, 158, 214, 46));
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
            // Rows too low for a name keep only its marks.
            if self.row_h >= 11.0 {
                label(f, name, Point::new(12.0, y + self.row_h / 2.0 + 0.5), 10.5, color, Alignment::Left);
            }
            // The name's toggle (a click on it mutes the row): an LED before it, lit in the
            // track's colour while the row plays, a faint ring when muted.
            let at = Point::new(LED_X, y + self.row_h / 2.0);
            let r = (self.row_h / 2.0 - 2.0).clamp(1.5, 2.5);
            if muted {
                f.stroke(&Path::circle(at, r - 0.5), Stroke::default().with_width(1.0).with_color(white(90)));
            } else {
                f.fill(&Path::circle(at, r), fade(self.color, if sounds { 0.95 } else { 0.45 }));
            }
            if !sounds {
                // "no sound yet": a short dash after the name.
                f.fill_rectangle(Point::new(36.0, (y + self.row_h / 2.0).round()), Size::new(8.0, 1.0), white(80));
            }
        }
    }

    fn draw_overview(&self, f: &mut Frame, size: Size) {
        let area = timeline::body(size.width, 0.0, size.height);
        let vp = &self.time.vp;
        f.with_clip(area, |f| {
            timeline::grid(f, &self.time, 0.0, size.height, size.width);
            for (row, start) in self.hits.iter().copied().chain(self.generated.iter().map(|g| (g.0, g.1))) {
                let x = vp.x_of(start);
                if x < GUTTER - 2.0 || x > size.width {
                    continue;
                }
                // The low rows (kick, snare) carry the rhythm: brighter. Muted rows barely show.
                let a = if self.muted { 0.35 } else { 0.85 }
                    * (1.0 - row as f32 / ROWS.len() as f32 * 0.6)
                    * if self.row_muted(row) { 0.25 } else { 1.0 };
                f.fill_rectangle(Point::new(x.round() + 1.0, 2.0), Size::new(2.0, size.height - 4.0), fade(self.color, a));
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
        let Some(top) = self.top(row) else { return };
        let at = Point::new(GUTTER - AUDITION_W / 2.0, top + self.row_h / 2.0);
        if lit {
            f.fill_rectangle(Point::new(GUTTER - AUDITION_W, top + 1.0), Size::new(AUDITION_W - 1.0, self.row_h - 2.0), white(14));
        }
        icons::draw(f, Icon::Audition, at, 15.0, if lit { theme::TEXT } else { theme::TEXT_DIM });
    }

    /// Where a click would put a hit: a faint ghost of one in the cell under the pointer, or, over
    /// a hit, that hit outlined (a click takes it away).
    fn draw_ghost(&self, f: &mut Frame, size: Size, at: Point) {
        let Some(row) = row_at_in(&self.rows, at.y, self.row_h) else { return };
        let Some(top) = self.top(row) else { return };
        if at.x < GUTTER || at.x > timeline::right(size.width) {
            return;
        }
        let vp = &self.time.vp;
        let steps = self.time.steps;
        let t = vp.ticks_at(at.x);
        if t < 0.0 || t >= self.time.total as f64 {
            return;
        }
        let k = steps.index(t as i64);
        let (cell, step) = (steps.at(k), steps.len(k));
        let w = (vp.width_of(step) - 2.0).max(3.0);
        let over = self.hits.iter().find(|(r, s)| *r == row && *s >= cell && *s < cell + step);
        let x = vp.x_of(over.map_or(cell, |h| h.1)) + 1.0;
        let pill = Rectangle { x, y: top + 2.5, width: w, height: self.row_h - 5.0 };
        if over.is_some() {
            let r = Rectangle { x: pill.x - 1.0, y: pill.y - 1.0, width: pill.width + 2.0, height: pill.height + 2.0 };
            let path = Path::rounded_rectangle(r.position(), r.size(), 4.0.into());
            f.stroke(&path, Stroke::default().with_width(1.5).with_color(theme::TEXT));
        } else {
            rounded(f, pill, 3.0, fade(self.color, 0.36));
        }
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
                    at.filter(|p| p.x <= timeline::right(size.width))
                        .and_then(|p| row_at_in(&self.rows, p.y, self.row_h).map(|r| (r, gutter_zone(p.x))))
                };
                let on_grid = at.filter(|_| matches!(hover, Some((_, None))));
                // The ghost follows the pointer cell by cell: redraw when the cell changes.
                let cell = |p: Option<Point>| p.map(|p| self.time.steps.index(self.time.vp.ticks_at(p.x) as i64));
                let moved = cell(on_grid) != cell(state.at);
                state.at = on_grid;
                (hover != state.hover || moved).then(|| {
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
            (self.collapsed, self.map.name, &self.rows, self.row_h.to_bits()).hash(&mut h);
            [self.color.r, self.color.g, self.color.b].map(f32::to_bits).hash(&mut h);
            extra(&mut h);
            h.finish()
        };
        let hover = self.fake_hover.map(|(r, z)| (r, Some(z))).or(if state.pressed { None } else { state.hover });
        let mut out = Vec::with_capacity(3);
        let (grid, hits) = (self.caches.map(|c| &c.grid), self.caches.map(|c| &c.hits));
        if self.collapsed {
            out.push(layer(renderer, size, hits, key(&|h| (self.hits, &self.generated, self.muted, self.row_mutes).hash(h)), |f| {
                self.draw_overview(f, size)
            }));
        } else {
            out.push(layer(renderer, size, grid, key(&|h| hover.hash(h)), |f| self.draw_grid(f, size, hover)));
            out.push(layer(renderer, size, hits, key(&|h| (self.hits, &self.generated, self.muted, self.sounding, self.row_mutes).hash(h)), |f| {
                self.draw_hits(f, size)
            }));
        }
        let mut live = Frame::new(renderer, size);
        if !self.collapsed {
            self.draw_audition(&mut live, hover);
            if !state.pressed
                && let Some(at) = self.fake_point.or(state.at)
            {
                self.draw_ghost(&mut live, size, at);
            }
        }
        let h = if self.collapsed { size.height } else { size.height.min(self.body_h()) };
        timeline::playhead(&mut live, &self.time, Head { marker: false, ..self.head }, (0.0, h), size.width);
        out.push(live.into_geometry());
        out
    }

    fn mouse_interaction(&self, state: &Pointer, bounds: Rectangle, cursor: mouse::Cursor) -> mouse::Interaction {
        if self.collapsed || (cursor.position_in(bounds).is_none() && !state.pressed) {
            return mouse::Interaction::default();
        }
        // Over the grid the ghost hit shows where a click lands: no crosshair.
        match state.hover {
            Some(_) => mouse::Interaction::Pointer,
            None => mouse::Interaction::default(),
        }
    }
}

/// The drum body's height with `rows` rows `row_h` high shown.
pub fn height(collapsed: bool, rows: usize, row_h: f32) -> f32 {
    if collapsed { OVERVIEW_H } else { rows as f32 * row_h }
}
