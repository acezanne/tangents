//! The floating roll along the bottom of the room: every note played is a bar in the accent
//! colour that starts at the right edge (now) and grows while the key is held; everything
//! drifts left at [`SPEED`] and is dropped once it is off screen. The rows always fit every
//! note on screen: the range eases to the lowest and highest pitch shown, with a margin. Only a
//! faint baseline, and a fade at the left edge. Its top edge drags to resize it.

use crate::ui::theme;
use iced::mouse;
use iced::widget::canvas::{self, Action, Event, Frame, Geometry, Path, Stroke};
use iced::{Color, Point, Rectangle, Renderer, Size, Theme};

/// How fast the notes drift left (points a second).
pub const SPEED: f32 = 60.0;
/// The rows kept above and below the notes, and the fewest shown.
const MARGIN: f32 = 2.0;
const MIN_SPAN: f32 = 12.0;
/// How fast the rows follow the notes (time constant, seconds).
const EASE: f32 = 0.35;
/// The band at the top that drags.
pub const GRIP: f32 = 8.0;
/// The fade at the left edge (points).
const FADE: f32 = 120.0;
/// Most bars kept (the oldest go first).
const MAX_BARS: usize = 2048;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Bar {
    pub pitch: u8,
    /// Seconds on the room's clock.
    pub start: f32,
    /// None while held.
    pub end: Option<f32>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct FloatRoll {
    pub bars: Vec<Bar>,
    /// The pitch range shown (eased), low to high.
    pub lo: f32,
    pub hi: f32,
}

impl Default for FloatRoll {
    fn default() -> Self {
        FloatRoll { bars: Vec::new(), lo: 54.0, hi: 66.0 }
    }
}

impl FloatRoll {
    pub fn on(&mut self, pitch: u8, t: f32) {
        self.off(pitch, t);
        if self.bars.len() >= MAX_BARS {
            self.bars.remove(0);
        }
        self.bars.push(Bar { pitch, start: t, end: None });
    }

    pub fn off(&mut self, pitch: u8, t: f32) {
        for b in self.bars.iter_mut().filter(|b| b.pitch == pitch && b.end.is_none()) {
            b.end = Some(t.max(b.start));
        }
    }

    /// Where time `at` is drawn at time `now` across `width` (the right edge is now).
    pub fn x_of(now: f32, at: f32, width: f32) -> f32 {
        width - (now - at) * SPEED
    }

    /// The bars still on screen at `now` across `width`.
    pub fn visible(&self, now: f32, width: f32) -> impl Iterator<Item = &Bar> {
        self.bars.iter().filter(move |b| FloatRoll::x_of(now, b.end.unwrap_or(now), width) >= 0.0)
    }

    /// The range every bar on screen fits in, with the margin (None: no bar).
    pub fn wanted(&self, now: f32, width: f32) -> Option<(f32, f32)> {
        let (lo, hi) = self.visible(now, width).fold((f32::MAX, f32::MIN), |(lo, hi), b| (lo.min(f32::from(b.pitch)), hi.max(f32::from(b.pitch))));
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

    /// Time goes on to `now` (`dt` since the last step): bars off screen go, the rows ease
    /// toward the notes, never leaving one out (the range only ever eases outward past what is
    /// wanted, and widens at once to take a note in). True while anything still moves.
    pub fn step(&mut self, now: f32, dt: f32, width: f32) -> bool {
        self.bars.retain(|b| FloatRoll::x_of(now, b.end.unwrap_or(now), width) >= 0.0);
        let Some((lo, hi)) = self.wanted(now, width) else { return false };
        // A note outside: take it in at once (every note always shows).
        self.lo = self.lo.min(lo);
        self.hi = self.hi.max(hi);
        let k = 1.0 - (-dt.max(0.0) / EASE).exp();
        self.lo += (lo - self.lo) * k;
        self.hi += (hi - self.hi) * k;
        true
    }

    pub fn is_empty(&self) -> bool {
        self.bars.is_empty()
    }
}

/// What the roll's canvas reports: its top edge dragged by `dy` (down is positive).
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum RollInput {
    Resize(f32),
    Done,
}

pub struct RollView<'a> {
    pub roll: &'a FloatRoll,
    pub now: f32,
    pub accent: Color,
    pub ink: Color,
}

#[derive(Default)]
pub struct RollState {
    drag: Option<f32>,
}

impl canvas::Program<RollInput> for RollView<'_> {
    type State = RollState;

    fn update(&self, state: &mut RollState, event: &Event, bounds: Rectangle, cursor: mouse::Cursor) -> Option<Action<RollInput>> {
        match event {
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)) => {
                let p = cursor.position_in(bounds)?;
                (p.y <= GRIP).then(|| {
                    state.drag = cursor.position().map(|p| p.y);
                    Action::capture()
                })
            }
            Event::Mouse(mouse::Event::CursorMoved { position }) => {
                let y0 = state.drag?;
                state.drag = Some(position.y);
                Some(Action::publish(RollInput::Resize(position.y - y0)).and_capture())
            }
            Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)) => {
                state.drag.take()?;
                Some(Action::publish(RollInput::Done).and_capture())
            }
            _ => None,
        }
    }

    fn draw(&self, state: &RollState, renderer: &Renderer, _theme: &Theme, bounds: Rectangle, cursor: mouse::Cursor) -> Vec<Geometry> {
        let mut f = Frame::new(renderer, bounds.size());
        let (w, h) = (bounds.width, bounds.height);
        let hot = state.drag.is_some() || cursor.position_in(bounds).is_some_and(|p| p.y <= GRIP);
        // The baseline, and the grip when it is near.
        f.stroke(
            &Path::line(Point::new(0.0, h - 0.5), Point::new(w, h - 0.5)),
            Stroke::default().with_width(1.0).with_color(theme::fade(self.ink, 0.10)),
        );
        if hot {
            f.stroke(
                &Path::line(Point::new(0.0, 0.5), Point::new(w, 0.5)),
                Stroke::default().with_width(1.0).with_color(theme::fade(self.ink, 0.35)),
            );
        }
        let (lo, hi) = (self.roll.lo, self.roll.hi.max(self.roll.lo + 1.0));
        let top = GRIP + 2.0;
        let row = (h - top - 4.0).max(1.0) / (hi - lo);
        let bar_h = (row * 0.8).clamp(1.5, 10.0);
        for b in self.roll.visible(self.now, w) {
            let x0 = FloatRoll::x_of(self.now, b.start, w);
            let x1 = FloatRoll::x_of(self.now, b.end.unwrap_or(self.now), w).max(x0 + 2.0);
            let y = top + (hi - f32::from(b.pitch) - 0.5) * row - bar_h / 2.0;
            // The fade at the left edge, by the bar's middle.
            let a = (((x0 + x1) / 2.0) / FADE).clamp(0.0, 1.0);
            let held = b.end.is_none();
            let r = Rectangle::new(Point::new(x0.max(0.0), y), Size::new((x1 - x0.max(0.0)).max(1.0), bar_h));
            f.fill_rectangle(r.position(), r.size(), theme::fade(self.accent, a * if held { 1.0 } else { 0.82 }));
        }
        vec![f.into_geometry()]
    }

    fn mouse_interaction(&self, state: &RollState, bounds: Rectangle, cursor: mouse::Cursor) -> mouse::Interaction {
        if state.drag.is_some() || cursor.position_in(bounds).is_some_and(|p| p.y <= GRIP) {
            mouse::Interaction::ResizingVertically
        } else {
            mouse::Interaction::default()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_notes_drift_left_at_a_constant_speed_and_go_off_screen() {
        let mut r = FloatRoll::default();
        r.on(60, 0.0);
        r.off(60, 0.5);
        let w = 600.0;
        assert_eq!(FloatRoll::x_of(0.5, 0.5, w), w, "a note ends at the right edge");
        assert!((FloatRoll::x_of(2.5, 0.5, w) - (w - 2.0 * SPEED)).abs() < 1e-4, "two seconds: 2 × speed further left");
        assert!(r.step(9.0, 0.1, w), "on screen after 8.5 s at 60 pt/s across 600");
        assert!(!r.step(10.6, 0.1, w), "off screen once its end passed the left edge");
        assert!(r.is_empty());
    }

    #[test]
    fn a_held_note_grows_and_stays_at_the_right_edge() {
        let mut r = FloatRoll::default();
        r.on(64, 1.0);
        for t in [2.0, 30.0, 300.0] {
            r.step(t, 0.016, 400.0);
            assert_eq!(r.bars.len(), 1, "held at {t}: never dropped");
            assert_eq!(FloatRoll::x_of(t, r.bars[0].end.unwrap_or(t), 400.0), 400.0);
        }
    }

    #[test]
    fn the_rows_always_show_every_note_on_screen() {
        let mut r = FloatRoll::default();
        let w = 800.0;
        let mut t = 0.0;
        for (i, p) in [21u8, 108, 60, 33, 96, 72].iter().enumerate() {
            r.on(*p, t);
            r.off(*p, t + 0.2);
            for _ in 0..5 {
                t += 0.016;
                r.step(t, 0.016, w);
                for b in r.visible(t, w) {
                    let p = f32::from(b.pitch);
                    assert!(r.lo <= p && p + 1.0 <= r.hi, "note {} in {}..{} (after {i})", b.pitch, r.lo, r.hi);
                }
            }
        }
        // Later, with only the high ones left, the range eases in to them.
        let mut late = FloatRoll::default();
        late.on(21, 0.0);
        late.off(21, 0.1);
        late.on(90, 5.0);
        late.off(90, 5.1);
        late.step(5.2, 0.016, 200.0);
        for i in 0..400 {
            late.step(5.2 + i as f32 * 0.016, 0.016, 200.0);
        }
        assert!(late.lo > 80.0, "eased in to the note left: {}", late.lo);
    }
}
