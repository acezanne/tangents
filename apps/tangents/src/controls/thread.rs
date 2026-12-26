//! The controls thread: every [`TICK`] it polls the gamepads, every two seconds it follows the
//! MIDI inputs (ports plugged in or removed, the ones switched off in the settings), and it serves
//! every matrix row on a controller its value ([`Processor`]). The app owns it as [`Controls`];
//! dropping that stops it.

use super::pads::{self, PadBackend, PadInfo};
use super::{DEAD_ZONE, Feed, Hub, Processor, TICK};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

/// How often the MIDI inputs are looked at again.
pub const MIDI_SCAN: Duration = Duration::from_secs(2);
/// The poll while no row is on a controller, the hub is not watched and nothing is being learnt: the gamepads are only
/// watched coming and going then.
const IDLE_TICK: Duration = Duration::from_millis(50);

/// How long the thread waits between polls.
pub fn wait(serving: bool, learning: bool) -> Duration {
    if serving || learning { TICK } else { IDLE_TICK }
}

/// What the settings say (app-wide, in the prefs).
#[derive(Clone, Debug, PartialEq)]
pub struct Settings {
    /// MIDI input ports left alone (by name).
    pub midi_off: Vec<String>,
    /// The gamepads' sticks' dead zone.
    pub dead_zone: f32,
    /// macOS: gamepads through Apple's GameController first (off: gilrs only).
    pub apple_pads: bool,
    /// Gamepads whose general controls (d-pad, face buttons: see `app::pad_keys`) are off, by
    /// name (as `pads::canonical` gives it).
    pub pad_keys_off: Vec<String>,
}

impl Default for Settings {
    fn default() -> Settings {
        Settings { midi_off: Vec::new(), dead_zone: DEAD_ZONE, apple_pads: true, pad_keys_off: Vec::new() }
    }
}

/// What the thread found.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Status {
    /// Every MIDI input port there is, and the ones connected (the app fills these in from the
    /// engine's inputs, which open the devices: see `app::audition`).
    pub midi_ports: Vec<String>,
    pub midi_connected: Vec<String>,
    pub midi_error: Option<String>,
    pub pads: Vec<PadInfo>,
    pub pad_error: Option<String>,
}

struct Shared {
    feeds: Mutex<Vec<Feed>>,
    settings: Mutex<Settings>,
    status: Mutex<Status>,
    stop: AtomicBool,
    /// Bumped when the feeds or the settings change: the thread copies them only then.
    version: std::sync::atomic::AtomicU64,
    /// Inputs the gamepads gave so far (an activity light).
    activity: std::sync::atomic::AtomicU32,
}

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The controllers: the hub they write into, the rows they serve, the thread that does it.
pub struct Controls {
    pub hub: Arc<Hub>,
    shared: Arc<Shared>,
    thread: Option<JoinHandle<()>>,
    /// Without a thread (tests): stepped by hand.
    manual: Option<Processor>,
}

impl Controls {
    /// With its thread, on the real MIDI inputs and gamepads.
    pub fn start(settings: Settings) -> Controls {
        let mut c = Controls::manual(settings);
        c.manual = None;
        let (hub, shared) = (Arc::clone(&c.hub), Arc::clone(&c.shared));
        c.thread = std::thread::Builder::new().name("tangents controls".into()).spawn(move || run(&hub, &shared)).ok();
        c
    }

    /// Without a thread, no device read: [`Controls::step`] serves the rows.
    pub fn manual(settings: Settings) -> Controls {
        let shared = Shared {
            feeds: Mutex::default(),
            settings: Mutex::new(settings),
            status: Mutex::default(),
            stop: AtomicBool::new(false),
            version: std::sync::atomic::AtomicU64::new(1),
            activity: std::sync::atomic::AtomicU32::new(0),
        };
        Controls { hub: Arc::new(Hub::default()), shared: Arc::new(shared), thread: None, manual: Some(Processor::default()) }
    }

    /// The rows on controllers now.
    pub fn set_feeds(&self, feeds: Vec<Feed>) {
        *lock(&self.shared.feeds) = feeds;
        self.shared.version.fetch_add(1, Ordering::Release);
    }

    pub fn set_settings(&self, s: Settings) {
        *lock(&self.shared.settings) = s;
        self.shared.version.fetch_add(1, Ordering::Release);
    }

    pub fn settings(&self) -> Settings {
        lock(&self.shared.settings).clone()
    }

    /// Inputs the gamepads gave so far (it changes while one is played: an activity light).
    pub fn pad_activity(&self) -> u32 {
        self.shared.activity.load(Ordering::Relaxed)
    }

    pub fn status(&self) -> Status {
        lock(&self.shared.status).clone()
    }

    /// One step of `dt` seconds by hand (a manual one only), with `pads` as the gamepads.
    pub fn step(&mut self, dt: f32, pads: Option<&mut dyn PadBackend>) {
        let Some(p) = self.manual.as_mut() else { return };
        if let Some(b) = pads {
            let dz = lock(&self.shared.settings).dead_zone;
            let mut list = lock(&self.shared.status).pads.clone();
            let shared = &self.shared;
            b.poll(&mut |e| {
                shared.activity.fetch_add(1, Ordering::Relaxed);
                pads::apply(&self.hub, e, dz, &mut list);
            });
            lock(&self.shared.status).pads = list;
        }
        let feeds = lock(&self.shared.feeds).clone();
        self.hub.with_raw(|r| p.step(dt, r, &feeds));
    }
}

impl Controls {
    /// Stops the thread (its MIDI inputs closed, the gamepads let go); for the app's exit.
    pub fn stop(&mut self) {
        self.shared.stop.store(true, Ordering::Relaxed);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }

    /// Whether a thread serves the rows (false: stepped by hand).
    pub fn running(&self) -> bool {
        self.thread.is_some()
    }
}

impl Drop for Controls {
    fn drop(&mut self) {
        self.stop();
    }
}

fn run(hub: &Arc<Hub>, shared: &Shared) {
    let mut apple = lock(&shared.settings).apple_pads;
    let mut pads: Option<Box<dyn PadBackend>> = backend(shared, apple);
    let mut pad_list: Vec<PadInfo> = pads.as_ref().map(|p| p.pads()).unwrap_or_default();
    let mut processor = Processor::default();
    let mut last = Instant::now();
    // The settings and rows, copied when they change (not every poll: nothing is allocated
    // while nothing changes).
    let (mut settings, mut feeds, mut seen) = (Settings::default(), Vec::new(), 0u64);
    while !shared.stop.load(Ordering::Relaxed) {
        let version = shared.version.load(Ordering::Acquire);
        if version != seen {
            seen = version;
            settings = lock(&shared.settings).clone();
            feeds = lock(&shared.feeds).clone();
            if settings.apple_pads != apple {
                // The gamepads read another way: the old backend lets go first.
                apple = settings.apple_pads;
                drop(pads.take());
                lock(&shared.status).pad_error = None;
                pads = backend(shared, apple);
                pad_list = pads.as_ref().map(|p| p.pads()).unwrap_or_default();
                lock(&shared.status).pads.clone_from(&pad_list);
            }
            if let Some(p) = pads.as_mut() {
                p.want_motion(wants_motion(&feeds));
            }
        }
        if let Some(p) = pads.as_mut() {
            p.poll(&mut |e| {
                shared.activity.fetch_add(1, Ordering::Relaxed);
                pads::apply(hub, e, settings.dead_zone, &mut pad_list);
            });
            let mut st = lock(&shared.status);
            if st.pads != pad_list {
                st.pads.clone_from(&pad_list);
            }
        }
        let now = Instant::now();
        let dt = now.duration_since(last).as_secs_f32();
        last = now;
        if !feeds.is_empty() {
            hub.with_raw(|r| processor.step(dt, r, &feeds));
        }
        std::thread::sleep(wait(!feeds.is_empty() || hub.watched(), hub.learning().is_some()));
    }
}

/// Whether a row reads a pad's motion (its sensors are on only then).
pub fn wants_motion(feeds: &[Feed]) -> bool {
    feeds.iter().any(|f| matches!(f.control, super::Control::Pad { input: super::PadInput::Motion { .. }, .. }))
}

/// The gamepads: on macOS GameController first and gilrs for the pads it does not know (see
/// `pads::Merged`), unless `apple` is off; elsewhere gilrs.
fn backend(shared: &Shared, apple: bool) -> Option<Box<dyn PadBackend>> {
    let gilrs = pads::Gilrs::new().map_err(|e| lock(&shared.status).pad_error = Some(e)).ok();
    #[cfg(target_os = "macos")]
    if apple {
        let apple = super::apple_pads::ApplePads::new();
        return Some(match gilrs {
            Some(g) => Box::new(pads::Merged { first: apple, second: g }) as Box<dyn PadBackend>,
            None => Box::new(apple) as Box<dyn PadBackend>,
        });
    }
    #[cfg(not(target_os = "macos"))]
    let _ = apple;
    gilrs.map(|g| Box::new(g) as Box<dyn PadBackend>)
}
