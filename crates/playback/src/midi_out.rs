//! tangents fork: sending tracks' events to MIDI output ports.
//!
//! The audio thread puts what each sending track's instrument is told into the track's ring
//! (`soundcraft_mix::MidiOut`), stamped with when the block is heard. [`MidiSender`] runs a
//! thread of its own that takes them out about every millisecond, puts them in time order, gives
//! each the port and channel of its track ([`OutRoute`], applied here so several tracks can share
//! a port and a channel) and sends it when it is due. Jitter is that of the thread's sleep: about
//! a millisecond on a desktop system; an event that is already late goes at once.
//!
//! The sender remembers the notes it left sounding, per track: they are ended (note-off, then
//! All Notes Off on each port and channel the track used) when playback stops
//! ([`MidiSender::release_all`]), when a track stops sending or moves to another port or
//! channel, and when the sender goes. Nothing is left hanging on a device. A port that fails
//! is let go of (it is gone: nothing can be sent to it), its notes forgotten.
//!
//! What is sent where is the [`Sink`]'s business: [`PortSink`] opens the system's output
//! ports (midir) when a track first sends to one, and only the ports the app enables; tests use
//! a sink that records.

use crate::clock;
use soundcraft_mix::MidiOut;
use soundcraft_model::TrackId;
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread::JoinHandle;
use std::time::Duration;

/// How often the sender looks for events.
const TICK: Duration = Duration::from_millis(1);

/// Where a track's events go: an output port by name and a channel 1–16, and the notes that
/// change on the way (a drum kit of the app's own to the General MIDI notes): (from, to).
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct OutRoute {
    pub port: String,
    pub channel: u8,
    pub notes: Vec<(u8, u8)>,
    /// After each NRPN value, select the null parameter (99 and 98 at 127), for devices that
    /// want it; off, an NRPN whose selection is already the device's skips 99 and 98.
    pub nrpn_null: bool,
}

impl OutRoute {
    /// `m` as it goes out on this route: its channel, its note mapped.
    fn message(&self, m: [u8; 3]) -> [u8; 3] {
        let note = if matches!(m[0] & 0xF0, 0x80 | 0x90 | 0xA0) { self.notes.iter().find(|n| n.0 == m[1]).map_or(m[1], |n| n.1) } else { m[1] };
        [(m[0] & 0xF0) | (self.channel.clamp(1, 16) - 1), note, m[2]]
    }

    /// Two routes that sound on the same device channel.
    fn same_place(&self, other: &OutRoute) -> bool {
        self.port == other.port && self.channel == other.channel
    }
}

/// Something that sends MIDI bytes to a named port.
pub trait Sink: Send {
    /// Sends `bytes` to `port`. An error: the port is not there (any more) or refused them.
    fn send(&mut self, port: &str, bytes: &[u8]) -> Result<(), String>;
}

struct Shared {
    out: Arc<MidiOut>,
    routes: Mutex<HashMap<TrackId, OutRoute>>,
    sink: Mutex<Box<dyn Sink>>,
    state: Mutex<State>,
    quit: AtomicBool,
}

#[derive(Default)]
struct State {
    /// Events taken from the rings, not sent yet: (heard at ns, order taken, track, message).
    pending: Vec<(u64, u64, TrackId, [u8; 3])>,
    taken: u64,
    /// The notes each track left sounding, where.
    held: HashMap<TrackId, Vec<(OutRoute, u8)>>,
    /// The last problem, for the app to show.
    trouble: Option<String>,
    /// The NRPN selected on each port and channel (99, 98), as last sent: a value for the same
    /// parameter needs no selection again.
    selected: HashMap<(String, u8), (Option<u8>, Option<u8>)>,
    /// Messages sent to each port so far (for the app's activity light).
    sent: HashMap<String, u32>,
}

impl State {
    /// Whether `msg` (as it goes out on `r`) is a selection the device has already.
    fn redundant(&mut self, r: &OutRoute, msg: [u8; 3]) -> bool {
        if msg[0] & 0xF0 != 0xB0 {
            return false;
        }
        let sel = self.selected.entry((r.port.clone(), r.channel)).or_default();
        match msg[1] {
            99 if !r.nrpn_null && sel.0 == Some(msg[2]) => true,
            98 if !r.nrpn_null && sel.1 == Some(msg[2]) => true,
            99 => {
                sel.0 = Some(msg[2]);
                false
            }
            98 => {
                sel.1 = Some(msg[2]);
                false
            }
            // An RPN selected: data entry means something else now.
            100 | 101 => {
                *sel = (None, None);
                false
            }
            _ => false,
        }
    }
}

/// Sends one message of track `t` on its route: notes kept track of, a selection the device
/// has skipped, and the null selection after an NRPN value when the route asks for it (`then`:
/// the message after this one, if it is the same track's).
fn send_one(st: &mut State, sink: &mut Box<dyn Sink>, t: TrackId, r: &OutRoute, m: [u8; 3], then: Option<[u8; 3]>) {
    let msg = r.message(m);
    let held = st.held.entry(t).or_default();
    match m[0] & 0xF0 {
        0x90 if m[2] > 0 => held.push((r.clone(), msg[1])),
        0x80 | 0x90 => {
            if let Some(i) = held.iter().position(|h| h.0.same_place(r) && h.1 == msg[1]) {
                held.remove(i);
            }
        }
        0xB0 if m[1] == 123 || m[1] == 120 => held.retain(|h| !h.0.same_place(r)),
        _ => {}
    }
    if st.redundant(r, msg) {
        return;
    }
    let mut out = vec![msg];
    // The value is complete: data entry LSB, or MSB with no LSB after it.
    let value_done = msg[0] & 0xF0 == 0xB0 && (msg[1] == 38 || (msg[1] == 6 && !then.is_some_and(|n| n[0] & 0xF0 == 0xB0 && n[1] == 38)));
    if r.nrpn_null && value_done {
        out.push([msg[0], 99, 127]);
        out.push([msg[0], 98, 127]);
    }
    for b in out {
        match st.sent.get_mut(&r.port) {
            Some(n) => *n = n.wrapping_add(1),
            None => {
                st.sent.insert(r.port.clone(), 1);
            }
        }
        if let Err(e) = sink.send(&r.port, &b) {
            // The port is gone: what it held is gone with it.
            for h in st.held.values_mut() {
                h.retain(|x| x.0.port != r.port);
            }
            st.selected.retain(|k, _| k.0 != r.port);
            st.trouble = Some(format!("{}: {e}", r.port));
            return;
        }
    }
}

impl Shared {
    fn sink(&self) -> std::sync::MutexGuard<'_, Box<dyn Sink>> {
        self.sink.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn state(&self) -> std::sync::MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Takes the rings' events, and sends what is due by `now` (ns).
    fn step(&self, now: u64) {
        let mut st = self.state();
        let st = &mut *st;
        self.out.drain(|t, ns, m| {
            st.pending.push((ns, st.taken, t, m));
            st.taken = st.taken.wrapping_add(1);
        });
        if st.pending.is_empty() {
            return;
        }
        st.pending.sort_by_key(|e| (e.0, e.1));
        let due = st.pending.iter().take_while(|e| e.0 <= now).count();
        let routes = self.routes.lock().unwrap_or_else(PoisonError::into_inner).clone();
        let mut sink = self.sink();
        let batch: Vec<(u64, u64, TrackId, [u8; 3])> = st.pending.drain(..due).collect();
        for (i, (_, _, t, m)) in batch.iter().enumerate() {
            let Some(r) = routes.get(t) else { continue };
            let then = batch.get(i + 1).filter(|n| n.2 == *t).map(|n| n.3);
            send_one(st, &mut sink, *t, r, *m, then);
        }
    }

    /// Sends `msgs` of track `t` now, on its route (nothing when it has none).
    fn send_now(&self, t: TrackId, msgs: &[[u8; 3]]) {
        let Some(r) = self.routes.lock().unwrap_or_else(PoisonError::into_inner).get(&t).cloned() else { return };
        let mut st = self.state();
        let mut sink = self.sink();
        for (i, m) in msgs.iter().enumerate() {
            send_one(&mut st, &mut sink, t, &r, *m, msgs.get(i + 1).copied());
        }
    }

    /// Ends the notes the tracks `which` picks left sounding, and drops their events not sent
    /// yet.
    fn release(&self, which: impl Fn(TrackId) -> bool) {
        let mut st = self.state();
        st.pending.retain(|e| !which(e.2));
        let gone: Vec<TrackId> = st.held.keys().copied().filter(|t| which(*t)).collect();
        let mut sink = self.sink();
        for t in gone {
            let Some(held) = st.held.remove(&t) else { continue };
            let mut used: Vec<OutRoute> = Vec::new();
            for (r, note) in held {
                let _ = sink.send(&r.port, &[0x80 | (r.channel.clamp(1, 16) - 1), note, 0]);
                if !used.iter().any(|u| u.same_place(&r)) {
                    used.push(r);
                }
            }
            for r in used {
                let _ = sink.send(&r.port, &[0xB0 | (r.channel.clamp(1, 16) - 1), 123, 0]);
            }
        }
    }
}

/// Sends the tracks' events (see the module text). Dropping it ends what is sounding.
pub struct MidiSender {
    shared: Arc<Shared>,
    thread: Option<JoinHandle<()>>,
}

impl MidiSender {
    /// A sender of `out`'s events through `sink`, on a thread of its own.
    pub fn start(out: Arc<MidiOut>, sink: Box<dyn Sink>) -> MidiSender {
        let shared =
            Arc::new(Shared { out, routes: Mutex::default(), sink: Mutex::new(sink), state: Mutex::default(), quit: AtomicBool::new(false) });
        let s = Arc::clone(&shared);
        let thread = std::thread::Builder::new()
            .name("tangents midi out".into())
            .spawn(move || {
                while !s.quit.load(Ordering::Acquire) {
                    s.step(clock::now_ns());
                    std::thread::sleep(TICK);
                }
            })
            .ok();
        MidiSender { shared, thread }
    }

    /// A sender without a thread: [`Self::step`] sends (tests).
    pub fn manual(out: Arc<MidiOut>, sink: Box<dyn Sink>) -> MidiSender {
        let shared =
            Arc::new(Shared { out, routes: Mutex::default(), sink: Mutex::new(sink), state: Mutex::default(), quit: AtomicBool::new(false) });
        MidiSender { shared, thread: None }
    }

    /// Sends what is due by `now` (ns on [`clock::now_ns`]'s clock).
    pub fn step(&self, now: u64) {
        self.shared.step(now);
    }

    /// Where each sending track's events go from now on. A track that no longer sends, or now
    /// sends elsewhere, first ends the notes it left sounding.
    pub fn set_routes(&self, routes: HashMap<TrackId, OutRoute>) {
        let old = self.shared.routes.lock().unwrap_or_else(PoisonError::into_inner).clone();
        let changed: Vec<TrackId> = old.iter().filter(|(t, r)| routes.get(t) != Some(*r)).map(|(t, _)| *t).collect();
        if !changed.is_empty() {
            self.shared.release(|t| changed.contains(&t));
        }
        *self.shared.routes.lock().unwrap_or_else(PoisonError::into_inner) = routes;
    }

    /// Ends every note left sounding (playback stopped, a panic).
    pub fn release_all(&self) {
        self.shared.release(|_| true);
    }

    /// Sends `msgs` for track `t` at once on its route (a device parameter moved by hand),
    /// among the timeline's events. Channel 0: the route gives the channel.
    pub fn send_now(&self, t: TrackId, msgs: &[[u8; 3]]) {
        self.shared.send_now(t, msgs);
    }

    /// Messages sent to `port` so far (it changes while the port is busy: an activity light).
    pub fn activity(&self, port: &str) -> u32 {
        self.shared.state().sent.get(port).copied().unwrap_or(0)
    }

    /// The last problem sending, once.
    pub fn take_trouble(&self) -> Option<String> {
        self.shared.state().trouble.take()
    }
}

impl Drop for MidiSender {
    fn drop(&mut self) {
        self.shared.quit.store(true, Ordering::Release);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
        self.shared.release(|_| true);
    }
}

/// The system's MIDI output ports by name, as they are now (opens no port).
pub fn output_ports() -> Result<Vec<String>, String> {
    backend::ports()
}

/// The system's output ports, opened when a track first sends to one of the ports the app
/// enabled ([`PortSink::set_enabled`]); a disabled or missing port refuses.
#[derive(Default)]
pub struct PortSink {
    enabled: Arc<Mutex<Vec<String>>>,
    open: backend::Connections,
}

impl PortSink {
    pub fn new() -> PortSink {
        PortSink::default()
    }

    /// The list of enabled ports, shared: changing it takes effect at the next send (a port
    /// taken off is closed then).
    pub fn enabled(&self) -> Arc<Mutex<Vec<String>>> {
        Arc::clone(&self.enabled)
    }
}

impl Sink for PortSink {
    fn send(&mut self, port: &str, bytes: &[u8]) -> Result<(), String> {
        let enabled = self.enabled.lock().unwrap_or_else(PoisonError::into_inner).clone();
        self.open.retain(&enabled);
        if !enabled.iter().any(|e| e == port) {
            return Err("not enabled".into());
        }
        self.open.send(port, bytes)
    }
}

#[cfg(any(target_os = "linux", target_os = "macos", target_os = "windows"))]
mod backend {
    use midir::{MidiOutput, MidiOutputConnection};
    use std::collections::HashMap;
    use std::panic::{AssertUnwindSafe, catch_unwind};

    const CLIENT: &str = "tangents";

    pub(super) fn ports() -> Result<Vec<String>, String> {
        catch_unwind(|| {
            let out = MidiOutput::new(CLIENT).map_err(|e| format!("MIDI is not available: {e}"))?;
            Ok(out.ports().iter().filter_map(|p| out.port_name(p).ok()).collect())
        })
        .unwrap_or_else(|_| Err("MIDI is not available".into()))
    }

    #[derive(Default)]
    pub(super) struct Connections {
        open: HashMap<String, MidiOutputConnection>,
    }

    impl Connections {
        /// Closes the connections to ports not in `enabled`.
        pub(super) fn retain(&mut self, enabled: &[String]) {
            self.open.retain(|name, _| enabled.contains(name));
        }

        pub(super) fn send(&mut self, port: &str, bytes: &[u8]) -> Result<(), String> {
            if !self.open.contains_key(port) {
                let c = catch_unwind(|| {
                    let out = MidiOutput::new(CLIENT).map_err(|e| e.to_string())?;
                    let p = out.ports().into_iter().find(|p| out.port_name(p).is_ok_and(|n| n == port)).ok_or("not connected")?;
                    out.connect(&p, CLIENT).map_err(|e| e.to_string())
                })
                .unwrap_or_else(|_| Err("MIDI failed".to_string()))?;
                self.open.insert(port.to_string(), c);
            }
            let Some(c) = self.open.get_mut(port) else { return Err("not connected".into()) };
            let r = catch_unwind(AssertUnwindSafe(|| c.send(bytes).map_err(|e| e.to_string()))).unwrap_or_else(|_| Err("MIDI failed".into()));
            if r.is_err() {
                self.open.remove(port);
            }
            r
        }
    }
}

#[cfg(not(any(target_os = "linux", target_os = "macos", target_os = "windows")))]
mod backend {
    pub(super) fn ports() -> Result<Vec<String>, String> {
        Err("MIDI devices are not supported on this system yet".to_string())
    }

    #[derive(Default)]
    pub(super) struct Connections;

    impl Connections {
        pub(super) fn retain(&mut self, _enabled: &[String]) {}

        pub(super) fn send(&mut self, _port: &str, _bytes: &[u8]) -> Result<(), String> {
            Err("MIDI devices are not supported on this system yet".to_string())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use soundcraft_mix::OutFlags;

    /// Records what it is sent, and refuses ports named "gone".
    #[derive(Clone, Default)]
    struct Log(Arc<Mutex<Vec<(String, Vec<u8>)>>>);

    impl Sink for Log {
        fn send(&mut self, port: &str, bytes: &[u8]) -> Result<(), String> {
            if port == "gone" {
                return Err("not connected".into());
            }
            self.0.lock().unwrap().push((port.to_string(), bytes.to_vec()));
            Ok(())
        }
    }

    fn take(log: &Log) -> Vec<(String, Vec<u8>)> {
        std::mem::take(&mut *log.0.lock().unwrap())
    }

    fn route(port: &str, channel: u8) -> OutRoute {
        OutRoute { port: port.into(), channel, notes: Vec::new(), nrpn_null: false }
    }

    #[test]
    fn a_drum_kits_notes_go_out_as_general_midi() {
        let out = Arc::new(MidiOut::new());
        let t = TrackId(3);
        assert!(out.set(t, Some(OutFlags { send: true, internal: true })));
        let log = Log::default();
        let s = MidiSender::manual(Arc::clone(&out), Box::new(log.clone()));
        s.set_routes(HashMap::from([(t, OutRoute { port: "kit".into(), channel: 10, notes: vec![(31, 37)], nrpn_null: false })]));
        push(&out, t, 0, [0x90, 31, 100]);
        push(&out, t, 1, [0x80, 31, 0]);
        push(&out, t, 2, [0x90, 36, 100]);
        s.step(10);
        assert_eq!(take(&log).into_iter().map(|e| e.1).collect::<Vec<_>>(), vec![vec![0x99, 37, 100], vec![0x89, 37, 0], vec![0x99, 36, 100]]);
        s.release_all();
        assert_eq!(
            take(&log).into_iter().map(|e| e.1).collect::<Vec<_>>(),
            vec![vec![0x89, 36, 0], vec![0xB9, 123, 0]],
            "only the kick was still held"
        );
    }

    /// The audio thread fills the rings as it renders; here by hand.
    fn push(out: &MidiOut, t: TrackId, ns: u64, m: [u8; 3]) {
        out.push(t, ns, m);
    }

    #[test]
    fn events_go_in_time_order_on_their_tracks_channels_when_due() {
        let out = Arc::new(MidiOut::new());
        let (a, b) = (TrackId(1), TrackId(2));
        for t in [a, b] {
            assert!(out.set(t, Some(OutFlags { send: true, internal: true })));
        }
        let log = Log::default();
        let s = MidiSender::manual(Arc::clone(&out), Box::new(log.clone()));
        // Two tracks share a port and a channel; a third route on another channel.
        s.set_routes(HashMap::from([(a, route("synth", 3)), (b, route("synth", 3))]));
        push(&out, a, 2_000, [0x90, 60, 100]);
        push(&out, b, 1_000, [0x90, 36, 90]);
        push(&out, a, 3_000, [0x80, 60, 0]);
        s.step(1_500);
        assert_eq!(take(&log), vec![("synth".to_string(), vec![0x92, 36, 90])], "only what is due, on channel 3");
        s.step(10_000);
        assert_eq!(take(&log), vec![("synth".to_string(), vec![0x92, 60, 100]), ("synth".to_string(), vec![0x82, 60, 0])], "in time order");
        // A held note ends when playback stops: its note-off, then All Notes Off.
        s.release_all();
        assert_eq!(take(&log), vec![("synth".to_string(), vec![0x82, 36, 0]), ("synth".to_string(), vec![0xB2, 123, 0])]);
    }

    #[test]
    fn a_track_that_stops_sending_or_moves_ends_its_notes_and_a_lost_port_lets_go() {
        let out = Arc::new(MidiOut::new());
        let t = TrackId(5);
        assert!(out.set(t, Some(OutFlags { send: true, internal: false })));
        let log = Log::default();
        let s = MidiSender::manual(Arc::clone(&out), Box::new(log.clone()));
        s.set_routes(HashMap::from([(t, route("a", 1))]));
        push(&out, t, 0, [0x90, 60, 100]);
        push(&out, t, 50, [0x90, 64, 100]);
        s.step(10);
        assert_eq!(take(&log).len(), 1);
        // Moved to another channel: the note it left ends where it sounds; what was not sent
        // yet is dropped.
        s.set_routes(HashMap::from([(t, route("a", 2))]));
        assert_eq!(take(&log), vec![("a".to_string(), vec![0x80, 60, 0]), ("a".to_string(), vec![0xB0, 123, 0])]);
        s.step(100);
        assert!(take(&log).is_empty(), "the event of the old route was dropped");
        // Off: nothing more is sent.
        s.set_routes(HashMap::new());
        push(&out, t, 200, [0x90, 1, 1]);
        s.step(300);
        assert!(take(&log).is_empty());
        // A port that is gone: trouble, nothing held there.
        s.set_routes(HashMap::from([(t, route("gone", 1))]));
        push(&out, t, 400, [0x90, 1, 1]);
        s.step(500);
        assert!(s.take_trouble().is_some_and(|e| e.contains("gone")));
        s.release_all();
        assert!(take(&log).is_empty(), "no note-off to a port that is gone");
    }

    #[test]
    fn dropping_the_sender_ends_what_sounds() {
        let out = Arc::new(MidiOut::new());
        let t = TrackId(9);
        assert!(out.set(t, Some(OutFlags { send: true, internal: true })));
        let log = Log::default();
        let s = MidiSender::manual(Arc::clone(&out), Box::new(log.clone()));
        s.set_routes(HashMap::from([(t, route("p", 16))]));
        push(&out, t, 0, [0x90, 70, 1]);
        s.step(1);
        drop(s);
        assert_eq!(
            take(&log),
            vec![("p".to_string(), vec![0x9F, 70, 1]), ("p".to_string(), vec![0x8F, 70, 0]), ("p".to_string(), vec![0xBF, 123, 0])]
        );
    }

    /// tangents fork: device parameters. An NRPN goes 99, 98, 6, 38 on the track's channel; the
    /// next value of the same parameter skips the selection the device already has, another
    /// parameter (or another track's, on the same channel) selects again; hand moves and the
    /// timeline's share that state; with the null reset, each value ends with 99 and 98 at 127.
    #[test]
    fn nrpn_values_select_once_per_parameter_and_the_null_reset_follows_each() {
        let out = Arc::new(MidiOut::new());
        let (a, b) = (TrackId(1), TrackId(2));
        for t in [a, b] {
            assert!(out.set(t, Some(OutFlags { send: true, internal: true })));
        }
        let log = Log::default();
        let s = MidiSender::manual(Arc::clone(&out), Box::new(log.clone()));
        s.set_routes(HashMap::from([(a, route("synth", 2)), (b, route("synth", 2))]));
        let nrpn = |m: u8, l: u8, v: u16| [[0xB0, 99, m], [0xB0, 98, l], [0xB0, 6, (v >> 7) as u8], [0xB0, 38, (v & 127) as u8]];
        let bytes = |log: &Log| take(log).into_iter().map(|e| (e.1[1], e.1[2])).collect::<Vec<_>>();
        // By hand: all four, on channel 2.
        s.send_now(a, &nrpn(3, 96, 8192));
        let sent = take(&log);
        assert!(sent.iter().all(|e| e.0 == "synth" && e.1[0] == 0xB1), "{sent:?}");
        assert_eq!(sent.iter().map(|e| e.1[1]).collect::<Vec<_>>(), [99, 98, 6, 38]);
        // The timeline, the same parameter: only the value.
        for m in nrpn(3, 96, 100) {
            push(&out, a, 10, m);
        }
        // The other track, another parameter on the same channel, then the first again.
        for m in nrpn(3, 95, 3) {
            push(&out, b, 20, m);
        }
        for m in nrpn(3, 96, 200) {
            push(&out, a, 30, m);
        }
        s.step(100);
        assert_eq!(bytes(&log), [(6, 0), (38, 100), (98, 95), (6, 0), (38, 3), (98, 96), (6, 1), (38, 72)]);
        // 7-bit data entry only (no 38), and a CC pair: as they are.
        s.send_now(a, &[[0xB0, 99, 3], [0xB0, 98, 96], [0xB0, 6, 9], [0xB0, 9, 64], [0xB0, 41, 5]]);
        assert_eq!(bytes(&log), [(6, 9), (9, 64), (41, 5)]);
        // An RPN in between: the NRPN is selected again.
        s.send_now(a, &[[0xB0, 101, 0], [0xB0, 100, 0], [0xB0, 6, 2]]);
        s.send_now(a, &[[0xB0, 99, 3], [0xB0, 98, 96], [0xB0, 6, 9]]);
        assert_eq!(bytes(&log), [(101, 0), (100, 0), (6, 2), (99, 3), (98, 96), (6, 9)]);
        // The null reset: every selection sent, and the null after each whole value.
        s.set_routes(HashMap::from([(a, OutRoute { nrpn_null: true, ..route("synth", 2) })]));
        s.send_now(a, &nrpn(3, 96, 5));
        s.send_now(a, &[[0xB0, 99, 3], [0xB0, 98, 96], [0xB0, 6, 9]]);
        assert_eq!(bytes(&log), [(99, 3), (98, 96), (6, 0), (38, 5), (99, 127), (98, 127), (99, 3), (98, 96), (6, 9), (99, 127), (98, 127)]);
        // A track with no route: nothing.
        s.send_now(TrackId(9), &nrpn(1, 1, 1));
        assert!(take(&log).is_empty());
    }
}
