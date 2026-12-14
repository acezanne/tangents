//! The inspector's part editor: the whole of a recorded part (an audio loop's file as its
//! waveform, a piano roll part's notes as thin lines, in the folded strips' language) with its
//! loop window over it: the window lit, the rest dimmed, a handle at each end to drag its start
//! or its end, and the window itself to slide it along keeping its length. The start (where the
//! loop begins when the arrangement plays from the top) is a thin line with a small flag at its
//! top, in the track's colour: the flag drags it. The playhead shows where the part is while it
//! plays. What a drag does is the app's (`app::parts`); this only draws and reports where the
//! pointer is, as a fraction of the part, and whether alt is held.

use crate::ui::take_overview::Overview;
use crate::ui::theme::{self, fade};
use iced::widget::canvas::{self, Action, Event, Frame, Geometry, Path, Stroke};
use iced::{Color, Point, Rectangle, Renderer, Size, Theme, keyboard, mouse};
use soundcraft_engine::model::SourceAudio;
use std::sync::Arc;

/// How near (points) to a window edge a press takes the handle.
const GRAB: f32 = 7.0;
/// The handles' bead.
const BEAD: f32 = 5.0;
/// The start's flag: how wide and tall, and how far down a press takes it.
const FLAG_W: f32 = 6.0;
const FLAG_H: f32 = 8.0;
const FLAG_GRAB: f32 = 13.0;

/// What a press took hold of.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Grip {
    Start,
    End,
    Body,
    /// The start's flag.
    Flag,
}

/// What the pointer did, as a fraction of the part across; `free`: alt held (no snap).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum PartInput {
    Press { grip: Grip, at: f32 },
    Drag { at: f32, free: bool },
    Release,
}

/// What the part is.
pub enum Content {
    Audio(Option<Arc<SourceAudio>>),
    /// (start, length, pitch) over the part, in ticks.
    Notes(Arc<Vec<(i64, i64, u8)>>),
}

pub struct PartEditor<'a, M> {
    pub content: Content,
    /// The part's length in ticks, and its bars' (a tick at each bar line).
    pub len: i64,
    pub bar: i64,
    /// The window, ticks: (from, length).
    pub window: (i64, i64),
    /// The start, ticks into the window (none: no flag).
    pub start: Option<i64>,
    /// Where the part is playing now (ticks into it), while it plays.
    pub playhead: Option<i64>,
    pub color: Color,
    pub on: Box<dyn Fn(PartInput) -> M + 'a>,
}

#[derive(Default)]
pub struct Pointer {
    held: Option<Grip>,
    hover: Option<Grip>,
    alt: bool,
}

impl<M> PartEditor<'_, M> {
    fn x_of(&self, ticks: i64, w: f32) -> f32 {
        (ticks as f64 / self.len.max(1) as f64) as f32 * w
    }

    /// The window's ends across, in points.
    fn ends(&self, w: f32) -> (f32, f32) {
        (self.x_of(self.window.0, w), self.x_of(self.window.0 + self.window.1, w))
    }

    /// The start's line across, in points.
    fn flag_x(&self, w: f32) -> Option<f32> {
        self.start.map(|s| self.x_of(self.window.0 + s, w))
    }

    /// What a press at (`x`, `y`) takes, the strip `w` wide: the start's flag near its top, else
    /// the nearer handle, else the window.
    fn grip_at(&self, (x, y): (f32, f32), w: f32) -> Option<Grip> {
        if let Some(f) = self.flag_x(w)
            && y <= FLAG_GRAB
            && x >= f - GRAB / 2.0
            && x <= f + FLAG_W + GRAB / 2.0
        {
            return Some(Grip::Flag);
        }
        let (lo, hi) = self.ends(w);
        // The nearer handle wins where they are close; inside but off them, the window.
        let (dl, dh) = ((x - lo).abs(), (x - hi).abs());
        if dl.min(dh) <= GRAB {
            return Some(if dl <= dh && !(dl == dh && x > hi) { Grip::Start } else { Grip::End });
        }
        (x > lo && x < hi).then_some(Grip::Body)
    }

    fn paint(&self, f: &mut Frame, size: Size, hot: Option<Grip>) {
        let (w, h) = (size.width, size.height);
        let (lo, hi) = self.ends(w);
        let frac = |t: i64| t as f64 / self.len.max(1) as f64;
        let window = (frac(self.window.0), frac(self.window.1));
        match &self.content {
            Content::Audio(audio) => {
                let o = Overview { audio: audio.clone(), window, bars: self.len as f64 / self.bar.max(1) as f64, color: self.color };
                o.paint(f, size);
            }
            Content::Notes(notes) => {
                f.fill_rectangle(Point::new(lo, 0.0), Size::new((hi - lo).max(1.0), h), fade(self.color, 0.08));
                let bars = self.len / self.bar.max(1);
                if bars <= 256 {
                    for b in 1..bars {
                        let x = self.x_of(b * self.bar, w);
                        f.stroke(
                            &Path::line(Point::new(x, h - 3.0), Point::new(x, h)),
                            Stroke::default().with_width(1.0).with_color(fade(theme::text(), 0.18)),
                        );
                    }
                }
                let (p0, p1) = notes.iter().fold((u8::MAX, 0u8), |(a, b), n| (a.min(n.2), b.max(n.2)));
                let rows = f32::from(p1.saturating_sub(p0)) + 1.0;
                for &(start, length, pitch) in notes.iter() {
                    let x = self.x_of(start, w);
                    let nw = (self.x_of(start + length, w) - x).max(1.0);
                    let y = 4.0 + (1.0 - (f32::from(pitch.saturating_sub(p0)) + 0.5) / rows) * (h - 10.0);
                    let lit = x + nw > lo && x < hi;
                    f.fill_rectangle(Point::new(x, y - 0.75), Size::new(nw, 1.5), fade(self.color, if lit { 0.85 } else { 0.25 }));
                }
            }
        }
        // Outside the window: dimmed.
        let dim = fade(theme::background(), 0.55);
        f.fill_rectangle(Point::ORIGIN, Size::new(lo.max(0.0), h), dim);
        f.fill_rectangle(Point::new(hi, 0.0), Size::new((w - hi).max(0.0), h), dim);
        // The handles: a line down each end, a bead on it (lit when held or under the pointer).
        for (x, g) in [(lo, Grip::Start), (hi, Grip::End)] {
            let lit = hot == Some(g);
            let ink = if lit { self.color } else { fade(self.color, 0.7) };
            f.stroke(&Path::line(Point::new(x, 0.0), Point::new(x, h)), Stroke::default().with_width(if lit { 1.5 } else { 1.0 }).with_color(ink));
            let bead = Path::circle(Point::new(x.clamp(BEAD, w - BEAD), h / 2.0), BEAD);
            f.fill(&bead, if lit { self.color } else { theme::background() });
            f.stroke(&bead, Stroke::default().with_width(1.0).with_color(ink));
        }
        if hot == Some(Grip::Body) {
            f.stroke(&Path::line(Point::new(lo, 0.5), Point::new(hi, 0.5)), Stroke::default().with_width(1.0).with_color(fade(self.color, 0.6)));
        }
        if let Some(x) = self.flag_x(w) {
            // The start: a thin line, a small flag at its top pointing on.
            let lit = hot == Some(Grip::Flag);
            let ink = if lit { self.color } else { fade(self.color, 0.85) };
            f.stroke(&Path::line(Point::new(x, 0.0), Point::new(x, h)), Stroke::default().with_width(1.0).with_color(fade(ink, 0.7)));
            let flag = Path::new(|b| {
                b.move_to(Point::new(x, 0.5));
                b.line_to(Point::new(x + FLAG_W, 0.5 + FLAG_H / 2.0));
                b.line_to(Point::new(x, 0.5 + FLAG_H));
                b.close();
            });
            f.fill(&flag, ink);
        }
        if let Some(p) = self.playhead {
            let x = self.x_of(p, w);
            f.stroke(&Path::line(Point::new(x, 0.0), Point::new(x, h)), Stroke::default().with_width(1.0).with_color(theme::ink(200)));
        }
    }
}

impl<M> canvas::Program<M> for PartEditor<'_, M> {
    type State = Pointer;

    fn update(&self, state: &mut Pointer, event: &Event, bounds: Rectangle, cursor: mouse::Cursor) -> Option<Action<M>> {
        let w = bounds.width.max(1.0);
        let frac = |p: Point| ((p.x - bounds.x) / w).clamp(0.0, 1.0);
        match event {
            Event::Keyboard(keyboard::Event::ModifiersChanged(m)) => {
                state.alt = m.alt();
                None
            }
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)) => {
                let p = cursor.position_over(bounds)?;
                let grip = self.grip_at((p.x - bounds.x, p.y - bounds.y), w)?;
                state.held = Some(grip);
                Some(Action::publish((self.on)(PartInput::Press { grip, at: frac(p) })).and_capture())
            }
            Event::Mouse(mouse::Event::CursorMoved { .. }) => {
                if state.held.is_some() {
                    let p = cursor.position()?;
                    return Some(Action::publish((self.on)(PartInput::Drag { at: frac(p), free: state.alt })).and_capture());
                }
                let hover = cursor.position_over(bounds).and_then(|p| self.grip_at((p.x - bounds.x, p.y - bounds.y), w));
                if hover != state.hover {
                    state.hover = hover;
                    return Some(Action::request_redraw());
                }
                None
            }
            Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)) if state.held.is_some() => {
                state.held = None;
                Some(Action::publish((self.on)(PartInput::Release)))
            }
            _ => None,
        }
    }

    fn draw(&self, state: &Pointer, renderer: &Renderer, _theme: &Theme, bounds: Rectangle, _cursor: mouse::Cursor) -> Vec<Geometry> {
        let mut f = Frame::new(renderer, bounds.size());
        self.paint(&mut f, bounds.size(), state.held.or(state.hover));
        vec![f.into_geometry()]
    }

    fn mouse_interaction(&self, state: &Pointer, _bounds: Rectangle, _cursor: mouse::Cursor) -> mouse::Interaction {
        match state.held.or(state.hover) {
            Some(Grip::Start | Grip::End | Grip::Flag) => mouse::Interaction::ResizingHorizontally,
            Some(Grip::Body) if state.held.is_some() => mouse::Interaction::Grabbing,
            Some(Grip::Body) => mouse::Interaction::Grab,
            None => mouse::Interaction::default(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn editor(window: (i64, i64)) -> PartEditor<'static, PartInput> {
        PartEditor {
            content: Content::Notes(Arc::new(Vec::new())),
            len: 1000,
            bar: 250,
            window,
            start: Some(100),
            playhead: None,
            color: Color::WHITE,
            on: Box::new(|i| i),
        }
    }

    #[test]
    fn a_press_takes_the_nearer_handle_or_the_window() {
        let e = editor((200, 400));
        // 100 points wide: the window from 20 to 60, its start at 30.
        assert_eq!(e.grip_at((21.0, 20.0), 100.0), Some(Grip::Start));
        assert_eq!(e.grip_at((58.0, 20.0), 100.0), Some(Grip::End));
        assert_eq!(e.grip_at((40.0, 20.0), 100.0), Some(Grip::Body));
        assert_eq!(e.grip_at((90.0, 20.0), 100.0), None);
        // The start's flag, at the top only (lower, its line is the window's).
        assert_eq!(e.grip_at((32.0, 4.0), 100.0), Some(Grip::Flag));
        assert_eq!(e.grip_at((30.0, 20.0), 100.0), Some(Grip::Body));
        // A narrow window: the end handle stays reachable from the right.
        let e = editor((500, 20));
        assert_eq!(e.grip_at((53.0, 20.0), 100.0), Some(Grip::End));
        assert_eq!(e.grip_at((49.0, 20.0), 100.0), Some(Grip::Start));
    }
}
