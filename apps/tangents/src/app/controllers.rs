//! Controllers in the app (see `controls` for the sources, the hub and the controls thread):
//! the matrix rows on a controller become live cells, served by the controls thread; "learn";
//! the settings' MIDI inputs and gamepads.
//!
//! **Cells.** Each matrix row on a controller has its own cell (`soundcraft_mix::live_cell`),
//! kept for the row's life (by its id), so a table rebuilt after an edit reads the cell the
//! thread already writes. The table carries the cells to the player like any table (and hands
//! over with it when the audio device reopens); bounces and exports hold them where they are.
//!
//! **The thread** runs while the app does (started with the app on a real project store,
//! stopped when the main window closes); without a store (tests, screenshots) no device is
//! read and the rows are served by hand at each change.

use crate::ui::theme::Typeset as _;
use super::settings_panel as sp;
use super::{Message, Tangents};
use crate::controls::thread::{Controls, Settings, Status};
use crate::controls::{Control, Feed, Learn};
use crate::model::matrix::Source;
use crate::ui::theme;
use iced::widget::{Column, row, slider, text};
use iced::{Alignment, Element, Length};
use std::collections::{HashMap, VecDeque};
use std::sync::Arc;
use std::sync::atomic::AtomicU32;

/// Values a row's live trace keeps (at the window's tick: a few seconds).
pub const HISTORY: usize = 150;

#[derive(Debug, Clone)]
pub enum ControlsMsg {
    /// A MIDI input port listened to or not (settings).
    MidiIn(String),
    /// The gamepads' dead zone (its slider: 0 … 0.3), and let go.
    DeadZone(f32),
    DeadZoneDone,
    /// macOS: Apple's GameController for the gamepads, or gilrs only.
    ApplePads,
    /// A gamepad's general controls (d-pad, face buttons) on or off, by its name.
    PadKeys(String),
    /// The midi monitor's notes to the clipboard (see `midi_monitor`; done in `update`).
    CopyMonitor,
    /// The midi monitor emptied.
    ClearMonitor,
}

pub struct CtlState {
    pub controls: Controls,
    /// Each controller row's cell, by row id.
    pub cells: HashMap<u64, Arc<AtomicU32>>,
    /// Each controller row's recent values (oldest first), while the matrix window is open.
    pub history: HashMap<u64, VecDeque<f32>>,
    /// Controllers learnt in this session (the picker lists them).
    pub learned: Vec<Control>,
    /// What the controls thread found, as last read.
    pub status: Status,
    /// The last notes the MIDI devices sent, and what they came out as.
    pub monitor: Arc<super::midi_monitor::Monitor>,
}

impl CtlState {
    /// On a real project store: the thread, on the devices; else served by hand.
    pub fn new(prefs: Option<&crate::model::project::Prefs>) -> CtlState {
        // Tests never read devices, even on a store.
        let controls = match prefs {
            Some(p) if !crate::isolation::offline() => Controls::start(settings_of(p)),
            Some(p) => Controls::manual(settings_of(p)),
            None => Controls::manual(Settings::default()),
        };
        CtlState { controls, cells: HashMap::new(), history: HashMap::new(), learned: Vec::new(), status: Status::default(), monitor: Arc::default() }
    }
}

fn settings_of(p: &crate::model::project::Prefs) -> Settings {
    Settings {
        midi_off: p.midi_inputs_off.clone(),
        dead_zone: p.dead_zone.unwrap_or(crate::controls::DEAD_ZONE),
        apple_pads: !p.game_controller_off,
        pad_keys_off: p.gamepad_keys_off.clone(),
    }
}

impl Tangents {
    /// A controller row's value now (its cell: after the slew, or the rate).
    pub fn live_value(&self, row: u64) -> Option<f32> {
        self.ctl.cells.get(&row).map(|c| soundcraft_mix::live_value(c))
    }

    /// Every controller row gets its cell (new ones start where their controller is); the
    /// thread is told which rows to serve; the panel's values go to the hub. Before the table
    /// is built (see `apply_matrix`).
    pub(super) fn serve_controls(&mut self) {
        let rows: Vec<(u64, Control, bool, crate::model::matrix::Standard)> =
            self.projects.meta.matrix.rows.iter().filter_map(|r| r.source.control().map(|c| (r.id, c.clone(), r.enabled, r.standard()))).collect();
        let devices = self.device_row_ids();
        self.ctl.cells.retain(|id, _| rows.iter().any(|r| r.0 == *id) || devices.contains(id));
        self.ctl.history.retain(|id, _| rows.iter().any(|r| r.0 == *id));
        // The panel's values (kept in the project) are where its controls are.
        for c in &self.projects.meta.matrix.perf {
            let v = self.projects.meta.perf.value(c.id);
            self.ctl.controls.hub.set(Control::Panel { id: c.id, axis: 0 }, v[0]);
            self.ctl.controls.hub.set(Control::Panel { id: c.id, axis: 1 }, v[1]);
        }
        let mut feeds = Vec::new();
        // A row's physics runs in beats: the tempo now (see `soundcraft_mix::physics`).
        let bps = (self.studio.bpm() / 60.0) as f32;
        for (id, control, enabled, st) in rows {
            let start = if st.tangent { 0.5 } else { self.ctl.controls.hub.latest(&control).unwrap_or_else(|| control.rest()) };
            let cell = Arc::clone(self.ctl.cells.entry(id).or_insert_with(|| soundcraft_mix::live_cell(start)));
            // (A contraption's sensor is not the thread's to serve: the engine keeps its cell,
            // see `sensors`.)
            if enabled && !matches!(control, Control::Sensor { .. }) {
                let physics = self.projects.meta.matrix.rows.iter().find(|r| r.id == id).and_then(|r| r.physics()).map(|p| (p.physics(), bps));
                feeds.push(Feed { row: id, control, slew: st.slew, rate: st.tangent, cell, offset: 0.0, lift: None, physics });
            }
        }
        // A device panel's gamepad layout (see `pad_map`).
        feeds.extend(self.device_feeds());
        self.ctl.controls.set_feeds(feeds);
        self.ctl.controls.step(0.0, None);
    }

    /// A panel control set (by the UI): the hub has it at once, the rows a tick later (or now,
    /// served by hand).
    pub(super) fn set_panel_value(&mut self, id: u64, v: [f32; 2]) {
        self.ctl.controls.hub.set(Control::Panel { id, axis: 0 }, v[0]);
        self.ctl.controls.hub.set(Control::Panel { id, axis: 1 }, v[1]);
        self.ctl.controls.step(0.0, None);
    }

    /// At every tick: what was learnt goes to the picker; the live traces move on; the status
    /// is read again.
    pub(super) fn controls_tick(&mut self) {
        if let Some(c) = self.ctl.controls.hub.take_learned() {
            if !self.ctl.learned.contains(&c) {
                self.ctl.learned.push(c.clone());
            }
            if let Some(pk) = self.mx.picker.as_mut() {
                let pick = super::matrix_window::SourcePick::Is(Source::Control { control: c });
                if !pk.sources.contains(&pick) && pk.sources.len() < crate::model::matrix::MAX_ROWS {
                    pk.sources.push(pick);
                }
            }
        }
        if self.matrix_open() {
            for id in self.ctl.cells.keys().copied().collect::<Vec<_>>() {
                let Some(v) = self.live_value(id) else { continue };
                let h = self.ctl.history.entry(id).or_default();
                h.push_back(v);
                while h.len() > HISTORY {
                    h.pop_front();
                }
            }
        } else {
            self.ctl.history.clear();
        }
        if self.matrix_open() || self.view.popup == Some(crate::state::Popup::Settings) {
            self.ctl.status = self.ctl.controls.status();
            // The MIDI devices are the engine's inputs' (see `audition`).
            self.ctl.status.midi_ports = self.audition.all_devices();
            self.ctl.status.midi_connected = self.audition.devices();
            self.ctl.status.midi_error = self.audition.error();
        }
    }

    /// Whether the controllers want quick ticks: learning, or live rows in the matrix window.
    pub(super) fn controls_busy(&self) -> bool {
        self.ctl.controls.hub.learning().is_some() || (self.matrix_open() && !self.ctl.cells.is_empty())
    }

    /// Arms learning for `what`, or disarms it if it listens for that already.
    pub(super) fn toggle_learn(&mut self, what: Learn) {
        let hub = &self.ctl.controls.hub;
        hub.learn(if hub.learning() == Some(what) { None } else { Some(what) });
    }

    pub(super) fn controls_msg(&mut self, m: ControlsMsg) {
        let mut s = self.ctl.controls.settings();
        match m {
            ControlsMsg::MidiIn(p) => {
                let on = s.midi_off.contains(&p);
                if let Some(i) = s.midi_off.iter().position(|x| *x == p) {
                    s.midi_off.remove(i);
                } else {
                    s.midi_off.push(p.clone());
                }
                // One list for the instruments and the controllers.
                self.audition.set_enabled(&p, on);
                self.route_live_input();
                self.ctl.controls.set_settings(s);
                self.keep_controls_prefs();
            }
            ControlsMsg::DeadZone(v) => {
                s.dead_zone = v.clamp(0.0, 0.3);
                self.ctl.controls.set_settings(s);
            }
            ControlsMsg::DeadZoneDone => self.keep_controls_prefs(),
            ControlsMsg::ApplePads => {
                s.apple_pads = !s.apple_pads;
                self.ctl.controls.set_settings(s);
                self.keep_controls_prefs();
            }
            ControlsMsg::PadKeys(name) => {
                let name = crate::controls::pads::canonical(&name);
                if let Some(i) = s.pad_keys_off.iter().position(|x| *x == name) {
                    s.pad_keys_off.remove(i);
                } else {
                    s.pad_keys_off.push(name);
                }
                self.ctl.controls.set_settings(s);
                self.keep_controls_prefs();
            }
            ControlsMsg::CopyMonitor => {}
            ControlsMsg::ClearMonitor => self.ctl.monitor.clear(),
        }
    }

    fn keep_controls_prefs(&mut self) {
        let s = self.ctl.controls.settings();
        if let Some(store) = &self.projects.store {
            let mut prefs = store.prefs();
            prefs.midi_inputs_off = s.midi_off;
            prefs.dead_zone = (s.dead_zone != crate::controls::DEAD_ZONE).then_some(s.dead_zone);
            prefs.game_controller_off = !s.apple_pads;
            prefs.gamepad_keys_off = s.pad_keys_off;
            let r = store.write_prefs(&prefs);
            self.report(r);
        }
    }

    /// The settings' MIDI inputs: every port there is, each listened to or not.
    pub(super) fn midi_inputs_section(&self) -> Element<'_, Message> {
        let st = &self.ctl.status;
        let off = self.ctl.controls.settings().midi_off;
        let mut col = Column::new().spacing(sp::ROW_GAP);
        let mut listed = st.midi_ports.clone();
        for p in &off {
            if !listed.contains(p) {
                listed.push(p.clone());
            }
        }
        for p in listed {
            let there = st.midi_ports.contains(&p);
            let on = !off.contains(&p);
            let words = if there { p.to_lowercase() } else { format!("{} · not connected", p.to_lowercase()) };
            col = col.push(sp::toggle_line(words, on, Message::Controls(ControlsMsg::MidiIn(p))));
        }
        if let Some(e) = &st.midi_error {
            col = col.push(sp::note(e.to_lowercase()));
        } else if st.midi_ports.is_empty() {
            col = col.push(sp::note(if self.ctl.controls.running() { "no midi inputs found" } else { "midi inputs are not read in this mode" }));
        }
        col.push(sp::note("inputs the instruments and the matrix's controllers listen to.")).into()
    }

    /// The settings' gamepads: the ones connected (each with its general controls one step in),
    /// the sticks' dead zone, and (macOS) the system's game controller support.
    pub(super) fn gamepads_section(&self) -> Element<'_, Message> {
        let st = &self.ctl.status;
        let mut col = Column::new().spacing(sp::ROW_GAP);
        let off = self.ctl.controls.settings().pad_keys_off;
        for p in self.pad_map.shown.iter().chain(&st.pads) {
            let what = format!("{} sticks · {} triggers · {} buttons", p.sticks.len() / 2, p.triggers.len(), p.buttons.len());
            col = col.push(sp::inset(
                row![
                    text(p.name.to_lowercase()).type_size(sp::BODY).color(theme::text()),
                    text(what).type_size(sp::SMALL).color(theme::text_faint())
                ]
                .spacing(10)
                .align_y(Alignment::Center),
            ));
            // Its general controls (see `pad_keys`), on unless switched off.
            let on = !off.contains(&crate::controls::pads::canonical(&p.name));
            let words = "d-pad: channels · ✕ mute · △ solo · □ play · ○ record".to_string();
            col = col.push(sp::sub_toggle_line(words, on, Message::Controls(ControlsMsg::PadKeys(p.name.clone()))));
        }
        if let Some(e) = &st.pad_error {
            col = col.push(sp::note(e.to_lowercase()));
        } else if st.pads.is_empty() && self.pad_map.shown.is_none() {
            col = col.push(sp::note(if self.ctl.controls.running() { "no gamepad connected" } else { "gamepads are not read in this mode" }));
        }
        let dz = self.ctl.controls.settings().dead_zone;
        let s = slider(0.0..=0.3, dz, |v| Message::Controls(ControlsMsg::DeadZone(v)))
            .step(0.005_f32)
            .on_release(Message::Controls(ControlsMsg::DeadZoneDone))
            .width(Length::Fill)
            .style(theme::thin_slider);
        let col = col.push(sp::setting_valued("dead zone", s, format!("{:.0} %", dz * 100.0)));
        if cfg!(target_os = "macos") {
            let on = self.ctl.controls.settings().apple_pads;
            col.push(sp::toggle_line("apple game controller support", on, Message::Controls(ControlsMsg::ApplePads)))
                .push(sp::note("off: gamepads are read over usb and bluetooth directly (gilrs) — for a pad apple's support misreads."))
                .into()
        } else {
            col.into()
        }
    }
}

