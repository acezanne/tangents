//! An audio track's lane: its file's waveform on the shared time grid, as thin and quiet as the
//! canvas' shapes. A loop draws every repetition (the first full strength, the repeats dimmer,
//! a faint line where each begins); a one-shot draws its one region at its true length, dimmer
//! past the arrangement's end, where it is cut. Onsets are faint ticks. A file that is missing
//! leaves only a dashed outline. A one-shot can be dragged along time.
//!
//! The waveform comes from the engine's peak pyramid for the file (made when it is decoded), so
//! drawing is a lookup of one min/max per couple of points at any zoom. No text is drawn here:
//! every lane has layers of its own all the same (see the drum grid's note on shared caches).

use crate::model::viewport::GUTTER;
use crate::ui::piano_roll::Layer;
use crate::ui::theme::{self, fade};
use crate::ui::timeline::{self, Head, Time};
use iced::keyboard;
use iced::widget::canvas::{self, Action, Event, Frame, Geometry, LineDash, Path, Stroke};
use iced::{Color, Point, Rectangle, Renderer, Size, Theme, mouse};
use soundcraft_engine::model::SourceAudio;
use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::sync::Arc;

/// The lane's height, and folded.
pub const LANE_H: f32 = 64.0;
pub const FOLDED_H: f32 = 22.0;
/// Points per waveform column.
const COLUMN: f32 = 1.5;

/// Pointer input on a lane.
#[derive(Debug, Clone)]
pub enum AudioInput {
    Press { at: Point },
    /// `free`: alt held (no snapping).
    Drag { at: Point, free: bool },
    Release,
    Wheel { at: Point, dx: f32, dy: f32, zoom: bool },
}

#[derive(Default)]
pub struct Caches {
    pub wave: Layer,
}

pub struct AudioLane<'a> {
    /// The file's audio (none: missing).
    pub audio: Option<Arc<SourceAudio>>,
    pub frames: i64,
    /// The clips: (start, length) in ticks.
    pub clips: &'a [(i64, i64)],
    /// Ticks the whole file spans as it plays (a loop's length; a one-shot's clip).
    pub span: i64,
    pub looped: bool,
    /// Onsets, frames into the file.
    pub onsets: &'a [usize],
    pub color: Color,
    pub muted: bool,
    pub time: Time,
    pub head: Head,
    pub collapsed: bool,
    /// Its own layers (none yet: drawn afresh, never another lane's).
    pub caches: Option<&'a Caches>,
}

#[derive(Default)]
pub struct Pointer {
    pressed: bool,
    free: bool,
    zoom: bool,
    over: bool,
}

impl AudioLane<'_> {
    /// Whether `x` is over the (one-shot's) region.
    fn on_region(&self, x: f32) -> bool {
        let vp = &self.time.vp;
        !self.looped && self.clips.first().is_some_and(|&(a, len)| x >= vp.x_of(a) && x <= vp.x_of(a + len) && x >= GUTTER)
    }

    fn draw_wave(&self, f: &mut Frame, size: Size) {
        let h = size.height;
        let area = timeline::body(size.width, 0.0, h);
        let vp = &self.time.vp;
        let end_x = vp.x_of(self.time.total);
        let mid = h / 2.0;
        let half = (h / 2.0 - if self.collapsed { 2.0 } else { 5.0 }).max(2.0);
        let base = if self.muted { 0.45 } else { 1.0 };
        f.with_clip(area, |f| {
            timeline::grid(f, &self.time, 0.0, h, size.width);
            let Some(&(first, _)) = self.clips.first() else { return };
            let last = self.clips.last().map_or(first, |&(a, l)| a + l);
            // The region (or the loop's whole run): a faint wash and a hairline frame.
            let (x0, x1) = (vp.x_of(first), vp.x_of(last));
            let band = Rectangle { x: x0 + 0.5, y: 1.5, width: (x1 - x0 - 1.0).max(1.0), height: h - 3.0 };
            let outline = Path::rounded_rectangle(band.position(), band.size(), 3.0.into());
            match &self.audio {
                None => {
                    let dash = Stroke { line_dash: LineDash { segments: &[3.0, 3.0], offset: 0 }, ..Stroke::default().with_width(1.0).with_color(fade(self.color, 0.45 * base)) };
                    f.stroke(&outline, dash);
                    return;
                }
                Some(_) => {
                    f.fill(&outline, fade(self.color, 0.05 * base));
                    f.stroke(&outline, Stroke::default().with_width(theme::HAIR * 2.0).with_color(fade(self.color, 0.22 * base)));
                }
            }
            let gain = self.gain();
            for (i, &(a, len)) in self.clips.iter().enumerate() {
                let strength = base * if i == 0 || !self.looped { 1.0 } else { 0.5 };
                if self.looped && i > 0 {
                    timeline::hair_v(f, vp.x_of(a), 3.0, h - 3.0, fade(self.color, 0.35 * base));
                }
                // A one-shot past the arrangement's end: dimmer, cut where the grid stops.
                let cut = (!self.looped && vp.x_of(a + len) > end_x).then_some(end_x);
                self.draw_clip(f, (a, len), (mid, half * gain), strength, cut);
            }
        });
        timeline::gutter(f, 0.0, h);
    }

    /// The waveform's scale: louder than full scale never, a quiet file up to four times.
    fn gain(&self) -> f32 {
        let Some(audio) = &self.audio else { return 1.0 };
        let mut peak = 0.0f32;
        for (ch, p) in audio.peaks.iter().enumerate().take(2) {
            let samples = audio.channel(ch).unwrap_or(&[]);
            let (lo, hi) = p.minmax(samples, 0, samples.len());
            peak = peak.max(lo.abs()).max(hi.abs());
        }
        if peak <= 1e-4 { 1.0 } else { (0.92 / peak).min(4.0) }
    }

    /// One clip's waveform from tick `a`, `len` long: a faint filled envelope and its thin
    /// luminous edges, `strength` of full. Past `cut` (an x) it is drawn dimmer. Its parts are
    /// drawn as separate paths (no nested clips: iced's nested clip regions misplace paths).
    fn draw_clip(&self, f: &mut Frame, (a, len): (i64, i64), (mid, half): (f32, f32), strength: f32, cut: Option<f32>) {
        let vp = &self.time.vp;
        let (x0, x1) = (vp.x_of(a).max(GUTTER), vp.x_of(a + len).min(f.width() + GUTTER));
        // (Inside the body's clip the frame is the body: its right edge is at its width + the gutter.)
        match cut {
            Some(cx) if cx < x1 => {
                self.draw_part(f, a, (x0, cx.max(x0)), (mid, half), strength);
                self.draw_part(f, a, (cx.max(x0), x1), (mid, half), strength * 0.3);
            }
            _ => self.draw_part(f, a, (x0, x1), (mid, half), strength),
        }
    }

    /// The waveform of the clip starting at tick `a` between `x0` and `x1`.
    fn draw_part(&self, f: &mut Frame, a: i64, (x0, x1): (f32, f32), (mid, half): (f32, f32), k: f32) {
        let Some(audio) = &self.audio else { return };
        let vp = &self.time.vp;
        if x1 - x0 < 1.0 || self.span <= 0 || self.frames <= 0 {
            return;
        }
        let cols = ((x1 - x0) / COLUMN).ceil().max(1.0) as usize;
        // Frames per point, and the frame at x0.
        let fpx = self.frames as f64 / f64::from(vp.width_of(self.span).max(1e-3));
        let start = f64::from(x0 - vp.x_of(a)) * fpx;
        let step = f64::from(COLUMN) * fpx;
        let mut spans: Vec<Option<(f32, f32)>> = vec![None; cols];
        for (ch, p) in audio.peaks.iter().enumerate().take(2) {
            let samples = audio.channel(ch).unwrap_or(&[]);
            for (s, got) in spans.iter_mut().zip(p.spans(samples, start, step, 0.0, cols)) {
                *s = match (*s, got) {
                    (Some((a, b)), Some((c, d))) => Some((a.min(c), b.max(d))),
                    (x, y) => x.or(y),
                };
            }
        }
        let points: Vec<(f32, f32, f32)> = spans
            .iter()
            .enumerate()
            .filter_map(|(c, s)| s.map(|(lo, hi)| ((x0 + c as f32 * COLUMN).min(x1), mid - hi.clamp(-1.0, 1.0) * half, mid - lo.clamp(-1.0, 1.0) * half)))
            .collect();
        if points.len() < 2 {
            return;
        }
        let envelope = Path::new(|b| {
            b.move_to(Point::new(points[0].0, points[0].1));
            for p in &points[1..] {
                b.line_to(Point::new(p.0, p.1));
            }
            for p in points.iter().rev() {
                b.line_to(Point::new(p.0, p.2));
            }
            b.close();
        });
        let edge = |top: bool| {
            Path::new(|b| {
                let y = |p: &(f32, f32, f32)| if top { p.1 } else { p.2 };
                b.move_to(Point::new(points[0].0, y(&points[0])));
                for p in &points[1..] {
                    b.line_to(Point::new(p.0, y(p)));
                }
            })
        };
        f.fill(&envelope, fade(self.color, 0.13 * k));
        let s = Stroke::default().with_width(0.8).with_color(fade(self.color, 0.72 * k));
        f.stroke(&edge(true), s);
        f.stroke(&edge(false), s);
        if !self.collapsed {
            for &o in self.onsets {
                let x = vp.x_of(a) + (o as f64 / fpx) as f32;
                if x >= x0 && x <= x1 {
                    timeline::hair_v(f, x, mid - half - 3.0, mid - half, fade(self.color, 0.5 * k));
                }
            }
        }
    }
}

impl canvas::Program<AudioInput> for AudioLane<'_> {
    type State = Pointer;

    fn update(&self, state: &mut Pointer, event: &Event, bounds: Rectangle, cursor: mouse::Cursor) -> Option<Action<AudioInput>> {
        let at = cursor.position_in(bounds);
        match event {
            Event::Keyboard(keyboard::Event::ModifiersChanged(m)) => {
                state.zoom = m.command() || m.control();
                state.free = m.alt();
                None
            }
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)) => {
                let at = at.filter(|p| p.x <= timeline::right(bounds.width))?;
                state.pressed = true;
                Some(Action::publish(AudioInput::Press { at }).and_capture())
            }
            Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)) if state.pressed => {
                state.pressed = false;
                Some(Action::publish(AudioInput::Release).and_capture())
            }
            Event::Mouse(mouse::Event::CursorMoved { .. }) if state.pressed => {
                let p = cursor.position()?;
                Some(Action::publish(AudioInput::Drag { at: Point::new(p.x - bounds.x, p.y - bounds.y), free: state.free }).and_capture())
            }
            Event::Mouse(mouse::Event::CursorMoved { .. } | mouse::Event::CursorLeft) => {
                let over = at.is_some_and(|p| self.on_region(p.x));
                (over != state.over).then(|| {
                    state.over = over;
                    Action::request_redraw()
                })
            }
            Event::Mouse(mouse::Event::WheelScrolled { delta }) => {
                let at = at?;
                let (dx, dy) = match *delta {
                    mouse::ScrollDelta::Lines { x, y } => (-x * 16.0, -y * 16.0),
                    mouse::ScrollDelta::Pixels { x, y } => (-x, -y),
                };
                Some(Action::publish(AudioInput::Wheel { at, dx, dy, zoom: state.zoom }).and_capture())
            }
            _ => None,
        }
    }

    fn draw(&self, _state: &Pointer, renderer: &Renderer, _theme: &Theme, bounds: Rectangle, _cursor: mouse::Cursor) -> Vec<Geometry> {
        let size = bounds.size();
        let mut h = DefaultHasher::new();
        size.width.to_bits().hash(&mut h);
        size.height.to_bits().hash(&mut h);
        self.time.hash_into(&mut h);
        (self.clips, self.span, self.frames, self.looped, self.muted, self.collapsed, self.onsets.len()).hash(&mut h);
        self.audio.as_ref().map(|a| Arc::as_ptr(a) as usize).hash(&mut h);
        [self.color.r, self.color.g, self.color.b].map(f32::to_bits).hash(&mut h);
        let key = h.finish();
        let wave = match self.caches {
            Some(c) => c.wave.draw(renderer, size, key, |f| self.draw_wave(f, size)),
            None => {
                let mut f = Frame::new(renderer, size);
                self.draw_wave(&mut f, size);
                f.into_geometry()
            }
        };
        let mut live = Frame::new(renderer, size);
        timeline::playhead(&mut live, &self.time, Head { marker: false, ..self.head }, (0.0, size.height), size.width);
        vec![wave, live.into_geometry()]
    }

    fn mouse_interaction(&self, state: &Pointer, _bounds: Rectangle, _cursor: mouse::Cursor) -> mouse::Interaction {
        match (state.pressed, state.over) {
            (true, true) => mouse::Interaction::Grabbing,
            (false, true) => mouse::Interaction::Grab,
            _ => mouse::Interaction::default(),
        }
    }
}

/// A lane's height.
pub fn height(collapsed: bool) -> f32 {
    if collapsed { FOLDED_H } else { LANE_H }
}
