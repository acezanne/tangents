//! tg-stack's two pads, side by side, in tg-brick's family: the same plate, puck and mouse
//! ([`crate::ui::brick::interact`]); the gamepad's sticks move them when the panel is armed (see
//! `app::pad_map`). Their curves and words in the pads' helper ink.
//!
//! "volume" (the left stick): across the normal channel's volume (left "clean", right "roar"),
//! up the brite channel's (bottom "warm", top "glass"). Behind its puck, the output stage's
//! transfer curve at what those volumes drive it with: a straight diagonal while it is clean,
//! bending into an S as it breaks up (a faint dashed diagonal for reference).
//!
//! "tone" (the right stick): across bass (left "thin", right "deep"), up treble (bottom "dark",
//! top "bite"). Behind its puck, the tone stack's response from 40 Hz to 10 kHz with the mid
//! knob as it is: the stack's own scoop, its lows following the puck across, its highs up.
//!
//! The floor's pads (see the amp's `pedals`), a pair for each pedal, shown while it is on:
//!
//! The auto-wah's "sweep": across its sensitivity (left "shy", right "eager"), up its peak
//! (bottom "broad", top "sharp"); behind the puck, the filter's response where it rests and
//! where a full sweep takes it. Its "motion": across its decay (left "quick", right "slow"), up
//! where it starts (bottom "low", top "high"); behind the puck, the sweep's window on a
//! frequency line and how it lets go.
//!
//! The fuzz's "bite": across its drive (left "mild", right "fierce"), up its gate (bottom
//! "open", top "gated"); behind the puck, the second stage's curve. Its "nerve": across comp
//! (left "loose", right "pinched"), up stability (bottom "starved", top "steady"). Where the
//! fuzz squeals on its own, the pad is hatched as a danger zone (see `ui::danger`).
//!
//! The values under the pads read as the amp's dials do: 0 to 10.

use crate::ui::brick::{State, draw_axes, draw_plate, field, finish, interact, pointer, puck_at};
use crate::ui::theme::{self, ink};
use crate::ui::xy::XyInput;
use iced::widget::canvas::{self, Action, Event, Frame, Geometry, LineDash, Path, Stroke};
use iced::{Color, Element, Point, Rectangle, Renderer, Theme, mouse};
use soundcraft_dsp::plugins::stack::tone::{Knobs, response_db};
use soundcraft_dsp::AmpReading;
use soundcraft_dsp::plugins::stack::pitch::{Pitch, Steady};
use soundcraft_dsp::plugins::stack::pedals;
use soundcraft_dsp::plugins::stack::{STACK_INFO, drive_at, master_db, power_curve};

/// Which of the two pads.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Which {
    /// Pad 1 (the left stick): normal across, brite up.
    Volume,
    /// Pad 2 (the right stick): bass across, treble up.
    Tone,
    /// The auto-wah's: sensitivity across, peak up.
    Sweep,
    /// The auto-wah's: decay across, start up.
    Motion,
    /// The fuzz's: drive across, gate up.
    Bite,
    /// The fuzz's: comp across, stability up.
    Nerve,
}

impl Which {
    /// The parameters across and up.
    pub fn ids(self) -> [&'static str; 2] {
        match self {
            Which::Volume => ["normal", "brite"],
            Which::Tone => ["bass", "treble"],
            Which::Sweep => ["wah_sens", "wah_peak"],
            Which::Motion => ["wah_decay", "wah_start"],
            Which::Bite => ["fuzz_drive", "fuzz_gate"],
            Which::Nerve => ["fuzz_comp", "fuzz_stab"],
        }
    }

    /// Where a double-click puts the puck: the parameters' defaults.
    pub fn reset(self) -> (f32, f32) {
        let d = |id: &str| STACK_INFO.param(id).map_or(0.5, |p| p.default);
        let [a, b] = self.ids();
        (d(a), d(b))
    }

    pub fn name(self) -> &'static str {
        match self {
            Which::Volume => "volume",
            Which::Tone => "tone",
            Which::Sweep => "sweep",
            Which::Motion => "motion",
            Which::Bite => "bite",
            Which::Nerve => "nerve",
        }
    }

    /// What its values are called under the pad (across, up).
    pub fn short(self) -> [&'static str; 2] {
        match self {
            Which::Sweep => ["sens", "peak"],
            Which::Motion => ["decay", "start"],
            Which::Bite => ["drive", "gate"],
            Which::Nerve => ["comp", "stab"],
            _ => self.ids(),
        }
    }
}

/// The gain dial's readout: "+7.5", "0", "-11.0".
pub fn gain_text(d: f32) -> String {
    let d = if d.is_finite() { (10.0 * d).round() / 10.0 } else { 0.0 };
    if d == 0.0 { "0".to_string() } else { format!("{d:+.1}") }
}

/// Where the gain dial's danger zone begins (its travel): the right quarter.
pub const GAIN_DANGER: f32 = 0.75;
/// Where the room feedback's does: the right two thirds.
pub const FEEDBACK_DANGER: f32 = 1.0 / 3.0;
/// The fuzz squeals on its own past this (see `pedals::fuzz_squeal`).
pub const SQUEAL_FROM: f32 = 1.0 / 3.0;

/// What the floor's pads draw with besides their own two values.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Floor {
    pub mode: usize,
    pub range: usize,
    pub down: bool,
    pub start: f32,
    pub peak: f32,
    pub decay: f32,
    pub drive: f32,
}

/// A knob's travel as the amp's dial reads it: "5.0" (0 to 10).
pub fn dial(t: f32) -> String {
    format!("{:.1}", 10.0 * t.clamp(0.0, 1.0))
}

/// The master's readout: "-4.8 db", "off".
pub fn master_text(t: f32) -> String {
    master_db(t).map_or_else(|| "off".to_string(), |db| format!("{db:+.1} db"))
}

/// The input gain's readout: "+6 db", "0 db" (whole decibels: the slider is small).
pub fn input_text(db: f32) -> String {
    let db = if db.is_finite() { db.round() } else { 0.0 };
    if db == 0.0 { "0 db".to_string() } else { format!("{db:+.0} db") }
}

/// The feedback intensity's readout: "1" … "11".
pub fn intensity_text(v: f32) -> String {
    format!("{}", if v.is_finite() { v.round().clamp(1.0, 11.0) } else { 5.0 } as i32)
}

/// The condition in a word.
pub fn condition_word(c: f32) -> &'static str {
    match c {
        c if c < 0.08 => "mint",
        c if c < 0.3 => "kept",
        c if c < 0.6 => "gigged",
        c if c < 0.85 => "tired",
        _ => "trash",
    }
}

/// A tuner's readout, by track (see `app::mixer::Meters`): the amp's slot, the last reading
/// taken, and the steadied note with its cents.
#[derive(Debug, Clone, Copy, Default)]
pub struct Tuner {
    pub slot: usize,
    count: u32,
    steady: Steady,
    pub shown: Option<(i32, f32)>,
}

impl Tuner {
    /// A reading in: only a new analysis moves the readout.
    pub fn feed(&mut self, slot: usize, r: AmpReading) {
        if slot != self.slot {
            *self = Tuner { slot, ..Tuner::default() };
        }
        if r.count == self.count {
            return;
        }
        self.count = r.count;
        let p = (r.hz > 0.0).then_some(Pitch { hz: r.hz, clarity: r.clarity });
        self.shown = self.steady.feed(p);
    }
}

/// In tune within this many cents.
pub const IN_TUNE: f32 = 3.0;

/// The tuner's words: the note ("e2"), its cents ("+4"); a dash with no note.
pub fn tuner_words(shown: Option<(i32, f32)>) -> (String, String) {
    match shown {
        Some((n, c)) => (crate::model::scales::pitch_name(n.clamp(0, 127) as u8), format!("{:+.0}", c.round()).replace("+0", "0").replace("-0", "0")),
        None => ("–".into(), String::new()),
    }
}

/// The tuner's meter: a hairline from -50 to +50 cents, its centre marked, the needle a glowing
/// dot (the accent within [`IN_TUNE`] cents).
pub struct Meter {
    pub cents: Option<f32>,
}

impl<M> canvas::Program<M> for Meter {
    type State = ();

    fn draw(&self, _state: &(), renderer: &Renderer, _theme: &Theme, bounds: Rectangle, _cursor: mouse::Cursor) -> Vec<Geometry> {
        let mut f = Frame::new(renderer, bounds.size());
        let (w, h) = (bounds.width, bounds.height);
        let mid = (h / 2.0).round() + 0.5;
        let x_of = |c: f32| 4.0 + (w - 8.0) * (c.clamp(-50.0, 50.0) + 50.0) / 100.0;
        f.stroke(&Path::line(Point::new(x_of(-50.0), mid), Point::new(x_of(50.0), mid)), Stroke::default().with_width(1.0).with_color(ink(40)));
        for c in [-25.0f32, 25.0] {
            let x = x_of(c).round() + 0.5;
            f.stroke(&Path::line(Point::new(x, mid - 2.0), Point::new(x, mid + 2.0)), Stroke::default().with_width(1.0).with_color(ink(40)));
        }
        let x = x_of(0.0).round() + 0.5;
        f.stroke(&Path::line(Point::new(x, mid - 5.0), Point::new(x, mid + 5.0)), Stroke::default().with_width(1.0).with_color(ink(90)));
        if let Some(c) = self.cents {
            let color = if c.abs() <= IN_TUNE { theme::accent() } else { theme::text() };
            let at = Point::new(x_of(c), mid);
            f.stroke(&Path::line(Point::new(x, mid), at), Stroke::default().with_width(1.5).with_color(theme::fade(color, 0.5)));
            f.fill(&Path::circle(at, 5.0), theme::fade(color, 0.18));
            f.fill(&Path::circle(at, 2.5), color);
        }
        vec![f.into_geometry()]
    }
}

/// The tuner's meter, across what it is given.
pub fn meter<'a, M: 'a>(cents: Option<f32>) -> Element<'a, M> {
    canvas::Canvas::new(Meter { cents }).width(iced::Length::Fill).height(16).into()
}

pub struct Pad {
    pub which: Which,
    pub x: f32,
    pub y: f32,
    /// The mid knob (the tone pad's curve).
    pub mid: f32,
    /// The pedals' other settings (the floor's pads' grounds).
    pub floor: Floor,
    pub ink: Color,
    pub automated: bool,
    /// Its automation's route, dot and the hand's trail (see `xy_path`).
    pub route: crate::ui::xy_path::Glide,
}

/// The curve's clearing round the puck (its glow and a little air).
const CLEAR: f32 = 11.0;
/// Points along a curve.
const STEPS: usize = 72;

/// A pad filling what it is given (a square, see `pads::cell`).
pub fn view<'a, M: 'a>(pad: Pad, on: impl Fn(XyInput) -> M + 'a) -> Element<'a, M> {
    let e: Element<'a, XyInput> = canvas::Canvas::new(pad).width(iced::Length::Fill).height(iced::Length::Fill).into();
    e.map(on)
}

/// The output stage's curve at grid drive `d`, as a shape: input −1 … 1 to output −1 … 1
/// (scaled so its ends meet the corners).
pub fn transfer(u: f32, d: f32) -> f32 {
    if d < 1e-3 {
        return u;
    }
    let end = power_curve(d, 1.0).abs().max(1e-6);
    (power_curve(u * d, 1.0) / end).clamp(-1.0, 1.0)
}

/// How hard the volume pad's corner drives the output stage, as the curve shows it.
pub fn drive(normal: f32, brite: f32) -> f32 {
    // The feedback gives way as the stage clips: the curve's drive is the open loop's.
    (1.6 * drive_at(normal, brite)).min(3.0)
}

impl Pad {
    /// What it reads (see `pads::cell`): across, up.
    pub fn values(&self) -> (String, String) {
        let [a, b] = self.which.short();
        (format!("{a} {}", dial(self.x)), format!("{b} {}", dial(self.y)))
    }

    /// `points` as a thin line in the helper ink (a faint halo under it), broken round the puck.
    fn glow(&self, f: &mut Frame, points: &[Point], puck: Point) {
        let line = Path::new(|b| {
            let mut pen = false;
            for p in points {
                if p.distance(puck) < CLEAR {
                    pen = false;
                } else if pen {
                    b.line_to(*p);
                } else {
                    b.move_to(*p);
                    pen = true;
                }
            }
        });
        f.stroke(&line, Stroke::default().with_width(3.5).with_color(theme::pad_helper_at(0.16)));
        f.stroke(&line, Stroke::default().with_width(1.1).with_color(theme::pad_helper()));
    }

    /// The volume pad's ground: the transfer curve over a dashed diagonal.
    fn curve(&self, f: &mut Frame, fl: Rectangle, puck: Point) {
        let inset = 0.12;
        let (x0, x1) = (fl.x + fl.width * inset, fl.x + fl.width * (1.0 - inset));
        let (y0, y1) = (fl.y + fl.height * inset, fl.y + fl.height * (1.0 - inset));
        let at = |u: f32, v: f32| Point::new(x0 + (x1 - x0) * (u + 1.0) / 2.0, y1 - (y1 - y0) * (v + 1.0) / 2.0);
        f.stroke(
            &Path::line(at(-1.0, -1.0), at(1.0, 1.0)),
            Stroke { line_dash: LineDash { segments: &[2.0, 3.0], offset: 0 }, ..Stroke::default().with_width(1.0).with_color(ink(34)) },
        );
        let d = drive(self.x, self.y);
        let points: Vec<Point> = (0..=STEPS)
            .map(|i| {
                let u = -1.0 + 2.0 * i as f32 / STEPS as f32;
                at(u, transfer(u, d))
            })
            .collect();
        self.glow(f, &points, puck);
    }

    /// The tone pad's ground: the stack's response, 40 Hz to 10 kHz, -36 … 0 dB.
    fn response(&self, f: &mut Frame, fl: Rectangle, puck: Point) {
        let k = Knobs { bass: f64::from(self.x), mid: f64::from(self.mid), treble: f64::from(self.y), drift: [1.0; 4] };
        let (lo, hi) = (40.0f64, 10_000.0f64);
        let (top, bottom) = (fl.y + fl.height * 0.1, fl.y + fl.height * 0.9);
        let points: Vec<Point> = (0..=STEPS)
            .map(|i| {
                let t = i as f64 / STEPS as f64;
                let db = response_db(&k, lo * (hi / lo).powf(t)).clamp(-36.0, 0.0) as f32;
                Point::new(fl.x + fl.width * t as f32, top + (bottom - top) * (-db / 36.0))
            })
            .collect();
        // Faint ticks at 100 Hz and 1 kHz on the bottom edge.
        for hz in [100.0f64, 1000.0] {
            let x = (fl.x + fl.width * ((hz / lo).ln() / (hi / lo).ln()) as f32).round() + 0.5;
            let y = fl.y + fl.height;
            f.stroke(&Path::line(Point::new(x, y - 3.0), Point::new(x, y)), Stroke::default().with_width(1.0).with_color(theme::pad_helper_at(0.6)));
        }
        self.glow(f, &points, puck);
    }
}

impl Pad {
    /// A frequency (Hz) along a pad's field: 40 Hz to 10 kHz.
    fn hz_x(fl: Rectangle, hz: f32) -> f32 {
        fl.x + fl.width * ((hz.clamp(40.0, 10_000.0) / 40.0).ln() / 250f32.ln())
    }

    /// The sweep pad's ground: the filter's response at rest (faint) and swept all the way.
    fn filter(&self, f: &mut Frame, fl: Rectangle, puck: Point) {
        let (rest, top) = pedals::wah_window(self.floor.range, self.floor.start);
        let q = pedals::wah_q(self.y);
        let (top_y, bottom_y) = (fl.y + fl.height * 0.12, fl.y + fl.height * 0.9);
        let curve = |fc: f32| -> Vec<Point> {
            (0..=STEPS)
                .map(|i| {
                    let t = i as f32 / STEPS as f32;
                    let db = pedals::wah_response_db(self.floor.mode, q, fc, 40.0 * 250f32.powf(t)).clamp(-30.0, 12.0);
                    Point::new(fl.x + fl.width * t, top_y + (bottom_y - top_y) * (12.0 - db) / 42.0)
                })
                .collect()
        };
        let (near, far) = if self.floor.down { (top, rest) } else { (rest, top) };
        let faint = Path::new(|b| {
            for (i, p) in curve(far).iter().enumerate() {
                if i == 0 { b.move_to(*p) } else { b.line_to(*p) }
            }
        });
        f.stroke(
            &faint,
            Stroke { line_dash: LineDash { segments: &[2.0, 3.0], offset: 0 }, ..Stroke::default().with_width(1.0).with_color(ink(34)) },
        );
        self.glow(f, &curve(near), puck);
    }

    /// The motion pad's ground: the sweep's window on the frequency line (a bar from where it
    /// rests to its top), and over it how the filter lets go (a decay as long as the puck is
    /// far right).
    fn window(&self, f: &mut Frame, fl: Rectangle, puck: Point) {
        let (rest, top) = pedals::wah_window(self.floor.range, self.y);
        let y = fl.y + fl.height * 0.78;
        let (x0, x1) = (Self::hz_x(fl, rest), Self::hz_x(fl, top));
        self.glow(f, &[Point::new(x0, y - 4.0), Point::new(x0, y), Point::new(x1, y), Point::new(x1, y - 4.0)], puck);
        for hz in [100.0f32, 1000.0] {
            let x = Self::hz_x(fl, hz).round() + 0.5;
            let foot = fl.y + fl.height;
            f.stroke(
                &Path::line(Point::new(x, foot - 3.0), Point::new(x, foot)),
                Stroke::default().with_width(1.0).with_color(theme::pad_helper_at(0.6)),
            );
        }
        // The let-go: an exponential fall across the field, slower to the right.
        let tau = 0.06 + 0.9 * self.x * self.x;
        let (hi, lo) = (fl.y + fl.height * 0.14, fl.y + fl.height * 0.62);
        let points: Vec<Point> = (0..=STEPS)
            .map(|i| {
                let t = i as f32 / STEPS as f32;
                Point::new(fl.x + fl.width * (0.08 + 0.84 * t), lo - (lo - hi) * (-t / tau).exp())
            })
            .collect();
        self.glow(f, &points, puck);
    }

    /// The bite pad's ground: the second stage's curve over a dashed diagonal.
    fn stage(&self, f: &mut Frame, fl: Rectangle, puck: Point) {
        let inset = 0.12;
        let (x0, x1) = (fl.x + fl.width * inset, fl.x + fl.width * (1.0 - inset));
        let (y0, y1) = (fl.y + fl.height * inset, fl.y + fl.height * (1.0 - inset));
        let at = |u: f32, v: f32| Point::new(x0 + (x1 - x0) * (u + 1.0) / 2.0, y1 - (y1 - y0) * (v + 1.0) / 2.0);
        f.stroke(
            &Path::line(at(-1.0, -1.0), at(1.0, 1.0)),
            Stroke { line_dash: LineDash { segments: &[2.0, 3.0], offset: 0 }, ..Stroke::default().with_width(1.0).with_color(ink(34)) },
        );
        let points: Vec<Point> = (0..=STEPS)
            .map(|i| {
                let u = -1.0 + 2.0 * i as f32 / STEPS as f32;
                at(u, pedals::fuzz_curve(u, self.x, self.y).clamp(-1.0, 1.0))
            })
            .collect();
        self.glow(f, &points, puck);
    }

    /// The nerve pad's ground: its danger zone, where the fuzz squeals on its own at this drive.
    fn nerve(&self, f: &mut Frame, fl: Rectangle) {
        let drive = self.floor.drive;
        crate::ui::danger::hatch(f, fl, crate::ui::danger::zone(), |p| squeals(drive, (p.x - fl.x) / fl.width, 1.0 - (p.y - fl.y) / fl.height));
    }
}

/// Whether the fuzz squeals on its own at these knobs (the nerve pad's danger zone).
pub fn squeals(drive: f32, comp: f32, stab: f32) -> bool {
    pedals::fuzz_squeal(drive, comp, stab).0 > SQUEAL_FROM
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
        let puck = puck_at(size, (self.x, self.y));
        draw_plate(&mut f, size, state.hot());
        let words = match self.which {
            Which::Volume => {
                self.curve(&mut f, fl, puck);
                ["glass", "warm", "clean", "roar"]
            }
            Which::Tone => {
                self.response(&mut f, fl, puck);
                ["bite", "dark", "thin", "deep"]
            }
            Which::Sweep => {
                self.filter(&mut f, fl, puck);
                ["sharp", "broad", "shy", "eager"]
            }
            Which::Motion => {
                self.window(&mut f, fl, puck);
                ["high", "low", "quick", "slow"]
            }
            Which::Bite => {
                self.stage(&mut f, fl, puck);
                ["gated", "open", "mild", "fierce"]
            }
            Which::Nerve => {
                self.nerve(&mut f, fl);
                ["steady", "starved", "loose", "pinched"]
            }
        };
        draw_axes(&mut f, size, words);
        finish(f, renderer, cursor.position_in(bounds), fl, puck, state, self.automated, &self.route, self.ink)
    }

    fn mouse_interaction(&self, state: &State, bounds: Rectangle, cursor: mouse::Cursor) -> mouse::Interaction {
        pointer(state, bounds, cursor, puck_at(bounds.size(), (self.x, self.y)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_readouts_read_as_dials() {
        assert_eq!((dial(0.0), dial(0.5), dial(1.0)), ("0.0".to_string(), "5.0".to_string(), "10.0".to_string()));
        assert_eq!(master_text(0.0), "off");
        assert_eq!(master_text(1.0), "+6.0 db");
        assert_eq!((condition_word(0.0), condition_word(1.0)), ("mint", "trash"));
        assert_eq!(tuner_words(None), ("–".to_string(), String::new()));
        assert_eq!(tuner_words(Some((40, 4.4))), ("e2".to_string(), "+4".to_string()));
        assert_eq!(tuner_words(Some((69, -0.3))), ("a4".to_string(), "0".to_string()));
        assert_eq!(intensity_text(5.0), "5");
        assert_eq!(intensity_text(10.6), "11");
        assert_eq!((input_text(0.0), input_text(-0.3), input_text(17.6), input_text(-12.0)), ("0 db".into(), "0 db".into(), "+18 db".into(), "-12 db".into()));
        let p = Pad {
            which: Which::Tone,
            x: 0.3,
            y: 0.7,
            mid: 0.5,
            floor: Floor::default(),
            ink: Color::WHITE,
            automated: false,
            route: Default::default(),
        };
        assert_eq!(p.values(), ("bass 3.0".to_string(), "treble 7.0".to_string()));
        assert_eq!((gain_text(0.0), gain_text(0.04), gain_text(7.5), gain_text(-11.0)), ("0".into(), "0".into(), "+7.5".into(), "-11.0".into()));
    }

    #[test]
    fn the_nerve_pads_danger_zone_is_where_the_fuzz_squeals() {
        // As it comes (steady) it never does; starved it does; the zone grows with comp and drive.
        assert!(!squeals(1.0, 1.0, 1.0) && !squeals(0.6, 0.3, 1.0));
        assert!(squeals(0.6, 0.3, 0.2));
        let edge = |drive: f32, comp: f32| (0..=100).rev().map(|i| i as f32 / 100.0).find(|s| squeals(drive, comp, *s)).unwrap_or(0.0);
        assert!(edge(0.6, 1.0) > edge(0.6, 0.0) && edge(1.0, 0.5) > edge(0.5, 0.5));
    }

    #[test]
    fn the_curve_is_straight_when_clean_and_bends_when_driven() {
        let bend = |d: f32| (transfer(0.5, d) - 0.5).abs();
        assert!(bend(drive(0.1, 0.0)) < 0.03, "clean: {}", bend(drive(0.1, 0.0)));
        assert!(bend(drive(1.0, 1.0)) > 0.25, "driven: {}", bend(drive(1.0, 1.0)));
        assert!((transfer(1.0, 2.0) - 1.0).abs() < 1e-6 && (transfer(-1.0, 2.0) + 1.0).abs() < 1e-6);
    }
}
