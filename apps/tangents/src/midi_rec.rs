//! Recording MIDI into a piano roll instrument, the arithmetic: which of the played events a
//! track takes and the sustain pedal turned into note lengths (where a take sits and what it
//! keeps is `model::rec_take`). The app's side (the helper, the record pass, the undo step) is
//! `app::roll_record`; the engine reads the events into notes (`midi_take_notes`).
//!
//! Positions here are the timeline's samples (the record pass stamps the events so) and ticks.

use soundcraft_engine::io::MidiTakeEvent;
use soundcraft_playback::midi::RecordedMidi;
use std::collections::HashMap;

/// The events of a pass that track takes: from the devices `device_ok` lets through (all but
/// the app's own port), and from the app's port (`app`: the computer keyboard) on the track's
/// own channel `app_channel` (0..16) only, which is where its keys play. Notes and the sustain
/// pedal are kept, nothing else; the marks of lost input and of the loop going round stay.
pub fn pick(events: &[RecordedMidi], app: u8, app_channel: u8, device_ok: impl Fn(u8) -> bool) -> Vec<MidiTakeEvent> {
    events
        .iter()
        .filter_map(|e| {
            let status = if e.is_lost() {
                MidiTakeEvent::LOST
            } else if e.is_wrap() {
                MidiTakeEvent::WRAP
            } else {
                let from = if e.port == app { e.status & 0x0F == app_channel } else { device_ok(e.port) };
                let kind = e.status & 0xF0;
                let wanted = matches!(kind, 0x80 | 0x90) || (kind == 0xB0 && e.data1 == 64);
                if !from || !wanted {
                    return None;
                }
                e.status
            };
            Some(MidiTakeEvent { at: e.at, device: e.port, status, data1: e.data1, data2: e.data2 })
        })
        .collect()
}

/// The sustain pedal as note lengths: a key let go while its pedal (its device's, on its
/// channel) is down sounds on until the pedal comes up, or until the same key is struck again.
/// The pedal itself is not kept (the take holds notes only). Lost input ends what that device
/// held, pedal and all.
pub fn sustained(events: &[MidiTakeEvent]) -> Vec<MidiTakeEvent> {
    // By (device, channel): the pedal is down, and the keys it holds.
    let mut pedal: HashMap<(u8, u8), (bool, Vec<u8>)> = HashMap::new();
    let mut out = Vec::with_capacity(events.len());
    let off = |e: &MidiTakeEvent, pitch: u8| MidiTakeEvent { at: e.at, device: e.device, status: 0x80 | (e.status & 0x0F), data1: pitch, data2: 64 };
    for e in events {
        if e.status == MidiTakeEvent::WRAP {
            out.push(*e);
            continue;
        }
        if e.status == MidiTakeEvent::LOST {
            pedal.retain(|(d, _), _| e.device != u8::MAX && *d != e.device);
            out.push(*e);
            continue;
        }
        let key = (e.device, e.status & 0x0F);
        let (kind, d1, d2) = (e.status & 0xF0, e.data1 & 0x7F, e.data2 & 0x7F);
        let p = pedal.entry(key).or_default();
        match kind {
            0xB0 if d1 == 64 => {
                p.0 = d2 >= 64;
                if !p.0 {
                    for pitch in std::mem::take(&mut p.1) {
                        out.push(off(e, pitch));
                    }
                }
            }
            0x90 if d2 > 0 => {
                // Struck again while the pedal holds it: the held note ends here.
                if let Some(i) = p.1.iter().position(|x| *x == d1) {
                    p.1.swap_remove(i);
                    out.push(off(e, d1));
                }
                out.push(*e);
            }
            0x80 | 0x90 if p.0 => {
                if !p.1.contains(&d1) {
                    p.1.push(d1);
                }
            }
            _ => out.push(*e),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rec(at: i64, port: u8, status: u8, data1: u8, data2: u8) -> RecordedMidi {
        RecordedMidi { at, port, status, data1, data2 }
    }

    fn ev(at: i64, status: u8, data1: u8, data2: u8) -> MidiTakeEvent {
        MidiTakeEvent { at, device: 0, status, data1, data2 }
    }

    #[test]
    fn a_track_takes_its_devices_and_its_own_channel_of_the_apps_port() {
        let all = [
            rec(0, 0, 0x90, 60, 100), // the device "keys"
            rec(1, 1, 0x90, 62, 100), // "pads", not chosen
            rec(2, 5, 0x92, 64, 100), // the app's port, this track's channel (2)
            rec(3, 5, 0x93, 65, 100), // the app's port, another track's
            rec(4, 0, 0xE0, 0, 64),   // a bend: not kept
            rec(5, 0, 0xB0, 64, 127), // the pedal: kept
            rec(6, u8::MAX, RecordedMidi::LOST, 0, 0),
            rec(7, u8::MAX, RecordedMidi::WRAP, 0, 0),
        ];
        let got = pick(&all, 5, 2, |p| p == 0);
        let at: Vec<i64> = got.iter().map(|e| e.at).collect();
        assert_eq!(at, [0, 2, 5, 6, 7]);
        assert_eq!((got[3].status, got[4].status), (MidiTakeEvent::LOST, MidiTakeEvent::WRAP));
    }

    #[test]
    fn the_pedal_holds_released_keys_until_it_comes_up_or_they_are_struck_again() {
        let played = [
            ev(0, 0x90, 60, 100),
            ev(10, 0xB0, 64, 127),
            ev(20, 0x80, 60, 0), // held by the pedal
            ev(30, 0x90, 64, 90),
            ev(40, 0x80, 64, 0),  // held
            ev(50, 0x90, 64, 80), // struck again: the held one ends here
            ev(60, 0x80, 64, 0),
            ev(70, 0xB0, 64, 0), // up: 60 and the second 64 end
            ev(80, 0x90, 67, 70),
            ev(90, 0x80, 67, 0), // no pedal: ends at once
        ];
        let got: Vec<(i64, u8, u8)> = sustained(&played).iter().map(|e| (e.at, e.status & 0xF0, e.data1)).collect();
        assert_eq!(
            got,
            [(0, 0x90, 60), (30, 0x90, 64), (50, 0x80, 64), (50, 0x90, 64), (70, 0x80, 60), (70, 0x80, 64), (80, 0x90, 67), (90, 0x80, 67)]
        );
        // Lost input lets go of the pedal: the release after it is not held.
        let lost = [
            ev(0, 0xB0, 64, 127),
            MidiTakeEvent { at: 5, device: u8::MAX, status: MidiTakeEvent::LOST, data1: 0, data2: 0 },
            ev(6, 0x90, 60, 9),
            ev(7, 0x80, 60, 0),
        ];
        assert_eq!(sustained(&lost).len(), 3);
    }
}
