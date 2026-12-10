//! MIDI input for controller sources. The devices are opened once, by the engine's inputs
//! (`app::audition`, the ports the settings leave on, followed as devices come and go); a tap
//! on those connections ([`tap`], on a thread of the system's MIDI service) turns channel
//! messages into controller values in the [`Hub`]. Here they are values only; the instruments
//! play the notes through the engine.

use super::{Control, Hub, MidiWhat};
use std::sync::{Arc, Mutex, PoisonError};

/// What a port's callback remembers: the notes held on each channel (for the velocity's 0).
#[derive(Default)]
pub struct Notes {
    held: [u32; 16],
}

/// Channel message `bytes` from `port` as controller values (each 0..1).
pub fn parse(port: &str, bytes: &[u8], notes: &mut Notes, mut out: impl FnMut(Control, f32)) {
    let Some(&status) = bytes.first() else { return };
    if !(0x80..0xf0).contains(&status) {
        return;
    }
    let ch = status & 0x0f;
    let d1 = bytes.get(1).copied().unwrap_or(0) & 0x7f;
    let d2 = bytes.get(2).copied().unwrap_or(0) & 0x7f;
    let c = |what| Control::Midi { port: Some(port.to_string()), channel: Some(ch), what };
    let held = &mut notes.held[usize::from(ch)];
    match status & 0xf0 {
        0x90 if d2 > 0 => {
            *held += 1;
            out(c(MidiWhat::NoteNumber), f32::from(d1) / 127.0);
            out(c(MidiWhat::NoteVelocity), f32::from(d2) / 127.0);
        }
        0x80 | 0x90 => {
            *held = held.saturating_sub(1);
            if *held == 0 {
                out(c(MidiWhat::NoteVelocity), 0.0);
            }
        }
        0xa0 => out(c(MidiWhat::Pressure), f32::from(d2) / 127.0),
        0xb0 => out(c(MidiWhat::Cc { n: d1 }), f32::from(d2) / 127.0),
        0xd0 => out(c(MidiWhat::Pressure), f32::from(d1) / 127.0),
        0xe0 => out(c(MidiWhat::PitchBend), f32::from(u16::from(d2) << 7 | u16::from(d1)) / 16383.0),
        _ => {}
    }
}

/// The controllers' share of the MIDI devices: a tap on the connections the engine opened
/// (`soundcraft_playback::midi::MidiFeed::set_tap`), so each device is opened once. It runs on
/// the device's thread; `ports` names the port indices.
pub fn tap(hub: Arc<Hub>, ports: Arc<soundcraft_mix::MidiPorts>) -> soundcraft_playback::midi::MidiTap {
    let notes: Mutex<Vec<Notes>> = Mutex::new((0..soundcraft_mix::MAX_MIDI_PORTS).map(|_| Notes::default()).collect());
    Arc::new(move |port: u8, bytes: &[u8]| {
        let Some(name) = ports.name(port) else { return };
        let mut held = notes.lock().unwrap_or_else(PoisonError::into_inner);
        let Some(n) = held.get_mut(usize::from(port)) else { return };
        parse(name, bytes, n, |c, v| hub.set(c, v));
    })
}

#[cfg(test)]
mod tests {
    use super::{Notes, parse};
    use crate::controls::{Control, MidiWhat};

    #[test]
    fn channel_messages_become_values() {
        let mut got = Vec::new();
        let mut notes = Notes::default();
        for m in [&[0xb1, 74, 127][..], &[0xe0, 0x00, 0x40], &[0xd0, 64], &[0x92, 60, 100], &[0x92, 64, 50], &[0x82, 60, 0], &[0x92, 64, 0], &[0xf8]]
        {
            parse("keys", m, &mut notes, |c, v| got.push((c, v)));
        }
        let m = |ch: u8, what| Control::Midi { port: Some("keys".into()), channel: Some(ch), what };
        assert_eq!(got[0], (m(1, MidiWhat::Cc { n: 74 }), 1.0));
        assert!((got[1].1 - 8192.0 / 16383.0).abs() < 1e-6 && got[1].0 == m(0, MidiWhat::PitchBend), "the centre");
        assert_eq!(got[2].0, m(0, MidiWhat::Pressure));
        assert_eq!(got[3], (m(2, MidiWhat::NoteNumber), 60.0 / 127.0));
        assert_eq!(got[4], (m(2, MidiWhat::NoteVelocity), 100.0 / 127.0));
        // The velocity falls to 0 only when the last note is let go (a note-on at 0 is a release).
        assert_eq!(got.len(), 8, "{got:?}");
        assert_eq!(got[7], (m(2, MidiWhat::NoteVelocity), 0.0));
    }
}
