//! tg-chop in the app: its samples (the bundled two, a user's file chosen or dropped on a slot,
//! copied into the project), the slots' buttons held to audition, loading the samples off the
//! interface's thread (see `crate::chop_samples`), and the sends crank. The panel is drawn in
//! `panel`.
//!
//! **tg-noise** cranks the same way, each send by its own stick: its sticks' last tenth in any
//! direction (a deflection past 0.9, as a pad on the screen dragged to its outer tenth, or a
//! stick of the gamepad) lifts the track's first send (the left stick's pad) or second (the
//! right's) from its set level towards full, linearly from 0.9 to 1.
//!
//! **The sends crank.** The right pad's last fifth down (the phaser full) cranks the track's two
//! aux sends from their set levels up to full (0 dB) at the bottom ([`sends_crank`]). The sends
//! are the track's, so the app does it, not the effect: at each tick (and as a pad on the screen
//! moves) it reads where each tg-chop's right pad is, as the puck shows it (the gamepad, the
//! mouse, a curve or a lane playing it), and for each track takes the deepest. While it is past
//! the edge, each send of the track has a live connection of its own (the first on it), its
//! window from the level the send was at when the crank began to full, its cell the crank; back
//! above the edge, the connections go and the sends are their set levels again. Nothing is
//! written to the project and no undo step is made: the set levels are never touched (a send
//! moved by hand while it cranks is heard at its new level when the crank lets go). With the
//! gyro → sends switch on, the gyro has the sends instead and the crank lifts its value towards
//! full, `g + (1 − g) · crank` (in the controls thread, see `controls::Feed::lift`). Adding a
//! tg-chop makes the track's two sends (at off) if they are missing, in the same undo step; a
//! track without them is not cranked. A send's crank is at the tick's pace (a frame while
//! playing, 30 ms otherwise); an export plays the connections as they are when it starts.

use super::{Message, Tangents};
use crate::chop_samples::{self, ChopRef};
use crate::model::matrix::{Slot, Target, What};
use crate::model::mix::Channel;
use crate::ui::chop::Which;
use iced::Task;
use crate::ui::synth_pads::Which as Which2;
use soundcraft_dsp::plugins::chop::{CHOP_INFO, sends_crank};
use soundcraft_dsp::plugins::noise::NOISE_ID;
use soundcraft_mix::{ModConnection, ModLink};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

/// A slot's parameters: its gate, trim and sample number.
pub const SLOT_IDS: [[&str; 3]; 2] = [["left", "left_trim", "left_sample"], ["right", "right_trim", "right_sample"]];
/// The slots' buttons, as the gamepad's bumpers name them.
pub const SLOT_KEYS: [&str; 2] = ["l1", "r1"];
/// The sends crank's live rows' ids (out of the matrix's and the gamepad layouts' way).
pub const CRANK_BASE: u64 = 3 << 61;

/// The sends crank's row for send `n` of `track`.
pub fn crank_row(track: u64, n: u8) -> u64 {
    CRANK_BASE | (((track << 1) | u64::from(n & 1)) & ((1 << 61) - 1))
}

/// How far a stick at (`x`, `y`) (a pad's travel, the middle at rest) is into its last tenth: 0 up
/// to a deflection of 0.9, then linearly to 1 at the rim (tg-noise's sends, see the module notes).
pub fn noise_edge(x: f32, y: f32) -> f32 {
    let m = ((2.0 * x - 1.0).powi(2) + (2.0 * y - 1.0).powi(2)).sqrt();
    ((m - 0.9) / 0.1).clamp(0.0, 1.0)
}

/// A track's sends crank (see the module notes).
#[derive(Default)]
pub struct Crank {
    /// How far it is cranked (0 … 1, as bits): what the gyro's sends are lifted by.
    pub lift: Arc<AtomicU32>,
    /// The sends it drives itself while it cranks: each with the level (travel) it began from.
    pub sends: Vec<(u8, f32)>,
}

#[derive(Default)]
pub struct ChopState {
    /// The rate the bundled samples were published at (none: not yet).
    published: Option<u32>,
    /// Loads finished on their threads (what could not be read), for the next tick.
    done: Arc<Mutex<Vec<String>>>,
    /// The slot last pointed at (a dropped file goes to it).
    pub pointed: Option<(Channel, usize, usize)>,
    /// Loads on the calling thread (tests).
    pub sync: bool,
    /// Each track's sends crank.
    pub crank: HashMap<u64, Crank>,
}

#[derive(Clone, Debug)]
pub enum ChopMsg {
    /// A slot's button pressed or let go (held: the sample plays).
    Hold(Channel, usize, usize, bool),
    /// The slot pointed at (or none).
    Point(Option<(Channel, usize, usize)>),
    /// A slot's file button: the dialog; its answer; a file copied in (its file name) or not.
    File(Channel, usize, usize),
    Picked(Channel, usize, usize, Option<PathBuf>),
    Imported(Channel, usize, usize, Result<String, String>),
    /// A slot back to its bundled sample.
    Default(Channel, usize, usize),
}

impl Tangents {
    pub(super) fn chop_msg(&mut self, m: ChopMsg) -> Task<Message> {
        match m {
            ChopMsg::Hold(ch, slot, side, on) => self.chop_hold(ch, slot, side, on),
            ChopMsg::Point(p) => self.chop.pointed = p,
            ChopMsg::File(ch, slot, side) => {
                if !self.dialogs {
                    return Task::none();
                }
                let dialog = rfd::AsyncFileDialog::new().set_title("choose a sample for tg-chop").add_filter("audio", &chop_samples::EXTENSIONS);
                return Task::perform(async move { dialog.pick_file().await.map(|h| h.path().to_path_buf()) }, move |p| {
                    Message::Chop(ChopMsg::Picked(ch, slot, side, p))
                });
            }
            ChopMsg::Picked(ch, slot, side, Some(path)) => return self.import_chop(ch, slot, side, path),
            ChopMsg::Picked(..) => {}
            ChopMsg::Imported(ch, slot, side, r) => match r {
                Ok(file) => self.use_chop_file(ch, slot, side, &file),
                Err(e) => self.report(Err(e)),
            },
            ChopMsg::Default(ch, slot, side) => {
                let n = chop_samples::BUNDLED[side].number;
                let r = self.studio.action("tg-chop sample", |s, k| s.set_fx_param(k, ch, slot, SLOT_IDS[side][2], n as f32));
                self.report(r);
            }
        }
        Task::none()
    }

    /// The cell a track's sends crank keeps (made if need be).
    pub(super) fn crank_lift(&mut self, track: u64) -> Arc<AtomicU32> {
        Arc::clone(&self.chop.crank.entry(track).or_default().lift)
    }

    /// The sends crank's own rows now: (row id, target, the level it began from).
    pub(super) fn crank_rows(&self) -> Vec<(u64, Target, f32)> {
        let mut out = Vec::new();
        for (track, c) in &self.chop.crank {
            for (n, base) in &c.sends {
                out.push((crank_row(*track, *n), Target { track: *track, what: What::Send { n: *n } }, *base));
            }
        }
        out
    }

    /// Its connections for the table: each its send from where it began to full (none on a
    /// send the hand has).
    pub(super) fn crank_conns(&self) -> Vec<ModConnection> {
        self.crank_rows()
            .into_iter()
            .filter(|(_, t, _)| !self.matrix.hand.iter().any(|(h, _)| h == t))
            .filter_map(|(id, t, base)| {
                let target = self.resolve_target(&t).ok()?;
                let live = Some(Arc::clone(self.ctl.cells.get(&id)?));
                Some(ModConnection {
                    signal: Arc::from(Vec::new()),
                    ratio: 1.0,
                    depth: 1.0,
                    gain: 1.0,
                    targets: vec![ModLink { target, min: base, max: 1.0 }],
                    live,
                    driven: None,
                    scope: soundcraft_mix::ModScope::default(),
                })
            })
            .collect()
    }

    /// How far each track's tg-chops and tg-noises crank each of its two sends now (the deepest
    /// of them; bypassed ones not), and every track cranked before. tg-noise's: its left stick
    /// the first send, its right the second (see [`noise_edge`]).
    fn crank_wanted(&self) -> HashMap<u64, [f32; 2]> {
        let mut want: HashMap<u64, [f32; 2]> = self.chop.crank.keys().map(|t| (*t, [0.0; 2])).collect();
        for ch in self.every_channel() {
            let Some(track) = self.studio.channel_track(ch) else { continue };
            for fx in self.studio.effects(ch).into_iter().filter(|f| f.plugin == CHOP_INFO.id && !f.bypass) {
                let (_, y) = self.pad_at(ch, fx.slot, Which::Repeat.ids(), Which::Repeat.reset());
                let c = sends_crank(crate::ui::chop::value("shape", y));
                let w = want.entry(track.0).or_default();
                *w = w.map(|v| v.max(c));
            }
            if self.studio.instrument(track).as_deref() == Some(NOISE_ID) && self.midi_of(track).internal {
                let w = want.entry(track.0).or_default();
                for (n, which) in [Which2::NoiseColour, Which2::NoiseGrain].into_iter().enumerate() {
                    let (x, y) = self.noise_pad(ch, which);
                    w[n] = w[n].max(noise_edge(x, y));
                }
            }
        }
        want
    }

    /// The sends crank followed (see the module notes): at each tick and as a pad on the
    /// screen moves.
    pub(super) fn crank_tick(&mut self) {
        let want = self.crank_wanted();
        let gyro = self.pad_holder().filter(|h| h.gyro).map(|h| h.track);
        let mut changed = false;
        for (track, c) in want {
            for n in 0..2u8 {
                let cn = c[usize::from(n)];
                let own = cn > 0.0 && gyro != Some(track) && self.has_send(track, usize::from(n));
                let engaged = self.chop.crank.get(&track).is_some_and(|k| k.sends.iter().any(|(m, _)| *m == n));
                if own && !engaged {
                    let base = self.target_travel(&Target { track, what: What::Send { n } }).unwrap_or(0.0);
                    self.ctl.cells.insert(crank_row(track, n), soundcraft_mix::live_cell(cn));
                    self.chop.crank.entry(track).or_default().sends.push((n, base));
                    changed = true;
                } else if !own && engaged {
                    self.chop.crank.entry(track).or_default().sends.retain(|(m, _)| *m != n);
                    self.ctl.cells.remove(&crank_row(track, n));
                    changed = true;
                }
            }
            let k = self.chop.crank.entry(track).or_default();
            k.lift.store(c[0].max(c[1]).to_bits(), Ordering::Relaxed);
            for (n, _) in &k.sends {
                if let Some(cell) = self.ctl.cells.get(&crank_row(track, *n)) {
                    cell.store(c[usize::from(*n)].to_bits(), Ordering::Relaxed);
                }
            }
        }
        if changed {
            self.apply_matrix();
        }
    }

    /// The sample number a slot plays.
    pub(super) fn chop_number(&self, ch: Channel, slot: usize, side: usize) -> u32 {
        self.studio.fx_param(ch, slot, SLOT_IDS[side][2]).map_or(chop_samples::BUNDLED[side].number, |v| v.round().max(0.0) as u32)
    }

    /// What a slot's sample is called.
    pub(super) fn chop_name(&self, ch: Channel, slot: usize, side: usize) -> String {
        chop_samples::name_of(self.chop_number(ch, slot, side), &self.projects.meta.chop).unwrap_or_else(|| "missing".into())
    }

    /// The target a slot's gate is (for holding it).
    fn chop_gate(&self, ch: Channel, slot: usize, side: usize) -> Option<Target> {
        let track = self.studio.channel_track(ch)?.0;
        let plugin = self.studio.insert(ch, slot)?.plugin;
        let slot = Slot::Insert { slot: u8::try_from(slot).ok()?, plugin };
        Some(Target { track, what: What::Param { slot, param: SLOT_IDS[side][0].to_string() } })
    }

    /// Whether a slot's button is held.
    pub(super) fn chop_held(&self, ch: Channel, slot: usize, side: usize) -> bool {
        self.chop_gate(ch, slot, side).is_some_and(|t| self.matrix.held.iter().any(|(h, _)| *h == t))
    }

    /// A slot's button pressed or let go: held, its gate is on, live (no undo step).
    fn chop_hold(&mut self, ch: Channel, slot: usize, side: usize, on: bool) {
        let Some(t) = self.chop_gate(ch, slot, side) else { return };
        let had = self.matrix.held.iter().any(|(h, _)| *h == t);
        if on && !had {
            self.matrix.held.push((t, Arc::new(AtomicU32::new(1.0f32.to_bits()))));
        } else if !on && had {
            self.matrix.held.retain(|(h, _)| *h != t);
        } else {
            return;
        }
        self.apply_matrix();
    }

    /// Copies `path` into the project's chop folder (checking it loads, off this thread), then
    /// the slot plays it.
    fn import_chop(&mut self, ch: Channel, slot: usize, side: usize, path: PathBuf) -> Task<Message> {
        let Some(store) = &self.projects.store else {
            self.report(Err("tg-chop keeps its samples with the project: no project folder here".into()));
            return Task::none();
        };
        let dir = store.dir(&self.projects.meta.id);
        if self.chop.sync {
            let r = chop_samples::import(&dir, &path);
            return self.chop_msg(ChopMsg::Imported(ch, slot, side, r));
        }
        Task::perform(async move { chop_samples::import(&dir, &path) }, move |r| Message::Chop(ChopMsg::Imported(ch, slot, side, r)))
    }

    /// The slot plays `file` (in the project's chop folder): numbered, named by the project,
    /// loaded; one undo step for the slot's number.
    fn use_chop_file(&mut self, ch: Channel, slot: usize, side: usize, file: &str) {
        let mut refs = self.projects.meta.chop.clone();
        let n =
            refs.iter().find(|(_, r)| r.file == file).and_then(|(k, _)| k.parse::<u32>().ok()).unwrap_or_else(|| chop_samples::next_number(&refs));
        let name = std::path::Path::new(file).file_stem().and_then(|s| s.to_str()).unwrap_or(file).to_lowercase();
        refs.insert(n.to_string(), ChopRef { file: file.to_string(), name });
        self.projects.set_chop(refs);
        let r = self.studio.action("tg-chop sample", |s, k| s.set_fx_param(k, ch, slot, SLOT_IDS[side][2], n as f32));
        self.report(r);
        self.load_chop(true);
    }

    /// Publishes the bundled samples (once, at the engine's rate) and the project's own (`all`:
    /// again), off this thread unless `sync`.
    pub(super) fn load_chop(&mut self, all: bool) {
        let rate = self.studio.engine.session().sample_rate.as_f64().round() as u32;
        let bundled = self.chop.published != Some(rate);
        let project = self.projects.store.as_ref().map(|s| s.dir(&self.projects.meta.id));
        let refs = self.projects.meta.chop.clone();
        if !bundled && (!all || refs.is_empty()) {
            return;
        }
        self.chop.published = Some(rate);
        let work = move || {
            let mut bad = if bundled { chop_samples::publish_bundled(rate) } else { Vec::new() };
            if let Some(p) = project {
                bad.extend(chop_samples::publish_project(&p, &refs, rate));
            }
            bad
        };
        if self.chop.sync {
            let bad = work();
            self.chop_report(bad);
            return;
        }
        let done = Arc::clone(&self.chop.done);
        std::thread::spawn(move || {
            let bad = work();
            done.lock().unwrap_or_else(PoisonError::into_inner).extend(bad);
        });
    }

    fn chop_report(&mut self, bad: Vec<String>) {
        if let Some(e) = bad.first() {
            let more = if bad.len() > 1 { format!(" (and {} more)", bad.len() - 1) } else { String::new() };
            self.report(Err(format!("tg-chop: {e}{more}")));
        }
    }

    /// Loads finished since the last tick.
    pub(super) fn chop_tick(&mut self) {
        let bad: Vec<String> = std::mem::take(&mut *self.chop.done.lock().unwrap_or_else(PoisonError::into_inner));
        self.chop_report(bad);
    }

    /// A file dropped while a tg-chop panel shows: it goes to the slot last pointed at, if that
    /// panel is the one showing.
    pub(super) fn chop_drop(&mut self, path: PathBuf) -> Option<Task<Message>> {
        let (ch, slot, side) = self.chop.pointed?;
        let shown = ch == self.tab() && self.studio.insert(ch, slot).is_some_and(|i| i.plugin == CHOP_INFO.id);
        if !shown {
            return None;
        }
        Some(self.import_chop(ch, slot, side, path))
    }
}

#[cfg(test)]
mod tests;
