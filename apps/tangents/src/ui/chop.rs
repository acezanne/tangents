//! tg-chop's two pads, side by side, in tg-brick's family: the same plate, puck and mouse
//! ([`crate::ui::brick::interact`]); its grid and words in the pads' helper ink, the repeat
//! playing (live) in the track's colour. Like the sticks, a pad springs back to its centre (at
//! rest) when let go; with the panel's "spring" switch off it is sticky: the puck stays where
//! it is left, and a double-click puts it back in the centre. A gamepad's sticks move the
//! pucks too.
//!
//! "pitch · move" (the left stick): up and down the pitch in semitones (a tick for each, a
//! longer one at the octaves); left of the centre the slice moves back in quarter notes, right
//! of it forward (a tick a quarter, longer every bar).
//!
//! "repeat · shape" (the right stick): left of the centre the straight steps, halving as it goes
//! (1/4 to 1/64), right of it the triplets (1/4t to 1/32t), each a column of the stepped grid;
//! up the gate (an aggressive noise gate, the level down to −10 dB at the top), down the phaser
//! growing over four fifths of the travel; the last fifth (a faint band at the bottom, a tick at
//! its edge) also cranks the track's aux sends up to full. The repeat playing lights its column
//! and a thin line runs through it with the phase.
//!
//! The centre band of each stepped axis is the dead zone (a stick's rest): there nothing happens.

use crate::ui::brick::{State, draw_plate, field, finish, interact, pointer, puck_at};
use crate::ui::piano_roll::label;
use crate::ui::theme::{self, ink};
use crate::ui::xy::XyInput;
use iced::widget::canvas::{self, Action, Event, Frame, Geometry, Path, Stroke};
use iced::widget::text::Alignment;
use iced::{Color, Element, Point, Rectangle, Renderer, Size, Theme, mouse};
use soundcraft_dsp::plugins::chop::{
    CHOP_INFO, ChopReading, DEAD, MAX_SHIFT, PHASER_SPAN, STRAIGHT, TRIPLETS, gate_amount, phaser_amount, repeat_step, semitones, sends_crank,
    shift_quarters,
};

/// Which of the two pads.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Which {
    /// Pad 1 (the left stick): the slice's move across, pitch up.
    Pitch,
    /// Pad 2 (the right stick): repeat across, the gate (up) and the phaser (down; then the
    /// sends).
    Repeat,
}

impl Which {
    /// The parameters across and up.
    pub fn ids(self) -> [&'static str; 2] {
        match self {
            Which::Pitch => ["shift", "pitch"],
            Which::Repeat => ["repeat", "shape"],
        }
    }

    /// Where a double-click puts the puck: the centre (at rest), as pad travel.
    pub fn reset(self) -> (f32, f32) {
        (0.5, 0.5)
    }

    pub fn name(self) -> &'static str {
        match self {
            Which::Pitch => "pitch · move",
            Which::Repeat => "repeat · shape",
        }
    }
}

/// A parameter's value for pad travel `t` (0 … 1).
pub fn value(id: &str, t: f32) -> f32 {
    CHOP_INFO.param(id).map_or(t, |p| p.min + t.clamp(0.0, 1.0) * (p.max - p.min))
}

/// Pad travel (0 … 1) for a parameter's value.
#[cfg(test)]
pub fn travel(id: &str, v: f32) -> f32 {
    CHOP_INFO.param(id).map_or(v, |p| ((v - p.min) / (p.max - p.min).max(1e-9)).clamp(0.0, 1.0))
}

/// What the shape axis reads (its value −1 … 1).
pub fn shape_text(y: f32) -> String {
    let (gate, phaser) = (gate_amount(y), phaser_amount(y));
    if sends_crank(y) > 0.0 {
        "phaser + sends".into()
    } else if phaser > 0.0 {
        format!("phaser {:.0}%", phaser * 100.0)
    } else if gate > 0.0 {
        format!("gate {:.0}%", gate * 100.0)
    } else {
        "as played".into()
    }
}

/// What the pitch axis reads (semitones).
pub fn pitch_text(p: f32) -> String {
    match semitones(p) {
        0 => "pitch 0".into(),
        s => format!("{s:+} st"),
    }
}

/// What the repeat axis reads.
pub fn repeat_text(x: f32) -> String {
    repeat_step(x).map_or_else(|| "off".into(), |(_, _, name)| name.to_string())
}

/// What the move axis reads.
pub fn shift_text(x: f32) -> String {
    match shift_quarters(x) {
        0 => "now".into(),
        q if q < 0 => format!("{} q back", -q),
        q => format!("{q} q fwd"),
    }
}

pub struct Pad {
    pub which: Which,
    /// Travel across and up (0 … 1; the centre at rest).
    pub x: f32,
    pub y: f32,
    pub ink: Color,
    /// What the effect is doing (the repeat pad's column and phase).
    pub reading: Option<ChopReading>,
    pub automated: bool,
    /// Its automation's route, dot and the hand's trail (see `xy_path`).
    pub route: crate::ui::xy_path::Glide,
}

/// A pad filling what it is given (a square, see `pads::cell`).
pub fn view<'a, M: 'a>(pad: Pad, on: impl Fn(XyInput) -> M + 'a) -> Element<'a, M> {
    let e: Element<'a, XyInput> = canvas::Canvas::new(pad).width(iced::Length::Fill).height(iced::Length::Fill).into();
    e.map(on)
}

/// The edges of the steps of one side of an axis (values 0 … 1 past the centre): the dead zone,
/// then `n` equal steps.
fn edges(n: usize) -> impl Iterator<Item = f32> {
    (0..n).map(move |k| DEAD + (1.0 - DEAD) * k as f32 / n as f32)
}

impl Pad {
    /// What it reads (see `pads::cell`): across, up.
    pub fn values(&self) -> (String, String) {
        let [a, b] = self.which.ids();
        let (x, y) = (value(a, self.x), value(b, self.y));
        match self.which {
            Which::Pitch => (shift_text(x), pitch_text(y)),
            Which::Repeat => (repeat_text(x), shape_text(y)),
        }
    }

    /// The stepped grid: the dead zones faint bands, the steps' edges hairlines (the repeat's
    /// columns), the other steps ticks at the edges (the pitch's semitones at the sides, the
    /// slice's quarters at the top and bottom; the sends' band at the bottom of the repeat pad).
    fn grid(&self, f: &mut Frame, fl: Rectangle) {
        let x_of = |v: f32| fl.x + fl.width * (v + 1.0) / 2.0;
        let y_of = |v: f32| fl.y + fl.height * (1.0 - (v + 1.0) / 2.0);
        let faint = Stroke::default().with_width(1.0).with_color(ink(16));
        let dead = ink(6);
        let side_tick = |f: &mut Frame, y: f32, long: f32| {
            let y = y.round() + 0.5;
            for (a, b) in [(fl.x, fl.x + long), (fl.x + fl.width - long, fl.x + fl.width)] {
                f.stroke(&Path::line(Point::new(a, y), Point::new(b, y)), faint);
            }
        };
        // The dead band across (no move, no repeat).
        f.fill_rectangle(Point::new(x_of(-DEAD), fl.y), Size::new(x_of(DEAD) - x_of(-DEAD), fl.height), dead);
        match self.which {
            Which::Pitch => {
                for s in -12..=12 {
                    side_tick(f, y_of(s as f32 / 12.0), if s % 12 == 0 { 7.0 } else { 3.0 });
                }
                // A quarter's tick at the top and bottom, longer every bar.
                for side in [-1.0, 1.0] {
                    for (k, e) in edges(MAX_SHIFT as usize).enumerate().skip(1) {
                        let x = x_of(side * e).round() + 0.5;
                        let long = if k % 4 == 0 { 6.0 } else { 3.0 };
                        for (a, b) in [(fl.y, fl.y + long), (fl.y + fl.height - long, fl.y + fl.height)] {
                            f.stroke(&Path::line(Point::new(x, a), Point::new(x, b)), faint);
                        }
                    }
                }
            }
            Which::Repeat => {
                f.fill_rectangle(Point::new(fl.x, y_of(DEAD)), Size::new(fl.width, y_of(-DEAD) - y_of(DEAD)), dead);
                for (side, n) in [(-1.0, STRAIGHT.len()), (1.0, TRIPLETS.len())] {
                    for e in edges(n).skip(1) {
                        let x = x_of(side * e).round() + 0.5;
                        f.stroke(&Path::line(Point::new(x, fl.y), Point::new(x, fl.y + fl.height)), faint);
                    }
                }
                // The last fifth down: the phaser full, the sends cranked.
                let edge = y_of(-(DEAD + (1.0 - DEAD) * PHASER_SPAN));
                f.fill_rectangle(Point::new(fl.x, edge), Size::new(fl.width, fl.y + fl.height - edge), dead);
                side_tick(f, edge, 7.0);
                self.playing(f, fl, x_of);
            }
        }
    }

    /// The repeat playing: its column lit, the phase a line through it, its name small at the
    /// top of the column.
    fn playing(&self, f: &mut Frame, fl: Rectangle, x_of: impl Fn(f32) -> f32) {
        let Some(r) = self.reading else { return };
        let Some(name) = r.repeat else { return };
        let (side, i, n) = if let Some(i) = STRAIGHT.iter().position(|s| s.1 == name) {
            (-1.0, i, STRAIGHT.len())
        } else if let Some(i) = TRIPLETS.iter().position(|s| s.1 == name) {
            (1.0, i, TRIPLETS.len())
        } else {
            return;
        };
        let n = n as f32;
        let (a, b) = (DEAD + (1.0 - DEAD) * i as f32 / n, DEAD + (1.0 - DEAD) * (i as f32 + 1.0) / n);
        let (x0, x1) = {
            let (p, q) = (x_of(side * a), x_of(side * b));
            (p.min(q), p.max(q))
        };
        f.fill_rectangle(Point::new(x0, fl.y), Size::new(x1 - x0, fl.height), theme::fade(self.ink, 0.16));
        let px = x0 + (x1 - x0) * r.phase.clamp(0.0, 1.0);
        f.stroke(
            &Path::line(Point::new(px, fl.y), Point::new(px, fl.y + fl.height)),
            Stroke::default().with_width(1.0).with_color(theme::fade(self.ink, 0.7)),
        );
        label(f, name, Point::new((x0 + x1) / 2.0, fl.y + 6.0), theme::CAPTION - 2.0, theme::text_dim(), Alignment::Center);
    }
}

/// The four region words, in tiny lowercase: top and bottom centred on the edges, left and
/// right at the sides just over the middle (a narrow pair of pads has no room for all four along
/// the bottom).
fn axes(f: &mut Frame, size: Size, fl: Rectangle, [top, bottom, left, right]: [&str; 4]) {
    let t = theme::CAPTION - 2.0;
    let mid = fl.y + fl.height / 2.0 - 7.0;
    label(f, top, Point::new(size.width / 2.0, fl.y / 2.0), t, theme::pad_helper(), Alignment::Center);
    label(f, bottom, Point::new(size.width / 2.0, size.height - (size.height - fl.y - fl.height) / 2.0), t, theme::pad_helper(), Alignment::Center);
    label(f, left, Point::new(fl.x + 2.0, mid), t, theme::pad_helper(), Alignment::Left);
    label(f, right, Point::new(fl.x + fl.width - 2.0, mid), t, theme::pad_helper(), Alignment::Right);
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
        self.grid(&mut f, fl);
        let words = match self.which {
            Which::Pitch => ["pitch ↑", "↓", "← back", "forward →"],
            Which::Repeat => ["gate ↑", "↓ phaser", "← ½ steps", "triplets →"],
        };
        axes(&mut f, size, fl, words);
        finish(f, renderer, cursor.position_in(bounds), fl, puck_at(size, (self.x, self.y)), state, self.automated, &self.route, self.ink)
    }

    fn mouse_interaction(&self, state: &State, bounds: Rectangle, cursor: mouse::Cursor) -> mouse::Interaction {
        pointer(state, bounds, cursor, puck_at(bounds.size(), (self.x, self.y)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_pads_map_travel_to_the_effects_values_and_read_them() {
        assert_eq!((value("pitch", 0.5), value("pitch", 1.0), value("shape", 0.0)), (0.0, 12.0, -1.0));
        assert!((travel("repeat", value("repeat", 0.3)) - 0.3).abs() < 1e-6);
        let p = |which, x, y| Pad { which, x, y, ink: Color::WHITE, reading: None, automated: false, route: Default::default() }.values();
        assert_eq!(p(Which::Pitch, 0.5, 0.5), ("now".to_string(), "pitch 0".to_string()), "at rest");
        assert_eq!(p(Which::Pitch, 0.5, 1.0).1, "+12 st");
        assert_eq!(p(Which::Pitch, 0.0, 0.5).0, "16 q back", "left: back");
        assert_eq!(p(Which::Pitch, 1.0, 0.5).0, "16 q fwd");
        assert_eq!(p(Which::Repeat, 0.5, 0.5), ("off".to_string(), "as played".to_string()));
        assert_eq!(p(Which::Repeat, 0.0, 0.0), ("1/64".to_string(), "phaser + sends".to_string()), "down: the phaser, then the sends");
        assert_eq!(p(Which::Repeat, 1.0, 1.0), ("1/32t".to_string(), "gate 100%".to_string()), "up: the gate");
        // Pad travel for a part of the axis's travel past the dead zone, up or down.
        let y = |t: f32| 0.5 + 0.5 * (DEAD + (1.0 - DEAD) * t);
        assert_eq!(p(Which::Repeat, 0.5, y(0.6)).1, "gate 60%");
        assert_eq!(p(Which::Repeat, 0.5, 1.0 - y(0.36)).1, "phaser 45%");
        assert_eq!(p(Which::Repeat, 0.5, 1.0 - y(0.85)).1, "phaser + sends");
    }
}
