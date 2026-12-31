//! The chevron of what folds: a section, a lane, a list, a chooser's popover. It points where a
//! press on it goes: down while closed (what it opens comes out under it), up while open (it
//! folds back). As that changes, whatever changed it, the chevron turns in place.
//!
//! What opens to a side (a side panel) and what steps to the next or the last keep their own
//! chevrons (`ui::icons`).

use iced::widget::canvas::{self, Action, Event, Frame, Geometry, LineCap, LineJoin, Path, Stroke};
use iced::{Color, Element, Point, Radians, Rectangle, Renderer, Theme, Vector, mouse, window};
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::time::{Duration, Instant};

/// How long a turn takes.
const TURN: Duration = Duration::from_millis(160);
/// From its middle to an end across, and half its height, of its box's size: small and open, so
/// that at 9 points its arms do not run into each other (`ui::icons`' stroke, widened at small
/// sizes, fills it in).
const ACROSS: f32 = 0.28;
const DOWN: f32 = 0.14;
/// The stroke's width (points).
const WEIGHT: f32 = 1.25;

thread_local! {
    /// How each named chevron was last seen. Opening may rebuild what the chevron is in, and its
    /// state in the widget tree goes with it: a new one that finds itself changed turns too.
    static SEEN: RefCell<HashMap<u64, bool>> = RefCell::new(HashMap::new());
    static STILL: Cell<bool> = const { Cell::new(false) };
}

/// Chevrons drawn at rest at once, without the turn: for pictures of the window.
pub fn still(on: bool) {
    STILL.set(on);
}

/// The chevron of what `key` names (among all that folds), `open` or closed, `size` points square.
pub fn fold<'a, M: 'a>(key: impl Hash, open: bool, size: f32, color: Color) -> Element<'a, M> {
    let mut h = DefaultHasher::new();
    key.hash(&mut h);
    view(Some(h.finish()), open, size, color)
}

/// One known by its place alone: a chooser's, which stays where it is as its popover opens.
pub fn placed<'a, M: 'a>(open: bool, size: f32, color: Color) -> Element<'a, M> {
    view(None, open, size, color)
}

fn view<'a, M: 'a>(key: Option<u64>, open: bool, size: f32, color: Color) -> Element<'a, M> {
    canvas::Canvas::new(Chevron { key, open, color }).width(size).height(size).into()
}

struct Chevron {
    key: Option<u64>,
    open: bool,
    color: Color,
}

/// How far a chevron at rest is turned: 0 points down, 1 up.
fn rest(open: bool) -> f32 {
    if open { 1.0 } else { 0.0 }
}

/// What was shown at the last redraw.
struct Shown {
    key: Option<u64>,
    open: bool,
    at: f32,
    /// The turn under way: from where, since when.
    turn: Option<(f32, Instant)>,
}

impl Chevron {
    /// The redraw at `now`; whether another is wanted (it is still turning).
    fn step(&self, state: &mut Option<Shown>, now: Instant) -> bool {
        let last = self.key.and_then(|k| SEEN.with_borrow_mut(|seen| seen.insert(k, self.open)));
        let shown = match state {
            Some(s) if s.key == self.key => s,
            // New here: as it is, or, last seen the other way, turning from there.
            _ => {
                let open = last.unwrap_or(self.open);
                state.insert(Shown { key: self.key, open, at: rest(open), turn: None })
            }
        };
        if shown.open != self.open {
            shown.open = self.open;
            shown.turn = Some((shown.at, now));
        }
        let Some((from, since)) = shown.turn else { return false };
        let t = if STILL.get() { 1.0 } else { (now.saturating_duration_since(since).as_secs_f32() / TURN.as_secs_f32()).min(1.0) };
        shown.at = from + (rest(self.open) - from) * (1.0 - (1.0 - t).powi(3));
        if t >= 1.0 {
            shown.turn = None;
        }
        shown.turn.is_some()
    }
}

impl<M> canvas::Program<M> for Chevron {
    type State = Option<Shown>;

    fn update(&self, state: &mut Self::State, event: &Event, _bounds: Rectangle, _cursor: mouse::Cursor) -> Option<Action<M>> {
        let Event::Window(window::Event::RedrawRequested(now)) = event else { return None };
        self.step(state, *now).then(Action::request_redraw)
    }

    fn draw(&self, state: &Self::State, renderer: &Renderer, _theme: &Theme, bounds: Rectangle, _cursor: mouse::Cursor) -> Vec<Geometry> {
        let at = state.as_ref().filter(|s| s.key == self.key).map_or(rest(self.open), |s| s.at);
        let size = bounds.width.min(bounds.height);
        let mut f = Frame::new(renderer, bounds.size());
        f.translate(Vector::new(bounds.width / 2.0, bounds.height / 2.0));
        f.rotate(Radians(at * std::f32::consts::PI));
        let (x, y) = (ACROSS * size, DOWN * size);
        let path = Path::new(|b| {
            b.move_to(Point::new(-x, -y));
            b.line_to(Point::new(0.0, y));
            b.line_to(Point::new(x, -y));
        });
        let stroke = Stroke { line_cap: LineCap::Round, line_join: LineJoin::Round, ..Stroke::default() };
        f.stroke(&path, stroke.with_width(WEIGHT).with_color(self.color));
        vec![f.into_geometry()]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn chevron(key: Option<u64>, open: bool) -> Chevron {
        Chevron { key, open, color: Color::BLACK }
    }

    fn at(s: &Option<Shown>) -> f32 {
        s.as_ref().unwrap().at
    }

    #[test]
    fn it_turns_as_it_opens_back_from_where_it_is_and_rests() {
        let t0 = Instant::now();
        let mut s = None;
        assert!(!chevron(None, false).step(&mut s, t0) && at(&s) == rest(false), "at rest as it comes");
        assert!(chevron(None, true).step(&mut s, t0), "opened: turning");
        assert!(chevron(None, true).step(&mut s, t0 + TURN / 4));
        let mid = at(&s);
        assert!(mid > rest(false) && mid < rest(true));
        // Closed on the way: back from there, no jump.
        assert!(chevron(None, false).step(&mut s, t0 + TURN / 4));
        assert_eq!(at(&s), mid);
        assert!(!chevron(None, false).step(&mut s, t0 + TURN * 2) && at(&s) == rest(false), "at rest, no more redraws");
    }

    #[test]
    fn rebuilt_as_it_opens_it_still_turns_and_anothers_place_turns_nothing() {
        let (t0, a, b) = (Instant::now(), Some(u64::MAX), Some(u64::MAX - 1));
        let mut s = None;
        chevron(a, false).step(&mut s, t0);
        // Its state gone with what it was in.
        let mut new = None;
        assert!(chevron(a, true).step(&mut new, t0) && at(&new) == rest(false));
        // Another, open, in the first one's place.
        assert!(!chevron(b, true).step(&mut s, t0) && at(&s) == rest(true));
    }
}
