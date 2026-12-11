//! The history timeline: a vertical track running down from the toolbar's clock, the project's
//! steps along it newest at the top, each step's label left of the track and its time right of
//! it. The clock becomes the slider's handle, on the current step; dragging it moves the project
//! to the step under it (the app loads it, see `app::rewind`). Steps after the current one (redo
//! brings them back) are dimmed above the handle. A fork (another line of steps leaving the
//! current one) is drawn as a branch offset to the right of the track, dimmed, with its newest
//! step's label and time; a press on it switches to that line. Every row has a small "make a
//! version" button at its right end, shown on the row under the pointer and on the current one.
//! Floats straight on the background, no panel. Rows outside the visible height are not drawn
//! (hundreds of steps stay cheap); the wheel scrolls.

use crate::app::history::timeline::{Kind, Row};
use crate::ui::icons::{self, Icon};
use crate::ui::piano_roll::label;
use crate::ui::theme::{self, fade};
use iced::widget::canvas::{self, Action, Event, Frame, Geometry, Path, Stroke};
use iced::widget::text::Alignment;
use iced::{Point, Rectangle, Renderer, Size, Theme, mouse};

/// A row's height.
pub const ROW_H: f32 = 24.0;
/// Room above the first row.
pub const TOP: f32 = 10.0;
/// From the track to the times (past a fork's offset).
const TIME_DX: f32 = 30.0;
/// A fork's offset right of the track.
const FORK_DX: f32 = 14.0;
/// The times' room, and the version button's.
const TIME_W: f32 = 78.0;
const VERSION_W: f32 = 24.0;
/// The timeline's room right of its track: the times and the version button.
pub const RIGHT_W: f32 = TIME_DX + TIME_W + VERSION_W;
/// A label's room is cut to what fits: roughly this per character at its size.
const CH: f32 = 6.4;
const HANDLE_R: f32 = 11.0;

/// What the pointer did over the timeline.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum RewindInput {
    /// A press on a row (not its version button).
    Press(usize),
    /// The press dragged over another row.
    Drag(usize),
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
    /// Each row's time as shown.
    pub times: Vec<String>,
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

/// How far to scroll at the most for `rows` rows in a timeline `h` tall.
pub fn max_scroll(rows: usize, h: f32) -> f32 {
    (TOP * 2.0 + rows as f32 * ROW_H - h).max(0.0)
}

/// `s` cut to `w` points (an ellipsis at its end).
fn fit(s: &str, w: f32) -> String {
    let n = (w / CH).floor().max(1.0) as usize;
    if s.chars().count() <= n {
        return s.to_string();
    }
    let mut out: String = s.chars().take(n.saturating_sub(1)).collect();
    out.push('…');
    out
}

impl Rewind {
    /// The row a drag over `y` lands on: the nearest step of the current line (forks are
    /// chosen with a press, never on the way).
    fn line_row(&self, y: f32) -> Option<usize> {
        let n = self.rows.len();
        if n == 0 {
            return None;
        }
        let at = ((y + self.scroll - TOP) / ROW_H).floor().clamp(0.0, (n - 1) as f32) as usize;
        let line = |i: &usize| !self.rows[*i].is_fork();
        (at..n).find(line).into_iter().chain((0..at).rev().find(line)).min_by_key(|i| i.abs_diff(at))
    }

    fn on_version(&self, x: f32, w: f32) -> bool {
        x >= w - VERSION_W
    }

    /// The line row below fork row `i` (the step it leaves from).
    fn branch_of(&self, i: usize) -> Option<usize> {
        (i + 1..self.rows.len()).find(|j| !self.rows[*j].is_fork())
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
                let p = cursor.position()?;
                let r = self.line_row(p.y - bounds.y)?;
                state.hover = Some(r);
                if state.last == Some(r) {
                    return Some(Action::capture());
                }
                state.last = Some(r);
                Some(Action::publish(RewindInput::Drag(r)).and_capture())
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
            if let Kind::Fork { .. } = r.kind {
                dot_x = x + FORK_DX;
                // The branch: from the step it leaves, up and out to its own track.
                let from = self.branch_of(i).map_or(y + ROW_H, |j| row_y(j, self.scroll));
                let mut b = canvas::path::Builder::new();
                b.move_to(Point::new(x, from));
                b.bezier_curve_to(Point::new(x, from - ROW_H * 0.6), Point::new(dot_x, y + ROW_H * 0.5), Point::new(dot_x, y + 3.0));
                f.stroke(&b.build(), Stroke::default().with_width(1.2).with_color(theme::line_strong()));
            }
            let dot = Path::circle(Point::new(dot_x, y), if r.is_fork() || r.quiet { 3.0 } else { 2.5 });
            if r.is_fork() || r.quiet {
                f.fill(&dot, theme::background());
                f.stroke(&dot, Stroke::default().with_width(1.2).with_color(ink));
            } else {
                f.fill(&dot, ink);
            }
            let text = match r.kind {
                Kind::Fork { steps } => {
                    let more = if r.folded > 0 { format!("  +{}", r.folded) } else { String::new() };
                    if steps > 1 { format!("{} · {steps} steps{more}", r.label) } else { format!("{}{more}", r.label) }
                }
                Kind::Line => r.label.clone(),
            };
            let text = if text.is_empty() { "edit".to_string() } else { text };
            let room = x - 18.0;
            label(&mut f, &fit(&text, room), Point::new(x - 14.0, y), theme::TEXT_SM, ink, Alignment::Right);
            let time = self.times.get(i).map_or("", String::as_str);
            label(
                &mut f,
                &fit(time, TIME_W),
                Point::new(x + TIME_DX, y),
                theme::CAPTION,
                if r.here { theme::text_dim() } else { theme::text_faint() },
                Alignment::Left,
            );
            if hover || r.here {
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
        match cursor.position_in(bounds) {
            Some(p) if row_at(p.y, self.scroll, self.rows.len()).is_some() => {
                if self.on_version(p.x, bounds.width) {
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
    use super::{fit, max_scroll, row_at, row_y};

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
}
