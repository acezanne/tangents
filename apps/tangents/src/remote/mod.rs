//! The phone and tablet performance controller: a small web server that hands phones on the same
//! network a page with the performance panel's pads and sliders, and takes their moves back.
//!
//! # Safety first
//!
//! - It runs only while switched on (the "phone" LED in the panel's header; off at every start)
//!   and stops when switched off or on quit.
//! - It listens on the computer's LAN address only (not on every interface), and only if that
//!   address is a private one (10/8, 172.16/12, 192.168/16, IPv4 link-local, IPv6 unique-local;
//!   loopback for the tests): never a public address (see [`lan_address`]).
//!   Connections from other than private, link-local or loopback addresses are dropped unread.
//! - Each start draws a new random token (128 bits from the OS) and the link carries it:
//!   `http://<address>:<port>/<token>`. There are two routes (a third with the secure link, see
//!   below), the page (`/<token>`) and its
//!   WebSocket (`/<token>/ws`); everything else, a wrong token included, gets an empty 404. The
//!   `Host` header must be the server's address (no DNS rebinding), the WebSocket's `Origin` the
//!   page's own (no other site's page can connect), and no CORS header is ever sent. The page
//!   is served with a strict content security policy: nothing loads from anywhere.
//! - No files are read and nothing but the panel's controls, an open recording helper and the mobile
//!   canvas is reachable: a device can set the value of a control that is in the panel, and, only while
//!   an audio track's recording helper is open in the app, ask that one helper to start, stop or
//!   cancel a take and set its monitoring, click, bars to wait and bars to record (see [`rec`]:
//!   it names the track it was shown, values are clamped to the helper's ranges, and the app
//!   applies it at its tick through the helper's own messages).
//! - The mobile canvas (see [`jam`]) lets a device play notes on the instrument chosen there
//!   (only pitches of the lines the app published), choose that instrument from the published
//!   ones, a repeat and a quantisation from the fixed choices, keep how the
//!   canvas is played and calibrated (numbers in fixed ranges, see [`scheme`]), and try, keep or discard whole
//!   bars it played as one undo step on that instrument. A device that leaves lets go of its
//!   notes. Nothing else: a device cannot open a helper, pick an input, edit anything it did
//!   not play, or touch a file.
//! - Limits: request heads of 8 KiB read within 5 s, messages of 1 KiB (32 controls each), 240
//!   messages a second per device (with a burst of 120; more are dropped, a flood closes the
//!   connection), 8 devices at once, 24 connections in all, 20 s of silence closes a device
//!   (the page says hello every 5 s and sends at most one message a frame).
//!
//! # Moves and sync
//!
//! A device's move goes through the same path as a drag on the panel: straight into the
//! controllers' hub from the server's thread (the `Sink`, for the lowest latency), and at the
//! app's next tick into the panel's saved values ([`Server::take_from_devices`]). The app tells
//! the server about the panel ([`Server::publish`]): the controls (added, removed, renamed) and
//! the values it changed; each device's connection sends what is new to it within 10 ms. Every
//! device also gets the others' moves; a device ignores news about a control its own finger
//! holds.
//!
//! The recording helper goes the same way, without the hub: the app publishes it (and its
//! input's meter) at every tick ([`Server::publish_rec`]), each device hears it when it changes
//! (the meter at most 15 times a second), and what devices ask of it waits for the app's tick
//! ([`Server::take_rec`]), which applies it like the helper's own buttons.
//!
//! The mobile canvas' notes do not wait for the app: they go from the connection's thread into the
//! live MIDI path ([`jam::Jam`]). What the app says of the canvas (its lines, the lane, the
//! clock) and of its colours goes out as ready messages, one per [`Topic`], when they change
//! ([`Server::tell`]); the choices wait for the app's tick ([`Server::take_jam`]).
//!
//! # The secure link
//!
//! Browsers give the motion sensors to secure pages only. Switched on in the app, the same server
//! listens on a second port with TLS ([`Server::secure`]; the certificate: [`cert`]), same token,
//! same two routes, and both ports then also give the authority's certificate
//! (`/<token>/tangents.cer`: public by nature, its key is never sent) for the phone to install.
//! Plain HTTP stays: it is how a phone gets there first.
//!
//! # The event log
//!
//! Only while a device's "event log" switch is on, what its fingers and sensors did comes as rows
//! of numbers ([`EventRow`], [`MAX_ROWS`] waiting at most), which the app writes to a file of its
//! choosing in its own log folder (see `app::phone::event_log`). A device names no file.

pub mod cert;
pub mod jam;
pub mod qr;
pub mod rec;
pub mod scheme;
pub(crate) mod ws;

pub use jam::{Jam, JamAsk};
pub use rec::{RecAction, RecView, TakeView};

use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::io::{self, Read, Write};
use std::net::{IpAddr, SocketAddr, TcpListener, TcpStream, UdpSocket};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

/// Devices connected at once, at most.
pub const MAX_DEVICES: usize = 8;
/// Connections of any kind at once, at most.
const MAX_CONNECTIONS: usize = 24;
/// The longest request head.
const MAX_HEAD: usize = 8 * 1024;
/// The time a request head may take.
const HEAD_TIME: Duration = Duration::from_secs(5);
/// The longest message from a device.
const MAX_MESSAGE: usize = 1024;
/// Messages a second a device may send, and the burst on top.
const RATE: f64 = 240.0;
const BURST: f64 = 120.0;
/// Messages dropped for rate before the connection closes.
const FLOOD: u32 = 1000;
/// Silence after which a device is let go.
const IDLE: Duration = Duration::from_secs(20);
/// How often a connection looks for news (its read timeout).
const POLL: Duration = Duration::from_millis(10);
/// The longest a write to a device may wait.
const WRITE_TIME: Duration = Duration::from_secs(2);
/// The longest control name sent.
const NAME_LEN: usize = 40;

/// The page, self-contained; `{{…}}` are filled in from the app's [`Look`] ([`page`]).
pub const PAGE: &str = include_str!("page.html");

/// The certificate's route, after the token's.
const CERT_ROUTE: &str = "/tangents.cer";

/// Event rows waiting for the app at most; more are dropped.
pub const MAX_ROWS: usize = 8192;

/// A row of the event log: when it came in, from which device, what it is ([`EVENTS`]) and its
/// numbers (the device's own time in ms, the finger, then as the page sends them).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct EventRow {
    pub at: Instant,
    pub device: u64,
    pub kind: &'static str,
    pub v: [f64; 7],
}

/// The page's kinds of row, by number: a finger down, moved, up; the phone's motion. ("play" rows
/// are the server's: the notes as they came in.)
const EVENTS: [&str; 4] = ["down", "move", "up", "motion"];

/// Asks of the mobile canvas waiting for the app at most.
const MAX_ASKS: usize = 32;

/// The app's colours, as the page's CSS variables (name, value), and whether it is dark.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Look {
    pub dark: bool,
    /// The page's ground: what surrounds it (the phone's status bar) takes too.
    pub ground: String,
    pub vars: Vec<(&'static str, String)>,
}

impl Look {
    fn message(&self) -> String {
        let vars: BTreeMap<&str, &str> = self.vars.iter().map(|(k, v)| (*k, v.as_str())).collect();
        json!({"t": "look", "dark": self.dark, "ground": self.ground, "vars": vars}).to_string()
    }
}

/// The page in `look`, its first paint in the app's colours.
fn page(look: &Look) -> String {
    let vars: String = look.vars.iter().map(|(k, v)| format!("--{k}:{v};")).collect();
    let ((x0, y0), (x1, y1)) = crate::ui::wordmark::extent();
    let pad = 12.0;
    PAGE.replace("{{ground}}", &look.ground)
        // Dark: the page runs up behind the status bar, whose words are white; light: the bar's
        // own words are black, on the page's colour.
        .replace("{{bar}}", if look.dark { "black-translucent" } else { "default" })
        .replace("{{scheme}}", if look.dark { "dark" } else { "light" })
        .replace("{{vars}}", &vars)
        .replace("{{logo-box}}", &format!("{} {} {} {}", x0 - pad, y0 - pad, x1 - x0 + 2.0 * pad, y1 - y0 + 2.0 * pad))
        .replace("{{logo}}", &crate::ui::wordmark::svg_path())
}

/// What the app tells every device in a message of its own, sent again when it changes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Topic {
    /// The mobile canvas: its instruments, lines and choices.
    Canvas,
    /// Its lane: the notes played, the bars picked.
    Lane,
    /// The song's clock.
    Clock,
    /// How the canvas is played, and the secure link.
    Prefs,
}

/// Where a device's move goes: control id and value (each 0 to 1; a slider uses the first).
pub type Sink = Arc<dyn Fn(u64, [f32; 2]) + Send + Sync>;

/// A control of the panel, as devices see it.
#[derive(Clone, Debug, PartialEq)]
pub struct Ctl {
    pub id: u64,
    pub name: String,
    /// A pad (two axes), else a slider.
    pub pad: bool,
}

#[derive(Default)]
struct State {
    layout: Vec<Ctl>,
    layout_seq: u64,
    /// Every control's value and the change it came with.
    values: BTreeMap<u64, ([f32; 2], u64)>,
    seq: u64,
    devices: usize,
    /// What devices set since the app last looked.
    from_devices: BTreeMap<u64, [f32; 2]>,
    /// The open recording helper, and the change it came with.
    rec: Option<RecView>,
    rec_seq: u64,
    /// Its input's meter (level and peak, travel), and the change it came with.
    meter: Option<[f32; 2]>,
    meter_seq: u64,
    /// What devices asked of the helper since the app last looked: the track and the action.
    rec_from_devices: Vec<(u64, RecAction)>,
    look: Look,
    look_seq: u64,
    /// The latest message per topic, and the change it came with.
    topics: BTreeMap<Topic, (String, u64)>,
    topic_seq: u64,
    /// What devices asked of the mobile canvas since the app last looked.
    jam_from_devices: Vec<JamAsk>,
    /// The event log is on, and its rows since the app last looked.
    logging: bool,
    rows: Vec<EventRow>,
}

/// The secure link's side.
struct SecureDoor {
    host: String,
    config: Arc<rustls::ServerConfig>,
    authority: Vec<u8>,
}

struct Shared {
    state: Mutex<State>,
    stop: AtomicBool,
    connections: AtomicUsize,
    /// Turns of the devices' loops so far (each waits up to `POLL` for the device).
    turns: std::sync::atomic::AtomicU64,
    /// "address:port", as the Host header must say.
    host: String,
    secure: std::sync::OnceLock<SecureDoor>,
    token: String,
    sink: Sink,
    jam: Arc<Jam>,
    /// Devices so far: each one's number.
    seen: std::sync::atomic::AtomicU64,
}

impl Shared {
    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// The server, running; dropping it stops it.
pub struct Server {
    shared: Arc<Shared>,
    thread: Option<JoinHandle<()>>,
    /// The mobile canvas' repeats, and the secure link.
    repeats: Option<JoinHandle<()>>,
    secure: Option<JoinHandle<()>>,
}

/// The computer's address on the local network: the one it would send from towards each
/// private range (the default route first), the first that is a private IPv4 or unique-local
/// IPv6 address. A public address is never used, so on a network that gives none (an IPv6-only
/// one, like many phone hotspots, where the IPv4 address is a 192.0.0.x stand-in) the link stays
/// off and says why. Nothing is sent: connecting a UDP socket only picks the route.
pub fn lan_address() -> Result<IpAddr, String> {
    // The look-only instance asks no network: a documentation address (RFC 5737) stands in.
    if crate::isolation::on() {
        return Ok(IpAddr::V4(std::net::Ipv4Addr::new(192, 0, 2, 10)));
    }
    let routes = ["10.254.254.254:9", "192.168.255.254:9", "172.31.255.254:9", "[fd00::1]:9"];
    let mut seen = Vec::new();
    for to in routes {
        let from = if to.starts_with('[') { "[::]:0" } else { "0.0.0.0:0" };
        let Ok(s) = UdpSocket::bind(from) else { continue };
        if s.connect(to).is_err() {
            continue;
        }
        let Ok(ip) = s.local_addr().map(|a| a.ip()) else { continue };
        if usable(ip) {
            return Ok(ip);
        }
        if !ip.is_unspecified() && !seen.contains(&ip) {
            seen.push(ip);
        }
    }
    if seen.is_empty() {
        Err("no network: join a wi-fi or wired network".into())
    } else {
        Err("this network gives the computer no local address (only public ones, as an IPv6-only network or a phone's hotspot does): join a wi-fi or wired network".into())
    }
}

/// An address the link may listen on: private IPv4 (or link-local), unique-local IPv6.
fn usable(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v) => v.is_private() || v.is_link_local(),
        IpAddr::V6(v) => (v.segments()[0] & 0xfe00) == 0xfc00,
    }
}

/// Private, link-local or loopback.
fn private(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v) => v.is_private() || v.is_link_local() || v.is_loopback(),
        IpAddr::V6(v) => v.is_loopback() || (v.segments()[0] & 0xfe00) == 0xfc00 || (v.segments()[0] & 0xffc0) == 0xfe80,
    }
}

/// A new random token: 128 bits, URL-safe base64.
fn new_token() -> io::Result<String> {
    let mut b = [0u8; 16];
    getrandom::fill(&mut b).map_err(|e| io::Error::other(e.to_string()))?;
    Ok(ws::base64_url(&b))
}

impl Server {
    /// Starts on `ip`, a port the system picks; moves go to `sink`, notes to `jam`.
    pub fn start(ip: IpAddr, sink: Sink, jam: Arc<Jam>) -> io::Result<Server> {
        Server::start_with(SocketAddr::new(ip, 0), sink, jam, new_token()?)
    }

    fn start_with(addr: SocketAddr, sink: Sink, jam: Arc<Jam>, token: String) -> io::Result<Server> {
        let (listener, host) = listen(addr)?;
        let shared = Arc::new(Shared {
            state: Mutex::new(State::default()),
            stop: AtomicBool::new(false),
            connections: AtomicUsize::new(0),
            turns: std::sync::atomic::AtomicU64::new(0),
            host,
            secure: std::sync::OnceLock::new(),
            token,
            sink,
            jam,
            seen: std::sync::atomic::AtomicU64::new(0),
        });
        let sh = Arc::clone(&shared);
        let thread = std::thread::Builder::new().name("tangents phone link".into()).spawn(move || accept(&listener, &sh, false))?;
        // (Dropped if the repeats cannot start: the link stops with it.)
        let mut server = Server { shared, thread: Some(thread), repeats: None, secure: None };
        let jam = Arc::clone(&server.shared.jam);
        server.repeats = Some(std::thread::Builder::new().name("tangents phone repeats".into()).spawn(move || jam.run())?);
        Ok(server)
    }

    /// Listens on a second port with TLS too, from now on (once: a second call changes nothing).
    pub fn secure(&mut self, s: cert::Secure) -> io::Result<()> {
        if self.secure.is_some() {
            return Ok(());
        }
        let ip = self.ip().ok_or_else(|| io::Error::other("the link has no address"))?;
        let (listener, host) = listen(SocketAddr::new(ip, 0))?;
        let sh = Arc::clone(&self.shared);
        let _ = sh.secure.set(SecureDoor { host, config: s.config, authority: s.authority });
        self.secure = Some(std::thread::Builder::new().name("tangents secure link".into()).spawn(move || accept(&listener, &sh, true))?);
        Ok(())
    }

    /// The secure link, once it is there.
    pub fn secure_url(&self) -> Option<String> {
        self.shared.secure.get().filter(|_| self.secure.is_some()).map(|d| format!("https://{}/{}", d.host, self.shared.token))
    }

    /// Whether devices send event rows; and those since the last look.
    pub fn log_events(&self, on: bool) -> Vec<EventRow> {
        let mut st = self.shared.state();
        st.logging = on;
        std::mem::take(&mut st.rows)
    }

    /// What the mobile canvas plays through.
    pub fn jam(&self) -> &Arc<Jam> {
        &self.shared.jam
    }

    /// The app's colours now: the page opens in them, open ones follow.
    pub fn set_look(&self, look: Look) {
        let mut st = self.shared.state();
        if st.look != look {
            st.look = look;
            st.look_seq += 1;
        }
    }

    /// `message` (JSON) is what every device should have last heard about `topic`.
    pub fn tell(&self, topic: Topic, message: String) {
        let mut st = self.shared.state();
        if st.topics.get(&topic).is_none_or(|t| t.0 != message) {
            st.topic_seq += 1;
            let seq = st.topic_seq;
            st.topics.insert(topic, (message, seq));
        }
    }

    /// What devices asked of the mobile canvas since the last look, in order.
    pub fn take_jam(&self) -> Vec<JamAsk> {
        std::mem::take(&mut self.shared.state().jam_from_devices)
    }

    /// Canvas asks waiting for the app (tests).
    #[cfg(test)]
    pub(crate) fn jam_waiting(&self) -> usize {
        self.shared.state().jam_from_devices.len()
    }

    /// The address and port.
    pub fn address(&self) -> &str {
        &self.shared.host
    }

    /// The link a device opens (the QR code's).
    pub fn url(&self) -> String {
        format!("http://{}/{}", self.shared.host, self.shared.token)
    }

    /// Devices connected now.
    pub fn devices(&self) -> usize {
        self.shared.state().devices
    }

    /// The panel now: its controls, and values the app changed (each sent on if it differs from
    /// what the devices have).
    pub fn publish(&self, layout: &[Ctl], changed: &[(u64, [f32; 2])]) {
        let mut st = self.shared.state();
        if st.layout != layout {
            st.layout = layout.to_vec();
            st.layout_seq += 1;
            let ids: Vec<u64> = layout.iter().map(|c| c.id).collect();
            st.values.retain(|id, _| ids.contains(id));
        }
        for &(id, v) in changed {
            if st.values.get(&id).map(|x| x.0) != Some(v) {
                st.seq += 1;
                let seq = st.seq;
                st.values.insert(id, (v, seq));
            }
        }
    }

    /// The open recording helper (none: none is open) and its input's meter, each sent on when
    /// it changed. Closing the helper drops what devices asked of it and the app has not taken.
    pub fn publish_rec(&self, rec: Option<&RecView>, meter: Option<[f32; 2]>) {
        let mut st = self.shared.state();
        if st.rec.as_ref() != rec {
            if rec.map(|r| r.track) != st.rec.as_ref().map(|r| r.track) {
                st.rec_from_devices.clear();
            }
            st.rec = rec.cloned();
            st.rec_seq += 1;
        }
        let meter = meter.map(rec::meter_step);
        if st.meter != meter {
            st.meter = meter;
            st.meter_seq += 1;
        }
    }

    /// What devices asked of the recording helper since the last look, in order: each the track
    /// it was shown and the action, already checked against the helper the app last published.
    pub fn take_rec(&self) -> Vec<(u64, RecAction)> {
        std::mem::take(&mut self.shared.state().rec_from_devices)
    }

    /// What devices set since the last look, latest per control.
    pub fn take_from_devices(&self) -> Vec<(u64, [f32; 2])> {
        std::mem::take(&mut self.shared.state().from_devices).into_iter().collect()
    }

    /// Whether a device's move waits for the app (tests).
    #[cfg(test)]
    pub(crate) fn moved(&self, id: u64) -> bool {
        self.shared.state().from_devices.contains_key(&id)
    }

    /// Recording asks waiting for the app (tests).
    #[cfg(test)]
    pub(crate) fn rec_waiting(&self) -> usize {
        self.shared.state().rec_from_devices.len()
    }

    /// The count of value changes so far (tests).
    #[cfg(test)]
    pub(crate) fn seq(&self) -> u64 {
        self.shared.state().seq
    }

    /// The address it listens on.
    pub fn ip(&self) -> Option<IpAddr> {
        self.address().parse::<SocketAddr>().ok().map(|a| a.ip())
    }

    /// Stops listening and lets every device go.
    pub fn stop(&mut self) {
        self.shared.stop.store(true, Ordering::Relaxed);
        self.shared.jam.stop();
        for t in [self.thread.take(), self.repeats.take(), self.secure.take()].into_iter().flatten() {
            let _ = t.join();
        }
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        self.stop();
    }
}

/// A connection's place among `MAX_CONNECTIONS`, given back when dropped.
struct Slot(Arc<Shared>);

impl Drop for Slot {
    fn drop(&mut self) {
        self.0.connections.fetch_sub(1, Ordering::Relaxed);
    }
}

/// A device's place among `MAX_DEVICES` and its number, given back when dropped (its notes end).
struct DeviceSlot<'a>(&'a Shared, u64);

impl Drop for DeviceSlot<'_> {
    fn drop(&mut self) {
        self.0.jam.fingers(self.1, &[], None);
        self.0.state().devices -= 1;
    }
}

/// A listener on `addr` that does not block, and its "address:port" as a Host header says it.
fn listen(addr: SocketAddr) -> io::Result<(TcpListener, String)> {
    let listener = TcpListener::bind(addr)?;
    listener.set_nonblocking(true)?;
    let host = match listener.local_addr()? {
        SocketAddr::V4(a) => a.to_string(),
        SocketAddr::V6(a) => format!("[{}]:{}", a.ip(), a.port()),
    };
    Ok((listener, host))
}

/// A connection, plain or with TLS. Its timeouts are the socket's either way.
enum Wire {
    Plain(TcpStream),
    Tls(Box<rustls::StreamOwned<rustls::ServerConnection, TcpStream>>),
}

impl Wire {
    fn socket(&self) -> &TcpStream {
        match self {
            Wire::Plain(s) => s,
            Wire::Tls(s) => s.get_ref(),
        }
    }
}

impl Read for Wire {
    fn read(&mut self, b: &mut [u8]) -> io::Result<usize> {
        match self {
            Wire::Plain(s) => s.read(b),
            Wire::Tls(s) => s.read(b),
        }
    }
}

impl Write for Wire {
    fn write(&mut self, b: &[u8]) -> io::Result<usize> {
        match self {
            Wire::Plain(s) => s.write(b),
            Wire::Tls(s) => s.write(b),
        }
    }

    fn flush(&mut self) -> io::Result<()> {
        match self {
            Wire::Plain(s) => s.flush(),
            Wire::Tls(s) => s.flush(),
        }
    }
}

fn accept(listener: &TcpListener, sh: &Arc<Shared>, tls: bool) {
    while !sh.stop.load(Ordering::Relaxed) {
        match listener.accept() {
            Ok((stream, peer)) => {
                if !private(peer.ip()) || sh.connections.load(Ordering::Relaxed) >= MAX_CONNECTIONS {
                    continue;
                }
                // The listener does not block (so stopping is noticed); on macOS and Windows an
                // accepted socket inherits that, and its read timeouts would never wait: the
                // device's loop would spin a core. Blocking, with timeouts, it waits. A device
                // that stops reading cannot hold a write for long either.
                if stream.set_nonblocking(false).is_err() || stream.set_write_timeout(Some(WRITE_TIME)).is_err() {
                    continue;
                }
                let _ = stream.set_nodelay(true);
                let wire = match sh.secure.get().filter(|_| tls).map(|d| rustls::ServerConnection::new(Arc::clone(&d.config))) {
                    None if tls => continue,
                    None => Wire::Plain(stream),
                    Some(Ok(c)) => Wire::Tls(Box::new(rustls::StreamOwned::new(c, stream))),
                    Some(Err(_)) => continue,
                };
                sh.connections.fetch_add(1, Ordering::Relaxed);
                let slot = Slot(Arc::clone(sh));
                // The slot goes back however the connection ends (a panic in it, too), or when
                // its thread could not start (the closure, holding it, is dropped).
                let _ = std::thread::Builder::new().name("tangents phone".into()).spawn(move || serve(wire, &slot.0));
            }
            Err(e) if e.kind() == io::ErrorKind::WouldBlock => std::thread::sleep(POLL),
            Err(_) => std::thread::sleep(POLL),
        }
    }
}

/// A request head: method, path, headers (names lowercase).
struct Request {
    method: String,
    path: String,
    headers: Vec<(String, String)>,
}

impl Request {
    fn header(&self, name: &str) -> Option<&str> {
        self.headers.iter().find(|h| h.0 == name).map(|h| h.1.as_str())
    }
}

/// Reads a request head (up to the blank line) within the limits; none if it breaks them.
fn read_head(s: &mut Wire, sh: &Shared) -> Option<(Request, Vec<u8>)> {
    s.socket().set_read_timeout(Some(Duration::from_millis(200))).ok()?;
    let started = Instant::now();
    let mut buf = Vec::new();
    let mut chunk = [0u8; 1024];
    loop {
        if let Some(end) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
            let rest = buf.split_off(end + 4);
            let text = std::str::from_utf8(&buf).ok()?;
            let mut lines = text.split("\r\n");
            let mut first = lines.next()?.split(' ');
            let (method, path) = (first.next()?.to_string(), first.next()?.to_string());
            let headers = lines.filter_map(|l| l.split_once(':')).map(|(k, v)| (k.trim().to_ascii_lowercase(), v.trim().to_string())).collect();
            return Some((Request { method, path, headers }, rest));
        }
        if buf.len() > MAX_HEAD || started.elapsed() > HEAD_TIME || sh.stop.load(Ordering::Relaxed) {
            return None;
        }
        match s.read(&mut chunk) {
            Ok(0) => return None,
            Ok(n) => buf.extend_from_slice(&chunk[..n]),
            Err(e) if matches!(e.kind(), io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut | io::ErrorKind::Interrupted) => {}
            Err(_) => return None,
        }
    }
}

/// Compares without stopping at the first difference.
fn same(a: &str, b: &str) -> bool {
    let (a, b) = (a.as_bytes(), b.as_bytes());
    let mut diff = u8::from(a.len() != b.len());
    for (i, x) in a.iter().enumerate() {
        diff |= x ^ b.get(i).copied().unwrap_or(0);
    }
    diff == 0
}

const NOT_FOUND: &[u8] = b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n";
const BUSY: &[u8] = b"HTTP/1.1 503 Service Unavailable\r\nContent-Length: 0\r\nConnection: close\r\n\r\n";

fn serve(mut s: Wire, sh: &Shared) {
    exchange(&mut s, sh);
    // The other side hears that it is over (without it a browser may call the page cut short).
    if let Wire::Tls(t) = &mut s {
        t.conn.send_close_notify();
        let _ = t.flush();
    }
}

fn exchange(s: &mut Wire, sh: &Shared) {
    let door = sh.secure.get().filter(|_| matches!(s, Wire::Tls(_)));
    let (host, http, ws) = door.map_or((&sh.host, "http", "ws"), |d| (&d.host, "https", "wss"));
    let Some((req, rest)) = read_head(s, sh) else { return };
    let root = format!("/{}", sh.token);
    let socket = format!("{root}/ws");
    let host_ok = req.header("host").is_some_and(|h| same(h, host));
    if req.method != "GET" || !host_ok {
        let _ = s.write_all(NOT_FOUND);
        return;
    }
    if let Some(d) = sh.secure.get().filter(|_| same(&req.path, &format!("{root}{CERT_ROUTE}"))) {
        let head = format!(
            "HTTP/1.1 200 OK\r\nContent-Type: application/x-x509-ca-cert\r\nContent-Length: {}\r\nCache-Control: no-store\r\nX-Content-Type-Options: nosniff\r\nConnection: close\r\n\r\n",
            d.authority.len()
        );
        let _ = s.write_all(head.as_bytes()).and_then(|()| s.write_all(&d.authority));
        return;
    }
    if same(&req.path, &root) {
        let body = page(&sh.state().look);
        let csp = format!(
            "default-src 'none'; script-src 'unsafe-inline'; style-src 'unsafe-inline'; connect-src {ws}://{host}; img-src data:; base-uri 'none'; form-action 'none'; frame-ancestors 'none'"
        );
        let head = format!(
            "HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nCache-Control: no-store\r\nContent-Security-Policy: {csp}\r\nReferrer-Policy: no-referrer\r\nX-Content-Type-Options: nosniff\r\nConnection: close\r\n\r\n",
            body.len()
        );
        let _ = s.write_all(head.as_bytes()).and_then(|()| s.write_all(body.as_bytes()));
        return;
    }
    let upgrade = req.header("upgrade").is_some_and(|u| u.eq_ignore_ascii_case("websocket"))
        && req.header("connection").is_some_and(|c| c.to_ascii_lowercase().contains("upgrade"))
        && req.header("sec-websocket-version") == Some("13");
    let origin_ok = req.header("origin").is_some_and(|o| same(o, &format!("{http}://{host}")));
    let key = req.header("sec-websocket-key").filter(|k| k.len() == 24);
    let (true, true, true, Some(key)) = (same(&req.path, &socket), upgrade, origin_ok, key) else {
        let _ = s.write_all(NOT_FOUND);
        return;
    };
    {
        let mut st = sh.state();
        if st.devices >= MAX_DEVICES {
            drop(st);
            let _ = s.write_all(BUSY);
            return;
        }
        st.devices += 1;
    }
    let slot = DeviceSlot(sh, sh.seen.fetch_add(1, Ordering::Relaxed));
    let reply = format!(
        "HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Accept: {}\r\n\r\n",
        ws::accept_key(key)
    );
    if s.write_all(reply.as_bytes()).is_ok() {
        session(s, sh, slot.1, rest);
    }
}

/// The layout message: every control with its value.
fn layout_message(st: &State) -> String {
    let controls: Vec<Value> = st
        .layout
        .iter()
        .map(|c| {
            let v = st.values.get(&c.id).map_or([0.5, 0.5], |x| x.0);
            let name: String = c.name.chars().take(NAME_LEN).collect();
            json!({"id": c.id, "name": name, "kind": if c.pad { "pad" } else { "slider" }, "v": v})
        })
        .collect();
    json!({"t": "layout", "controls": controls}).to_string()
}

/// What a device was last told: the change each thing came with.
struct Told {
    layout: u64,
    seq: u64,
    rec: u64,
    meter: u64,
    meter_at: Instant,
    look: u64,
    topics: u64,
}

impl Told {
    fn new() -> Told {
        Told { layout: u64::MAX, seq: 0, rec: u64::MAX, meter: u64::MAX, meter_at: Instant::now(), look: 0, topics: 0 }
    }

    /// The messages the device has not had.
    fn news(&mut self, st: &State) -> Vec<String> {
        let mut out = Vec::new();
        if st.look_seq != self.look {
            self.look = st.look_seq;
            out.push(st.look.message());
        }
        if st.layout_seq != self.layout {
            self.layout = st.layout_seq;
            self.seq = st.seq;
            out.push(layout_message(st));
        } else if st.seq > self.seq {
            let vs: Vec<Value> = st.values.iter().filter(|(_, (_, q))| *q > self.seq).map(|(id, (v, _))| json!([id, v[0], v[1]])).collect();
            self.seq = st.seq;
            out.push(json!({"t": "vs", "v": vs}).to_string());
        }
        if st.rec_seq != self.rec {
            self.rec = st.rec_seq;
            out.push(rec::message(st.rec.as_ref()));
        }
        if st.meter_seq != self.meter && (self.meter == u64::MAX || self.meter_at.elapsed() >= rec::METER_EVERY) {
            self.meter = st.meter_seq;
            self.meter_at = Instant::now();
            out.push(rec::meter_message(st.meter));
        }
        out.extend(st.topics.values().filter(|t| t.1 > self.topics).map(|t| t.0.clone()));
        self.topics = st.topic_seq;
        out
    }
}

/// Device number `device`, connected.
fn session(s: &mut Wire, sh: &Shared, device: u64, mut rx: Vec<u8>) {
    if s.socket().set_read_timeout(Some(POLL)).is_err() {
        return;
    }
    let mut told = Told::new();
    let mut heard = Instant::now();
    let (mut bucket, mut refilled, mut dropped) = (BURST, Instant::now(), 0u32);
    let mut chunk = [0u8; 2048];
    loop {
        sh.turns.fetch_add(1, Ordering::Relaxed);
        if sh.stop.load(Ordering::Relaxed) {
            let _ = s.write_all(&ws::frame(0x8, &1001u16.to_be_bytes()));
            return;
        }
        // News for the device.
        let out = told.news(&sh.state());
        for m in out {
            if s.write_all(&ws::frame(0x1, m.as_bytes())).is_err() {
                return;
            }
        }
        // What the device says.
        match s.read(&mut chunk) {
            Ok(0) => return,
            Ok(n) => rx.extend_from_slice(&chunk[..n]),
            Err(e) if matches!(e.kind(), io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut | io::ErrorKind::Interrupted) => {}
            Err(_) => return,
        }
        while let Some(f) = ws::parse(&mut rx, MAX_MESSAGE) {
            heard = Instant::now();
            match f {
                ws::Frame::Text(t) => {
                    let now = Instant::now();
                    bucket = (bucket + now.duration_since(refilled).as_secs_f64() * RATE).min(BURST);
                    refilled = now;
                    if bucket < 1.0 {
                        dropped += 1;
                        if dropped > FLOOD {
                            let _ = s.write_all(&ws::frame(0x8, &1008u16.to_be_bytes()));
                            return;
                        }
                        continue;
                    }
                    bucket -= 1.0;
                    take(sh, device, &t);
                }
                ws::Frame::Ping(p) => {
                    if s.write_all(&ws::frame(0xA, &p)).is_err() {
                        return;
                    }
                }
                ws::Frame::Pong => {}
                ws::Frame::Close => {
                    let _ = s.write_all(&ws::frame(0x8, &1000u16.to_be_bytes()));
                    return;
                }
                ws::Frame::Bad(code) => {
                    let _ = s.write_all(&ws::frame(0x8, &code.to_be_bytes()));
                    return;
                }
            }
        }
        if rx.len() > MAX_MESSAGE + 14 && ws::parse(&mut rx.clone(), MAX_MESSAGE).is_none() {
            // More than a whole message's worth and still no frame: not a client of ours.
            return;
        }
        if heard.elapsed() > IDLE {
            let _ = s.write_all(&ws::frame(0x8, &1001u16.to_be_bytes()));
            return;
        }
    }
}

/// The smoke run's step, on 127.0.0.1 only: the page with the token, nothing without it, and a
/// device's move through the socket to the sink.
pub fn smoke() -> Result<String, String> {
    let got: Arc<Mutex<Vec<(u64, [f32; 2])>>> = Arc::default();
    let g = Arc::clone(&got);
    let sink: Sink = Arc::new(move |id, v| g.lock().unwrap_or_else(PoisonError::into_inner).push((id, v)));
    let s = Server::start(IpAddr::V4(std::net::Ipv4Addr::LOCALHOST), sink, Jam::silent()).map_err(|e| e.to_string())?;
    s.publish(&[Ctl { id: 7, name: "pad".into(), pad: true }], &[]);
    let token = s.url().rsplit('/').next().unwrap_or_default().to_string();
    let exchange = |req: String| -> Result<(TcpStream, String), String> {
        let mut c = TcpStream::connect(s.address()).map_err(|e| e.to_string())?;
        c.set_read_timeout(Some(Duration::from_secs(5))).map_err(|e| e.to_string())?;
        c.write_all(req.as_bytes()).map_err(|e| e.to_string())?;
        let mut head = Vec::new();
        let mut b = [0u8; 1];
        while !head.ends_with(b"\r\n\r\n") && c.read(&mut b).map_err(|e| e.to_string())? == 1 {
            head.push(b[0]);
        }
        Ok((c, String::from_utf8_lossy(&head).to_string()))
    };
    let host = s.address().to_string();
    let page = exchange(format!("GET /{token} HTTP/1.1\r\nHost: {host}\r\n\r\n"))?.1;
    let none = exchange(format!("GET / HTTP/1.1\r\nHost: {host}\r\n\r\n"))?.1;
    if !page.starts_with("HTTP/1.1 200") || !none.starts_with("HTTP/1.1 404") {
        return Err(format!("the phone page: {page:?} / {none:?}"));
    }
    let (mut c, up) = exchange(format!(
        "GET /{token}/ws HTTP/1.1\r\nHost: {host}\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\nSec-WebSocket-Version: 13\r\nOrigin: http://{host}\r\n\r\n"
    ))?;
    if !up.starts_with("HTTP/1.1 101") {
        return Err(format!("the phone socket: {up:?}"));
    }
    let mut frame = ws::frame(0x1, br#"{"t":"vs","v":[[7,0.25,0.75]]}"#);
    frame[1] |= 0x80;
    frame.splice(2..2, [0u8; 4]);
    c.write_all(&frame).map_err(|e| e.to_string())?;
    let until = Instant::now() + Duration::from_secs(5);
    while got.lock().unwrap_or_else(PoisonError::into_inner).is_empty() && Instant::now() < until {
        std::thread::sleep(Duration::from_millis(5));
    }
    let moved = got.lock().unwrap_or_else(PoisonError::into_inner).clone();
    if moved != [(7, [0.25, 0.75])] {
        return Err(format!("the phone's move: {moved:?}"));
    }
    let lan = lan_address().map_or_else(|e| format!("lan: {e}"), |ip| format!("lan address {ip}"));
    Ok(format!("phone link: page, socket and a move on loopback; {lan}"))
}

/// Most controls one message may set.
const MAX_BATCH: usize = 32;

/// A device's message: `{"t":"vs","v":[[id,x,y],…]}` sets controls (a slider takes x),
/// `{"t":"rec",…}` asks the open recording helper (see [`rec`]), `{"t":"jam",…}` plays or asks
/// the mobile canvas (see [`jam`]), `{"t":"log",…}` adds to the event log, and `{"t":"hi"}` keeps the
/// connection; anything else is ignored, as are controls not in the panel, values that are not
/// numbers, and recording asks without that helper open.
fn take(sh: &Shared, device: u64, text: &str) {
    let Ok(m) = serde_json::from_str::<Value>(text) else { return };
    if m["t"] == "jam" {
        take_jam(sh, device, &m);
        return;
    }
    if m["t"] == "log" {
        take_log(sh, device, &m);
        return;
    }
    if m["t"] == "rec" {
        let Some((track, a)) = rec::parse(&m) else { return };
        let mut st = sh.state();
        if st.rec.as_ref().is_some_and(|r| r.track == track) && st.rec_from_devices.len() < rec::MAX_PENDING {
            st.rec_from_devices.push((track, a));
        }
        return;
    }
    if m["t"] != "vs" {
        return;
    }
    let Some(list) = m["v"].as_array() else { return };
    for item in list.iter().take(MAX_BATCH) {
        let (Some(id), Some(x), Some(y)) = (item[0].as_u64(), item[1].as_f64(), item[2].as_f64()) else { continue };
        if !x.is_finite() || !y.is_finite() {
            continue;
        }
        let v = {
            let mut st = sh.state();
            let Some(pad) = st.layout.iter().find(|c| c.id == id).map(|c| c.pad) else { continue };
            let old = st.values.get(&id).map_or([0.5, 0.5], |x| x.0);
            let v = [x.clamp(0.0, 1.0) as f32, if pad { y.clamp(0.0, 1.0) as f32 } else { old[1] }];
            st.seq += 1;
            let seq = st.seq;
            st.values.insert(id, (v, seq));
            st.from_devices.insert(id, v);
            v
        };
        (sh.sink)(id, v);
    }
}

fn number(v: &Value) -> f64 {
    v.as_f64().filter(|x| x.is_finite()).unwrap_or(0.0)
}

fn log_rows(sh: &Shared, rows: impl Iterator<Item = EventRow>) {
    let mut st = sh.state();
    if st.logging {
        let room = MAX_ROWS.saturating_sub(st.rows.len());
        st.rows.extend(rows.take(room));
    }
}

/// `{"t":"log","v":[[kind,time,finger,…],…]}`: rows for the event log.
fn take_log(sh: &Shared, device: u64, m: &Value) {
    let (Some(list), at) = (m["v"].as_array(), Instant::now()) else { return };
    let row = |r: &Value| {
        let kind = EVENTS.get(usize::try_from(r[0].as_u64()?).ok()?)?;
        Some(EventRow { at, device, kind, v: std::array::from_fn(|i| number(&r[i + 1])) })
    };
    log_rows(sh, list.iter().take(MAX_BATCH).filter_map(row));
}

/// A device's message about the mobile canvas: its fingers are played at once, the rest waits
/// for the app.
fn take_jam(sh: &Shared, device: u64, m: &Value) {
    if let Some((held, expr)) = jam::held(m) {
        sh.jam.fingers(device, &held, expr);
        // (Played first, written down after.)
        let at = Instant::now();
        let rows = held.iter().map(|f| EventRow {
            at,
            device,
            kind: "play",
            v: [number(&m["at"]), f.id as f64, f64::from(f.pitch), f64::from(f.vel), 0.0, 0.0, 0.0],
        });
        log_rows(sh, rows);
        return;
    }
    let Some(a) = jam::parse(m) else { return };
    {
        let mut st = sh.state();
        if st.jam_from_devices.len() >= MAX_ASKS {
            return;
        }
        st.jam_from_devices.push(a);
    }
    sh.jam.ping();
}

#[cfg(test)]
mod rec_tests;
#[cfg(test)]
pub(crate) mod tests;
