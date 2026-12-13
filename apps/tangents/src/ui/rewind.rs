//! The history timeline: a vertical track running down from the toolbar's clock, the project's
//! steps along it newest at the top, each step's label left of the track and its time right of
//! it. The clock becomes the slider's handle, on the current step; dragging it moves the project
//! to the step under it (the app loads it, see `app::rewind`). Steps after the current one (redo
//! brings them back) are dimmed above the handle. A fork (another line of steps leaving the
//! current one) is drawn as a branch offset to the right of the track, dimmed, with its newest
//! step's label and time; a press on it switches to that line. Every row has a small "make a
//! version" button at its right end, shown on the row under the pointer and on the current one.
//! Floats straight on the background, no panel. Rows outside the visible height are not drawn
//! (hundreds of steps stay cheap); the wheel scrolls, and so does a drag held near the top or the
//! bottom edge (faster nearer the edge, see [`edge_speed`]).
//!
//! Each step's dot on the track is the colour of the track it changed (several: the first, the
//! others as small dots beside it), a drum row's shorthand ("bd") beside it when it changed one
//! row; changes to the project as a whole (tempo, key, bars...) are in the accent colour; a step
//! whose track is gone keeps the plain dot. A faint icon left of the track says what kind of edit
//! it was (`timeline::Category`; none when not known). Times are relative ("4 min", "yesterday");
//! the current row and the one under the pointer add the full date and time.
//!
//! A mixdown made from the project (`timeline::Kind::Artifact`) is a marker on the track, not a
//! step: a disc glyph in the accent colour, its file's name, length and part left of the track,
//! its time with the full date and time right of it, always. A press on it shows the file (the
//! pointer is a hand over it); the handle never stops on it and it has no version button. One
//! whose file is gone is dimmed, says "file missing", and takes no press.

use crate::app::history::timeline::{Category, Kind, Row};
use crate::ui::icons::{self, Icon};
use crate::ui::piano_roll::label;
use crate::ui::theme::{self, fade};
use iced::widget::canvas::{self, Action, Event, Frame, Geometry, Path, Stroke};
use iced::widget::text::Alignment;
use iced::{Color, Point, Rectangle, Renderer, Size, Theme, mouse};

/// A row's height.
pub const ROW_H: f32 = 24.0;
/// Room above the first row.
pub const TOP: f32 = 10.0;
/// From the track to the times (past a fork's offset and a drum row's shorthand).
const TIME_DX: f32 = 40.0;
/// A fork's offset right of the track.
const FORK_DX: f32 = 14.0;
/// The times' room (a relative time and, on the current row, the full one), and the version
/// button's.
const TIME_W: f32 = 124.0;
const VERSION_W: f32 = 24.0;
/// The timeline's room right of its track: the times and the version button.
pub const RIGHT_W: f32 = TIME_DX + TIME_W + VERSION_W;
/// A label's room is cut to what fits: roughly this per character at its size.
const CH: f32 = 6.4;
/// The same at the times' size.
const CAPTION_CH: f32 = 5.6;
/// From the track to the right end of the labels (the category icon between).
const LABEL_DX: f32 = 28.0;
const ICON_DX: f32 = 16.0;
/// A drag held this near the top or bottom edge scrolls, up to `EDGE_SPEED` points a second.
pub const EDGE: f32 = 48.0;
pub const EDGE_SPEED: f32 = 1200.0;
const HANDLE_R: f32 = 11.0;

/// What the pointer did over the timeline.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum RewindInput {
    /// A press on a row (not its version button).
    Press(usize),
    /// The press dragged: the pointer's height in the timeline (may be past its edges).
    Drag(f32),
    Release,
    /// A row's "make a version" button.
    Version(usize),
    /// Wheel or trackpad: points to scroll by.
    Wheel(f32),
    /// The timeline's size (its height says how many rows show).
    Resized(Size),
}

pub struct Rewind {
    pub rows: Vec<Row>,
    /// Each row's time as shown (relative).
    pub times: Vec<String>,
    /// Each row's tracks' colours (those still in the project).
    pub inks: Vec<Vec<Color>>,
    /// The track's x in the timeline.
    pub track_x: f32,
    /// Points scrolled off the top.
    pub scroll: f32,
    /// Where the handle is: the current step's row, or the one a drag is taking it to.
    pub handle: Option<usize>,
    pub dragging: bool,
}

#[derive(Default)]
pub struct Pointer {
    pressed: bool,
    last: Option<usize>,
    hover: Option<usize>,
    size: Size,
}

/// The centre of row `i`, `scroll` points scrolled.
pub fn row_y(i: usize, scroll: f32) -> f32 {
    TOP + i as f32 * ROW_H + ROW_H / 2.0 - scroll
}

/// The row at `y` (none: above the first, below the last).
pub fn row_at(y: f32, scroll: f32, rows: usize) -> Option<usize> {
    let r = (y + scroll - TOP) / ROW_H;
    (r >= 0.0 && (r as usize) < rows).then_some(r as usize)
}

/// The row a drag at `y` lands on: the nearest step of the current line (forks are chosen with
/// a press, never on the way).
pub fn line_row(rows: &[Row], y: f32, scroll: f32) -> Option<usize> {
    let n = rows.len();
    if n == 0 {
        return None;
    }
    let at = ((y + scroll - TOP) / ROW_H).floor().clamp(0.0, (n - 1) as f32) as usize;
    let line = |i: &usize| rows[*i].is_line();
    (at..n).find(line).into_iter().chain((0..at).rev().find(line)).min_by_key(|i| i.abs_diff(at))
}

/// How fast a drag held at `y` scrolls a timeline `h` tall (points a second; up is negative):
/// nothing away from the edges, growing to [`EDGE_SPEED`] at them and past them.
pub fn edge_speed(y: f32, h: f32) -> f32 {
    if h <= 2.0 * EDGE {
        return 0.0;
    }
    let t = if y < EDGE {
        -((EDGE - y) / EDGE).min(1.0)
    } else if y > h - EDGE {
        ((y - (h - EDGE)) / EDGE).min(1.0)
    } else {
        0.0
    };
    t * t.abs() * EDGE_SPEED
}

/// The icon of a kind of edit.
fn category_icon(c: Category) -> Icon {
    match c {
        Category::Draw => Icon::Pencil,
        Category::Param => Icon::Knob,
        Category::Mix => Icon::Speaker,
        Category::Structure => Icon::Bars,
        Category::Sound => Icon::Sine,
        Category::Record => Icon::Record,
        Category::Agent => Icon::Agent,
    }
}

/// How far to scroll at the most for `rows` rows in a timeline `h` tall.
pub fn max_scroll(rows: usize, h: f32) -> f32 {
    (TOP * 2.0 + rows as f32 * ROW_H - h).max(0.0)
}

/// `s` cut to `w` points (an ellipsis at its end), at a label's size.
fn fit(s: &str, w: f32) -> String {
    fit_at(s, w, CH)
}

/// [`fit`] for text `ch` points a character.
fn fit_at(s: &str, w: f32, ch: f32) -> String {
    let n = (w / ch).floor().max(1.0) as usize;
    if s.chars().count() <= n {
        return s.to_string();
    }
    let mut out: String = s.chars().take(n.saturating_sub(1)).collect();
    out.push('…');
    out
}

impl Rewind {
    fn on_version(&self, x: f32, w: f32) -> bool {
        x >= w - VERSION_W
    }

    /// Row `i`'s dot at `at`: its track's colour (several tracks: the first, the others as small
    /// dots beside it; a drum row's shorthand there instead), the accent for a change to the whole
    /// project, `ink` when neither is known. Quiet rows and forks are rings.
    fn draw_dot(&self, f: &mut Frame, i: usize, at: Point, ink: Color) {
        let r = &self.rows[i];
        let strength = if r.here {
            1.0
        } else if r.later || r.is_fork() || r.quiet {
            0.5
        } else {
            0.9
        };
        let inks: &[Color] = self.inks.get(i).map_or(&[], Vec::as_slice);
        let first = if r.general && !r.quiet { Some(theme::accent()) } else { inks.first().copied() };
        let color = first.map_or(ink, |c| fade(c, strength));
        let ring = r.is_fork() || r.quiet;
        let dot = Path::circle(at, if ring { 3.0 } else { 2.5 });
        if ring {
            f.fill(&dot, theme::background());
            f.stroke(&dot, Stroke::default().with_width(1.2).with_color(color));
        } else {
            f.fill(&dot, color);
        }
        if r.general || r.quiet {
            return;
        }
        if let Some(row) = &r.row {
            // Clear of the handle on the current row.
            let dx = if r.here { HANDLE_R + 3.0 } else { 6.0 };
            label(f, row, Point::new(at.x + dx, at.y), theme::CAPTION, color, Alignment::Left);
            return;
        }
        for (k, c) in inks.iter().skip(1).take(2).enumerate() {
            f.fill(&Path::circle(Point::new(at.x + 7.0 + k as f32 * 4.5, at.y), 1.6), fade(*c, strength));
        }
    }

    /// The line row below fork row `i` (the step it leaves from).
    fn branch_of(&self, i: usize) -> Option<usize> {
        (i + 1..self.rows.len()).find(|j| self.rows[*j].is_line())
    }

    /// Mixdown row `i`'s marker at `at` and its words: the name and detail left of the track,
    /// lit when hovered, dimmed when its file is gone.
    fn draw_artifact(&self, f: &mut Frame, i: usize, at: Point, hover: bool) {
        let r = &self.rows[i];
        let missing = matches!(r.kind, Kind::Artifact { missing: true });
        f.fill(&Path::circle(at, 8.0), theme::background());
        let glyph = if missing { theme::text_faint() } else { theme::accent() };
        icons::draw(f, Icon::Mixdown, at, 15.0, glyph);
        let ink = if missing {
            theme::text_faint()
        } else if hover {
            theme::text()
        } else {
            theme::text_dim()
        };
        let room = at.x - LABEL_DX - 4.0;
        // The detail whole (it is short), the name in what is left.
        let detail = format!("  {}", r.detail);
        let detail_w = (detail.chars().count() as f32 * CAPTION_CH).min(room * 0.6);
        let right = at.x - LABEL_DX;
        label(f, &fit_at(&detail, detail_w, CAPTION_CH), Point::new(right, at.y), theme::CAPTION, theme::text_faint(), Alignment::Right);
        label(f, &fit(&r.label, room - detail_w), Point::new(right - detail_w, at.y), theme::TEXT_SM, ink, Alignment::Right);
    }

    fn missing(&self, i: usize) -> bool {
        self.rows.get(i).is_some_and(|r| matches!(r.kind, Kind::Artifact { missing: true }))
    }
}

impl canvas::Program<RewindInput> for Rewind {
    type State = Pointer;

    fn update(&self, state: &mut Pointer, event: &Event, bounds: Rectangle, cursor: mouse::Cursor) -> Option<Action<RewindInput>> {
        let size = bounds.size();
        if state.size != size {
            state.size = size;
            return Some(Action::publish(RewindInput::Resized(size)));
        }
        let at = cursor.position_in(bounds);
        match event {
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)) => {
                let p = at?;
                let r = row_at(p.y, self.scroll, self.rows.len())?;
                if self.rows[r].is_artifact() {
                    // Shows its file; nothing to drag.
                    return (!self.missing(r)).then(|| Action::publish(RewindInput::Press(r)).and_capture());
                }
                if self.on_version(p.x, size.width) {
                    return Some(Action::publish(RewindInput::Version(r)).and_capture());
                }
                state.pressed = true;
                state.last = Some(r);
                Some(Action::publish(RewindInput::Press(r)).and_capture())
            }
            Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)) if state.pressed => {
                state.pressed = false;
                state.last = None;
                Some(Action::publish(RewindInput::Release).and_capture())
            }
            Event::Mouse(mouse::Event::CursorMoved { .. }) if state.pressed => {
                // Every move is told (the app scrolls while it is held near an edge).
                let p = cursor.position()?;
                let y = p.y - bounds.y;
                let r = line_row(&self.rows, y, self.scroll)?;
                state.hover = Some(r);
                state.last = Some(r);
                Some(Action::publish(RewindInput::Drag(y)).and_capture())
            }
            Event::Mouse(mouse::Event::CursorMoved { .. } | mouse::Event::CursorLeft) => {
                let hover = at.and_then(|p| row_at(p.y, self.scroll, self.rows.len()));
                (hover != state.hover).then(|| {
                    state.hover = hover;
                    Action::request_redraw()
                })
            }
            Event::Mouse(mouse::Event::WheelScrolled { delta }) => {
                at?;
                let dy = match *delta {
                    mouse::ScrollDelta::Lines { y, .. } => -y * ROW_H,
                    mouse::ScrollDelta::Pixels { y, .. } => -y,
                };
                Some(Action::publish(RewindInput::Wheel(dy)).and_capture())
            }
            _ => None,
        }
    }

    fn draw(&self, state: &Pointer, renderer: &Renderer, _theme: &Theme, bounds: Rectangle, _cursor: mouse::Cursor) -> Vec<Geometry> {
        let mut f = Frame::new(renderer, bounds.size());
        let (w, h) = (bounds.width, bounds.height);
        let x = self.track_x;
        let n = self.rows.len();
        if n == 0 {
            return vec![f.into_geometry()];
        }
        let here = self.rows.iter().position(|r| r.here);
        let handle_y = self.handle.or(here).map(|i| row_y(i, self.scroll));
        let last_y = row_y(n - 1, self.scroll);
        // The track: from the clock above down to the first step; past the handle it is the
        // line walked, above it what redo brings back.
        let split = handle_y.unwrap_or(0.0).clamp(0.0, h);
        let seg = |f: &mut Frame, y0: f32, y1: f32, c| {
            if y1 > y0 {
                f.stroke(&Path::line(Point::new(x, y0), Point::new(x, y1)), Stroke::default().with_width(1.5).with_color(c));
            }
        };
        seg(&mut f, 0.0, split.min(last_y), theme::line_strong());
        seg(&mut f, split, last_y.min(h), theme::text_faint());
        let first = ((self.scroll - TOP) / ROW_H).floor().max(0.0) as usize;
        let shown = (h / ROW_H).ceil() as usize + 2;
        for i in first..(first + shown).min(n) {
            let r = &self.rows[i];
            let y = row_y(i, self.scroll);
            let hover = state.hover == Some(i);
            if hover {
                let band = Rectangle { x: 0.0, y: y - ROW_H / 2.0 + 1.0, width: w, height: ROW_H - 2.0 };
                crate::ui::timeline::rounded(&mut f, band, 6.0, fade(theme::text(), 0.05));
            }
            let ink = if r.here {
                theme::text()
            } else if r.later || r.is_fork() || r.quiet {
                theme::text_faint()
            } else {
                theme::text_dim()
            };
            let mut dot_x = x;
            if r.is_artifact() {
                self.draw_artifact(&mut f, i, Point::new(x, y), hover);
            }
            if let Kind::Fork { .. } = r.kind {
                dot_x = x + FORK_DX;
                // The branch: from the step it leaves, up and out to its own track.
                let from = self.branch_of(i).map_or(y + ROW_H, |j| row_y(j, self.scroll));
                let mut b = canvas::path::Builder::new();
                b.move_to(Point::new(x, from));
                b.bezier_curve_to(Point::new(x, from - ROW_H * 0.6), Point::new(dot_x, y + ROW_H * 0.5), Point::new(dot_x, y + 3.0));
                f.stroke(&b.build(), Stroke::default().with_width(1.2).with_color(theme::line_strong()));
            }
            if !r.is_artifact() {
                self.draw_dot(&mut f, i, Point::new(dot_x, y), ink);
            }
            if let Some(c) = r.category {
                // Faint: a hint, under the label.
                icons::draw(&mut f, category_icon(c), Point::new(x - ICON_DX, y), 12.0, fade(theme::text_faint(), 0.7));
            }
            let text = match r.kind {
                Kind::Fork { steps } => {
                    let more = if r.folded > 0 { format!("  +{}", r.folded) } else { String::new() };
                    if steps > 1 { format!("{} · {steps} steps{more}", r.label) } else { format!("{}{more}", r.label) }
                }
                Kind::Line | Kind::Artifact { .. } => r.label.clone(),
            };
            let text = if text.is_empty() { "edit".to_string() } else { text };
            let room = x - LABEL_DX - 4.0;
            if !r.is_artifact() {
                label(&mut f, &fit(&text, room), Point::new(x - LABEL_DX, y), theme::TEXT_SM, ink, Alignment::Right);
            }
            let time = self.times.get(i).map_or("", String::as_str);
            let time_x = x + TIME_DX;
            label(
                &mut f,
                &fit_at(time, TIME_W, CAPTION_CH),
                Point::new(time_x, y),
                theme::CAPTION,
                if r.here { theme::text_dim() } else { theme::text_faint() },
                Alignment::Left,
            );
            if hover || r.here || r.is_artifact() {
                // The full date and time after it (a mixdown's always: it is a record).
                let used = time.chars().count() as f32 * CAPTION_CH + 8.0;
                let whole = crate::app::history::timeline::full(&r.time);
                label(
                    &mut f,
                    &fit_at(&whole, TIME_W - used, CAPTION_CH),
                    Point::new(time_x + used, y),
                    theme::CAPTION,
                    theme::text_faint(),
                    Alignment::Left,
                );
            }
            if (hover || r.here) && !r.is_artifact() {
                let c = if hover { theme::text_dim() } else { theme::text_faint() };
                icons::draw(&mut f, Icon::Version, Point::new(w - VERSION_W / 2.0, y), 14.0, c);
            }
        }
        // The handle: the clock, on the current step (or where the drag has it).
        if let Some(y) = handle_y.filter(|y| (-HANDLE_R..h + HANDLE_R).contains(y)) {
            let ring = Path::circle(Point::new(x, y), HANDLE_R);
            f.fill(&ring, theme::background());
            f.stroke(&ring, Stroke::default().with_width(1.5).with_color(if self.dragging { theme::text() } else { theme::text_dim() }));
            icons::draw(&mut f, Icon::Clock, Point::new(x, y), 16.0, theme::text());
        }
        vec![f.into_geometry()]
    }

    fn mouse_interaction(&self, state: &Pointer, bounds: Rectangle, cursor: mouse::Cursor) -> mouse::Interaction {
        if state.pressed {
            return mouse::Interaction::Grabbing;
        }
        let over = cursor.position_in(bounds).and_then(|p| row_at(p.y, self.scroll, self.rows.len()).map(|i| (p, i)));
        match over {
            Some((p, i)) => {
                if self.rows[i].is_artifact() {
                    if self.missing(i) { mouse::Interaction::default() } else { mouse::Interaction::Pointer }
                } else if self.on_version(p.x, bounds.width) {
                    mouse::Interaction::Pointer
                } else {
                    mouse::Interaction::Grab
                }
            }
            _ => mouse::Interaction::default(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{EDGE, EDGE_SPEED, edge_speed, fit, max_scroll, row_at, row_y};

    #[test]
    fn rows_and_positions_agree() {
        for i in [0, 1, 7, 300] {
            assert_eq!(row_at(row_y(i, 40.0), 40.0, 400), Some(i));
        }
        assert_eq!(row_at(row_y(5, 0.0), 0.0, 5), None, "past the last row");
        assert_eq!(max_scroll(3, 500.0), 0.0);
        assert!(max_scroll(300, 500.0) > 6000.0);
        assert_eq!(fit("draw shape", 200.0), "draw shape");
        assert!(fit("a very long label that will not fit", 60.0).ends_with('…'));
    }

    /// A drag held near an edge scrolls that way, faster nearer it; away from them, not at all.
    #[test]
    fn a_drag_near_an_edge_scrolls_faster_nearer_it() {
        let h = 600.0;
        assert_eq!(edge_speed(300.0, h), 0.0);
        assert_eq!(edge_speed(EDGE + 1.0, h), 0.0);
        let (near, nearer) = (edge_speed(h - EDGE / 2.0, h), edge_speed(h - 4.0, h));
        assert!(near > 0.0 && nearer > near, "down: {near} {nearer}");
        assert!(edge_speed(10.0, h) < edge_speed(30.0, h) && edge_speed(30.0, h) < 0.0, "up");
        assert_eq!(edge_speed(-200.0, h), -EDGE_SPEED, "past the edge: the most");
        assert_eq!(edge_speed(h + 200.0, h), EDGE_SPEED);
        assert_eq!(edge_speed(10.0, 80.0), 0.0, "too short to have edges");
    }
}
