//! tg-tune's two pads, side by side (stacked when the inspector is narrow), in tg-brick's family:
//! the same plate, puck, crosshair and mouse ([`crate::ui::brick::interact`]).
//!
//! "pitch": across `speed` (left "slow", right "instant"), up `strength` (bottom "loose", top
//! "locked"). Behind its puck, the last three seconds of pitch scroll by over the scale's tones
//! (the key's root a little brighter): what was sung a thin faint line, what comes out a bright
//! one in the track's ink, and between them, in signature red, the part the effect pulled.
//!
//! "voice": across `throat` (left "natural", right "synthetic"), up `glitch` (bottom "clean",
//! top "glitch"). Quiet: a few dots.
//!
//! Drawn uncached at most 30 times a second, and not at all while the effect is folded.

use crate::ui::brick::{State, draw_axes, draw_plate, draw_puck, field, interact, pointer, puck_at};
use crate::ui::piano_roll::label;
use crate::ui::theme::{self, white};
use crate::ui::xy::XyInput;
use iced::widget::canvas::{self, Action, Event, Frame, Geometry, Path, Stroke};
use iced::widget::text::Alignment;
use iced::{Color, Element, Point, Rectangle, Renderer, Theme, mouse};
use soundcraft_dsp::TuneReading;
use soundcraft_dsp::plugins::tune::{nearest_tone, retune_ms};

/// Frames of trace kept: three seconds at 30 a second.
pub const TRACE: usize = 90;
const FRAME_S: f32 = 1.0 / 30.0;
/// Semitones the trace shows, top to bottom.
const SPAN: f32 = 14.0;
/// The widest a pad gets; under [`MIN_SIDE`] side by side they stack.
pub const MAX_SIDE: f32 = 240.0;
pub const MIN_SIDE: f32 = 150.0;
pub const PAD_GAP: f32 = 8.0;

/// Which of the two pads.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Which {
    Pitch,
    Voice,
}

impl Which {
    /// The parameters across and up.
    pub fn ids(self) -> [&'static str; 2] {
        match self {
            Which::Pitch => ["speed", "strength"],
            Which::Voice => ["throat", "glitch"],
        }
    }
}

/// One frame of the trace: the pitch heard and sung (MIDI), NaN where unvoiced.
#[derive(Clone, Copy, Debug)]
pub struct Point2 {
    pub input: f32,
    pub output: f32,
}

const SILENT: Point2 = Point2 { input: f32::NAN, output: f32::NAN };

/// The trace as shown, stepped 30 times a second.
#[derive(Clone, Copy, Debug)]
pub struct Trace {
    pub slot: usize,
    /// Oldest first from `head`.
    points: [Point2; TRACE],
    head: usize,
    /// The latest reading (for the readout and the scale lines).
    pub reading: TuneReading,
    pending: Option<TuneReading>,
    since: f32,
    /// The pitch the view is centred on (it follows the voice, slowly).
    pub centre: Option<f32>,
}

impl Default for Trace {
    fn default() -> Self {
        Trace { slot: 0, points: [SILENT; TRACE], head: 0, reading: TuneReading::default(), pending: None, since: 0.0, centre: None }
    }
}

impl Trace {
    /// A fresh reading from the player (the latest of a frame stands).
    pub fn feed(&mut self, slot: usize, r: TuneReading) {
        if slot != self.slot {
            *self = Trace { slot, ..Trace::default() };
        }
        self.pending = Some(r);
        self.reading = r;
    }

    /// Moves the trace on by `dt` seconds: a frame each 1/30 s (unvoiced when nothing came).
    pub fn step(&mut self, dt: f32) {
        self.since += dt;
        if self.since < FRAME_S {
            return;
        }
        self.since = 0.0;
        let p = self.pending.take().map_or(SILENT, |r| Point2 { input: r.input.unwrap_or(f32::NAN), output: r.output.unwrap_or(f32::NAN) });
        if let Some(slot) = self.points.get_mut(self.head) {
            *slot = p;
        }
        self.head = (self.head + 1) % TRACE;
        if p.output.is_finite() {
            let c = self.centre.unwrap_or(p.output);
            self.centre = Some(c + (p.output - c) * 0.08);
        }
    }

    /// The frames, oldest first.
    pub fn points(&self) -> impl Iterator<Item = Point2> + '_ {
        (0..TRACE).filter_map(move |k| self.points.get((self.head + k) % TRACE).copied())
    }

    /// Anything voiced on screen (frames are needed while it scrolls off).
    pub fn live(&self) -> bool {
        self.pending.is_some() || self.points.iter().any(|p| p.output.is_finite())
    }
}

/// The readout: the note heard and how far off it is, "e3 +38 cents"; a dash while unvoiced.
pub fn note_text(r: &TuneReading) -> String {
    match r.input {
        Some(m) if m.is_finite() => {
            let n = m.round();
            let cents = ((m - n) * 100.0).round() as i32;
            let name = crate::model::scales::pitch_name(n.clamp(0.0, 127.0) as u8);
            format!("{name} {cents:+} cents")
        }
        _ => "–".into(),
    }
}

/// The pads' side and whether they stack, for an inspector card `inner` wide.
pub fn layout(inner: f32) -> (f32, bool) {
    let beside = (inner - PAD_GAP) / 2.0;
    if beside >= MIN_SIDE { (beside.min(MAX_SIDE), false) } else { (inner.clamp(1.0, MAX_SIDE), true) }
}

pub struct Pad {
    pub which: Which,
    pub x: f32,
    pub y: f32,
    pub ink: Color,
    /// The pitch pad's trace.
    pub trace: Option<Trace>,
    /// The key the trace's lines show: root and scale bits.
    pub key: (u8, u16),
    pub automated: bool,
}

pub fn view<'a, M: 'a>(pad: Pad, side: f32, on: impl Fn(XyInput) -> M + 'a) -> Element<'a, M> {
    let e: Element<'a, XyInput> = canvas::Canvas::new(pad).width(side).height(side).into();
    e.map(on)
}

/// The height of pitch `m` in a field `fl` centred on `centre`.
fn pitch_y(fl: Rectangle, centre: f32, m: f32) -> f32 {
    fl.y + fl.height * (0.5 - (m - centre) / SPAN)
}

impl Pad {
    fn trace(&self, f: &mut Frame, fl: Rectangle, t: &Trace) {
        let centre = t.centre.unwrap_or(57.0).round();
        let (root, mask) = self.key;
        let mask = if mask & 0xfff == 0 { 0xfff } else { mask & 0xfff };
        let lo = (centre - SPAN / 2.0).ceil() as i32;
        let hi = (centre + SPAN / 2.0).floor() as i32;
        let row_h = fl.height / SPAN;
        // The scale's tones; the root brighter and named.
        for k in lo..=hi {
            let pc = (k - i32::from(root % 12)).rem_euclid(12);
            if mask & (1 << pc) == 0 {
                continue;
            }
            let y = pitch_y(fl, centre, k as f32);
            let is_root = pc == 0;
            f.stroke(
                &Path::line(Point::new(fl.x, y), Point::new(fl.x + fl.width, y)),
                Stroke::default().with_width(1.0).with_color(white(if is_root { 30 } else { 13 })),
            );
            if is_root && row_h >= 7.0 {
                let name = crate::model::scales::pitch_name(k.clamp(0, 127) as u8);
                label(f, &name, Point::new(fl.x + 3.0, y - 5.0), theme::CAPTION - 2.0, theme::TEXT_FAINT, Alignment::Left);
            }
        }
        let dx = fl.width / (TRACE - 1) as f32;
        let inside = |m: f32| m.is_finite() && (m - centre).abs() <= SPAN / 2.0 + 0.5;
        let clamp_y = |y: f32| y.clamp(fl.y, fl.y + fl.height);
        let pts: Vec<Point2> = t.points().collect();
        let red = Stroke::default().with_width(dx.max(1.0)).with_color(theme::fade(theme::SIGNATURE, 0.55));
        for (i, p) in pts.iter().enumerate() {
            if inside(p.input) && inside(p.output) && (p.output - p.input).abs() > 0.03 {
                let x = fl.x + i as f32 * dx;
                f.stroke(
                    &Path::line(Point::new(x, clamp_y(pitch_y(fl, centre, p.input))), Point::new(x, clamp_y(pitch_y(fl, centre, p.output)))),
                    red,
                );
            }
        }
        let line = |f: &mut Frame, pick: fn(&Point2) -> f32, stroke: Stroke| {
            let path = Path::new(|b| {
                let mut drawing = false;
                for (i, p) in pts.iter().enumerate() {
                    let m = pick(p);
                    if !inside(m) {
                        drawing = false;
                        continue;
                    }
                    let at = Point::new(fl.x + i as f32 * dx, clamp_y(pitch_y(fl, centre, m)));
                    if drawing {
                        b.line_to(at);
                    } else {
                        b.move_to(at);
                        drawing = true;
                    }
                }
            });
            f.stroke(&path, stroke);
        };
        line(f, |p| p.input, Stroke::default().with_width(1.0).with_color(white(70)));
        line(f, |p| p.output, Stroke::default().with_width(2.0).with_color(theme::fade(self.ink, 0.95)));
    }

    /// The voice pad's quiet dots, a 5 by 5 grid.
    fn dots(f: &mut Frame, fl: Rectangle) {
        for i in 0..5 {
            for j in 0..5 {
                let p = Point::new(fl.x + fl.width * i as f32 / 4.0, fl.y + fl.height * j as f32 / 4.0);
                f.fill(&Path::circle(p, 1.0), white(if i == 2 && j == 2 { 40 } else { 18 }));
            }
        }
    }
}

impl canvas::Program<XyInput> for Pad {
    type State = State;

    fn update(&self, state: &mut State, event: &Event, bounds: Rectangle, cursor: mouse::Cursor) -> Option<Action<XyInput>> {
        interact(state, event, bounds, cursor, puck_at(bounds.size(), (self.x, self.y)))
    }

    fn draw(&self, state: &State, renderer: &Renderer, _theme: &Theme, bounds: Rectangle, _cursor: mouse::Cursor) -> Vec<Geometry> {
        let size = bounds.size();
        let mut f = Frame::new(renderer, size);
        let hot = state.hot();
        let fl = field(size);
        draw_plate(&mut f, size, hot);
        match self.which {
            Which::Pitch => {
                if let Some(t) = &self.trace {
                    self.trace(&mut f, fl, t);
                }
            }
            Which::Voice => Pad::dots(&mut f, fl),
        }
        draw_puck(&mut f, fl, puck_at(size, (self.x, self.y)), state, self.automated);
        let auto = if self.automated { " · auto" } else { "" };
        let values = hot.then(|| match self.which {
            Which::Pitch => (format!("{:.0} ms{auto}", retune_ms(self.x)), format!("{:.0}%", self.y * 100.0)),
            Which::Voice => (format!("{:.0}%{auto}", self.x * 100.0), format!("{:.0}%", self.y * 100.0)),
        });
        let words = match self.which {
            Which::Pitch => ["locked", "loose", "slow", "instant"],
            Which::Voice => ["glitch", "clean", "natural", "synthetic"],
        };
        draw_axes(&mut f, size, words, values.as_ref().map(|(a, b)| (a.as_str(), b.as_str())));
        vec![f.into_geometry()]
    }

    fn mouse_interaction(&self, state: &State, bounds: Rectangle, cursor: mouse::Cursor) -> mouse::Interaction {
        pointer(state, bounds, cursor)
    }
}

/// The scale tone the readout names as the target ("→ e3"), from the reading.
pub fn target_text(r: &TuneReading) -> Option<String> {
    let t = r.target.or_else(|| r.input.map(|m| nearest_tone(m, r.root, r.mask)))?;
    Some(crate::model::scales::pitch_name(t.clamp(0.0, 127.0) as u8))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_trace_scrolls_thirty_times_a_second_and_empties() {
        let mut t = Trace::default();
        let r = TuneReading { input: Some(52.4), output: Some(52.0), target: Some(52.0), root: 0, mask: 0xfff };
        t.feed(0, r);
        t.step(0.01);
        assert!(t.points().all(|p| p.output.is_nan()), "not a frame yet");
        t.step(0.03);
        assert_eq!(t.points().last().map(|p| p.output), Some(52.0));
        assert_eq!(t.centre, Some(52.0));
        assert!(t.live());
        for _ in 0..TRACE {
            t.step(FRAME_S);
        }
        assert!(!t.live(), "scrolled off");
        // Another slot starts afresh.
        t.feed(3, r);
        assert_eq!((t.slot, t.centre), (3, None));
    }

    #[test]
    fn the_readout_names_the_note_and_its_cents() {
        let r = TuneReading { input: Some(52.38), output: Some(52.0), target: Some(52.0), root: 0, mask: 0xfff };
        assert_eq!(note_text(&r), "e3 +38 cents");
        assert_eq!(target_text(&r).as_deref(), Some("e3"));
        let r = TuneReading { input: Some(56.8), ..r };
        assert_eq!(note_text(&r), "a3 -20 cents");
        assert_eq!(note_text(&TuneReading::default()), "–");
    }

    #[test]
    fn the_pads_sit_side_by_side_unless_the_inspector_is_narrow() {
        assert_eq!(layout(400.0), (196.0, false));
        assert_eq!(layout(600.0), (MAX_SIDE, false));
        let (side, stacked) = layout(280.0);
        assert!(stacked && side == MAX_SIDE);
        assert_eq!(layout(100.0), (100.0, true));
    }
}
