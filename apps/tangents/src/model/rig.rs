//! The devices behind the MIDI interfaces ("connected devices"): on each port, by its name, one
//! or more devices, each a MIDI Guide device (`device_data`) or a generic one, with a name of
//! the user's and its channel (1–16, or every channel). Kept for the machine in the prefs.
//!
//! A "midi out" track that sends to one keeps its port and name (with the port's channel and
//! the device's parameters set from it at once, see `app::rig`); while the interface is not
//! there it is said to be ("not connected") and kept.
//!
//! Activity lights: a counter that moves (messages sent, received, pad inputs) lights its LED for
//! [`HOLD`]; the UI's tick lets it go dark.

use crate::device_data::DeviceRef;
use std::collections::BTreeMap;
use std::time::{Duration, Instant};

/// One device on a port.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct PortDevice {
    /// The user's name for it (unique on its port).
    pub name: String,
    /// Its parameters (None: generic, no parameters by name).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub device: Option<DeviceRef>,
    /// Its channel, 1–16 (None: it listens on every channel).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub channel: Option<u8>,
}

impl PortDevice {
    pub fn channel_text(&self) -> String {
        self.channel.map_or_else(|| "omni".to_string(), |c| format!("ch {c}"))
    }
}

/// Every port's devices, by port name.
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(transparent)]
pub struct Rig(pub BTreeMap<String, Vec<PortDevice>>);

impl Rig {
    pub fn is_empty(&self) -> bool {
        self.0.values().all(Vec::is_empty)
    }

    pub fn on(&self, port: &str) -> &[PortDevice] {
        self.0.get(port).map_or(&[], Vec::as_slice)
    }

    /// Device `name` on `port`.
    pub fn find(&self, port: &str, name: &str) -> Option<&PortDevice> {
        self.on(port).iter().find(|d| d.name == name)
    }

    /// Adds a device on `port` (`device` None: generic), named after it (made unique on the
    /// port), on channel 1: its name.
    pub fn add(&mut self, port: &str, device: Option<DeviceRef>) -> String {
        let base = device.as_ref().map_or_else(|| "midi device".to_string(), |d| d.device.to_lowercase());
        let list = self.0.entry(port.to_string()).or_default();
        let mut name = base.clone();
        let mut n = 2;
        while list.iter().any(|d| d.name == name) {
            name = format!("{base} {n}");
            n += 1;
        }
        list.push(PortDevice { name: name.clone(), device, channel: Some(1) });
        name
    }

    pub fn remove(&mut self, port: &str, name: &str) {
        if let Some(list) = self.0.get_mut(port) {
            list.retain(|d| d.name != name);
            if list.is_empty() {
                self.0.remove(port);
            }
        }
    }

    /// Renames `from` on `port` to `to` (trimmed); false when that is empty or taken.
    pub fn rename(&mut self, port: &str, from: &str, to: &str) -> bool {
        let to = to.trim();
        let Some(list) = self.0.get_mut(port) else { return false };
        if to.is_empty() || list.iter().any(|d| d.name == to) {
            return false;
        }
        match list.iter_mut().find(|d| d.name == from) {
            Some(d) => {
                d.name = to.to_string();
                true
            }
            None => false,
        }
    }

    /// Steps the channel of `name` on `port`: 1…16, then every channel ("omni"), and round.
    pub fn step_channel(&mut self, port: &str, name: &str, up: bool) {
        let Some(d) = self.0.get_mut(port).and_then(|l| l.iter_mut().find(|d| d.name == name)) else { return };
        // 0 stands for omni, after 16.
        let now = d.channel.map_or(17, u8::from);
        let next = if up { now % 17 + 1 } else { (now + 15) % 17 + 1 };
        d.channel = (next <= 16).then_some(next);
    }

    /// What a port is called with its devices ("port · minilogue xd, tr-8s").
    pub fn label(&self, port: &str) -> String {
        let names: Vec<&str> = self.on(port).iter().map(|d| d.name.as_str()).collect();
        if names.is_empty() { port.to_lowercase() } else { format!("{} · {}", port.to_lowercase(), names.join(", ")) }
    }
}

/// How long an activity light stays lit after its counter moved.
pub const HOLD: Duration = Duration::from_millis(140);

/// An activity light fed with a counter.
#[derive(Debug, Clone, Copy, Default)]
pub struct Blink {
    last: Option<u32>,
    until: Option<Instant>,
}

impl Blink {
    /// The counter is `count` at `now`: whether the light is lit. The first reading only sets
    /// where it starts.
    pub fn feed(&mut self, count: u32, now: Instant) -> bool {
        if self.last.is_some_and(|l| l != count) {
            self.until = Some(now + HOLD);
        }
        self.last = Some(count);
        self.lit(now)
    }

    pub fn lit(&self, now: Instant) -> bool {
        self.until.is_some_and(|u| now < u)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kit() -> DeviceRef {
        DeviceRef { manufacturer: "Roland".into(), device: "TR-8S".into(), user: false }
    }

    #[test]
    fn devices_are_added_several_to_a_port_renamed_stepped_and_removed() {
        let mut r = Rig::default();
        assert_eq!(r.add("usb midi", Some(kit())), "tr-8s");
        assert_eq!(r.add("usb midi", Some(kit())), "tr-8s 2", "a second one gets its own name");
        assert_eq!(r.add("usb midi", None), "midi device");
        assert_eq!(r.on("usb midi").len(), 3);
        assert_eq!(r.label("usb midi"), "usb midi · tr-8s, tr-8s 2, midi device");
        assert!(r.rename("usb midi", "tr-8s 2", "  drums  "));
        assert!(!r.rename("usb midi", "drums", "tr-8s"), "taken");
        assert!(!r.rename("usb midi", "drums", " "), "empty");
        assert!(r.find("usb midi", "drums").is_some());
        r.step_channel("usb midi", "drums", false);
        assert_eq!(r.find("usb midi", "drums").unwrap().channel, None, "below 1: every channel");
        r.step_channel("usb midi", "drums", true);
        assert_eq!(r.find("usb midi", "drums").unwrap().channel_text(), "ch 1");
        for _ in 0..15 {
            r.step_channel("usb midi", "drums", true);
        }
        assert_eq!(r.find("usb midi", "drums").unwrap().channel, Some(16));
        r.step_channel("usb midi", "drums", true);
        assert_eq!(r.find("usb midi", "drums").unwrap().channel_text(), "omni");
        r.remove("usb midi", "drums");
        r.remove("usb midi", "tr-8s");
        r.remove("usb midi", "midi device");
        assert!(r.is_empty() && r.0.is_empty(), "an empty port goes");
    }

    #[test]
    fn the_rig_round_trips_as_a_map_of_ports() {
        let mut r = Rig::default();
        r.add("a", Some(kit()));
        r.add("b", None);
        r.step_channel("b", "midi device", false);
        let s = serde_json::to_string(&r).unwrap();
        assert!(s.starts_with("{\"a\":[") && !s.contains("\"channel\":null"), "{s}");
        assert_eq!(serde_json::from_str::<Rig>(&s).unwrap(), r);
    }

    #[test]
    fn a_light_is_lit_for_a_moment_after_its_counter_moves() {
        let t0 = Instant::now();
        let mut b = Blink::default();
        assert!(!b.feed(7, t0), "the first reading only sets where it starts");
        assert!(!b.feed(7, t0 + HOLD), "nothing moved");
        assert!(b.feed(8, t0 + HOLD * 2));
        assert!(b.lit(t0 + HOLD * 2 + HOLD / 2));
        assert!(!b.feed(8, t0 + HOLD * 3 + Duration::from_millis(1)), "dark again");
        assert!(b.feed(0, t0 + HOLD * 4), "a counter that starts over moves too");
    }
}
