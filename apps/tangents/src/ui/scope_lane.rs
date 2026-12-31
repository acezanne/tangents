//! Auto-automate's lane (see `app::autoauto`, `model::autoauto`): a little oscilloscope under
//! the row of the control just moved, as wide as its panel. A take being recorded draws in the
//! same lane (see `app::rec_lane`): an audio take's peaks as a mirrored glowing envelope, a piano
//! roll take's notes as thin glowing bars, their pitches fitted to what was played ([`Body`]).
//!
//! A faint scope ground; along its top edge a tick per beat, along its bottom edge a tick per bar
//! (and, while the song plays, its bar numbers); in the vertical middle the inner lane, where the
//! control's trace is drawn as a thin glowing vector line, its newest point a brighter beam head.
//! An xy pad draws both axes there: across solid in the control's ink, up thinner and dashed,
//! a tiny legend at the right. The whole capture always spans the width (the trace compresses
//! leftwards as time passes).
//!
//! Once the movement has stopped (`pick`): a press or drag in the upper half picks beats, in the
//! lower half bars ([`LaneInput::Pick`]); the picked loop shows a start and an end handle (drag:
//! resize on its grid, alt: freely) and its body drags to shift it ([`LaneInput::Grip`]); a beam
//! runs through it while it is previewed.
//!
//! Where the arrangement went round ([`Lane::loops`]) a thin line in the accent colour crosses
//! the lane. Where idle time is left out of it ([`IdleMark`], the events lane) two short strokes
//! break the axis, how long it was beside them: a press on them shows it, and hides it again.

use crate::model::autoauto::{self as aa, Capture, Grip, Region};
use crate::ui::piano_roll::label;
use crate::ui::theme::{self, fade, ink};
use iced::keyboard;
use iced::widget::canvas::{self, Action, Event, Frame, Geometry, LineCap, LineDash, LineJoin, Path, Stroke};
use iced::widget::text::Alignment;
use iced::{Color, Element, Length, Point, Rectangle, Renderer, Size, Theme, mouse};

/// The lane's height: the aux sends' xy pad's.
pub const HEIGHT: f32 = crate::ui::xy::HEIGHT;
/// The edge strips (ticks) and the room either side of the trace.
const STRIP: f32 = 11.0;
const INSET_X: f32 = 6.0;
/// How near (points) a press must be to a region's end to take its handle.
const HANDLE_GRAB: f32 = 5.0;
/// How near an idle mark's strokes (points).
const IDLE_GRAB: f32 = 5.0;
/// Lines of the arrangement's rounds closer than this (points) are left out.
const LOOP_LEAST: f32 = 4.0;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum LaneInput {
    /// A pick from capture beat `a` to `b` (a click: the same), of bars (the lower half) or beats.
    Pick {
        a: f64,
        b: f64,
        bars: bool,
    },
    /// The loop's `grip` moved: an end to capture beat `to`, the body by `to` beats; `free`: off
    /// the grid (alt).
    Grip {
        grip: Grip,
        to: f64,
        free: bool,
    },
    Release,
    /// The wheel or a horizontal swipe over a lane that scrolls (see [`Lane::scroll`]): the
    /// window moved by these beats (less: back in time).
    Scroll(f64),
    /// "now ›" pressed on a lane scrolled back: following again.
    Now,
    /// The pointer over the lane, or not.
    Hover(bool),
    /// The idle time marked by [`Lane::idle`]'s mark of this place in the list shown, or hidden.
    Idle(usize),
}

/// Idle time left out of the lane at capture beat `at` (`open`: shown by hand, from there on),
/// `bars` long (none: it is not over).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct IdleMark {
    pub at: f64,
    pub bars: Option<i64>,
    pub open: bool,
}

impl IdleMark {
    /// What it says.
    fn words(&self) -> String {
        match (self.open, self.bars) {
            (true, _) => "hide idle".into(),
            (false, None) => "idle".into(),
            (false, Some(1)) => "1 bar idle".into(),
            (false, Some(n)) => format!("{n} bars idle"),
        }
    }
}

/// What the inner lane draws.
#[derive(Clone, Copy, Debug)]
pub enum Body<'a> {
    /// The control's trace(s) (auto-automate).
    Trace,
    /// An audio take's peaks: (capture beat, 0…1).
    Wave(&'a [(f64, f32)]),
    /// A piano roll take's notes: (start, end, pitch), capture beats.
    Notes(&'a [(f64, f64, u8)]),
    /// A chord take's progression (see `app::sections`).
    Chords(&'a [ChordSpan]),
    /// The events lane's memory (see `app::events`), the categories drawn (by `Cat::index`).
    Events(&'a EventsBody, [bool; 5]),
}

/// What the events lane draws, in capture beats from the window's start (see `app::events`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct EventsBody {
    pub chords: Vec<ChordSpan>,
    /// Notes played in: (from, to, pitch, velocity), capture beats from the window's start.
    pub notes: Vec<(f64, f64, u8, u8)>,
    pub notes_ink: Color,
    /// Curves (controls, controllers): (category, quiet: not applied, (beat, travel) points).
    pub curves: Vec<(usize, bool, Vec<(f64, f32)>)>,
    pub curve_inks: [Color; 2],
    /// Audio in: per segment, whether it is still growing, its envelope ((beat, peak) points).
    pub audio: Vec<(bool, Vec<(f64, f32)>)>,
    pub audio_ink: Color,
}

/// A stretch of a chord take: capture beats `from` … `to`, its colour (none: off) and name, and
/// by note its other tones' colours (its top edge: the root's colour, then a gradient through
/// these, as the chord blocks' bars).
#[derive(Clone, Debug, PartialEq)]
pub struct ChordSpan {
    pub from: f64,
    pub to: f64,
    pub ink: Option<Color>,
    pub name: String,
    pub tones: Vec<Color>,
}

/// What the lane shows (see the module notes).
pub struct Lane<'a> {
    pub cap: &'a Capture,
    pub body: Body<'a>,
    /// The beats shown across (eased by the app while the capture grows).
    pub span: (f64, f64),
    pub region: Option<Region>,
    /// The beam head (capture beats): the newest point while capturing, the loop's playhead
    /// while previewing.
    pub head: Option<f64>,
    pub ink: Color,
    /// A quiet word at the right of the top strip ("pick a loop …").
    pub hint: Option<String>,
    /// An xy pad's two axes' names (across, up).
    pub legend: Option<(&'a str, &'a str)>,
    /// 0 … 1: faded in (and out as it closes).
    pub alpha: f32,
    /// Picks and handles are taken (the movement has stopped).
    pub pick: bool,
    /// While capturing: "ROLLING" and its reel at this angle, at the top strip's left (see
    /// `ui::rolling`; the recording lanes' takes, never the auto-automate lane).
    pub rolling: Option<f32>,
    /// The wheel moves the window (the events lane): whether it is scrolled back (its hint then
    /// "now ›", a press on it follows again). None: the wheel is not taken.
    pub scroll: Option<bool>,
    /// The events lane's resting look (see `app::events`): no ground, outline or rails, only a
    /// faint hairline through the middle with a tiny tick per bar; the beats and bars as usual
    /// while the pointer is over it or a pick or drag is under way. Its strips scale with its
    /// height (it is lower than [`HEIGHT`]), and it takes picks at any height.
    pub quiet: bool,
    /// Where the arrangement went round (capture beats).
    pub loops: Vec<f64>,
    /// The idle time left out.
    pub idle: Vec<IdleMark>,
    /// Whether the idle marks say how long it was (one lane of several that share them does).
    pub idle_words: bool,
    /// The region was picked by the app, not by hand: a press inside it picks anew (its handles
    /// are taken as ever).
    pub offered: bool,
}

/// The words a lane scrolled back shows in its hint's place.
pub const NOW: &str = "now ›";

#[derive(Clone, Copy, Debug, PartialEq)]
enum Drag {
    Pick { from: f64, bars: bool },
    Grip { grip: Grip, at0: f64 },
}

#[derive(Default)]
pub struct State {
    drag: Option<Drag>,
    hovered: bool,
    alt: bool,
}

pub fn view<'a, M: 'a>(lane: Lane<'a>, height: f32, on: impl Fn(LaneInput) -> M + 'a) -> Element<'a, M> {
    let e: Element<'a, LaneInput> = canvas::Canvas::new(lane).width(Length::Fill).height(height).into();
    e.map(on)
}

/// Where capture beat `at` is drawn across a lane `w` wide showing `span` (things placed over
/// the lane: the events lane's apply and cancel).
pub fn x_in(w: f32, span: (f64, f64), at: f64) -> f32 {
    let (x0, aw) = across(w);
    x0 + aa::x_of(at, span, aw)
}

/// The trace's area across (x from, width) in a lane `w` wide.
fn across(w: f32) -> (f32, f32) {
    (INSET_X, (w - 2.0 * INSET_X).max(1.0))
}

impl Lane<'_> {
    /// How much a quiet lane's strips are scaled (1: as usual).
    fn k(&self, h: f32) -> f32 {
        if self.quiet { (h / HEIGHT).clamp(0.1, 1.0) } else { 1.0 }
    }

    /// The edge strips' height in a lane `h` high.
    fn strip(&self, h: f32) -> f32 {
        STRIP * self.k(h)
    }

    /// The inner lane (top, height) in a lane `h` high.
    fn inner(&self, h: f32) -> (f32, f32) {
        let top = self.strip(h) + 3.0 * self.k(h);
        (top, (h - 2.0 * top).max(1.0))
    }

    fn x(&self, at: f64, w: f32) -> f32 {
        x_in(w, self.span, at)
    }

    fn at(&self, x: f32, w: f32) -> f64 {
        let (x0, aw) = across(w);
        aa::at_x(x - x0, self.span, aw)
    }

    /// Whether the pointer is on the hint's words at the bottom right ("now ›" while scrolled
    /// back).
    fn on_now(&self, cursor: mouse::Cursor, bounds: Rectangle) -> bool {
        cursor.position_in(bounds).is_some_and(|p| p.x >= self.hint_left(bounds.size()) && p.y >= bounds.height - self.strip(bounds.height) - 4.0)
    }

    /// How wide an idle mark's words are (points; none said: 0).
    fn idle_w(&self, m: &IdleMark) -> f32 {
        if self.idle_words { m.words().chars().count() as f32 * (theme::CAPTION - 3.0) * 0.56 + 8.0 } else { 0.0 }
    }

    /// The idle mark at `p` (lane points): on its strokes or its words, left of them.
    fn idle_at(&self, p: Point, size: Size) -> Option<usize> {
        self.idle.iter().position(|m| {
            let x = self.x(m.at, size.width);
            m.at >= self.span.0 && m.at <= self.span.1 && p.x <= x + IDLE_GRAB && p.x >= x - IDLE_GRAB - self.idle_w(m)
        })
    }

    /// What a press at `p` (lane points) takes.
    fn grab(&self, p: Point, size: Size) -> Drag {
        let at = self.at(p.x, size.width);
        if let Some(r) = self.region {
            let (xf, xt) = (self.x(r.from, size.width), self.x(r.to, size.width));
            if (p.x - xf).abs() <= HANDLE_GRAB && (p.x - xf).abs() <= (p.x - xt).abs() {
                return Drag::Grip { grip: Grip::Start, at0: at };
            }
            if (p.x - xt).abs() <= HANDLE_GRAB {
                return Drag::Grip { grip: Grip::End, at0: at };
            }
            let (top, ih) = self.inner(size.height);
            if !self.offered && p.x > xf && p.x < xt && p.y >= top - 2.0 && p.y <= top + ih + 2.0 {
                return Drag::Grip { grip: Grip::Body, at0: at };
            }
        }
        Drag::Pick { from: at, bars: p.y > size.height / 2.0 }
    }
}

impl canvas::Program<LaneInput> for Lane<'_> {
    type State = State;

    fn update(&self, state: &mut State, event: &Event, bounds: Rectangle, cursor: mouse::Cursor) -> Option<Action<LaneInput>> {
        let publish = |input| Some(Action::publish(input).and_capture());
        match event {
            Event::Keyboard(keyboard::Event::ModifiersChanged(m)) => {
                state.alt = m.alt();
                None
            }
            Event::Mouse(mouse::Event::WheelScrolled { delta }) if self.scroll.is_some() => {
                cursor.position_in(bounds)?;
                let (_, aw) = across(bounds.width);
                let per_px = (self.span.1 - self.span.0) / f64::from(aw);
                // A line: a sixteenth of the window (a bar of the events lane's sixteen).
                let d = match *delta {
                    mouse::ScrollDelta::Lines { x, y } => f64::from(x + y) * (self.span.1 - self.span.0) / 16.0,
                    mouse::ScrollDelta::Pixels { x, y } => f64::from(x + y) * per_px,
                };
                (d.abs() > 1e-9).then(|| Action::publish(LaneInput::Scroll(-d)).and_capture())
            }
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)) if self.scroll == Some(true) && self.on_now(cursor, bounds) => {
                publish(LaneInput::Now)
            }
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left))
                if cursor.position_in(bounds).is_some_and(|p| self.idle_at(p, bounds.size()).is_some()) =>
            {
                let i = self.idle_at(cursor.position_in(bounds)?, bounds.size())?;
                publish(LaneInput::Idle(i))
            }
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)) if self.pick && (self.quiet || bounds.height > HEIGHT * 0.8) => {
                let p = cursor.position_in(bounds)?;
                let d = self.grab(p, bounds.size());
                state.drag = Some(d);
                match d {
                    Drag::Pick { from, bars } => publish(LaneInput::Pick { a: from, b: from, bars }),
                    Drag::Grip { .. } => Some(Action::capture()),
                }
            }
            Event::Mouse(mouse::Event::CursorMoved { .. }) if state.drag.is_some() => {
                let p = cursor.position_from(bounds.position())?;
                let at = self.at(p.x, bounds.width);
                match state.drag? {
                    Drag::Pick { from, bars } => publish(LaneInput::Pick { a: from, b: at, bars }),
                    Drag::Grip { grip: Grip::Body, at0 } => publish(LaneInput::Grip { grip: Grip::Body, to: at - at0, free: state.alt }),
                    Drag::Grip { grip, .. } => publish(LaneInput::Grip { grip, to: at, free: state.alt }),
                }
            }
            Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)) if state.drag.is_some() => {
                state.drag = None;
                publish(LaneInput::Release)
            }
            Event::Mouse(mouse::Event::CursorMoved { .. } | mouse::Event::CursorLeft) => {
                let hovered = cursor.is_over(bounds) && bounds.height > 1.0;
                (hovered != state.hovered).then(|| {
                    state.hovered = hovered;
                    Action::publish(LaneInput::Hover(hovered))
                })
            }
            _ => None,
        }
    }

    fn draw(&self, state: &State, renderer: &Renderer, _theme: &Theme, bounds: Rectangle, cursor: mouse::Cursor) -> Vec<Geometry> {
        let mut f = Frame::new(renderer, bounds.size());
        if bounds.height < 2.0 || self.alpha <= 0.01 {
            return vec![f.into_geometry()];
        }
        // Quiet and at rest: the hairline alone (the markings while hovered or dragged).
        if self.quiet && !state.hovered && state.drag.is_none() {
            self.hairline(&mut f, bounds.size());
        } else {
            self.ground(&mut f, bounds.size());
            self.raster(&mut f, bounds.size());
        }
        if let Some(r) = self.region {
            self.loop_region(&mut f, bounds.size(), r, state.drag);
        }
        self.rounds(&mut f, bounds.size());
        match self.body {
            Body::Trace => self.traces(&mut f, bounds.size()),
            Body::Wave(w) => self.wave(&mut f, bounds.size(), w),
            Body::Notes(n) => self.notes(&mut f, bounds.size(), n),
            Body::Chords(c) => self.chords(&mut f, bounds.size(), c),
            Body::Events(e, cats) => self.events(&mut f, bounds.size(), e, cats),
        }
        let hot = cursor.position_in(bounds).and_then(|p| self.idle_at(p, bounds.size()));
        self.idle_marks(&mut f, bounds.size(), hot);
        self.words(&mut f, bounds.size());
        vec![f.into_geometry()]
    }

    fn mouse_interaction(&self, state: &State, bounds: Rectangle, cursor: mouse::Cursor) -> mouse::Interaction {
        if !self.pick {
            return mouse::Interaction::default();
        }
        match state.drag {
            Some(Drag::Grip { grip: Grip::Body, .. }) => return mouse::Interaction::Grabbing,
            Some(Drag::Grip { .. }) => return mouse::Interaction::ResizingHorizontally,
            Some(Drag::Pick { .. }) => return mouse::Interaction::Crosshair,
            None => {}
        }
        let Some(p) = cursor.position_in(bounds) else { return mouse::Interaction::default() };
        if self.scroll == Some(true) && self.on_now(cursor, bounds) {
            return mouse::Interaction::Pointer;
        }
        if self.idle_at(p, bounds.size()).is_some() {
            return mouse::Interaction::Pointer;
        }
        match self.grab(p, bounds.size()) {
            Drag::Grip { grip: Grip::Body, .. } => mouse::Interaction::Grab,
            Drag::Grip { .. } => mouse::Interaction::ResizingHorizontally,
            Drag::Pick { .. } => mouse::Interaction::Pointer,
        }
    }
}

fn line(w: f32, c: Color) -> Stroke<'static> {
    Stroke { line_cap: LineCap::Round, line_join: LineJoin::Round, ..Stroke::default().with_width(w).with_color(c) }
}

impl Lane<'_> {
    fn a(&self, c: Color) -> Color {
        fade(c, self.alpha)
    }

    /// A quiet lane at rest: a faint hairline through its middle, a tiny tick on it per bar.
    fn hairline(&self, f: &mut Frame, s: Size) {
        let (x0, aw) = across(s.width);
        let mid = (s.height / 2.0).round() + 0.5;
        f.stroke(&Path::line(Point::new(x0, mid), Point::new(x0 + aw, mid)), line(1.0, self.a(ink(18))));
        let c = self.cap;
        for t in aa::ticks(c, c.bar, self.span, aw).into_iter().filter(|t| t.at <= c.end().max(self.span.0) + 1e-9) {
            let x = self.x(t.at, s.width).round() + 0.5;
            f.stroke(&Path::line(Point::new(x, mid - 2.0), Point::new(x, mid + 2.0)), line(1.0, self.a(ink(34))));
        }
    }

    /// The scope's ground: a faint field, its outline (a quiet lane: neither), the inner lane's
    /// rails.
    fn ground(&self, f: &mut Frame, s: Size) {
        if !self.quiet {
            let outline = Path::rounded_rectangle(Point::new(0.5, 0.5), Size::new(s.width - 1.0, s.height - 1.0), 4.0.into());
            f.fill(&outline, self.a(theme::grid_field()));
            f.fill(&outline, self.a(ink(5)));
            f.stroke(&outline, line(1.0, self.a(ink(30))));
        }
        let (top, ih) = self.inner(s.height);
        let (x0, aw) = across(s.width);
        let dots = Stroke { line_dash: LineDash { segments: &[1.0, 3.0], offset: 0 }, ..line(1.0, self.a(ink(22))) };
        for y in [top, top + ih] {
            let y = y.round() + 0.5;
            f.stroke(&Path::line(Point::new(x0, y), Point::new(x0 + aw, y)), dots);
        }
        let mid = (top + ih / 2.0).round() + 0.5;
        let faint = Stroke { line_dash: LineDash { segments: &[1.0, 5.0], offset: 0 }, ..line(1.0, self.a(ink(12))) };
        f.stroke(&Path::line(Point::new(x0, mid), Point::new(x0 + aw, mid)), faint);
    }

    /// Where the arrangement went round: thin lines across the lane.
    fn rounds(&self, f: &mut Frame, s: Size) {
        let mut last = f32::NEG_INFINITY;
        for at in self.loops.iter().filter(|a| **a > self.span.0 && **a < self.span.1) {
            let x = self.x(*at, s.width).round() + 0.5;
            if x - last < LOOP_LEAST {
                continue;
            }
            last = x;
            f.stroke(&Path::line(Point::new(x, 1.0), Point::new(x, s.height - 1.0)), line(1.0, self.a(fade(theme::accent(), 0.6))));
        }
    }

    /// The idle time left out: two short strokes across the axis, how long it was left of them
    /// (`hot`: the one under the pointer, brighter).
    fn idle_marks(&self, f: &mut Frame, s: Size, hot: Option<usize>) {
        let mid = s.height / 2.0;
        let size = theme::CAPTION - 3.0;
        for (i, m) in self.idle.iter().enumerate().filter(|(_, m)| m.at >= self.span.0 && m.at <= self.span.1) {
            let c = self.a(if hot == Some(i) { theme::text() } else { theme::text_dim() });
            let x = self.x(m.at, s.width);
            let h = (s.height * 0.16).clamp(3.0, 6.0);
            for dx in [-1.5, 1.5] {
                f.stroke(&Path::line(Point::new(x + dx - 1.5, mid + h), Point::new(x + dx + 1.5, mid - h)), line(1.0, c));
            }
            if self.idle_words {
                // Over the hairline or the rail, clear of both.
                let y = mid - if self.quiet { 6.0 } else { 0.0 };
                label(f, &m.words(), Point::new(x - 6.0, y), size, c, Alignment::Right);
            }
        }
    }

    /// Beats along the top edge, bars along the bottom (their numbers while the song plays).
    fn raster(&self, f: &mut Frame, s: Size) {
        let (_, aw) = across(s.width);
        let c = self.cap;
        // Only what has been captured so far is ruled (the raster grows with time).
        let ruled = (self.span.0, c.end().max(self.span.0));
        // While "ROLLING" shows at the strip's left, the ticks keep clear of it.
        let clear = if self.rolling.is_some() { INSET_X + 2.0 + crate::ui::rolling::W + 4.0 } else { 0.0 };
        for t in aa::ticks(c, c.beat, self.span, aw).into_iter().filter(|t| t.at <= ruled.1 + 1e-9) {
            let x = self.x(t.at, s.width).round() + 0.5;
            if x < clear {
                continue;
            }
            let on_bar = ((t.n as f64 * c.beat) / c.bar - ((t.n as f64 * c.beat) / c.bar).round()).abs() < 1e-6;
            let (len, a) = if on_bar { (4.5, 70) } else { (3.0, 44) };
            f.stroke(&Path::line(Point::new(x, 1.5), Point::new(x, 1.5 + len)), line(1.0, self.a(ink(a))));
        }
        let px = f64::from(aw) / (self.span.1 - self.span.0).max(1e-9);
        let numbers = c.playing && c.bar * px >= 14.0;
        let step = aa::thin_step(c.bar, px);
        for t in aa::ticks(c, c.bar, self.span, aw).into_iter().filter(|t| t.at <= ruled.1 + 1e-9) {
            let x = self.x(t.at, s.width).round() + 0.5;
            // The hint sits on the bottom strip: no ticks through its words.
            if x >= self.hint_left(s) {
                continue;
            }
            let y = s.height - 1.5;
            f.stroke(&Path::line(Point::new(x, y), Point::new(x, y - 4.5)), line(1.0, self.a(ink(70))));
            // Every number would crowd: those of every 4th thinned step.
            if numbers && x + 14.0 < self.hint_left(s) && (t.n / step).rem_euclid(if c.bar * px * step as f64 >= 22.0 { 1 } else { 2 }) == 0 {
                let n = c.bar_number(t.at).to_string();
                label(f, &n, Point::new(x + 2.5, y - 4.0), theme::CAPTION - 3.0, self.a(theme::text_faint()), Alignment::Left);
            }
        }
    }

    /// The control's trace(s): each a soft bloom under a thin bright line, the beam head on top.
    fn traces(&self, f: &mut Frame, s: Size) {
        let (top, ih) = self.inner(s.height);
        let (x0, _) = across(s.width);
        let c = self.cap;
        // The end of what was captured (a loop picked past it holds the last value).
        let last = if self.pick { c.end() } else { self.head.unwrap_or_else(|| c.end()) }.max(self.span.0);
        let xe = self.x(last.min(self.span.1), s.width);
        let y = |v: f32| top + ih - v.clamp(0.0, 1.0) * ih;
        for k in (0..c.axes).rev() {
            let mut b = canvas::path::Builder::new();
            let n = ((xe - x0) * 2.0).max(2.0) as usize;
            for i in 0..=n {
                let x = x0 + (xe - x0) * i as f32 / n as f32;
                let p = Point::new(x, y(c.value_at(k, self.at(x, s.width))));
                if i == 0 { b.move_to(p) } else { b.line_to(p) }
            }
            let path = b.build();
            let ink = if k == 0 { self.ink } else { theme::text_dim() };
            if k == 0 {
                f.stroke(&path, line(5.0, self.a(fade(ink, 0.10 * theme::glow().max(0.6)))));
                f.stroke(&path, line(2.6, self.a(fade(ink, 0.22))));
                f.stroke(&path, line(1.25, self.a(ink)));
            } else {
                let dash = Stroke { line_dash: LineDash { segments: &[3.0, 2.5], offset: 0 }, ..line(1.0, self.a(fade(ink, 0.9))) };
                f.stroke(&path, dash);
            }
        }
        // The beam head: where the capture writes, or where the loop plays (a faint beam
        // through the lane with it).
        if let Some(h) = self.head {
            let x = self.x(h, s.width);
            if self.region.is_some() {
                let beam = Path::line(Point::new(x.round() + 0.5, top - 2.0), Point::new(x.round() + 0.5, top + ih + 2.0));
                f.stroke(&beam, line(3.0, self.a(fade(self.ink, 0.12))));
                f.stroke(&beam, line(1.0, self.a(fade(self.ink, 0.5))));
            }
            for k in 0..c.axes {
                let p = Point::new(x, y(c.value_at(k, h)));
                let ink = if k == 0 { self.ink } else { theme::text_dim() };
                f.fill(&Path::circle(p, 5.0), self.a(fade(ink, 0.16)));
                f.fill(&Path::circle(p, 2.6), self.a(fade(ink, 0.45)));
                f.fill(&Path::circle(p, 1.5), self.a(theme::glow_core(ink)));
            }
        }
    }

    /// The end of what is drawn of a take (capture beats): the head while recording.
    fn take_end(&self) -> f64 {
        if self.pick && self.region.is_some() { self.cap.end() } else { self.head.unwrap_or_else(|| self.cap.end()).max(self.cap.end()) }
    }

    /// The beam head of a take: a thin glowing line across the inner lane.
    fn beam(&self, f: &mut Frame, s: Size) {
        let Some(h) = self.head else { return };
        let (top, ih) = self.inner(s.height);
        let x = self.x(h, s.width).round() + 0.5;
        let beam = Path::line(Point::new(x, top - 2.0), Point::new(x, top + ih + 2.0));
        f.stroke(&beam, line(3.0, self.a(fade(self.ink, 0.14))));
        f.stroke(&beam, line(1.0, self.a(fade(self.ink, 0.7))));
        f.fill(&Path::circle(Point::new(x, top + ih / 2.0), 1.6), self.a(theme::glow_core(self.ink)));
    }

    /// An audio take: its peaks mirrored about the middle (a decibel scale, so quiet playing
    /// shows), a soft wash under a thin bright outline.
    fn wave(&self, f: &mut Frame, s: Size, w: &[(f64, f32)]) {
        let (top, ih) = self.inner(s.height);
        let mid = top + ih / 2.0;
        let end = self.take_end();
        // The loudest point per column of points.
        let mut cols: Vec<(f32, f32)> = Vec::new();
        for &(at, v) in w.iter().filter(|p| p.0 >= self.span.0 - 1e-9 && p.0 <= end + 1e-9) {
            let x = self.x(at, s.width).round();
            let db = if v > 0.0 { 20.0 * v.log10() } else { -120.0 };
            let h = ((db + 48.0) / 48.0).clamp(0.0, 1.0) * ih / 2.0;
            match cols.last_mut() {
                Some(c) if (c.0 - x).abs() < 0.5 => c.1 = c.1.max(h),
                _ => cols.push((x, h)),
            }
        }
        if cols.len() >= 2 {
            let mut b = canvas::path::Builder::new();
            b.move_to(Point::new(cols[0].0, mid - cols[0].1));
            for c in &cols[1..] {
                b.line_to(Point::new(c.0, mid - c.1));
            }
            for c in cols.iter().rev() {
                b.line_to(Point::new(c.0, mid + c.1));
            }
            b.close();
            let shape = b.build();
            f.fill(&shape, self.a(fade(self.ink, 0.20)));
            for sign in [-1.0f32, 1.0] {
                let mut e = canvas::path::Builder::new();
                for (i, c) in cols.iter().enumerate() {
                    let p = Point::new(c.0, mid + sign * c.1);
                    if i == 0 { e.move_to(p) } else { e.line_to(p) }
                }
                let edge = e.build();
                f.stroke(&edge, line(2.6, self.a(fade(self.ink, 0.16 * theme::glow().max(0.6)))));
                f.stroke(&edge, line(1.0, self.a(self.ink)));
            }
        }
        self.beam(f, s);
    }

    /// A piano roll take: each note a thin glowing bar at its pitch, the pitches fitted to what
    /// was played (an octave at least).
    fn notes(&self, f: &mut Frame, s: Size, notes: &[(f64, f64, u8)]) {
        let (top, ih) = self.inner(s.height);
        let end = self.take_end();
        if let (Some(lo), Some(hi)) = (notes.iter().map(|n| n.2).min(), notes.iter().map(|n| n.2).max()) {
            let (lo, hi) = (f32::from(lo), f32::from(hi));
            let room = (hi - lo + 1.0).max(12.0);
            let base = (lo + hi) / 2.0 - room / 2.0;
            let row = ih / room;
            let thick = (row * 0.6).clamp(1.2, 3.0);
            for &(a, b, p) in notes.iter().filter(|n| n.1 >= self.span.0 && n.0 <= end) {
                let y = top + ih - (f32::from(p) - base + 0.5) * row;
                let (x0, x1) = (self.x(a.max(self.span.0), s.width), self.x(b.min(end), s.width));
                let bar = Path::line(Point::new(x0, y), Point::new(x1.max(x0 + 1.5), y));
                f.stroke(&bar, line(thick + 3.0, self.a(fade(self.ink, 0.12 * theme::glow().max(0.6)))));
                f.stroke(&bar, line(thick, self.a(self.ink)));
                f.fill(&Path::circle(Point::new(x0, y), thick * 0.6), self.a(theme::glow_core(self.ink)));
            }
        }
        self.beam(f, s);
    }

    /// A chord take: each chord a block across the inner lane washed in its colour, a bright
    /// vector edge along its top and a tick at its start, its name where it fits; off a dotted
    /// empty stretch.
    fn chords(&self, f: &mut Frame, s: Size, spans: &[ChordSpan]) {
        self.chord_blocks(f, s, spans, 1.0);
        self.beam(f, s);
    }

    /// The events lane: each category kept, in its own quiet style, the beam on top.
    fn events(&self, f: &mut Frame, s: Size, e: &EventsBody, cats: [bool; 5]) {
        // Folded (more than one category on the lane), the chords' washes and the notes share
        // it quietly.
        let quiet = cats.iter().filter(|c| **c).count() > 1;
        if cats[0] {
            self.chord_blocks(f, s, &e.chords, if quiet { 0.5 } else { 1.0 });
        }
        if cats[4] {
            self.event_audio(f, s, &e.audio, e.audio_ink, quiet);
        }
        if cats[3] {
            self.event_notes(f, s, &e.notes, e.notes_ink, quiet);
        }
        self.event_curves(f, s, e, cats, quiet);
        self.beam(f, s);
    }

    /// Curves: a thin line each in its category's colour (one no row reads, dimmer and dashed).
    fn event_curves(&self, f: &mut Frame, s: Size, e: &EventsBody, cats: [bool; 5], quiet: bool) {
        let (top, ih) = self.inner(s.height);
        for (cat, dim, pts) in e.curves.iter().filter(|c| cats.get(c.0).copied().unwrap_or(false)) {
            let ink = if *cat == 1 { e.curve_inks[0] } else { e.curve_inks[1] };
            let mut b = canvas::path::Builder::new();
            for (i, &(at, v)) in pts.iter().enumerate() {
                let p = Point::new(self.x(at.clamp(self.span.0, self.span.1), s.width), top + ih - v.clamp(0.0, 1.0) * ih);
                if i == 0 { b.move_to(p) } else { b.line_to(p) }
            }
            let a = if quiet { 0.7 } else { 1.0 } * if *dim { 0.5 } else { 1.0 };
            let st = line(1.0, self.a(fade(ink, a)));
            let st = if *dim { Stroke { line_dash: LineDash { segments: &[2.0, 2.0], offset: 0 }, ..st } } else { st };
            f.stroke(&b.build(), st);
        }
    }

    /// Audio in: each segment a small envelope mirrored about the middle (a decibel scale, as
    /// a take's), a faint wash under a thin line; one still growing ends in a brighter tick.
    fn event_audio(&self, f: &mut Frame, s: Size, segs: &[(bool, Vec<(f64, f32)>)], ink: Color, quiet: bool) {
        let (top, ih) = self.inner(s.height);
        let mid = top + ih / 2.0;
        let a = if quiet { 0.75 } else { 1.0 };
        for (growing, pts) in segs {
            let cols: Vec<(f32, f32)> = pts
                .iter()
                .filter(|p| p.0 >= self.span.0 && p.0 <= self.span.1)
                .map(|&(at, v)| {
                    let db = if v > 0.0 { 20.0 * v.log10() } else { -120.0 };
                    (self.x(at, s.width), ((db + 48.0) / 48.0).clamp(0.04, 1.0) * ih / 2.0)
                })
                .collect();
            let (Some(first), Some(last)) = (cols.first(), cols.last()) else { continue };
            let mut b = canvas::path::Builder::new();
            b.move_to(Point::new(first.0, mid - first.1));
            for c in &cols[1..] {
                b.line_to(Point::new(c.0, mid - c.1));
            }
            for c in cols.iter().rev() {
                b.line_to(Point::new(c.0, mid + c.1));
            }
            b.close();
            f.fill(&b.build(), self.a(fade(ink, 0.16 * a)));
            for sign in [-1.0f32, 1.0] {
                let mut e = canvas::path::Builder::new();
                for (i, c) in cols.iter().enumerate() {
                    let p = Point::new(c.0, mid + sign * c.1);
                    if i == 0 { e.move_to(p) } else { e.line_to(p) }
                }
                f.stroke(&e.build(), line(1.0, self.a(fade(ink, 0.7 * a))));
            }
            if *growing {
                let x = last.0.round() + 0.5;
                f.stroke(&Path::line(Point::new(x, mid - last.1 - 2.0), Point::new(x, mid + last.1 + 2.0)), line(1.0, self.a(ink)));
            }
        }
    }

    /// Notes played in: thin bars at their pitches (fitted to what is shown, an octave at
    /// least), brighter the harder they were struck.
    fn event_notes(&self, f: &mut Frame, s: Size, notes: &[(f64, f64, u8, u8)], ink: Color, quiet: bool) {
        let (top, ih) = self.inner(s.height);
        let (Some(lo), Some(hi)) = (notes.iter().map(|n| n.2).min(), notes.iter().map(|n| n.2).max()) else { return };
        let (lo, hi) = (f32::from(lo), f32::from(hi));
        let room = (hi - lo + 1.0).max(12.0);
        let base = (lo + hi) / 2.0 - room / 2.0;
        let row = ih / room;
        let thick = (row * 0.6).clamp(1.0, if quiet { 1.6 } else { 2.6 });
        let a = if quiet { 0.75 } else { 1.0 };
        for &(x0, x1, p, v) in notes.iter().filter(|n| n.1 >= self.span.0 && n.0 <= self.span.1) {
            let y = top + ih - (f32::from(p) - base + 0.5) * row;
            let (xa, xb) = (self.x(x0.max(self.span.0), s.width), self.x(x1.min(self.span.1), s.width));
            let c = fade(ink, a * (0.45 + 0.55 * f32::from(v) / 127.0));
            f.stroke(&Path::line(Point::new(xa, y), Point::new(xb.max(xa + 1.5), y)), line(thick, self.a(c)));
        }
    }

    /// The chord blocks (see [`Self::chords`]).
    /// `wash`: how much of the usual wash under them (less where others share the lane).
    fn chord_blocks(&self, f: &mut Frame, s: Size, spans: &[ChordSpan], wash: f32) {
        let (top, ih) = self.inner(s.height);
        let end = self.take_end();
        let size = theme::CAPTION - 1.5;
        let wash = wash * if theme::is_dark() { 0.24 } else { 0.2 };
        for c in spans.iter().filter(|c| c.to > self.span.0 && c.from < end) {
            let (x0, x1) = (self.x(c.from.max(self.span.0), s.width), self.x(c.to.min(end), s.width));
            let w = (x1 - x0).max(1.0);
            let Some(ink) = c.ink else {
                let mid = (top + ih / 2.0).round() + 0.5;
                let dots = Stroke { line_dash: LineDash { segments: &[1.0, 2.5], offset: 0 }, ..line(1.0, self.a(ink(34))) };
                f.stroke(&Path::line(Point::new(x0 + 1.0, mid), Point::new(x1 - 1.0, mid)), dots);
                if w > 26.0 {
                    label(f, &c.name, Point::new(x0 + 4.0, top + 6.0), size, self.a(theme::text_faint()), Alignment::Left);
                }
                continue;
            };
            let body = Path::rectangle(Point::new(x0 + 0.5, top), Size::new((w - 1.0).max(1.0), ih));
            f.fill(&body, self.a(fade(ink, wash)));
            let edge = Path::line(Point::new(x0 + 0.5, top + 0.5), Point::new(x0 + w - 0.5, top + 0.5));
            f.stroke(&edge, line(3.0, self.a(fade(ink, 0.18 * theme::glow().max(0.6)))));
            // By note, wide enough: the second half of the edge goes through the other tones.
            match c.tones.as_slice() {
                [first, ..] if w >= 24.0 => {
                    let mid = x0 + w / 2.0;
                    f.stroke(&Path::line(Point::new(x0 + 0.5, top + 0.5), Point::new(mid, top + 0.5)), line(1.25, self.a(ink)));
                    let inks: Vec<Color> = std::iter::once(ink).chain(c.tones.iter().copied()).collect();
                    let mut g = canvas::gradient::Linear::new(Point::new(x0 + 0.5, 0.0), Point::new(x0 + w - 0.5, 0.0));
                    for (o, col) in theme::chord_bar_stops(&inks).into_iter().filter(|(o, _)| *o > 0.5) {
                        g = g.add_stop(o, self.a(col));
                    }
                    g = g.add_stop(0.5, self.a(*first));
                    let s = Stroke { style: canvas::Style::Gradient(g.into()), ..line(1.25, ink) };
                    f.stroke(&Path::line(Point::new(mid, top + 0.5), Point::new(x0 + w - 0.5, top + 0.5)), s);
                }
                _ => f.stroke(&edge, line(1.25, self.a(ink))),
            }
            let tick = Path::line(Point::new(x0.round() + 0.5, top), Point::new(x0.round() + 0.5, top + ih));
            f.stroke(&tick, line(1.0, self.a(fade(ink, 0.8))));
            if w > c.name.chars().count() as f32 * size * 0.6 + 8.0 {
                label(f, &c.name, Point::new(x0 + 4.0, top + ih / 2.0 + 1.0), size, self.a(theme::text()), Alignment::Left);
            }
        }
    }

    /// The loop: a quiet wash between its handles, the handles, its playhead.
    fn loop_region(&self, f: &mut Frame, s: Size, r: Region, drag: Option<Drag>) {
        let (top, ih) = self.inner(s.height);
        let (xf, xt) = (self.x(r.from, s.width), self.x(r.to, s.width));
        let body = Path::rectangle(Point::new(xf, 1.0), Size::new((xt - xf).max(1.0), s.height - 2.0));
        let held = matches!(drag, Some(Drag::Grip { grip: Grip::Body, .. }));
        let wash = match (held, theme::is_dark()) {
            (true, _) => 0.14,
            (false, true) => 0.10,
            (false, false) => 0.07,
        };
        f.fill(&body, self.a(fade(self.ink, wash)));
        // Its edges on the strip it was picked on: a brighter bracket.
        let strip = self.strip(s.height);
        let (y0, y1) = if r.unit >= self.cap.bar - 1e-9 { (s.height - strip, s.height - 1.0) } else { (1.0, strip) };
        f.stroke(&Path::line(Point::new(xf, y0 + (y1 - y0) / 2.0), Point::new(xt, y0 + (y1 - y0) / 2.0)), line(1.0, self.a(fade(self.ink, 0.35))));
        for (x, grip) in [(xf, Grip::Start), (xt, Grip::End)] {
            let x = x.round() + 0.5;
            let hot = matches!(drag, Some(Drag::Grip { grip: g, .. }) if g == grip);
            f.stroke(
                &Path::line(Point::new(x, 2.0), Point::new(x, s.height - 2.0)),
                line(1.0, self.a(fade(theme::text(), if hot { 0.85 } else { 0.45 }))),
            );
            // A grip on the handle's middle: a small rounded tab.
            let tab = Path::rounded_rectangle(Point::new(x - 2.0, top + ih / 2.0 - 5.0), Size::new(4.0, 10.0), 2.0.into());
            f.fill(&tab, self.a(if hot { theme::text() } else { theme::text_dim() }));
        }
    }

    /// The legend (an xy pad: each word with its line's swatch after it) at the top strip's
    /// right, the hint at the bottom strip's right.
    fn words(&self, f: &mut Frame, s: Size) {
        if let Some(a) = self.rolling {
            // At the top strip's left (the beat ticks keep clear of it, see `raster`).
            crate::ui::rolling::draw(f, Point::new(INSET_X + 2.0, STRIP / 2.0 + 2.5), a, self.alpha);
        }
        let size = theme::CAPTION - 3.0;
        let wide = |w: &str| w.chars().count() as f32 * size * 0.56;
        if let Some((x, y)) = self.legend {
            let mid = STRIP / 2.0 + 1.0;
            let mut right = s.width - INSET_X;
            let dash = Stroke { line_dash: LineDash { segments: &[2.0, 1.5], offset: 0 }, ..line(1.0, self.a(theme::text_dim())) };
            for (word, solid) in [(y, false), (x, true)] {
                let swatch = Path::line(Point::new(right - 9.0, mid), Point::new(right, mid));
                if solid {
                    f.stroke(&swatch, line(1.25, self.a(self.ink)));
                } else {
                    f.stroke(&swatch, dash);
                }
                label(f, word, Point::new(right - 12.0, mid), size, self.a(theme::text_faint()), Alignment::Right);
                right -= 12.0 + wide(word) + 10.0;
            }
        }
        if let Some(h) = &self.hint {
            // "now ›" reads as something to press: the dim text, not the faint.
            let c = if self.scroll == Some(true) { theme::text_dim() } else { theme::text_faint() };
            label(f, h, Point::new(s.width - INSET_X, s.height - self.strip(s.height) / 2.0 - 1.0), size, self.a(c), Alignment::Right);
        }
    }

    /// Where the hint begins (bar numbers keep clear of it).
    fn hint_left(&self, s: Size) -> f32 {
        let size = theme::CAPTION - 3.0;
        self.hint.as_ref().map_or(s.width, |h| s.width - INSET_X - h.chars().count() as f32 * size * 0.56 - 6.0)
    }
}
