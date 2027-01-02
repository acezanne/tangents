//! The drum grid canvas: fourteen rows (kick at the bottom) on the shared time axis, row names in
//! the gutter, hits as small pills in the drum track's pink. Rows the current drum instrument cannot play yet are
//! drawn faint, with a dash before their LED. A muted row has its name faint, its LED a dark ring,
//! and its hits drawn hollow. While the pointer is over a row's name, a small speaker at the
//! gutter's right edge plays the row. At its left edge stands the row's mute hotkey in brackets; a
//! name in italics is on effect chain b (an alt click on it switches, see `app::drum_fx`). Collapsed, it is a thin overview strip. With "hide unused"
//! only some rows show (`rows`), closed up. Over the grid the pointer shows where a click puts a
//! hit (a faint ghost of one, in the cell under it); over a hit, the hit is outlined instead, as
//! a click takes it away. With the select tool there is no ghost: selected hits are drawn as
//! selected notes are in the piano roll, a marquee shows while dragged. While playing, the hits
//! heard light up (in the uncached layer, as the playhead).
//!
//! With variance on (see `app::variance`) the grid shows what plays: the variation's hits of
//! the pass heard, filled, each with a small white corner mark: in the track's colour where a
//! written hit is kept, a whiter tint where the variation added or moved one. The written hits
//! stay underneath as quiet outlines, so the pattern still reads and a click still shows where
//! it landed (drawing and the select tool work on them, as always).
//!
//! Like the piano roll it only draws and reports the pointer ([`DrumInput`]); the app decides.

use crate::model::drum_select::Layout;
use crate::model::drums::{AUDITION_W, DrumMap, GutterZone, KEY_W, OVERVIEW_H, ROW_H, ROWS, RowMutes, gutter_zone, row_at_in, row_top_in};
use crate::model::viewport::GUTTER;

/// Where a row name's LED sits (its centre), before the name: under the track header's fold
/// chevron. The name follows it; the "no sound yet" dash stands before it.
const LED_X: f32 = theme::CHEVRON_X;
const NAME_X: f32 = LED_X + 6.5;
const DASH_X: f32 = LED_X - 15.0;
/// The least row height with words in it.
const NAMES_H: f32 = 11.0;
use crate::ui::icons::{self, Icon};
use crate::ui::piano_roll::{Layer, label, label_text};
use crate::ui::theme::{self, fade, ink};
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
    /// Notes or hits dragged from another editor: the pointer over this grid (none: it left),
    /// in its coordinates and the window's; let go on it (`copy`: alt or shift held).
    CarryOver {
        at: Option<Point>,
        window: Point,
    },
    CarryDrop {
        at: Point,
        copy: bool,
    },
    /// A press; `shift` adds to the selection (or takes away) with the select tool.
    Press {
        at: Point,
        shift: bool,
    },
    /// An alt click on row `row`'s name: to the other effect chain (see `app::drum_fx`).
    Chain {
        row: usize,
    },
    /// A right click on row `row`'s mute hotkey, in the window (see `app::mute_keys`).
    KeyMenu {
        row: usize,
        window: Point,
    },
    /// A right click (a hit's variation menu, else the arrangement's menu): grid-local and in
    /// the window.
    Context {
        at: Point,
        window: Point,
    },
    /// A right click on a row's name (its mute's menu): the row, and where in the window.
    NameMenu {
        row: usize,
        window: Point,
    },
    Drag {
        at: Point,
    },
    Release,
    Wheel {
        at: Point,
        dx: f32,
        dy: f32,
        zoom: bool,
        /// Whole lines (a mouse's notches), not a trackpad's pixels.
        lines: bool,
    },
    Resized(Size),
    /// A left press it did not take, with the select tool on (see `ui::margin`): where, clamped
    /// to the grid, and how far from it.
    Outside {
        at: Point,
        dist: f32,
        shift: bool,
    },
    /// A marquee from `at` (a press in the margin it was nearest to).
    Marquee {
        at: Point,
        shift: bool,
    },
    /// The hit under the pointer changed (for its tooltip): row, start.
    Hover(Option<(usize, i64)>),
    /// Alt + scroll over a hit (see `app::timing`): as `Wheel`'s deltas; `pixels` a trackpad's;
    /// `grid`: shift held too (a move by grid steps).
    TimingWheel {
        hit: (usize, i64),
        dx: f32,
        dy: f32,
        pixels: bool,
        grid: bool,
    },
    /// An alt press on a hit (two soon: a double-click, its offset cleared).
    AltPress {
        hit: (usize, i64),
    },
}

/// The names of a grid's rows (and what is styled as them: the automation strips' label).
pub const ROW_NAME_SIZE: f32 = 10.5;
/// How much larger the names get in tall rows, from the default height to [`NAME_FULL_H`].
const NAME_GROWS: f32 = 0.25;
const NAME_FULL_H: f32 = 20.0;

/// The size of row name `s` in rows `row_h` high: growing with them, as far as the margin has
/// room for the name.
fn row_name_size(s: &str, row_h: f32) -> f32 {
    let grown = 1.0 + NAME_GROWS * ((row_h - ROW_H) / (NAME_FULL_H - ROW_H)).clamp(0.0, 1.0);
    let fits = (GUTTER - 2.0 - NAME_X) / theme::text_w(s, ROW_NAME_SIZE).max(1.0);
    ROW_NAME_SIZE * grown.min(fits.max(1.0))
}

/// [`label`] in italics: slanted here, as the app's typefaces come without an italic.
fn slanted(f: &mut Frame, s: &str, at: Point, size: f32, color: Color, align: Alignment) {
    use iced::widget::canvas::path::lyon_path::math::Transform;
    const SLANT: f32 = 0.24;
    // (About the baseline, so the word begins where an upright one does.)
    let slant = Transform::new(1.0, 0.0, -SLANT, 1.0, SLANT * (at.y + theme::sz(size) * 0.36), 0.0);
    label_text(s, at, size, color, align).draw_with(|glyph, color| f.fill(&glyph.transform(&slant), color));
}

pub fn row_name_ink() -> Color {
    theme::text_dim()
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
    /// The select tool is on: presses select and move hits, no ghost.
    pub selecting: bool,
    /// The selected hits (the edited track's), and whether the keyboard acts on them.
    pub selected: &'a [(usize, i64)],
    /// Autorepeat's ghosts (see `app::autorepeat`): (row, tick).
    pub repeats: Vec<(usize, i64)>,
    pub focused: bool,
    /// A marquee being dragged (corners).
    pub marquee: Option<(Point, Point)>,
    /// The hits lit as they are heard: (row, start, level; see `model::playing`).
    pub lit: Vec<(usize, i64, f32)>,
    /// With variance on, its hits in the pass heard: (row, start, length, a written hit kept).
    pub variation: Option<&'a [(usize, i64, i64, bool)]>,
    /// On a custom kit: its names, variations and the hits' variations.
    pub custom: Option<Custom>,
    pub margin: crate::ui::margin::Margin,
    /// The hits that sound away from where they are written (see `ui::timing`): row, start,
    /// offset (ms), manual; and which marks show.
    pub timing: Vec<(usize, i64, f32, bool)>,
    pub marks: crate::model::timing::Marks,
    /// The computer keyboard plays the pads (the track's recording helper is open): each row's
    /// key letter shows faintly by its name (see `model::drum_take`).
    pub keys: bool,
    /// The rows on effect chain b (bit n: row n): their names in italics (see `app::drum_fx`).
    pub chain_b: u16,
    /// Each row's mute hotkey (see `app::mute_keys`).
    pub mute_keys: [Option<crate::model::mute_keys::Hotkey>; ROWS.len()],
}

/// The hits' grid in a canvas `size` big: right of the row names, to the end of the arrangement.
fn grid_rect(size: Size) -> Rectangle {
    Rectangle::new(Point::new(GUTTER, 0.0), Size::new((timeline::right(size.width) - GUTTER).max(0.0), size.height))
}

/// A custom kit's side of the grid: each row's pattern name (none: the row's own), each row's
/// variation names, and every hit's variation (row, start, variation).
#[derive(Hash)]
pub struct Custom {
    pub names: [Option<String>; ROWS.len()],
    pub variations: [Vec<String>; ROWS.len()],
    pub hits: Vec<(usize, i64, u8)>,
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
    shift: bool,
    size: Size,
    /// The hit under the pointer, as last told (its tooltip).
    hit: Option<(usize, i64)>,
    alt: bool,
    /// A carried drag's pointer is over this grid.
    carry_in: bool,
}

impl DrumGrid<'_> {
    /// The grid's geometry, to find hits by points.
    pub fn layout(&self) -> Layout<'_> {
        Layout { rows: &self.rows, row_h: self.row_h, vp: self.time.vp, steps: self.time.steps }
    }

    /// The part of row `row`'s gutter cell at `x`.
    fn zone(&self, x: f32, row: usize) -> Option<GutterZone> {
        gutter_zone(x, self.map.sounds(row))
    }

    /// The row whose name `p` is on.
    fn name_at(&self, p: Point) -> Option<usize> {
        row_at_in(&self.rows, p.y, self.row_h).filter(|r| self.zone(p.x, *r) == Some(GutterZone::Name))
    }

    /// The row whose mute hotkey `p` is on.
    fn key_at(&self, p: Point) -> Option<usize> {
        row_at_in(&self.rows, p.y, self.row_h).filter(|r| self.zone(p.x, *r) == Some(GutterZone::Key))
    }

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
                    f.fill_rectangle(Point::new(GUTTER, y), Size::new(area.width, self.row_h), theme::shade(30));
                }
                if hover.is_some_and(|(r, _)| r == row) {
                    f.fill_rectangle(Point::new(GUTTER, y), Size::new(area.width, self.row_h), ink(8));
                }
                hair_h(f, y + self.row_h, GUTTER, size.width, theme::grid_row());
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
            if let Some(v) = self.variation {
                self.draw_variation(f, size, v);
            }
            let mut sel: Vec<(usize, i64)> = self.selected.to_vec();
            for &(row, start) in self.hits {
                let Some(pill) = self.pill(row, start) else { continue };
                if pill.x > size.width || pill.x + pill.width < GUTTER {
                    continue;
                }
                let alpha = if self.muted { 0.4 } else { 0.9 } * if self.map.sounds(row) { 1.0 } else { 0.45 };
                let selected = sel.iter().position(|s| *s == (row, start)).map(|i| sel.swap_remove(i)).is_some();
                if self.row_muted(row) || self.variation.is_some() {
                    // Muted (or under a variation): an outline, still there to edit.
                    let r = Rectangle { x: pill.x + 0.5, y: pill.y + 0.5, width: pill.width - 1.0, height: pill.height - 1.0 };
                    let path = Path::rounded_rectangle(r.position(), r.size(), 2.5.into());
                    f.stroke(&path, Stroke::default().with_width(1.0).with_color(fade(self.color, alpha * 0.6)));
                } else {
                    rounded(f, pill, 3.0, fade(self.color, if selected { (alpha / 0.9).min(1.0) } else { alpha }));
                }
                // A hit playing another than its row's first sound: a small notch, top right.
                if let Some(c) = &self.custom
                    && c.hits.iter().any(|h| h.0 == row && h.1 == start && !(h.2 as usize).is_multiple_of(c.variations[row].len().max(1)))
                    && pill.width >= 6.0
                {
                    f.fill_rectangle(Point::new(pill.x + pill.width - 4.0, pill.y + 1.0), Size::new(3.0, 3.0), fade(theme::text(), 0.75));
                }
                if selected {
                    // As a selected note in the piano roll: brighter, a white edge while the
                    // keyboard acts here.
                    rounded(f, pill, 3.0, fade(theme::text(), 0.38));
                    if self.focused {
                        let r = Rectangle { x: pill.x + 0.5, y: pill.y + 0.5, width: pill.width - 1.0, height: pill.height - 1.0 };
                        let path = Path::rounded_rectangle(r.position(), r.size(), 2.5.into());
                        f.stroke(&path, Stroke::default().with_width(1.0).with_color(theme::text()));
                    }
                }
            }
            for &(row, start) in &self.repeats {
                let Some(pill) = self.pill(row, start) else { continue };
                if pill.x > size.width || pill.x + pill.width < GUTTER {
                    continue;
                }
                crate::ui::autorepeat::ghost_rect(f, pill, self.color);
            }
            self.draw_timing(f, size, None);
        });
        timeline::gutter(f, 0.0, h);
        for (row, name) in ROWS.iter().enumerate() {
            let Some(y) = self.top(row) else { continue };
            if self.sounding == Some(row) {
                f.fill_rectangle(Point::new(0.0, y), Size::new(GUTTER - 1.0, self.row_h), theme::muted_row());
            }
            let sounds = self.map.sounds(row);
            let muted = self.row_muted(row);
            let color = if muted {
                ink(80)
            } else if self.sounding == Some(row) {
                theme::text()
            } else if sounds {
                row_name_ink()
            } else {
                ink(80)
            };
            // Rows too low for a name keep only its marks.
            if self.row_h >= NAMES_H {
                let name = self.custom.as_ref().and_then(|c| c.names[row].as_deref()).unwrap_or(name);
                let short: String = name.chars().take(6).collect();
                let at = Point::new(NAME_X, y + self.row_h / 2.0 + 0.5);
                let draw = if sounds && crate::drum_fx::has(self.chain_b, row) { slanted } else { label };
                draw(f, &short, at, row_name_size(&short, self.row_h), color, Alignment::Left);
            }
            // The name's toggle (a click on it mutes the row): an LED before it, lit in the
            // track's colour while the row plays, a faint ring when muted.
            let at = Point::new(LED_X, y + self.row_h / 2.0);
            let r = (self.row_h / 2.0 - 2.0).clamp(1.5, 2.5);
            if muted {
                f.stroke(&Path::circle(at, r - 0.5), Stroke::default().with_width(1.0).with_color(ink(90)));
            } else {
                f.fill(&Path::circle(at, r), fade(self.color, if sounds { 0.95 } else { 0.45 }));
            }
            if !sounds {
                // "no sound yet": a short dash before the LED.
                f.fill_rectangle(Point::new(DASH_X, (y + self.row_h / 2.0).round()), Size::new(8.0, 1.0), ink(80));
            }
            self.draw_mute_key(f, row, y, false);
        }
    }

    /// Row `row`'s mute hotkey, its top at `y`, in brackets at the margin's left edge (see
    /// `app::mute_keys`); brighter with the pointer over it. None in a row too low for letters or
    /// with no sound (its dash stands there).
    fn draw_mute_key(&self, f: &mut Frame, row: usize, y: f32, hover: bool) {
        if self.row_h < NAMES_H || !self.map.sounds(row) {
            return;
        }
        let m = crate::app::mute_keys::mark(self.mute_keys[row]);
        let at = Point::new(m.x, y + self.row_h / 2.0 + 0.5);
        f.fill_text(canvas::Text {
            font: crate::ui::fonts::mono(),
            ..label_text(&m.words, at, m.size, crate::app::mute_keys::mark_ink(hover), Alignment::Left)
        });
    }

    /// The hotkey the pointer is over.
    fn draw_key_hover(&self, f: &mut Frame, hover: Option<Hover>) {
        let Some((row, Some(GutterZone::Key))) = hover else { return };
        if let Some(y) = self.top(row) {
            f.fill_rectangle(Point::new(0.0, y + 1.0), Size::new(KEY_W, self.row_h - 2.0), ink(14));
            self.draw_mute_key(f, row, y, true);
        }
    }

    /// The key letters by the row names, while the computer keyboard plays the pads: faint, in
    /// the speaker's place (a row whose speaker shows shows that instead).
    fn draw_keys(&self, f: &mut Frame, hover: Option<Hover>) {
        if !self.keys || self.row_h < NAMES_H {
            return;
        }
        let speaker = self.sounding.or(hover.map(|h| h.0));
        for &row in self.rows.iter().filter(|r| Some(**r) != speaker) {
            let (Some(y), Some(k)) = (self.top(row), crate::model::drum_take::row_key(row)) else { continue };
            label(f, &k.to_string(), Point::new(GUTTER - AUDITION_W / 2.0, y + self.row_h / 2.0 + 0.5), 10.5, theme::text_faint(), Alignment::Center);
        }
    }

    /// A variation's hits (see the module text).
    fn draw_variation(&self, f: &mut Frame, size: Size, marks: &[(usize, i64, i64, bool)]) {
        let added = theme::flash(self.color, 0.5);
        for &(row, start, _, kept) in marks {
            let Some(pill) = self.pill(row, start) else { continue };
            if pill.x > size.width || pill.x + pill.width < GUTTER {
                continue;
            }
            let alpha = if self.muted || self.row_muted(row) { 0.35 } else { 0.9 } * if self.map.sounds(row) { 1.0 } else { 0.45 };
            rounded(f, pill, 3.0, fade(if kept { self.color } else { added }, alpha));
            // The corner mark: variance plays this.
            let c = (pill.height * 0.45).clamp(2.0, 4.0);
            let (x, y) = (pill.x + pill.width - 1.0, pill.y + 1.0);
            let mark = Path::new(|b| {
                b.move_to(Point::new(x - c, y));
                b.line_to(Point::new(x, y));
                b.line_to(Point::new(x, y + c));
                b.close();
            });
            f.fill(&mark, fade(theme::text(), 0.85 * alpha));
        }
    }

    fn draw_overview(&self, f: &mut Frame, size: Size) {
        let area = timeline::body(size.width, 0.0, size.height);
        let vp = &self.time.vp;
        f.with_clip(area, |f| {
            timeline::grid(f, &self.time, 0.0, size.height, size.width);
            let shown: Vec<(usize, i64)> = match self.variation {
                Some(v) => v.iter().map(|m| (m.0, m.1)).collect(),
                None => self.hits.iter().copied().chain(self.generated.iter().map(|g| (g.0, g.1))).collect(),
            };
            for (row, start) in shown {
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

    /// Hit `(row, start)`'s pill: where it is, as wide as the step it starts in (off-grid hits
    /// too). None if its row is not shown.
    fn pill(&self, row: usize, start: i64) -> Option<Rectangle> {
        let steps = self.time.steps;
        // A step long, or up to the next hit on its row within it (hits the knife halved).
        let step = steps.len(steps.index(start));
        let next = self.hits.iter().filter(|(r, s)| *r == row && *s > start && *s < start + step).map(|(_, s)| *s).min();
        let len = next.map_or(step, |n| n - start);
        let w = (self.time.vp.width_of(len) - 2.0).max(3.0);
        let top = self.top(row)?;
        Some(Rectangle { x: self.time.vp.x_of(start) + 1.0, y: top + 2.5, width: w, height: self.row_h - 5.0 })
    }

    /// The hits' timing marks (see `ui::timing`), only those in sight; with `hovered`, that
    /// hit's mark alone with its value beside it.
    fn draw_timing(&self, f: &mut Frame, size: Size, hovered: Option<(usize, i64)>) {
        use crate::ui::timing::{Mark, cap_for, draw, draw_caption, visible};
        let steps = self.time.steps;
        for &(row, start, ms, manual) in &self.timing {
            if hovered.is_some_and(|h| h != (row, start)) {
                continue;
            }
            let spacing = self.time.vp.width_of(steps.len(steps.index(start)));
            if !visible(manual, self.marks, spacing) && hovered.is_none() {
                continue;
            }
            let Some(pill) = self.pill(row, start) else { continue };
            if pill.x > size.width + 30.0 || pill.x + 30.0 < GUTTER {
                continue;
            }
            let m = Mark { x: pill.x, y: pill.center_y(), ms, manual };
            let ink = if manual { theme::text() } else { theme::text_dim() };
            if hovered.is_some() {
                draw_caption(f, &m, cap_for(spacing), ink);
            } else {
                draw(f, &m, cap_for(spacing), ink);
            }
        }
    }

    /// Over a hit of a custom kit: the name of the sound it plays, beside the pointer.
    fn draw_variation_name(&self, f: &mut Frame, at: Point) {
        let Some(c) = &self.custom else { return };
        let Some((row, start)) = self.layout().hit_at(self.hits, at.x, at.y) else { return };
        let names = &c.variations[row];
        if names.len() < 2 {
            return;
        }
        let v = c.hits.iter().find(|h| h.0 == row && h.1 == start).map_or(0, |h| h.2 as usize % names.len());
        label(f, &format!("{v} {}", names[v]), Point::new(at.x + 12.0, at.y - 10.0), 10.5, theme::text(), Alignment::Left);
    }

    /// The hits being heard, lit (see `timeline::lit_note`).
    fn draw_lit(&self, f: &mut Frame, size: Size) {
        let area = timeline::body(size.width, 0.0, size.height.min(self.body_h()));
        f.with_clip(area, |f| {
            for &(row, start, level) in &self.lit {
                if let Some(pill) = self.pill(row, start) {
                    timeline::lit_note(f, pill, 3.0, self.color, level);
                }
            }
        });
    }

    /// The select tool's marquee.
    fn draw_marquee(&self, f: &mut Frame, (a, b): (Point, Point)) {
        let (x0, y0) = (a.x.min(b.x), a.y.min(b.y));
        let r = Path::rectangle(Point::new(x0.round() + 0.5, y0.round() + 0.5), Size::new((a.x - b.x).abs().round(), (a.y - b.y).abs().round()));
        f.fill(&r, ink(8));
        f.stroke(&r, Stroke::default().with_width(1.0).with_color(ink(70)));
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
            f.fill_rectangle(Point::new(GUTTER - AUDITION_W, top + 1.0), Size::new(AUDITION_W - 1.0, self.row_h - 2.0), ink(14));
        }
        icons::draw(f, Icon::Audition, at, 15.0, if lit { theme::text() } else { theme::text_dim() });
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
        if self.selecting && over.is_none() {
            return;
        }
        let x = vp.x_of(over.map_or(cell, |h| h.1)) + 1.0;
        let pill = Rectangle { x, y: top + 2.5, width: w, height: self.row_h - 5.0 };
        if over.is_some() {
            let r = Rectangle { x: pill.x - 1.0, y: pill.y - 1.0, width: pill.width + 2.0, height: pill.height + 2.0 };
            let path = Path::rounded_rectangle(r.position(), r.size(), 4.0.into());
            f.stroke(&path, Stroke::default().with_width(1.5).with_color(theme::text()));
        } else {
            rounded(f, pill, 3.0, fade(self.color, 0.36));
        }
    }
}

impl canvas::Program<DrumInput> for DrumGrid<'_> {
    type State = Pointer;

    fn update(&self, state: &mut Pointer, event: &Event, bounds: Rectangle, cursor: mouse::Cursor) -> Option<Action<DrumInput>> {
        let size = bounds.size();
        if state.size != size && crate::ui::margin::reports_size(event) {
            state.size = size;
            return Some(Action::publish(DrumInput::Resized(size)));
        }
        let at = cursor.position_in(bounds);
        match event {
            Event::Keyboard(keyboard::Event::ModifiersChanged(m)) => {
                state.zoom = m.command() || m.control();
                state.shift = m.shift();
                state.alt = m.alt();
                None
            }
            // Notes or hits dragged in another editor (see `app::carry`): the pointer over this
            // one, and a drop on it.
            Event::Mouse(mouse::Event::CursorMoved { .. }) if self.margin.carry && !state.pressed => {
                if at.is_none() && !state.carry_in {
                    return None;
                }
                state.carry_in = at.is_some();
                Some(Action::publish(DrumInput::CarryOver { at, window: cursor.position().unwrap_or(Point::ORIGIN) }))
            }
            Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)) if self.margin.carry && !state.pressed => {
                state.carry_in = false;
                at.map(|at| Action::publish(DrumInput::CarryDrop { at, copy: state.alt || state.shift }))
            }
            // Alt on a hit: its timing (see `app::timing`).
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)) if !self.collapsed && state.alt && at.is_some() && state.hit.is_some() => {
                state.hit.map(|hit| Action::publish(DrumInput::AltPress { hit }).and_capture())
            }
            // On a name: the row's effect chain.
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left))
                if !self.collapsed && state.alt && at.is_some_and(|p| self.name_at(p).is_some()) =>
            {
                let row = self.name_at(at?)?;
                Some(Action::publish(DrumInput::Chain { row }).and_capture())
            }
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)) if !self.collapsed => {
                let Some(at) = at.filter(|p| p.x <= timeline::right(size.width)) else {
                    let grid = grid_rect(size);
                    let local = crate::ui::margin::local(cursor, bounds)?;
                    let (at, dist) = (crate::ui::margin::clamp(local, grid), crate::ui::margin::distance(local, grid));
                    return self.margin.armed.then(|| Action::publish(DrumInput::Outside { at, dist, shift: state.shift }));
                };
                state.pressed = true;
                Some(Action::publish(DrumInput::Press { at, shift: state.shift }).and_capture())
            }
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Right)) if !self.collapsed && at.is_some_and(|p| self.key_at(p).is_some()) => {
                let row = self.key_at(at?)?;
                Some(Action::publish(DrumInput::KeyMenu { row, window: cursor.position()? }).and_capture())
            }
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Right)) if !self.collapsed && at.is_some_and(|p| self.name_at(p).is_some()) => {
                let row = self.name_at(at?)?;
                Some(Action::publish(DrumInput::NameMenu { row, window: cursor.position()? }).and_capture())
            }
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Right)) if !self.collapsed && self.custom.is_some() => {
                let at = at.filter(|p| p.x > GUTTER && p.x <= timeline::right(size.width))?;
                let window = cursor.position()?;
                Some(Action::publish(DrumInput::Context { at, window }).and_capture())
            }
            // A marquee begun in the margin (see `ui::margin`): its moves and release.
            Event::Mouse(mouse::Event::CursorMoved { .. }) if self.margin.owner && !state.pressed => {
                let at = crate::ui::margin::clamp(crate::ui::margin::local(cursor, bounds)?, grid_rect(size));
                Some(Action::publish(DrumInput::Drag { at }))
            }
            Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)) if self.margin.owner && !state.pressed => {
                Some(Action::publish(DrumInput::Release))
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
                        .and_then(|p| row_at_in(&self.rows, p.y, self.row_h).map(|r| (r, self.zone(p.x, r))))
                };
                let on_grid = at.filter(|_| matches!(hover, Some((_, None))));
                let hit = on_grid.and_then(|p| self.layout().hit_at(self.hits, p.x, p.y));
                if hit != state.hit {
                    state.hit = hit;
                    state.hover = hover;
                    state.at = on_grid;
                    return Some(Action::publish(DrumInput::Hover(hit)));
                }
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
                // Alt over a hit: its timing, not the view (see `app::timing`).
                if state.alt
                    && !state.zoom
                    && let Some(hit) = state.hit
                {
                    let pixels = matches!(delta, mouse::ScrollDelta::Pixels { .. });
                    return Some(Action::publish(DrumInput::TimingWheel { hit, dx, dy, pixels, grid: state.shift }).and_capture());
                }
                Some(Action::publish(DrumInput::Wheel { at, dx, dy, zoom: state.zoom, lines: matches!(delta, mouse::ScrollDelta::Lines { .. }) }).and_capture())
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
            out.push(layer(renderer, size, hits, key(&|h| (self.hits, &self.generated, self.muted, self.row_mutes, self.variation).hash(h)), |f| {
                self.draw_overview(f, size)
            }));
        } else {
            out.push(layer(renderer, size, grid, key(&|h| hover.hash(h)), |f| self.draw_grid(f, size, hover)));
            let hits_key = key(&|h| {
                (self.hits, &self.generated, self.muted, self.sounding, self.row_mutes, self.selected, self.focused, self.variation, &self.custom)
                    .hash(h);
                (self.chain_b, self.mute_keys).hash(h);
                self.repeats.hash(h);
                for m in &self.timing {
                    (m.0, m.1, m.2.to_bits(), m.3).hash(h);
                }
                self.marks.hash(h);
            });
            out.push(layer(renderer, size, hits, hits_key, |f| self.draw_hits(f, size)));
        }
        let mut live = Frame::new(renderer, size);
        if !self.collapsed {
            self.draw_lit(&mut live, size);
            self.draw_keys(&mut live, hover);
            self.draw_audition(&mut live, hover);
            self.draw_key_hover(&mut live, hover);
            if let Some(m) = self.marquee {
                self.draw_marquee(&mut live, m);
            }
            // A hovered hit's exact timing, beside its mark.
            if !state.pressed
                && let Some(hit) = state.hit.or_else(|| self.fake_point.and_then(|p| self.layout().hit_at(self.hits, p.x, p.y)))
            {
                self.draw_timing(&mut live, size, Some(hit));
            }
            if !state.pressed
                && let Some(at) = self.fake_point.or(state.at)
            {
                self.draw_ghost(&mut live, size, at);
                self.draw_variation_name(&mut live, at);
            }
        }
        let h = if self.collapsed { size.height } else { size.height.min(self.body_h()) };
        crate::ui::region::dim(&mut live, &self.time, (0.0, h), size.width);
        timeline::playhead(&mut live, &self.time, Head { marker: false, ..self.head }, (0.0, h), size.width);
        out.push(live.into_geometry());
        out
    }

    fn mouse_interaction(&self, state: &Pointer, bounds: Rectangle, cursor: mouse::Cursor) -> mouse::Interaction {
        if self.collapsed || (cursor.position_in(bounds).is_none() && !state.pressed) {
            return mouse::Interaction::default();
        }
        // Over the grid the ghost hit shows where a click lands: no crosshair. With the select
        // tool a hit can be taken hold of.
        let over_hit = || state.at.is_some_and(|p| self.selecting && self.layout().hit_at(self.hits, p.x, p.y).is_some());
        match state.hover {
            Some((_, None)) if self.selecting && state.pressed && self.marquee.is_none() => mouse::Interaction::Grabbing,
            Some((_, None)) if over_hit() => mouse::Interaction::Grab,
            Some((_, None)) if self.selecting => mouse::Interaction::default(),
            Some(_) => mouse::Interaction::Pointer,
            None => mouse::Interaction::default(),
        }
    }
}

/// The drum body's height with `rows` rows `row_h` high shown.
pub fn height(collapsed: bool, rows: usize, row_h: f32) -> f32 {
    if collapsed { OVERVIEW_H } else { rows as f32 * row_h }
}
