//! tg-basics' panel parts: the equalizer's graph, and the compressor's and modulation's pads
//! (in tg-brick's family: the same plate, puck and mouse; their curves and words in the pads'
//! helper ink, the compressor's live reduction in the track's).
//!
//! **The graph**: the response of the filters and the bands over 20 Hz … 20 kHz (log) and ±18
//! dB, a line in the track's ink over a faint octave grid. Each band on is a ring:
//! - drag it: frequency across, gain up (shift: finer); out of the graph (and let go): removed;
//! - the wheel over it, or alt-drag: its width (q);
//! - double-click it: back to its place at 0 dB;
//! - right-click it: removed (three stay);
//! - click where there is none: a bell there (five at most).
//!
//! Hovered or held, a band says what it is at the top ("2 · bell · 1.20 khz · +3.5 db · q 1.0").

use crate::ui::brick::{State, draw_axes, draw_plate, field, finish, interact, pointer, puck_at};
use crate::ui::piano_roll::label;
use crate::ui::theme::{self, ink};
use crate::ui::xy::XyInput;
use iced::keyboard;
use iced::widget::canvas::{self, Action, Event, Frame, Geometry, Path, Stroke};
use iced::widget::text::Alignment;
use iced::{Color, Element, Point, Rectangle, Renderer, Size, Theme, mouse};
use soundcraft_dsp::plugins::basics::{
    BANDS, BASICS_INFO, Band, MAX_GAIN, MIN_BANDS, MODS, TYPES, band_hz, band_travel, character, rate_hz, reduction, response_db, threshold,
};
use std::time::{Duration, Instant};

const RING_R: f32 = 5.0;
const DOUBLE_CLICK: Duration = Duration::from_millis(350);
/// How far out of the graph a dragged band is removed.
pub const OUT: f32 = 20.0;
/// The graph's inset (its field).
const INSET_X: f32 = 6.0;
const INSET_TOP: f32 = 16.0;
const INSET_BOTTOM: f32 = 13.0;

/// Which of the two pads.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Which {
    Comp,
    Mod,
}

impl Which {
    pub fn ids(self) -> [&'static str; 2] {
        match self {
            Which::Comp => ["comp_character", "comp_amount"],
            Which::Mod => ["mod_rate", "mod_depth"],
        }
    }

    pub fn reset(self) -> (f32, f32) {
        let d = |id: &str| BASICS_INFO.param(id).map_or(0.0, |p| p.default);
        let [a, b] = self.ids();
        (d(a), d(b))
    }

    pub fn name(self) -> &'static str {
        match self {
            Which::Comp => "compress",
            Which::Mod => "modulate",
        }
    }
}

/// A frequency as the panel writes it.
pub fn hz_text(hz: f32) -> String {
    if hz >= 1000.0 { format!("{:.2} khz", hz / 1000.0) } else { format!("{hz:.0} hz") }
}

/// The compressor's pad values: its ratio (and how it moves), its threshold.
pub fn comp_texts(x: f32, y: f32) -> (String, String) {
    let (ratio, att, _, _) = character(x);
    let across = format!("{ratio:.1}:1 · {att:.0} ms");
    let up = if y <= 0.0 { "off".to_string() } else { format!("{:.0} db", threshold(y)) };
    (across, up)
}

/// The modulation's pad values: its rate, its depth (or dry).
pub fn mod_texts(x: f32, y: f32) -> (String, String) {
    let hz = rate_hz(x);
    let across = if hz < 1.0 { format!("{hz:.2} hz") } else { format!("{hz:.1} hz") };
    let up = if y <= 0.0 { "dry".to_string() } else { format!("{:.0}%", y * 100.0) };
    (across, up)
}

/// A pad: the compressor's (its curve, and the reduction now) or the modulation's (its sweep).
pub struct Pad {
    pub which: Which,
    pub x: f32,
    pub y: f32,
    pub ink: Color,
    /// The compressor's reduction now, dB (positive).
    pub gr_db: f32,
    /// The modulation's type.
    pub kind: usize,
    pub automated: bool,
    /// Its automation's route, dot and the hand's trail (see `xy_path`).
    pub route: crate::ui::xy_path::Glide,
}

pub fn pad<'a, M: 'a>(pad: Pad, on: impl Fn(XyInput) -> M + 'a) -> Element<'a, M> {
    let e: Element<'a, XyInput> = canvas::Canvas::new(pad).width(iced::Length::Fill).height(iced::Length::Fill).into();
    e.map(on)
}

impl Pad {
    pub fn values(&self) -> (String, String) {
        match self.which {
            Which::Comp => comp_texts(self.x, self.y),
            Which::Mod => mod_texts(self.x, self.y),
        }
    }

    /// The transfer curve (input level across, output up, -48 … 0 dB), faint, and the
    /// reduction now: a bar down from the top right.
    fn comp(&self, f: &mut Frame, fl: Rectangle) {
        let (ratio, _, _, knee) = character(self.x);
        let t = threshold(self.y);
        let floor = -48.0;
        let at = |l: f32, o: f32| Point::new(fl.x + fl.width * (l - floor) / -floor, fl.y + fl.height * (o / floor));
        let path = Path::new(|b| {
            for i in 0..=48 {
                let l = floor + i as f32;
                let o = if self.y > 0.0 { l - reduction(l, t, ratio, knee) } else { l };
                if i == 0 { b.move_to(at(l, o)) } else { b.line_to(at(l, o)) }
            }
        });
        f.stroke(&path, Stroke::default().with_width(1.25).with_color(theme::pad_helper()));
        if self.gr_db > 0.05 {
            let h = fl.height * (self.gr_db / 24.0).min(1.0);
            let x = fl.x + fl.width - 3.0;
            f.fill_rectangle(Point::new(x, fl.y), Size::new(3.0, h), theme::fade(self.ink, 0.85));
            label(f, &format!("-{:.1}", self.gr_db), Point::new(x - 3.0, fl.y + 1.0), theme::CAPTION - 2.0, theme::text_dim(), Alignment::Right);
        }
    }

    /// The sweep: the two channels' (a quarter cycle apart), as tall as the depth.
    fn sweep(&self, f: &mut Frame, fl: Rectangle) {
        let cycles = 1.0 + 3.0 * self.x;
        let mid = fl.y + fl.height / 2.0;
        let amp = fl.height * 0.42 * self.y;
        for (c, alpha) in [(0.0f32, 1.0), (0.25, 0.5)] {
            let path = Path::new(|b| {
                let steps = 96;
                for i in 0..=steps {
                    let u = i as f32 / steps as f32;
                    let p = Point::new(fl.x + fl.width * u, mid - amp * ((u * cycles + c) * std::f32::consts::TAU).sin());
                    if i == 0 { b.move_to(p) } else { b.line_to(p) }
                }
            });
            f.stroke(&path, Stroke::default().with_width(1.0).with_color(theme::pad_helper_at(alpha)));
        }
        let name = MODS.get(self.kind).copied().unwrap_or("");
        label(f, name, Point::new(fl.x + 2.0, fl.y + 1.0), theme::CAPTION - 2.0, theme::pad_helper(), Alignment::Left);
    }
}

impl canvas::Program<XyInput> for Pad {
    type State = State;

    fn update(&self, state: &mut State, event: &Event, bounds: Rectangle, cursor: mouse::Cursor) -> Option<Action<XyInput>> {
        interact(state, event, bounds, cursor, puck_at(bounds.size(), (self.x, self.y)))
    }

    fn draw(&self, state: &State, renderer: &Renderer, _theme: &Theme, bounds: Rectangle, cursor: mouse::Cursor) -> Vec<Geometry> {
        let size = bounds.size();
        let mut f = Frame::new(renderer, size);
        let fl = field(size);
        draw_plate(&mut f, size, state.hot());
        match self.which {
            Which::Comp => self.comp(&mut f, fl),
            Which::Mod => self.sweep(&mut f, fl),
        }
        let words = match self.which {
            Which::Comp => ["more", "off", "gentle", "hard"],
            Which::Mod => ["deep", "dry", "slow", "fast"],
        };
        draw_axes(&mut f, size, words);
        finish(f, renderer, cursor.position_in(bounds), fl, puck_at(size, (self.x, self.y)), state, self.automated, &self.route, self.ink)
    }

    fn mouse_interaction(&self, state: &State, bounds: Rectangle, cursor: mouse::Cursor) -> mouse::Interaction {
        pointer(state, bounds, cursor, puck_at(bounds.size(), (self.x, self.y)))
    }
}

/// What the graph asks.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum EqInput {
    /// Band `n` picked up, dragged, let go, or reset (as a pad's puck: frequency across, gain
    /// up).
    Band(usize, XyInput),
    /// Band `n`'s width by this many steps (up narrower).
    Q(usize, f32),
    /// A new bell at this frequency travel and gain.
    Add(f32, f32),
    /// Band `n` removed.
    Remove(usize),
}

/// The graph as shown.
#[derive(Clone, Debug)]
pub struct Eq {
    /// Every parameter's value (sounding), by id.
    pub values: Vec<(&'static str, f32)>,
    /// The bands' handles as travel (frequency across, gain up as 0 … 1), where the panel has
    /// them (a drag's own place while dragged).
    pub handles: [(f32, f32); BANDS],
    pub ink: Color,
    pub sample_rate: f32,
    /// Bands with a lane.
    pub automated: [bool; BANDS],
}

#[derive(Default)]
pub struct EqState {
    hovered: Option<usize>,
    held: Option<usize>,
    /// Alt held at the press: the drag sets the width.
    width: bool,
    over: bool,
    out: bool,
    last: Point,
    last_press: Option<(Instant, Option<usize>)>,
    shift: bool,
    alt: bool,
    /// A press where there is no band (a click adds one when let go there).
    empty: Option<Point>,
}

pub fn eq<'a, M: 'a>(eq: Eq, on: impl Fn(EqInput) -> M + 'a) -> Element<'a, M> {
    let e: Element<'a, EqInput> = canvas::Canvas::new(eq).width(iced::Length::Fill).height(iced::Length::Fill).into();
    e.map(on)
}

/// The graph's faint grid in field `fl` of a canvas of `size`: octaves, ±6 and ±12 dB, 0 dB a
/// little stronger, and the frequencies' words under it (tg-match's graph draws it too).
pub fn eq_grid(f: &mut Frame, size: Size, fl: Rectangle) {
    let grid = Stroke::default().with_width(1.0).with_color(ink(14));
    let mut hz = 31.25f32;
    while hz < 20_000.0 {
        let x = (fl.x + fl.width * band_travel(hz)).round() + 0.5;
        f.stroke(&Path::line(Point::new(x, fl.y), Point::new(x, fl.y + fl.height)), grid);
        hz *= 2.0;
    }
    for db in [-12.0f32, -6.0, 0.0, 6.0, 12.0] {
        let y = (fl.y + fl.height * (1.0 - gain_travel(db))).round() + 0.5;
        let color = if db == 0.0 { ink(34) } else { ink(14) };
        f.stroke(&Path::line(Point::new(fl.x, y), Point::new(fl.x + fl.width, y)), Stroke::default().with_width(1.0).with_color(color));
    }
    let small = theme::CAPTION - 2.0;
    for (hz, word) in [(100.0f32, "100"), (1000.0, "1k"), (10_000.0, "10k")] {
        let x = fl.x + fl.width * band_travel(hz);
        label(f, word, Point::new(x, size.height - INSET_BOTTOM / 2.0), small, theme::text_faint(), Alignment::Center);
    }
}

/// The graph's field for a canvas of `size`.
pub fn eq_field(size: Size) -> Rectangle {
    Rectangle::new(
        Point::new(INSET_X, INSET_TOP),
        Size::new((size.width - 2.0 * INSET_X).max(1.0), (size.height - INSET_TOP - INSET_BOTTOM).max(1.0)),
    )
}

/// The point of travel `(x, y)` (gain as 0 … 1) in field `fl`.
fn at(fl: Rectangle, (x, y): (f32, f32)) -> Point {
    Point::new(fl.x + fl.width * x.clamp(0.0, 1.0), fl.y + fl.height * (1.0 - y.clamp(0.0, 1.0)))
}

/// The travel of a point of the field (gain as 0 … 1).
pub fn travel_of(fl: Rectangle, p: Point) -> (f32, f32) {
    (((p.x - fl.x) / fl.width).clamp(0.0, 1.0), (1.0 - (p.y - fl.y) / fl.height).clamp(0.0, 1.0))
}

/// A gain as travel, and back.
pub fn gain_travel(db: f32) -> f32 {
    (db + MAX_GAIN) / (2.0 * MAX_GAIN)
}

pub fn travel_gain(t: f32) -> f32 {
    t * 2.0 * MAX_GAIN - MAX_GAIN
}

impl Eq {
    fn get(&self, id: &str) -> f32 {
        self.values.iter().find(|(k, _)| *k == id).map_or_else(|| BASICS_INFO.param(id).map_or(0.0, |p| p.default), |(_, v)| *v)
    }

    pub fn band(&self, n: usize) -> Band {
        Band::of(&|id: &str| self.get(id), n)
    }

    /// The bands on.
    pub fn on(&self) -> usize {
        (0..BANDS).filter(|n| self.band(*n).on).count()
    }

    /// The band whose ring is under `p` (field coordinates of a canvas of `size`).
    fn band_at(&self, size: Size, p: Point) -> Option<usize> {
        let fl = eq_field(size);
        (0..BANDS)
            .filter(|n| self.band(*n).on)
            .min_by(|a, b| {
                let d = |n: usize| at(fl, self.handles[n]).distance(p);
                d(*a).total_cmp(&d(*b))
            })
            .filter(|n| at(fl, self.handles[*n]).distance(p) <= RING_R + 4.0)
    }

    /// What band `n` says while hovered or held.
    pub fn readout(&self, n: usize) -> String {
        let b = self.band(n);
        let hz = band_hz(self.handles[n].0);
        let gain = travel_gain(self.handles[n].1);
        format!("{} · {} · {} · {:+.1} db · q {:.1}", n + 1, TYPES[b.kind], hz_text(hz), gain, b.q)
    }
}

impl canvas::Program<EqInput> for Eq {
    type State = EqState;

    fn update(&self, s: &mut EqState, event: &Event, bounds: Rectangle, cursor: mouse::Cursor) -> Option<Action<EqInput>> {
        let publish = |i| Some(Action::publish(i).and_capture());
        let size = bounds.size();
        let fl = eq_field(size);
        match event {
            Event::Keyboard(keyboard::Event::ModifiersChanged(m)) => {
                s.shift = m.shift();
                s.alt = m.alt();
                None
            }
            Event::Mouse(mouse::Event::WheelScrolled { delta }) if cursor.is_over(bounds) => {
                let p = cursor.position_in(bounds)?;
                let n = self.band_at(size, p)?;
                let dy = match delta {
                    mouse::ScrollDelta::Lines { y, .. } => *y,
                    mouse::ScrollDelta::Pixels { y, .. } => *y / 20.0,
                };
                publish(EqInput::Q(n, dy))
            }
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Right)) if cursor.is_over(bounds) => {
                let p = cursor.position_in(bounds)?;
                let n = self.band_at(size, p)?;
                (self.on() > MIN_BANDS).then_some(())?;
                publish(EqInput::Remove(n))
            }
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)) => {
                let p = cursor.position_in(bounds)?;
                let n = self.band_at(size, p);
                let now = Instant::now();
                if let Some((t, m)) = s.last_press
                    && now.duration_since(t) < DOUBLE_CLICK
                    && m == n
                    && let Some(n) = n
                {
                    s.last_press = None;
                    return publish(EqInput::Band(n, XyInput::Reset));
                }
                s.last_press = Some((now, n));
                s.last = p;
                match n {
                    Some(n) => {
                        s.held = Some(n);
                        s.width = s.alt;
                        s.out = false;
                        if s.width {
                            return Some(Action::request_redraw().and_capture());
                        }
                        publish(EqInput::Band(n, XyInput::Begin(None)))
                    }
                    None => {
                        s.empty = Some(p);
                        Some(Action::request_redraw().and_capture())
                    }
                }
            }
            Event::Mouse(mouse::Event::CursorMoved { .. }) if s.held.is_some() => {
                let n = s.held?;
                let p = cursor.position_from(bounds.position())?;
                let (dx, dy) = (p.x - s.last.x, p.y - s.last.y);
                s.last = p;
                let outside = p.x < -OUT || p.y < -OUT || p.x > size.width + OUT || p.y > size.height + OUT;
                if outside != s.out {
                    s.out = outside;
                }
                if s.width {
                    return (dy != 0.0).then(|| Action::publish(EqInput::Q(n, -dy / 12.0)).and_capture());
                }
                if dx == 0.0 && dy == 0.0 {
                    return None;
                }
                publish(EqInput::Band(n, XyInput::Drag { dx: dx / fl.width, dy: dy / fl.height, fine: s.shift }))
            }
            Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)) => {
                if let Some(n) = s.held.take() {
                    let width = std::mem::take(&mut s.width);
                    if s.out && self.on() > MIN_BANDS {
                        s.out = false;
                        // Let go out of the graph: the drag ends (its undo step) and the band goes.
                        return Some(Action::publish(EqInput::Remove(n)).and_capture());
                    }
                    s.out = false;
                    if width {
                        return Some(Action::request_redraw().and_capture());
                    }
                    return publish(EqInput::Band(n, XyInput::End));
                }
                let from = s.empty.take()?;
                let p = cursor.position_in(bounds)?;
                if p.distance(from) > 4.0 || self.on() >= BANDS {
                    return Some(Action::request_redraw());
                }
                let (x, y) = travel_of(fl, p);
                publish(EqInput::Add(x, travel_gain(y)))
            }
            Event::Mouse(mouse::Event::CursorMoved { .. } | mouse::Event::CursorLeft) => {
                let over = cursor.is_over(bounds);
                let hovered = if over { cursor.position_in(bounds).and_then(|p| self.band_at(size, p)) } else { None };
                (hovered != s.hovered || over != s.over).then(|| {
                    s.hovered = hovered;
                    s.over = over;
                    Action::request_redraw()
                })
            }
            _ => None,
        }
    }

    fn draw(&self, s: &EqState, renderer: &Renderer, _theme: &Theme, bounds: Rectangle, _cursor: mouse::Cursor) -> Vec<Geometry> {
        let size = bounds.size();
        let mut f = Frame::new(renderer, size);
        let fl = eq_field(size);
        draw_plate(&mut f, size, s.over || s.held.is_some());
        eq_grid(&mut f, size, fl);
        let small = theme::CAPTION - 2.0;
        // The response.
        let n = (fl.width / 2.0).max(8.0) as usize;
        let freqs: Vec<f32> = (0..=n).map(|i| band_hz(i as f32 / n as f32)).collect();
        let curve = response_db(|id| self.get(id), &freqs, self.sample_rate);
        let line = Path::new(|b| {
            for (i, db) in curve.iter().enumerate() {
                let p = Point::new(
                    fl.x + fl.width * i as f32 / n as f32,
                    fl.y + fl.height * (1.0 - gain_travel(db.clamp(-MAX_GAIN - 2.0, MAX_GAIN + 2.0))),
                );
                let p = Point::new(p.x, p.y.clamp(fl.y - 4.0, fl.y + fl.height + 4.0));
                if i == 0 { b.move_to(p) } else { b.line_to(p) }
            }
        });
        f.stroke(&line, Stroke::default().with_width(1.5).with_color(self.ink));
        // The rings.
        for n in (0..BANDS).filter(|n| self.band(*n).on) {
            let p = at(fl, self.handles[n]);
            let lit = s.hovered == Some(n) || s.held == Some(n);
            let gone = s.held == Some(n) && s.out;
            let ring = Path::circle(p, RING_R);
            f.fill(&ring, theme::fade(theme::background(), 0.8));
            f.fill(&ring, theme::fade(theme::text(), if lit { 0.16 } else { 0.06 }));
            let alpha = if gone {
                0.25
            } else if lit {
                0.95
            } else {
                0.6
            };
            f.stroke(&ring, Stroke::default().with_width(1.25).with_color(theme::fade(theme::text(), alpha)));
            if self.automated[n] {
                f.fill(&Path::circle(p, 1.5), theme::accent());
            }
        }
        let shown = s.held.or(s.hovered);
        let words = match shown {
            Some(n) if s.held == Some(n) && s.out && self.on() > MIN_BANDS => "let go to remove".to_string(),
            Some(n) => self.readout(n),
            None => String::new(),
        };
        if !words.is_empty() {
            label(&mut f, &words, Point::new(fl.x + 2.0, INSET_TOP / 2.0), small, theme::text_dim(), Alignment::Left);
        }
        vec![f.into_geometry()]
    }

    fn mouse_interaction(&self, s: &EqState, bounds: Rectangle, cursor: mouse::Cursor) -> mouse::Interaction {
        if s.held.is_some() {
            mouse::Interaction::Grabbing
        } else if s.hovered.is_some() {
            mouse::Interaction::Grab
        } else if cursor.is_over(bounds) {
            mouse::Interaction::Crosshair
        } else {
            mouse::Interaction::default()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_readouts_name_the_values() {
        assert_eq!(comp_texts(0.0, 0.0), ("2.0:1 · 30 ms".to_string(), "off".to_string()));
        assert_eq!(comp_texts(1.0, 0.5).1, "-18 db");
        assert_eq!(mod_texts(0.0, 0.0), ("0.05 hz".to_string(), "dry".to_string()));
        assert_eq!(hz_text(1200.0), "1.20 khz");
        assert!((travel_gain(gain_travel(7.5)) - 7.5).abs() < 1e-5);
    }
}
