//! The built-in synth's two pads (see `pads` for their place), in the tg- pads' family (the
//! same plate, puck, crosshair and mouse, [`crate::ui::brick::interact`]):
//!
//! - "filter": across the cutoff (on its own log taper, as its fader was), up the resonance.
//!   Behind the puck, the filter's response: low-pass, a peak at the cutoff as high as the
//!   resonance makes it.
//! - "filter env": across the envelope's amount (left: it closes the filter, the middle nothing,
//!   right: it opens it), up its attack (bottom fast, top slow). Behind the puck, the
//!   envelope's shape over the cutoff: up or down by the amount, rising over the attack, then
//!   its decay to the sustain.
//!
//!
//! tg-piano's two pads are of the same family:
//!
//! - "filter": the same as the synth's (its cutoff and resonance, the same filter).
//! - "dynamics": across the noise gate (left off, then its threshold rising), up the
//!   compression (bottom none, top squeezed hard, its makeup keeping the level). Behind the puck,
//!   the transfer curve: input level across, output up, cut under the gate's threshold, bent
//!   over the compressor's.
//!
//! tg-mid's two:
//!
//! - "filter": the same as the synth's (its cutoff and resonance; fully open, the sound as the
//!   bank makes it).
//! - "space": across the chorus, up the reverb. Behind the puck, a note's sound over time: a
//!   strike and its tail, longer as the reverb rises, doubled into wavering copies as the
//!   chorus widens.
//!
//! The pads and the synth's parameters are one: moving a pad sets them (a lane on them is
//! written, as a fader writes it).

use crate::ui::brick::{State, draw_axes, draw_plate, field, finish, interact, pointer, puck_at};
use crate::ui::theme::{self, ink};
use crate::ui::xy::XyInput;
use iced::widget::canvas::{self, Action, Event, Frame, Geometry, LineDash, Path, Stroke};
use iced::{Color, Element, Length, Point, Rectangle, Renderer, Theme, mouse};

/// Which of the two.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Which {
    Filter,
    Env,
    /// tg-piano's.
    PianoFilter,
    PianoDynamics,
    /// tg-mid's.
    MidFilter,
    MidSpace,
}

impl Which {
    /// The parameters across and up.
    pub fn ids(self) -> [&'static str; 2] {
        match self {
            Which::Filter | Which::PianoFilter | Which::MidFilter => ["cutoff", "resonance"],
            Which::MidSpace => ["chorus", "reverb"],
            Which::Env => ["filter_env_amount", "filter_attack"],
            Which::PianoDynamics => ["gate", "compress"],
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Which::Filter | Which::PianoFilter | Which::MidFilter => "filter",
            Which::MidSpace => "space",
            Which::Env => "filter env",
            Which::PianoDynamics => "dynamics",
        }
    }
}

pub struct Pad {
    pub which: Which,
    /// Travel 0..1 of the two parameters (across, up).
    pub x: f32,
    pub y: f32,
    /// The filter envelope's decay and sustain (travel 0..1), for its shape.
    pub decay: f32,
    pub sustain: f32,
    pub ink: Color,
    pub automated: bool,
    /// Its automation's route, dot and the hand's trail (see `xy_path`).
    pub route: crate::ui::xy_path::Glide,
}

/// A pad across what it is given, [`crate::ui::pads::PAD_H`] tall.
pub fn view<'a, M: 'a>(pad: Pad, on: impl Fn(XyInput) -> M + 'a) -> Element<'a, M> {
    let e: Element<'a, XyInput> = canvas::Canvas::new(pad).width(Length::Fill).height(crate::ui::pads::PAD_H).into();
    e.map(on)
}

/// A two-pole low-pass's level (dB) at `f` over its cutoff, with resonance travel `r`.
pub fn response_db(f: f32, r: f32) -> f32 {
    let q = 0.5 + 9.5 * r.clamp(0.0, 1.0).powi(2);
    let w2 = f * f;
    let mag = 1.0 / ((1.0 - w2).powi(2) + w2 / (q * q)).sqrt();
    20.0 * mag.max(1e-6).log10()
}

impl Pad {
    /// The filter's response over the field: the cutoff at the puck's x, -36..+18 dB.
    fn response(&self, f: &mut Frame, fl: Rectangle) {
        let (lo, hi) = (-36.0, 18.0);
        let zero = fl.y + fl.height * (hi / (hi - lo));
        f.stroke(
            &Path::line(Point::new(fl.x, zero), Point::new(fl.x + fl.width, zero)),
            Stroke { line_dash: LineDash { segments: &[1.0, 3.0], offset: 0 }, ..Stroke::default().with_width(1.0).with_color(ink(26)) },
        );
        // The field spans about ten octaves; the cutoff sits at the puck.
        let octaves = 10.0;
        let path = Path::new(|b| {
            let steps = 96;
            for i in 0..=steps {
                let u = i as f32 / steps as f32;
                let ratio = 2f32.powf((u - self.x) * octaves);
                let db = response_db(ratio, self.y).clamp(lo, hi);
                let p = Point::new(fl.x + fl.width * u, fl.y + fl.height * (hi - db) / (hi - lo));
                if i == 0 { b.move_to(p) } else { b.line_to(p) }
            }
        });
        f.stroke(&path, Stroke::default().with_width(1.25).with_color(theme::fade(self.ink, 0.75)));
    }

    /// The dynamics' transfer curve: input -72 … 0 dBFS across, output up (the dashed diagonal:
    /// unchanged), cut under the gate's threshold, bent over the compressor's and lifted by its
    /// makeup.
    fn transfer(&self, f: &mut Frame, fl: Rectangle) {
        use soundcraft_dsp::plugins::piano::{COMP_KNEE, comp_curve, gate_threshold, makeup_db};
        let span = 72.0;
        let at = |db_in: f32, db_out: f32| {
            Point::new(fl.x + fl.width * (db_in + span) / span, fl.y + fl.height * (1.0 - ((db_out + span) / span).clamp(0.0, 1.0)))
        };
        f.stroke(
            &Path::line(at(-span, -span), at(0.0, 0.0)),
            Stroke { line_dash: LineDash { segments: &[1.0, 3.0], offset: 0 }, ..Stroke::default().with_width(1.0).with_color(ink(26)) },
        );
        let gate = gate_threshold(self.x);
        let (thr, ratio) = comp_curve(self.y);
        let makeup = makeup_db(self.y);
        let path = Path::new(|b| {
            let steps = 72;
            let mut open = false;
            for i in 0..=steps {
                let l = -span + span * i as f32 / steps as f32;
                if gate.is_some_and(|g| l < g) {
                    open = false;
                    continue;
                }
                let out = l - soundcraft_dsp::plugins::basics::reduction(l, thr, ratio, COMP_KNEE) + makeup;
                if open {
                    b.line_to(at(l, out));
                } else {
                    // The gate's edge: a drop to the floor, then the curve.
                    if gate.is_some() {
                        b.move_to(at(l, -span));
                        b.line_to(at(l, out));
                    } else {
                        b.move_to(at(l, out));
                    }
                    open = true;
                }
            }
        });
        f.stroke(&path, Stroke::default().with_width(1.25).with_color(theme::fade(self.ink, 0.75)));
    }

    /// A note's sound over time (left to right, level up from the floor): the strike, then its
    /// tail, which the reverb lengthens; the chorus doubles it into two wavering copies, apart as
    /// far as it is wide.
    fn space(&self, f: &mut Frame, fl: Rectangle) {
        let floor = fl.y + fl.height - 2.0;
        f.stroke(
            &Path::line(Point::new(fl.x, floor), Point::new(fl.x + fl.width, floor)),
            Stroke { line_dash: LineDash { segments: &[1.0, 3.0], offset: 0 }, ..Stroke::default().with_width(1.0).with_color(ink(26)) },
        );
        let top = fl.height * 0.78;
        let tail = 0.06 + 0.55 * self.y.clamp(0.0, 1.0);
        let level = |u: f32| if u < 0.03 { u / 0.03 } else { (-(u - 0.03) / tail).exp() };
        let curve = |wobble: f32| {
            Path::new(|b| {
                let steps = 96;
                for i in 0..=steps {
                    let u = i as f32 / steps as f32;
                    let w = 1.0 + wobble * (std::f32::consts::TAU * 4.0 * u).sin();
                    let p = Point::new(fl.x + fl.width * u, floor - top * (level(u) * w).clamp(0.0, 1.1));
                    if i == 0 { b.move_to(p) } else { b.line_to(p) }
                }
            })
        };
        let x = self.x.clamp(0.0, 1.0);
        if x > 0.0 {
            for side in [-1.0, 1.0] {
                f.stroke(&curve(side * 0.22 * x), Stroke::default().with_width(1.0).with_color(theme::fade(self.ink, 0.2 + 0.3 * x)));
            }
        }
        f.stroke(&curve(0.0), Stroke::default().with_width(1.25).with_color(theme::fade(self.ink, 0.75)));
    }

    /// The envelope over the cutoff: from the middle line up (or down) by the amount, the attack
    /// as wide as it is slow, then the decay to the sustain and a held stretch.
    fn envelope(&self, f: &mut Frame, fl: Rectangle) {
        let mid = fl.y + fl.height / 2.0;
        f.stroke(
            &Path::line(Point::new(fl.x, mid), Point::new(fl.x + fl.width, mid)),
            Stroke { line_dash: LineDash { segments: &[1.0, 3.0], offset: 0 }, ..Stroke::default().with_width(1.0).with_color(ink(26)) },
        );
        let amount = self.x * 2.0 - 1.0;
        let peak = mid - amount * fl.height * 0.42;
        let level = mid - amount * self.sustain.clamp(0.0, 1.0) * fl.height * 0.42;
        let a = fl.width * (0.04 + 0.42 * self.y);
        let d = fl.width * (0.04 + 0.3 * self.decay.clamp(0.0, 1.0));
        let x0 = fl.x;
        let path = Path::new(|b| {
            b.move_to(Point::new(x0, mid));
            b.line_to(Point::new(x0 + a, peak));
            b.quadratic_curve_to(Point::new(x0 + a + d * 0.2, level), Point::new(x0 + a + d, level));
            b.line_to(Point::new(fl.x + fl.width, level));
        });
        f.stroke(&path, Stroke::default().with_width(1.25).with_color(theme::fade(self.ink, 0.75)));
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
        let fl = field(size);
        draw_plate(&mut f, size, state.hot());
        match self.which {
            Which::Filter | Which::PianoFilter | Which::MidFilter => self.response(&mut f, fl),
            Which::MidSpace => self.space(&mut f, fl),
            Which::Env => self.envelope(&mut f, fl),
            Which::PianoDynamics => self.transfer(&mut f, fl),
        }
        let words = match self.which {
            Which::Filter | Which::PianoFilter | Which::MidFilter => ["ringing", "flat", "dark", "bright"],
            Which::MidSpace => ["hall", "dry", "plain", "wide"],
            Which::Env => ["slow", "fast", "closes", "opens"],
            Which::PianoDynamics => ["squeezed", "open", "no gate", "gated"],
        };
        draw_axes(&mut f, size, words);
        finish(f, renderer, fl, puck_at(size, (self.x, self.y)), state, self.automated, &self.route, self.ink)
    }

    fn mouse_interaction(&self, state: &State, bounds: Rectangle, cursor: mouse::Cursor) -> mouse::Interaction {
        pointer(state, bounds, cursor)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_response_is_flat_below_the_cutoff_peaks_with_resonance_and_falls_above() {
        assert!(response_db(0.01, 0.0).abs() < 0.1);
        assert!(response_db(4.0, 0.0) < -20.0);
        assert!(response_db(1.0, 1.0) > 15.0, "{}", response_db(1.0, 1.0));
        assert!(response_db(1.0, 0.0) < -5.0);
    }
}
