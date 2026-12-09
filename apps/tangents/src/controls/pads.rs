//! Gamepads as controller sources: sticks (each axis a source, by position or nudging), analog
//! triggers, buttons and the d-pad (on or off). A [`PadBackend`] reports what the pads do as
//! [`PadEvent`]s; [`apply`] turns them into the [`Hub`]'s values through the dead zone. The real
//! backend is gilrs ([`Gilrs`]: IOKit HID on macOS, Windows.Gaming.Input on Windows, evdev on
//! Linux), polled by the controls thread; tests drive a [`FakePads`] feed.

use super::{Axis, Control, Hub, PadButton, PadInput, Side, StickMode, dead_zone};

/// A gamepad that is connected: its name, and the inputs it has.
#[derive(Clone, Debug, PartialEq)]
pub struct PadInfo {
    pub name: String,
    pub sticks: Vec<(Side, Axis)>,
    pub triggers: Vec<Side>,
    pub buttons: Vec<PadButton>,
}

impl PadInfo {
    /// Every source it offers (a stick axis in both modes).
    pub fn controls(&self) -> Vec<Control> {
        let pad = Some(self.name.clone());
        let mut out = Vec::new();
        for &(side, axis) in &self.sticks {
            for mode in [StickMode::Position, StickMode::Nudge] {
                out.push(Control::Pad { pad: pad.clone(), input: PadInput::Stick { side, axis, mode } });
            }
        }
        out.extend(self.triggers.iter().map(|&side| Control::Pad { pad: pad.clone(), input: PadInput::Trigger { side } }));
        out.extend(self.buttons.iter().map(|&button| Control::Pad { pad: pad.clone(), input: PadInput::Button { button } }));
        out
    }
}

/// What a gamepad did.
#[derive(Clone, Debug, PartialEq)]
pub enum PadEvent {
    /// A stick's axis, -1 … 1 (up and right positive).
    Stick {
        pad: String,
        side: Side,
        axis: Axis,
        value: f32,
    },
    /// An analog trigger, 0 … 1.
    Trigger {
        pad: String,
        side: Side,
        value: f32,
    },
    Button {
        pad: String,
        button: PadButton,
        pressed: bool,
    },
    Connected(PadInfo),
    Disconnected(String),
}

/// Where gamepad events come from.
pub trait PadBackend {
    /// Every event since the last call, in order.
    fn poll(&mut self, out: &mut dyn FnMut(PadEvent));
    /// The gamepads connected now.
    fn pads(&self) -> Vec<PadInfo>;
}

/// `e` into the hub (sticks through the dead zone `dz`); the pads' list kept in `pads`.
pub fn apply(hub: &Hub, e: PadEvent, dz: f32, pads: &mut Vec<PadInfo>) {
    let c = |pad: String, input| Control::Pad { pad: Some(pad), input };
    match e {
        PadEvent::Stick { pad, side, axis, value } => {
            let v = 0.5 + 0.5 * dead_zone(value, dz);
            hub.set(c(pad, PadInput::Stick { side, axis, mode: StickMode::Position }), v);
        }
        PadEvent::Trigger { pad, side, value } => hub.set(c(pad, PadInput::Trigger { side }), value.clamp(0.0, 1.0)),
        PadEvent::Button { pad, button, pressed } => hub.set(c(pad, PadInput::Button { button }), if pressed { 1.0 } else { 0.0 }),
        PadEvent::Connected(info) => {
            pads.retain(|p| p.name != info.name);
            pads.push(info);
        }
        PadEvent::Disconnected(name) => pads.retain(|p| p.name != name),
    }
}

/// A feed of events written by hand (tests, and the place a new backend is tried out).
#[derive(Default)]
pub struct FakePads {
    pub queue: Vec<PadEvent>,
    pub connected: Vec<PadInfo>,
}

impl PadBackend for FakePads {
    fn poll(&mut self, out: &mut dyn FnMut(PadEvent)) {
        for e in self.queue.drain(..) {
            match &e {
                PadEvent::Connected(i) => self.connected.push(i.clone()),
                PadEvent::Disconnected(n) => self.connected.retain(|p| &p.name != n),
                _ => {}
            }
            out(e);
        }
    }

    fn pads(&self) -> Vec<PadInfo> {
        self.connected.clone()
    }
}

/// The real gamepads, through gilrs (its own dead-zone filter off: ours applies).
pub struct Gilrs {
    g: gilrs::Gilrs,
}

impl Gilrs {
    pub fn new() -> Result<Gilrs, String> {
        let g = gilrs::GilrsBuilder::new().with_default_filters(false).build().map_err(|e| e.to_string())?;
        Ok(Gilrs { g })
    }

    pub fn info(p: &gilrs::Gamepad<'_>) -> PadInfo {
        use gilrs::{Axis as A, Button as B};
        let sticks = [
            (A::LeftStickX, Side::Left, Axis::X),
            (A::LeftStickY, Side::Left, Axis::Y),
            (A::RightStickX, Side::Right, Axis::X),
            (A::RightStickY, Side::Right, Axis::Y),
        ]
        .into_iter()
        .filter(|(a, _, _)| p.axis_code(*a).is_some())
        .map(|(_, s, x)| (s, x))
        .collect();
        let triggers = [(B::LeftTrigger2, Side::Left), (B::RightTrigger2, Side::Right)]
            .into_iter()
            .filter(|(b, _)| p.button_code(*b).is_some())
            .map(|(_, s)| s)
            .collect();
        let buttons = PadButton::ALL.into_iter().filter(|b| button_of(*b).is_some_and(|g| p.button_code(g).is_some())).collect();
        PadInfo { name: p.name().to_string(), sticks, triggers, buttons }
    }

    /// The underlying gilrs (for the probe).
    pub fn raw(&mut self) -> &mut gilrs::Gilrs {
        &mut self.g
    }
}

fn button_of(b: PadButton) -> Option<gilrs::Button> {
    use gilrs::Button as B;
    Some(match b {
        PadButton::South => B::South,
        PadButton::East => B::East,
        PadButton::North => B::North,
        PadButton::West => B::West,
        PadButton::LeftShoulder => B::LeftTrigger,
        PadButton::RightShoulder => B::RightTrigger,
        PadButton::Select => B::Select,
        PadButton::Start => B::Start,
        PadButton::Mode => B::Mode,
        PadButton::LeftThumb => B::LeftThumb,
        PadButton::RightThumb => B::RightThumb,
        PadButton::DPadUp => B::DPadUp,
        PadButton::DPadDown => B::DPadDown,
        PadButton::DPadLeft => B::DPadLeft,
        PadButton::DPadRight => B::DPadRight,
    })
}

fn pad_button(b: gilrs::Button) -> Option<PadButton> {
    PadButton::ALL.into_iter().find(|p| button_of(*p) == Some(b))
}

impl PadBackend for Gilrs {
    fn poll(&mut self, out: &mut dyn FnMut(PadEvent)) {
        use gilrs::{Axis as A, Button as B, EventType as E};
        while let Some(ev) = self.g.next_event() {
            let pad = self.g.gamepad(ev.id);
            let name = pad.name().to_string();
            match ev.event {
                E::AxisChanged(a, v, _) => {
                    let (side, axis) = match a {
                        A::LeftStickX => (Side::Left, Axis::X),
                        A::LeftStickY => (Side::Left, Axis::Y),
                        A::RightStickX => (Side::Right, Axis::X),
                        A::RightStickY => (Side::Right, Axis::Y),
                        // Some pads report the triggers as axes (-1 up … 1 down, or 0 … 1).
                        A::LeftZ | A::RightZ => {
                            let side = if a == A::LeftZ { Side::Left } else { Side::Right };
                            out(PadEvent::Trigger { pad: name, side, value: v.clamp(0.0, 1.0) });
                            continue;
                        }
                        A::DPadX | A::DPadY => {
                            let (neg, pos) =
                                if a == A::DPadX { (PadButton::DPadLeft, PadButton::DPadRight) } else { (PadButton::DPadDown, PadButton::DPadUp) };
                            out(PadEvent::Button { pad: name.clone(), button: neg, pressed: v < -0.5 });
                            out(PadEvent::Button { pad: name, button: pos, pressed: v > 0.5 });
                            continue;
                        }
                        A::Unknown => continue,
                    };
                    out(PadEvent::Stick { pad: name, side, axis, value: v });
                }
                E::ButtonChanged(b @ (B::LeftTrigger2 | B::RightTrigger2), v, _) => {
                    let side = if b == B::LeftTrigger2 { Side::Left } else { Side::Right };
                    out(PadEvent::Trigger { pad: name, side, value: v });
                }
                E::ButtonPressed(b, _) | E::ButtonReleased(b, _) => {
                    if let Some(button) = pad_button(b) {
                        out(PadEvent::Button { pad: name, button, pressed: matches!(ev.event, E::ButtonPressed(..)) });
                    }
                }
                E::Connected => out(PadEvent::Connected(Gilrs::info(&pad))),
                E::Disconnected => out(PadEvent::Disconnected(name)),
                _ => {}
            }
        }
    }

    fn pads(&self) -> Vec<PadInfo> {
        self.g.gamepads().map(|(_, p)| Gilrs::info(&p)).collect()
    }
}

/// `--gamepads`: lists the gamepads gilrs sees, then reads them for about two seconds and
/// prints each axis's range (the resting noise, if nothing is touched) and the buttons pressed.
/// Read only; no window.
pub fn probe() -> std::process::ExitCode {
    use std::collections::BTreeMap;
    use std::time::{Duration, Instant};
    let mut g = match gilrs::GilrsBuilder::new().with_default_filters(false).build() {
        Ok(g) => g,
        Err(e) => {
            println!("gamepads: gilrs could not start: {e}");
            return std::process::ExitCode::FAILURE;
        }
    };
    // Let the system report what is plugged in.
    let settle = Instant::now();
    while settle.elapsed() < Duration::from_millis(500) {
        while g.next_event().is_some() {}
        std::thread::sleep(Duration::from_millis(5));
    }
    let pads: Vec<_> = g.gamepads().map(|(id, p)| (id, p.name().to_string())).collect();
    if pads.is_empty() {
        println!("gamepads: none connected (gilrs sees no gamepad)");
        return std::process::ExitCode::SUCCESS;
    }
    for (id, name) in &pads {
        let p = g.gamepad(*id);
        println!(
            "gamepad {id}: {name} (os name {:?}, vendor {:?}, product {:?}, mapping {:?}, power {:?})",
            p.os_name(),
            p.vendor_id(),
            p.product_id(),
            p.mapping_source(),
            p.power_info()
        );
        let info = Gilrs::info(&p);
        println!("  sticks {:?}; triggers {:?}; buttons {:?}", info.sticks, info.triggers, info.buttons);
        let axes: Vec<String> = p
            .state()
            .axes()
            .map(|(code, d)| format!("{code}={:.3}{}", d.value(), p.axis_or_btn_name(code).map(|n| format!(" ({n:?})")).unwrap_or_default()))
            .collect();
        println!("  axes now: {}", axes.join(", "));
    }
    println!("sampling for 2 s (leave the sticks alone to see their resting noise) …");
    // (pad, input) → (min, max, sum, sum of squares, count)
    let mut stats: BTreeMap<(usize, String), (f32, f32, f64, f64, u64)> = BTreeMap::new();
    let mut presses: BTreeMap<(usize, String), u32> = BTreeMap::new();
    let mut events = 0u32;
    let start = Instant::now();
    while start.elapsed() < Duration::from_secs(2) {
        while let Some(ev) = g.next_event() {
            let pad: usize = ev.id.into();
            match ev.event {
                gilrs::EventType::ButtonPressed(b, c) => *presses.entry((pad, format!("{b:?} ({c})"))).or_default() += 1,
                gilrs::EventType::ButtonChanged(b, v, c) => {
                    let s = stats.entry((pad, format!("button {b:?} ({c}) events"))).or_insert((f32::MAX, f32::MIN, 0.0, 0.0, 0));
                    s.0 = s.0.min(v);
                    s.1 = s.1.max(v);
                }
                gilrs::EventType::AxisChanged(a, v, c) => {
                    let s = stats.entry((pad, format!("{a:?} ({c}) events"))).or_insert((f32::MAX, f32::MIN, 0.0, 0.0, 0));
                    s.0 = s.0.min(v);
                    s.1 = s.1.max(v);
                    events += 1;
                }
                _ => {}
            }
        }
        for (id, _) in &pads {
            let p = g.gamepad(*id);
            for (code, d) in p.state().axes() {
                let name = p.axis_or_btn_name(code).map_or_else(|| format!("axis {code}"), |n| format!("{n:?} ({code})"));
                let v = d.value();
                let s = stats.entry(((*id).into(), name)).or_insert((f32::MAX, f32::MIN, 0.0, 0.0, 0));
                s.0 = s.0.min(v);
                s.1 = s.1.max(v);
                s.2 += f64::from(v);
                s.3 += f64::from(v) * f64::from(v);
                s.4 += 1;
            }
        }
        std::thread::sleep(Duration::from_millis(4));
    }
    for ((pad, name), (lo, hi, sum, sq, n)) in &stats {
        if *n > 0 {
            let mean = sum / *n as f64;
            let sd = (sq / *n as f64 - mean * mean).max(0.0).sqrt();
            println!("  pad {pad} {name}: {lo:+.4} … {hi:+.4} (mean {mean:+.4}, sd {sd:.4}, spread {:.4})", hi - lo);
        } else {
            println!("  pad {pad} {name}: {lo:+.4} … {hi:+.4}");
        }
    }
    println!("  {events} axis events in 2 s (none: the axes did not move, or the pad sends no change at rest)");
    for ((pad, name), k) in &presses {
        println!("  pad {pad} pressed {name} ×{k}");
    }
    std::process::ExitCode::SUCCESS
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::controls::Hub;

    #[test]
    fn pad_events_reach_the_hub_through_the_dead_zone() {
        let hub = Hub::default();
        let mut fake = FakePads::default();
        let info =
            PadInfo { name: "dualshock".into(), sticks: vec![(Side::Left, Axis::X)], triggers: vec![Side::Right], buttons: vec![PadButton::South] };
        fake.queue = vec![
            PadEvent::Connected(info.clone()),
            PadEvent::Stick { pad: "dualshock".into(), side: Side::Left, axis: Axis::X, value: 0.05 },
            PadEvent::Trigger { pad: "dualshock".into(), side: Side::Right, value: 0.7 },
            PadEvent::Button { pad: "dualshock".into(), button: PadButton::South, pressed: true },
        ];
        let mut pads = Vec::new();
        fake.poll(&mut |e| apply(&hub, e, 0.1, &mut pads));
        assert_eq!(pads, [info.clone()]);
        assert_eq!(fake.pads(), [info.clone()]);
        let pad = |input| Control::Pad { pad: Some("dualshock".into()), input };
        let stick = pad(PadInput::Stick { side: Side::Left, axis: Axis::X, mode: StickMode::Position });
        assert_eq!(hub.latest(&stick), Some(0.5), "inside the dead zone: centred");
        assert_eq!(hub.latest(&pad(PadInput::Trigger { side: Side::Right })), Some(0.7));
        assert_eq!(hub.latest(&pad(PadInput::Button { button: PadButton::South })), Some(1.0));
        // Any pad: the same input of whichever sent last.
        let any = Control::Pad { pad: None, input: PadInput::Stick { side: Side::Left, axis: Axis::X, mode: StickMode::Nudge } };
        assert_eq!(hub.latest(&any), Some(0.5), "a nudge reads its stick's position");
        fake.queue = vec![
            PadEvent::Stick { pad: "dualshock".into(), side: Side::Left, axis: Axis::X, value: -1.0 },
            PadEvent::Disconnected("dualshock".into()),
        ];
        fake.poll(&mut |e| apply(&hub, e, 0.1, &mut pads));
        assert_eq!(hub.latest(&stick), Some(0.0), "full left");
        assert!(pads.is_empty(), "unplugged");
        // The sources a pad offers: each stick axis in both modes, its triggers and buttons.
        assert_eq!(info.controls().len(), 4);
    }
}
