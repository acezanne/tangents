//! The MIDI import dialog's pictures of a file: a channel's notes in a thin strip, and the whole
//! file (every channel, a bar ruler) with the window of bars that would be imported, dragged
//! along it bar by bar.

use crate::midi_file::Channel;
use crate::ui::piano_roll::{Layer, label};
use crate::ui::theme::{self, fade, ink};
use iced::widget::canvas::{self, Action, Event, Frame, Geometry, Path, Stroke};
use iced::widget::text::Alignment;
use iced::{Color, Element, Point, Rectangle, Renderer, Size, Theme, mouse};

/// One channel's notes, time across and pitch up, over `len` ticks.
pub struct Strip<'a> {
    pub channel: &'a Channel,
    pub len: i64,
    pub color: Color,
}

impl<M> canvas::Program<M> for Strip<'_> {
    /// The notes are drawn once (a file may have thousands), again only when they change.
    type State = Layer;

    fn draw(&self, state: &Layer, renderer: &Renderer, _theme: &Theme, bounds: Rectangle, _cursor: mouse::Cursor) -> Vec<Geometry> {
        let key = fingerprint(std::slice::from_ref(self.channel), self.len, self.color);
        vec![state.draw(renderer, bounds.size(), key, |f| {
            f.stroke(&Path::line(Point::new(0.0, bounds.height - 0.5), Point::new(bounds.width, bounds.height - 0.5)), line(1.0, theme::line()));
            notes(f, self.channel, Rectangle::new(Point::ORIGIN, bounds.size()), self.len, self.color);
        })]
    }
}

/// What a cached picture shows: the channels (by place and size), the length and the colour.
fn fingerprint(channels: &[Channel], len: i64, color: Color) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    for c in channels {
        (c.notes.as_ptr() as usize, c.notes.len(), c.channel).hash(&mut h);
    }
    (len, color.r.to_bits(), color.g.to_bits(), color.b.to_bits(), color.a.to_bits()).hash(&mut h);
    h.finish()
}

/// Draws a channel's notes into `r`, `len` ticks across it, its range filling it from bottom to top.
fn notes(f: &mut Frame, c: &Channel, r: Rectangle, len: i64, color: Color) {
    let Some(range) = c.range() else { return };
    let len = len.max(1) as f32;
    let x_of = |t: i64| r.x + t as f32 / len * r.width;
    note_lines(f, c.notes.iter().map(|n| (n.start, n.length, n.pitch, n.velocity)), range, x_of, r, |_| color);
}

/// Notes `(start, length, pitch, velocity)` as short lines in `r`: across at `x_of` their
/// ticks (sorted by start: drawing stops past the right edge), up by pitch over `lo..=hi`,
/// brighter the harder, each in `color` of it. The MIDI import's strips and a folded piano roll
/// lane draw so.
pub fn note_lines(
    f: &mut Frame,
    notes: impl Iterator<Item = (i64, i64, u8, u8)>,
    (lo, hi): (u8, u8),
    x_of: impl Fn(i64) -> f32,
    r: Rectangle,
    color: impl Fn(&(i64, i64, u8, u8)) -> Color,
) {
    let span = f32::from(hi.saturating_sub(lo)).max(1.0);
    for n in notes {
        let (start, length, pitch, velocity) = n;
        let x0 = x_of(start).max(r.x);
        if x0 > r.x + r.width {
            break;
        }
        let x1 = x_of(start + length).min(r.x + r.width).max(x0 + 1.0);
        if x1 < r.x {
            continue;
        }
        let y = if hi > lo { r.y + r.height - 1.5 - f32::from(pitch.saturating_sub(lo)) / span * (r.height - 3.0) } else { r.y + r.height / 2.0 };
        let a = 0.35 + 0.65 * f32::from(velocity.min(127)) / 127.0;
        f.stroke(&Path::line(Point::new(x0, y), Point::new(x1, y)), line(1.5, fade(color(&n), a)));
    }
}

fn line(w: f32, c: Color) -> Stroke<'static> {
    Stroke::default().with_width(w).with_color(c)
}

/// Height of the bar ruler on top of the section picker.
const RULER: f32 = 14.0;

/// The whole file and the window `window` (first bar, bars) on it; drags publish the first bar.
pub struct Section<'a> {
    pub channels: &'a [Channel],
    /// Bars in the file, and ticks per bar.
    pub bars: i64,
    pub tpb: i64,
    pub window: (i64, i64),
    pub color: Color,
}

/// Where the window was taken hold of, in bars from its first, and the cached ruler and notes.
#[derive(Default)]
pub struct Grab(Option<f32>, Layer);

impl Section<'_> {
    pub fn view<'a, M: 'a>(self, h: f32, on: impl Fn(i64) -> M + 'a) -> Element<'a, M>
    where
        Self: 'a,
    {
        let e: Element<'a, i64> = canvas::Canvas::new(self).width(iced::Length::Fill).height(h).into();
        e.map(on)
    }

    fn bar_at(&self, x: f32, w: f32) -> f32 {
        x / w.max(1.0) * self.bars.max(1) as f32
    }

    /// The ruler and every channel's notes, one band each.
    fn draw_file(&self, f: &mut Frame, size: Size) {
        let (w, h) = (size.width, size.height);
        let bars = self.bars.max(1);
        let x_of = |bar: i64| bar as f32 / bars as f32 * w;
        // A tick per bar, a number every few.
        let every = [1, 2, 4, 8, 16, 32, 64].into_iter().find(|k| w / bars as f32 * *k as f32 >= 28.0).unwrap_or(128);
        for b in 0..=bars {
            let x = x_of(b).clamp(0.5, w - 0.5);
            let major = b % every == 0;
            if !major && w / (bars as f32) < 3.0 {
                continue;
            }
            f.stroke(
                &Path::line(Point::new(x, if major { 2.0 } else { RULER - 4.0 }), Point::new(x, RULER)),
                line(1.0, ink(if major { 60 } else { 30 })),
            );
            if major && b < bars {
                label(f, &format!("{}", b + 1), Point::new(x + 3.0, 6.0), theme::CAPTION - 1.5, theme::text_faint(), Alignment::Left);
            }
        }
        let body = Rectangle::new(Point::new(0.0, RULER + 2.0), Size::new(w, h - RULER - 2.0));
        let band = body.height / self.channels.len().max(1) as f32;
        for (i, c) in self.channels.iter().enumerate() {
            let r = Rectangle::new(Point::new(0.0, body.y + i as f32 * band + 1.0), Size::new(w, (band - 2.0).max(1.0)));
            notes(f, c, r, bars * self.tpb, ink(200));
        }
    }

    /// The first bar for the pointer at bar `at` holding the window `grab` bars in.
    fn first(&self, at: f32, grab: f32) -> i64 {
        ((at - grab).round() as i64).clamp(0, (self.bars - self.window.1).max(0))
    }
}

impl canvas::Program<i64> for Section<'_> {
    type State = Grab;

    fn update(&self, state: &mut Grab, event: &Event, bounds: Rectangle, cursor: mouse::Cursor) -> Option<Action<i64>> {
        match event {
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)) => {
                let p = cursor.position_in(bounds)?;
                let at = self.bar_at(p.x, bounds.width);
                let (first, len) = (self.window.0 as f32, self.window.1 as f32);
                // Inside the window it is held where it was taken; outside, by its middle.
                let grab = if (first..first + len).contains(&at) { at - first } else { len / 2.0 };
                state.0 = Some(grab);
                Some(Action::publish(self.first(at, grab)).and_capture())
            }
            Event::Mouse(mouse::Event::CursorMoved { .. }) => {
                let grab = state.0?;
                let p = cursor.position_from(bounds.position())?;
                let first = self.first(self.bar_at(p.x, bounds.width), grab);
                Some(if first == self.window.0 { Action::capture() } else { Action::publish(first).and_capture() })
            }
            Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)) if state.0.is_some() => {
                state.0 = None;
                Some(Action::capture())
            }
            _ => None,
        }
    }

    fn draw(&self, state: &Grab, renderer: &Renderer, _theme: &Theme, bounds: Rectangle, _cursor: mouse::Cursor) -> Vec<Geometry> {
        let (w, h) = (bounds.width, bounds.height);
        let bars = self.bars.max(1);
        let x_of = |bar: i64| bar as f32 / bars as f32 * w;
        let key = fingerprint(self.channels, bars * self.tpb, ink(200));
        let file = state.1.draw(renderer, bounds.size(), key, |f| self.draw_file(f, bounds.size()));
        let mut f = Frame::new(renderer, bounds.size());
        // Outside the window darkened, the window outlined in the signature colour.
        let (lo, hi) = (x_of(self.window.0), x_of((self.window.0 + self.window.1).min(bars)));
        f.fill_rectangle(Point::new(0.0, RULER), Size::new(lo, h - RULER), theme::scrim());
        f.fill_rectangle(Point::new(hi, RULER), Size::new((w - hi).max(0.0), h - RULER), theme::scrim());
        f.fill_rectangle(Point::new(lo, RULER), Size::new((hi - lo).max(1.0), h - RULER), fade(self.color, 0.10));
        f.stroke(&Path::rectangle(Point::new(lo + 0.75, RULER + 0.75), Size::new((hi - lo - 1.5).max(1.0), h - RULER - 1.5)), line(1.5, self.color));
        vec![file, f.into_geometry()]
    }

    fn mouse_interaction(&self, state: &Grab, bounds: Rectangle, cursor: mouse::Cursor) -> mouse::Interaction {
        if state.0.is_some() {
            mouse::Interaction::Grabbing
        } else if cursor.is_over(bounds) {
            mouse::Interaction::Grab
        } else {
            mouse::Interaction::default()
        }
    }
}
