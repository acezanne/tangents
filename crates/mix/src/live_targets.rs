//! tangents fork: live MIDI addressed to tracks by the app, not by the session.
//!
//! The app plays auditions (a note drawn, a key clicked) on one input port of its own. Which
//! track such an event reaches is told here, at run time, channel by channel: channel `c` of
//! that port plays on the track in slot `c` and on no other, whatever the tracks' input routes
//! say (those stay for the MIDI devices of the machine). So a track is addressed by what it is,
//! the session keeps no channel for it, and as many tracks can be addressed as the port has
//! channels.
//!
//! The machine's MIDI devices can be given a place here too ([`LiveTargets::set_devices`]):
//! then they play on one track, the one the app says, from every device or from one, and the
//! input routes no longer count for them. Until that is set, the routes decide.
//!
//! Lock-free: the app writes slots, the audio thread reads them each block.

use soundcraft_model::{MidiInput, Track, TrackId};
use std::sync::atomic::{AtomicU64, Ordering};

/// Tracks one port addresses: one per channel.
pub const LIVE_TARGETS: usize = 16;

/// A free slot.
const FREE: u64 = u64::MAX;
/// Devices follow the tracks' input routes ([`LiveTargets::devices`] not set).
const ROUTES: u64 = u64::MAX - 1;
/// Every device (no filter on the device's name).
const ANY: u64 = 0;

/// A device name's hash (FNV-1a; never [`ANY`]). Does not allocate: the audio thread calls it.
fn name_hash(name: &str) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in name.bytes() {
        h ^= u64::from(b);
        h = h.wrapping_mul(0x0100_0000_01b3);
    }
    h.max(1)
}

#[derive(Debug)]
pub struct LiveTargets {
    /// The port the app's own events come from.
    port: String,
    slots: [AtomicU64; LIVE_TARGETS],
    /// The track devices play on ([`FREE`]: none; [`ROUTES`]: the routes decide).
    devices: AtomicU64,
    /// The device they come from ([`name_hash`]; [`ANY`]: every one).
    device: AtomicU64,
}

impl LiveTargets {
    pub fn new(port: &str) -> LiveTargets {
        LiveTargets {
            port: port.to_string(),
            slots: std::array::from_fn(|_| AtomicU64::new(FREE)),
            devices: AtomicU64::new(ROUTES),
            device: AtomicU64::new(ANY),
        }
    }

    /// The machine's MIDI devices play on `track` only (None: on no track), from the device
    /// named `device` only (None: from every one). A track that no longer hears a device lets
    /// go of what that device held.
    pub fn set_devices(&self, track: Option<TrackId>, device: Option<&str>) {
        // The filter first: the track never hears a device it is not meant to.
        self.device.store(device.map_or(ANY, name_hash), Ordering::Relaxed);
        self.devices.store(track.map_or(FREE, |t| t.0), Ordering::Relaxed);
    }

    /// The track the devices play on, when the app routes them ([`Self::set_devices`]).
    pub fn devices(&self) -> Option<Option<TrackId>> {
        match self.devices.load(Ordering::Relaxed) {
            ROUTES => None,
            FREE => Some(None),
            t => Some(Some(TrackId(t))),
        }
    }

    /// Whether an event from the device named `device` reaches `track`; None: the routes decide.
    fn device_reaches(&self, device: Option<&str>, track: TrackId) -> Option<bool> {
        let to = self.devices.load(Ordering::Relaxed);
        if to == ROUTES {
            return None;
        }
        let want = self.device.load(Ordering::Relaxed);
        Some(to == track.0 && (want == ANY || device.is_some_and(|d| name_hash(d) == want)))
    }

    pub fn port(&self) -> &str {
        &self.port
    }

    /// Channel `channel` (0..16) addresses `track` from now on (None: nothing).
    pub fn set(&self, channel: usize, track: Option<TrackId>) {
        if let Some(s) = self.slots.get(channel) {
            s.store(track.map_or(FREE, |t| t.0), Ordering::Relaxed);
        }
    }

    /// The track channel `channel` (0..16) addresses.
    pub fn track(&self, channel: u8) -> Option<TrackId> {
        let v = self.slots.get(usize::from(channel))?.load(Ordering::Relaxed);
        (v != FREE).then_some(TrackId(v))
    }

    /// The channel (0..16) that addresses `track`.
    pub fn channel_of(&self, track: TrackId) -> Option<u8> {
        self.slots.iter().position(|s| s.load(Ordering::Relaxed) == track.0).and_then(|c| u8::try_from(c).ok())
    }
}

/// What a track listens to: its input route, and the app's port as [`LiveTargets`] tells.
#[derive(Clone, Copy)]
pub(crate) struct Listen<'a> {
    pub(crate) input: MidiInput<'a>,
    pub(crate) track: TrackId,
    pub(crate) targets: Option<&'a LiveTargets>,
}

impl<'a> Listen<'a> {
    pub(crate) fn of(t: &'a Track, targets: Option<&'a LiveTargets>) -> Listen<'a> {
        Listen { input: MidiInput::of(&t.mixer.input), track: t.id, targets }
    }

    /// Whether an event on `channel` (0..=15) from the port named `device` reaches the track.
    pub(crate) fn accepts(&self, device: Option<&str>, channel: u8) -> bool {
        match self.targets {
            Some(t) if device == Some(t.port()) => t.track(channel) == Some(self.track),
            Some(t) => t.device_reaches(device, self.track).unwrap_or_else(|| self.input.accepts(device, channel)),
            None => self.input.accepts(device, channel),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use soundcraft_model::Route;

    #[test]
    fn the_apps_port_reaches_only_the_addressed_track_others_follow_the_route() {
        let targets = LiveTargets::new("app");
        let mut s = soundcraft_model::Session::default();
        let id = s.add_track(soundcraft_model::TrackKind::Instrument, soundcraft_model::ChannelFormat::Stereo, None);
        targets.set(3, Some(id));
        let t = s.track_mut(id).unwrap();
        t.mixer.input = Route::Hardware("MIDI:1:*".into());
        let t = s.track(id).unwrap();
        let l = Listen::of(t, Some(&targets));
        assert!(l.accepts(Some("app"), 3));
        assert!(!l.accepts(Some("app"), 0), "its route's channel does not count on the app's port");
        assert!(l.accepts(Some("keys"), 0) && !l.accepts(Some("keys"), 3), "a device follows the route");
        assert_eq!((targets.channel_of(id), targets.track(3)), (Some(3), Some(id)));
        targets.set(3, None);
        assert!(!l.accepts(Some("app"), 3));
        assert!(Listen::of(t, None).accepts(Some("app"), 0), "without targets: the route alone");
    }

    #[test]
    fn devices_play_on_the_track_the_app_says_from_every_device_or_one() {
        let targets = LiveTargets::new("app");
        let mut s = soundcraft_model::Session::default();
        let a = s.add_track(soundcraft_model::TrackKind::Instrument, soundcraft_model::ChannelFormat::Stereo, None);
        let b = s.add_track(soundcraft_model::TrackKind::Instrument, soundcraft_model::ChannelFormat::Stereo, None);
        targets.set(0, Some(a));
        let (la, lb) = (Listen::of(s.track(a).unwrap(), Some(&targets)), Listen::of(s.track(b).unwrap(), Some(&targets)));
        assert!(la.accepts(Some("keys"), 0) && lb.accepts(Some("keys"), 0), "the routes decide at first");
        assert_eq!(targets.devices(), None);
        targets.set_devices(Some(b), None);
        assert!(!la.accepts(Some("keys"), 0) && lb.accepts(Some("keys"), 5) && lb.accepts(Some("pads"), 0));
        assert!(la.accepts(Some("app"), 0) && !lb.accepts(Some("app"), 0), "the app's port as before");
        targets.set_devices(Some(b), Some("pads"));
        assert!(!lb.accepts(Some("keys"), 0) && lb.accepts(Some("pads"), 3));
        targets.set_devices(None, None);
        assert!(!la.accepts(Some("keys"), 0) && !lb.accepts(Some("pads"), 0));
        assert_eq!(targets.devices(), Some(None));
    }
}
