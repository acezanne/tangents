//! tangents fork: a MIDI device's own parameters, moved by the timeline (automation lanes and
//! the matrix) and sent with the track's notes.
//!
//! A "midi out" track may name the device it plays (its parameters by name; the app reads them
//! from device files). The engine knows nothing of names: a device parameter is its address on
//! the wire, written as a text id, and its value is the raw number the device takes:
//!
//! - `cc:<n>`: a 7-bit controller, 0–127;
//! - `cc:<msb>:<lsb>`: a 14-bit controller pair (MSB controller, then LSB), 0–16383;
//! - `nrpn:<msb>:<lsb>`: an NRPN with a 7-bit value (99, 98, then data entry 6), 0–127;
//! - `nrpn14:<msb>:<lsb>`: an NRPN with a 14-bit value (99, 98, 6, then 38), 0–16383.
//!
//! The lanes are instrument lanes (`instrument_automation`'s reserved slot) whose parameter is
//! such an id; the matrix reaches them as instrument parameters of the same id. Each block of a
//! track that sends, the value of every such lane with points (a matrix row on it wins, as for
//! any parameter) is sent when its whole number changed, at the block's start, into the same
//! ring as the notes, so it reaches the device in time with them. Thinned: an address sends at
//! most every [`MIN_GAP_MS`]; a change in between goes when the gap is over, at its newest
//! value. Nothing here allocates; at most [`ADDRESSES`] addresses per track are followed.
//!
//! The device's set values (its front panel, as tangents keeps it) are sent by the app when
//! they are moved, not from here. Offline renders send nothing: a bounce is the internal sound.

use super::instrument_automation::INSTRUMENT_LANE_SLOT;
use super::midi_out::OutBlock;
use super::{AutoParam, Samples, Track};

/// Least time between two sends of one address.
pub const MIN_GAP_MS: f64 = 4.0;
/// Addresses followed per track.
pub const ADDRESSES: usize = 64;

/// Where a device parameter is on the wire.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum DeviceAddr {
    Cc7(u8),
    Cc14(u8, u8),
    Nrpn7(u8, u8),
    Nrpn14(u8, u8),
}

impl DeviceAddr {
    /// The address a text id names (see the module text); None for any other id.
    pub fn parse(id: &str) -> Option<DeviceAddr> {
        let mut it = id.split(':');
        let kind = it.next()?;
        let mut num = || it.next().and_then(|n| n.parse::<u8>().ok()).filter(|n| *n < 128);
        let a = num()?;
        let b = num();
        let addr = match (kind, b) {
            ("cc", None) => DeviceAddr::Cc7(a),
            ("cc", Some(b)) => DeviceAddr::Cc14(a, b),
            ("nrpn", Some(b)) => DeviceAddr::Nrpn7(a, b),
            ("nrpn14", Some(b)) => DeviceAddr::Nrpn14(a, b),
            _ => return None,
        };
        it.next().is_none().then_some(addr)
    }

    /// Its text id.
    pub fn id(&self) -> String {
        match self {
            DeviceAddr::Cc7(a) => format!("cc:{a}"),
            DeviceAddr::Cc14(a, b) => format!("cc:{a}:{b}"),
            DeviceAddr::Nrpn7(a, b) => format!("nrpn:{a}:{b}"),
            DeviceAddr::Nrpn14(a, b) => format!("nrpn14:{a}:{b}"),
        }
    }

    /// The largest value it carries.
    pub fn top(&self) -> u16 {
        match self {
            DeviceAddr::Cc7(_) | DeviceAddr::Nrpn7(..) => 127,
            DeviceAddr::Cc14(..) | DeviceAddr::Nrpn14(..) => 16383,
        }
    }

    /// The messages that set it to `value` (clamped), channel 0 (the route gives the channel),
    /// into `out`; how many. NRPN in the order devices expect: 99, 98, 6, then 38.
    pub fn encode(&self, value: u16, out: &mut [[u8; 3]; 4]) -> usize {
        let v = value.min(self.top());
        let (hi, lo) = ((v >> 7) as u8 & 0x7F, v as u8 & 0x7F);
        let cc = |n: u8, x: u8| [0xB0, n & 0x7F, x & 0x7F];
        match *self {
            DeviceAddr::Cc7(n) => {
                out[0] = cc(n, v as u8);
                1
            }
            DeviceAddr::Cc14(m, l) => {
                out[0] = cc(m, hi);
                out[1] = cc(l, lo);
                2
            }
            DeviceAddr::Nrpn7(m, l) => {
                out[0] = cc(99, m);
                out[1] = cc(98, l);
                out[2] = cc(6, v as u8);
                3
            }
            DeviceAddr::Nrpn14(m, l) => {
                out[0] = cc(99, m);
                out[1] = cc(98, l);
                out[2] = cc(6, hi);
                out[3] = cc(38, lo);
                4
            }
        }
    }
}

/// What a track last sent per address: (address, value, when). Allocated once, with the strip.
pub(crate) struct Sent {
    seen: Vec<(DeviceAddr, u16, Samples)>,
    /// The last block's end: a jump (a seek, a start, the loop going round) sends afresh.
    next: Option<Samples>,
}

impl Sent {
    pub(crate) fn new() -> Sent {
        Sent { seen: Vec::with_capacity(ADDRESSES), next: None }
    }
}

/// Sends the moving device parameters of track `t` for the block at `pos` (see the module
/// text). `mods`: the matrix's values on the instrument's parameters, by id.
pub(crate) fn send<'a>(
    t: &Track,
    pos: Samples,
    frames: usize,
    sample_rate: f32,
    mods: impl Iterator<Item = (&'a str, f32)>,
    sent: &mut Sent,
    out: Option<OutBlock<'_>>,
) {
    let Some(out) = out else {
        sent.next = None;
        return;
    };
    let jumped = sent.next != Some(pos);
    sent.next = Some(pos + frames as i64);
    if jumped {
        sent.seen.clear();
    }
    let gap = (MIN_GAP_MS * f64::from(sample_rate) / 1000.0).round() as i64;
    let mut emit = |addr: DeviceAddr, value: f32| {
        if !value.is_finite() {
            return;
        }
        let v = value.round().clamp(0.0, f32::from(addr.top())) as u16;
        let k = sent.seen.iter().position(|s| s.0 == addr);
        match k {
            Some(k) => {
                let Some(s) = sent.seen.get_mut(k) else { return };
                if s.1 == v || pos - s.2 < gap {
                    return;
                }
                *s = (addr, v, pos);
            }
            None if sent.seen.len() < ADDRESSES => sent.seen.push((addr, v, pos)),
            None => return,
        }
        let mut msgs = [[0u8; 3]; 4];
        let n = addr.encode(v, &mut msgs);
        for m in msgs.iter().take(n) {
            out.push_msg(0, *m);
        }
    };
    let mut modded = [None::<DeviceAddr>; 16];
    let mut n_mod = 0;
    for (id, v) in mods {
        if let Some(addr) = DeviceAddr::parse(id) {
            emit(addr, v);
            if let Some(m) = modded.get_mut(n_mod) {
                *m = Some(addr);
                n_mod += 1;
            }
        }
    }
    if !t.mixer.automation_mode.reads() {
        return;
    }
    for lane in &t.automation {
        let AutoParam::Plugin { slot: INSTRUMENT_LANE_SLOT, param } = &lane.param else { continue };
        if lane.points.is_empty() {
            continue;
        }
        let Some(addr) = DeviceAddr::parse(param) else { continue };
        if modded.iter().take(n_mod).any(|m| *m == Some(addr)) {
            continue;
        }
        emit(addr, lane.value_at(pos, 0.0));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn addresses_read_and_write_their_ids_and_encode_in_the_order_devices_expect() {
        for id in ["cc:74", "cc:9:41", "nrpn:3:95", "nrpn14:3:96"] {
            assert_eq!(DeviceAddr::parse(id).unwrap().id(), id);
        }
        for bad in ["cc", "cc:128", "cc:1:2:3", "nrpn:3", "rpn:1:2", "cutoff", "cc:x"] {
            assert_eq!(DeviceAddr::parse(bad), None, "{bad}");
        }
        let mut m = [[0u8; 3]; 4];
        assert_eq!((DeviceAddr::Cc7(74).encode(200, &mut m), m[0]), (1, [0xB0, 74, 127]));
        assert_eq!(DeviceAddr::Cc14(9, 41).encode(8192 + 5, &mut m), 2);
        assert_eq!(&m[..2], &[[0xB0, 9, 64], [0xB0, 41, 5]]);
        assert_eq!(DeviceAddr::Nrpn7(3, 95).encode(2, &mut m), 3);
        assert_eq!(&m[..3], &[[0xB0, 99, 3], [0xB0, 98, 95], [0xB0, 6, 2]]);
        assert_eq!(DeviceAddr::Nrpn14(3, 96).encode(16383, &mut m), 4);
        assert_eq!(m, [[0xB0, 99, 3], [0xB0, 98, 96], [0xB0, 6, 127], [0xB0, 38, 127]]);
    }
}
