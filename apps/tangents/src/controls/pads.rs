//! Gamepads as controller sources: sticks (each axis a source, by position or nudging), analog
//! triggers, buttons and the d-pad (on or off). A [`PadBackend`] reports what the pads do as
//! [`PadEvent`]s; [`apply`] turns them into the [`Hub`]'s values through the dead zone. The real
//! backends are gilrs ([`Gilrs`]: IOKit HID on macOS, Windows.Gaming.Input on Windows, evdev on
//! Linux) and, on macOS, Apple's GameController framework (`apple_pads`: Bluetooth pads, motion,
//! touchpads, button pressure), polled by the controls thread; tests drive a [`FakePads`] feed.
//!
//! **No pad twice.** On macOS both backends run, merged by [`Merged`]: a pad GameController
//! knows is read from GameController only, and whatever gilrs says about a pad of the same name
//! (by family, [`canonical`]) is dropped; gilrs still reads the pads GameController does not
//! support. Names are compared by family so a row learnt on one backend works on the other.

use super::{Axis, Control, Hub, PadButton, PadInput, Side, StickMode, dead_zone};

/// A gamepad that is connected: its name, and the inputs it has.
#[derive(Clone, Debug, PartialEq)]
pub struct PadInfo {
    pub name: String,
    pub sticks: Vec<(Side, Axis)>,
    pub triggers: Vec<Side>,
    pub buttons: Vec<PadButton>,
    /// Its other sources: button pressure, motion, touchpad (GameController's pads).
    pub extra: Vec<PadInput>,
    /// The backend that reads it ("gilrs", "gamecontroller").
    pub backend: &'static str,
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
        out.extend(self.extra.iter().map(|&input| Control::Pad { pad: pad.clone(), input }));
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
    /// Any other source (pressure, motion, touchpad), its value 0 … 1.
    Input {
        pad: String,
        input: PadInput,
        value: f32,
    },
    Connected(PadInfo),
    Disconnected(String),
}

impl PadEvent {
    /// The pad it is about.
    pub fn pad(&self) -> &str {
        match self {
            PadEvent::Stick { pad, .. } | PadEvent::Trigger { pad, .. } | PadEvent::Button { pad, .. } | PadEvent::Input { pad, .. } => pad,
            PadEvent::Connected(i) => &i.name,
            PadEvent::Disconnected(n) => n,
        }
    }
}

/// A pad's name by family, so the same pad has one name whichever backend reads it (gilrs
/// names a DualSense after its mapping, "PS5 Controller"; GameController after the product,
/// "DualSense Wireless Controller"). Other pads keep their own name.
pub fn canonical(name: &str) -> String {
    let l = name.to_lowercase();
    let family = if l.contains("dualsense") || l.contains("ps5") {
        "DualSense Wireless Controller"
    } else if l.contains("dualshock") || l.contains("ps4") {
        "DUALSHOCK 4 Wireless Controller"
    } else if l.contains("xbox") {
        "Xbox Wireless Controller"
    } else {
        return name.trim().to_string();
    };
    family.to_string()
}

/// Where gamepad events come from.
pub trait PadBackend {
    /// Every event since the last call, in order.
    fn poll(&mut self, out: &mut dyn FnMut(PadEvent));
    /// The gamepads connected now.
    fn pads(&self) -> Vec<PadInfo>;
    /// Whether a row reads the pads' motion (sensors that cost power are on only then).
    fn want_motion(&mut self, _on: bool) {}
}

/// Two backends as one: every pad `first` knows is read from it alone; `second` adds the pads
/// `first` does not know (see the module notes).
pub struct Merged<A, B> {
    pub first: A,
    pub second: B,
}

impl<A: PadBackend, B: PadBackend> PadBackend for Merged<A, B> {
    fn poll(&mut self, out: &mut dyn FnMut(PadEvent)) {
        self.first.poll(out);
        let mine: Vec<String> = self.first.pads().iter().map(|p| canonical(&p.name)).collect();
        self.second.poll(&mut |e| {
            if !mine.contains(&canonical(e.pad())) {
                out(e);
            }
        });
    }

    fn pads(&self) -> Vec<PadInfo> {
        let mut all = self.first.pads();
        let mine: Vec<String> = all.iter().map(|p| canonical(&p.name)).collect();
        all.extend(self.second.pads().into_iter().filter(|p| !mine.contains(&canonical(&p.name))));
        all
    }

    fn want_motion(&mut self, on: bool) {
        self.first.want_motion(on);
        self.second.want_motion(on);
    }
}

/// `e` into the hub (sticks through the dead zone `dz`); the pads' list kept in `pads`.
pub fn apply(hub: &Hub, e: PadEvent, dz: f32, pads: &mut Vec<PadInfo>) {
    let c = |pad: String, input| Control::Pad { pad: Some(pad), input };
    match e {
        PadEvent::Stick { pad, side, axis, value } => {
            let v = 0.5 + 0.5 * dead_zone(value, dz);
            hub.set_from_device(c(pad, PadInput::Stick { side, axis, mode: StickMode::Position }), v);
        }
        PadEvent::Trigger { pad, side, value } => hub.set_from_device(c(pad, PadInput::Trigger { side }), value.clamp(0.0, 1.0)),
        PadEvent::Button { pad, button, pressed } => hub.set_from_device(c(pad, PadInput::Button { button }), if pressed { 1.0 } else { 0.0 }),
        PadEvent::Input { pad, input, value } => hub.set_from_device(c(pad, input), value.clamp(0.0, 1.0)),
        PadEvent::Connected(info) => {
            pads.retain(|p| p.name != info.name);
            pads.push(info);
        }
        PadEvent::Disconnected(name) => pads.retain(|p| p.name != name),
    }
}

/// A feed of events written by hand (tests, and the place a new backend is tried out).
#[cfg(test)]
#[derive(Default)]
pub struct FakePads {
    pub queue: Vec<PadEvent>,
    pub connected: Vec<PadInfo>,
}

#[cfg(test)]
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
        PadInfo { name: canonical(p.name()), sticks, triggers, buttons, extra: Vec::new(), backend: "gilrs" }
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
        // (gilrs has no name for it.)
        PadButton::Touchpad => return None,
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
            let name = canonical(pad.name());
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

/// How long `--gamepads` listens.
pub const PROBE_SECONDS: u64 = 10;

/// One input's events in the probe: the first value (where it rested), the least, the most,
/// the last, how many.
struct Seen {
    first: f32,
    lo: f32,
    hi: f32,
    last: f32,
    n: u32,
}

impl Seen {
    fn new(v: f32) -> Seen {
        Seen { first: v, lo: v, hi: v, last: v, n: 1 }
    }

    fn add(&mut self, v: f32) {
        (self.lo, self.hi, self.last, self.n) = (self.lo.min(v), self.hi.max(v), v, self.n + 1);
    }
}

/// `--gamepads`: lists the gamepads gilrs sees (name, ids, mapping, the inputs it maps), then
/// listens for [`PROBE_SECONDS`] while the owner moves everything, and reports per axis and per
/// analog button (triggers) the first value (at rest), least, most and last, the buttons pressed,
/// and gilrs's own state at the end. gilrs reports changes only: an input not touched sends
/// nothing. Read only; no window.
pub fn probe() -> std::process::ExitCode {
    use std::collections::BTreeMap;
    use std::io::Write;
    use std::time::{Duration, Instant};
    #[cfg(target_os = "macos")]
    let apple = super::apple_pads::probe();
    #[cfg(not(target_os = "macos"))]
    let apple: Vec<String> = Vec::new();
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
            "gamepad {id}: {name} (system name {:?}, vendor {:?}, product {:?}, mapping {:?}, power {:?})",
            p.os_name(),
            p.vendor_id(),
            p.product_id(),
            p.mapping_source(),
            p.power_info()
        );
        let info = Gilrs::info(&p);
        let by = if apple.contains(&info.name) { "gamecontroller (the app reads it there; gilrs's events for it are dropped)" } else { "gilrs" };
        println!("  backend in the app: {by}");
        println!("  maps: sticks {:?}; triggers {:?}; buttons {:?}", info.sticks, info.triggers, info.buttons);
    }
    println!("move the sticks and squeeze the triggers now (press a few buttons too): listening for {PROBE_SECONDS} s …");
    let _ = std::io::stdout().flush();
    let mut axes: BTreeMap<(usize, String), Seen> = BTreeMap::new();
    let mut analog: BTreeMap<(usize, String), Seen> = BTreeMap::new();
    let mut pressed: BTreeMap<(usize, String), u32> = BTreeMap::new();
    let mut other = 0u32;
    let start = Instant::now();
    while start.elapsed() < Duration::from_secs(PROBE_SECONDS) {
        while let Some(ev) = g.next_event() {
            let pad: usize = ev.id.into();
            match ev.event {
                gilrs::EventType::AxisChanged(a, v, c) => {
                    axes.entry((pad, format!("{a:?} ({c})"))).and_modify(|s| s.add(v)).or_insert_with(|| Seen::new(v));
                }
                gilrs::EventType::ButtonChanged(b, v, c) => {
                    analog.entry((pad, format!("{b:?} ({c})"))).and_modify(|s| s.add(v)).or_insert_with(|| Seen::new(v));
                }
                gilrs::EventType::ButtonPressed(b, c) => *pressed.entry((pad, format!("{b:?} ({c})"))).or_default() += 1,
                gilrs::EventType::Connected | gilrs::EventType::Disconnected => {
                    println!("  (gamepad {pad} {})", if ev.event == gilrs::EventType::Connected { "connected" } else { "disconnected" });
                }
                _ => other += 1,
            }
        }
        std::thread::sleep(Duration::from_millis(2));
    }
    let print = |title: &str, m: &BTreeMap<(usize, String), Seen>| {
        println!("{title}:");
        if m.is_empty() {
            println!("  none moved");
        }
        for ((pad, name), s) in m {
            println!("  pad {pad} {name}: first {:+.4}, least {:+.4}, most {:+.4}, last {:+.4} ({} events)", s.first, s.lo, s.hi, s.last, s.n);
        }
    };
    print("axes", &axes);
    print("analog buttons (triggers)", &analog);
    println!("buttons pressed:");
    if pressed.is_empty() {
        println!("  none");
    }
    for ((pad, name), k) in &pressed {
        println!("  pad {pad} {name} ×{k}");
    }
    if other > 0 {
        println!("({other} other events)");
    }
    // gilrs's cached state, now that events have arrived (what it holds at the end).
    for (id, name) in &pads {
        let p = g.gamepad(*id);
        let state: Vec<String> =
            p.state()
                .axes()
                .map(|(code, d)| format!("{}={:+.3}", p.axis_or_btn_name(code).map_or_else(|| code.to_string(), |n| format!("{n:?}")), d.value()))
                .chain(
                    p.state().buttons().filter(|(_, d)| d.value() > 0.0).map(|(code, d)| {
                        format!("{}={:.3}", p.axis_or_btn_name(code).map_or_else(|| code.to_string(), |n| format!("{n:?}")), d.value())
                    }),
                )
                .collect();
        println!("gilrs state at the end, gamepad {id} ({name}): {}", if state.is_empty() { "nothing cached".into() } else { state.join(", ") });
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
        let info = PadInfo {
            name: "dualshock".into(),
            sticks: vec![(Side::Left, Axis::X)],
            triggers: vec![Side::Right],
            buttons: vec![PadButton::South],
            extra: Vec::new(),
            backend: "fake",
        };
        fake.queue = vec![
            PadEvent::Connected(info.clone()),
            PadEvent::Stick { pad: "dualshock".into(), side: Side::Left, axis: Axis::X, value: 0.05 },
            PadEvent::Trigger { pad: "dualshock".into(), side: Side::Right, value: 0.7 },
            PadEvent::Button { pad: "dualshock".into(), button: PadButton::South, pressed: true },
        ];
        let mut pads = Vec::new();
        fake.poll(&mut |e| apply(&hub, e, 0.1, &mut pads));
        assert_eq!(pads, std::slice::from_ref(&info));
        assert_eq!(fake.pads(), std::slice::from_ref(&info));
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
