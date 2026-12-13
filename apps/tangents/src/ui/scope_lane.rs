//! Auto-automate's lane (see `app::autoauto`, `model::autoauto`): a little oscilloscope under
//! the row of the control just moved, as wide as its panel.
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
    /// The pointer over the lane, or not.
    Hover(bool),
}

/// What the lane shows (see the module notes).
pub struct Lane<'a> {
    pub cap: &'a Capture,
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
}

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

/// The trace's area across (x from, width) in a lane `w` wide.
fn across(w: f32) -> (f32, f32) {
    (INSET_X, (w - 2.0 * INSET_X).max(1.0))
}

/// The inner lane (top, height) in a lane `h` high.
fn inner(h: f32) -> (f32, f32) {
    let top = STRIP + 3.0;
    (top, (h - 2.0 * top).max(1.0))
}

impl Lane<'_> {
    fn x(&self, at: f64, w: f32) -> f32 {
        let (x0, aw) = across(w);
        x0 + aa::x_of(at, self.span, aw)
    }

    fn at(&self, x: f32, w: f32) -> f64 {
        let (x0, aw) = across(w);
        aa::at_x(x - x0, self.span, aw)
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
            let (top, ih) = inner(size.height);
            if p.x > xf && p.x < xt && p.y >= top - 2.0 && p.y <= top + ih + 2.0 {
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
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)) if self.pick && bounds.height > HEIGHT * 0.8 => {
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

    fn draw(&self, state: &State, renderer: &Renderer, _theme: &Theme, bounds: Rectangle, _cursor: mouse::Cursor) -> Vec<Geometry> {
        let mut f = Frame::new(renderer, bounds.size());
        if bounds.height < 2.0 || self.alpha <= 0.01 {
            return vec![f.into_geometry()];
        }
        self.ground(&mut f, bounds.size());
        self.raster(&mut f, bounds.size());
        if let Some(r) = self.region {
            self.loop_region(&mut f, bounds.size(), r, state.drag);
        }
        self.traces(&mut f, bounds.size());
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

    /// The scope's ground: a faint field, its outline, the inner lane's rails.
    fn ground(&self, f: &mut Frame, s: Size) {
        let outline = Path::rounded_rectangle(Point::new(0.5, 0.5), Size::new(s.width - 1.0, s.height - 1.0), 4.0.into());
        f.fill(&outline, self.a(theme::grid_field()));
        f.fill(&outline, self.a(ink(5)));
        f.stroke(&outline, line(1.0, self.a(ink(30))));
        let (top, ih) = inner(s.height);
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

    /// Beats along the top edge, bars along the bottom (their numbers while the song plays).
    fn raster(&self, f: &mut Frame, s: Size) {
        let (_, aw) = across(s.width);
        let c = self.cap;
        // Only what has been captured so far is ruled (the raster grows with time).
        let ruled = (self.span.0, c.end().max(self.span.0));
        for t in aa::ticks(c, c.beat, self.span, aw).into_iter().filter(|t| t.at <= ruled.1 + 1e-9) {
            let x = self.x(t.at, s.width).round() + 0.5;
            let on_bar = ((t.n as f64 * c.beat) / c.bar - ((t.n as f64 * c.beat) / c.bar).round()).abs() < 1e-6;
            let (len, a) = if on_bar { (4.5, 70) } else { (3.0, 44) };
            f.stroke(&Path::line(Point::new(x, 1.5), Point::new(x, 1.5 + len)), line(1.0, self.a(ink(a))));
        }
        let px = f64::from(aw) / (self.span.1 - self.span.0).max(1e-9);
        let numbers = c.playing && c.bar * px >= 14.0;
        let step = aa::thin_step(c.bar, px);
        for t in aa::ticks(c, c.bar, self.span, aw).into_iter().filter(|t| t.at <= ruled.1 + 1e-9) {
            let x = self.x(t.at, s.width).round() + 0.5;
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
        let (top, ih) = inner(s.height);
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

    /// The loop: a quiet wash between its handles, the handles, its playhead.
    fn loop_region(&self, f: &mut Frame, s: Size, r: Region, drag: Option<Drag>) {
        let (top, ih) = inner(s.height);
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
        let (y0, y1) = if r.unit >= self.cap.bar - 1e-9 { (s.height - STRIP, s.height - 1.0) } else { (1.0, STRIP) };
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
            label(f, h, Point::new(s.width - INSET_X, s.height - STRIP / 2.0 - 1.0), size, self.a(theme::text_faint()), Alignment::Right);
        }
    }

    /// Where the hint begins (bar numbers keep clear of it).
    fn hint_left(&self, s: Size) -> f32 {
        let size = theme::CAPTION - 3.0;
        self.hint.as_ref().map_or(s.width, |h| s.width - INSET_X - h.chars().count() as f32 * size * 0.56 - 6.0)
    }
}
