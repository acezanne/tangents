//! A "midi out" track's device: its parameters by name (see `device_data`), set from the synth
//! pane and sent to the device, moved on the timeline by lanes and the matrix.
//!
//! - The device is chosen per track (a searchable chooser: makers and devices, the recent
//!   first, "none", the generic MIDI controllers, the user's own files) and kept in the track's
//!   MIDI setting by maker and name; one that is gone is said to be ("not found") and kept.
//! - Each parameter is a slider over its range, stepped with its words where the file names
//!   settings, 14-bit where its address is. Until it is moved it is unset (a hollow handle) and
//!   nothing is sent for it; moved, it is sent at once (de-duplicated, at most every
//!   [`GAP`] per parameter while dragging, the last value always) and kept as one undo step per
//!   drag. "send all" sends every set value; "on open" does at each opening of the project.
//! - Lanes and the matrix reach a parameter by its address (an instrument parameter of the id
//!   `soundcraft_mix::device_out` reads); the engine sends what they move with the notes. A
//!   bounce sends nothing (the panel says so).
//! - A drum track can send its rows on the device's own drum notes (its triggers file), matched
//!   by name.
//!
//! The device files are listed when the chooser first opens and a device read when it is
//! needed, each on a thread of its own; the panel shows "reading…" meanwhile.

use super::Tangents;
use crate::device_data::{self, Device, DeviceRef, Index, Param, Via};
use crate::model::settings::MidiSetting;
use crate::ui::device_bar::BarInput;
use soundcraft_dsp::{ParamInfo, Taper, Unit};
use soundcraft_engine::model::TrackId;
use soundcraft_mix::device_out::DeviceAddr;
use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

/// Least time between two sends of one parameter while it is dragged.
pub const GAP: Duration = Duration::from_millis(10);
/// Recent devices kept.
const RECENT: usize = 8;

/// The generic device's id.
pub fn generic_ref() -> DeviceRef {
    DeviceRef { manufacturer: "generic".into(), device: "midi 1.0".into(), user: false }
}

#[derive(Debug, Clone)]
pub enum DeviceMsg {
    /// The chooser's filter.
    Filter(String),
    /// Track `t` plays this device (None: none).
    Choose(u64, Option<DeviceRef>),
    /// The parameter list's filter.
    ParamFilter(String),
    /// A section opened or folded.
    Section(String),
    /// A parameter pinned to the front, or taken off.
    Pin(u64, String),
    /// A parameter's bar: pressed or dragged to a travel (sent, not kept yet), let go (kept); a
    /// right click is its automation menu (see `movement`).
    Bar(u64, String, BarInput),
    /// A parameter back to unset.
    Unset(u64, String),
    /// Every set value sent now; sent at every opening; NRPN null after each value; the drum
    /// rows on the device's notes.
    SendAll(u64),
    SendOnOpen(u64),
    NrpnNull(u64),
    DeviceNotes(u64),
    /// A parameter with a controller and an NRPN: which one.
    Via(u64, String, Option<Via>),
    /// The user's devices: a new file from the template, the folder shown, everything read again.
    NewDevice,
    ShowFolder,
    Reload,
    /// The device data's source, opened (midi.guide).
    Credit,
}

/// What is shown while a device is read.
type Pending<T> = Arc<Mutex<Option<T>>>;

/// Sends of hand-moved parameters: the same value is not sent twice, and a parameter sends at
/// most every [`GAP`]; what came in between goes when the gap is over (its latest value).
#[derive(Debug, Default)]
pub struct Outbox {
    last: HashMap<(u64, DeviceAddr), (u16, Instant)>,
    waiting: HashMap<(u64, DeviceAddr), u16>,
}

impl Outbox {
    /// `v` for `addr` of track `t` at `now`: whether to send it now (else it waits, or it is what
    /// was sent).
    pub fn offer(&mut self, t: u64, addr: DeviceAddr, v: u16, now: Instant) -> bool {
        match self.last.get(&(t, addr)) {
            Some((was, _)) if *was == v => {
                self.waiting.remove(&(t, addr));
                false
            }
            Some((_, at)) if now.duration_since(*at) < GAP => {
                self.waiting.insert((t, addr), v);
                false
            }
            _ => {
                self.waiting.remove(&(t, addr));
                self.last.insert((t, addr), (v, now));
                true
            }
        }
    }

    /// `v` as the last word (a drag let go): whether to send it now (not when it was what was
    /// sent last).
    pub fn settle(&mut self, t: u64, addr: DeviceAddr, v: u16, now: Instant) -> bool {
        self.waiting.remove(&(t, addr));
        if self.last.get(&(t, addr)).is_some_and(|(was, _)| *was == v) {
            return false;
        }
        self.last.insert((t, addr), (v, now));
        true
    }

    /// What waited and may go now.
    pub fn due(&mut self, now: Instant) -> Vec<(u64, DeviceAddr, u16)> {
        let ready: Vec<(u64, DeviceAddr)> =
            self.waiting.keys().copied().filter(|k| self.last.get(k).is_none_or(|(_, at)| now.duration_since(*at) >= GAP)).collect();
        ready
            .into_iter()
            .filter_map(|k| {
                let v = self.waiting.remove(&k)?;
                self.last.insert(k, (v, now));
                Some((k.0, k.1, v))
            })
            .collect()
    }

    /// Forgets what was sent (a send of everything follows; the device may have changed).
    pub fn forget(&mut self, t: u64) {
        self.last.retain(|k, _| k.0 != t);
        self.waiting.retain(|k, _| k.0 != t);
    }
}

#[derive(Default)]
pub struct DeviceUi {
    /// The device files found (None: not listed yet).
    pub index: Option<Arc<Index>>,
    pub(super) scan: Option<Pending<Index>>,
    /// Devices read, and being read.
    pub loaded: HashMap<DeviceRef, Arc<Device>>,
    loading: HashMap<DeviceRef, Pending<Device>>,
    pub filter: String,
    pub param_filter: String,
    /// Sections flipped from how they show at first (by name).
    pub open: HashSet<String>,
    /// The parameters under the hand (a bar's one, all of a control panel's control): track, key,
    /// value.
    pub dragging: Vec<(u64, String, u16)>,
    pub outbox: Outbox,
    /// The lane's descriptors of each device's parameters (made once per device: the lane and
    /// the matrix keep `&'static` descriptors).
    lane_infos: HashMap<DeviceRef, Vec<&'static ParamInfo>>,
    /// The recent devices, newest first (prefs).
    pub recent: Vec<DeviceRef>,
    /// Sent every set value at this project's opening (once per opening).
    opened_for: Option<String>,
}

/// `p`'s lane descriptor: its address as the id, its range in the device's numbers.
fn lane_info(p: &Param, via: Option<Via>) -> Option<ParamInfo> {
    let (addr, span) = p.chosen(via)?;
    let id: &'static str = Box::leak(addr.id().into_boxed_str());
    let name: &'static str = Box::leak(p.name.to_lowercase().into_boxed_str());
    let rest = span.default.unwrap_or(if p.orientation == device_data::Orientation::Centered { (span.min + span.max).div_ceil(2) } else { span.min });
    Some(ParamInfo {
        id,
        name,
        min: f32::from(span.min),
        max: f32::from(span.max),
        default: f32::from(rest),
        unit: Unit::None,
        taper: Taper::Linear,
        choices: &[],
    })
}

/// Our drum rows' words, to find each on a device's drum sounds.
const ROW_WORDS: [&[&str]; 14] = [
    &["kick", "bd", "bass drum"],
    &["snare", "sd"],
    &["rim", "rs", "side stick", "rimshot"],
    &["clap", "cp", "handclap"],
    &["low tom", "lt", "tom 1", "floor tom"],
    &["mid tom", "mt", "tom 2"],
    &["high tom", "hi tom", "ht", "tom 3"],
    &["closed hat", "closed hi", "hh", "ch", "closed hihat", "hihat", "hi-hat", "hat"],
    &["open hat", "open hi", "oh", "open hihat"],
    &["ride", "rd"],
    &["crash", "cy", "cymbal"],
    &["tambourine", "tamb", "tb"],
    &["shaker", "maracas", "sh"],
    &["cowbell", "cb"],
];

/// Whether `name` holds `word` as whole words.
fn has_words(name: &str, word: &str) -> bool {
    let name = format!(" {} ", name.to_lowercase().replace(['-', '_', '(', ')', '/', '.'], " "));
    name.contains(&format!(" {} ", word.replace('-', " ")))
}

/// For each of our drum rows, the device's sound found for it: (row, sound index).
pub fn row_sounds(d: &Device) -> Vec<(usize, usize)> {
    let mut out = Vec::new();
    let mut used = HashSet::new();
    for (r, words) in ROW_WORDS.iter().enumerate() {
        let found =
            words.iter().find_map(|w| d.triggers.iter().enumerate().find(|(i, t)| !used.contains(i) && has_words(&t.name, w)).map(|(i, _)| i));
        if let Some(i) = found {
            used.insert(i);
            out.push((r, i));
        }
    }
    out
}

impl Tangents {
    /// The data folder (none in the look-only instance's tests without a store).
    pub(super) fn data_dir(&self) -> Option<std::path::PathBuf> {
        self.projects.store.as_ref().map(|s| s.data().to_path_buf())
    }

    /// Lists the device files on a thread of its own, once (or again after "reload").
    pub(super) fn scan_gear(&mut self) {
        if self.gear.scan.is_some() {
            return;
        }
        let data = self.data_dir();
        let pending: Pending<Index> = Arc::default();
        let out = Arc::clone(&pending);
        let job = move || {
            let dataset = device_data::dataset_dir(data.as_deref());
            let user = data.as_deref().map(device_data::user_dir);
            let ix = Index::scan(dataset.as_deref(), user.as_deref());
            *out.lock().unwrap_or_else(PoisonError::into_inner) = Some(ix);
        };
        if std::thread::Builder::new().name("tangents devices".into()).spawn(job).is_err() {
            return;
        }
        self.gear.scan = Some(pending);
    }

    /// Track `t`'s device, read (the generic one at once; a file's once it is in). Asks for it to
    /// be read when it is not.
    pub(super) fn device_of(&self, t: TrackId) -> Option<Arc<Device>> {
        let id = self.midi_of(t).device?;
        self.gear.loaded.get(&id).cloned()
    }

    /// Reads the devices the tracks name and are not read yet; takes in what was read and
    /// listed (every tick). Sends what waited in the outbox.
    pub(super) fn device_tick(&mut self) {
        let mut changed = false;
        if let Some(s) = &self.gear.scan
            && let Some(ix) = s.lock().unwrap_or_else(PoisonError::into_inner).take()
        {
            self.gear.index = Some(Arc::new(ix));
            changed = true;
        }
        let done: Vec<DeviceRef> =
            self.gear.loading.iter().filter(|(_, p)| p.lock().unwrap_or_else(PoisonError::into_inner).is_some()).map(|(k, _)| k.clone()).collect();
        for k in done {
            if let Some(p) = self.gear.loading.remove(&k)
                && let Some(d) = p.lock().unwrap_or_else(PoisonError::into_inner).take()
            {
                self.gear.loaded.insert(k, Arc::new(d));
                changed = true;
            }
        }
        // The devices the tracks name.
        let wanted: Vec<DeviceRef> = self.midi_tracks_all().into_iter().filter_map(|t| self.midi_of(t).device).collect();
        for id in wanted {
            self.want_device(&id);
        }
        if changed {
            self.make_lane_infos();
            self.refresh_lane();
            self.apply_midi();
            self.apply_matrix();
        }
        // Sends that waited for their gap.
        for (t, addr, v) in self.gear.outbox.due(Instant::now()) {
            self.send_addr(TrackId(t), addr, v);
        }
        self.send_on_open();
    }

    /// The instrument and drum tracks.
    pub(super) fn midi_tracks_all(&self) -> Vec<TrackId> {
        let mut all: Vec<TrackId> = self.studio.instruments().iter().map(|i| i.track).collect();
        all.extend(self.studio.drum_tracks().iter().map(|d| d.track));
        all
    }

    /// Starts reading device `id` if it is not read or being read.
    pub(super) fn want_device(&mut self, id: &DeviceRef) {
        if self.gear.loaded.contains_key(id) || self.gear.loading.contains_key(id) {
            return;
        }
        if *id == generic_ref() {
            self.gear.loaded.insert(id.clone(), Arc::new(device_data::generic::device()));
            self.make_lane_infos();
            return;
        }
        // The listing first (a project opened with a device names it before any chooser opens).
        let Some(ix) = self.gear.index.clone() else {
            self.scan_gear();
            return;
        };
        let Some(entry) = ix.find(id).cloned() else { return };
        let pending: Pending<Device> = Arc::default();
        let out = Arc::clone(&pending);
        let job = move || *out.lock().unwrap_or_else(PoisonError::into_inner) = Some(device_data::load(&entry));
        if std::thread::Builder::new().name("tangents device".into()).spawn(job).is_ok() {
            self.gear.loading.insert(id.clone(), pending);
        }
    }

    /// Whether track `t`'s device is named but cannot be found (listed, and not there).
    pub(super) fn device_missing(&self, t: TrackId) -> bool {
        let Some(id) = self.midi_of(t).device else { return false };
        id != generic_ref() && self.gear.index.as_ref().is_some_and(|ix| ix.find(&id).is_none())
    }

    /// The lane's descriptors of track `t`'s device parameters (one per address).
    pub(super) fn device_lane_params(&self, t: TrackId) -> Vec<&'static ParamInfo> {
        let m = self.midi_of(t);
        if !m.out {
            return Vec::new();
        }
        let Some(id) = m.device else { return Vec::new() };
        self.gear.lane_infos.get(&id).cloned().unwrap_or_default()
    }

    /// Makes the lane descriptors of the devices read (once each).
    pub(super) fn make_lane_infos(&mut self) {
        let todo: Vec<(DeviceRef, Arc<Device>)> =
            self.gear.loaded.iter().filter(|(k, _)| !self.gear.lane_infos.contains_key(*k)).map(|(k, d)| (k.clone(), Arc::clone(d))).collect();
        for (k, d) in todo {
            let mut seen = HashSet::new();
            let infos: Vec<&'static ParamInfo> =
                d.params.iter().filter_map(|p| lane_info(p, None)).filter(|i| seen.insert(i.id)).map(|i| &*Box::leak(Box::new(i))).collect();
            self.gear.lane_infos.insert(k, infos);
        }
    }

    /// Track `t`'s device parameter `id` (an address), as the lane and the matrix name it.
    pub(super) fn device_param_name(&self, t: TrackId, id: &str) -> Option<String> {
        let addr = DeviceAddr::parse(id)?;
        let m = self.midi_of(t);
        let d = self.device_of(t)?;
        let p = d.params.iter().find(|p| p.chosen(m.via.get(&p.key()).copied()).is_some_and(|c| c.0 == addr))?;
        Some(p.name.to_lowercase())
    }

    /// The device's value of parameter `id` (an address) as set on track `t`, if set.
    pub(super) fn device_value(&self, t: TrackId, id: &str) -> Option<f32> {
        let addr = DeviceAddr::parse(id)?;
        let m = self.midi_of(t);
        let d = self.device_of(t)?;
        let on = |p: &&Param| p.chosen(m.via.get(&p.key()).copied()).is_some_and(|c| c.0 == addr);
        if let Some((_, _, v)) = self.gear.dragging.iter().find(|g| g.0 == t.0 && d.param(&g.1).as_ref().is_some_and(on)) {
            return Some(f32::from(*v));
        }
        d.params.iter().filter(on).find_map(|p| m.values.get(&p.key())).map(|v| f32::from(*v))
    }

    /// Parameter `key`'s value at travel `x` (0…1) of its bar: a step's where it names settings.
    fn device_travel_value(&self, t: TrackId, key: &str, x: f32) -> Option<u16> {
        let m = self.midi_of(t);
        let d = self.device_of(t)?;
        let p = d.param(key)?;
        let (_, span) = p.chosen(m.via.get(key).copied())?;
        let steps = if p.discrete() { device_data::usage::steps(&p.usage) } else { Vec::new() };
        if steps.len() >= 2 {
            let i = (x.clamp(0.0, 1.0) * (steps.len() - 1) as f32).round() as usize;
            return steps.get(i).map(|s| s.0);
        }
        let v = f32::from(span.min) + x.clamp(0.0, 1.0) * f32::from(span.max - span.min);
        Some((v.round() as u16).clamp(span.min, span.max))
    }

    /// The matrix target of parameter `key` of track `t` (its address on the instrument slot).
    pub(super) fn device_target(&self, t: u64, key: &str) -> Option<crate::model::matrix::Target> {
        let tr = TrackId(t);
        let m = self.midi_of(tr);
        let d = self.device_of(tr)?;
        let (addr, _) = d.param(key)?.chosen(m.via.get(key).copied())?;
        Some(crate::model::matrix::Target {
            track: t,
            what: crate::model::matrix::What::Param { slot: crate::model::matrix::Slot::Instrument, param: addr.id() },
        })
    }

    /// Sends `v` on `addr` to track `t`'s device now (when it sends).
    fn send_addr(&self, t: TrackId, addr: DeviceAddr, v: u16) {
        let Some(s) = &self.midi.sender else { return };
        let mut msgs = [[0u8; 3]; 4];
        let n = addr.encode(v, &mut msgs);
        s.send_now(t, &msgs[..n]);
    }

    /// Sends parameter `key` of track `t` at `v`, through the outbox (`now`: the drag's last
    /// word, at once unless it was sent already).
    fn send_param(&mut self, t: TrackId, key: &str, v: u16, now: bool) {
        let m = self.midi_of(t);
        let Some(d) = self.device_of(t) else { return };
        let Some((addr, _)) = d.param(key).and_then(|p| p.chosen(m.via.get(key).copied())) else { return };
        if now {
            if self.gear.outbox.settle(t.0, addr, v, Instant::now()) {
                self.send_addr(t, addr, v);
            }
        } else if self.gear.outbox.offer(t.0, addr, v, Instant::now()) {
            self.send_addr(t, addr, v);
        }
    }

    /// Sends every set value of track `t`.
    pub(super) fn send_all(&mut self, t: TrackId) {
        let m = self.midi_of(t);
        let Some(d) = self.device_of(t) else { return };
        self.gear.outbox.forget(t.0);
        for p in &d.params {
            if let (Some(v), Some((addr, _))) = (m.values.get(&p.key()), p.chosen(m.via.get(&p.key()).copied())) {
                self.send_addr(t, addr, *v);
            }
        }
    }

    /// At a project's opening, once: the tracks that ask for it send every set value (when
    /// their device is read and they send).
    fn send_on_open(&mut self) {
        let id = self.projects.meta.id.clone();
        if self.gear.opened_for.as_deref() == Some(id.as_str()) || self.midi.sender.is_none() {
            return;
        }
        let tracks: Vec<TrackId> =
            self.midi_tracks_all().into_iter().filter(|t| self.midi_of(*t).send_on_open && self.midi_of(*t).device.is_some()).collect();
        if tracks.iter().any(|t| self.device_of(*t).is_none() && !self.device_missing(*t)) {
            return;
        }
        self.gear.opened_for = Some(id);
        for t in tracks {
            self.send_all(t);
        }
    }

    /// The drum notes track `t` sends on its device: (our note, the device's), for the rows
    /// found among its sounds.
    pub(super) fn device_notes(&self, t: TrackId) -> Option<Vec<(u8, u8)>> {
        let m = self.midi_of(t);
        if !m.device_notes || !self.studio.is_drum_track(t) {
            return None;
        }
        let d = self.device_of(t)?;
        let map = self.studio.drum_map_of(t);
        Some(row_sounds(&d).into_iter().filter_map(|(r, i)| Some((map.note(r), d.triggers.get(i)?.note))).collect())
    }

    pub(super) fn device_msg(&mut self, msg: DeviceMsg) {
        use DeviceMsg as D;
        match msg {
            D::Filter(f) => self.gear.filter = f,
            D::ParamFilter(f) => self.gear.param_filter = f,
            D::Section(s) => {
                if !self.gear.open.remove(&s) {
                    self.gear.open.insert(s);
                }
            }
            D::Choose(t, id) => {
                self.view.popup = None;
                self.gear.filter.clear();
                if let Some(id) = &id {
                    self.gear.recent.retain(|r| r != id);
                    self.gear.recent.insert(0, id.clone());
                    self.gear.recent.truncate(RECENT);
                    if let Some(store) = &self.projects.store {
                        let mut prefs = store.prefs();
                        prefs.recent_devices.clone_from(&self.gear.recent);
                        let r = store.write_prefs(&prefs);
                        self.report(r);
                    }
                    self.want_device(id);
                }
                // Another device: its values are not the old one's.
                self.midi_step(TrackId(t), "device", |m| {
                    if m.device != id {
                        m.rig = None;
                        m.values.clear();
                        m.pinned.clear();
                        m.via.clear();
                    }
                    m.device = id;
                });
                self.refresh_lane();
            }
            D::Pin(t, key) => self.midi_step(TrackId(t), "pin", |m| {
                if let Some(i) = m.pinned.iter().position(|k| *k == key) {
                    m.pinned.remove(i);
                } else {
                    m.pinned.push(key);
                }
            }),
            D::Bar(t, key, BarInput::Begin(x) | BarInput::Move(x)) => {
                let Some(v) = self.device_travel_value(TrackId(t), &key, x) else { return };
                self.device_hold(TrackId(t), &key, v);
            }
            D::Bar(t, _, BarInput::End) => self.device_let_go(TrackId(t)),
            D::Bar(_, _, BarInput::Context(_)) => {}
            D::Unset(t, key) => self.midi_step(TrackId(t), "device parameter", |m| {
                m.values.remove(&key);
            }),
            D::SendAll(t) => self.send_all(TrackId(t)),
            D::SendOnOpen(t) => self.midi_step(TrackId(t), "send on open", |m| m.send_on_open = !m.send_on_open),
            D::NrpnNull(t) => self.midi_step(TrackId(t), "nrpn null", |m| m.nrpn_null = !m.nrpn_null),
            D::DeviceNotes(t) => self.midi_step(TrackId(t), "device notes", |m| m.device_notes = !m.device_notes),
            D::Via(t, key, via) => self.midi_step(TrackId(t), "device address", |m| match via {
                Some(v) => {
                    m.via.insert(key, v);
                }
                None => {
                    m.via.remove(&key);
                }
            }),
            D::NewDevice => {
                let Some(data) = self.data_dir() else { return };
                let dir = device_data::user_dir(&data);
                let r = device_data::new_from_template(&dir).and_then(|_| super::open_folder(&dir));
                self.report(r);
                self.reload_devices();
            }
            D::ShowFolder => {
                let Some(data) = self.data_dir() else { return };
                let dir = device_data::user_dir(&data);
                let r = std::fs::create_dir_all(&dir).map_err(|e| e.to_string()).and_then(|()| super::open_folder(&dir));
                self.report(r);
            }
            D::Reload => self.reload_devices(),
            D::Credit => {
                let r = super::open_folder(std::path::Path::new(device_data::CREDIT_URL));
                self.report(r);
            }
        }
    }

    /// Parameter `key` of `t`'s device under the hand at `v`: sent, stored once let go.
    pub(super) fn device_hold(&mut self, t: TrackId, key: &str, v: u16) {
        self.send_param(t, key, v, false);
        match self.gear.dragging.iter_mut().find(|d| d.0 == t.0 && d.1 == key) {
            Some(d) => d.2 = v,
            None => self.gear.dragging.push((t.0, key.to_string(), v)),
        }
    }

    /// Parameter `key` of `t`'s device played at `v` while the song rests: sent, not stored.
    pub(super) fn device_play(&mut self, t: TrackId, key: &str, v: u16) {
        let via = self.midi_of(t).via.get(key).copied();
        let Some(addr) = self.device_of(t).and_then(|d| Some(d.param(key)?.chosen(via)?.0)) else { return };
        // (Sent whatever the outbox sent last: a song played since may have moved it.)
        let _ = self.gear.outbox.settle(t.0, addr, v, Instant::now());
        self.send_addr(t, addr, v);
    }

    /// The hand let go of `t`'s device: what it held is stored, one undo step.
    pub(super) fn device_let_go(&mut self, t: TrackId) {
        let held: Vec<_> = std::mem::take(&mut self.gear.dragging).into_iter().filter(|d| d.0 == t.0).collect();
        if held.is_empty() {
            return;
        }
        for (_, key, v) in &held {
            self.send_param(t, key, *v, true);
        }
        self.midi_step(t, "device parameter", |m| m.values.extend(held.into_iter().map(|(_, key, v)| (key, v))));
    }

    /// Lists and reads every device again (the user changed their files).
    fn reload_devices(&mut self) {
        self.gear.scan = None;
        self.gear.index = None;
        self.gear.loaded.clear();
        self.gear.loading.clear();
        self.gear.lane_infos.clear();
        self.scan_gear();
    }

    /// The look-only instance: track `t` sends to a port and plays device `maker/device` (read
    /// now, from the dataset beside the app), a few of its values set and one pinned; `chooser`:
    /// its chooser open. False when the device is not there.
    pub(super) fn look_device(&mut self, t: TrackId, maker: &str, device: &str, chooser: bool) -> bool {
        let data = self.data_dir();
        let dataset = device_data::dataset_dir(data.as_deref());
        let user = data.as_deref().map(device_data::user_dir);
        let ix = Arc::new(Index::scan(dataset.as_deref(), user.as_deref()));
        let Some(entry) = ix.entries.iter().find(|e| e.id.manufacturer == maker && e.id.device == device).cloned() else { return false };
        let d = Arc::new(device_data::load(&entry));
        self.gear.scan = Some(Arc::default());
        self.gear.index = Some(ix);
        self.gear.loaded.insert(entry.id.clone(), Arc::clone(&d));
        self.make_lane_infos();
        self.gear.recent = vec![entry.id.clone()];
        let set: Vec<(String, u16)> = d
            .params
            .iter()
            .filter_map(|p| Some((p.key(), p.chosen(None)?.1)))
            .step_by(3)
            .take(4)
            .map(|(k, span)| (k, span.min + (span.max - span.min) * 2 / 3))
            .collect();
        let pin = d
            .params
            .iter()
            .filter(|p| p.chosen(None).is_some())
            .find(|p| p.name.to_lowercase().contains("cutoff"))
            .or_else(|| d.params.iter().find(|p| p.chosen(None).is_some()))
            .map(Param::key);
        self.midi_step(t, "look", |m| {
            m.out = true;
            m.port = Some("look port".into());
            m.device = Some(entry.id.clone());
            m.values = set.into_iter().collect();
            m.pinned = pin.into_iter().collect();
        });
        self.refresh_lane();
        if chooser {
            self.view.popup = Some(crate::state::Popup::Device(t.0));
        }
        true
    }

    /// Loads the recent devices from the prefs (at start).
    pub(super) fn load_device_prefs(&mut self) {
        self.gear.recent = self.projects.store.as_ref().map(|s| s.prefs().recent_devices).unwrap_or_default();
    }

    /// The MIDI setting of track `t`, as the pane shows it (for the view).
    pub(super) fn device_setting(&self, t: TrackId) -> MidiSetting {
        self.midi_of(t)
    }
}

#[cfg(test)]
mod tests;
