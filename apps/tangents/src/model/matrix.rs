//! The global modulation matrix: what it holds (kept in the tangents file, undoable) and the
//! signal maths, pure and unit tested. The app turns it into the mix engine's table
//! (`soundcraft_mix::Modulation`, see `app::matrix`).
//!
//! A matrix is an ordered list of rows (connections). Each row takes a **source**, runs it
//! through a chain of **transformers** (stage one: the standard one, always there) and drives
//! one or more **targets** (at most [`MAX_TARGETS`]; at most [`MAX_ROWS`] rows).
//!
//! **Sources** give a unipolar 0…1 signal over the arrangement (one pass):
//! - a *curve* ([`Curve`]): strokes drawn in its own rectangle, x 0…1 across the arrangement
//!   (it stretches with it), y 0 at the bottom … 1 at the top. Curves are named and shared: any
//!   number of rows can use one;
//! - a *canvas shape*: any shape on the canvas (by its place in the canvas' list), its y over
//!   its own time span, normalised to its own vertical extent; outside its span it holds the
//!   nearer end. It still plays its notes as before; edits on the canvas reach the row at once.
//!
//! Where strokes leave gaps ([`value_at`]): the stroke under the time; between strokes the last
//! value holds; before the first stroke, its first value. Where strokes overlap, the one drawn
//! last wins.
//!
//! **Order of operations**, fixed: source → (tangent) → speed → depth (inversion) → gain and
//! clip → each target's range.
//!
//! **The standard transformer** ([`Standard`]), an xy pad and a gain:
//! - x: speed in musical steps ([`SPEEDS`]): ×1 in the middle, faster to the left (×1.5 … ×16),
//!   slower to the right (÷1.5 … ÷16). Slower spans several passes of the arrangement, counted
//!   from where playback started (an export with repeats renders it the same).
//! - y: inversion depth, +1 at the bottom (as drawn, the default) … 0 in the middle (flat at
//!   0.5) … -1 at the top (upside down): `out = 0.5 + depth · (in - 0.5)`.
//! - "tangent": the source's slope instead of the source (see [`tangent`]).
//! - gain ([`gain_at`], ×-8 … ×8, ×0 in the middle, log taper either way): applied with the depth
//!   around the middle and clipped to 0…1, `out = clamp(0.5 + gain · depth · (in - 0.5), 0, 1)`;
//!   cranked up it squares a curve off at the rails. Its sign and the depth's multiply: below 0
//!   either turns the source over, both together leave it as drawn.
//!
//! **Controllers** (a source too: MIDI, a gamepad, the performance panel, see `controls`) give
//! their value as it is now, served by the controls thread: no speed (it has no cycle); instead
//! a **slew** (the value glides to where the controller is, [`Standard::slew`] seconds) and,
//! in place of the tangent, the **rate** of change. The depth, the gain and the targets work as
//! for the others. The performance panel's pads and sliders ([`PerfControl`]) are kept here
//! (adding, renaming and removing one is an undo step); where they are set is kept beside the
//! matrix in the tangents file, not in the undo history (see `model::project::Perf`).
//!
//! **Targets** each have their own range ([`Link`]: min … max of the parameter's travel, the
//! whole travel by default; min above max maps upside down, allowed): `v = min + out · (max -
//! min)`. [`SUM_RULE`] says how several rows on one parameter combine.
//!
//! **Selectors** ([`What::Chord`], [`What::Part`]) are targets with options instead of a
//! travel: the value picks one in equal zones, with a little hysteresis at the edges
//! ([`zone`]). The first row on a selector decides it. A button or pad gives the two ends of its
//! range: pressed, the option at its max; let go, the one at its min (a range from "off" to V
//! plays V while held). There is no latch: a press that picks an option for good is not a
//! mapping the matrix has.

use crate::model::shapes::{Pt, Shape};
use serde::{Deserialize, Serialize};

pub const MAX_ROWS: usize = soundcraft_mix::MOD_MAX_CONNECTIONS;
pub const MAX_TARGETS: usize = soundcraft_mix::MOD_MAX_TARGETS;

/// The speed steps, slowest-first index `-7..=7` mapped through [`speed_ratio`]: cycles per
/// arrangement pass.
pub const SPEEDS: [(f64, &str); 15] = [
    (16.0, "×16"),
    (8.0, "×8"),
    (6.0, "×6"),
    (4.0, "×4"),
    (3.0, "×3"),
    (2.0, "×2"),
    (1.5, "×1.5"),
    (1.0, "×1"),
    (1.0 / 1.5, "÷1.5"),
    (0.5, "÷2"),
    (1.0 / 3.0, "÷3"),
    (0.25, "÷4"),
    (1.0 / 6.0, "÷6"),
    (0.125, "÷8"),
    (1.0 / 16.0, "÷16"),
];
/// The speed steps either side of ×1.
pub const SPEED_STEPS: i8 = 7;

/// Step `step` (-7 fastest … 0 ×1 … 7 slowest): the ratio and its label.
pub fn speed(step: i8) -> (f64, &'static str) {
    let i = usize::try_from(i16::from(step.clamp(-SPEED_STEPS, SPEED_STEPS)) + i16::from(SPEED_STEPS)).unwrap_or(7);
    SPEEDS[i]
}

pub fn speed_ratio(step: i8) -> f64 {
    speed(step).0
}

/// The pad's x (0 left … 1 right) as a speed step, snapped to the nearest.
pub fn step_at(x: f32) -> i8 {
    let n = f32::from(SPEED_STEPS);
    ((x.clamp(0.0, 1.0) * 2.0 - 1.0) * n).round() as i8
}

/// Where speed step `step` sits on the pad (0 left … 1 right).
pub fn step_x(step: i8) -> f32 {
    (f32::from(step.clamp(-SPEED_STEPS, SPEED_STEPS)) / f32::from(SPEED_STEPS) + 1.0) / 2.0
}

/// The standard transformer's settings.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Standard {
    /// Speed step (see [`speed`]).
    #[serde(default)]
    pub speed: i8,
    /// Inversion depth, -1 … 1 (1: as drawn).
    #[serde(default = "one")]
    pub depth: f32,
    /// The source's slope instead of the source.
    #[serde(default)]
    pub tangent: bool,
    /// ×-8 … ×8, below 0 upside down (see [`gain_at`]).
    #[serde(default = "one")]
    pub gain: f32,
    /// A controller's slew, seconds (0: none; others ignore it).
    #[serde(default, skip_serializing_if = "is_zero")]
    pub slew: f32,
}

fn is_zero(v: &f32) -> bool {
    *v == 0.0
}

/// The slew at slider position `p` (0 … 1): squared, so the short ones get the room.
pub fn slew_at(p: f32) -> f32 {
    let p = p.clamp(0.0, 1.0);
    crate::controls::SLEW_MAX * p * p
}

/// Where slew `s` sits on its slider (the inverse of [`slew_at`]).
pub fn slew_pos(s: f32) -> f32 {
    (s.max(0.0) / crate::controls::SLEW_MAX).sqrt().clamp(0.0, 1.0)
}

/// The slew as text: "slew off", "slew 0.25 s".
pub fn slew_text(s: f32) -> String {
    if s < 0.005 { "slew off".into() } else { format!("slew {s:.2} s") }
}

fn one() -> f32 {
    1.0
}

impl Default for Standard {
    fn default() -> Standard {
        Standard { speed: 0, depth: 1.0, tangent: false, gain: 1.0, slew: 0.0 }
    }
}

impl Standard {
    /// The pad's puck: x 0…1 (speed), y 0 bottom … 1 top (depth 1 … -1).
    pub fn puck(&self) -> (f32, f32) {
        (step_x(self.speed), (1.0 - self.depth.clamp(-1.0, 1.0)) / 2.0)
    }

    /// The settings at puck `(x, y)` (x snapped to a speed step).
    pub fn at(&self, x: f32, y: f32) -> Standard {
        Standard { speed: step_at(x), depth: (1.0 - 2.0 * y.clamp(0.0, 1.0)).clamp(-1.0, 1.0), ..*self }
    }

    /// One value through the depth and the gain, clipped to 0 … 1 (what the engine does).
    pub fn apply(&self, v: f32) -> f32 {
        soundcraft_mix::mod_shape(v, self.depth.clamp(-1.0, 1.0), self.gain.clamp(-GAIN_MAX, GAIN_MAX))
    }
}

/// A transformer in a row's chain. Stage one has the standard one only; the list leaves room.
/// (A row's physics, see `Row::physics`, is a field of its own, so files stay readable by
/// versions without it.)
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Transformer {
    Standard(Standard),
}

/// A drawn curve source.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Curve {
    pub id: u64,
    pub name: String,
    /// Strokes in curve space: `t` 0…1 across the arrangement, `d` 0 (bottom) … 1 (top).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub strokes: Vec<Shape>,
}

/// What a row reads.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Source {
    /// A curve of the matrix, by id.
    Curve { id: u64 },
    /// A canvas shape, by its place in the canvas' shapes.
    Shape { index: usize },
    /// A controller, live (see `controls`).
    Control { control: crate::controls::Control },
    /// A physics tangent of a canvas shape, by its id (see `model::physics`): the ball.
    Tangent { id: u64 },
}

impl Source {
    pub fn control(&self) -> Option<&crate::controls::Control> {
        match self {
            Source::Control { control } => Some(control),
            _ => None,
        }
    }

    /// The device whose sensor it reads (its track and slot), if it reads one.
    pub fn sensor(&self) -> Option<(u64, &Slot)> {
        match self {
            Source::Control { control: crate::controls::Control::Sensor { track, slot, .. } } => Some((*track, slot)),
            _ => None,
        }
    }
}

/// What a performance control is: an xy pad (two sources, across and up) or a slider (one).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PerfKind {
    Pad,
    Slider,
}

/// A control on the performance panel.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PerfControl {
    pub id: u64,
    pub name: String,
    pub kind: PerfKind,
}

/// The plugin slot a parameter target is on.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Slot {
    /// The track's instrument.
    Instrument,
    /// Insert `slot`, holding `plugin` (another plugin there later is not this target).
    Insert { slot: u8, plugin: String },
}

/// What a target modulates on its track.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum What {
    Volume,
    Pan,
    /// Send `n` (aux n + 1).
    Send {
        n: u8,
    },
    Param {
        slot: Slot,
        param: String,
    },
    /// The velocity of a drum row's hits (its pitch).
    Velocity {
        pitch: u8,
    },
    /// A drum track's variance: 0 intensity, 1 predictability.
    Variance {
        which: u8,
    },
    /// Performance control `id`'s value (axis 0 across or a slider, 1 up): a curve moves the
    /// control, and the rows the control feeds follow (its target's track is 0).
    Perf {
        id: u64,
        axis: u8,
    },
    /// Main's aux solo (on its track): the aux returns alone, on from a half (see
    /// `app::aux_solo`).
    AuxSolo,
    /// A physics setting (`soundcraft_mix::physics::Param` index) of a shape's tangent or of a
    /// row's physics transformer, by the tangent's or the row's id (they share the matrix's
    /// ids): the app bakes it into that ball's path (its target's track is 0).
    Physics { owner: u64, param: u8 },
    /// The chord field's chord, a selector (its target's track is 0): off, then the basic chord
    /// of each degree the scale has, across the travel in equal zones (see [`zone`]).
    Chord,
    /// The part playing, a selector (its target's track is 0): off (none), then A, B, C …
    Part,
    /// A canvas shape's offset or scale (see `model::shape_xf`), by the shape's id (its
    /// target's track is 0): the app moves the shape, the engine never sees it.
    ShapeXf { shape: u64, field: crate::model::shape_xf::Field },
    /// A track's bend range (semitones): the pitch bend its canvas slides are sent as to a
    /// plug-in or a MIDI device (see `soundcraft_mix::slides`).
    BendRange,
    /// A setting of the chord field (its target's track is 0): the depth and its dimming the
    /// mixer reads at each note, the others change in steps (see `app::chord_auto`).
    ChordSet { param: crate::model::chord_params::ChordParam },
    /// How much later or earlier than written a track's notes sound (`pitch`: a drum row's hits
    /// alone): a drawn curve's, made into a table of its own (see `app::time_warp`), the matrix's
    /// engine never sees it.
    TimeWarp {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pitch: Option<u8>,
    },
    /// An audio track's gain, before its effects and its fader: silence, as it is in the middle,
    /// twice as loud (see `soundcraft_mix::gain_set`).
    Gain,
    /// A drum row's mute, by the row (it stays on it whatever note the instrument has it on): on
    /// from a half (see `app::row_mutes`).
    RowMute {
        row: u8,
    },
    /// A track's notes: a canvas shape's play there too (see `app::sends`). No travel: the app
    /// writes the notes, the engine never sees it.
    Notes,
}

impl What {
    /// A selector of the chord row (see [`zone`]): the app chooses, the engine never sees it.
    pub fn selector(&self) -> bool {
        matches!(self, What::Chord | What::Part)
    }
}

/// How far past a zone's edges (a share of the zone's width, at most [`HYSTERESIS_MAX`] of the
/// travel) a selector stays on the option it is on, so a value resting on an edge does not
/// chatter between two.
pub const HYSTERESIS: f32 = 0.2;
pub const HYSTERESIS_MAX: f32 = 0.03;

/// The option (0 … `n` - 1) a selector's value `v` (0 … 1) picks out of `n` in equal zones,
/// `held` the one it is on (it stays while `v` is within its zone widened by the hysteresis).
pub fn zone(v: f32, n: usize, held: Option<usize>) -> usize {
    if n <= 1 {
        return 0;
    }
    let v = if v.is_finite() { v.clamp(0.0, 1.0) } else { 0.0 };
    let w = 1.0 / n as f32;
    if let Some(c) = held.filter(|c| *c < n) {
        let h = (w * HYSTERESIS).min(HYSTERESIS_MAX);
        if v >= c as f32 * w - h && v <= (c + 1) as f32 * w + h {
            return c;
        }
    }
    ((v * n as f32).floor() as usize).min(n - 1)
}

/// The middle of option `i`'s zone of `n` (where a range set to pick it rests).
pub fn zone_middle(i: usize, n: usize) -> f32 {
    if n == 0 { 0.5 } else { ((i.min(n - 1) as f32 + 0.5) / n as f32).clamp(0.0, 1.0) }
}

/// How rows on one parameter combine, as the owner reads it.
pub const SUM_RULE: &str =
    "the first row on a parameter sets it within its range; each further row adds how far it is from the middle of its own range";

/// The gain's top (its bottom is as far below 0: the signal upside down).
pub const GAIN_MAX: f32 = 8.0;
/// The slider's middle is ×0, this far either way (of a half); ×1 and ×-1 catch it this far (of
/// the way from ×0 to the top).
const GAIN_ZERO: f32 = 0.05;
const GAIN_ONE: f32 = 0.015;

/// The gain at slider position `p` (0 … 1): ×0 in the middle; to the right log from ×1/8 to ×8,
/// ×1 halfway; to the left the same below 0.
pub fn gain_at(p: f32) -> f32 {
    let x = 2.0 * p.clamp(0.0, 1.0) - 1.0;
    let m = (x.abs() - GAIN_ZERO) / (1.0 - GAIN_ZERO);
    if m.is_nan() || m <= 0.0 {
        return 0.0;
    }
    let g = if (m - 0.5).abs() < GAIN_ONE { 1.0 } else { GAIN_MAX.powf(2.0 * m - 1.0) };
    g.copysign(x)
}

/// Where gain `g` sits on the slider (the inverse of [`gain_at`]).
pub fn gain_pos(g: f32) -> f32 {
    if g == 0.0 || g.is_nan() {
        return 0.5;
    }
    let m = ((g.abs().ln() / GAIN_MAX.ln() + 1.0) / 2.0).clamp(0.0, 1.0);
    0.5 + 0.5 * (GAIN_ZERO + m * (1.0 - GAIN_ZERO)).copysign(g)
}

/// The gain a wheel step from `g` (never held by a catch: on to the next there is).
pub fn gain_step(g: f32, dir: i8, fine: bool) -> f32 {
    let mut p = gain_pos(g);
    for _ in 0..100 {
        p = crate::ui::knob::step_of(p, dir, fine);
        let to = gain_at(p);
        // (The same gain read back is off by its rounding.)
        if (to - g).abs() > 1e-4 {
            return to;
        }
    }
    g
}

/// The gain as text: "×1.00", "×−1.00", "×0" in the middle.
pub fn gain_text(g: f32) -> String {
    if g == 0.0 { "×0".into() } else { format!("×{}{:.2}", if g < 0.0 { "−" } else { "" }, g.abs()) }
}

/// A row's target and its range: the window of the parameter's travel (0 … 1) the row's output
/// is mapped onto.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Link {
    #[serde(flatten)]
    pub target: Target,
    #[serde(default)]
    pub min: f32,
    #[serde(default = "one")]
    pub max: f32,
}

impl Link {
    /// The whole travel.
    pub fn full(target: Target) -> Link {
        Link { target, min: 0.0, max: 1.0 }
    }

    /// A value `out` (0 … 1) mapped into the range.
    pub fn map(&self, out: f32) -> f32 {
        self.min + out * (self.max - self.min)
    }
}

/// A target: a track's parameter.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct Target {
    pub track: u64,
    pub what: What,
}

/// One connection.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Row {
    pub id: u64,
    pub source: Source,
    #[serde(default)]
    pub chain: Vec<Transformer>,
    #[serde(default)]
    pub targets: Vec<Link>,
    /// Off: bypassed (the targets go back to their own values).
    #[serde(default = "yes")]
    pub enabled: bool,
    /// A loop of a few beats instead of the arrangement (auto-automate's, see [`Cycle`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cycle: Option<Cycle>,
    /// A physics transformer (a ball following the source, see `model::physics`), if any.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub physics: Option<crate::model::physics::Settings>,
    /// The song parts it is tied to (their ids, see `model::sections`): it counts only while one
    /// of them plays, over the rows tied to none. Empty: always.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub parts: Vec<u64>,
}

/// A row whose curve spans a loop of `beats` instead of a pass of the arrangement (made by
/// auto-automate, see `model::autoauto`): the curve's x 0…1 is one cycle, and a cycle starts at
/// song beat `at` (0 ≤ at < beats) plus whole cycles, counted from the arrangement's start
/// straight on across its loop. The speed still applies (×2: twice as fast).
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Cycle {
    pub beats: f64,
    #[serde(default)]
    pub at: f64,
}

impl Cycle {
    /// Cycles per arrangement pass of `song` beats (before the speed).
    pub fn ratio(&self, song: f64) -> f64 {
        if self.beats > 1e-9 { song.max(0.0) / self.beats } else { 1.0 }
    }

    /// A signal over one cycle as drawn (x 0 at the cycle's start) turned so its first point is
    /// at a whole number of cycles from the arrangement's start.
    pub fn phased(&self, sig: &[f32]) -> Vec<f32> {
        let n = sig.len();
        if n == 0 || self.beats <= 1e-9 {
            return sig.to_vec();
        }
        let shift = ((self.at / self.beats).rem_euclid(1.0) * n as f64).round() as usize % n;
        (0..n).map(|k| sig[(k + n - shift) % n]).collect()
    }
}

fn yes() -> bool {
    true
}

impl Row {
    pub fn new(id: u64, source: Source, targets: Vec<Target>) -> Row {
        let targets = targets.into_iter().take(MAX_TARGETS).map(Link::full).collect();
        Row { id, source, chain: vec![Transformer::Standard(Standard::default())], targets, enabled: true, cycle: None, physics: None, parts: Vec::new() }
    }

    /// The standard transformer (every row has one; a default if a file lost it).
    pub fn standard(&self) -> Standard {
        self.chain.iter().map(|Transformer::Standard(s)| *s).next().unwrap_or_default()
    }

    pub fn standard_mut(&mut self) -> &mut Standard {
        if self.chain.is_empty() {
            self.chain.push(Transformer::Standard(Standard::default()));
        }
        match &mut self.chain[0] {
            Transformer::Standard(s) => s,
        }
    }

    /// Its physics transformer's settings, if it has one (applied to the source before the
    /// standard transformer's tangent, speed, depth and gain; see `model::physics`).
    pub fn physics(&self) -> Option<crate::model::physics::Settings> {
        self.physics
    }

    /// Gives it a physics transformer with `p`, or takes it away (None).
    pub fn set_physics(&mut self, p: Option<crate::model::physics::Settings>) {
        self.physics = p;
    }
}

/// The matrix, kept in the tangents file.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Matrix {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub curves: Vec<Curve>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub rows: Vec<Row>,
    /// The performance panel's controls.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub perf: Vec<PerfControl>,
    /// The last id handed out (rows, curves and performance controls share them).
    #[serde(default)]
    pub last_id: u64,
}

impl Matrix {
    pub fn is_empty(&self) -> bool {
        self.rows.is_empty() && self.curves.is_empty() && self.perf.is_empty()
    }

    pub fn perf_control(&self, id: u64) -> Option<&PerfControl> {
        self.perf.iter().find(|c| c.id == id)
    }

    /// A new performance control, named "pad n" or "slider n" (the first free n): its id.
    pub fn add_perf(&mut self, kind: PerfKind) -> u64 {
        let id = self.next_id();
        let word = match kind {
            PerfKind::Pad => "pad",
            PerfKind::Slider => "slider",
        };
        let n = (1..).find(|n| !self.perf.iter().any(|c| c.name == format!("{word} {n}"))).unwrap_or(1);
        self.perf.push(PerfControl { id, name: format!("{word} {n}"), kind });
        id
    }

    pub fn next_id(&mut self) -> u64 {
        self.last_id += 1;
        self.last_id
    }

    pub fn curve(&self, id: u64) -> Option<&Curve> {
        self.curves.iter().find(|c| c.id == id)
    }

    pub fn curve_mut(&mut self, id: u64) -> Option<&mut Curve> {
        self.curves.iter_mut().find(|c| c.id == id)
    }

    /// A new empty curve, named "curve n" (the first free n): its id.
    pub fn add_curve(&mut self) -> u64 {
        let id = self.next_id();
        let n = (1..).find(|n| !self.curves.iter().any(|c| c.name == format!("curve {n}"))).unwrap_or(1);
        self.curves.push(Curve { id, name: format!("curve {n}"), strokes: Vec::new() });
        id
    }

    /// Adds a row (none past [`MAX_ROWS`]): its id.
    pub fn add_row(&mut self, source: Source, targets: Vec<Target>) -> Option<u64> {
        if self.rows.len() >= MAX_ROWS {
            return None;
        }
        let id = self.next_id();
        self.rows.push(Row::new(id, source, targets));
        Some(id)
    }

    pub fn row_mut(&mut self, id: u64) -> Option<&mut Row> {
        self.rows.iter_mut().find(|r| r.id == id)
    }

    /// Takes away the targets on track `track`, and rows left with none. (A deleted track's
    /// targets stay, shown missing, so an undo brings them back whole.)
    #[cfg(test)]
    pub fn drop_track(&mut self, track: u64) {
        self.drop_targets(|t| t.track == track);
    }

    /// Takes away the targets on insert `slot` of `track` (an effect removed), and rows left
    /// with none.
    pub fn drop_insert(&mut self, track: u64, slot: u8) {
        self.drop_targets(|t| t.track == track && matches!(&t.what, What::Param { slot: Slot::Insert { slot: s, .. }, .. } if *s == slot));
        // The rows that read a sensor of that effect go too: there is nothing left to read.
        self.rows.retain(|r| !matches!(r.source.sensor(), Some((t, Slot::Insert { slot: s, .. })) if t == track && *s == slot));
    }

    /// Track `track`'s effects were put in another order (`to[old slot]`: its new slot; see
    /// `model::fx_order`): the targets on them follow, so each still moves the same effect.
    /// Whether anything moved.
    pub fn follow_inserts(&mut self, track: u64, to: &[usize]) -> bool {
        let mut moved = false;
        // (So do the rows that read a sensor of one of them.)
        for r in &mut self.rows {
            if let Source::Control { control: crate::controls::Control::Sensor { track: t, slot: Slot::Insert { slot, .. }, .. } } = &mut r.source
                && *t == track
                && let Some(new) = to.get(usize::from(*slot)).and_then(|n| u8::try_from(*n).ok())
                && new != *slot
            {
                *slot = new;
                moved = true;
            }
        }
        for link in self.rows.iter_mut().flat_map(|r| r.targets.iter_mut()) {
            if link.target.track != track {
                continue;
            }
            if let What::Param { slot: Slot::Insert { slot, .. }, .. } = &mut link.target.what
                && let Some(new) = to.get(usize::from(*slot)).and_then(|n| u8::try_from(*n).ok())
                && new != *slot
            {
                *slot = new;
                moved = true;
            }
        }
        moved
    }

    /// Takes away the targets on the physics settings of `owner` (a tangent or a row gone), and
    /// rows left with none.
    pub fn drop_physics(&mut self, owner: u64) {
        self.drop_targets(|t| matches!(t.what, What::Physics { owner: o, .. } if o == owner));
    }

    /// Takes away the targets on the transforms of shapes whose ids are not in `ids` (shapes
    /// deleted), and rows left with none.
    pub fn drop_shape_targets(&mut self, ids: &std::collections::HashSet<u64>) {
        self.drop_targets(|t| matches!(t.what, What::ShapeXf { shape, .. } if !ids.contains(&shape)));
    }

    /// Copies (`copies`: new id, the id of the shape it copies) get rows of their own: each row
    /// with a target on the copied shape's transform is added again, on the copy (as many as
    /// fit, [`MAX_ROWS`]).
    pub fn copy_shape_rows(&mut self, copies: &[(u64, u64)]) {
        for (new, old) in copies {
            let rows: Vec<Row> = self.rows.iter().filter(|r| r.targets.iter().any(|l| matches!(l.target.what, What::ShapeXf { shape, .. } if shape == *old))).cloned().collect();
            for r in rows {
                if self.rows.len() >= MAX_ROWS {
                    return;
                }
                let id = self.next_id();
                let targets = r
                    .targets
                    .iter()
                    .filter_map(|l| match l.target.what {
                        What::ShapeXf { shape, field } if shape == *old => Some(Link { target: Target { track: 0, what: What::ShapeXf { shape: *new, field } }, ..l.clone() }),
                        _ => None,
                    })
                    .collect();
                self.rows.push(Row { id, targets, ..r });
            }
        }
    }

    /// Takes away the targets `gone` says, and the rows that loses their last (a row emptied by
    /// hand stays, waiting for a target).
    fn drop_targets(&mut self, gone: impl Fn(&Target) -> bool) {
        self.rows.retain_mut(|r| {
            let had = r.targets.len();
            r.targets.retain(|l| !gone(&l.target));
            had == 0 || !r.targets.is_empty()
        });
    }

    /// After drum track `track`'s instrument changed and its notes moved (`moves`: old note,
    /// new), its per-drum targets follow their rows, so "velocity of bd" stays on bd. Whether
    /// anything moved.
    pub fn follow_drum_rows(&mut self, track: u64, moves: &[(u8, u8)]) -> bool {
        let mut moved = false;
        for link in self.rows.iter_mut().flat_map(|r| r.targets.iter_mut()) {
            if link.target.track != track {
                continue;
            }
            if let What::Velocity { pitch } = &mut link.target.what
                && let Some((_, to)) = moves.iter().find(|(from, _)| from == pitch)
            {
                *pitch = *to;
                moved = true;
            }
        }
        moved
    }

    /// The canvas' shapes changed from `old` to `new`: rows on shapes follow them to their new
    /// places. Unchanged shapes keep their pairing in order; an edited one stays where it was
    /// when as many come after it in both lists; one deleted is gone (its rows show the source
    /// missing). New shapes are added at the end.
    pub fn follow_shapes(&mut self, old: &[Shape], new: &[Shape]) {
        if !self.rows.iter().any(|r| matches!(r.source, Source::Shape { .. })) {
            return;
        }
        // Without ids on both sides, an edit in place of the same count moves nothing.
        if old.len() == new.len() && !with_ids(old, new) {
            return;
        }
        let map = shape_moves(old, new);
        for r in &mut self.rows {
            if let Source::Shape { index } = r.source {
                r.source = Source::Shape { index: map.get(index).copied().flatten().unwrap_or(usize::MAX) };
            }
        }
    }
}

/// Where each of `old`'s shapes went in `new` (None: deleted), as [`Matrix::follow_shapes`] says:
/// a shape found again (at or after the place reached) is there; one not found is deleted when
/// the next old shape comes next in `new`, else edited in place.
///
/// With ids on every shape (see `shapes::assign_ids`), a shape is where its id is (reordered,
/// edited, moved to another instrument: it is followed), and gone when its id is.
pub fn shape_moves(old: &[Shape], new: &[Shape]) -> Vec<Option<usize>> {
    if with_ids(old, new) {
        let at: std::collections::HashMap<u64, usize> = new.iter().enumerate().map(|(i, s)| (s.id, i)).collect();
        return old.iter().map(|s| at.get(&s.id).copied()).collect();
    }
    let mut out = Vec::with_capacity(old.len());
    let mut j = 0usize;
    for (i, s) in old.iter().enumerate() {
        if let Some(k) = new.get(j..).and_then(|rest| rest.iter().position(|x| x == s)) {
            out.push(Some(j + k));
            j += k + 1;
        } else if old.get(i + 1).is_some_and(|next| new.get(j) == Some(next)) || j >= new.len() {
            out.push(None);
        } else {
            out.push(Some(j));
            j += 1;
        }
    }
    out
}

/// Whether every shape on both sides has an id.
fn with_ids(old: &[Shape], new: &[Shape]) -> bool {
    old.iter().chain(new).all(|s| s.id != 0)
}

// ---- signals ----------------------------------------------------------------------------------

/// Points a signal is sampled at over one pass of an arrangement `beats` long: 48 a beat (a
/// 64th-note triplet), at least 512, at most 16384.
pub fn points_for(beats: f64) -> usize {
    ((beats.max(0.0) * 48.0).ceil() as usize).clamp(512, 16_384)
}

/// The value of one stroke at `t` (its polyline `pts`), if it is under `t`: the first segment
/// that spans `t`, linear along it.
fn stroke_at(pts: &[Pt], t: f64) -> Option<f64> {
    for w in pts.windows(2) {
        let (a, b) = (w[0], w[1]);
        let (lo, hi) = if a.t <= b.t { (a, b) } else { (b, a) };
        if t >= lo.t && t <= hi.t {
            if hi.t - lo.t <= 1e-12 {
                // Vertical: where it ends up.
                return Some(b.d);
            }
            return Some(lo.d + (hi.d - lo.d) * (t - lo.t) / (hi.t - lo.t));
        }
    }
    match pts {
        [p] if (p.t - t).abs() < 1e-12 => Some(p.d),
        _ => None,
    }
}

/// Strokes as polylines with their time spans, for [`value_at`].
pub struct Strokes {
    lines: Vec<(f64, f64, Vec<Pt>)>,
}

impl Strokes {
    pub fn new(shapes: &[Shape]) -> Strokes {
        let lines = shapes
            .iter()
            .map(Shape::flatten)
            .filter(|p| !p.is_empty())
            .map(|p| {
                let lo = p.iter().map(|q| q.t).fold(f64::INFINITY, f64::min);
                let hi = p.iter().map(|q| q.t).fold(f64::NEG_INFINITY, f64::max);
                (lo, hi, p)
            })
            .collect();
        Strokes { lines }
    }

    /// The vertical extent of every stroke (low, high).
    pub fn extent(&self) -> Option<(f64, f64)> {
        let mut it = self.lines.iter().flat_map(|(_, _, p)| p.iter().map(|q| q.d));
        let first = it.next()?;
        Some(it.fold((first, first), |(lo, hi), d| (lo.min(d), hi.max(d))))
    }
}

/// The strokes' value at `t` (see the module notes): the last-drawn stroke under `t`; else the
/// value where the stroke that ended last before `t` ends; else the first stroke's start.
pub fn value_at(strokes: &Strokes, t: f64) -> Option<f64> {
    if let Some(v) = strokes.lines.iter().rev().filter(|(lo, hi, _)| t >= *lo && t <= *hi).find_map(|(_, _, p)| stroke_at(p, t)) {
        return Some(v);
    }
    // Hold: the stroke that ends last before t, at its end in time.
    let before = strokes.lines.iter().filter(|(_, hi, _)| *hi < t).max_by(|a, b| a.1.total_cmp(&b.1));
    if let Some((_, hi, p)) = before {
        return stroke_at(p, *hi);
    }
    let first = strokes.lines.iter().min_by(|a, b| a.0.total_cmp(&b.0))?;
    stroke_at(&first.2, first.0)
}

/// A curve over one pass, `n` points (see [`soundcraft_mix::sample_signal`]): its strokes in
/// curve space (t 0…1, d 0…1), clamped to 0…1. An empty curve is flat at the middle.
pub fn curve_signal(strokes: &[Shape], n: usize) -> Vec<f32> {
    let s = Strokes::new(strokes);
    (0..n.max(1)).map(|k| value_at(&s, k as f64 / n.max(1) as f64).map_or(0.5, |v| v.clamp(0.0, 1.0) as f32)).collect()
}

/// A canvas shape over one pass of an arrangement `beats` long, `n` points: its y over its own
/// time span, normalised to its own vertical extent (a flat shape is 0.5); outside the span
/// it holds the nearer end.
#[cfg(test)]
pub fn shape_signal(shape: &Shape, beats: f64, n: usize) -> Vec<f32> {
    shape_signal_shown(shape, shape, beats, n)
}

/// [`shape_signal`] of `shown` (a shape with its offset and scale applied, see
/// `model::shape_xf`) normalised to `drawn`'s vertical extent (its drawing's): offset up, it
/// rises (and clips at the top); scaled about its bottom, it spans less or more of the range.
pub fn shape_signal_shown(shown: &Shape, drawn: &Shape, beats: f64, n: usize) -> Vec<f32> {
    let s = Strokes::new(std::slice::from_ref(shown));
    let Some((lo, hi)) = Strokes::new(std::slice::from_ref(drawn)).extent() else { return vec![0.5; n.max(1)] };
    let span = hi - lo;
    (0..n.max(1))
        .map(|k| {
            let t = beats * k as f64 / n.max(1) as f64;
            let v = value_at(&s, t).unwrap_or(lo);
            if span <= 1e-9 { 0.5 } else { ((v - lo) / span).clamp(0.0, 1.0) as f32 }
        })
        .collect()
}

/// A step between neighbouring points steeper than the full range over this part of a beat (a
/// 64th note) counts as a vertical segment (a jump).
pub const VERTICAL_BEATS: f64 = 1.0 / 16.0;

/// The tangent (slope) of `signal` (one pass of an arrangement `beats` long), as a signal: the
/// slope over musical time by central differences over ±1/96 of a beat (at least one point:
/// the only smoothing), normalised by the largest slope away from jumps (a step between
/// neighbours steeper than full range over [`VERTICAL_BEATS`]) to -1…1, points at a jump
/// clamped to ±1, then mapped to 0…1 around 0.5
/// (flat: 0.5; rising: above; falling: below). A flat signal gives 0.5 throughout.
pub fn tangent(signal: &[f32], beats: f64) -> Vec<f32> {
    let n = signal.len();
    if n < 2 || beats <= 0.0 {
        return vec![0.5; n];
    }
    let per_point = beats / n as f64;
    let h = ((1.0 / 96.0) / per_point).round().max(1.0) as usize;
    let slopes: Vec<f64> = (0..n)
        .map(|k| {
            let a = k.saturating_sub(h);
            let b = (k + h).min(n - 1);
            if b == a { 0.0 } else { f64::from(signal[b] - signal[a]) / ((b - a) as f64 * per_point) }
        })
        .collect();
    // A point next to a jump: a step to either neighbour steeper than `VERTICAL_BEATS` allows.
    let vertical = 1.0 / VERTICAL_BEATS;
    let jump = |k: usize| {
        let step = |a: usize, b: usize| f64::from((signal[b] - signal[a]).abs()) / per_point;
        (k > 0 && step(k - 1, k) >= vertical) || (k + 1 < n && step(k, k + 1) >= vertical)
    };
    let top = slopes.iter().enumerate().filter(|(k, _)| !jump(*k)).map(|(_, s)| s.abs()).fold(0.0f64, f64::max);
    slopes
        .iter()
        .enumerate()
        .map(|(k, s)| {
            let u = if jump(k) {
                s.signum()
            } else if top > 1e-12 {
                s / top
            } else {
                0.0
            };
            (0.5 + 0.5 * u.clamp(-1.0, 1.0)) as f32
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::shapes::Anchor;

    fn line(a: (f64, f64), b: (f64, f64)) -> Shape {
        Shape {
            nudge_ms: None, block: None, mod_curve: false, group: Vec::new(),
            tangents: Vec::new(),
            wave: None,
            env: None,
            velocity: None,
            tidy: None,
            ink: None,
            inst: 0,
            anchors: vec![Anchor::corner(Pt::new(a.0, a.1)), Anchor::corner(Pt::new(b.0, b.1))],
            ..Default::default()
        }
    }

    #[test]
    fn speed_steps_are_musical_and_snap() {
        assert_eq!(speed(0), (1.0, "×1"));
        assert_eq!(speed(-1).1, "×1.5");
        assert_eq!(speed(-2), (2.0, "×2"));
        assert_eq!(speed(2), (0.5, "÷2"));
        assert_eq!(speed(7).1, "÷16");
        assert_eq!(speed(-7).1, "×16");
        assert_eq!(speed(99), speed(7));
        assert_eq!(step_at(0.5), 0);
        assert_eq!(step_at(0.0), -7);
        assert_eq!(step_at(1.0), 7);
        for s in -7..=7 {
            assert_eq!(step_at(step_x(s)), s);
        }
        // A little off a step snaps back to it.
        assert_eq!(step_at(step_x(3) + 0.02), 3);
    }

    #[test]
    fn the_gain_is_zero_in_the_middle_log_either_way_and_clips() {
        assert_eq!((gain_at(0.5), gain_pos(0.0)), (0.0, 0.5), "the middle is nothing");
        assert_eq!((gain_at(0.48), gain_at(0.52)), (0.0, 0.0), "easy to hit");
        assert_eq!((gain_at(1.0), gain_at(0.0)), (GAIN_MAX, -GAIN_MAX));
        for g in [0.2f32, 1.0, 2.5, 8.0] {
            assert!((gain_at(gain_pos(g)) - g).abs() < 1e-4, "{g}");
            assert!((gain_at(gain_pos(-g)) + g).abs() < 1e-4, "-{g}");
            assert!((gain_pos(g) + gain_pos(-g) - 1.0).abs() < 1e-6, "one mirrors the other");
        }
        assert_eq!((gain_at(gain_pos(1.02)), gain_at(gain_pos(-1.02))), (1.0, -1.0), "×1 either way catches");
        // The wheel goes through the catches, all the way.
        let mut g = GAIN_MAX;
        let mut seen = vec![g];
        while g > -GAIN_MAX && seen.len() < 2000 {
            g = gain_step(g, -1, true);
            assert!(g < *seen.last().unwrap(), "{g}");
            seen.push(g);
        }
        assert!(g == -GAIN_MAX && [1.0, 0.0, -1.0].iter().all(|v| seen.contains(v)));
        assert_eq!(["×1.00", "×−1.00", "×0"], [1.0, -1.0, 0.0].map(gain_text));
        let over = Standard { gain: -1.0, ..Standard::default() };
        assert!((over.apply(0.8) - 0.2).abs() < 1e-6, "upside down");
        assert!((Standard { depth: -1.0, ..over }.apply(0.8) - 0.8).abs() < 1e-6, "turned over twice: as drawn");
        // An old file's gain is as it was; a new one's sign is kept.
        for (text, gain) in [(r#"{"gain":3.5}"#, 3.5), (r#"{"gain":-2.0}"#, -2.0)] {
            let s: Standard = serde_json::from_str(text).unwrap();
            assert_eq!(s.gain, gain);
            assert_eq!(serde_json::from_str::<Standard>(&serde_json::to_string(&s).unwrap()).unwrap(), s);
        }
        let s = Standard { gain: 4.0, ..Standard::default() };
        assert_eq!(s.apply(0.75), 1.0, "cranked: flat at the top rail");
        assert!((s.apply(0.55) - 0.7).abs() < 1e-6);
        assert_eq!(Standard { gain: 4.0, depth: -1.0, ..Standard::default() }.apply(0.75), 0.0, "upside down: the bottom rail");
        assert_eq!(Standard { gain: 0.0, ..Standard::default() }.apply(0.9), 0.5);
        // The pad leaves the gain and the tangent alone.
        let t = Standard { gain: 2.0, tangent: true, ..Standard::default() }.at(0.0, 1.0);
        assert!(t.tangent && t.gain == 2.0 && t.depth == -1.0);
        // A range maps the output; upside down is allowed.
        let l = Link { target: Target { track: 1, what: What::Pan }, min: 0.2, max: 0.6 };
        assert!((l.map(0.5) - 0.4).abs() < 1e-6);
        assert!((Link { min: 0.6, max: 0.2, ..l }.map(1.0) - 0.2).abs() < 1e-6);
        // A file from before gain and ranges opens with ×1 and full ranges.
        let row: Row = serde_json::from_str(r#"{"id":1,"source":{"kind":"curve","id":2},"chain":[{"kind":"standard","speed":2,"depth":0.5}],"targets":[{"track":3,"what":{"kind":"volume"}}]}"#).unwrap();
        assert_eq!(row.standard().gain, 1.0);
        assert_eq!(row.targets, [Link::full(Target { track: 3, what: What::Volume })]);
    }

    #[test]
    fn the_pad_maps_depth_and_resets() {
        let s = Standard::default();
        assert_eq!(s.puck(), (0.5, 0.0), "bottom centre: as drawn, ×1");
        assert_eq!(s.apply(0.8), 0.8);
        let top = s.at(0.5, 1.0);
        assert_eq!(top.depth, -1.0);
        assert!((top.apply(0.8) - 0.2).abs() < 1e-6, "upside down");
        let mid = s.at(0.5, 0.5);
        assert_eq!(mid.apply(0.8), 0.5, "flat in the middle");
        let fast = s.at(0.2, 0.0);
        assert_eq!(fast.speed, step_at(0.2));
        assert!(fast.speed < 0);
    }

    #[test]
    fn strokes_hold_between_and_before() {
        let s = Strokes::new(&[line((0.2, 0.1), (0.4, 0.5)), line((0.6, 0.9), (0.8, 0.3))]);
        assert_eq!(value_at(&s, 0.0), Some(0.1), "before the first: its first value");
        assert!((value_at(&s, 0.3).unwrap() - 0.3).abs() < 1e-9, "under a stroke");
        assert!((value_at(&s, 0.5).unwrap() - 0.5).abs() < 1e-9, "between: the last value holds");
        assert!((value_at(&s, 0.7).unwrap() - 0.6).abs() < 1e-9);
        assert!((value_at(&s, 0.95).unwrap() - 0.3).abs() < 1e-9, "after the last");
        // Overlapping: the one drawn last wins.
        let s = Strokes::new(&[line((0.0, 0.0), (1.0, 0.0)), line((0.4, 1.0), (0.6, 1.0))]);
        assert_eq!(value_at(&s, 0.5), Some(1.0));
        assert_eq!(value_at(&s, 0.7), Some(0.0));
        assert_eq!(value_at(&Strokes::new(&[]), 0.5), None);
    }

    #[test]
    fn curves_sample_over_the_pass() {
        let sig = curve_signal(&[line((0.0, 0.0), (1.0, 1.0))], 100);
        assert_eq!(sig.len(), 100);
        assert!((sig[50] - 0.5).abs() < 1e-6);
        assert!((sig[99] - 0.99).abs() < 1e-6);
        assert!(curve_signal(&[], 10).iter().all(|v| *v == 0.5), "empty: the middle");
        // Out of range drawing is clamped.
        assert!(curve_signal(&[line((0.0, -1.0), (1.0, 2.0))], 10).iter().all(|v| (0.0..=1.0).contains(v)));
    }

    #[test]
    fn shapes_normalise_to_their_extent_and_hold_their_ends() {
        // A shape over beats 4..8 rising from degree 3 to degree 7, in an 8-beat arrangement.
        let s = line((4.0, 3.0), (8.0, 7.0));
        let sig = shape_signal(&s, 8.0, 80);
        assert_eq!(sig[0], 0.0, "before it: its start");
        assert_eq!(sig[39], 0.0);
        assert!((sig[60] - 0.5).abs() < 1e-6);
        assert!((sig[79] - 0.975).abs() < 1e-6);
        // Flat: the middle.
        assert!(shape_signal(&line((0.0, 2.0), (4.0, 2.0)), 8.0, 8).iter().all(|v| *v == 0.5));
    }

    #[test]
    fn the_tangent_is_the_normalised_slope() {
        // Up then down (a triangle over 4 beats): +1 on the way up, -1 on the way down.
        let n = 400;
        let tri: Vec<f32> = (0..n).map(|k| if k < n / 2 { k as f32 / (n / 2) as f32 } else { 2.0 - k as f32 / (n / 2) as f32 }).collect();
        let t = tangent(&tri, 4.0);
        assert!((t[n / 4] - 1.0).abs() < 1e-3, "rising: {}", t[n / 4]);
        assert!((t[3 * n / 4]).abs() < 1e-3, "falling: {}", t[3 * n / 4]);
        // Half the slope: half way.
        // Rising 0 → 0.5 over the first half, falling back twice as fast, then flat.
        let slow: Vec<f32> = (0..n)
            .map(|k| match k {
                k if k < n / 2 => k as f32 / n as f32,
                k if k < 3 * n / 4 => 0.5 - (k - n / 2) as f32 / (n / 4) as f32 * 0.5,
                _ => 0.0,
            })
            .collect();
        let t = tangent(&slow, 4.0);
        assert!((t[n / 4] - 0.75).abs() < 1e-3, "half as steep as the steepest: {}", t[n / 4]);
        // Flat: the middle.
        assert!(tangent(&[0.3; 64], 4.0).iter().all(|v| *v == 0.5));
        // A jump is clamped and does not squash the rest: a gentle ramp with a step in it.
        let mut step: Vec<f32> = (0..n).map(|k| k as f32 / n as f32 * 0.2).collect();
        for v in step.iter_mut().skip(n / 2) {
            *v += 0.5;
        }
        let t = tangent(&step, 4.0);
        assert!((t[n / 2] - 1.0).abs() < 1e-6, "the jump: the top");
        assert!((t[n / 4] - 1.0).abs() < 1e-3, "the ramp is the steepest that is not a jump: {}", t[n / 4]);
        // Smoothing: one point either side at least, no more than 1/96 beat.
        assert_eq!(tangent(&tri, 4.0).len(), n);
    }

    #[test]
    fn a_cycle_loops_a_few_beats_in_phase_with_the_song() {
        let c = Cycle { beats: 2.0, at: 0.5 };
        assert_eq!(c.ratio(32.0), 16.0);
        // A quarter of a cycle late: what was drawn at x 0 sounds a quarter in.
        assert_eq!(c.phased(&[1.0, 2.0, 3.0, 4.0]), vec![4.0, 1.0, 2.0, 3.0]);
        assert_eq!(Cycle { beats: 2.0, at: 0.0 }.phased(&[1.0, 2.0]), vec![1.0, 2.0]);
        // Kept in the file only when there.
        let mut row = Row::new(1, Source::Curve { id: 2 }, vec![]);
        assert!(!serde_json::to_string(&row).unwrap().contains("cycle"));
        row.cycle = Some(c);
        let back: Row = serde_json::from_str(&serde_json::to_string(&row).unwrap()).unwrap();
        assert_eq!(back, row);
    }

    #[test]
    fn rows_follow_shapes_and_lose_deleted_tracks() {
        let (a, b, c) = (line((0.0, 0.0), (1.0, 1.0)), line((1.0, 0.0), (2.0, 1.0)), line((2.0, 0.0), (3.0, 1.0)));
        let mut m = Matrix::default();
        let t = |track| Target { track, what: What::Volume };
        m.add_row(Source::Shape { index: 0 }, vec![t(1)]);
        m.add_row(Source::Shape { index: 2 }, vec![t(1), t(2)]);
        m.add_row(Source::Shape { index: 1 }, vec![t(2)]);
        // The first shape deleted.
        m.follow_shapes(&[a.clone(), b.clone(), c.clone()], &[b.clone(), c.clone()]);
        let src: Vec<Source> = m.rows.iter().map(|r| r.source.clone()).collect();
        assert_eq!(src, [Source::Shape { index: usize::MAX }, Source::Shape { index: 1 }, Source::Shape { index: 0 }]);
        // A shape added: nothing moves.
        let mut m2 = m.clone();
        m2.follow_shapes(&[b.clone(), c.clone()], &[b.clone(), c.clone(), a.clone()]);
        assert_eq!(m2.rows, m.rows);
        // An edit in place and a delete after it.
        let bent = line((0.0, 0.0), (1.0, 0.5));
        assert_eq!(shape_moves(&[a.clone(), b.clone(), c.clone()], &[bent, b.clone()]), [Some(0), Some(1), None]);
        // Track 2 deleted: its targets go, and the row left with none.
        m.drop_track(2);
        assert_eq!(m.rows.len(), 2);
        assert_eq!(m.rows[1].targets, [Link::full(t(1))]);
    }

    #[test]
    fn caps_and_files() {
        let mut m = Matrix::default();
        let t = |track| Target { track, what: What::Pan };
        let many: Vec<Target> = (0..20).map(t).collect();
        let id = m.add_row(Source::Curve { id: 9 }, many).unwrap();
        assert_eq!(m.row_mut(id).unwrap().targets.len(), MAX_TARGETS);
        for _ in 1..MAX_ROWS {
            assert!(m.add_row(Source::Curve { id: 9 }, vec![t(1)]).is_some());
        }
        assert_eq!(m.add_row(Source::Curve { id: 9 }, vec![t(1)]), None, "full");
        let c = m.add_curve();
        assert_eq!(m.curve(c).unwrap().name, "curve 1");
        m.curve_mut(c).unwrap().strokes.push(line((0.0, 0.0), (1.0, 1.0)));
        m.rows[0].standard_mut().speed = -2;
        m.rows[0].targets[0] = Link { min: 0.8, max: 0.1, ..m.rows[0].targets[0].clone() };
        m.rows[0].standard_mut().gain = 3.5;
        m.rows[0].targets[0].target.what = What::Param { slot: Slot::Insert { slot: 1, plugin: "tg-brick".into() }, param: "amount".into() };
        let text = serde_json::to_string(&m).unwrap();
        let back: Matrix = serde_json::from_str(&text).unwrap();
        assert_eq!(back, m);
        let empty: Matrix = serde_json::from_str("{}").unwrap();
        assert!(empty.is_empty());
        // A row whose chain went missing still has the standard transformer.
        let row: Row = serde_json::from_str(r#"{"id":1,"source":{"kind":"curve","id":2}}"#).unwrap();
        assert_eq!(row.standard(), Standard::default());
        assert!(row.enabled);
        // Controllers and performance controls go to the file and back; the slew too.
        let mut m = Matrix::default();
        let pad = m.add_perf(PerfKind::Pad);
        assert_eq!(m.perf_control(pad).unwrap().name, "pad 1");
        let slider = m.add_perf(PerfKind::Slider);
        assert_eq!(m.perf_control(slider).unwrap().name, "slider 1");
        let c = crate::controls::Control::Midi { port: Some("keys".into()), channel: Some(0), what: crate::controls::MidiWhat::Cc { n: 74 } };
        let id = m.add_row(Source::Control { control: c }, vec![t(1)]).unwrap();
        m.row_mut(id).unwrap().standard_mut().slew = 0.3;
        m.add_row(Source::Control { control: crate::controls::Control::Panel { id: pad, axis: 1 } }, vec![t(2)]);
        let back: Matrix = serde_json::from_str(&serde_json::to_string(&m).unwrap()).unwrap();
        assert_eq!(back, m);
        assert!(!serde_json::to_string(&Standard::default()).unwrap().contains("slew"), "no slew: not written");
        assert!((slew_at(slew_pos(0.5)) - 0.5).abs() < 1e-5);
    }

    #[test]
    fn a_selector_picks_equal_zones_and_holds_its_option_a_little_past_the_edges() {
        // Off and seven chords: eight zones of an eighth.
        let n = 8;
        assert_eq!(zone(0.0, n, None), 0);
        assert_eq!(zone(0.124, n, None), 0);
        assert_eq!(zone(0.126, n, None), 1);
        assert_eq!(zone(1.0, n, None), 7, "the top belongs to the last");
        assert_eq!(zone(f32::NAN, n, None), 0);
        // On option 1, a value just past its upper edge stays; well past it moves.
        assert_eq!(zone(0.255, n, Some(1)), 1);
        assert_eq!(zone(0.251 + 0.125 * HYSTERESIS, n, Some(1)), 2);
        // Wobbling on the edge between 1 and 2 does not chatter.
        let mut on = Some(1);
        for v in [0.249, 0.251, 0.248, 0.252, 0.250] {
            on = Some(zone(v, n, on));
            assert_eq!(on, Some(1));
        }
        // Two options (off, A): the hysteresis is capped.
        assert_eq!(zone(0.52, 2, Some(0)), 0);
        assert_eq!(zone(0.54, 2, Some(0)), 1);
        assert_eq!(zone(0.3, 1, None), 0, "one option: it");
        assert!((zone_middle(1, 8) - 0.1875).abs() < 1e-6);
        assert_eq!(zone(zone_middle(5, 8), 8, None), 5);
    }

    #[test]
    fn chord_and_part_targets_are_saved_and_old_matrices_read() {
        let mut m = Matrix::default();
        let id = m.add_curve();
        m.add_row(Source::Curve { id }, vec![Target { track: 0, what: What::Chord }, Target { track: 0, what: What::Part }]);
        let text = serde_json::to_string(&m).unwrap();
        assert!(text.contains("\"kind\":\"chord\"") && text.contains("\"kind\":\"part\""), "{text}");
        let back: Matrix = serde_json::from_str(&text).unwrap();
        assert_eq!(back, m);
        assert!(back.rows[0].targets.iter().all(|l| l.target.what.selector()));
        // A matrix written before them reads as it was.
        let old = r#"{"rows":[{"id":2,"source":{"kind":"curve","id":1},"targets":[{"track":3,"what":{"kind":"volume"}}]}],"last_id":2}"#;
        let m: Matrix = serde_json::from_str(old).unwrap();
        assert_eq!(m.rows[0].targets[0].target.what, What::Volume);
    }
}

