//! The loop of a mixdown's page and of its arrangement view.
//!
//! Both play through the toolbar's own play button, and its loop switch and "to the start" are
//! theirs while they show. A drag in the view's ruler sets a loop area, as a drag in the
//! timeline header does in the project (see `loop_region`): its ends resize it, its middle
//! moves it, a double-click on it clears it, and a click sets the playhead when it is let go.
//! With an area, playback goes round it (the switch on) or ends at its end (off); without one
//! it goes round all of it or plays to the end. Begun at or past an area's end, playback
//! starts at the area's start.
//!
//! The switch is off until an area is dragged, so a mixdown plays to its end as it always
//! did. Neither is kept: they are the view's while it is open, and no export looks at them.

use crate::model::notes::DRAG_THRESHOLD;
use crate::model::region::{self, Grab};
use soundcraft_playback::session_rec::Lap;
use std::time::{Duration, Instant};

const DOUBLE_CLICK: Duration = Duration::from_millis(350);

/// A view's loop: its switch and its area (frames of what the view plays).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Loop {
    pub on: bool,
    pub area: Option<(u64, u64)>,
}

impl Loop {
    /// The area within `total` frames.
    pub fn shown(self, total: u64) -> Option<(u64, u64)> {
        self.area.map(|(a, b)| (a, b.min(total))).filter(|(a, b)| a < b)
    }

    /// What playback over `total` frames goes round or ends after (none: all of it, once).
    pub fn lap(self, total: u64) -> Option<Lap> {
        match self.shown(total) {
            Some((from, to)) => Some(Lap { from, to, round: self.on }),
            None => self.on.then_some(Lap { from: 0, to: total, round: true }).filter(|l| l.to > 0),
        }
    }

    /// Where play begins with the playhead at `at`: there, unless what plays ends before it.
    pub fn begin(self, at: u64, total: u64) -> u64 {
        match self.shown(total) {
            Some((from, to)) if at >= to => from,
            _ if at >= total => 0,
            _ => at,
        }
    }

    /// Where "to the start" goes: the area's start, else the start.
    pub fn start(self, total: u64) -> u64 {
        self.shown(total).map_or(0, |r| r.0)
    }

    /// The area set (none: cleared). A first area switches the loop on, a cleared one off.
    pub fn set(&mut self, area: Option<(u64, u64)>) {
        if self.area.is_none() != area.is_none() {
            self.on = area.is_some();
        }
        self.area = area;
    }

    /// The area and the playhead on a timeline `k` times as long.
    pub fn scaled(self, k: f64) -> Loop {
        let to = |x: u64| (x as f64 * k).round() as u64;
        Loop { area: self.area.map(|(a, b)| (to(a), to(b))).filter(|(a, b)| a < b), ..self }
    }
}

/// What a press in a ruler came to.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Ruled {
    /// The area as the drag has it now.
    Area(Option<(u64, u64)>),
    /// The drag was let go: its area is kept and played.
    Kept,
    /// A click, at this x: the playhead goes there.
    Click(f32),
}

/// A ruler's pointer state: the press held, and the click before it (for a double-click).
#[derive(Default)]
pub struct Ruler {
    press: Option<Press>,
    clicked: Option<(Instant, f32)>,
}

#[derive(Clone, Copy)]
struct Press {
    grab: Grab,
    from: f32,
    moved: bool,
    was: Option<(u64, u64)>,
}

impl Ruler {
    pub fn held(&self) -> bool {
        self.press.is_some()
    }

    /// A press at `x`; `area`: the loop area and where its ends are drawn. A double-click on
    /// the area clears it.
    pub fn press(&mut self, x: f32, area: Option<((u64, u64), (f32, f32))>) -> Option<Ruled> {
        self.press_at(x, area, Instant::now())
    }

    fn press_at(&mut self, x: f32, area: Option<((u64, u64), (f32, f32))>, now: Instant) -> Option<Ruled> {
        let on = area.map(|a| a.1);
        let double = self.clicked.take().is_some_and(|(t, at)| now.saturating_duration_since(t) <= DOUBLE_CLICK && (at - x).abs() <= 6.0);
        let over = on.is_some_and(|(a, b)| x >= a - region::HANDLE_HIT && x <= b + region::HANDLE_HIT);
        if double && over {
            self.press = None;
            return Some(Ruled::Area(None));
        }
        self.clicked = Some((now, x));
        // (The whole ruler takes an area by its middle: it has no upper half for the playhead.)
        self.press = Some(Press { grab: region::grab(x, true, on, None, 0.0), from: x, moved: false, was: area.map(|a| a.0) });
        None
    }

    /// The pointer at `x` with the ruler held: the area it makes, of `total` frames, `least`
    /// long at least. `frame`: the frame at an x; `snap`: a frame put on the grid.
    pub fn drag(&mut self, x: f32, total: u64, least: u64, frame: impl Fn(f32) -> f64, snap: impl Fn(f64) -> i64) -> Option<Ruled> {
        let p = self.press.as_mut()?;
        p.moved |= (x - p.from).abs() >= DRAG_THRESHOLD;
        if !p.moved {
            return None;
        }
        let p = *p;
        self.clicked = None;
        let total = i64::try_from(total).unwrap_or(i64::MAX);
        let was = p.was.map(|(a, b)| (i64::try_from(a).unwrap_or(total), i64::try_from(b).unwrap_or(total)));
        let least = i64::try_from(least).unwrap_or(1);
        let area = region::dragged(p.grab, was, (frame(p.from), frame(x)), total, least, snap);
        Some(Ruled::Area(area.map(|(a, b)| (a.max(0).unsigned_abs(), b.max(0).unsigned_abs()))))
    }

    /// The ruler let go.
    pub fn release(&mut self) -> Option<Ruled> {
        let p = self.press.take()?;
        Some(if p.moved { Ruled::Kept } else { Ruled::Click(p.from) })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_area_is_gone_round_or_ended_at_and_playback_begins_inside_what_plays() {
        let none = Loop::default();
        assert_eq!((none.lap(1000), none.begin(400, 1000), none.begin(1000, 1000), none.start(1000)), (None, 400, 0, 0));
        // The switch alone: all of it, round.
        assert_eq!(Loop { on: true, area: None }.lap(1000), Some(Lap { from: 0, to: 1000, round: true }));
        // A first area switches the loop on; the switch off, playback ends at its end.
        let mut l = none;
        l.set(Some((200, 600)));
        assert_eq!((l.on, l.lap(1000)), (true, Some(Lap { from: 200, to: 600, round: true })));
        l.on = false;
        assert_eq!(l.lap(1000), Some(Lap { from: 200, to: 600, round: false }));
        // Before it, playback goes into it; at or past its end, it begins at its start.
        assert_eq!([100, 300, 600, 900].map(|at| l.begin(at, 1000)), [100, 300, 200, 200]);
        assert_eq!(l.start(1000), 200);
        // Another area keeps the switch as it is; none switches it off.
        l.set(Some((300, 500)));
        assert!(!l.on);
        l.on = true;
        l.set(None);
        assert_eq!(l, none);
        // An area past the end is none; one over it ends with it.
        assert_eq!(
            (Loop { on: true, area: Some((1200, 1500)) }.shown(1000), Loop { on: true, area: Some((800, 1500)) }.shown(1000)),
            (None, Some((800, 1000)))
        );
        assert_eq!(Loop { on: true, area: Some((200, 600)) }.scaled(0.5).area, Some((100, 300)));
    }

    #[test]
    fn a_drag_in_a_ruler_makes_resizes_and_moves_an_area_and_a_click_is_a_click() {
        // A ruler 1000 wide over 1000 frames, a grid of 100.
        let frame = |x: f32| f64::from(x);
        let grid = |f: f64| (f / 100.0).round() as i64 * 100;
        let mut r = Ruler::default();
        // A click: nothing until it is let go.
        assert_eq!(r.press(420.0, None), None);
        assert_eq!(r.drag(421.0, 1000, 100, frame, grid), None);
        assert_eq!(r.release(), Some(Ruled::Click(420.0)));
        // A drag makes an area on the grid, backwards too.
        assert_eq!(r.press(620.0, None), None);
        assert_eq!(r.drag(180.0, 1000, 100, frame, grid), Some(Ruled::Area(Some((200, 600)))));
        assert_eq!((r.release(), r.held()), (Some(Ruled::Kept), false));
        let area = Some(((200, 600), (200.0, 600.0)));
        // Its end resizes it, its middle moves it.
        r.press(598.0, area);
        assert_eq!(r.drag(810.0, 1000, 100, frame, grid), Some(Ruled::Area(Some((200, 800)))));
        r.release();
        r.press(400.0, area);
        assert_eq!(r.drag(700.0, 1000, 100, frame, grid), Some(Ruled::Area(Some((500, 900)))));
        r.release();
        // A double-click on it clears it; one beside it does not.
        let t = Instant::now();
        r.press_at(400.0, area, t);
        r.release();
        assert_eq!(r.press_at(401.0, area, t + Duration::from_millis(100)), Some(Ruled::Area(None)));
        r.press_at(900.0, area, t);
        r.release();
        assert_eq!(r.press_at(900.0, area, t + Duration::from_millis(100)), None);
    }
}
