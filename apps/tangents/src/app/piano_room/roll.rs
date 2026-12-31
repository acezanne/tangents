//! The floating roll along the bottom of the room: a timeline on a pane of glass (see
//! `timeline`). Every note is a bar in the accent colour; a thin playhead (in the middle at
//! first, dragged anywhere across) is where notes sound: notes played are born at it and run off
//! to the left, a midi file's coming notes approach from the right. Dragged sideways anywhere
//! (the cursor: sideways arrows), time moves under the playhead and glides on when let go;
//! the wheel (or a trackpad's sideways swipe) moves it too, ⌘ (ctrl) + the wheel zooms around
//! the playhead. The rows always fit every note in view: the range eases to the lowest and
//! highest pitch shown, with a margin. With the metronome on, faint bar and beat lines, tiny bar
//! numbers, and a thin strip along the top where a range of bars is chosen to loop. A faint
//! baseline, a fade at both edges. Its top edge drags to resize it.

use super::moves::Lane;
use super::timeline::{self, HEAD_GRAB};
use crate::ui::theme;
use iced::mouse;
use iced::widget::canvas::{self, Action, Event, Frame, Geometry, Path, Stroke, Text};
use iced::{Color, Point, Rectangle, Renderer, Size, Theme, keyboard};

/// The rows kept above and below the notes, and the fewest shown.
const MARGIN: f32 = 2.0;
const MIN_SPAN: f32 = 12.0;
/// How fast the rows follow the notes (time constant, seconds).
const EASE: f32 = 0.35;
/// The band at the top that drags.
pub const GRIP: f32 = 8.0;
/// The strip under it where bars are chosen to loop (with the metronome on).
pub const STRIP: f32 = 12.0;
/// The chord lane under it, there while bars loop (see `moves`).
pub const LANE: f32 = 15.0;
/// The fade at either edge (points).
const FADE: f32 = 120.0;
/// Most bars kept (the oldest go first): hours of dense playing.
const MAX_BARS: usize = 200_000;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Bar {
    pub pitch: u8,
    /// Seconds on the timeline (the room's clock for what is played).
    pub start: f64,
    /// None while held.
    pub end: Option<f64>,
    pub vel: u8,
}

/// What was played in the room this visit (or a capture loaded): its notes on the room's clock,
/// and the pitch range shown (eased), low to high.
#[derive(Debug, Clone, PartialEq)]
pub struct FloatRoll {
    pub bars: Vec<Bar>,
    /// The sustain pedal as it moved (seconds on the timeline, 0 … 127), for a project made from
    /// these bars (see `made`).
    pub pedal: Vec<(f64, u8)>,
    pub lo: f32,
    pub hi: f32,
}

impl Default for FloatRoll {
    fn default() -> Self {
        FloatRoll { bars: Vec::new(), pedal: Vec::new(), lo: 54.0, hi: 66.0 }
    }
}

impl FloatRoll {
    pub fn on(&mut self, pitch: u8, t: f64) {
        self.strike(pitch, 80, t);
    }

    /// The shortest a note lasts on the timeline (seconds): one let go the moment it was
    /// played (a click, a key tapped within a clock tick) still shows, and comes back from a
    /// capture with a length.
    pub const MIN_LEN: f64 = 0.005;

    pub fn strike(&mut self, pitch: u8, vel: u8, t: f64) {
        self.off(pitch, t);
        if self.bars.len() >= MAX_BARS {
            self.bars.remove(0);
        }
        self.bars.push(Bar { pitch, start: t, end: None, vel });
    }

    pub fn off(&mut self, pitch: u8, t: f64) {
        for b in self.bars.iter_mut().filter(|b| b.pitch == pitch && b.end.is_none()) {
            b.end = Some(t.max(b.start + Self::MIN_LEN));
        }
    }

    /// Every note still held let go at `t`.
    pub fn all_off(&mut self, t: f64) {
        for b in self.bars.iter_mut().filter(|b| b.end.is_none()) {
            b.end = Some(t.max(b.start + Self::MIN_LEN));
        }
    }

    /// The first note's start and the last end (held notes end `now`).
    pub fn span(&self, now: f64) -> Option<(f64, f64)> {
        let a = self.bars.iter().map(|b| b.start).fold(f64::MAX, f64::min);
        let b = self.bars.iter().map(|b| b.end.unwrap_or(now)).fold(f64::MIN, f64::max);
        (a <= b).then_some((a, b))
    }

    pub fn is_empty(&self) -> bool {
        self.bars.is_empty()
    }
}

/// A note as the roll draws it (seconds on the timeline shown).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Shown {
    pub pitch: u8,
    pub start: f64,
    pub end: f64,
    pub held: bool,
}

/// The range every note in `notes` fits in, with the margin (None: none).
pub fn wanted(notes: &[Shown]) -> Option<(f32, f32)> {
    let (lo, hi) = notes.iter().fold((f32::MAX, f32::MIN), |(lo, hi), b| (lo.min(f32::from(b.pitch)), hi.max(f32::from(b.pitch))));
    if lo > hi {
        return None;
    }
    let (mut lo, mut hi) = (lo - MARGIN, hi + 1.0 + MARGIN);
    if hi - lo < MIN_SPAN {
        let mid = (lo + hi) / 2.0;
        (lo, hi) = (mid - MIN_SPAN / 2.0, mid + MIN_SPAN / 2.0);
    }
    Some((lo, hi))
}

/// The rows ease toward `notes` (`dt` since the last step), never leaving one out (the range
/// widens at once to take a note in). True while anything is in view.
pub fn ease_rows(lo: &mut f32, hi: &mut f32, notes: &[Shown], dt: f32) -> bool {
    let Some((wl, wh)) = wanted(notes) else { return false };
    *lo = lo.min(wl);
    *hi = hi.max(wh);
    let k = 1.0 - (-dt.max(0.0) / EASE).exp();
    *lo += (wl - *lo) * k;
    *hi += (wh - *hi) * k;
    true
}

/// What the roll's canvas reports.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum RollInput {
    /// Its top edge dragged by `dy` (down is positive), let go.
    Resize(f32),
    Done,
    /// The pane pressed, dragged, let go (the pointer's x in the roll).
    Grab(f32),
    Move(f32),
    Let(f32),
    /// The playhead dragged to this share of the width, let go.
    Head(f32),
    HeadDone,
    /// The wheel: sideways and up (points), with ⌘ (ctrl) held.
    Wheel { dx: f32, dy: f32, zoom: bool },
    /// The bar strip pressed, dragged, let go at a time on the timeline.
    Strip(Phase, f64),
    /// The chord lane, the same.
    Lane(Phase, f64),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Phase {
    Press,
    Drag,
    Let,
}

/// A bar or beat line: its time, a bar or not, the bar's number (from 1).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GridLine {
    pub t: f64,
    pub bar: bool,
    pub number: u32,
}

/// A span of a file that is missing: shown as a hollow outline, its words on hover.
#[derive(Debug, Clone, PartialEq)]
pub struct Gap {
    pub from: f64,
    pub to: f64,
    pub words: String,
}

pub struct RollView {
    pub notes: Vec<Shown>,
    /// The time at the playhead, the zoom (points a second), the playhead's place (share of the
    /// width).
    pub head: f64,
    pub zoom: f32,
    pub playhead: f32,
    pub lo: f32,
    pub hi: f32,
    pub accent: Color,
    pub ink: Color,
    /// The metronome's bar and beat lines (none while it is off), the bars chosen to loop, and
    /// whether the strip answers (the metronome on).
    pub grid: Vec<GridLine>,
    pub band: Option<(f64, f64)>,
    pub strip: bool,
    pub gaps: Vec<Gap>,
    /// The notes' colours by pitch ("note colours in roll"; none: the accent).
    pub colours: Option<Box<[Color; 128]>>,
    /// The chords over the bars looped (none: no loop).
    pub lane: Option<Lane>,
}

impl RollView {
    /// A note's colour: its pitch's, or the accent.
    pub fn note_colour(&self, pitch: u8) -> Color {
        self.colours.as_ref().and_then(|c| c.get(usize::from(pitch)).copied()).unwrap_or(self.accent)
    }

    /// The missing spans' outline: middle c's note colour, or the accent.
    fn gap_colour(&self) -> Color {
        self.colours.as_ref().map_or(self.accent, |c| c[60])
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Hold {
    Resize(f32),
    Pane,
    Head,
    Strip,
    Lane,
}

#[derive(Default)]
pub struct RollState {
    hold: Option<Hold>,
    command: bool,
}

impl RollView {
    fn head_x(&self, w: f32) -> f32 {
        self.playhead * w
    }

    fn t_at(&self, x: f32, w: f32) -> f64 {
        timeline::t_at(x, self.head, self.zoom, self.playhead, w)
    }

    fn x_of(&self, t: f64, w: f32) -> f32 {
        timeline::x_of(t, self.head, self.zoom, self.playhead, w)
    }

    /// The chord lane's top.
    fn lane_y(&self) -> f32 {
        GRIP + if self.strip { STRIP } else { 2.0 }
    }

    /// Whether `p` is on the chord lane, over the bars looped.
    fn on_lane(&self, p: Point, w: f32) -> bool {
        let y = self.lane_y();
        let over = self.band.is_some_and(|(a, b)| p.x >= self.x_of(a, w) && p.x <= self.x_of(b, w));
        self.lane.is_some() && over && p.y > y && p.y <= y + LANE
    }

    fn draw_lane(&self, f: &mut Frame, w: f32, at: Option<Point>) {
        let Some(lane) = &self.lane else { return };
        let (y, h) = (self.lane_y() + 1.0, LANE - 2.0);
        for b in &lane.blocks {
            let (x0, x1) = (self.x_of(b.from, w).max(0.0) + 0.5, self.x_of(b.to, w).min(w) - 0.5);
            if x1 <= x0 {
                continue;
            }
            let shape = Path::rounded_rectangle(Point::new(x0, y), Size::new(x1 - x0, h), 3.0.into());
            if let Some(ink) = b.ink {
                f.fill(&shape, theme::fade(ink, if b.on { 0.55 } else { 0.28 }));
            } else {
                f.stroke(&shape, Stroke::default().with_width(1.0).with_color(theme::fade(self.ink, 0.18)));
            }
            let words = crate::ui::toolbar::cut_in(&b.words, (x1 - x0 - 8.0).max(0.0), |s| theme::text_w(s, 9.0));
            f.fill_text(Text {
                content: words,
                position: Point::new(x0 + 4.0, y + h / 2.0),
                color: theme::fade(self.ink, if b.ink.is_none() { 0.45 } else if b.on { 1.0 } else { 0.75 }),
                size: iced::Pixels(9.0),
                align_y: iced::alignment::Vertical::Center,
                ..Text::default()
            });
        }
        let outline = |f: &mut Frame, x0: f32, x1: f32, a: f32| {
            let (x0, x1) = (x0.max(0.0) + 0.5, x1.min(w) - 0.5);
            if x1 > x0 {
                let shape = Path::rounded_rectangle(Point::new(x0, y), Size::new(x1 - x0, h), 3.0.into());
                f.stroke(&shape, Stroke::default().with_width(1.0).with_color(theme::fade(self.ink, a)));
            }
        };
        if let Some((a, b)) = lane.picked {
            outline(f, self.x_of(a, w), self.x_of(b, w), 0.9);
        }
        if let (Some(p), Some((a, b))) = (at.filter(|p| self.on_lane(*p, w)), self.band) {
            // The bar under the pointer.
            let t = self.t_at(p.x, w);
            let edges = || self.grid.iter().filter(|g| g.bar).map(|g| g.t);
            let from = edges().filter(|x| *x <= t).fold(a, f64::max);
            let to = edges().filter(|x| *x > t).fold(b, f64::min);
            outline(f, self.x_of(from, w), self.x_of(to, w), 0.35);
        }
    }

    /// What a press at `p` (in the roll) takes.
    fn hit(&self, p: Point, w: f32) -> Hold {
        if p.y <= GRIP {
            Hold::Resize(0.0)
        } else if (p.x - self.head_x(w)).abs() <= HEAD_GRAB {
            Hold::Head
        } else if self.strip && p.y <= GRIP + STRIP {
            Hold::Strip
        } else if self.on_lane(p, w) {
            Hold::Lane
        } else {
            Hold::Pane
        }
    }
}

impl canvas::Program<RollInput> for RollView {
    type State = RollState;

    fn update(&self, state: &mut RollState, event: &Event, bounds: Rectangle, cursor: mouse::Cursor) -> Option<Action<RollInput>> {
        let w = bounds.width.max(1.0);
        let local = |c: mouse::Cursor| c.position().map(|p| Point::new(p.x - bounds.x, p.y - bounds.y));
        match event {
            Event::Keyboard(keyboard::Event::ModifiersChanged(m)) => {
                state.command = m.command() || m.control();
                None
            }
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)) => {
                let p = cursor.position_in(bounds)?;
                let hold = self.hit(p, w);
                state.hold = Some(match hold {
                    Hold::Resize(_) => Hold::Resize(cursor.position().map_or(0.0, |q| q.y)),
                    h => h,
                });
                let msg = match hold {
                    Hold::Resize(_) => return Some(Action::capture()),
                    Hold::Pane => RollInput::Grab(p.x),
                    Hold::Head => RollInput::Head((p.x / w).clamp(0.0, 1.0)),
                    Hold::Strip => RollInput::Strip(Phase::Press, self.t_at(p.x, w)),
                    Hold::Lane => RollInput::Lane(Phase::Press, self.t_at(p.x, w)),
                };
                Some(Action::publish(msg).and_capture())
            }
            Event::Mouse(mouse::Event::CursorMoved { position }) => {
                let hold = state.hold?;
                let x = position.x - bounds.x;
                let msg = match hold {
                    Hold::Resize(y0) => {
                        state.hold = Some(Hold::Resize(position.y));
                        RollInput::Resize(position.y - y0)
                    }
                    Hold::Pane => RollInput::Move(x),
                    Hold::Head => RollInput::Head((x / w).clamp(0.0, 1.0)),
                    Hold::Strip => RollInput::Strip(Phase::Drag, self.t_at(x.clamp(0.0, w), w)),
                    Hold::Lane => RollInput::Lane(Phase::Drag, self.t_at(x.clamp(0.0, w), w)),
                };
                Some(Action::publish(msg).and_capture())
            }
            Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)) => {
                let hold = state.hold.take()?;
                let x = local(cursor).map_or(0.0, |p| p.x);
                let msg = match hold {
                    Hold::Resize(_) => RollInput::Done,
                    Hold::Pane => RollInput::Let(x),
                    Hold::Head => RollInput::HeadDone,
                    Hold::Strip => RollInput::Strip(Phase::Let, self.t_at(x.clamp(0.0, w), w)),
                    Hold::Lane => RollInput::Lane(Phase::Let, self.t_at(x.clamp(0.0, w), w)),
                };
                Some(Action::publish(msg).and_capture())
            }
            Event::Mouse(mouse::Event::WheelScrolled { delta }) => {
                cursor.position_in(bounds)?;
                let (dx, dy) = match delta {
                    mouse::ScrollDelta::Lines { x, y } => (x * 40.0, y * 40.0),
                    mouse::ScrollDelta::Pixels { x, y } => (*x, *y),
                };
                Some(Action::publish(RollInput::Wheel { dx, dy, zoom: state.command }).and_capture())
            }
            _ => None,
        }
    }

    fn draw(&self, state: &RollState, renderer: &Renderer, _theme: &Theme, bounds: Rectangle, cursor: mouse::Cursor) -> Vec<Geometry> {
        let mut f = Frame::new(renderer, bounds.size());
        let (w, h) = (bounds.width, bounds.height);
        let over = cursor.position_in(bounds);
        let hot = matches!(state.hold, Some(Hold::Resize(_))) || over.is_some_and(|p| p.y <= GRIP);
        let line = |f: &mut Frame, x0: f32, y0: f32, x1: f32, y1: f32, a: f32| {
            f.stroke(&Path::line(Point::new(x0, y0), Point::new(x1, y1)), Stroke::default().with_width(1.0).with_color(theme::fade(self.ink, a)));
        };
        // The baseline, and the grip when it is near.
        line(&mut f, 0.0, h - 0.5, w, h - 0.5, 0.10);
        if hot {
            line(&mut f, 0.0, 0.5, w, 0.5, 0.35);
        }
        let top = self.lane_y() + if self.lane.is_some() { LANE } else { 0.0 };
        let edge = |x: f32| (x / FADE).min((w - x) / FADE).clamp(0.0, 1.0);
        // The bars chosen to loop: a soft band, a handle at each end in the strip.
        if let Some((a, b)) = self.band {
            let (x0, x1) = (self.x_of(a, w).max(0.0), self.x_of(b, w).min(w));
            if x1 > x0 {
                f.fill_rectangle(Point::new(x0, GRIP), Size::new(x1 - x0, h - GRIP), theme::fade(self.accent, 0.07));
                f.fill_rectangle(Point::new(x0, GRIP), Size::new(x1 - x0, STRIP), theme::fade(self.accent, 0.16));
                for x in [self.x_of(a, w), self.x_of(b, w)] {
                    f.fill_rectangle(Point::new(x - 1.0, GRIP), Size::new(2.0, STRIP), theme::fade(self.accent, 0.7));
                }
            }
        }
        // The metronome's lines: faint, the bars a little stronger, their numbers tiny at the
        // top; ticks along the bottom edge.
        for g in &self.grid {
            let x = self.x_of(g.t, w);
            if !(0.0..=w).contains(&x) {
                continue;
            }
            line(&mut f, x, top, x, h - 1.0, if g.bar { 0.10 } else { 0.045 });
            line(&mut f, x, h - if g.bar { 6.0 } else { 3.0 }, x, h - 1.0, if g.bar { 0.35 } else { 0.2 });
            // (Before bar 1, unnumbered.)
            if g.bar && g.number > 0 {
                f.fill_text(Text {
                    content: g.number.to_string(),
                    position: Point::new(x + 2.0, GRIP + 1.0),
                    color: theme::fade(self.ink, 0.35),
                    size: iced::Pixels(8.0),
                    ..Text::default()
                });
            }
        }
        if self.strip {
            line(&mut f, 0.0, GRIP + STRIP, w, GRIP + STRIP, 0.05);
        }
        self.draw_lane(&mut f, w, over);
        let (lo, hi) = (self.lo, self.hi.max(self.lo + 1.0));
        let row = (h - top - 4.0).max(1.0) / (hi - lo);
        let bar_h = (row * 0.8).clamp(1.5, 10.0);
        let y_of = |pitch: u8| top + (hi - f32::from(pitch) - 0.5) * row - bar_h / 2.0;
        for b in &self.notes {
            let x0 = self.x_of(b.start, w);
            let x1 = self.x_of(b.end, w).max(x0 + 2.0);
            if x1 < 0.0 || x0 > w {
                continue;
            }
            let a = edge((x0.max(0.0) + x1.min(w)) / 2.0);
            let r = Rectangle::new(Point::new(x0.max(0.0), y_of(b.pitch)), Size::new((x1.min(w) - x0.max(0.0)).max(1.0), bar_h));
            f.fill_rectangle(r.position(), r.size(), theme::fade(self.note_colour(b.pitch), a * if b.held { 1.0 } else { 0.82 }));
        }
        // A missing file's spans: hollow outlines, their words on hover.
        for g in &self.gaps {
            let (x0, x1) = (self.x_of(g.from, w), self.x_of(g.to, w));
            if x1 < 0.0 || x0 > w {
                continue;
            }
            let r = Rectangle::new(Point::new(x0.max(0.0) + 0.5, top + 0.5), Size::new((x1.min(w) - x0.max(0.0) - 1.0).max(1.0), (h - top - 3.0).max(1.0)));
            f.stroke(&Path::rectangle(r.position(), r.size()), Stroke::default().with_width(1.0).with_color(theme::fade(self.gap_colour(), 0.5)));
            if over.is_some_and(|p| p.x >= x0 && p.x <= x1 && p.y > top) {
                f.fill_text(Text {
                    content: g.words.clone(),
                    position: Point::new(x0.max(0.0) + 4.0, top + 3.0),
                    color: theme::fade(self.ink, 0.8),
                    size: iced::Pixels(theme::CAPTION),
                    ..Text::default()
                });
            }
        }
        // The playhead: a thin line, stronger while near or held.
        let px = self.head_x(w).round() + 0.5;
        let near = state.hold == Some(Hold::Head) || over.is_some_and(|p| p.y > GRIP && (p.x - px).abs() <= HEAD_GRAB);
        line(&mut f, px, GRIP, px, h - 1.0, if near { 0.8 } else { 0.45 });
        vec![f.into_geometry()]
    }

    fn mouse_interaction(&self, state: &RollState, bounds: Rectangle, cursor: mouse::Cursor) -> mouse::Interaction {
        match state.hold {
            Some(Hold::Resize(_)) => return mouse::Interaction::ResizingVertically,
            Some(Hold::Strip | Hold::Lane) => return mouse::Interaction::Pointer,
            Some(Hold::Pane | Hold::Head) => return mouse::Interaction::ResizingHorizontally,
            None => {}
        }
        let Some(p) = cursor.position_in(bounds) else { return mouse::Interaction::default() };
        match self.hit(p, bounds.width.max(1.0)) {
            Hold::Resize(_) => mouse::Interaction::ResizingVertically,
            Hold::Strip | Hold::Lane => mouse::Interaction::Pointer,
            Hold::Pane | Hold::Head => mouse::Interaction::ResizingHorizontally,
        }
    }
}

// ---- the roll mod's paper ---------------------------------------------------------------------

use crate::ui::room3d::mechanism::{self, RUN_ON, SPEED as PAPER_SPEED};

/// A perforation cut by a note (or the sustain pedal, [`mechanism::PEDAL`]) played: the paper's travel
/// when it began and when it ended (None while it sounds).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Slot {
    pub pitch: f32,
    pub from: f32,
    pub to: Option<f32>,
}

/// A note of a playing file, ahead or sounding: its pitch (or [`mechanism::PEDAL`]) and its start and end
/// on the file's clock (seconds).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Ahead {
    pub pitch: f32,
    pub on: f64,
    pub off: f64,
    /// Its velocity, and when its release begins (its end, or later: the sustain pedal held).
    pub vel: u8,
    pub sound: f64,
}

/// The mechanism's paper: how far it has moved, until when it moves (on the room's clock: it
/// runs while anything sounds or a file plays, and [`RUN_ON`] after), and the perforations cut
/// at the tracker bar by what was played.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Paper {
    pub travel: f32,
    pub until: f32,
    pub slots: Vec<Slot>,
}

/// Most perforations kept (the oldest go first).
const MAX_SLOTS: usize = 512;

impl Paper {
    /// A note (or the pedal) begins: cut from the bar on.
    pub fn on(&mut self, pitch: f32) {
        self.off(pitch);
        if self.slots.len() >= MAX_SLOTS {
            self.slots.remove(0);
        }
        self.slots.push(Slot { pitch, from: self.travel, to: None });
    }

    pub fn off(&mut self, pitch: f32) {
        for s in self.slots.iter_mut().filter(|s| s.pitch == pitch && s.to.is_none()) {
            s.to = Some(self.travel);
        }
    }

    /// Whether the paper moves at `now`.
    pub fn moving(&self, now: f32) -> bool {
        now < self.until
    }

    /// Time goes on to `now` (`dt` since the last step), `busy` while anything sounds or a file
    /// plays: the paper runs (and on for [`RUN_ON`] after), what has run off the take-up spool
    /// goes.
    pub fn step(&mut self, now: f32, dt: f32, busy: bool) {
        if busy {
            self.until = now + RUN_ON;
        }
        if self.moving(now) || busy {
            self.travel += PAPER_SPEED * dt.max(0.0);
        }
        let gone = mechanism::path_len() - mechanism::bar_s() + 0.01;
        let travel = self.travel;
        self.slots.retain(|s| travel - s.to.unwrap_or(travel) <= gone);
    }

    /// The perforations to draw: each (pitch, its top's and its bottom's place along the paper's
    /// path); what was played below the bar, a playing file's notes (`ahead`, at `file_t` on
    /// its clock) coming down to it, each reaching the bar as it sounds. At most `max`.
    pub fn marks(&self, ahead: &[Ahead], file_t: Option<f64>, max: usize) -> Vec<[f32; 4]> {
        let bar = mechanism::bar_s();
        let end = mechanism::path_len();
        let mut out: Vec<[f32; 4]> = Vec::new();
        if let Some(t) = file_t {
            for a in ahead.iter().filter(|a| a.off > t) {
                let bottom = bar - PAPER_SPEED * (a.on - t).max(0.0) as f32;
                if bottom < 0.0 {
                    continue;
                }
                let top = bar - PAPER_SPEED * (a.off - t) as f32;
                out.push([a.pitch, top.max(-0.01), bottom, 0.0]);
            }
        }
        for s in self.slots.iter().rev() {
            let top = bar + (self.travel - s.to.unwrap_or(self.travel));
            let bottom = (bar + (self.travel - s.from)).max(top + 0.001);
            if top <= end {
                out.push([s.pitch, top, bottom, 0.0]);
            }
        }
        out.truncate(max);
        out
    }
}

// ---- the roll mod's holographic pane ----------------------------------------------------------

use crate::ui::room3d::holo::{self, Cross, Half};

/// A note played, for the holographic pane (on the room's clock, seconds).
#[derive(Debug, Clone, PartialEq)]
pub struct Struck {
    pub pitch: u8,
    pub velocity: u8,
    pub start: f32,
    /// The key let go (None while held), and the release begun (the pedal let go too).
    pub end: Option<f32>,
    pub sound_end: Option<f32>,
}

/// How long after its release a note is still drawn (with depth) and how long the pedal can
/// hold one on before it has died away, seconds.
fn sustain_cap(pitch: u8) -> f32 {
    3.0 * holo::ring(pitch)
}

/// The holographic pane: what was played (on the room's clock), kept while it can still be seen
/// out along the pane, and the sustain pedal (down or not).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Pane {
    pub notes: Vec<Struck>,
    pub pedal: bool,
    /// How far back its history is scrolled (seconds; 0 now).
    pub scroll: f32,
}

impl Pane {
    pub fn on(&mut self, pitch: u8, velocity: u8, t: f32) {
        self.off(pitch, t);
        if self.notes.len() >= MAX_SLOTS {
            self.notes.remove(0);
        }
        self.notes.push(Struck { pitch, velocity, start: t, end: None, sound_end: None });
    }

    pub fn off(&mut self, pitch: u8, t: f32) {
        let pedal = self.pedal;
        for b in self.notes.iter_mut().filter(|b| b.pitch == pitch && b.end.is_none()) {
            b.end = Some(t.max(b.start));
            if !pedal {
                b.sound_end = b.end;
            }
        }
    }

    /// The sustain pedal down or up at `t`: let up, the notes it held are released.
    pub fn pedal(&mut self, down: bool, t: f32) {
        self.pedal = down;
        if !down {
            for b in self.notes.iter_mut().filter(|b| b.end.is_some() && b.sound_end.is_none()) {
                b.sound_end = Some(t.max(b.start));
            }
        }
    }

    /// Note `b` on half `half` at `now`, running away from its birth line.
    pub fn note(b: &Struck, now: f32, half: Half) -> holo::Note {
        let held = b.end.unwrap_or(now) - b.start;
        let sound = (b.sound_end.unwrap_or(now) - b.start).min(held.max(sustain_cap(b.pitch)));
        holo::Note {
            pitch: b.pitch,
            colour: [1.0; 3],
            half,
            onset: holo::SPEED * (now - b.start).max(0.0),
            away: true,
            held: held.max(0.0),
            sound: sound.max(held).max(0.0),
            velocity: b.velocity,
            sounding: b.sound_end.is_none() && now - b.start < held.max(sustain_cap(b.pitch)),
        }
    }

    /// Whether anything on it moves (notes out on it, its history scrolled, or `busy`: a file
    /// playing).
    pub fn moving(&self, busy: bool) -> bool {
        busy || !self.notes.is_empty() || self.scroll > 0.0
    }

    /// Its notes become a file's up to `t` (on the file's clock, real seconds), placed as if
    /// heard until `now` (the room's clock): those sounding at `t` held while `open`, else let
    /// go now.
    pub fn seed(&mut self, ahead: &[Ahead], t: f64, now: f32, open: bool) {
        let at = |x: f64| now - (t - x) as f32;
        let gone = |x: f64| if x <= t { Some(at(x)) } else if open { None } else { Some(now) };
        self.notes = ahead
            .iter()
            .filter(|a| a.pitch >= 0.0 && a.on < t && t - a.sound < f64::from(holo::REACH / holo::SPEED))
            .map(|a| Struck { pitch: a.pitch.clamp(0.0, 127.0) as u8, velocity: a.vel, start: at(a.on), end: gone(a.off), sound_end: gone(a.sound) })
            .collect();
        self.notes.sort_by(|a, b| a.start.total_cmp(&b.start));
        self.scroll = 0.0;
    }

    /// Time goes on to `now`: notes gone out of reach (their release too) go.
    pub fn step(&mut self, now: f32) {
        self.notes.retain(|b| {
            let n = Pane::note(b, now, Half::Back);
            n.d_at(n.len(true)) < holo::REACH
        });
    }

    /// The notes to draw at `now`, at most `max`: what was played (a file's notes too, as they
    /// sound), running away on `travel`; and with the `extension` while a file plays
    /// (`file_t` on its clock) what is coming on the other half, each reaching the birth line as
    /// it sounds. Colours are left to the caller.
    pub fn marks(&self, now: f32, travel: Half, extension: bool, ahead: &[Ahead], file_t: Option<f64>, max: usize) -> Vec<holo::Note> {
        let at = now - self.scroll;
        let mut out: Vec<holo::Note> = self.notes.iter().rev().filter(|b| b.start <= at).map(|b| Pane::note(b, at, travel)).collect();
        if let (Some(t), true) = (file_t, extension) {
            for a in ahead.iter().filter(|a| a.pitch >= 0.0 && a.sound + 0.5 > t) {
                let onset = holo::SPEED * (a.on - t) as f32;
                if onset < holo::REACH {
                    let pitch = a.pitch.clamp(0.0, 127.0) as u8;
                    out.push(holo::Note {
                        pitch,
                        colour: [1.0; 3],
                        half: travel.other(),
                        onset,
                        away: false,
                        held: (a.off - a.on) as f32,
                        sound: (a.sound - a.on) as f32,
                        velocity: a.vel,
                        sounding: false,
                    });
                }
            }
        }
        out.truncate(max);
        out
    }

    /// The bar and beat lines while a file is there (`file_t` on its clock; `beats` its beats,
    /// seconds, bars marked): those gone by on `travel`, those coming on the other half with the
    /// `extension`; nearest first, at most `max`.
    pub fn lines(file_t: Option<f64>, beats: &[(f64, bool)], travel: Half, extension: bool, max: usize) -> Vec<Cross> {
        let Some(t) = file_t else { return Vec::new() };
        let mut out: Vec<Cross> = beats
            .iter()
            .filter_map(|&(g, bar)| {
                let d = holo::SPEED * (t - g).abs() as f32;
                let half = if g <= t { travel } else if extension { travel.other() } else { return None };
                (d < holo::LINE_REACH).then_some(Cross { half, d, bar })
            })
            .collect();
        out.sort_by(|a, b| a.d.total_cmp(&b.d));
        out.truncate(max);
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_note_is_held_until_let_go_and_the_take_keeps_everything() {
        let mut r = FloatRoll::default();
        r.strike(60, 90, 1.0);
        assert_eq!(r.bars[0].end, None);
        r.off(60, 1.5);
        r.strike(64, 70, 600.0);
        assert_eq!(r.span(601.0), Some((1.0, 601.0)), "the held one ends now");
        r.all_off(602.0);
        assert!(r.bars.iter().all(|b| b.end.is_some()));
        assert_eq!(r.bars.len(), 2, "nothing dropped, however old");
    }

    #[test]
    fn the_rows_always_show_every_note_in_view() {
        let (mut lo, mut hi) = (54.0, 66.0);
        let mut shown = Vec::new();
        for p in [21u8, 108, 60, 33, 96, 72] {
            shown.push(Shown { pitch: p, start: 0.0, end: 1.0, held: false });
            ease_rows(&mut lo, &mut hi, &shown, 0.016);
            for b in &shown {
                assert!(lo <= f32::from(b.pitch) && f32::from(b.pitch) + 1.0 <= hi);
            }
        }
        let high = [Shown { pitch: 90, start: 0.0, end: 1.0, held: false }];
        for _ in 0..400 {
            ease_rows(&mut lo, &mut hi, &high, 0.016);
        }
        assert!(lo > 80.0, "eased in to the note left: {lo}");
        assert!(!ease_rows(&mut lo, &mut hi, &[], 0.016));
    }
}

#[cfg(test)]
mod paper_tests {
    use super::*;
    use crate::ui::room3d::mechanism::{PAPER_W, PEDAL, SPEED, USABLE, bar_s, paper_x};

    #[test]
    fn pitches_spread_evenly_over_the_papers_usable_width_low_on_the_left() {
        let (lo, hi) = (paper_x(21.0), paper_x(108.0));
        let step = USABLE / 88.0;
        assert!((lo - (-0.5 * USABLE + 0.5 * step)).abs() < 1e-6 && (hi - (0.5 * USABLE - 0.5 * step)).abs() < 1e-6, "{lo} {hi}");
        for p in 21..108 {
            assert!((paper_x(f32::from(p as u8 + 1)) - paper_x(f32::from(p as u8)) - step).abs() < 1e-6);
        }
        assert!((paper_x(60.5) - paper_x(60.0) - 0.5 * step).abs() < 1e-6);
        // The pedal's track at the left edge, outside the notes, on the paper.
        assert!(paper_x(PEDAL) < lo - step && paper_x(PEDAL) > -0.5 * PAPER_W);
    }

    #[test]
    fn a_live_note_is_cut_at_the_bar_and_runs_down_with_the_paper() {
        let mut p = Paper::default();
        p.step(0.0, 0.0, true);
        p.on(60.0);
        let m = p.marks(&[], None, 256);
        assert_eq!(m.len(), 1);
        assert!((m[0][1] - bar_s()).abs() < 1e-6 && (m[0][2] - bar_s()).abs() < 0.0011, "at the bar at its start: {m:?}");
        // Held a second: its top stays at the bar, its start has run down a second's worth.
        for i in 1..=60 {
            p.step(i as f32 / 60.0, 1.0 / 60.0, true);
        }
        let m = p.marks(&[], None, 256)[0];
        assert!((m[1] - bar_s()).abs() < 1e-6 && (m[2] - (bar_s() + SPEED)).abs() < 1e-4, "{m:?}");
        p.off(60.0);
        p.step(1.5, 0.5, false);
        let m = p.marks(&[], None, 256)[0];
        assert!((m[1] - (bar_s() + 0.5 * SPEED)).abs() < 1e-4, "let go, it goes down whole: {m:?}");
    }

    #[test]
    fn a_files_note_comes_down_and_reaches_the_bar_as_it_sounds() {
        let p = Paper::default();
        let ahead = [Ahead { pitch: 64.0, on: 2.0, off: 2.5, vel: 80, sound: 2.5 }, Ahead { pitch: 67.0, on: 9.0, off: 9.5, vel: 80, sound: 9.5 }];
        let frame = 1.0 / 60.0;
        for t in [0.5, 1.0, 1.9, 2.0 - frame] {
            let m = p.marks(&ahead, Some(t), 256);
            assert_eq!(m.len(), 1, "the far one not on the paper yet at {t}: {m:?}");
            assert!(m[0][2] < bar_s() && m[0][1] < m[0][2], "above the bar, coming down at {t}: {m:?}");
        }
        let at = p.marks(&ahead, Some(2.0), 256)[0];
        assert!((at[2] - bar_s()).abs() <= SPEED * frame as f32 + 1e-6, "at the bar at its onset (within a frame): {at:?}");
        let gone = p.marks(&ahead, Some(2.6), 256);
        assert!(gone.is_empty(), "over (what was played goes on as a live cut): {gone:?}");
    }

    #[test]
    fn the_paper_is_still_when_nothing_sounds_and_runs_on_a_little_after() {
        let mut p = Paper::default();
        for i in 0..100 {
            p.step(i as f32 * 0.1, 0.1, false);
        }
        assert_eq!(p.travel, 0.0, "idle: nothing moves");
        assert!(!p.moving(10.0));
        p.step(10.0, 0.1, true);
        p.step(11.0, 1.0, false);
        assert!(p.moving(11.0) && p.travel > 0.0);
        p.step(12.5, 1.5, false);
        assert!(!p.moving(12.5), "still {RUN_ON} s after");
        let t = p.travel;
        p.step(13.0, 0.5, false);
        assert_eq!(p.travel, t);
    }
}

#[cfg(test)]
mod pane_tests {
    use super::*;
    use crate::ui::room3d::holo::{self, Half, SPEED};

    #[test]
    fn a_played_note_runs_away_from_its_birth_line_on_its_half_at_the_panes_speed() {
        for half in [Half::Back, Half::Front] {
            let mut p = Pane::default();
            p.on(60, 100, 1.0);
            for now in [1.0, 1.5, 4.0] {
                let n = p.marks(now, half, false, &[], None, 256)[0];
                assert_eq!(n.half, half);
                assert!(n.away && (n.onset - SPEED * (now - 1.0)).abs() < 1e-5, "onset = speed × age: {n:?}");
                assert!(n.d_at(n.held).abs() < 1e-5, "held: its newest part at the birth line");
                assert!(n.sounding);
            }
            p.off(60, 4.0);
            let n = p.marks(6.0, half, false, &[], None, 256)[0];
            assert!((n.onset - 5.0 * SPEED).abs() < 1e-5 && (n.d_at(n.held) - 2.0 * SPEED).abs() < 1e-5, "{n:?}");
            assert!(!n.sounding);
            p.step(4.0 + holo::REACH / SPEED + 2.0);
            assert!(p.notes.is_empty() && !p.moving(false), "out of reach: gone, idle");
        }
    }

    #[test]
    fn the_pedal_holds_a_note_on_until_it_is_let_up() {
        let mut p = Pane::default();
        p.pedal(true, 0.0);
        p.on(48, 90, 0.0);
        p.off(48, 0.5);
        let n = p.marks(2.0, Half::Back, false, &[], None, 8)[0];
        assert!((n.held - 0.5).abs() < 1e-6 && (n.sound - 2.0).abs() < 1e-6 && n.sounding, "{n:?}");
        p.pedal(false, 3.0);
        let n = p.marks(4.0, Half::Back, false, &[], None, 8)[0];
        assert!((n.sound - 3.0).abs() < 1e-6 && !n.sounding);
    }

    #[test]
    fn a_files_notes_come_on_the_extension_and_reach_the_birth_line_at_their_onsets() {
        let p = Pane::default();
        let ahead = [Ahead { pitch: 62.0, on: 3.0, off: 3.4, vel: 70, sound: 3.4 }];
        assert!(p.marks(0.0, Half::Back, false, &ahead, Some(1.0), 256).is_empty(), "no extension: nothing coming");
        let n = p.marks(0.0, Half::Back, true, &ahead, Some(1.0), 256)[0];
        assert_eq!((n.half, n.away), (Half::Front, false));
        assert!((n.onset - 2.0 * SPEED).abs() < 1e-5, "two seconds away: {n:?}");
        let at = p.marks(0.0, Half::Back, true, &ahead, Some(3.0 - 1.0 / 60.0), 256)[0];
        assert!(at.onset >= 0.0 && at.onset <= SPEED / 60.0 + 1e-6, "at the birth line within a frame of its onset: {at:?}");
        let past = p.marks(0.0, Half::Front, true, &ahead, Some(3.2), 256)[0];
        assert_eq!(past.half, Half::Back);
        let (a, _) = past.shown(false).expect("its rest still coming");
        assert!(past.d_at(a).abs() < 1e-5, "clipped at the birth line, never over the keys");
        assert!(p.marks(0.0, Half::Back, true, &ahead, Some(4.5), 256).is_empty(), "over: gone");
        // A file's note played is born at its onset like a live one (the room hears it).
        let mut q = Pane::default();
        q.on(62, 70, 10.0);
        let n = q.marks(10.5, Half::Back, true, &ahead, Some(3.5), 256)[0];
        assert!(n.away && n.half == Half::Back && (n.onset - 0.5 * SPEED).abs() < 1e-5);
    }

    #[test]
    fn bar_and_beat_lines_only_with_a_file_and_running_with_the_notes() {
        let beats: Vec<(f64, bool)> = (0..16).map(|i| (f64::from(i) * 0.5, i % 4 == 0)).collect();
        assert!(Pane::lines(None, &beats, Half::Back, true, 128).is_empty(), "no file: no lines");
        let l = Pane::lines(Some(2.25), &beats, Half::Back, false, 128);
        assert!(l.iter().all(|c| c.half == Half::Back), "without the extension only those gone by");
        assert!(l.iter().any(|c| c.bar && (c.d - 0.25 * SPEED).abs() < 1e-5), "the bar at 2 s, a quarter second gone: {l:?}");
        assert!(l.iter().any(|c| !c.bar && (c.d - 0.75 * SPEED).abs() < 1e-5));
        let e = Pane::lines(Some(2.25), &beats, Half::Back, true, 128);
        assert!(e.iter().any(|c| c.half == Half::Front && (c.d - 0.25 * SPEED).abs() < 1e-5), "the beat at 2.5 s coming");
        assert!(e.windows(2).all(|w| w[0].d <= w[1].d));
    }
}
