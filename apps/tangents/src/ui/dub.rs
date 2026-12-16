//! tg-dub's pad, in tg-brick's family (the same plate, puck and mouse): across
//! `rate` (left "slow", right "fast"; in sync the note value), up `intensity` (bottom "once",
//! top "endless"; past the threshold the loop sings on its own, and the top of the pad says so).
//!
//! Behind the puck, the tape: it runs from the record head at the left past the three playback
//! heads (thin marks, bright where the mode plays them), and what is on it shows as a row of
//! level ticks moving right at the tape's speed, each echo leaving a head as the tape takes it
//! by. When the mode has the spring, a small coil in the corner shivers with its level. Fed 30
//! times a second; drawn only while something moves. All of it in the pads' helper ink but what
//! is on the tape (live: the track's colour, quietly).

use crate::ui::brick::{State, draw_axes, draw_plate, field, finish, interact, pointer, puck_at};
use crate::ui::theme::{self, ink};
use crate::ui::xy::XyInput;
use iced::widget::canvas::{self, Action, Event, Frame, Geometry, Path, Stroke};
use iced::{Color, Element, Length, Point, Rectangle, Renderer, Theme, mouse};
use soundcraft_dsp::DubReading;
use soundcraft_dsp::plugins::dub::{CELLS_PER_HEAD, DIVISIONS, MAX_FEEDBACK, TAPE_CELLS, division, head_ms};

const FRAME_S: f32 = 1.0 / 30.0;

/// The tape as shown: the latest reading of a track's first tg-dub.
#[derive(Clone, Copy, Debug, Default)]
pub struct Display {
    pub slot: usize,
    pub reading: DubReading,
    pending: Option<DubReading>,
    since: f32,
}

impl Display {
    pub fn feed(&mut self, slot: usize, r: DubReading) {
        if slot != self.slot {
            *self = Display { slot, ..Display::default() };
        }
        self.pending = Some(r);
    }

    /// Moves on by `dt` seconds: the newest reading shows, 30 times a second; with none, the
    /// tape fades.
    pub fn step(&mut self, dt: f32) {
        self.since += dt;
        if self.since < FRAME_S {
            return;
        }
        self.since = 0.0;
        match self.pending.take() {
            Some(r) => self.reading = r,
            None => {
                self.reading.tape.iter_mut().for_each(|v| *v *= 0.8);
                if let Some(s) = &mut self.reading.spring {
                    *s *= 0.8;
                }
            }
        }
    }

    /// Anything on the tape (frames are needed).
    pub fn live(&self) -> bool {
        self.pending.is_some() || self.reading.tape.iter().any(|v| *v > 1e-3)
    }
}

/// What the readout says across: the first head's delay, or its note value in sync.
pub fn rate_text(rate: f32, sync: bool) -> String {
    if sync { format!("{} · sync", DIVISIONS[division(rate)].1) } else { format!("{:.0} ms", head_ms(rate)) }
}

/// Whether `intensity` is past the point where the loop sings on its own.
pub fn sings(intensity: f32) -> bool {
    intensity * MAX_FEEDBACK > 1.0
}

pub struct Pad {
    pub rate: f32,
    pub intensity: f32,
    pub sync: bool,
    /// Which heads the mode plays (the display's say when there is no reading yet).
    pub heads: [bool; 3],
    pub spring: bool,
    pub display: Option<Display>,
    pub ink: Color,
    pub automated: bool,
    /// Its automation's route, dot and the hand's trail (see `xy_path`).
    pub route: crate::ui::xy_path::Glide,
}

impl Pad {
    /// What it reads (see `pads::cell`): across the rate, up the intensity.
    pub fn values(&self) -> (String, String) {
        let up = if sings(self.intensity) { "sings".to_string() } else { format!("{:.0}%", self.intensity * 100.0) };
        (rate_text(self.rate, self.sync), up)
    }
}

pub fn view<'a, M: 'a>(pad: Pad, on: impl Fn(XyInput) -> M + 'a) -> Element<'a, M> {
    let e: Element<'a, XyInput> = canvas::Canvas::new(pad).width(Length::Fill).height(Length::Fill).into();
    e.map(on)
}

impl Pad {
    fn tape(&self, f: &mut Frame, fl: Rectangle) {
        let n = TAPE_CELLS as f32;
        let x_of = |cell: f32| fl.x + fl.width * (cell + 0.5) / n;
        let mid = fl.y + fl.height * 0.5;
        // The tape: a faint band through the middle.
        f.stroke(&Path::line(Point::new(fl.x, mid), Point::new(fl.x + fl.width, mid)), Stroke::default().with_width(1.0).with_color(ink(16)));
        // The record head, then the three playback heads.
        let mark = |f: &mut Frame, cell: f32, on: bool| {
            let x = x_of(cell).round() + 0.5;
            let c = if on { theme::pad_helper() } else { theme::pad_helper_at(0.3) };
            f.stroke(&Path::line(Point::new(x, fl.y + 4.0), Point::new(x, fl.y + fl.height - 4.0)), Stroke::default().with_width(1.0).with_color(c));
        };
        mark(f, 0.0, true);
        for (i, on) in self.heads.iter().enumerate() {
            mark(f, ((i + 1) * CELLS_PER_HEAD) as f32, *on);
        }
        // What is on it.
        if let Some(d) = &self.display {
            for (k, v) in d.reading.tape.iter().enumerate() {
                let h = (v.clamp(0.0, 1.0).sqrt() * fl.height * 0.42).max(0.0);
                if h < 0.5 {
                    continue;
                }
                let x = x_of(k as f32);
                f.stroke(
                    &Path::line(Point::new(x, mid - h), Point::new(x, mid + h)),
                    Stroke::default().with_width((fl.width / n * 0.55).max(1.0)).with_color(theme::fade(self.ink, 0.35 + 0.4 * v.clamp(0.0, 1.0))),
                );
            }
        }
        // The spring: a little coil, shivering with its level.
        if self.spring {
            let level = self.display.and_then(|d| d.reading.spring).unwrap_or(0.0).clamp(0.0, 1.0);
            let (x0, y0, w) = (fl.x + fl.width - 34.0, fl.y + 10.0, 28.0);
            let coil = Path::new(|b| {
                b.move_to(Point::new(x0, y0));
                for i in 1..=28 {
                    let t = i as f32 / 28.0;
                    let amp = 3.0 + 4.0 * level.sqrt();
                    b.line_to(Point::new(x0 + w * t, y0 + amp * (t * std::f32::consts::TAU * 5.0).sin()));
                }
            });
            f.stroke(&coil, Stroke::default().with_width(1.0).with_color(theme::pad_helper_at(if level > 0.01 { 1.0 } else { 0.45 })));
        }
    }
}

impl canvas::Program<XyInput> for Pad {
    type State = State;

    fn update(&self, state: &mut State, event: &Event, bounds: Rectangle, cursor: mouse::Cursor) -> Option<Action<XyInput>> {
        interact(state, event, bounds, cursor, puck_at(bounds.size(), (self.rate, self.intensity)))
    }

    fn draw(&self, state: &State, renderer: &Renderer, _theme: &Theme, bounds: Rectangle, cursor: mouse::Cursor) -> Vec<Geometry> {
        let size = bounds.size();
        let mut f = Frame::new(renderer, size);
        let hot = state.hot();
        let fl = field(size);
        draw_plate(&mut f, size, hot);
        // The threshold: above this line the loop sings on its own.
        let y = (fl.y + fl.height * (1.0 - 1.0 / MAX_FEEDBACK)).round() + 0.5;
        f.stroke(
            &Path::line(Point::new(fl.x, y), Point::new(fl.x + fl.width, y)),
            Stroke::default().with_width(1.0).with_color(theme::pad_helper_at(if sings(self.intensity) { 1.0 } else { 0.45 })),
        );
        self.tape(&mut f, fl);
        draw_axes(&mut f, size, ["endless", "once", "slow", "fast"]);
        finish(f, renderer, cursor.position_in(bounds), fl, puck_at(size, (self.rate, self.intensity)), state, self.automated, &self.route, self.ink)
    }

    fn mouse_interaction(&self, state: &State, bounds: Rectangle, cursor: mouse::Cursor) -> mouse::Interaction {
        pointer(state, bounds, cursor, puck_at(bounds.size(), (self.rate, self.intensity)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_display_takes_the_newest_reading_thirty_times_a_second_and_fades() {
        let mut d = Display::default();
        let mut r = DubReading::default();
        r.tape[3] = 0.5;
        d.feed(1, r);
        d.step(0.01);
        assert_eq!(d.reading.tape[3], 0.0, "not a frame yet");
        d.step(0.03);
        assert_eq!((d.slot, d.reading.tape[3]), (1, 0.5));
        assert!(d.live());
        for _ in 0..60 {
            d.step(FRAME_S);
        }
        assert!(!d.live(), "faded");
    }

    #[test]
    fn the_readout_names_the_delay_or_the_note_value() {
        assert_eq!(rate_text(0.0, false), "420 ms");
        assert_eq!(rate_text(1.0, true), "1/2 · sync");
        assert!(!sings(0.8) && sings(0.9));
    }
}
