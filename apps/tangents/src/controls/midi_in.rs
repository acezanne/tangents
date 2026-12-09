//! MIDI input for controller sources: a connection to every input port the settings leave on,
//! followed as devices come and go ([`MidiIn::sync`], from the controls thread). Each port's
//! callback (on a thread of the system's MIDI service) turns channel messages into controller
//! values in the [`Hub`]. tangents does not play these notes; they are values only.

use super::{Control, Hub, MidiWhat};
use std::sync::Arc;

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

/// The input ports there are now (their names), or why there are none.
pub fn ports() -> Result<Vec<String>, String> {
    imp::ports()
}

/// The connections to the input ports.
#[derive(Default)]
pub struct MidiIn {
    conns: Vec<imp::Conn>,
    pub error: Option<String>,
}

impl MidiIn {
    /// Connects to every port there is and not in `disabled`, drops the rest.
    pub fn sync(&mut self, hub: &Arc<Hub>, disabled: &[String]) {
        let names = match ports() {
            Ok(n) => {
                self.error = None;
                n
            }
            Err(e) => {
                self.error = Some(e);
                Vec::new()
            }
        };
        let want: Vec<&String> = names.iter().filter(|n| !disabled.contains(n)).collect();
        self.conns.retain(|c| want.iter().any(|n| **n == c.name));
        for n in want {
            if self.conns.iter().any(|c| &c.name == n) {
                continue;
            }
            match imp::connect(n, Arc::clone(hub)) {
                Ok(c) => self.conns.push(c),
                Err(e) => self.error = Some(e),
            }
        }
    }

    /// The ports connected now.
    pub fn connected(&self) -> Vec<String> {
        self.conns.iter().map(|c| c.name.clone()).collect()
    }
}

#[cfg(any(target_os = "linux", target_os = "macos", target_os = "windows"))]
mod imp {
    use super::{Hub, Notes, parse};
    use std::sync::Arc;

    pub struct Conn {
        pub name: String,
        _conn: midir::MidiInputConnection<Notes>,
    }

    pub fn ports() -> Result<Vec<String>, String> {
        let input = midir::MidiInput::new("tangents controls").map_err(|e| e.to_string())?;
        Ok(input.ports().iter().filter_map(|p| input.port_name(p).ok()).collect())
    }

    pub fn connect(name: &str, hub: Arc<Hub>) -> Result<Conn, String> {
        let input = midir::MidiInput::new("tangents controls").map_err(|e| e.to_string())?;
        let port = input.ports().into_iter().find(|p| input.port_name(p).ok().as_deref() == Some(name)).ok_or_else(|| format!("{name}: gone"))?;
        let port_name = name.to_string();
        let conn = input
            .connect(&port, "tangents controls in", move |_, bytes, notes| parse(&port_name, bytes, notes, |c, v| hub.set(c, v)), Notes::default())
            .map_err(|e| format!("{name}: {e}"))?;
        Ok(Conn { name: name.to_string(), _conn: conn })
    }
}

#[cfg(not(any(target_os = "linux", target_os = "macos", target_os = "windows")))]
mod imp {
    use super::Hub;
    use std::sync::Arc;

    pub struct Conn {
        pub name: String,
    }

    pub fn ports() -> Result<Vec<String>, String> {
        Ok(Vec::new())
    }

    pub fn connect(name: &str, _hub: Arc<Hub>) -> Result<Conn, String> {
        Err(format!("{name}: no MIDI input on this system"))
    }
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
