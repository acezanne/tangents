//! On 127.0.0.1, a port the system picks: never the network.

use super::*;
use std::net::Ipv4Addr;

const TOKEN: &str = "T0k3n-_abcdefghijklmnop";

type Got = Arc<Mutex<Vec<(u64, [f32; 2])>>>;

fn server() -> (Server, Got) {
    let got: Got = Arc::default();
    let g = Arc::clone(&got);
    let sink: Sink = Arc::new(move |id, v| g.lock().unwrap().push((id, v)));
    let s = Server::start_with(SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 0), sink, Jam::silent(), TOKEN.into()).unwrap();
    s.publish(&[Ctl { id: 1, name: "Wobble".into(), pad: true }, Ctl { id: 2, name: "cut".into(), pad: false }], &[(1, [0.25, 0.75])]);
    (s, got)
}

/// A whole HTTP exchange: the response as text.
fn http(s: &Server, request: &str) -> String {
    let mut c = TcpStream::connect(s.address()).unwrap();
    c.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
    c.write_all(request.as_bytes()).unwrap();
    let mut out = Vec::new();
    let _ = c.read_to_end(&mut out);
    String::from_utf8_lossy(&out).to_string()
}

fn get(s: &Server, path: &str) -> String {
    http(s, &format!("GET {path} HTTP/1.1\r\nHost: {}\r\n\r\n", s.address()))
}

/// A device: the handshake done, frames read with `next`.
pub(crate) struct Device {
    pub(crate) c: TcpStream,
    rx: Vec<u8>,
}

impl Device {
    pub(crate) fn open(s: &Server, path: &str, origin: &str) -> Result<Device, String> {
        let mut c = TcpStream::connect(s.address()).unwrap();
        c.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
        let req = format!(
            "GET {path} HTTP/1.1\r\nHost: {}\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\nSec-WebSocket-Version: 13\r\nOrigin: {origin}\r\n\r\n",
            s.address()
        );
        c.write_all(req.as_bytes()).unwrap();
        let mut head = Vec::new();
        let mut b = [0u8; 1];
        while !head.ends_with(b"\r\n\r\n") {
            if c.read(&mut b).unwrap_or(0) == 0 {
                return Err(String::from_utf8_lossy(&head).to_string());
            }
            head.push(b[0]);
        }
        let head = String::from_utf8_lossy(&head).to_string();
        if !head.starts_with("HTTP/1.1 101") {
            return Err(head);
        }
        assert!(head.contains("Sec-WebSocket-Accept: s3pPLMBiTxaQ9kYGzzhZRbK+xOo="));
        Ok(Device { c, rx: Vec::new() })
    }

    pub(crate) fn send(&mut self, text: &str) {
        self.c.write_all(&ws::client_frame(1, text.as_bytes(), [7, 1, 9, 3])).unwrap();
    }

    /// The next frame: (opcode, payload); none when the connection ends.
    pub(crate) fn next(&mut self) -> Option<(u8, Vec<u8>)> {
        let mut b = [0u8; 4096];
        loop {
            if let Some(f) = ws::parse_server(&mut self.rx) {
                return Some(f);
            }
            match self.c.read(&mut b) {
                Ok(0) | Err(_) => return None,
                Ok(n) => self.rx.extend_from_slice(&b[..n]),
            }
        }
    }

    /// The next text message, parsed.
    pub(crate) fn message(&mut self) -> Value {
        loop {
            let (op, body) = self.next().expect("a message");
            if op == 1 {
                return serde_json::from_slice(&body).unwrap();
            }
        }
    }
}

pub(crate) fn origin(s: &Server) -> String {
    format!("http://{}", s.address())
}

pub(crate) fn wait_for(what: &str, mut f: impl FnMut() -> bool) {
    let until = Instant::now() + Duration::from_secs(5);
    while !f() {
        assert!(Instant::now() < until, "{what}");
        std::thread::sleep(Duration::from_millis(5));
    }
}

#[test]
fn the_page_comes_only_with_the_token_and_nothing_else_is_there() {
    let (s, _) = server();
    assert!(s.url().starts_with("http://127.0.0.1:") && s.url().ends_with(&format!("/{TOKEN}")));
    let page = get(&s, &format!("/{TOKEN}"));
    assert!(page.starts_with("HTTP/1.1 200 OK"), "{page}");
    assert!(page.contains("Content-Security-Policy: default-src 'none'"));
    assert!(page.contains("Cache-Control: no-store") && page.contains("X-Content-Type-Options: nosniff"));
    assert!(!page.to_ascii_lowercase().contains("access-control"), "no CORS");
    assert!(page.contains("<title>tangents</title>"));
    for path in
        ["/", "/T0k3n", &format!("/{TOKEN}x"), &format!("/{TOKEN}/"), "/favicon.ico", &format!("/{TOKEN}/../etc/passwd"), "/T0k3n-_abcdefghijklmnoq"]
    {
        let r = get(&s, path);
        assert!(r.starts_with("HTTP/1.1 404") && r.ends_with("\r\n\r\n"), "{path}: {r}");
    }
    let post = http(&s, &format!("POST /{TOKEN} HTTP/1.1\r\nHost: {}\r\nContent-Length: 0\r\n\r\n", s.address()));
    assert!(post.starts_with("HTTP/1.1 404"));
    let rebound = http(&s, &format!("GET /{TOKEN} HTTP/1.1\r\nHost: evil.example:80\r\n\r\n"));
    assert!(rebound.starts_with("HTTP/1.1 404"), "another Host");
    // A head too long is cut off without an answer.
    let huge = http(&s, &format!("GET /{TOKEN} HTTP/1.1\r\nHost: {}\r\nX: {}\r\n\r\n", s.address(), "a".repeat(10_000)));
    assert!(huge.is_empty());
}

#[test]
fn the_page_loads_nothing_from_anywhere() {
    let p = PAGE.to_ascii_lowercase();
    for bad in ["http:", "https:", "src=", "href=", "url(", "@import", "<link", "<img", "<iframe", "fetch(", "xmlhttprequest"] {
        assert!(!p.contains(bad), "{bad}");
    }
    assert_eq!(p.matches("://").count(), 0, "no address written in it");
    assert!(
        p.contains("location.protocol.replace(\"http\", \"ws\") + \"//\" + location.host + location.pathname + \"/ws\""),
        "the socket goes where the page came from"
    );
    assert_eq!(p.matches("new websocket(").count(), 1);
    assert!(p.contains("touch-action: none") && p.contains("user-scalable=no") && p.contains("wakelock"));
}

#[test]
fn a_device_gets_the_panel_and_its_moves_reach_the_sink_and_the_app() {
    let (s, got) = server();
    assert!(Device::open(&s, &format!("/{TOKEN}/ws"), "http://evil.example").is_err(), "another origin");
    assert!(Device::open(&s, "/nope/ws", &origin(&s)).is_err(), "a wrong token");
    let mut d = Device::open(&s, &format!("/{TOKEN}/ws"), &origin(&s)).unwrap();
    let m = d.message();
    assert_eq!(m["t"], "layout");
    assert_eq!(m["controls"][0], json!({"id": 1, "name": "Wobble", "kind": "pad", "v": [0.25, 0.75]}));
    assert_eq!(m["controls"][1]["kind"], "slider");
    wait_for("one device", || s.devices() == 1);
    // A move, a slider's (its second value is ignored), one out of range and one not in the panel.
    d.send(r#"{"t":"vs","v":[[1,0.5,2.0],[2,0.3,0.9],[9,0.1,0.1],[1,"x",0]]}"#);
    wait_for("the moves", || got.lock().unwrap().len() == 2);
    assert_eq!(*got.lock().unwrap(), [(1, [0.5, 1.0]), (2, [0.3, 0.5])]);
    assert_eq!(s.take_from_devices(), [(1, [0.5, 1.0]), (2, [0.3, 0.5])]);
    assert!(s.take_from_devices().is_empty());
    // Garbage is ignored, a ping answered.
    d.send("not json");
    d.c.write_all(&ws::client_frame(9, b"hey", [1, 2, 3, 4])).unwrap();
    loop {
        let (op, body) = d.next().unwrap();
        if op == 0xA {
            assert_eq!(body, b"hey");
            break;
        }
    }
    // The app changes a value, renames and adds: the device hears.
    s.publish(&[Ctl { id: 1, name: "Wobble".into(), pad: true }, Ctl { id: 2, name: "cut".into(), pad: false }], &[(2, [0.9, 0.5])]);
    loop {
        let m = d.message();
        if m["t"] == "vs" && m["v"].as_array().unwrap().iter().any(|x| x[0] == 2 && x[1].as_f64().unwrap() > 0.89) {
            break;
        }
    }
    s.publish(&[Ctl { id: 1, name: "wobble 2".into(), pad: true }, Ctl { id: 3, name: "new".into(), pad: false }], &[]);
    loop {
        let m = d.message();
        if m["t"] == "layout" {
            assert_eq!(m["controls"][0]["name"], "wobble 2");
            assert_eq!(m["controls"][0]["v"], json!([0.5, 1.0]), "values kept");
            assert_eq!(m["controls"][1]["id"], 3);
            break;
        }
    }
    // A value the devices already have is not sent again.
    s.publish(&[Ctl { id: 1, name: "wobble 2".into(), pad: true }, Ctl { id: 3, name: "new".into(), pad: false }], &[(1, [0.5, 1.0])]);
    assert_eq!(s.shared.state().seq, 4);
}

#[test]
fn every_device_hears_the_others() {
    let (s, _) = server();
    let mut a = Device::open(&s, &format!("/{TOKEN}/ws"), &origin(&s)).unwrap();
    let mut b = Device::open(&s, &format!("/{TOKEN}/ws"), &origin(&s)).unwrap();
    assert_eq!((a.message()["t"].clone(), b.message()["t"].clone()), (json!("layout"), json!("layout")));
    a.send(r#"{"t":"vs","v":[[1,0.9,0.1]]}"#);
    loop {
        let m = b.message();
        if m["t"] == "vs" {
            assert_eq!(m["v"][0][0], 1);
            assert!((m["v"][0][1].as_f64().unwrap() - 0.9).abs() < 1e-6);
            break;
        }
    }
}

#[test]
fn limits_hold() {
    let (s, got) = server();
    let path = format!("/{TOKEN}/ws");
    let mut devices: Vec<Device> = (0..MAX_DEVICES).map(|_| Device::open(&s, &path, &origin(&s)).unwrap()).collect();
    wait_for("eight devices", || s.devices() == MAX_DEVICES);
    let ninth = Device::open(&s, &path, &origin(&s)).err().unwrap();
    assert!(ninth.starts_with("HTTP/1.1 503"), "{ninth}");
    // A message past the limit ends the connection (1009), and frees the place.
    let mut d = devices.pop().unwrap();
    d.c.write_all(&ws::client_frame(1, &vec![b' '; MAX_MESSAGE + 1], [1, 2, 3, 4])).unwrap();
    loop {
        match d.next() {
            Some((8, body)) => {
                assert_eq!(body, 1009u16.to_be_bytes());
                break;
            }
            Some(_) => {}
            None => panic!("closed without a word"),
        }
    }
    wait_for("a place free", || s.devices() == MAX_DEVICES - 1);
    // A flood: no more than the burst and the rate let through.
    let mut d = devices.pop().unwrap();
    let t0 = Instant::now();
    let mut all = Vec::new();
    for i in 0..600 {
        all.extend(ws::client_frame(1, format!(r#"{{"t":"vs","v":[[2,{},0]]}}"#, f64::from(i) / 1000.0).as_bytes(), [5, 6, 7, 8]));
    }
    d.c.write_all(&all).unwrap();
    std::thread::sleep(Duration::from_millis(200));
    let took = t0.elapsed().as_secs_f64();
    let n = got.lock().unwrap().len();
    assert!(n as f64 <= BURST + RATE * took + 2.0 && n >= 100, "{n} moves in {took:.3} s");
}

#[test]
fn stopping_lets_every_device_go() {
    let (mut s, _) = server();
    let addr = s.address().to_string();
    let mut d = Device::open(&s, &format!("/{TOKEN}/ws"), &origin(&s)).unwrap();
    let _ = d.message();
    s.stop();
    loop {
        match d.next() {
            Some((8, _)) | None => break,
            Some(_) => {}
        }
    }
    assert!(
        TcpStream::connect(&addr).is_err() || {
            let mut c = TcpStream::connect(&addr).unwrap();
            c.set_read_timeout(Some(Duration::from_millis(500))).unwrap();
            let _ = c.write_all(b"GET / HTTP/1.1\r\n\r\n");
            let mut out = Vec::new();
            let _ = c.read_to_end(&mut out);
            out.is_empty()
        }
    );
}

#[test]
fn only_private_addresses_are_served() {
    for (ip, yes) in [
        ("192.168.1.5", true),
        ("10.0.0.2", true),
        ("172.20.1.1", true),
        ("169.254.3.3", true),
        ("127.0.0.1", true),
        ("8.8.8.8", false),
        ("172.32.0.1", false),
        ("fe80::1", true),
        ("fd00::1", true),
        ("2001:db8::1", false),
    ] {
        assert_eq!(private(ip.parse().unwrap()), yes, "{ip}");
    }
    // Listened on: private addresses only, never a public one or the IPv6-only stand-in.
    for (ip, yes) in [
        ("192.168.1.5", true),
        ("10.1.2.3", true),
        ("169.254.1.1", true),
        ("fd12::5", true),
        ("192.0.0.2", false),
        ("2a01:599::1", false),
        ("fe80::1", false),
        ("127.0.0.1", false),
    ] {
        assert_eq!(usable(ip.parse().unwrap()), yes, "{ip}");
    }
    if let Ok(ip) = lan_address() {
        assert!(usable(ip));
    }
    // Each start, a new token.
    assert_ne!(new_token().unwrap(), new_token().unwrap());
    assert_eq!(new_token().unwrap().len(), 22);
}

/// A connected device that says nothing costs nothing: its loop waits for it (an accepted
/// socket must not keep the listener's non-blocking mode, as it does on macOS and Windows).
#[test]
fn an_idle_device_does_not_spin() {
    let (s, _) = server();
    let mut d = Device::open(&s, &format!("/{TOKEN}/ws"), &origin(&s)).unwrap();
    let _ = d.message();
    std::thread::sleep(Duration::from_millis(50));
    let before = s.shared.turns.load(Ordering::Relaxed);
    std::thread::sleep(Duration::from_millis(200));
    let turns = s.shared.turns.load(Ordering::Relaxed) - before;
    // One turn per 10 ms wait: about 20; a spinning loop makes hundreds of thousands.
    assert!(turns <= 40, "{turns} turns in 200 ms");
}

/// The mobile canvas over the socket: fingers sound at once (the app not asked), and end when
/// the phone goes; the rest waits for the app.
#[test]
fn a_device_plays_the_canvas_and_leaving_lets_go() {
    let sink: Sink = Arc::new(|_, _| {});
    let sent: Arc<Mutex<Vec<Vec<u8>>>> = Arc::default();
    let out = Arc::clone(&sent);
    let jam = Jam::new(Arc::new(move |m: &[u8]| out.lock().unwrap().push(m.to_vec())), Arc::new(|| {}));
    jam.tune(jam::Tuning { inst: Some((3, 2)), pitches: vec![60, 64], repeat: None, filter: false });
    let s = Server::start_with(SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 0), sink, jam, TOKEN.into()).unwrap();
    s.tell(Topic::Canvas, json!({"t": "canvas"}).to_string());
    let mut d = Device::open(&s, &format!("/{TOKEN}/ws"), &origin(&s)).unwrap();
    while d.message()["t"] != "canvas" {}
    d.send(r#"{"t":"jam","a":"play","v":[[0,60],[1,64],[2,61]]}"#);
    wait_for("two notes on", || sent.lock().unwrap().len() == 2);
    assert!(sent.lock().unwrap().iter().all(|m| m[0] == 0x91), "on the instrument's channel");
    d.send(r#"{"t":"jam","a":"keep"}"#);
    wait_for("the ask", || s.jam_waiting() == 1);
    assert_eq!(s.take_jam(), [JamAsk::Keep]);
    drop(d);
    wait_for("both off", || sent.lock().unwrap().iter().filter(|m| m[0] == 0x81).count() == 2);
}

/// The page opens in the app's colours, its ground the status bar's too.
#[test]
fn the_page_is_filled_in_with_the_apps_colours() {
    let (s, _) = server();
    s.set_look(Look { dark: false, ground: "#ddd7cc".into(), vars: vec![("bg", "rgba(221,215,204,1)".into())] });
    let page = get(&s, &format!("/{TOKEN}"));
    assert!(!page.contains("{{"), "nothing left to fill in");
    assert!(page.contains(r##"name="theme-color" content="#ddd7cc""##) && page.contains("--bg:rgba(221,215,204,1);"));
}

/// A connection to the secure link of a phone that installed the certificate.
fn phone_tls(s: &Server, authority: &[u8]) -> rustls::StreamOwned<rustls::ClientConnection, TcpStream> {
    let host = s.secure_url().unwrap().trim_start_matches("https://").split_once('/').unwrap().0.to_string();
    let to: SocketAddr = host.parse().unwrap();
    let c = TcpStream::connect(to).unwrap();
    c.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
    rustls::StreamOwned::new(rustls::ClientConnection::new(cert::tests::trusting(authority), to.ip().into()).unwrap(), c)
}

#[test]
fn the_secure_link_plays_too_for_a_phone_that_installed_the_certificate() {
    let (mut s, got) = server();
    let route = format!("/{TOKEN}{CERT_ROUTE}");
    assert!(get(&s, &route).starts_with("HTTP/1.1 404") && s.secure_url().is_none(), "nothing before it is switched on");
    let dir = crate::tempdir::TempDir::new("phone-secure");
    let made = cert::secure(&dir, IpAddr::V4(Ipv4Addr::LOCALHOST)).unwrap();
    let authority = made.authority.clone();
    s.secure(made).unwrap();
    assert!(get(&s, &route).starts_with("HTTP/1.1 200"), "the certificate, from the plain link");
    assert!(get(&s, CERT_ROUTE).starts_with("HTTP/1.1 404"), "not without the token");
    let url = s.secure_url().unwrap();
    let host = url.trim_start_matches("https://").split_once('/').unwrap().0.to_string();

    let mut c = phone_tls(&s, &authority);
    c.write_all(format!("GET /{TOKEN} HTTP/1.1\r\nHost: {host}\r\n\r\n").as_bytes()).unwrap();
    let mut page = String::new();
    c.read_to_string(&mut page).unwrap();
    assert!(page.starts_with("HTTP/1.1 200") && page.contains(&format!("connect-src wss://{host};")));

    let ask = |origin: &str| {
        let mut c = phone_tls(&s, &authority);
        let head = format!(
            "GET /{TOKEN}/ws HTTP/1.1\r\nHost: {host}\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\nSec-WebSocket-Version: 13\r\nOrigin: {origin}\r\n\r\n"
        );
        c.write_all(head.as_bytes()).unwrap();
        let mut b = [0u8; 12];
        c.read_exact(&mut b).unwrap();
        (c, String::from_utf8_lossy(&b).to_string())
    };
    assert_eq!(ask(&format!("http://{host}")).1, "HTTP/1.1 404", "the plain page may not reach in");
    let (mut c, head) = ask(&format!("https://{host}"));
    assert_eq!(head, "HTTP/1.1 101");
    c.write_all(&ws::client_frame(1, br#"{"t":"vs","v":[[2,0.5,0.5]]}"#, [7, 1, 9, 3])).unwrap();
    c.flush().unwrap();
    wait_for("the control over TLS", || !got.lock().unwrap().is_empty());
}

#[test]
fn event_rows_are_kept_only_while_the_log_is_on_and_are_numbers() {
    let (s, got) = server();
    let mut d = Device::open(&s, &format!("/{TOKEN}/ws"), &origin(&s)).unwrap();
    let row = r#"{"t":"log","v":[[1,12.5,0,10,"x",30],[77,1],["../up",2]]}"#;
    d.send(row);
    d.send(r#"{"t":"vs","v":[[2,0.5,0.5]]}"#);
    wait_for("what came after them", || !got.lock().unwrap().is_empty());
    assert!(s.log_events(true).is_empty(), "off");
    d.send(row);
    let mut rows = Vec::new();
    wait_for("the rows", || {
        rows.extend(s.log_events(true));
        !rows.is_empty()
    });
    assert_eq!(rows.len(), 1, "the kinds there are only: {rows:?}");
    assert_eq!((rows[0].kind, rows[0].v), ("move", [12.5, 0.0, 10.0, 0.0, 30.0, 0.0, 0.0]));
}
