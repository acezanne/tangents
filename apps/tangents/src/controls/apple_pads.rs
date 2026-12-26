//! Gamepads through Apple's GameController framework (macOS): pads over Bluetooth as well as
//! USB, with what gilrs cannot read: a DualSense's or DualShock's motion (tilt across and
//! toward, twist) and touchpad (two fingers: across, up, touched), and how hard the buttons
//! that measure it are pressed.
//!
//! **The one place `unsafe` is allowed in tangents** (an exception the owner approved; the crate
//! denies `unsafe_code` and a test fails if it appears in any other file). The bindings
//! (`objc2-game-controller`) mark every GameController method `unsafe`, as they do whatever
//! their generator cannot prove; the calls here are limited to:
//! - read-only getters (the pads list, a pad's name, its gamepad profile and motion, the sticks',
//!   triggers', buttons', d-pad's and touchpad's values, the motion's gravity (or raw
//!   acceleration where it has no gravity) and turn rate and
//!   whether it has them);
//! - `GCController.shouldMonitorBackgroundEvents = YES`, once, so the pads keep reading while
//!   another app is in front (a performer's DAW is often behind other windows);
//! - `GCMotion.sensorsActive`, set on only while a matrix row reads a pad's motion and off again
//!   after (a DualSense's sensors need switching on and cost its battery).
//!
//! No blocks or handlers, no pointer arithmetic, no messages of our own: every call is a
//! generated binding, each in its own small `unsafe` block saying why it is sound. Objects come
//! back as `Retained` (reference counted, released when dropped), inside an autorelease pool
//! per poll so nothing piles up on the controls thread.
//!
//! **Threads.** The bindings do not mark GameController main-thread-only (only
//! `GCEventViewController`, not used, is), so the controls thread polls it every 4 ms, as it
//! polls gilrs: no added latency. The framework learns of pads connecting through the main
//! thread's run loop, which the app's event loop runs; `--gamepads` has no event loop, so it
//! runs the run loop itself while it listens.
//!
//! Everything that is not a call into the framework (turning readings into events, the pad's
//! list of sources) is plain safe code, tested with readings made by hand.

use super::pads::{PadBackend, PadEvent, PadInfo, canonical};
use super::{Axis, PadButton, PadInput, PadMotion, Side, TWIST_FULL, TouchWhat};
use objc2::rc::{Retained, autoreleasepool};
use objc2_core_foundation::{CFRunLoop, CFString};
use objc2_game_controller::{
    GCController, GCControllerAxisInput, GCControllerButtonInput, GCControllerDirectionPad, GCDevice, GCDualSenseGamepad, GCDualShockGamepad,
    GCExtendedGamepad, GCMotion,
};
use std::collections::HashMap;

/// The backend's name, as `--gamepads` and the pads' list say it.
pub const BACKEND: &str = "gamecontroller";

/// A value that moved less than this is not sent again.
const EPS: f32 = 1e-4;

/// One button as read: pressed, its value (0 … 1), whether that value is analog.
#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub struct ButtonReading {
    pub pressed: bool,
    pub value: f32,
    pub analog: bool,
}

/// One touchpad finger as read: across and up (-1 … 1), touched.
#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub struct FingerReading {
    pub x: f32,
    pub y: f32,
    pub touched: bool,
}

/// Everything one pad says at one moment (plain values: what the safe code works from).
#[derive(Clone, Debug, PartialEq, Default)]
pub struct Reading {
    pub name: String,
    /// Left and right stick: (x, y), -1 … 1, up and right positive.
    pub sticks: [(f32, f32); 2],
    /// Left and right trigger, 0 … 1.
    pub triggers: [f32; 2],
    pub buttons: Vec<(PadButton, ButtonReading)>,
    /// Gravity (x, y, z, in g) and the turn rate about the vertical (radians a second), when
    /// it has motion and its sensors are on.
    pub motion: Option<([f64; 3], f64)>,
    /// The touchpad's two fingers, when it has one.
    pub touch: Option<[FingerReading; 2]>,
}

impl Reading {
    /// The pad's sources: both sticks, both triggers, its buttons, and pressure, motion and
    /// touchpad where it has them.
    pub fn info(&self, motion: bool) -> PadInfo {
        let mut extra: Vec<PadInput> =
            self.buttons.iter().filter(|(_, b)| b.analog).map(|(button, _)| PadInput::Pressure { button: *button }).collect();
        if motion {
            extra.extend([PadMotion::TiltX, PadMotion::TiltY, PadMotion::Twist].map(|what| PadInput::Motion { what }));
        }
        if self.touch.is_some() {
            for finger in 0..2 {
                extra.extend([TouchWhat::X, TouchWhat::Y, TouchWhat::Touched].map(|what| PadInput::Touch { finger, what }));
            }
        }
        PadInfo {
            name: self.name.clone(),
            sticks: vec![(Side::Left, Axis::X), (Side::Left, Axis::Y), (Side::Right, Axis::X), (Side::Right, Axis::Y)],
            triggers: vec![Side::Left, Side::Right],
            buttons: self.buttons.iter().map(|(b, _)| *b).collect(),
            extra,
            backend: BACKEND,
        }
    }

    /// Every source's value now, as events (a stick -1 … 1, the rest 0 … 1).
    pub fn events(&self) -> Vec<PadEvent> {
        let pad = || self.name.clone();
        let mut out = Vec::new();
        for (i, side) in [Side::Left, Side::Right].into_iter().enumerate() {
            let (x, y) = self.sticks[i];
            out.push(PadEvent::Stick { pad: pad(), side, axis: Axis::X, value: x });
            out.push(PadEvent::Stick { pad: pad(), side, axis: Axis::Y, value: y });
            out.push(PadEvent::Trigger { pad: pad(), side, value: self.triggers[i] });
        }
        for (button, b) in &self.buttons {
            out.push(PadEvent::Button { pad: pad(), button: *button, pressed: b.pressed });
            if b.analog {
                out.push(PadEvent::Input { pad: pad(), input: PadInput::Pressure { button: *button }, value: b.value });
            }
        }
        if let Some((g, turn)) = self.motion {
            for (what, v) in motion_values(g, turn) {
                out.push(PadEvent::Input { pad: pad(), input: PadInput::Motion { what }, value: v });
            }
        }
        if let Some(fingers) = &self.touch {
            for (finger, f) in (0u8..).zip(fingers) {
                // Not touched: across and up rest in the middle.
                let (x, y) = if f.touched { (0.5 + 0.5 * f.x, 0.5 + 0.5 * f.y) } else { (0.5, 0.5) };
                for (what, v) in [(TouchWhat::X, x), (TouchWhat::Y, y), (TouchWhat::Touched, if f.touched { 1.0 } else { 0.0 })] {
                    out.push(PadEvent::Input { pad: pad(), input: PadInput::Touch { finger, what }, value: v.clamp(0.0, 1.0) });
                }
            }
        }
        out
    }
}

/// Motion as sources (0 … 1): tilt across and toward from gravity (level: the middle; a quarter
/// turn either way: the ends), twist from the turn rate (still: the middle; [`TWIST_FULL`]: an
/// end).
pub fn motion_values(g: [f64; 3], turn: f64) -> [(PadMotion, f32); 3] {
    let tilt = |a: f64| (0.5 + 0.5 * a.clamp(-1.0, 1.0)) as f32;
    let twist = (0.5 + 0.5 * (turn as f32 / TWIST_FULL)).clamp(0.0, 1.0);
    [(PadMotion::TiltX, tilt(g[0])), (PadMotion::TiltY, tilt(-g[1])), (PadMotion::Twist, twist)]
}

/// The events that say what changed from `before` to `now` (all of them when `before` is None).
pub fn changes(before: Option<&HashMap<String, f32>>, now: &Reading, seen: &mut HashMap<String, f32>) -> Vec<PadEvent> {
    let mut out = Vec::new();
    for e in now.events() {
        let (key, v) = match &e {
            PadEvent::Stick { side, axis, value, .. } => (format!("{side:?}{axis:?}"), *value),
            PadEvent::Trigger { side, value, .. } => (format!("t{side:?}"), *value),
            PadEvent::Button { button, pressed, .. } => (format!("b{button:?}"), if *pressed { 1.0 } else { 0.0 }),
            PadEvent::Input { input, value, .. } => (format!("{input:?}"), *value),
            _ => continue,
        };
        let moved = before.and_then(|b| b.get(&key)).is_none_or(|old| (old - v).abs() > EPS);
        seen.insert(key, v);
        if moved {
            out.push(e);
        }
    }
    out
}

/// One pad the framework lists, and what it read last.
struct Known {
    ctl: Retained<GCController>,
    name: String,
    last: HashMap<String, f32>,
    info: PadInfo,
}

/// The pads GameController knows (see the module notes).
pub struct ApplePads {
    known: Vec<Known>,
    motion: bool,
}

impl Default for ApplePads {
    fn default() -> Self {
        ApplePads::new()
    }
}

impl ApplePads {
    pub fn new() -> ApplePads {
        // The property is there from macOS 11.3 (before it, background events are monitored
        // anyway); on 11.0 … 11.2 the setter would be an unknown selector, so it is asked first.
        if <GCController as objc2::ClassType>::class().responds_to(objc2::sel!(setShouldMonitorBackgroundEvents:)) {
            // SAFETY: a class property setter taking a plain BOOL; no object or pointer passes.
            unsafe { GCController::setShouldMonitorBackgroundEvents(true) };
        }
        ApplePads { known: Vec::new(), motion: false }
    }

    /// Every pad GameController lists that has a gamepad profile, read now.
    pub fn read_all(&self) -> Vec<Reading> {
        autoreleasepool(|_| controllers().iter().filter_map(|c| read(c, self.motion)).collect())
    }
}

impl PadBackend for ApplePads {
    fn poll(&mut self, out: &mut dyn FnMut(PadEvent)) {
        let motion = self.motion;
        autoreleasepool(|_| {
            let now = controllers();
            // Gone: those no longer listed.
            self.known.retain(|k| {
                let there = now.contains(&k.ctl);
                if !there {
                    out(PadEvent::Disconnected(k.name.clone()));
                }
                there
            });
            for c in now {
                set_sensors(&c, motion);
                let Some(r) = read(&c, motion) else { continue };
                let has_motion = motion_of(&c).is_some();
                match self.known.iter_mut().find(|k| k.ctl == c) {
                    Some(k) => {
                        let mut seen = HashMap::new();
                        for e in changes(Some(&k.last), &r, &mut seen) {
                            out(e);
                        }
                        k.last = seen;
                    }
                    None => {
                        let info = r.info(has_motion);
                        out(PadEvent::Connected(info.clone()));
                        let mut seen = HashMap::new();
                        for e in changes(None, &r, &mut seen) {
                            out(e);
                        }
                        self.known.push(Known { ctl: c, name: r.name.clone(), last: seen, info });
                    }
                }
            }
        });
    }

    fn pads(&self) -> Vec<PadInfo> {
        self.known.iter().map(|k| k.info.clone()).collect()
    }

    fn want_motion(&mut self, on: bool) {
        if on == self.motion {
            return;
        }
        self.motion = on;
        if !on {
            // Off at once (polling sets them on again while wanted).
            autoreleasepool(|_| {
                for k in &self.known {
                    set_sensors(&k.ctl, false);
                }
            });
        }
    }
}

/// Runs this thread's run loop for `seconds` (the main thread's, where GameController learns of
/// pads connecting; for `--gamepads`, which has no event loop).
pub fn run_loop(seconds: f64) {
    let mode = CFString::from_str("kCFRunLoopDefaultMode");
    CFRunLoop::run_in_mode(Some(&mode), seconds, false);
}

/// `--gamepads`, its GameController part: the pads it lists, each with its backend, then for
/// [`super::pads::PROBE_SECONDS`] what they read, a line a second for each (motion on: tilt,
/// twist; the touchpad's fingers), then the ranges seen. Returns the pads' names.
pub fn probe() -> Vec<String> {
    let mut pads = ApplePads::new();
    pads.want_motion(true);
    // The framework learns of the pads through the run loop.
    run_loop(1.0);
    let first = pads.read_all();
    if first.is_empty() {
        println!("gamecontroller: no gamepad (GameController lists none with a gamepad profile)");
        return Vec::new();
    }
    let mut sink = |_e: PadEvent| {};
    pads.poll(&mut sink);
    for k in &pads.known {
        let (info, sensors) = (&k.info, autoreleasepool(|_| sensors_state(&k.ctl)));
        println!("gamepad {} (backend {}): sources {}; {sensors}", info.name, info.backend, info.controls().len());
        let extra: Vec<String> = info.extra.iter().map(|&input| super::Control::Pad { pad: None, input }.label()).collect();
        println!("  beyond sticks, triggers and buttons: {}", if extra.is_empty() { "none".into() } else { extra.join(", ") });
    }
    println!(
        "tilt and turn the pad, slide one or two fingers on the touchpad, press buttons gently: listening for {} s …",
        super::pads::PROBE_SECONDS
    );
    let mut lo: HashMap<String, f32> = HashMap::new();
    let mut hi: HashMap<String, f32> = HashMap::new();
    for _ in 0..super::pads::PROBE_SECONDS {
        let mut rest = 1.0;
        while rest > 0.0 {
            run_loop(0.02);
            pads.poll(&mut |e| {
                if let PadEvent::Input { input, value, pad } = e {
                    let k = format!("{pad} · {}", super::Control::Pad { pad: None, input }.label());
                    let l = lo.entry(k.clone()).or_insert(value);
                    *l = l.min(value);
                    let h = hi.entry(k).or_insert(value);
                    *h = h.max(value);
                }
            });
            rest -= 0.02;
        }
        for r in pads.read_all() {
            let m = r.motion.map_or_else(
                || "motion: none (no sensors, or not on yet)".to_string(),
                |(g, turn)| {
                    let v = motion_values(g, turn);
                    format!(
                        "tilt x {:.2}, tilt y {:.2}, twist {:.2} (gravity {:+.2} {:+.2} {:+.2} g, turn {:+.2} rad/s)",
                        v[0].1, v[1].1, v[2].1, g[0], g[1], g[2], turn
                    )
                },
            );
            let t = r.touch.map_or_else(
                || "touchpad: none".to_string(),
                |f| {
                    let one = |f: &FingerReading| if f.touched { format!("{:+.2} {:+.2}", f.x, f.y) } else { "off".into() };
                    format!("touchpad: finger 1 {}, finger 2 {}", one(&f[0]), one(&f[1]))
                },
            );
            println!("  {}: {m}; {t}", r.name);
        }
    }
    pads.want_motion(false);
    println!("ranges seen (0 … 1):");
    let mut keys: Vec<&String> = lo.keys().collect();
    keys.sort();
    if keys.is_empty() {
        println!("  none moved");
    }
    for k in keys {
        println!("  {k}: least {:.3}, most {:.3}", lo[k], hi[k]);
    }
    first.into_iter().map(|r| r.name).collect()
}

// ---- the calls into the framework ----------------------------------------------------------

fn controllers() -> Vec<Retained<GCController>> {
    // SAFETY: a class getter with no arguments; it returns a retained array of controllers.
    let list = unsafe { GCController::controllers() };
    list.to_vec()
}

fn extended(c: &GCController) -> Option<Retained<GCExtendedGamepad>> {
    // SAFETY: a read-only getter on a live controller (held by `Retained`).
    unsafe { c.extendedGamepad() }
}

fn motion_of(c: &GCController) -> Option<Retained<GCMotion>> {
    // SAFETY: a read-only getter on a live controller.
    unsafe { c.motion() }
}

fn name_of(c: &GCController) -> String {
    // SAFETY: a read-only getter (GCDevice's vendor name) on a live controller.
    let name = unsafe { c.vendorName() };
    canonical(&name.map_or_else(|| "gamepad".to_string(), |n| n.to_string()))
}

fn axis(a: &GCControllerAxisInput) -> f32 {
    // SAFETY: a read-only getter of a float on a live element of a live profile.
    unsafe { a.value() }
}

fn pad_xy(d: &GCControllerDirectionPad) -> (f32, f32) {
    // SAFETY: read-only getters of the pad's two axis elements (retained while read).
    let (x, y) = unsafe { (d.xAxis(), d.yAxis()) };
    (axis(&x), axis(&y))
}

fn button(b: &GCControllerButtonInput) -> ButtonReading {
    // SAFETY: read-only getters of a live button element: pressed, its value, whether analog.
    let (pressed, value, analog) = unsafe { (b.isPressed(), b.value(), b.isAnalog()) };
    ButtonReading { pressed, value, analog }
}

fn touched(b: &GCControllerButtonInput) -> bool {
    // SAFETY: a read-only getter of a live button element.
    unsafe { b.isTouched() }
}

/// Sensors on or off for `c` (if it has motion that needs switching on).
fn set_sensors(c: &GCController, on: bool) {
    let Some(m) = motion_of(c) else { return };
    // SAFETY: read-only getters of a live motion profile.
    let (manual, active) = unsafe { (m.sensorsRequireManualActivation(), m.sensorsActive()) };
    if manual && active != on {
        // SAFETY: a BOOL property setter on a live motion profile; no object or pointer passes.
        unsafe { m.setSensorsActive(on) };
    }
}

/// What pad `c` says now (None without a gamepad profile).
fn read(c: &GCController, motion: bool) -> Option<Reading> {
    let g = extended(c)?;
    // SAFETY: read-only getters of the gamepad profile's elements (each retained while read).
    let (ls, rs, lt, rt, dpad) = unsafe { (g.leftThumbstick(), g.rightThumbstick(), g.leftTrigger(), g.rightTrigger(), g.dpad()) };
    // SAFETY: as above: the profile's buttons (some pads lack the optional ones).
    let (a, b, x, y, l1, r1, menu) =
        unsafe { (g.buttonA(), g.buttonB(), g.buttonX(), g.buttonY(), g.leftShoulder(), g.rightShoulder(), g.buttonMenu()) };
    // SAFETY: as above.
    let (options, home, l3, r3) = unsafe { (g.buttonOptions(), g.buttonHome(), g.leftThumbstickButton(), g.rightThumbstickButton()) };
    // SAFETY: as above: the d-pad's four directions.
    let (up, down, left, right) = unsafe { (dpad.up(), dpad.down(), dpad.left(), dpad.right()) };
    let mut buttons = vec![
        (PadButton::South, button(&a)),
        (PadButton::East, button(&b)),
        (PadButton::West, button(&x)),
        (PadButton::North, button(&y)),
        (PadButton::LeftShoulder, button(&l1)),
        (PadButton::RightShoulder, button(&r1)),
        (PadButton::Start, button(&menu)),
        (PadButton::DPadUp, button(&up)),
        (PadButton::DPadDown, button(&down)),
        (PadButton::DPadLeft, button(&left)),
        (PadButton::DPadRight, button(&right)),
    ];
    for (which, b) in [(PadButton::Select, options), (PadButton::Mode, home), (PadButton::LeftThumb, l3), (PadButton::RightThumb, r3)] {
        if let Some(b) = b {
            buttons.push((which, button(&b)));
        }
    }
    let sticks = [pad_xy(&ls), pad_xy(&rs)];
    let triggers = [button(&lt).value, button(&rt).value];
    let motion = if motion { motion_of(c).and_then(|m| motion_reading(&m)) } else { None };
    let (touch, pressed) = touchpad(g).unzip();
    buttons.extend(pressed.flatten().map(|b| (PadButton::Touchpad, b)));
    Some(Reading { name: name_of(c), sticks, triggers, buttons, motion, touch })
}

fn motion_reading(m: &GCMotion) -> Option<([f64; 3], f64)> {
    // SAFETY: read-only getters of a live motion profile: whether its sensors are on and what
    // it has.
    let (active, manual, has_gravity, has_rate) =
        unsafe { (m.sensorsActive(), m.sensorsRequireManualActivation(), m.hasGravityAndUserAcceleration(), m.hasRotationRate()) };
    if manual && !active {
        return None;
    }
    // Gravity where the framework separates it; otherwise (a DualSense, a DualShock 4) the raw
    // acceleration, which at rest is gravity (a shake adds to it).
    let g = if has_gravity {
        // SAFETY: a read-only getter of a live motion profile (a plain struct of doubles).
        unsafe { m.gravity() }
    } else {
        // SAFETY: as above.
        unsafe { m.acceleration() }
    };
    // SAFETY: as above.
    let turn = if has_rate { unsafe { m.rotationRate() }.z } else { 0.0 };
    Some(([g.x, g.y, g.z], turn))
}

/// Words for a pad's motion sensors, for `--gamepads`.
fn sensors_state(c: &GCController) -> String {
    let Some(m) = motion_of(c) else { return "no motion sensors".into() };
    // SAFETY: read-only getters of a live motion profile.
    let (active, manual, gravity, rate) =
        unsafe { (m.sensorsActive(), m.sensorsRequireManualActivation(), m.hasGravityAndUserAcceleration(), m.hasRotationRate()) };
    format!(
        "sensors {} ({}), {}, {}",
        if active { "on" } else { "off" },
        if manual { "switched on by the app" } else { "always on" },
        if gravity { "gravity" } else { "raw acceleration only" },
        if rate { "turn rate" } else { "no turn rate" }
    )
}

/// The touchpad of a DualSense or a DualShock 4 (two fingers, and its press), if `g` is one.
fn touchpad(g: Retained<GCExtendedGamepad>) -> Option<([FingerReading; 2], Option<ButtonReading>)> {
    let finger = |d: &GCControllerDirectionPad, b: Option<&GCControllerButtonInput>, first: bool| {
        let (x, y) = pad_xy(d);
        // A finger on the pad: its surface reads as touched (the first finger), or it is off the
        // very middle (the pad reports exactly 0, 0 for a lifted finger).
        let on = (first && b.is_some_and(touched)) || x != 0.0 || y != 0.0;
        FingerReading { x, y, touched: on }
    };
    match g.downcast::<GCDualSenseGamepad>() {
        Ok(ds) => {
            // SAFETY: read-only getters of a live DualSense profile's touchpad elements.
            let (p, s, b) = unsafe { (ds.touchpadPrimary(), ds.touchpadSecondary(), ds.touchpadButton()) };
            Some(([finger(&p, Some(&b), true), finger(&s, None, false)], Some(button(&b))))
        }
        Err(g) => {
            let d4 = g.downcast::<GCDualShockGamepad>().ok()?;
            // SAFETY: read-only getters of a live DualShock 4 profile's touchpad elements.
            let (p, s, b) = unsafe { (d4.touchpadPrimary(), d4.touchpadSecondary(), d4.touchpadButton()) };
            Some(([finger(p.as_deref()?, b.as_deref(), true), finger(s.as_deref()?, None, false)], b.as_deref().map(button)))
        }
    }
}

#[cfg(test)]
mod tests;
