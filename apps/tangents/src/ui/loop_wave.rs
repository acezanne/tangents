//! The loop dialog's waveform (see `app::loop_dialog`): the file (or the part of it in view) in
//! the audio lanes' thin line style, its transients as faint ticks along the top, the chosen
//! range lit with a handle at each end. A handle is dragged (it snaps to a transient unless alt
//! is held, as elsewhere in the app); a press away from both moves the nearer one there. The
//! wheel scrolls through a long file; with ⌘ (ctrl) it zooms about the pointer.

use crate::model::loop_pick::Onset;
use crate::ui::theme::{self, fade};
use crate::ui::timeline;
use iced::keyboard;
use iced::widget::canvas::{self, Action, Event, Frame, Geometry, Path, Stroke};
use iced::{Point, Rectangle, Renderer, Size, Theme, mouse};
use soundcraft_engine::model::SourceAudio;

/// Points per waveform column, and a handle's reach either side.
const COLUMN: f32 = 1.5;
const REACH: f32 = 6.0;

/// Pointer input on the waveform: frames of the file.
#[derive(Debug, Clone, PartialEq)]
pub enum WaveInput {
    /// A handle (the start's, or the end's) taken to `frame`; `fpp` frames a point (for the
    /// snap's reach); `free`: alt held (no snapping).
    Move {
        start: bool,
        frame: i64,
        fpp: f64,
        free: bool,
    },
    Release,
    /// The wheel at `frame`: `dy` lines (up positive); `zoom`: ⌘ / ctrl held.
    Wheel {
        frame: i64,
        dy: f32,
        zoom: bool,
    },
}

#[derive(Default)]
pub struct Pointer {
    held: Option<bool>,
    free: bool,
    zoom: bool,
}

pub struct LoopWave<'a> {
    pub audio: Option<&'a SourceAudio>,
    pub frames: i64,
    /// The frames in view: the first, how many.
    pub view: (i64, i64),
    pub range: (i64, i64),
    pub onsets: &'a [Onset],
}

impl LoopWave<'_> {
    fn fpp(&self, width: f32) -> f64 {
        self.view.1.max(1) as f64 / f64::from(width.max(1.0))
    }

    fn x_of(&self, frame: i64, width: f32) -> f32 {
        ((frame - self.view.0) as f64 / self.fpp(width)) as f32
    }

    fn frame_at(&self, x: f32, width: f32) -> i64 {
        (self.view.0 + (f64::from(x) * self.fpp(width)).round() as i64).clamp(0, self.frames.max(0))
    }

    /// The handle under `x` (or nearer it, `near`): the start's or the end's.
    fn handle_at(&self, x: f32, width: f32, near: bool) -> Option<bool> {
        let (a, b) = (self.x_of(self.range.0, width), self.x_of(self.range.1, width));
        let (da, db) = ((x - a).abs(), (x - b).abs());
        if da <= REACH && da <= db {
            Some(true)
        } else if db <= REACH {
            Some(false)
        } else {
            near.then_some(da < db)
        }
    }

    fn draw_wave(&self, f: &mut Frame, size: Size) {
        let Some(audio) = self.audio else { return };
        let (mid, half) = (size.height / 2.0, size.height / 2.0 - 8.0);
        let ink = theme::text_dim();
        let cols = (size.width / COLUMN).ceil().max(1.0) as usize;
        let step = f64::from(COLUMN) * self.fpp(size.width);
        let mut spans: Vec<Option<(f32, f32)>> = vec![None; cols];
        for (ch, p) in audio.peaks.iter().enumerate().take(2) {
            let samples = audio.channel(ch).unwrap_or(&[]);
            for (s, got) in spans.iter_mut().zip(p.spans(samples, self.view.0 as f64, step, 0.0, cols)) {
                *s = match (*s, got) {
                    (Some((a, b)), Some((c, d))) => Some((a.min(c), b.max(d))),
                    (x, y) => x.or(y),
                };
            }
        }
        let points: Vec<(f32, f32, f32)> = spans
            .iter()
            .enumerate()
            .filter_map(|(c, s)| s.map(|(lo, hi)| (c as f32 * COLUMN, mid - hi.clamp(-1.0, 1.0) * half, mid - lo.clamp(-1.0, 1.0) * half)))
            .collect();
        if points.len() >= 2 {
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
            f.fill(&envelope, fade(ink, 0.12));
            let s = Stroke::default().with_width(0.8).with_color(fade(ink, 0.7));
            for top in [true, false] {
                f.stroke(
                    &Path::new(|b| {
                        let y = |p: &(f32, f32, f32)| if top { p.1 } else { p.2 };
                        b.move_to(Point::new(points[0].0, y(&points[0])));
                        for p in &points[1..] {
                            b.line_to(Point::new(p.0, y(p)));
                        }
                    }),
                    s,
                );
            }
        }
        // The transients: faint ticks along the top, stronger ones a little taller.
        let top = self.onsets.iter().map(|o| o.level).fold(0.0f32, f32::max).max(1e-6);
        for o in self.onsets {
            let x = self.x_of(o.at, size.width);
            if (0.0..=size.width).contains(&x) {
                let h = 3.0 + 4.0 * (o.level / top);
                timeline::hair_v(f, x, 0.0, h, fade(theme::text(), 0.35));
            }
        }
        // The range: lit, its ends as handles.
        let (a, b) = (self.x_of(self.range.0, size.width), self.x_of(self.range.1, size.width));
        let (a0, b0) = (a.max(0.0), b.min(size.width));
        if b0 > a0 {
            f.fill_rectangle(Point::new(a0, 0.0), Size::new(b0 - a0, size.height), fade(theme::accent(), 0.10));
        }
        for x in [a, b] {
            if (-1.0..=size.width + 1.0).contains(&x) {
                f.fill_rectangle(Point::new(x - 0.5, 0.0), Size::new(1.0, size.height), fade(theme::accent(), 0.9));
                f.fill_rectangle(Point::new(x - 2.5, size.height - 10.0), Size::new(5.0, 10.0), fade(theme::accent(), 0.6));
            }
        }
    }
}

impl canvas::Program<WaveInput> for LoopWave<'_> {
    type State = Pointer;

    fn update(&self, state: &mut Pointer, event: &Event, bounds: Rectangle, cursor: mouse::Cursor) -> Option<Action<WaveInput>> {
        let w = bounds.width;
        match event {
            Event::Keyboard(keyboard::Event::ModifiersChanged(m)) => {
                state.free = m.alt();
                state.zoom = m.command() || m.control();
                None
            }
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)) => {
                let at = cursor.position_in(bounds)?;
                self.audio?;
                let start = self.handle_at(at.x, w, true)?;
                state.held = Some(start);
                let frame = self.frame_at(at.x, w);
                Some(Action::publish(WaveInput::Move { start, frame, fpp: self.fpp(w), free: state.free }).and_capture())
            }
            Event::Mouse(mouse::Event::CursorMoved { .. }) if state.held.is_some() => {
                let p = cursor.position()?;
                let start = state.held?;
                let frame = self.frame_at(p.x - bounds.x, w);
                Some(Action::publish(WaveInput::Move { start, frame, fpp: self.fpp(w), free: state.free }).and_capture())
            }
            Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)) if state.held.is_some() => {
                state.held = None;
                Some(Action::publish(WaveInput::Release).and_capture())
            }
            Event::Mouse(mouse::Event::WheelScrolled { delta }) => {
                let at = cursor.position_in(bounds)?;
                let dy = match *delta {
                    mouse::ScrollDelta::Lines { x, y } => {
                        if y.abs() >= x.abs() {
                            y
                        } else {
                            -x
                        }
                    }
                    mouse::ScrollDelta::Pixels { x, y } => (if y.abs() >= x.abs() { y } else { -x }) / 40.0,
                };
                Some(Action::publish(WaveInput::Wheel { frame: self.frame_at(at.x, w), dy, zoom: state.zoom }).and_capture())
            }
            _ => None,
        }
    }

    fn draw(&self, _state: &Pointer, renderer: &Renderer, _theme: &Theme, bounds: Rectangle, _cursor: mouse::Cursor) -> Vec<Geometry> {
        let mut f = Frame::new(renderer, bounds.size());
        self.draw_wave(&mut f, bounds.size());
        vec![f.into_geometry()]
    }

    fn mouse_interaction(&self, state: &Pointer, bounds: Rectangle, cursor: mouse::Cursor) -> mouse::Interaction {
        let over = cursor.position_in(bounds).is_some_and(|p| self.handle_at(p.x, bounds.width, false).is_some());
        if state.held.is_some() || over { mouse::Interaction::ResizingHorizontally } else { mouse::Interaction::default() }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_press_takes_the_handle_under_it_or_the_nearer_one() {
        let w = LoopWave { audio: None, frames: 1000, view: (0, 1000), range: (200, 600), onsets: &[] };
        assert_eq!(w.handle_at(203.0, 1000.0, false), Some(true));
        assert_eq!(w.handle_at(597.0, 1000.0, false), Some(false));
        assert_eq!(w.handle_at(300.0, 1000.0, false), None);
        assert_eq!(w.handle_at(300.0, 1000.0, true), Some(true));
        assert_eq!(w.handle_at(900.0, 1000.0, true), Some(false));
        assert_eq!(w.frame_at(500.0, 1000.0), 500);
        let z = LoopWave { view: (400, 100), ..w };
        assert_eq!((z.frame_at(50.0, 1000.0), z.x_of(450, 1000.0)), (405, 500.0));
    }
}
