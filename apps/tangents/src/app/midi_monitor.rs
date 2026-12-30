//! The settings' midi monitor: the last notes the MIDI devices sent, as they came in, beside
//! what each came out as. A wrong pitch is then either in what arrived (the keyboard, its cable
//! or hub, the system) or in what tangents made of it: the track's snap moves live keys to the
//! scale or the chord (see `chords::Tangents::live_snap`), as do a drum track's pads.
//!
//! [`tap`] hears the devices' connections, on their threads, before anything of the app's has
//! touched the bytes. The list is short and kept for the run only; "copy" puts it on the
//! clipboard as text.

use super::controllers::ControlsMsg;
use super::settings_panel as sp;
use super::{Message, Tangents};
use crate::model::harmony::note_name;
use crate::ui::controls;
use crate::ui::theme::{self, Typeset as _};
use iced::widget::{Column, row, text};
use iced::{Alignment, Element, Length};
use soundcraft_mix::{LiveTargets, MidiPorts, PitchMaps};
use std::collections::VecDeque;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Instant;

/// Notes (on and off) kept; the oldest go first.
const KEPT: usize = 1000;
/// Strikes shown in the settings.
const SHOWN: usize = 12;

/// What a key came out as.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Out {
    /// At this pitch.
    Pitch(u8),
    /// On no track (none hears the device now, or the key has no pad); the piano room plays
    /// apart from the tracks.
    Nowhere,
}

/// A note message as it arrived.
#[derive(Clone, Debug, PartialEq)]
pub struct Entry {
    pub at: Instant,
    pub port: String,
    /// 0..16.
    pub channel: u8,
    pub key: u8,
    /// 0: a release.
    pub velocity: u8,
    /// What a strike came out as (none: a release, which ends what its key struck).
    pub out: Option<Out>,
}

impl Entry {
    /// Whether the key sounded at another pitch than its own.
    fn moved(&self) -> bool {
        matches!(self.out, Some(Out::Pitch(p)) if p != self.key)
    }

    fn words(&self) -> String {
        let key = note_name(self.key, false);
        match self.out {
            None => format!("{key} off"),
            Some(Out::Nowhere) => format!("{key} · not played on a track"),
            Some(Out::Pitch(p)) if p != self.key => format!("{key} → {}", note_name(p, false)),
            Some(Out::Pitch(_)) => key,
        }
    }
}

#[derive(Default)]
pub struct Monitor {
    entries: Mutex<VecDeque<Entry>>,
}

impl Monitor {
    fn push(&self, e: Entry) {
        let mut q = self.entries.lock().unwrap_or_else(PoisonError::into_inner);
        if q.len() >= KEPT {
            q.pop_front();
        }
        q.push_back(e);
    }

    pub fn clear(&self) {
        self.entries.lock().unwrap_or_else(PoisonError::into_inner).clear();
    }

    /// The last `n` strikes, newest first.
    pub fn strikes(&self, n: usize) -> Vec<Entry> {
        self.entries.lock().unwrap_or_else(PoisonError::into_inner).iter().rev().filter(|e| e.out.is_some()).take(n).cloned().collect()
    }

    /// Everything kept as text, oldest first, timed from the first.
    pub fn report(&self) -> String {
        let q = self.entries.lock().unwrap_or_else(PoisonError::into_inner);
        let mut s = String::from("tangents midi monitor: seconds, input, channel, velocity, key received → pitch played\n");
        let Some(first) = q.front().map(|e| e.at) else { return s };
        for e in q.iter() {
            let t = e.at.saturating_duration_since(first).as_secs_f64();
            s.push_str(&format!("{t:9.3}  {}  ch {}  vel {:3}  {}\n", e.port, e.channel + 1, e.velocity, e.words()));
        }
        s
    }
}

/// What key `key` from the port named `name` on `channel` (0..16) comes out as.
fn sounded(targets: &LiveTargets, maps: &PitchMaps, name: Option<&str>, channel: u8, key: u8) -> Out {
    let app = name == Some(targets.port());
    let track = if app { targets.track(channel) } else { targets.devices().flatten().filter(|t| targets.device_reaches(name, *t) == Some(true)) };
    let Some(t) = track else { return Out::Nowhere };
    match targets.pad(key).filter(|_| !app) {
        Some(None) => Out::Nowhere,
        Some(Some((pad, _))) => Out::Pitch(pad),
        None => Out::Pitch(maps.live_map(t).map_or(key, |m| m[usize::from(key)])),
    }
}

/// The pitch a key is heard at, for the events lane; a drum track's pads stay the keys struck
/// (the lane knows the kit by them).
pub fn sounds(ports: Arc<MidiPorts>, targets: Arc<LiveTargets>, maps: Arc<PitchMaps>) -> super::live_keys::Sounds {
    Box::new(move |port, channel, key| {
        let name = ports.name(port);
        if name != Some(targets.port()) && targets.pad(key).is_some() {
            return key;
        }
        match sounded(&targets, &maps, name, channel, key) {
            Out::Pitch(p) => p,
            Out::Nowhere => key,
        }
    })
}

/// What the devices' connections tell the monitor. `maps` and `targets` are what the audio
/// thread plays live input by; both are read without a lock.
pub fn tap(monitor: Arc<Monitor>, ports: Arc<MidiPorts>, targets: Arc<LiveTargets>, maps: Arc<PitchMaps>) -> impl Fn(u8, &[u8]) + Send + Sync {
    move |port, bytes| {
        let &[status, key, velocity, ..] = bytes else { return };
        let kind = status & 0xF0;
        if kind != 0x80 && kind != 0x90 {
            return;
        }
        let (key, velocity) = (key & 0x7F, if kind == 0x90 { velocity & 0x7F } else { 0 });
        let name = ports.name(port);
        let out = (velocity > 0).then(|| sounded(&targets, &maps, name, status & 0x0F, key));
        monitor.push(Entry { at: Instant::now(), port: name.unwrap_or("?").to_string(), channel: status & 0x0F, key, velocity, out });
    }
}

impl Tangents {
    /// The settings' monitor: the last strikes, newest first.
    pub(super) fn midi_monitor_section(&self) -> Element<'_, Message> {
        let strikes = self.ctl.monitor.strikes(SHOWN);
        let mut col = Column::new().spacing(sp::ROW_GAP);
        if strikes.is_empty() {
            return col.push(sp::note("play a connected midi device: each key received is listed here, with the pitch it plays.")).into();
        }
        for e in &strikes {
            let ink = if e.moved() { theme::text() } else { theme::text_dim() };
            col = col.push(sp::inset(
                row![
                    text(e.words()).type_size(sp::BODY).color(ink).width(Length::Fill),
                    text(format!("velocity {}", e.velocity)).type_size(sp::SMALL).color(theme::text_faint()),
                    text(e.port.to_lowercase()).type_size(sp::SMALL).color(theme::text_faint()).wrapping(text::Wrapping::None),
                ]
                .spacing(10)
                .align_y(Alignment::Center),
            ));
        }
        if strikes.iter().any(Entry::moved) {
            col = col.push(sp::note("key received → pitch played: moved by the track's snap or a drum track's pads."));
        }
        let buttons = row![
            controls::action_sm("copy", Some(Message::Controls(ControlsMsg::CopyMonitor)), sp::SMALL),
            controls::action_sm("clear", Some(Message::Controls(ControlsMsg::ClearMonitor)), sp::SMALL),
        ]
        .spacing(8);
        col.push(sp::inset(buttons)).into()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::chords::ChordMsg;
    use crate::app::roll::tests_support::app;
    use crate::model::chords::Kind;

    #[test]
    fn a_run_plays_as_struck_under_a_chord_and_the_monitor_shows_what_snap_moves() {
        let mut a = app();
        let _ = a.update(Message::AddRollTrack);
        let _ = a.update(Message::SetRoot(9));
        let _ = a.update(Message::SetMode("minor".into()));
        a.audition.stand_in_devices(&["keys"]);
        a.route_live_input();
        let port = a.audition.feed().ports().assign("keys");
        let open = std::sync::atomic::AtomicBool::new(true);
        let play = |a: &Tangents, keys: &[u8]| {
            a.ctl.monitor.clear();
            for k in keys {
                a.audition.feed().receive_while_open(&open, port, &[0x90, *k, 100]);
                a.audition.feed().receive_while_open(&open, port, &[0x80, *k, 0]);
            }
            let mut s = a.ctl.monitor.strikes(KEPT);
            s.reverse();
            s.iter().map(|e| (e.key, e.out)).collect::<Vec<_>>()
        };
        let run = [57u8, 59, 60, 61, 62, 64, 65, 67];
        let as_struck = || run.iter().map(|k| (*k, Some(Out::Pitch(*k)))).collect::<Vec<_>>();
        assert_eq!(play(&a, &run), as_struck());
        // A chord on, the track following it: its written notes move, the keys do not.
        let t = a.studio.synth;
        let _ = a.update(Message::Chords(ChordMsg::Pick(Some((4, Kind::Triad)))));
        assert_ne!(a.chords.maps.map(t, 60, false, None), 60);
        assert_eq!(play(&a, &run), as_struck());
        // Snapping, c# comes out as c; the monitor has both, on and off.
        let _ = a.update(Message::OnRoll(t.0, crate::app::roll_tracks::RollMsg::Snap));
        assert_eq!(play(&a, &[60, 61]), [(60, Some(Out::Pitch(60))), (61, Some(Out::Pitch(60)))]);
        // To the chord (e g b): neighbours come out alike, by choice.
        let _ = a.update(Message::OnRoll(t.0, crate::app::roll_tracks::RollMsg::SnapTo(true)));
        assert_eq!(play(&a, &[64, 65]), [(64, Some(Out::Pitch(64))), (65, Some(Out::Pitch(64)))]);
        let _ = a.update(Message::Chords(ChordMsg::Pick(None)));
        assert_eq!(play(&a, &run), as_struck(), "no chord on");
        let _ = a.update(Message::OnRoll(t.0, crate::app::roll_tracks::RollMsg::SnapTo(false)));
        play(&a, &[61]);
        let report = a.ctl.monitor.report();
        assert!(report.contains("c#4 → c4") && report.contains("c#4 off"), "{report}");
        // A track that takes no device plays nothing of it.
        let _ = a.update(Message::OnRoll(t.0, crate::app::roll_tracks::RollMsg::Input(Some(String::new()))));
        a.route_live_input();
        assert_eq!(play(&a, &[60]), [(60, Some(Out::Nowhere))]);
    }
}
