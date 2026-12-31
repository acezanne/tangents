//! Controllers as matrix sources: MIDI (CC, pitch bend, pressure, note number and velocity), a
//! gamepad (sticks, analog triggers, buttons and the d-pad), the performance panel's pads and
//! sliders, and a place for device motion.
//!
//! **The path a value takes.** Whatever feeds a controller writes its raw value (0..1) into the
//! [`Hub`]: a MIDI input's callback (`midi_in`), the gamepad poll (`pads`), the UI thread for the
//! panel. The controls thread ([`thread`], every [`TICK`]) reads the hub and, for each matrix row
//! on a controller, applies the row's slew and, if asked, the rate of change, and stores the
//! result in the row's live cell (an atomic `f32`, see `soundcraft_mix::ModConnection::live`).
//! The audio thread loads that cell at each grid cell of the matrix: no lock and no allocation
//! there. Nothing here runs on the audio thread.
//!
//! **Speed** does not apply to a controller (it has no cycle); its row shows no speed.
//! **Rate of change** ("tangent" for a controller): how fast the value moves, smoothed
//! ([`RATE_SMOOTH`]), full range in [`RATE_FULL`] up or down; at rest, the middle.
//! **Slew**: the value glides to where the controller is, with this time constant (seconds).
//!
//! **Offline renders** (bounce, export) hold each controller where it is when they start.
//!
//! **A gamepad's own motion and touchpad** (a DualSense's or DualShock's) are pad sources,
//! read through Apple's GameController framework on macOS (`apple_pads`); gilrs reads neither.
//!
//! **Device motion** (the computer's own tilt, shake) is a category with no source yet: macOS has no public motion
//! sensor on Macs (the Apple Silicon IMU is private, behind IOKit HID without a public API);
//! Windows offers `Windows.Devices.Sensors` on tablets and 2-in-1s only (the `windows` crate's
//! WinRT bindings, a sizeable addition); Linux laptops with sensors expose them through
//! iio-sensor-proxy (D-Bus) or `/sys/bus/iio`. A DualShock's gyro is not read by gilrs either.
//! None of these is simple; the picker lists the category, disabled.

#[cfg(target_os = "macos")]
#[allow(unsafe_code)]
pub mod apple_pads;
pub mod midi_in;
pub mod pads;
pub mod raw_probe;
pub mod thread;

use serde::{Deserialize, Serialize};
use std::collections::{HashMap, VecDeque};
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU32, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

/// The controls thread's tick.
pub const TICK: Duration = Duration::from_millis(4);
/// The rate of change that reads as the top (or the bottom): full range in a quarter second.
pub const RATE_FULL: f32 = 4.0;
/// The rate of change's smoothing (time constant, seconds).
pub const RATE_SMOOTH: f32 = 0.06;
/// A stick's "nudge": full deflection moves the value across its whole range in this long.
pub const NUDGE_SECONDS: f32 = 1.0;
/// The gamepads' dead zone by default (of the stick's travel from the centre).
pub const DEAD_ZONE: f32 = 0.08;
/// The most a slew may be (seconds).
pub const SLEW_MAX: f32 = 4.0;

/// What a MIDI controller sends.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum MidiWhat {
    /// Control change `n` (0…127).
    Cc {
        n: u8,
    },
    PitchBend,
    /// Channel pressure (and polyphonic pressure: the latest).
    Pressure,
    /// The last note played (its number), held.
    NoteNumber,
    /// The velocity of the notes held: the latest note's, 0 once all are let go.
    NoteVelocity,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Side {
    Left,
    Right,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Axis {
    X,
    Y,
}

/// How a stick drives its value: where it is (centred: the middle), or nudging the value along
/// while it is pushed (let go: it stays).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum StickMode {
    #[default]
    Position,
    Nudge,
}

/// A gamepad's buttons (on: 1, off: 0), the d-pad's four among them.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PadButton {
    South,
    East,
    North,
    West,
    LeftShoulder,
    RightShoulder,
    Select,
    Start,
    Mode,
    LeftThumb,
    RightThumb,
    DPadUp,
    DPadDown,
    DPadLeft,
    DPadRight,
    /// A touchpad pressed until it clicks (read through Apple's GameController only).
    Touchpad,
}

impl PadButton {
    pub const ALL: [PadButton; 16] = [
        PadButton::South,
        PadButton::East,
        PadButton::North,
        PadButton::West,
        PadButton::LeftShoulder,
        PadButton::RightShoulder,
        PadButton::Select,
        PadButton::Start,
        PadButton::Mode,
        PadButton::LeftThumb,
        PadButton::RightThumb,
        PadButton::DPadUp,
        PadButton::DPadDown,
        PadButton::DPadLeft,
        PadButton::DPadRight,
        PadButton::Touchpad,
    ];

    pub fn label(self) -> &'static str {
        match self {
            PadButton::South => "south (a, cross)",
            PadButton::East => "east (b, circle)",
            PadButton::North => "north (y, triangle)",
            PadButton::West => "west (x, square)",
            PadButton::LeftShoulder => "left shoulder",
            PadButton::RightShoulder => "right shoulder",
            PadButton::Select => "select",
            PadButton::Start => "start",
            PadButton::Mode => "mode",
            PadButton::LeftThumb => "left stick press",
            PadButton::RightThumb => "right stick press",
            PadButton::DPadUp => "d-pad up",
            PadButton::DPadDown => "d-pad down",
            PadButton::DPadLeft => "d-pad left",
            PadButton::DPadRight => "d-pad right",
            PadButton::Touchpad => "touchpad press",
        }
    }
}

/// One input of a gamepad.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum PadInput {
    Stick {
        side: Side,
        axis: Axis,
        mode: StickMode,
    },
    /// An analog trigger, 0 … 1.
    Trigger {
        side: Side,
    },
    Button {
        button: PadButton,
    },
    /// How hard a button is pressed, 0 … 1 (buttons that measure it).
    Pressure {
        button: PadButton,
    },
    /// The pad's own motion: tilted across or toward (the middle level), turned (the middle
    /// still).
    Motion {
        what: PadMotion,
    },
    /// The touchpad: finger 0 or 1, across or up (the middle when not touched), touched (1).
    Touch {
        finger: u8,
        what: TouchWhat,
    },
}

/// What of a pad's motion a source reads.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PadMotion {
    /// Tilted left (0) … right (1), from gravity.
    TiltX,
    /// Tilted toward the player (0) … away (1), from gravity.
    TiltY,
    /// Turning (yaw) left (0) … right (1), full at [`TWIST_FULL`]; still: the middle.
    Twist,
}

/// What of a touchpad finger a source reads.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TouchWhat {
    X,
    Y,
    Touched,
}

/// The turn rate (radians a second) that reads as full twist.
pub const TWIST_FULL: f32 = 4.0;

/// A controller a matrix row can read.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Control {
    /// From MIDI input `port` (None: any) on `channel` (0…15; None: any).
    Midi {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        port: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        channel: Option<u8>,
        what: MidiWhat,
    },
    /// From gamepad `pad` (by name; None: any).
    Pad {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pad: Option<String>,
        input: PadInput,
    },
    /// The performance panel's control `id`: axis 0 across (or a slider), 1 up.
    Panel { id: u64, axis: u8 },
    /// Device motion (no source yet; see the module notes).
    Motion { axis: u8 },
    /// A sensor on a contraption (tg-plate, tg-workshop: the device in `slot` of `track`): which
    /// of its sensors, and which of that sensor's readings (its height, its tilt along, its tilt
    /// across). No device sends it: the engine itself keeps such a row's cell (see
    /// `app::sensors`), so a bounce plays it too.
    Sensor { track: u64, slot: crate::model::matrix::Slot, sensor: u8, read: u8 },
}

impl Control {
    /// Where it rests before it has sent anything: the middle for what centres (pitch bend, a
    /// stick, motion), the bottom for the rest.
    pub fn rest(&self) -> f32 {
        match self {
            Control::Midi { what: MidiWhat::PitchBend, .. } | Control::Motion { .. } | Control::Sensor { .. } => 0.5,
            Control::Pad { input: PadInput::Stick { .. } | PadInput::Motion { .. }, .. } => 0.5,
            Control::Pad { input: PadInput::Touch { what: TouchWhat::X | TouchWhat::Y, .. }, .. } => 0.5,
            Control::Panel { .. } => 0.5,
            _ => 0.0,
        }
    }

    /// Whether `self` (what a row reads) takes a value sent as `sent` (fully specific): the
    /// same controller, from any port, channel or gamepad where `self` leaves them open. A
    /// stick in nudge mode reads its stick's position.
    pub fn takes(&self, sent: &Control) -> bool {
        match (self, sent) {
            (Control::Midi { port: p, channel: c, what: w }, Control::Midi { port: sp, channel: sc, what: sw }) => {
                w == sw && (p.is_none() || p == sp) && (c.is_none() || c == sc)
            }
            // Pads by their family's name, so a row learnt over USB (gilrs) keeps working over
            // Bluetooth (GameController), whichever name each gave it (see `pads::canonical`).
            (Control::Pad { pad: p, input: i }, Control::Pad { pad: sp, input: si }) => {
                let same = match (p, sp) {
                    (None, _) => true,
                    (Some(a), Some(b)) => pads::canonical(a) == pads::canonical(b),
                    (Some(_), None) => false,
                };
                same && position_of(i) == position_of(si)
            }
            _ => self == sent,
        }
    }

    /// Words for it: "cc 74 · ch 1 · launchkey", "left stick x · nudge", "pad 1 · across".
    pub fn label(&self) -> String {
        match self {
            Control::Midi { port, channel, what } => {
                let w = match what {
                    MidiWhat::Cc { n } => format!("cc {n}"),
                    MidiWhat::PitchBend => "pitch bend".into(),
                    MidiWhat::Pressure => "pressure".into(),
                    MidiWhat::NoteNumber => "note number".into(),
                    MidiWhat::NoteVelocity => "note velocity".into(),
                };
                let ch = channel.map_or_else(|| "any channel".into(), |c| format!("ch {}", c + 1));
                let port = port.as_deref().map(str::to_lowercase).unwrap_or_else(|| "any input".into());
                format!("{w} · {ch} · {port}")
            }
            Control::Pad { pad, input } => {
                let what = match input {
                    PadInput::Stick { side, axis, mode } => format!(
                        "{} stick {}{}",
                        side_word(*side),
                        if *axis == Axis::X { "x" } else { "y" },
                        if *mode == StickMode::Nudge { " · nudge" } else { "" }
                    ),
                    PadInput::Trigger { side } => format!("{} trigger", side_word(*side)),
                    PadInput::Button { button } => button.label().into(),
                    PadInput::Pressure { button } => format!("{} pressure", button.label()),
                    PadInput::Motion { what } => match what {
                        PadMotion::TiltX => "tilt x".into(),
                        PadMotion::TiltY => "tilt y".into(),
                        PadMotion::Twist => "twist".into(),
                    },
                    PadInput::Touch { finger, what } => format!(
                        "touchpad finger {} {}",
                        finger + 1,
                        match what {
                            TouchWhat::X => "x",
                            TouchWhat::Y => "y",
                            TouchWhat::Touched => "touched",
                        }
                    ),
                };
                match pad {
                    Some(p) => format!("{what} · {}", p.to_lowercase()),
                    None => what,
                }
            }
            Control::Panel { id, axis } => format!("panel {id} · {}", if *axis == 0 { "across" } else { "up" }),
            Control::Motion { axis } => format!("motion {}", ["tilt x", "tilt y", "shake"].get(usize::from(*axis)).unwrap_or(&"")),
            Control::Sensor { sensor, read, .. } => {
                let reads = soundcraft_dsp::plugins::contraption::sway::READ_NAMES;
                format!("sensor {} · {}", sensor + 1, reads.get(usize::from(*read)).unwrap_or(&""))
            }
        }
    }
}

fn side_word(s: Side) -> &'static str {
    if s == Side::Left { "left" } else { "right" }
}

/// A stick input with its mode set to position (what the hub holds for both modes).
fn position_of(i: &PadInput) -> PadInput {
    match *i {
        PadInput::Stick { side, axis, .. } => PadInput::Stick { side, axis, mode: StickMode::Position },
        other => other,
    }
}

/// The raw values controllers sent, the latest of each, with a count to tell newer from older.
#[derive(Default)]
pub struct Raw {
    pub values: HashMap<Control, (f32, u64)>,
    pub count: u64,
}

impl Raw {
    pub fn set(&mut self, c: Control, v: f32) {
        self.count += 1;
        self.values.insert(c, (v.clamp(0.0, 1.0), self.count));
    }

    /// The latest value `c` takes (see [`Control::takes`]).
    pub fn latest(&self, c: &Control) -> Option<f32> {
        self.newest(c).map(|(v, _)| v)
    }

    /// [`Raw::latest`], and its count.
    fn newest(&self, c: &Control) -> Option<(f32, u64)> {
        self.values.get(c).copied().or_else(|| self.values.iter().filter(|(k, _)| c.takes(k)).map(|(_, v)| *v).max_by_key(|(_, n)| *n))
    }
}

/// What "learn" listens for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Learn {
    Midi,
    Pad,
}

/// Where controllers' values meet (see the module notes): written by the MIDI inputs' threads,
/// the gamepad poll and the UI; read by the controls thread. Never touched by the audio thread.
#[derive(Default)]
pub struct Hub {
    raw: Mutex<Raw>,
    /// What each device last sent (see [`Hub::set_from_device`]).
    sent: Mutex<HashMap<Control, f32>>,
    /// "Learn" is armed (0: no, 1: MIDI, 2: a gamepad): the next such controller moved is kept
    /// in `learned`.
    learning: AtomicU8,
    learned: Mutex<Option<Control>>,
    /// Gamepad buttons pressed (each a button going down), oldest first, for the app's general
    /// gamepad controls (`app::pad_keys`); the oldest dropped past [`PRESSES_MAX`].
    presses: Mutex<VecDeque<Control>>,
    /// Told when a button is pressed, so the app ticks for it (see `app::wake`).
    wake: Mutex<Option<Wake>>,
    /// Told of the sticks and triggers too (see [`Hub::watch`]).
    watched: AtomicBool,
}

/// What a hub calls when the app should look at it soon.
pub type Wake = std::sync::Arc<dyn Fn() + Send + Sync>;

/// The most button presses kept for the app between its ticks.
pub const PRESSES_MAX: usize = 32;

/// How far a pad input must move to be learned (a stick past half way, a trigger half down).
const LEARN_PAD: f32 = 0.5;

impl Hub {
    pub fn set(&self, c: Control, v: f32) {
        let armed = self.learning.load(Ordering::Relaxed);
        if armed != 0 {
            let moved = match &c {
                // What centres is learnt when it moves well off the middle.
                Control::Pad {
                    input: PadInput::Stick { .. } | PadInput::Motion { .. } | PadInput::Touch { what: TouchWhat::X | TouchWhat::Y, .. },
                    ..
                } => armed == 2 && (v - 0.5).abs() * 2.0 >= LEARN_PAD,
                Control::Pad { .. } => armed == 2 && v >= LEARN_PAD,
                // A note's number is learnt from its velocity (sent with it).
                Control::Midi { what: MidiWhat::NoteNumber, .. } => false,
                Control::Midi { what: MidiWhat::NoteVelocity, .. } => armed == 1 && v > 0.0,
                Control::Midi { .. } => armed == 1,
                _ => false,
            };
            if moved {
                self.learning.store(0, Ordering::Relaxed);
                *self.learned.lock().unwrap_or_else(PoisonError::into_inner) = Some(c.clone());
            }
        }
        let mut raw = self.raw.lock().unwrap_or_else(PoisonError::into_inner);
        if matches!(c, Control::Pad { input: PadInput::Button { .. }, .. }) && v >= 0.5 && raw.values.get(&c).is_none_or(|(was, _)| *was < 0.5) {
            let mut q = self.presses.lock().unwrap_or_else(PoisonError::into_inner);
            if q.len() >= PRESSES_MAX {
                q.pop_front();
            }
            q.push_back(c.clone());
            drop(q);
            self.wake();
        }
        let pushed = matches!(c, Control::Pad { input: PadInput::Stick { .. } | PadInput::Trigger { .. }, .. }) && v != c.rest();
        raw.set(c, v);
        if pushed && self.watched() {
            self.wake();
        }
    }

    fn wake(&self) {
        if let Some(w) = self.wake.lock().unwrap_or_else(PoisonError::into_inner).as_ref() {
            w();
        }
    }

    /// Whether the app is woken for a stick or a trigger off its rest as well, and the pads are read
    /// as often as for a row (the app moves parameters with them itself: see `app::plate_pad`).
    pub fn watch(&self, on: bool) {
        self.watched.store(on, Ordering::Relaxed);
    }

    pub fn watched(&self) -> bool {
        self.watched.load(Ordering::Relaxed)
    }

    /// What to call when a button is pressed (none: nothing).
    pub fn set_wake(&self, wake: Option<Wake>) {
        *self.wake.lock().unwrap_or_else(PoisonError::into_inner) = wake;
    }

    /// The gamepad buttons pressed since the last call, oldest first.
    pub fn take_presses(&self) -> Vec<Control> {
        self.presses.lock().unwrap_or_else(PoisonError::into_inner).drain(..).collect()
    }

    /// A device's value: set only when it differs from what the device last sent, so a value
    /// put there by hand (a pad on the screen moving a mapped stick) stays until the device
    /// really moves (a stick resting in its dead zone keeps sending the middle).
    pub fn set_from_device(&self, c: Control, v: f32) {
        let mut sent = self.sent.lock().unwrap_or_else(PoisonError::into_inner);
        // Never sent yet: as if at rest (where the rows start); only a value the hub has none for
        // yet is set then.
        if sent.get(&c).copied().unwrap_or_else(|| c.rest()) == v {
            let mut raw = self.raw.lock().unwrap_or_else(PoisonError::into_inner);
            if !raw.values.contains_key(&c) {
                raw.set(c.clone(), v);
            }
            sent.insert(c, v);
            return;
        }
        sent.insert(c.clone(), v);
        drop(sent);
        self.set(c, v);
    }

    pub fn with_raw<T>(&self, f: impl FnOnce(&Raw) -> T) -> T {
        f(&self.raw.lock().unwrap_or_else(PoisonError::into_inner))
    }

    pub fn latest(&self, c: &Control) -> Option<f32> {
        self.with_raw(|r| r.latest(c))
    }

    /// [`Hub::latest`], if it was sent after the count was `since` (see [`Raw::count`]).
    pub fn latest_since(&self, c: &Control, since: u64) -> Option<f32> {
        self.with_raw(|r| r.newest(c)).filter(|(_, n)| *n > since).map(|(v, _)| v)
    }

    /// Arms learning for `what` (None: disarms).
    pub fn learn(&self, what: Option<Learn>) {
        let v = match what {
            None => 0,
            Some(Learn::Midi) => 1,
            Some(Learn::Pad) => 2,
        };
        self.learning.store(v, Ordering::Relaxed);
        if v != 0 {
            *self.learned.lock().unwrap_or_else(PoisonError::into_inner) = None;
        }
    }

    /// What learning listens for now.
    pub fn learning(&self) -> Option<Learn> {
        match self.learning.load(Ordering::Relaxed) {
            1 => Some(Learn::Midi),
            2 => Some(Learn::Pad),
            _ => None,
        }
    }

    /// What was learned, once.
    pub fn take_learned(&self) -> Option<Control> {
        self.learned.lock().unwrap_or_else(PoisonError::into_inner).take()
    }
}

/// A matrix row on a controller, as the controls thread serves it.
#[derive(Clone, Debug)]
pub struct Feed {
    pub row: u64,
    pub control: Control,
    /// Seconds (0: none).
    pub slew: f32,
    /// The rate of change instead of the value.
    pub rate: bool,
    pub cell: Arc<AtomicU32>,
    /// Added to the value (clipped to 0 … 1): a relative mapping, as tg-chop's gyro, which
    /// takes its send from where it was.
    pub offset: f32,
    /// A cell (0 … 1, as bits) the value is lifted towards 1 by, `v + (1 − v) · lift`: tg-chop's
    /// sends crank on the gyro's sends (the app keeps it, see `app::chop`).
    pub lift: Option<Arc<AtomicU32>>,
    /// A physics transformer on the row: its settings and the tempo (beats a second); the ball
    /// follows the value (see `soundcraft_mix::physics`).
    pub physics: Option<(soundcraft_mix::physics::Physics, f32)>,
}

#[derive(Clone, Copy, Debug, Default)]
struct RowState {
    value: Option<f32>,
    rate: f32,
    ball: Option<soundcraft_mix::physics::Ball>,
}

/// The controls thread's work, kept apart from the thread so it can be stepped by hand: nudges,
/// slews, rates of change.
#[derive(Default)]
pub struct Processor {
    nudges: HashMap<Control, f32>,
    rows: HashMap<u64, RowState>,
}

impl Processor {
    /// One step of `dt` seconds: every row's cell from the hub's raw values.
    pub fn step(&mut self, dt: f32, raw: &Raw, feeds: &[Feed]) {
        let dt = dt.max(1e-4);
        // Nudged sticks: each moves along while its stick is pushed. (Nothing is allocated once
        // a nudge is known: this runs every few milliseconds.)
        for c in feeds.iter().map(|f| &f.control).filter(|c| is_nudge(c)) {
            let push = raw.latest(c).map_or(0.0, |u| 2.0 * u - 1.0);
            if !self.nudges.contains_key(c) {
                self.nudges.insert(c.clone(), 0.5);
            }
            if let Some(v) = self.nudges.get_mut(c) {
                *v = (*v + push * dt / NUDGE_SECONDS).clamp(0.0, 1.0);
            }
        }
        self.nudges.retain(|c, _| feeds.iter().any(|f| &f.control == c));
        for f in feeds {
            let target = if is_nudge(&f.control) {
                self.nudges.get(&f.control).copied().unwrap_or(0.5)
            } else {
                raw.latest(&f.control).unwrap_or_else(|| f.control.rest())
            };
            let st = self.rows.entry(f.row).or_default();
            let before = st.value.unwrap_or(target);
            let slew = f.slew.clamp(0.0, SLEW_MAX);
            let now = if slew <= 0.0 { target } else { before + (target - before) * (1.0 - (-dt / slew).exp()) };
            let speed = (now - before) / dt / RATE_FULL;
            st.rate += (speed.clamp(-1.0, 1.0) - st.rate) * (1.0 - (-dt / RATE_SMOOTH).exp());
            st.value = Some(now);
            let out = if f.rate { 0.5 + 0.5 * st.rate } else { now + f.offset }.clamp(0.0, 1.0);
            let lift = f.lift.as_ref().map_or(0.0, |l| f32::from_bits(l.load(Ordering::Relaxed)));
            let out = if lift.is_finite() && lift > 0.0 { out + (1.0 - out) * lift.min(1.0) } else { out };
            // Physics: the ball follows the value (in beats at the row's tempo), else none.
            let out = match f.physics.filter(|(p, _)| !p.is_default()) {
                Some((p, bps)) => {
                    use soundcraft_mix::physics::{Ball, MARGIN};
                    let ball = st.ball.get_or_insert_with(|| Ball::riding(f64::from(out), 0.0));
                    ball.advance(f64::from(out), f64::from(dt * bps.max(0.01)), &p, -MARGIN, 1.0 + MARGIN) as f32
                }
                None => {
                    st.ball = None;
                    out
                }
            };
            f.cell.store(out.clamp(0.0, 1.0).to_bits(), Ordering::Relaxed);
        }
        self.rows.retain(|r, _| feeds.iter().any(|f| f.row == *r));
    }
}

fn is_nudge(c: &Control) -> bool {
    matches!(c, Control::Pad { input: PadInput::Stick { mode: StickMode::Nudge, .. }, .. })
}

/// A stick's raw deflection (-1 … 1) through the dead zone `dz`, rescaled so just past it is
/// just off the centre.
pub fn dead_zone(v: f32, dz: f32) -> f32 {
    let dz = dz.clamp(0.0, 0.9);
    let a = v.abs();
    if a <= dz { 0.0 } else { v.signum() * ((a - dz) / (1.0 - dz)).min(1.0) }
}

#[cfg(test)]
mod tests;
