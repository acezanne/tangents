//! The room panel's place and size, its form (condensed to the header card, or expanded with
//! the sections under it), the section switch's rest and slide, the source drawer open.
//!
//! - **Default**: top right, under the corner's buttons ([`SIDE`] from the right edge), a
//!   column [`COL_W`] wide. Condensed it is as high as its card; expanded it runs down to
//!   [`MARGIN`] above the window's bottom, over the roll.
//! - **Moved** by its top bar: kept whole inside the window and clear of the corner's buttons
//!   (its top never above [`floor`]); a double-click puts it back (place and size). Its place
//!   is kept from the window's nearer side edge (and from the top), so a window made smaller
//!   keeps it by that edge, then clamps it in.
//! - **Resized** (expanded only) by its left edge, its bottom edge and the corner between them:
//!   a column [`COL_MIN`] … [`COL_MAX`] wide, at least [`MIN_H`] high (less where the window
//!   has not that much), at most down to the window's bottom; let go there, it stays "down to
//!   the bottom" as the window changes.
//! - **Two columns** (the switch's middle): only where the window keeps [`CLEAR`] beside them
//!   (so not at 960 wide); the columns narrow to fit before that.
//!
//! All of it is kept in the app's prefs (`RoomPanelPrefs`), never per project.

use crate::model::project::{RoomPanelAt, RoomPanelPrefs};
use crate::ui::crossfader::{self, FaderInput, Rest};
use crate::ui::edge_handle::HandleInput;
use crate::ui::theme;
use iced::{Rectangle, Vector};
use std::time::{Duration, Instant};

/// A column's width at first, and its bounds.
pub const COL_W: f32 = 300.0;
pub const COL_MIN: f32 = 300.0;
pub const COL_MAX: f32 = 440.0;
/// The panel's chrome across a column: the left grip's strip and the padding.
pub const CHROME: f32 = 28.0;
/// Between two columns.
pub const GAP: f32 = 20.0;
/// From the window's right edge at first.
pub const SIDE: f32 = 16.0;
/// Kept clear above the window's bottom; and from its sides.
pub const MARGIN: f32 = 12.0;
pub const EDGE: f32 = 8.0;
/// The room two columns leave the room beside them, at least.
pub const CLEAR: f32 = 320.0;
/// The least expanded height (the header, the switch and 160 points of a section).
pub const MIN_H: f32 = 440.0;
/// The condensed card's height until it is measured.
pub const CARD_H: f32 = 236.0;
/// The switch's slide.
pub const SLIDE: Duration = Duration::from_millis(220);

/// The top the panel never goes above: under the corner's buttons.
pub fn floor() -> f32 {
    theme::TOOLBAR_TOP + theme::TOOLBAR_H
}

/// Whether two columns fit a window `win_w` wide.
pub fn two_fit(win_w: f32) -> bool {
    win_w - width(COL_MIN, true) - SIDE >= CLEAR
}

/// The panel's width for columns `col` wide.
pub fn width(col: f32, two: bool) -> f32 {
    if two { 2.0 * col + GAP + CHROME } else { col + CHROME }
}

/// A source of what plays the piano: each has a cell in the header and a drawer under it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Source {
    MidiIn,
    File,
    Code,
    Captures,
}

impl Source {
    pub const ALL: [Source; 4] = [Source::MidiIn, Source::File, Source::Code, Source::Captures];

    /// Its name in the prefs.
    pub fn id(self) -> &'static str {
        match self {
            Source::MidiIn => "midi",
            Source::File => "file",
            Source::Code => "code",
            Source::Captures => "captures",
        }
    }

    pub fn from_id(id: &str) -> Option<Source> {
        Source::ALL.into_iter().find(|s| s.id() == id)
    }

    /// Its cell's word.
    pub fn label(self) -> &'static str {
        match self {
            Source::MidiIn => "midi in",
            Source::File => "file",
            Source::Code => "code",
            Source::Captures => "captures",
        }
    }
}

/// An edge (or the corner) the panel is resized by.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Edge {
    Left,
    Bottom,
    Corner,
}

/// What the panel's own chrome does.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum PanelMsg {
    /// The chevron: expanded or condensed.
    Expand,
    /// The instrument's name: expanded, on sound.
    Name,
    /// A source's cell: its drawer opened, or closed when it is the one open.
    Drawer(Source),
    /// The section switch.
    Fader(FaderInput),
    /// The top bar: moved (a double-click: back to the default place and size).
    Move(HandleInput),
    /// An edge: resized.
    Resize(Edge, HandleInput),
}

/// The window's size.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Win {
    pub w: f32,
    pub h: f32,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Panel {
    pub expanded: bool,
    /// The switch's rest as chosen (the middle shows as the left while two columns do not fit).
    pub rest: Rest,
    pub drawer: Option<Source>,
    pub at: Option<RoomPanelAt>,
    /// A column's width.
    pub col_w: f32,
    /// The expanded height (`None`: down to the window's bottom).
    pub h: Option<f32>,
    /// The switch's cap as shown (0 … 1) and its slide: from where, since when (set at its
    /// first step).
    pub shown: f32,
    slide: Option<(f32, Option<Instant>)>,
    /// A drag or a resize under way: the panel's rectangle at its press.
    gesture: Option<Rectangle>,
}

impl Default for Panel {
    fn default() -> Panel {
        Panel { expanded: false, rest: Rest::Left, drawer: None, at: None, col_w: COL_W, h: None, shown: 0.0, slide: None, gesture: None }
    }
}

impl Panel {
    /// As kept (anything unreadable: its default).
    pub fn from_prefs(p: Option<&RoomPanelPrefs>) -> Panel {
        let Some(p) = p else { return Panel::default() };
        let rest = match p.section.as_deref() {
            Some("both") => Rest::Middle,
            Some("look") => Rest::Right,
            _ => Rest::Left,
        };
        let finite = |v: f32| v.is_finite();
        Panel {
            expanded: p.expanded,
            rest,
            drawer: p.drawer.as_deref().and_then(Source::from_id),
            at: p.at.filter(|a| finite(a.dx) && finite(a.y)),
            col_w: p.w.filter(|w| finite(*w)).map_or(COL_W, |w| w.clamp(COL_MIN, COL_MAX)),
            h: p.h.filter(|h| finite(*h) && *h > 0.0),
            shown: rest.at(),
            ..Panel::default()
        }
    }

    /// What the prefs keep (`None`: all at its default).
    pub fn prefs(&self) -> Option<RoomPanelPrefs> {
        let p = RoomPanelPrefs {
            expanded: self.expanded,
            section: match self.rest {
                Rest::Left => None,
                Rest::Middle => Some("both".into()),
                Rest::Right => Some("look".into()),
            },
            drawer: self.drawer.map(|d| d.id().to_string()),
            at: self.at,
            w: (self.col_w != COL_W).then_some(self.col_w),
            h: self.h,
        };
        (p != RoomPanelPrefs::default()).then_some(p)
    }

    /// The rest shown in `win`: the middle only where two columns fit.
    pub fn rest_shown(&self, win: Win) -> Rest {
        if self.rest == Rest::Middle && !two_fit(win.w) { Rest::Left } else { self.rest }
    }

    /// Two columns show.
    pub fn two(&self, win: Win) -> bool {
        self.expanded && self.rest_shown(win) == Rest::Middle
    }

    /// A column's width as shown in `win`.
    pub fn col(&self, win: Win) -> f32 {
        let col = self.col_w.clamp(COL_MIN, COL_MAX);
        let room = if self.two(win) { (win.w - SIDE - CLEAR - CHROME - GAP) / 2.0 } else { win.w - 2.0 * EDGE - CHROME };
        col.min(room).max(COL_MIN.min(room)).max(160.0)
    }

    /// The panel in `win`, `card_h` the condensed panel's measured height (0: not yet).
    pub fn rect(&self, win: Win, card_h: f32) -> Rectangle {
        let w = width(self.col(win), self.two(win)).min(win.w - 2.0 * EDGE).max(1.0);
        let top = floor();
        let room = (win.h - MARGIN - top).max(1.0);
        let at_y = self.at.map_or(top, |a| a.y);
        let (y, h) = if self.expanded {
            match self.h {
                // Down to the bottom: from where it stands (the least height kept).
                None => {
                    let y = at_y.clamp(top, (win.h - MARGIN - MIN_H.min(room)).max(top));
                    (y, win.h - MARGIN - y)
                }
                Some(h) => {
                    let h = h.clamp(MIN_H.min(room), room);
                    (at_y.clamp(top, (win.h - MARGIN - h).max(top)), h)
                }
            }
        } else {
            let h = (if card_h > 0.0 { card_h } else { CARD_H }).min(room);
            (at_y.clamp(top, (win.h - MARGIN - h).max(top)), h)
        };
        let x = match self.at {
            None => win.w - SIDE - w,
            Some(a) if a.right => win.w - a.dx - w,
            Some(a) => a.dx,
        };
        let x = x.clamp(EDGE, (win.w - EDGE - w).max(EDGE));
        Rectangle { x, y, width: w, height: h }
    }

    /// Keeps `r`'s place, from the window's nearer side edge.
    fn keep_at(&mut self, r: Rectangle, win: Win) {
        let right = r.x + r.width / 2.0 > win.w / 2.0;
        let dx = if right { win.w - r.x - r.width } else { r.x };
        self.at = Some(RoomPanelAt { right, dx, y: r.y });
    }

    /// Opens or closes `s`'s drawer (one open at a time).
    pub fn toggle_drawer(&mut self, s: Source) {
        self.drawer = if self.drawer == Some(s) { None } else { Some(s) };
    }

    /// The switch to `to`: a click (`from` None) lands the cap there at once; a drag let go at
    /// `from` slides it on into its rest.
    pub fn switch(&mut self, to: Rest, from: Option<f32>, win: Win) {
        let to = if to == Rest::Middle && !two_fit(win.w) { Rest::nearest(from.unwrap_or(self.shown), false) } else { to };
        let from = from.unwrap_or(to.at());
        self.rest = to;
        self.shown = from;
        self.slide = ((from - to.at()).abs() > 1e-4).then_some((from, None));
        if self.slide.is_none() {
            self.shown = to.at();
        }
    }

    /// Moves the switch's cap on at `now`.
    pub fn step(&mut self, now: Instant, win: Win) {
        let target = self.rest_shown(win).at();
        let Some((from, since)) = &mut self.slide else {
            self.shown = target;
            return;
        };
        let (from, since) = (*from, *since.get_or_insert(now));
        let t = now.saturating_duration_since(since).as_secs_f32() / SLIDE.as_secs_f32();
        self.shown = from + (target - from) * crossfader::ease(t);
        if t >= 1.0 {
            (self.shown, self.slide) = (target, None);
        }
    }

    /// Its top bar or an edge held (a drag under way).
    pub fn held(&self) -> bool {
        self.gesture.is_some()
    }

    /// Whether the switch is sliding.
    #[cfg(test)]
    pub fn sliding(&self) -> bool {
        self.slide.is_some()
    }

    /// A gesture of the top bar or an edge; `r` the panel now. True: let go (to be kept).
    pub fn gesture(&mut self, edge: Option<Edge>, i: HandleInput, r: Rectangle, win: Win) -> bool {
        match i {
            HandleInput::Press => {
                self.gesture = Some(r);
                false
            }
            HandleInput::Drag(v) => {
                if let Some(start) = self.gesture {
                    match edge {
                        None => self.moved(start, v, win),
                        Some(e) => self.resized(e, start, v, win),
                    }
                }
                false
            }
            HandleInput::Release => self.gesture.take().is_some(),
            HandleInput::Reset => {
                self.gesture = None;
                if edge.is_none() {
                    (self.at, self.col_w, self.h) = (None, COL_W, None);
                }
                true
            }
        }
    }

    fn moved(&mut self, start: Rectangle, v: Vector, win: Win) {
        // Moved, it keeps the height it has.
        if self.expanded && self.h.is_none() {
            self.h = Some(start.height);
        }
        let mut r = Rectangle { x: start.x + v.x, y: start.y + v.y, ..start };
        r.x = r.x.clamp(EDGE, (win.w - EDGE - r.width).max(EDGE));
        r.y = r.y.clamp(floor(), (win.h - MARGIN - r.height).max(floor()));
        self.keep_at(r, win);
    }

    fn resized(&mut self, e: Edge, start: Rectangle, v: Vector, win: Win) {
        if !self.expanded {
            return;
        }
        let mut r = start;
        if matches!(e, Edge::Left | Edge::Corner) {
            let cols = if self.two(win) { 2.0 } else { 1.0 };
            let extra = if self.two(win) { GAP + CHROME } else { CHROME };
            let right = start.x + start.width;
            let col = ((start.width - v.x - extra) / cols).clamp(COL_MIN, COL_MAX);
            let w = col * cols + extra;
            let w = w.min(right - EDGE);
            self.col_w = col.min(((w - extra) / cols).max(COL_MIN));
            r.x = right - w;
            r.width = w;
        }
        if matches!(e, Edge::Bottom | Edge::Corner) {
            let bottom = win.h - MARGIN;
            let h = (start.height + v.y).clamp(MIN_H.min(bottom - start.y), (bottom - start.y).max(1.0));
            // Let down to the bottom, it stays there.
            self.h = if start.y + h >= bottom - 1.0 { None } else { Some(h) };
        }
        self.keep_at(r, win);
    }
}

#[cfg(test)]
mod tests {
    use super::{CLEAR, COL_MAX, COL_MIN, Edge, MARGIN, MIN_H, Panel, SIDE, Source, Win, floor, two_fit, width};
    use crate::ui::crossfader::Rest;
    use crate::ui::edge_handle::HandleInput::{Drag, Press, Release, Reset};
    use iced::{Rectangle, Vector};
    use std::time::{Duration, Instant};

    const BIG: Win = Win { w: 1440.0, h: 900.0 };
    const SMALL: Win = Win { w: 960.0, h: 640.0 };

    fn inside(r: Rectangle, win: Win) -> bool {
        r.x >= 0.0 && r.y >= floor() - 0.01 && r.x + r.width <= win.w + 0.01 && r.y + r.height <= win.h - MARGIN + 0.01
    }

    #[test]
    fn the_default_place_is_top_right_and_expanded_runs_down_to_the_bottom() {
        let mut p = Panel::default();
        let r = p.rect(BIG, 0.0);
        assert_eq!((r.x + r.width, r.y), (BIG.w - SIDE, floor()));
        assert!(r.height <= BIG.w, "condensed: not taller than its width");
        p.expanded = true;
        let r = p.rect(BIG, 0.0);
        assert_eq!(r.y + r.height, BIG.h - MARGIN);
        assert!(inside(p.rect(SMALL, 0.0), SMALL));
    }

    #[test]
    fn two_columns_only_where_they_leave_the_room_beside_them() {
        assert!(!two_fit(960.0) && two_fit(1440.0));
        assert!(1440.0 - width(COL_MIN, true) - SIDE >= CLEAR);
        let mut p = Panel { expanded: true, ..Panel::default() };
        p.switch(Rest::Middle, None, BIG);
        assert_eq!(p.rest, Rest::Middle);
        assert!(p.two(BIG) && !p.two(SMALL), "kept, shown as sound where it does not fit");
        assert_eq!(p.rest_shown(SMALL), Rest::Left);
        // Asked for at 960: it goes to the nearer end instead.
        let mut q = Panel { expanded: true, ..Panel::default() };
        q.switch(Rest::Middle, Some(0.6), SMALL);
        assert_eq!(q.rest, Rest::Right);
        // Two columns wide still inside the window, the columns narrowed to fit.
        p.col_w = COL_MAX;
        let r = p.rect(BIG, 0.0);
        assert!(inside(r, BIG) && BIG.w - r.width - SIDE >= CLEAR - 0.5, "{r:?}");
    }

    #[test]
    fn a_click_lands_at_once_and_a_drag_let_go_slides_eased_into_its_rest() {
        let mut p = Panel { expanded: true, ..Panel::default() };
        let t0 = Instant::now();
        p.switch(Rest::Right, None, BIG);
        assert_eq!((p.shown, p.sliding()), (1.0, false), "a click: there at once, no frames");
        p.switch(Rest::Left, Some(0.8), BIG);
        assert!(p.sliding());
        p.step(t0, BIG);
        assert_eq!(p.shown, 0.8, "from where it was let go");
        p.step(t0 + Duration::from_millis(60), BIG);
        assert!(p.shown > 0.0 && p.shown < 0.8, "{}", p.shown);
        p.step(t0 + Duration::from_millis(400), BIG);
        assert_eq!((p.shown, p.sliding()), (0.0, false));
        // Let go of a drag: from there.
        p.switch(Rest::Middle, Some(0.4), BIG);
        p.step(t0, BIG);
        assert_eq!(p.shown, 0.4);
        p.step(t0 + Duration::from_secs(1), BIG);
        assert_eq!(p.shown, 0.5);
    }

    #[test]
    fn dragged_it_stays_inside_the_window_and_a_double_click_puts_it_back() {
        for win in [BIG, SMALL] {
            for expanded in [false, true] {
                let mut p = Panel { expanded, ..Panel::default() };
                let r = p.rect(win, 0.0);
                for v in [Vector::new(-5000.0, -5000.0), Vector::new(5000.0, 5000.0), Vector::new(-300.0, 40.0)] {
                    p.gesture(None, Press, r, win);
                    p.gesture(None, Drag(v), r, win);
                    assert!(p.gesture(None, Release, r, win), "let go: kept");
                    assert!(inside(p.rect(win, 0.0), win), "{win:?} {expanded} {v:?}: {:?}", p.rect(win, 0.0));
                }
                assert!(p.gesture(None, Reset, r, win));
                assert_eq!(p.rect(win, 0.0), Panel { expanded, ..Panel::default() }.rect(win, 0.0), "back");
            }
        }
    }

    #[test]
    fn resized_within_its_bounds_and_let_down_to_the_bottom_it_stays_there() {
        let mut p = Panel { expanded: true, ..Panel::default() };
        let r = p.rect(BIG, 0.0);
        p.gesture(Some(Edge::Left), Press, r, BIG);
        p.gesture(Some(Edge::Left), Drag(Vector::new(-1000.0, 0.0)), r, BIG);
        assert_eq!(p.col_w, COL_MAX);
        p.gesture(Some(Edge::Left), Drag(Vector::new(1000.0, 0.0)), r, BIG);
        assert_eq!(p.col_w, COL_MIN);
        p.gesture(Some(Edge::Left), Drag(Vector::new(-60.0, 0.0)), r, BIG);
        let after = p.rect(BIG, 0.0);
        assert!((after.x + after.width - (r.x + r.width)).abs() < 0.5, "its right edge stays");
        p.gesture(Some(Edge::Left), Release, r, BIG);
        let r = p.rect(BIG, 0.0);
        p.gesture(Some(Edge::Bottom), Press, r, BIG);
        p.gesture(Some(Edge::Bottom), Drag(Vector::new(0.0, -5000.0)), r, BIG);
        assert_eq!(p.h, Some(MIN_H));
        p.gesture(Some(Edge::Corner), Drag(Vector::new(-20.0, 5000.0)), r, BIG);
        assert_eq!(p.h, None, "down to the bottom");
        // Condensed: no resizing.
        let mut c = Panel::default();
        let r = c.rect(BIG, 0.0);
        c.gesture(Some(Edge::Left), Press, r, BIG);
        c.gesture(Some(Edge::Left), Drag(Vector::new(-100.0, 0.0)), r, BIG);
        assert_eq!(c.col_w, super::COL_W);
    }

    #[test]
    fn a_window_made_smaller_keeps_it_on_screen_by_its_nearer_edge() {
        let mut p = Panel { expanded: true, ..Panel::default() };
        let r = p.rect(BIG, 0.0);
        p.gesture(None, Press, r, BIG);
        p.gesture(None, Drag(Vector::new(-100.0, 30.0)), r, BIG);
        p.gesture(None, Release, r, BIG);
        let at = p.at.unwrap();
        assert!(at.right, "nearer the right edge: kept from it");
        let small = p.rect(SMALL, 0.0);
        assert!((SMALL.w - small.x - small.width - at.dx).abs() < 0.5);
        assert!(inside(small, SMALL), "{small:?}");
    }

    #[test]
    fn the_prefs_keep_it_all_and_nothing_at_its_default() {
        assert_eq!(Panel::default().prefs(), None);
        let mut p = Panel { expanded: true, drawer: Some(Source::Code), col_w: 360.0, h: Some(500.0), ..Panel::default() };
        p.switch(Rest::Middle, None, BIG);
        p.at = Some(crate::model::project::RoomPanelAt { right: false, dx: 40.0, y: 120.0 });
        let json = serde_json::to_string(&p.prefs()).unwrap();
        let back = Panel::from_prefs(serde_json::from_str::<Option<crate::model::project::RoomPanelPrefs>>(&json).unwrap().as_ref());
        assert_eq!(
            (back.expanded, back.rest, back.drawer, back.at, back.col_w, back.h),
            (true, Rest::Middle, Some(Source::Code), p.at, 360.0, Some(500.0))
        );
        let odd: crate::model::project::RoomPanelPrefs = serde_json::from_str(r#"{"section":"sideways","drawer":"radio","w":9000}"#).unwrap();
        let odd = Panel::from_prefs(Some(&odd));
        assert_eq!((odd.rest, odd.drawer, odd.col_w), (Rest::Left, None, COL_MAX));
        for s in Source::ALL {
            assert_eq!(Source::from_id(s.id()), Some(s));
        }
    }
}
