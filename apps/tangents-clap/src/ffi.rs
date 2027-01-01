//! CLAP's C interface over [`crate::device`]: the only module here with `unsafe` code.
//!
//! A host loads the library, reads [`clap_entry`], asks its factory which plugins there are and
//! makes one. From then on it calls the functions of the [`clap_plugin`] it was given, and of the
//! extensions it asks for: parameters, settings, audio and note ports, the tail, and the window
//! ([`gui`], this module's other half).
//!
//! **What this module holds to.**
//! - Every pointer a host passes is checked for null before it is read, and every function
//!   pointer of the host's before it is called; text is written into the host's buffers within
//!   their sizes, with its ending zero.
//! - An [`Instance`] lives from `create_plugin` to `destroy` at one address. Its [`Shared`] part
//!   is only ever borrowed shared, from any thread. Its [`Engine`] is borrowed mutably, and only
//!   in the calls CLAP says never run at the same time as each other: `activate` and `deactivate`
//!   (main thread, while nothing plays), `start_processing`, `stop_processing`, `reset` and
//!   `process` (the audio thread). `params.flush` and the settings may run beside `process`, so
//!   they go through [`Shared`] alone. The window's state ([`gui::Gui`]) is borrowed only in
//!   `clap.gui`'s calls and `destroy`: the main thread's.
//! - The window never calls the host itself. It asks through [`HostCalls`], which `destroy`
//!   empties before the plugin is gone, so a window still closing finds nobody to call.
//! - Sound is copied in before any is written out, so a host may hand the same memory for both.
//!
//! Soundness rests on the host keeping CLAP's contract: the pointers it passes are valid for
//! the call, buffers are as long as it says, and the calls above do not overlap.

use crate::device::{CHANNELS, Did, Engine, Shared, Shown};
use crate::kinds::{KINDS, Kind};
use crate::window::Hands;
use crate::{params, state};
use clap_sys::audio_buffer::clap_audio_buffer;
use clap_sys::entry::clap_plugin_entry;
use clap_sys::events::{
    CLAP_CORE_EVENT_SPACE_ID, CLAP_EVENT_MIDI, CLAP_EVENT_NOTE_CHOKE, CLAP_EVENT_NOTE_OFF, CLAP_EVENT_NOTE_ON, CLAP_EVENT_PARAM_GESTURE_BEGIN,
    CLAP_EVENT_PARAM_GESTURE_END, CLAP_EVENT_PARAM_VALUE, CLAP_TRANSPORT_HAS_BEATS_TIMELINE, CLAP_TRANSPORT_HAS_TEMPO, CLAP_TRANSPORT_IS_PLAYING,
    clap_event_header, clap_event_midi, clap_event_note, clap_event_param_gesture, clap_event_param_value, clap_event_transport, clap_input_events,
    clap_output_events,
};
use clap_sys::ext::audio_ports::{CLAP_AUDIO_PORT_IS_MAIN, CLAP_EXT_AUDIO_PORTS, CLAP_PORT_STEREO, clap_audio_port_info, clap_plugin_audio_ports};
use clap_sys::ext::gui::CLAP_EXT_GUI;
use clap_sys::ext::note_ports::{CLAP_EXT_NOTE_PORTS, CLAP_NOTE_DIALECT_CLAP, CLAP_NOTE_DIALECT_MIDI, clap_note_port_info, clap_plugin_note_ports};
use clap_sys::ext::params::{
    CLAP_EXT_PARAMS, CLAP_PARAM_IS_AUTOMATABLE, CLAP_PARAM_IS_ENUM, CLAP_PARAM_IS_STEPPED, clap_host_params, clap_param_info, clap_plugin_params,
};
use clap_sys::ext::state::{CLAP_EXT_STATE, clap_plugin_state};
use clap_sys::ext::tail::{CLAP_EXT_TAIL, clap_plugin_tail};
use clap_sys::factory::plugin_factory::{CLAP_PLUGIN_FACTORY_ID, clap_plugin_factory};
use clap_sys::fixedpoint::CLAP_BEATTIME_FACTOR;
use clap_sys::host::clap_host;
use clap_sys::id::{CLAP_INVALID_ID, clap_id};
use clap_sys::plugin::{clap_plugin, clap_plugin_descriptor};
use clap_sys::process::{CLAP_PROCESS_CONTINUE, CLAP_PROCESS_ERROR, clap_process, clap_process_status};
use clap_sys::stream::{clap_istream, clap_ostream};
use clap_sys::string_sizes::{CLAP_NAME_SIZE, CLAP_PATH_SIZE};
use clap_sys::version::{CLAP_VERSION, clap_version_is_compatible};
use soundcraft_dsp::{Transport, Unit};
use std::cell::UnsafeCell;
use std::ffi::{CStr, c_char, c_void};
use std::sync::{Arc, Mutex};

mod gui;
mod seen;
pub mod wrapped;

// ---- what a host is told there is ------------------------------------------------------------

/// A list of feature names ending in null, as a descriptor points to it.
struct Features<const N: usize>([*const c_char; N]);
// SAFETY: the pointers are to string literals, which live as long as the library and never change.
unsafe impl<const N: usize> Sync for Features<N> {}

static FX_FEATURES: Features<4> = Features([c"audio-effect".as_ptr(), c"reverb".as_ptr(), c"stereo".as_ptr(), std::ptr::null()]);
static INSTRUMENT_FEATURES: Features<3> = Features([c"instrument".as_ptr(), c"stereo".as_ptr(), std::ptr::null()]);

/// The library's version, as the workspace has it.
const VERSION: &CStr = match CStr::from_bytes_with_nul(concat!(env!("CARGO_PKG_VERSION"), "\0").as_bytes()) {
    Ok(v) => v,
    Err(_) => c"0",
};

const fn descriptor(kind: &'static Kind) -> clap_plugin_descriptor {
    clap_plugin_descriptor {
        clap_version: CLAP_VERSION,
        id: kind.clap_id.as_ptr(),
        name: kind.name.as_ptr(),
        vendor: c"tangents".as_ptr(),
        url: c"".as_ptr(),
        manual_url: c"".as_ptr(),
        support_url: c"".as_ptr(),
        version: VERSION.as_ptr(),
        description: kind.description.as_ptr(),
        features: if kind.instrument { INSTRUMENT_FEATURES.0.as_ptr() } else { FX_FEATURES.0.as_ptr() },
    }
}

/// A descriptor for each of [`KINDS`], in its order.
static DESCRIPTORS: [clap_plugin_descriptor; KINDS.len()] = [descriptor(&KINDS[0]), descriptor(&KINDS[1])];

/// What a host looks up in the library by name.
#[unsafe(no_mangle)]
#[allow(non_upper_case_globals)]
pub static clap_entry: clap_plugin_entry =
    clap_plugin_entry { clap_version: CLAP_VERSION, init: Some(entry_init), deinit: Some(entry_deinit), get_factory: Some(entry_get_factory) };

unsafe extern "C" fn entry_init(path: *const c_char) -> bool {
    if !path.is_null() {
        // SAFETY: a host gives the plugin's path as a string ended by a zero, alive during the call.
        let path = unsafe { CStr::from_ptr(path) };
        if let Ok(path) = path.to_str() {
            tangents::plugin_window::found_at(std::path::Path::new(path));
        }
    }
    true
}

unsafe extern "C" fn entry_deinit() {}

unsafe extern "C" fn entry_get_factory(id: *const c_char) -> *const c_void {
    // SAFETY: the host passes null or a zero-ended name that is valid for the call.
    if unsafe { named(id, CLAP_PLUGIN_FACTORY_ID) } { (&raw const FACTORY).cast() } else { std::ptr::null() }
}

/// Whether the host's text `said` is `name`.
///
/// SAFETY contract for callers: `said` is null or points to a zero-ended string valid for the call.
unsafe fn named(said: *const c_char, name: &CStr) -> bool {
    // SAFETY: not null, and zero-ended per this function's contract.
    !said.is_null() && unsafe { CStr::from_ptr(said) } == name
}

static FACTORY: clap_plugin_factory = clap_plugin_factory {
    get_plugin_count: Some(factory_count),
    get_plugin_descriptor: Some(factory_descriptor),
    create_plugin: Some(factory_create),
};

unsafe extern "C" fn factory_count(_factory: *const clap_plugin_factory) -> u32 {
    DESCRIPTORS.len() as u32
}

unsafe extern "C" fn factory_descriptor(_factory: *const clap_plugin_factory, index: u32) -> *const clap_plugin_descriptor {
    DESCRIPTORS.get(index as usize).map_or(std::ptr::null(), |d| d)
}

unsafe extern "C" fn factory_create(_factory: *const clap_plugin_factory, host: *const clap_host, id: *const c_char) -> *const clap_plugin {
    // SAFETY: the host passes itself, valid for the call (and for the plugin's life), or null.
    let fits = unsafe { host.as_ref() }.is_some_and(|h| clap_version_is_compatible(h.clap_version));
    // SAFETY: the id is null or a zero-ended string valid for the call.
    let found = KINDS.iter().zip(&DESCRIPTORS).find(|(kind, _)| unsafe { named(id, kind.clap_id) });
    let (Some((kind, desc)), true) = (found, fits) else {
        return std::ptr::null();
    };
    let Some(shared) = Shared::new(kind).map(Arc::new) else {
        return std::ptr::null();
    };
    let Some(engine) = Engine::new(&shared) else {
        return std::ptr::null();
    };
    let calls = Arc::new(HostCalls(Mutex::new(None)));
    let instance = Box::into_raw(Box::new(Instance {
        plugin: clap_plugin {
            desc,
            plugin_data: std::ptr::null_mut(),
            init: Some(plugin_init),
            destroy: Some(plugin_destroy),
            activate: Some(plugin_activate),
            deactivate: Some(plugin_deactivate),
            start_processing: Some(plugin_start_processing),
            stop_processing: Some(plugin_stop_processing),
            reset: Some(plugin_reset),
            process: Some(plugin_process),
            get_extension: Some(plugin_get_extension),
            on_main_thread: Some(plugin_on_main_thread),
        },
        hands: {
            let calls = Arc::clone(&calls);
            Arc::new(Hands::new(Arc::clone(&shared), Box::new(move || calls.flush())))
        },
        shared,
        engine: UnsafeCell::new(engine),
        host,
        calls,
        gui: UnsafeCell::new(gui::Gui::new()),
    }));
    // SAFETY: `instance` was just made by `Box::into_raw`: valid, and nobody else has it yet.
    unsafe {
        (*instance).plugin.plugin_data = instance.cast();
        &raw const (*instance).plugin
    }
}

// ---- a plugin ----------------------------------------------------------------------------------

/// A plugin a host made: what it calls, the two parts of [`crate::device`], and its window.
struct Instance {
    plugin: clap_plugin,
    shared: Arc<Shared>,
    engine: UnsafeCell<Engine>,
    /// The host that made it (valid for the plugin's life, per CLAP).
    host: *const clap_host,
    calls: Arc<HostCalls>,
    /// What a window reaches the plugin through.
    hands: Arc<Hands>,
    gui: UnsafeCell<gui::Gui>,
}

/// The one thing the window asks of the host: to come for parameter changes while nothing plays.
struct HostCalls(Mutex<Option<Flush>>);

/// The host, and its function that asks for a flush.
struct Flush {
    host: *const clap_host,
    request: unsafe extern "C" fn(host: *const clap_host),
}

// SAFETY: the pointer is only ever handed back to the host's own `request_flush`, which CLAP
// says any thread may call, and only while the plugin lives (see `HostCalls::flush`).
unsafe impl Send for Flush {}

impl HostCalls {
    /// Asks the host to flush, if it is still there and can.
    fn flush(&self) {
        if let Ok(flush) = self.0.lock()
            && let Some(flush) = flush.as_ref()
        {
            // SAFETY: the host is valid while the plugin lives, and `plugin_destroy` empties
            // this under the same lock before the plugin is gone; `request_flush` may be
            // called from any thread.
            unsafe { (flush.request)(flush.host) };
        }
    }

    fn set(&self, flush: Option<Flush>) {
        if let Ok(mut held) = self.0.lock() {
            *held = flush;
        }
    }
}

/// The instance behind the host's `plugin`, if it is one of ours and alive.
///
/// SAFETY contract for callers: `plugin` is null or a pointer `factory_create` returned that
/// `plugin_destroy` has not been called on.
unsafe fn instance<'a>(plugin: *const clap_plugin) -> Option<&'a Instance> {
    // SAFETY: not null, and per this function's contract a live `clap_plugin` of ours, whose
    // `plugin_data` is its `Instance` (null only if a host cleared it).
    unsafe { plugin.as_ref()?.plugin_data.cast::<Instance>().as_ref() }
}

impl Instance {
    /// The device, to play or prepare.
    ///
    /// SAFETY contract for callers: called only from `activate`, `deactivate`,
    /// `start_processing`, `stop_processing`, `reset` or `process`, which CLAP never runs at the
    /// same time as each other for one plugin, and the borrow ends with that call.
    #[allow(clippy::mut_from_ref)]
    unsafe fn engine(&self) -> &mut Engine {
        // SAFETY: per this function's contract no other borrow of the engine is alive.
        unsafe { &mut *self.engine.get() }
    }
}

unsafe extern "C" fn plugin_init(plugin: *const clap_plugin) -> bool {
    // SAFETY: a live plugin of ours, per CLAP.
    let Some(it) = (unsafe { instance(plugin) }) else {
        return false;
    };
    // SAFETY: the host is valid for the plugin's life; its `get_extension` is called as CLAP
    // says (from `init` on), and what it returns for this name is null or its `clap_host_params`,
    // valid as long as the host.
    let request = unsafe {
        it.host.as_ref().and_then(|h| h.get_extension).and_then(|get| get(it.host, CLAP_EXT_PARAMS.as_ptr()).cast::<clap_host_params>().as_ref())
    }
    .and_then(|params| params.request_flush);
    it.calls.set(request.map(|request| Flush { host: it.host, request }));
    true
}

unsafe extern "C" fn plugin_destroy(plugin: *const clap_plugin) {
    // SAFETY: the host passes a plugin `factory_create` returned, once, after its last call to it.
    let Some(data) = (unsafe { plugin.as_ref() }).map(|p| p.plugin_data.cast::<Instance>()) else {
        return;
    };
    if !data.is_null() {
        // SAFETY: `data` came from `Box::into_raw` in `factory_create` and is freed only here.
        let it = unsafe { Box::from_raw(data) };
        // The window first (closed here if the host left it open), and nothing of it calls the
        // host from now on.
        it.calls.set(None);
        // SAFETY: `destroy` is on the main thread after the host's last call: no other borrow.
        unsafe { &mut *it.gui.get() }.close();
        drop(it);
    }
}

unsafe extern "C" fn plugin_activate(plugin: *const clap_plugin, sample_rate: f64, _least: u32, most: u32) -> bool {
    // SAFETY: a live plugin of ours, per CLAP.
    let Some(it) = (unsafe { instance(plugin) }) else {
        return false;
    };
    if !(sample_rate.is_finite() && sample_rate > 0.0) || most == 0 {
        return false;
    }
    // SAFETY: `activate` is one of the calls that never overlap (see `Instance::engine`).
    unsafe { it.engine() }.activate(&it.shared, sample_rate, most as usize);
    true
}

unsafe extern "C" fn plugin_deactivate(_plugin: *const clap_plugin) {}

unsafe extern "C" fn plugin_start_processing(_plugin: *const clap_plugin) -> bool {
    true
}

unsafe extern "C" fn plugin_stop_processing(_plugin: *const clap_plugin) {}

unsafe extern "C" fn plugin_reset(plugin: *const clap_plugin) {
    // SAFETY: a live plugin of ours, and `reset` is one of the calls that never overlap.
    if let Some(it) = unsafe { instance(plugin) } {
        unsafe { it.engine() }.reset();
    }
}

unsafe extern "C" fn plugin_on_main_thread(_plugin: *const clap_plugin) {}

unsafe extern "C" fn plugin_get_extension(_plugin: *const clap_plugin, id: *const c_char) -> *const c_void {
    let extensions: [(&CStr, *const c_void); 6] = [
        (CLAP_EXT_PARAMS, (&raw const PARAMS).cast()),
        (CLAP_EXT_STATE, (&raw const STATE).cast()),
        (CLAP_EXT_AUDIO_PORTS, (&raw const AUDIO_PORTS).cast()),
        (CLAP_EXT_NOTE_PORTS, (&raw const NOTE_PORTS).cast()),
        (CLAP_EXT_TAIL, (&raw const TAIL).cast()),
        (CLAP_EXT_GUI, (&raw const gui::GUI).cast()),
    ];
    // SAFETY: the host passes null or a zero-ended name valid for the call.
    extensions.iter().find(|(name, _)| unsafe { named(id, name) }).map_or(std::ptr::null(), |(_, ext)| *ext)
}

// ---- playing -----------------------------------------------------------------------------------

/// The host's events of one call, read in order.
struct Events {
    list: *const clap_input_events,
    count: u32,
    next: u32,
}

impl Events {
    /// SAFETY contract for callers: `list` is null or the host's event list, valid while the
    /// `Events` is used.
    unsafe fn of(list: *const clap_input_events) -> Events {
        // SAFETY: not null, and valid per this function's contract; `size` is called as CLAP says.
        let count = unsafe { list.as_ref() }.and_then(|l| l.size).map_or(0, |size| unsafe { size(list) });
        Events { list, count, next: 0 }
    }

    /// The next event if it is due before frame `end` (any event when `end` is `None`).
    fn due(&mut self, end: Option<u32>) -> Option<&clap_event_header> {
        if self.next >= self.count {
            return None;
        }
        // SAFETY: the list is valid (see `Events::of`), `next` is below its size, and the event
        // it returns (or null) stays valid until the host's call ends.
        let get = unsafe { self.list.as_ref() }?.get?;
        let Some(header) = (unsafe { get(self.list, self.next).as_ref() }) else {
            self.next += 1;
            return self.due(end);
        };
        if end.is_some_and(|end| header.time >= end) {
            return None;
        }
        self.next += 1;
        Some(header)
    }
}

/// `header` as the event `T` it heads, if it is long enough to be one.
///
/// SAFETY contract for callers: `header` is an event from the host whose type says it is a `T`.
unsafe fn event<T>(header: &clap_event_header) -> Option<&T> {
    // SAFETY: the host's event is `header.size` bytes long, checked to cover a `T`, and its type
    // says a `T` is what is there (this function's contract).
    (header.size as usize >= size_of::<T>()).then(|| unsafe { &*std::ptr::from_ref(header).cast::<T>() })
}

fn velocity_of(share: f64) -> u8 {
    (share * 127.0).round().clamp(1.0, 127.0) as u8
}

fn key_of(key: i16) -> Option<u8> {
    u8::try_from(key).ok().filter(|k| *k < 128)
}

/// Hands one of the host's events to the device, `offset` frames into its next block. With no
/// engine (a flush beside the audio thread) only parameters are taken, through `shared`.
fn hear(shared: &Shared, mut engine: Option<&mut Engine>, header: &clap_event_header, offset: usize) {
    if header.space_id != CLAP_CORE_EVENT_SPACE_ID {
        return;
    }
    match (header.type_, &mut engine) {
        (CLAP_EVENT_PARAM_VALUE, engine) => {
            // SAFETY: the type says it is a parameter's value.
            let Some(e) = (unsafe { event::<clap_event_param_value>(header) }) else {
                return;
            };
            let Some(shown) = shared.find(e.param_id) else {
                return;
            };
            match engine {
                Some(engine) => engine.set(shared, shown, e.value),
                None => shared.set(shown, e.value),
            }
        }
        (CLAP_EVENT_NOTE_ON | CLAP_EVENT_NOTE_OFF | CLAP_EVENT_NOTE_CHOKE, Some(engine)) => {
            // SAFETY: the type says it is a note.
            let Some(e) = (unsafe { event::<clap_event_note>(header) }) else {
                return;
            };
            match (key_of(e.key), header.type_ == CLAP_EVENT_NOTE_ON) {
                (Some(key), true) => engine.note_on(offset, key, velocity_of(e.velocity)),
                (Some(key), false) => engine.note_off(offset, key),
                (None, _) => {}
            }
        }
        (CLAP_EVENT_MIDI, Some(engine)) => {
            // SAFETY: the type says it is a MIDI message.
            if let Some(e) = unsafe { event::<clap_event_midi>(header) } {
                engine.midi(offset, e.data);
            }
        }
        _ => {}
    }
}

/// Tells the host what the window did to a parameter (a controller is not the host's to hear).
///
/// SAFETY contract for callers: `out` is null or the host's list for events going out, valid
/// for the call.
unsafe fn tell(out: *const clap_output_events, did: Did) {
    // SAFETY: not null, and valid per this function's contract.
    let Some(push) = (unsafe { out.as_ref() }).and_then(|o| o.try_push) else {
        return;
    };
    let header = |size: usize, type_| clap_event_header { size: size as u32, time: 0, space_id: CLAP_CORE_EVENT_SPACE_ID, type_, flags: 0 };
    match did {
        Did::Value { id, value } => {
            let e = clap_event_param_value {
                header: header(size_of::<clap_event_param_value>(), CLAP_EVENT_PARAM_VALUE),
                param_id: id,
                cookie: std::ptr::null_mut(),
                note_id: -1,
                port_index: -1,
                channel: -1,
                key: -1,
                value,
            };
            // SAFETY: the list is the host's, and the event is whole and alive for the call
            // (the host copies it). A list that is full drops it: nothing to do about that.
            unsafe { push(out, &raw const e.header) };
        }
        Did::Hold { id, held } => {
            let type_ = if held { CLAP_EVENT_PARAM_GESTURE_BEGIN } else { CLAP_EVENT_PARAM_GESTURE_END };
            let e = clap_event_param_gesture { header: header(size_of::<clap_event_param_gesture>(), type_), param_id: id };
            // SAFETY: as above.
            unsafe { push(out, &raw const e.header) };
        }
        Did::Control { .. } => {}
    }
}

/// One of the host's audio ports for a call: its channels, each `frames` long.
struct Port {
    channels: *mut *mut f32,
    count: usize,
}

impl Port {
    /// The first of the host's `count` buffers at `buffers`, if it has 32-bit channels (`None`
    /// when there is no such port; an error when it is there and cannot be used).
    ///
    /// SAFETY contract for callers: `buffers` is null or points to `count` buffers valid for the
    /// host's call.
    unsafe fn first(buffers: *const clap_audio_buffer, count: u32) -> Result<Option<Port>, ()> {
        // SAFETY: not null and at least one long per this function's contract.
        let Some(buffer) = (unsafe { buffers.as_ref() }).filter(|_| count > 0) else {
            return Ok(None);
        };
        if buffer.channel_count == 0 {
            return Ok(None);
        }
        if buffer.data32.is_null() {
            return Err(());
        }
        Ok(Some(Port { channels: buffer.data32, count: buffer.channel_count as usize }))
    }

    /// Channel `c`'s frames from `start` on, `len` of them.
    ///
    /// SAFETY contract for callers: `c` is below `count`, and `start + len` is within the frames
    /// of the host's call. The pointer is used only until the host's call ends.
    unsafe fn channel(&self, c: usize, start: usize) -> Option<*mut f32> {
        // SAFETY: the port has `count` channel pointers, `c` is one of them, and a channel that
        // is not null is as long as the call's frames, so `start` is inside it.
        let channel = unsafe { *self.channels.add(c) };
        (!channel.is_null()).then(|| unsafe { channel.add(start) })
    }
}

/// Copies the sound coming in (`len` frames from `start`) into the device's buffers: silence
/// without a port, a mono port on both sides.
///
/// SAFETY contract for callers: `input` is a port of the host's call, and `start + len` is within
/// the call's frames.
unsafe fn take_in(input: Option<&Port>, io: &mut [Vec<f32>], start: usize, len: usize) {
    for (c, channel) in io.iter_mut().enumerate() {
        let Some(into) = channel.get_mut(..len) else {
            continue;
        };
        // SAFETY: the channel asked for is below the port's count, and the range is within the call's frames.
        match input.and_then(|port| unsafe { port.channel(c.min(port.count - 1), start) }) {
            // SAFETY: `from` is `len` frames of the host's, readable, and not the device's own buffer.
            Some(from) => into.copy_from_slice(unsafe { std::slice::from_raw_parts(from, len) }),
            None => into.fill(0.0),
        }
    }
}

/// Copies what the device made (`len` frames) out to the host from `start`: both sides summed
/// onto a mono port, silence on channels past the device's.
///
/// SAFETY contract for callers: `output` is a port of the host's call, and `start + len` is
/// within the call's frames.
unsafe fn give_out(output: &Port, io: &[Vec<f32>], start: usize, len: usize) {
    for c in 0..output.count {
        // SAFETY: `c` is below the port's count, and the range is within the call's frames.
        let Some(to) = (unsafe { output.channel(c, start) }) else {
            continue;
        };
        // SAFETY: `to` is `len` frames of the host's, writable, and not the device's own buffer.
        let to = unsafe { std::slice::from_raw_parts_mut(to, len) };
        match (io.get(c).and_then(|ch| ch.get(..len)), output.count) {
            (Some(left), 1) => {
                let right = io.get(1).and_then(|ch| ch.get(..len)).unwrap_or(left);
                for ((o, l), r) in to.iter_mut().zip(left).zip(right) {
                    *o = 0.5 * (l + r);
                }
            }
            (Some(from), _) => to.copy_from_slice(from),
            (None, _) => to.fill(0.0),
        }
    }
}

/// Where the host's song is, as far as it says (a host that gives no beats is as one that is stopped: what
/// keeps time then does so by the tempo alone).
fn song_of(t: &clap_event_transport) -> Transport {
    let says = |flag| t.flags & flag != 0;
    Transport {
        playing: says(CLAP_TRANSPORT_IS_PLAYING) && says(CLAP_TRANSPORT_HAS_BEATS_TIMELINE) && says(CLAP_TRANSPORT_HAS_TEMPO),
        tempo: if says(CLAP_TRANSPORT_HAS_TEMPO) { t.tempo } else { 0.0 },
        quarters: t.song_pos_beats as f64 / CLAP_BEATTIME_FACTOR as f64,
        ..Transport::default()
    }
}

unsafe extern "C" fn plugin_process(plugin: *const clap_plugin, process: *const clap_process) -> clap_process_status {
    // SAFETY: a live plugin of ours and the call's description, valid for the call, per CLAP.
    let (Some(it), Some(call)) = (unsafe { instance(plugin) }, unsafe { process.as_ref() }) else {
        return CLAP_PROCESS_ERROR;
    };
    // SAFETY: `process` is one of the calls that never overlap (see `Instance::engine`).
    let engine = unsafe { it.engine() };
    let most = engine.most();
    // SAFETY: the host's ports and events, valid for the call.
    let (input, output, mut events) = unsafe {
        let input = if it.shared.kind.instrument { Ok(None) } else { Port::first(call.audio_inputs, call.audio_inputs_count) };
        (input, Port::first(call.audio_outputs, call.audio_outputs_count), Events::of(call.in_events))
    };
    let (Ok(input), Ok(output)) = (input, output) else {
        return CLAP_PROCESS_ERROR;
    };
    if most == 0 {
        return CLAP_PROCESS_ERROR;
    }
    engine.catch_up(&it.shared);
    // What the window did since the last block: its controllers to the device, the rest to the host.
    it.shared.did(|did| match did {
        Did::Control { controller, value } => engine.midi(0, [0xB0, controller, value]),
        // SAFETY: the call's list for events going out (or null), valid for the call.
        did => unsafe { tell(call.out_events, did) },
    });
    let frames = call.frames_count as usize;
    let mut start = 0;
    // (In pieces only if the host sends more frames than it said it would.)
    // SAFETY: the host's transport (or null), valid for the call.
    let song = unsafe { call.transport.as_ref() }.map_or_else(Transport::default, song_of);
    while start < frames {
        let len = (frames - start).min(most);
        engine.transport(&song, start);
        let last = start + len >= frames;
        while let Some(header) = events.due((!last).then_some((start + len) as u32)) {
            let offset = (header.time as usize).saturating_sub(start).min(len - 1);
            hear(&it.shared, Some(engine), header, offset);
        }
        // SAFETY: the ports are the call's, and `start + len` is at most its frames.
        unsafe { take_in(input.as_ref(), engine.io(), start, len) };
        engine.render(&it.shared, len);
        if let Some(output) = &output {
            // SAFETY: as above.
            unsafe { give_out(output, engine.io(), start, len) };
        }
        start += len;
    }
    // (A call with no frames still brings its events.)
    while let Some(header) = events.due(None) {
        hear(&it.shared, Some(engine), header, 0);
    }
    CLAP_PROCESS_CONTINUE
}

// ---- parameters --------------------------------------------------------------------------------

static PARAMS: clap_plugin_params = clap_plugin_params {
    count: Some(params_count),
    get_info: Some(params_get_info),
    get_value: Some(params_get_value),
    value_to_text: Some(params_value_to_text),
    text_to_value: Some(params_text_to_value),
    flush: Some(params_flush),
};

/// Writes `text` into `to` with its ending zero, cut to fit (at a character's edge).
fn put(to: &mut [c_char], text: &str) {
    let Some(room) = to.len().checked_sub(1) else {
        return;
    };
    let mut cut = text.len().min(room);
    while !text.is_char_boundary(cut) {
        cut -= 1;
    }
    for (slot, byte) in to.iter_mut().zip(text.as_bytes()[..cut].iter().copied().chain(std::iter::repeat(0))) {
        *slot = c_char::from_ne_bytes([byte]);
    }
}

fn flags_of(shown: &Shown) -> u32 {
    CLAP_PARAM_IS_AUTOMATABLE
        | match shown.info.unit {
            Unit::Choice => CLAP_PARAM_IS_STEPPED | CLAP_PARAM_IS_ENUM,
            Unit::Toggle => CLAP_PARAM_IS_STEPPED,
            _ => 0,
        }
}

unsafe extern "C" fn params_count(plugin: *const clap_plugin) -> u32 {
    // SAFETY: a live plugin of ours, per CLAP.
    unsafe { instance(plugin) }.map_or(0, |it| it.shared.shown().len() as u32)
}

unsafe extern "C" fn params_get_info(plugin: *const clap_plugin, index: u32, info: *mut clap_param_info) -> bool {
    // SAFETY: a live plugin of ours, per CLAP.
    let Some(shown) = unsafe { instance(plugin) }.and_then(|it| it.shared.shown().get(index as usize)) else {
        return false;
    };
    if info.is_null() {
        return false;
    }
    let (min_value, max_value, default_value) = params::range(shown.info);
    let mut out = clap_param_info {
        id: shown.id,
        flags: flags_of(shown),
        cookie: std::ptr::null_mut(),
        name: [0; CLAP_NAME_SIZE],
        module: [0; CLAP_PATH_SIZE],
        min_value,
        max_value,
        default_value,
    };
    put(&mut out.name, &shown.info.name.to_lowercase());
    // SAFETY: `info` is not null and, per CLAP, room for one `clap_param_info` the host owns.
    unsafe { info.write(out) };
    true
}

unsafe extern "C" fn params_get_value(plugin: *const clap_plugin, id: clap_id, value: *mut f64) -> bool {
    // SAFETY: a live plugin of ours, per CLAP.
    let Some((it, shown)) = unsafe { instance(plugin) }.and_then(|it| Some((it, it.shared.find(id)?))) else {
        return false;
    };
    if value.is_null() {
        return false;
    }
    // SAFETY: `value` is not null and, per CLAP, room for one number the host owns.
    unsafe { value.write(it.shared.value(shown)) };
    true
}

unsafe extern "C" fn params_value_to_text(plugin: *const clap_plugin, id: clap_id, value: f64, text: *mut c_char, room: u32) -> bool {
    // SAFETY: a live plugin of ours, per CLAP.
    let Some(shown) = unsafe { instance(plugin) }.and_then(|it| it.shared.find(id)) else {
        return false;
    };
    if text.is_null() || room == 0 {
        return false;
    }
    // SAFETY: `text` is not null and, per CLAP, `room` characters the host owns.
    put(unsafe { std::slice::from_raw_parts_mut(text, room as usize) }, &params::text(shown.info, value));
    true
}

unsafe extern "C" fn params_text_to_value(plugin: *const clap_plugin, id: clap_id, text: *const c_char, value: *mut f64) -> bool {
    // SAFETY: a live plugin of ours, per CLAP.
    let Some(shown) = unsafe { instance(plugin) }.and_then(|it| it.shared.find(id)) else {
        return false;
    };
    if text.is_null() || value.is_null() {
        return false;
    }
    // SAFETY: `text` is not null and, per CLAP, a zero-ended string valid for the call.
    let Some(read) = unsafe { CStr::from_ptr(text) }.to_str().ok().and_then(|said| params::parse(shown.info, said)) else {
        return false;
    };
    // SAFETY: `value` is not null and, per CLAP, room for one number the host owns.
    unsafe { value.write(read) };
    true
}

/// Parameter changes outside `process`. The host may call it from its main thread beside the
/// audio thread, so the values go through [`Shared`], and the device hears of them at its next block.
unsafe extern "C" fn params_flush(plugin: *const clap_plugin, input: *const clap_input_events, output: *const clap_output_events) {
    // SAFETY: a live plugin of ours, per CLAP.
    let Some(it) = (unsafe { instance(plugin) }) else {
        return;
    };
    // SAFETY: null or the host's events, valid for the call.
    let mut events = unsafe { Events::of(input) };
    while let Some(header) = events.due(None) {
        hear(&it.shared, None, header, 0);
    }
    // What the window did meanwhile, for the host to hear (a strike is lost: nothing plays).
    // SAFETY: null or the host's list for events going out, valid for the call.
    it.shared.did(|did| unsafe { tell(output, did) });
}

// ---- settings ----------------------------------------------------------------------------------

static STATE: clap_plugin_state = clap_plugin_state { save: Some(state_save), load: Some(state_load) };

unsafe extern "C" fn state_save(plugin: *const clap_plugin, stream: *const clap_ostream) -> bool {
    // SAFETY: a live plugin of ours and the host's stream, valid for the call, per CLAP.
    let (Some(it), Some(write)) = (unsafe { instance(plugin) }, unsafe { stream.as_ref() }.and_then(|s| s.write)) else {
        return false;
    };
    let data = it.shared.save();
    let mut rest = &data[..];
    while !rest.is_empty() {
        // SAFETY: the stream is the host's, and `rest` is that many readable bytes.
        let wrote = unsafe { write(stream, rest.as_ptr().cast(), rest.len() as u64) };
        match usize::try_from(wrote) {
            Ok(n) if n > 0 && n <= rest.len() => rest = &rest[n..],
            _ => return false,
        }
    }
    true
}

unsafe extern "C" fn state_load(plugin: *const clap_plugin, stream: *const clap_istream) -> bool {
    // SAFETY: a live plugin of ours and the host's stream, valid for the call, per CLAP.
    let (Some(it), Some(read)) = (unsafe { instance(plugin) }, unsafe { stream.as_ref() }.and_then(|s| s.read)) else {
        return false;
    };
    // (One byte more than is ever taken, so that too much is told from just enough.)
    let mut data = vec![0u8; state::MOST + 1];
    let mut have = 0;
    while have < data.len() {
        let room = &mut data[have..];
        // SAFETY: the stream is the host's, and `room` is that many writable bytes.
        let got = unsafe { read(stream, room.as_mut_ptr().cast(), room.len() as u64) };
        match usize::try_from(got) {
            Ok(0) => break,
            Ok(n) if n <= room.len() => have += n,
            _ => return false,
        }
    }
    it.shared.load(&data[..have])
}

// ---- ports and the tail ------------------------------------------------------------------------

static AUDIO_PORTS: clap_plugin_audio_ports = clap_plugin_audio_ports { count: Some(audio_ports_count), get: Some(audio_ports_get) };

unsafe extern "C" fn audio_ports_count(plugin: *const clap_plugin, is_input: bool) -> u32 {
    // SAFETY: a live plugin of ours, per CLAP.
    unsafe { instance(plugin) }.map_or(0, |it| u32::from(!(is_input && it.shared.kind.instrument)))
}

unsafe extern "C" fn audio_ports_get(plugin: *const clap_plugin, index: u32, is_input: bool, info: *mut clap_audio_port_info) -> bool {
    // SAFETY: a live plugin of ours, per CLAP.
    let Some(it) = (unsafe { instance(plugin) }) else {
        return false;
    };
    let instrument = it.shared.kind.instrument;
    if index != 0 || info.is_null() || (is_input && instrument) {
        return false;
    }
    let mut out = clap_audio_port_info {
        id: 0,
        name: [0; CLAP_NAME_SIZE],
        flags: CLAP_AUDIO_PORT_IS_MAIN,
        channel_count: CHANNELS as u32,
        port_type: CLAP_PORT_STEREO.as_ptr(),
        // (The effect's two ports may be one piece of memory.)
        in_place_pair: if instrument { CLAP_INVALID_ID } else { 0 },
    };
    put(&mut out.name, if is_input { "in" } else { "out" });
    // SAFETY: `info` is not null and, per CLAP, room for one `clap_audio_port_info` the host owns.
    unsafe { info.write(out) };
    true
}

static NOTE_PORTS: clap_plugin_note_ports = clap_plugin_note_ports { count: Some(note_ports_count), get: Some(note_ports_get) };

unsafe extern "C" fn note_ports_count(_plugin: *const clap_plugin, is_input: bool) -> u32 {
    u32::from(is_input)
}

unsafe extern "C" fn note_ports_get(_plugin: *const clap_plugin, index: u32, is_input: bool, info: *mut clap_note_port_info) -> bool {
    if index != 0 || !is_input || info.is_null() {
        return false;
    }
    let mut out = clap_note_port_info {
        id: 0,
        supported_dialects: CLAP_NOTE_DIALECT_CLAP | CLAP_NOTE_DIALECT_MIDI,
        preferred_dialect: CLAP_NOTE_DIALECT_CLAP,
        name: [0; CLAP_NAME_SIZE],
    };
    put(&mut out.name, "notes");
    // SAFETY: `info` is not null and, per CLAP, room for one `clap_note_port_info` the host owns.
    unsafe { info.write(out) };
    true
}

static TAIL: clap_plugin_tail = clap_plugin_tail { get: Some(tail_get) };

unsafe extern "C" fn tail_get(plugin: *const clap_plugin) -> u32 {
    // SAFETY: a live plugin of ours, per CLAP.
    unsafe { instance(plugin) }.map_or(0, |it| it.shared.tail())
}

#[cfg(test)]
mod tests {
    use super::*;
    use clap_sys::events::{CLAP_EVENT_NOTE_ON, CLAP_EVENT_TRANSPORT};

    /// A host as little as CLAP lets one be: it only says which version it speaks.
    static HOST: clap_host = clap_host {
        clap_version: CLAP_VERSION,
        host_data: std::ptr::null_mut(),
        name: c"test".as_ptr(),
        vendor: c"".as_ptr(),
        url: c"".as_ptr(),
        version: c"0".as_ptr(),
        get_extension: None,
        request_restart: None,
        request_process: None,
        request_callback: None,
    };

    /// A plugin made as a host makes it, destroyed when the test is done with it.
    struct Made(*const clap_plugin);

    impl Made {
        fn of(kind: &Kind, most: u32) -> Made {
            // SAFETY: the factory's own functions, called as a host calls them.
            let plugin = unsafe { factory_create(&raw const FACTORY, &raw const HOST, kind.clap_id.as_ptr()) };
            assert!(!plugin.is_null());
            assert!(unsafe { plugin_activate(plugin, 48_000.0, 1, most) && plugin_start_processing(plugin) });
            Made(plugin)
        }

        fn shared(&self) -> &Shared {
            // SAFETY: alive until this `Made` is dropped.
            &unsafe { instance(self.0) }.unwrap().shared
        }

        /// One `process` call: `frames` frames of `input` (if any) to `output`, with `events`.
        fn process(&self, frames: u32, input: Option<&mut [*mut f32]>, output: &mut [*mut f32], events: &[Ev]) -> clap_process_status {
            let port = |channels: &mut [*mut f32]| clap_audio_buffer {
                data32: channels.as_mut_ptr(),
                data64: std::ptr::null_mut(),
                channel_count: channels.len() as u32,
                latency: 0,
                constant_mask: 0,
            };
            let ins = input.map(port);
            let mut out = port(output);
            let list = list_of(events);
            let call = clap_process {
                steady_time: -1,
                frames_count: frames,
                transport: std::ptr::null(),
                audio_inputs: ins.as_ref().map_or(std::ptr::null(), |i| i),
                audio_outputs: &raw mut out,
                audio_inputs_count: u32::from(ins.is_some()),
                audio_outputs_count: 1,
                in_events: &raw const list,
                out_events: std::ptr::null(),
            };
            // SAFETY: a live plugin and a call whose buffers are as long as it says.
            unsafe { plugin_process(self.0, &raw const call) }
        }
    }

    impl Drop for Made {
        fn drop(&mut self) {
            // SAFETY: made by `factory_create`, destroyed once.
            unsafe { plugin_destroy(self.0) };
        }
    }

    /// An event of either kind the tests send, behind one header.
    #[repr(C)]
    union Ev {
        header: clap_event_header,
        note: clap_event_note,
        value: clap_event_param_value,
    }

    fn header<T>(time: u32, type_: u16) -> clap_event_header {
        clap_event_header { size: size_of::<T>() as u32, time, space_id: CLAP_CORE_EVENT_SPACE_ID, type_, flags: 0 }
    }

    fn note(time: u32, key: i16) -> Ev {
        Ev {
            note: clap_event_note {
                header: header::<clap_event_note>(time, CLAP_EVENT_NOTE_ON),
                note_id: -1,
                port_index: 0,
                channel: 0,
                key,
                velocity: 0.8,
            },
        }
    }

    /// The host's beats are read as quarter notes; without them it is as if the song stood still.
    #[test]
    fn the_hosts_song_is_read() {
        let mut t = clap_event_transport {
            header: header::<clap_event_transport>(0, CLAP_EVENT_TRANSPORT),
            flags: CLAP_TRANSPORT_HAS_TEMPO | CLAP_TRANSPORT_HAS_BEATS_TIMELINE | CLAP_TRANSPORT_IS_PLAYING,
            song_pos_beats: 5 * CLAP_BEATTIME_FACTOR / 2,
            song_pos_seconds: 0,
            tempo: 90.0,
            tempo_inc: 0.0,
            loop_start_beats: 0,
            loop_end_beats: 0,
            loop_start_seconds: 0,
            loop_end_seconds: 0,
            bar_start: 0,
            bar_number: 0,
            tsig_num: 4,
            tsig_denom: 4,
        };
        let song = song_of(&t);
        assert!(song.playing && song.tempo == 90.0 && song.quarters == 2.5);
        t.flags = CLAP_TRANSPORT_HAS_TEMPO | CLAP_TRANSPORT_IS_PLAYING;
        assert!(!song_of(&t).playing);
    }

    fn value(time: u32, param_id: clap_id, value: f64) -> Ev {
        let header = header::<clap_event_param_value>(time, CLAP_EVENT_PARAM_VALUE);
        Ev {
            value: clap_event_param_value {
                header,
                param_id,
                cookie: std::ptr::null_mut(),
                note_id: -1,
                port_index: -1,
                channel: -1,
                key: -1,
                value,
            },
        }
    }

    fn list_of(events: &[Ev]) -> clap_input_events {
        unsafe extern "C" fn size(list: *const clap_input_events) -> u32 {
            // SAFETY: `ctx` is the slice `list_of` was given, alive for the call.
            unsafe { &*(*list).ctx.cast::<&[Ev]>() }.len() as u32
        }
        unsafe extern "C" fn get(list: *const clap_input_events, index: u32) -> *const clap_event_header {
            // SAFETY: as in `size` (every variant starts with its header, so an event's address is its header's).
            unsafe { &*(*list).ctx.cast::<&[Ev]>() }.get(index as usize).map_or(std::ptr::null(), |e| (&raw const *e).cast())
        }
        // (Leaked: a few bytes a test, and the list then outlives every use of it.)
        let ctx: &'static mut &[Ev] = Box::leak(Box::new(unsafe { std::slice::from_raw_parts(events.as_ptr(), events.len()) }));
        clap_input_events { ctx: std::ptr::from_mut(ctx).cast(), size: Some(size), get: Some(get) }
    }

    fn peak(x: &[f32]) -> f32 {
        x.iter().fold(0.0, |p, v| p.max(v.abs()))
    }

    #[test]
    fn the_effect_plays_in_place_and_onto_one_channel() {
        let fx = Made::of(&KINDS[0], 64);
        // The same memory coming in and going out, as hosts do.
        let (mut left, mut right) = (vec![0.25f32; 64], vec![0.25f32; 64]);
        let mut both = [left.as_mut_ptr(), right.as_mut_ptr()];
        let mut same = both;
        for _ in 0..40 {
            left.fill(0.25);
            right.fill(0.25);
            assert_eq!(fx.process(64, Some(&mut both), &mut same, &[]), CLAP_PROCESS_CONTINUE);
        }
        assert!(peak(&left) > 0.1 && left != vec![0.25; 64], "the sound itself and the plate on it");
        // One channel in, one out.
        let (mut input, mut mono) = (vec![0.25f32; 64], vec![9.0f32; 64]);
        assert_eq!(fx.process(64, Some(&mut [input.as_mut_ptr()]), &mut [mono.as_mut_ptr()], &[]), CLAP_PROCESS_CONTINUE);
        assert!(peak(&mono) > 0.1 && peak(&mono) < 2.0);
        // A port without memory is refused, not read.
        assert_eq!(
            fx.process(64, Some(&mut both), &mut [std::ptr::null_mut(); 2], &[]),
            CLAP_PROCESS_CONTINUE,
            "channels without memory are passed by"
        );
        let none = clap_audio_buffer { data32: std::ptr::null_mut(), data64: std::ptr::null_mut(), channel_count: 2, latency: 0, constant_mask: 0 };
        // SAFETY: a port that says it has channels and has none must not be read.
        assert!(unsafe { Port::first(&raw const none, 1) }.is_err());
    }

    #[test]
    fn more_frames_than_promised_are_played_in_pieces_with_each_note_in_its_place() {
        let (small, large) = (Made::of(&KINDS[1], 64), Made::of(&KINDS[1], 1024));
        let play = |it: &Made| {
            let (mut left, mut right) = (vec![0.0f32; 1000], vec![0.0f32; 1000]);
            let status = it.process(1000, None, &mut [left.as_mut_ptr(), right.as_mut_ptr()], &[note(10, 60), note(700, 72)]);
            assert_eq!(status, CLAP_PROCESS_CONTINUE);
            left
        };
        let (pieces, whole) = (play(&small), play(&large));
        assert_eq!(peak(&whole[..10]), 0.0, "silent before the first note");
        assert!(peak(&whole[10..]) > 1e-4);
        assert!(pieces == whole, "the same sound, however the frames are cut");
    }

    #[test]
    fn values_arrive_with_a_block_with_none_and_between_blocks() {
        let fx = Made::of(&KINDS[0], 64);
        let (width, level) = (params::host_id("width"), params::host_id("level"));
        let read = |id| fx.shared().value(fx.shared().find(id).unwrap());
        let (mut left, mut right) = (vec![0.0f32; 64], vec![0.0f32; 64]);
        let mut out = [left.as_mut_ptr(), right.as_mut_ptr()];
        fx.process(64, None, &mut out, &[value(5, width, 0.25), value(6, 12_345, 1.0)]);
        assert_eq!(read(width), 0.25);
        // A call with no frames still brings its values.
        fx.process(0, None, &mut out, &[value(0, width, 0.5)]);
        assert_eq!(read(width), 0.5);
        // And a flush, which a host may send from its other thread.
        let list = list_of(&[value(0, level, -6.0), note(0, 60)]);
        // SAFETY: a live plugin and a list valid for the call.
        unsafe { params_flush(fx.0, &raw const list, std::ptr::null()) };
        assert_eq!(read(level), -6.0);
    }

    #[test]
    fn a_host_reads_and_types_values_as_text() {
        let fx = Made::of(&KINDS[0], 64);
        let material = params::host_id("material");
        let mut text = [0 as c_char; 32];
        // SAFETY: a live plugin, and buffers as long as they are said to be.
        unsafe {
            assert!(params_value_to_text(fx.0, material, 3.0, text.as_mut_ptr(), text.len() as u32));
            assert_eq!(CStr::from_ptr(text.as_ptr()), c"glass");
            let mut value = -1.0;
            assert!(params_text_to_value(fx.0, material, c"Steel".as_ptr(), &raw mut value));
            assert_eq!(value, 4.0);
            assert!(!params_text_to_value(fx.0, material, c"no such stuff".as_ptr(), &raw mut value));
            assert!(!params_value_to_text(fx.0, 12_345, 0.0, text.as_mut_ptr(), text.len() as u32));
            let mut info = std::mem::zeroed::<clap_param_info>();
            assert!(!params_get_info(fx.0, params_count(fx.0), &raw mut info));
            assert!(params_get_info(fx.0, 0, &raw mut info));
            assert_eq!(CStr::from_ptr(info.name.as_ptr()), c"level");
        }
    }

    #[test]
    fn a_host_is_refused_what_is_not_there() {
        // SAFETY: the library's own entry functions, called as a host calls them.
        unsafe {
            assert!(entry_get_factory(c"clap.no-such-factory".as_ptr()).is_null() && entry_get_factory(std::ptr::null()).is_null());
            assert!(!entry_get_factory(CLAP_PLUGIN_FACTORY_ID.as_ptr()).is_null());
            assert!(factory_create(&raw const FACTORY, &raw const HOST, c"audio.tangents.no-such".as_ptr()).is_null());
            assert!(factory_create(&raw const FACTORY, std::ptr::null(), KINDS[0].clap_id.as_ptr()).is_null());
            assert!(factory_descriptor(&raw const FACTORY, factory_count(&raw const FACTORY)).is_null());
            assert!(plugin_get_extension(std::ptr::null(), c"clap.latency".as_ptr()).is_null());
            assert!(!plugin_get_extension(std::ptr::null(), c"clap.gui".as_ptr()).is_null(), "its window is there to ask for");
            assert_eq!(plugin_process(std::ptr::null(), std::ptr::null()), CLAP_PROCESS_ERROR);
        }
        let instrument = Made::of(&KINDS[1], 64);
        // SAFETY: a live plugin.
        unsafe {
            assert_eq!((audio_ports_count(instrument.0, true), audio_ports_count(instrument.0, false)), (0, 1));
            assert!(!plugin_activate(instrument.0, f64::NAN, 1, 64) && !plugin_activate(instrument.0, 48_000.0, 1, 0));
        }
    }

    #[test]
    fn text_is_cut_to_fit_with_its_ending_zero() {
        let read = |buf: &[c_char]| buf.iter().map(|c| c.to_ne_bytes()[0]).collect::<Vec<u8>>();
        let mut buf = [c_char::from_ne_bytes(*b"x"); 6];
        put(&mut buf, "plate");
        assert_eq!(read(&buf), b"plate\0");
        put(&mut buf, "longer than that");
        assert_eq!(read(&buf), b"longe\0");
        // (Never half a character.)
        put(&mut buf, "abcdé");
        assert_eq!(read(&buf)[..5], *b"abcd\0");
        put(&mut buf[..0], "nothing");
    }

    #[test]
    fn there_is_a_descriptor_for_each_kind() {
        for (kind, desc) in KINDS.iter().zip(&DESCRIPTORS) {
            // SAFETY: the descriptor's id is the kind's own static string.
            assert_eq!(unsafe { CStr::from_ptr(desc.id) }, kind.clap_id);
        }
        assert!(VERSION.to_bytes().first().is_some_and(u8::is_ascii_digit));
    }

    /// The host's list for events going out, as a list of what was pushed: the event's type,
    /// its parameter and (a value's) value.
    fn out_list(into: &mut Vec<(u16, clap_id, f64)>) -> clap_output_events {
        unsafe extern "C" fn push(list: *const clap_output_events, event: *const clap_event_header) -> bool {
            // SAFETY: `ctx` is the list `out_list` was given, alive for the call; the event is
            // whole, and its type says which it is.
            unsafe {
                let into = &mut *(*list).ctx.cast::<Vec<(u16, clap_id, f64)>>();
                let header = &*event;
                match header.type_ {
                    CLAP_EVENT_PARAM_VALUE => {
                        let e = &*event.cast::<clap_event_param_value>();
                        into.push((header.type_, e.param_id, e.value));
                    }
                    _ => into.push((header.type_, (*event.cast::<clap_event_param_gesture>()).param_id, 0.0)),
                }
            }
            true
        }
        clap_output_events { ctx: std::ptr::from_mut(into).cast(), try_push: Some(push) }
    }

    #[test]
    fn what_the_window_sets_is_told_to_the_host_as_one_gesture() {
        let fx = Made::of(&KINDS[0], 64);
        // SAFETY: alive until `fx` is dropped.
        let hands = &unsafe { instance(fx.0) }.unwrap().hands;
        use tangents::plugin_window::Link;
        hands.hold("pickup1_x", true);
        hands.set("pickup1_x", 0.75);
        hands.hold("pickup1_x", false);
        let id = params::host_id("pickup1_x");
        let mut told = Vec::new();
        let (none, out) = (list_of(&[]), out_list(&mut told));
        // SAFETY: a live plugin and both of a host's lists, alive for the call.
        unsafe { params_flush(fx.0, &raw const none, &raw const out) };
        assert_eq!(told, [(CLAP_EVENT_PARAM_GESTURE_BEGIN, id, 0.0), (CLAP_EVENT_PARAM_VALUE, id, 0.75), (CLAP_EVENT_PARAM_GESTURE_END, id, 0.0)]);
        let mut value = 0.0;
        // SAFETY: a live plugin and room for one number.
        assert!(unsafe { params_get_value(fx.0, id, &raw mut value) } && value == 0.75, "and the host reads the same");
    }

    #[test]
    fn a_knock_in_the_window_sounds_at_the_next_block() {
        use soundcraft_dsp::plugins::contraption::hand;
        use tangents::plugin_window::Link;
        let instrument = Made::of(&KINDS[1], 64);
        // SAFETY: alive until `instrument` is dropped.
        let hands = &unsafe { instance(instrument.0) }.unwrap().hands;
        let (mut left, mut right) = (vec![0.0f32; 64], vec![0.0f32; 64]);
        let mut both = [left.as_mut_ptr(), right.as_mut_ptr()];
        instrument.process(64, None, &mut both, &[]);
        assert_eq!(peak(&left), 0.0);
        for (controller, value) in [(hand::WITH, 0), (hand::BODY, 0), (hand::X, 40), (hand::Y, 80), (hand::HARD, 120), (hand::KNOCK, 1)] {
            hands.control(controller, value);
        }
        let mut loudest = 0.0f32;
        for _ in 0..40 {
            instrument.process(64, None, &mut both, &[]);
            loudest = loudest.max(peak(&left));
        }
        assert!(loudest > 1e-3, "the plate was struck: {loudest}");
        assert!(hands.sounds().is_some(), "and the window sees what the device does");
    }

    #[test]
    fn the_window_is_embedded_only_and_sized_in_the_hosts_units() {
        use clap_sys::ext::gui::{CLAP_WINDOW_API_WAYLAND, clap_window, clap_window_handle};
        use tangents::plugin_window::{LEAST, SIZE};
        let fx = Made::of(&KINDS[0], 64);
        let Some(api) = [c"cocoa", c"win32", c"x11"].into_iter().find(|api| {
            // SAFETY: a live plugin and a zero-ended name.
            unsafe { gui::GUI.is_api_supported.unwrap()(fx.0, api.as_ptr(), false) }
        }) else {
            panic!("no kind of window is taken on this system");
        };
        let g = &gui::GUI;
        let size = || {
            let (mut w, mut h) = (0u32, 0u32);
            // SAFETY: a live plugin and room for two numbers.
            assert!(unsafe { g.get_size.unwrap()(fx.0, &raw mut w, &raw mut h) });
            (w, h)
        };
        // SAFETY: a live plugin, the calls of `clap.gui` as a host makes them on one thread;
        // no window is ever opened (there is no parent to open it in).
        unsafe {
            assert!(!g.is_api_supported.unwrap()(fx.0, api.as_ptr(), true), "not floating");
            assert!(!g.is_api_supported.unwrap()(fx.0, CLAP_WINDOW_API_WAYLAND.as_ptr(), false));
            assert!(!g.create.unwrap()(fx.0, api.as_ptr(), true));
            // Not before it was made, and not in another kind of window.
            let parent = clap_window { api: api.as_ptr(), specific: clap_window_handle { ptr: std::ptr::null_mut() } };
            assert!(!g.set_parent.unwrap()(fx.0, &raw const parent));
            assert!(g.create.unwrap()(fx.0, api.as_ptr(), false));
            let other = clap_window { api: CLAP_WINDOW_API_WAYLAND.as_ptr(), specific: clap_window_handle { ptr: std::ptr::null_mut() } };
            assert!(!g.set_parent.unwrap()(fx.0, &raw const other));
            assert!(!g.set_parent.unwrap()(fx.0, std::ptr::null()));
        }
        assert_eq!(size(), (SIZE.0 as u32, SIZE.1 as u32));
        // SAFETY: as above.
        let scaled = unsafe { g.set_scale.unwrap()(fx.0, 2.0) };
        if scaled {
            assert_eq!(size(), (2 * SIZE.0 as u32, 2 * SIZE.1 as u32), "in pixels where the host counts in them");
        }
        let k = if scaled { 2 } else { 1 };
        let (mut w, mut h) = (10u32, 5000u32);
        // SAFETY: as above, with room for two numbers.
        unsafe {
            assert!(g.adjust_size.unwrap()(fx.0, &raw mut w, &raw mut h));
            assert_eq!((w, h), (k * LEAST.0 as u32, 5000), "no smaller than it is of use");
            assert!(g.set_size.unwrap()(fx.0, k * 1300, k * 900));
        }
        assert_eq!(size(), (k * 1300, k * 900));
        // SAFETY: alive until `fx` is dropped.
        use tangents::plugin_window::Link;
        assert_eq!(unsafe { instance(fx.0) }.unwrap().hands.room(), Some((1300.0, 900.0)), "the window is told, in points");
        // SAFETY: as above.
        unsafe { g.destroy.unwrap()(fx.0) };
    }

    #[test]
    fn the_window_asks_the_host_to_come_for_what_it_set() {
        use std::sync::atomic::{AtomicU32, Ordering};
        use tangents::plugin_window::Link;
        static ASKED: AtomicU32 = AtomicU32::new(0);
        unsafe extern "C" fn request_flush(_host: *const clap_host) {
            ASKED.fetch_add(1, Ordering::Relaxed);
        }
        static HOST_PARAMS: clap_host_params = clap_host_params { rescan: None, clear: None, request_flush: Some(request_flush) };
        unsafe extern "C" fn get_extension(_host: *const clap_host, id: *const c_char) -> *const c_void {
            // SAFETY: the plugin passes a zero-ended name.
            if unsafe { named(id, CLAP_EXT_PARAMS) } { (&raw const HOST_PARAMS).cast() } else { std::ptr::null() }
        }
        static ASKING: clap_host = clap_host {
            clap_version: CLAP_VERSION,
            host_data: std::ptr::null_mut(),
            name: c"test".as_ptr(),
            vendor: c"".as_ptr(),
            url: c"".as_ptr(),
            version: c"0".as_ptr(),
            get_extension: Some(get_extension),
            request_restart: None,
            request_process: None,
            request_callback: None,
        };
        // SAFETY: the factory's and the plugin's own functions, called as a host calls them.
        let plugin = unsafe { factory_create(&raw const FACTORY, &raw const ASKING, KINDS[0].clap_id.as_ptr()) };
        assert!(!plugin.is_null() && unsafe { plugin_init(plugin) });
        // SAFETY: alive until it is destroyed below.
        let hands = Arc::clone(&unsafe { instance(plugin) }.unwrap().hands);
        hands.set("size", 1.0);
        assert_eq!(ASKED.load(Ordering::Relaxed), 1);
        // A window slow to close after its plugin is gone finds nobody to ask.
        // SAFETY: destroyed once.
        unsafe { plugin_destroy(plugin) };
        hands.set("size", 2.0);
        assert_eq!(ASKED.load(Ordering::Relaxed), 1);
    }
}
