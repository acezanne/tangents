//! The recording remote on 127.0.0.1: what reaches the app, and what devices hear.

use super::tests::{Device, origin, wait_for};
use super::*;
use std::net::Ipv4Addr;

const TOKEN: &str = "R3c-_abcdefghijklmnopqr";

fn server() -> Server {
    let sink: Sink = Arc::new(|_, _| {});
    Server::start_with(SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 0), sink, Jam::silent(), TOKEN.into()).unwrap()
}

fn device(s: &Server) -> Device {
    Device::open(s, &format!("/{TOKEN}/ws"), &origin(s)).unwrap()
}

fn view(track: u64) -> RecView {
    RecView {
        track,
        name: "Audio 1".into(),
        color: [0x6f, 0xe0, 0xc8],
        take: TakeView::Idle,
        monitor: false,
        note: None,
    }
}

/// The next message of kind `t` that `ok` accepts.
fn hear(d: &mut Device, t: &str, ok: impl Fn(&Value) -> bool) -> Value {
    loop {
        let m = d.message();
        if m["t"] == t && ok(&m) {
            return m;
        }
    }
}

/// Sends `asks`, then a marker the app is sure to take, and waits for it: whatever of `asks`
/// was taken is in by then (one connection's messages are taken in order).
fn asked(s: &Server, d: &mut Device, track: u64, asks: &[&str]) -> Vec<(u64, RecAction)> {
    for a in asks {
        d.send(a);
    }
    d.send(&format!(r#"{{"t":"rec","track":{track},"a":"cancel"}}"#));
    let mut got = Vec::new();
    wait_for("the marker", || {
        got.extend(s.take_rec());
        got.last() == Some(&(track, RecAction::Cancel))
    });
    got.pop();
    got
}

#[test]
fn without_an_open_helper_a_device_can_ask_nothing() {
    let s = server();
    let mut d = device(&s);
    assert_eq!(hear(&mut d, "rec", |_| true)["rec"], Value::Null, "no helper: none shown");
    for a in ["start", "stop", "cancel"] {
        d.send(&format!(r#"{{"t":"rec","track":5,"a":"{a}"}}"#));
    }
    d.send(r#"{"t":"rec","track":5,"a":"wait","v":3}"#);
    // The device is still heard (its control move arrives), its asks were not kept.
    s.publish(&[Ctl { id: 1, name: "x".into(), pad: false }], &[]);
    d.send(r#"{"t":"vs","v":[[1,0.4,0]]}"#);
    wait_for("the move", || s.moved(1));
    assert!(s.take_rec().is_empty());
    // A helper opens and closes again: asks for it after it closed are not kept either.
    s.publish_rec(Some(&view(5)), None);
    hear(&mut d, "rec", |m| m["rec"]["track"] == 5);
    s.publish_rec(None, None);
    hear(&mut d, "rec", |m| m["rec"].is_null());
    d.send(r#"{"t":"rec","track":5,"a":"start"}"#);
    d.send(r#"{"t":"vs","v":[[1,0.6,0]]}"#);
    wait_for("the move", || s.take_from_devices().iter().any(|m| m.1[0] > 0.55));
    assert!(s.take_rec().is_empty());
}

#[test]
fn asks_are_for_the_open_helper_only_and_values_stay_in_its_ranges() {
    let s = server();
    let mut d = device(&s);
    s.publish_rec(Some(&view(5)), None);
    hear(&mut d, "rec", |m| m["rec"]["track"] == 5);
    let got = asked(
        &s,
        &mut d,
        5,
        &[
            r#"{"t":"rec","track":5,"a":"start"}"#,
            r#"{"t":"rec","track":6,"a":"start"}"#,
            r#"{"t":"rec","track":5,"a":"monitor","v":true}"#,
            r#"{"t":"rec","track":5,"a":"stop"}"#,
        ],
    );
    assert_eq!(got, [(5, RecAction::Start), (5, RecAction::Monitor(true)), (5, RecAction::Stop)]);
    // Malformed asks are dropped, and the connection goes on.
    let bad = [
        r#"{"t":"rec"}"#,
        r#"{"t":"rec","track":5}"#,
        r#"{"t":"rec","track":"5","a":"start"}"#,
        r#"{"t":"rec","track":-5,"a":"start"}"#,
        r#"{"t":"rec","track":5,"a":"open"}"#,
        r#"{"t":"rec","track":5,"a":"gain","v":24}"#,
        r#"{"t":"rec","track":5,"a":"channel","v":3}"#,
        r#"{"t":"rec","track":5,"a":"monitor","v":"yes"}"#,
        r#"{"t":"rec","track":5,"a":"monitor"}"#,
        // An older page's settings, gone from the helper.
        r#"{"t":"rec","track":5,"a":"wait","v":3}"#,
        r#"{"t":"rec","track":5,"a":"bars","v":2}"#,
        r#"{"t":"rec","track":5,"a":"click","v":true}"#,
        r#"{"t":"rec","track":5,"a":["start"]}"#,
        r#"{"t":"rec","track":5,"a":"wait","v":{"deep":[[[[[[]]]]]]}}"#,
        r#"["rec",5,"start"]"#,
        "{\"t\":\"rec\",\"track\":5,\"a\":\"st\u{0}art\"}",
    ];
    let none = asked(&s, &mut d, 5, &bad);
    assert!(none.is_empty(), "{none:?}");
    // Asks waiting for the app are bounded.
    for _ in 0..rec::MAX_PENDING + 10 {
        d.send(r#"{"t":"rec","track":5,"a":"start"}"#);
    }
    d.send(r#"{"t":"vs","v":[]}"#);
    std::thread::sleep(Duration::from_millis(100));
    assert_eq!(s.take_rec().len(), rec::MAX_PENDING);
}

#[test]
fn every_device_hears_the_helper_as_the_app_changes_it() {
    let s = server();
    let (mut a, mut b) = (device(&s), device(&s));
    let mut v = view(5);
    v.name = "a name far longer than any track name should ever be shown on a phone".into();
    s.publish_rec(Some(&v), Some([0.5, 0.75]));
    for d in [&mut a, &mut b] {
        let m = hear(d, "rec", |m| !m["rec"].is_null());
        assert_eq!(m["rec"]["color"], "#6fe0c8");
        assert_eq!(m["rec"]["take"], json!({"s": "idle"}));
        assert_eq!(m["rec"]["monitor"], json!(false));
        assert!(m["rec"]["name"].as_str().unwrap().chars().count() <= NAME_LEN);
        hear(d, "meter", |m| m["v"] == json!([0.5, 0.75]));
    }
    // A take recording, then being kept: both devices follow.
    v.take = TakeView::Recording { bars: 3, secs: 7 };
    s.publish_rec(Some(&v), None);
    for d in [&mut a, &mut b] {
        let m = hear(d, "rec", |m| m["rec"]["take"]["s"] == "recording");
        assert_eq!(m["rec"]["take"], json!({"s": "recording", "bars": 3, "secs": 7}));
        assert_eq!(hear(d, "meter", |_| true)["v"], Value::Null, "no input, no meter");
    }
    v.take = TakeView::Keeping;
    s.publish_rec(Some(&v), None);
    let m = hear(&mut b, "rec", |m| m["rec"]["take"]["s"] == "keeping");
    assert_eq!(m["rec"]["take"], json!({"s": "keeping"}));
    // The same helper again is no news.
    let seq = s.shared.state().rec_seq;
    s.publish_rec(Some(&v), None);
    assert_eq!(s.shared.state().rec_seq, seq);
    // Closed: gone from every device.
    s.publish_rec(None, None);
    for d in [&mut a, &mut b] {
        hear(d, "rec", |m| m["rec"].is_null());
    }
}

#[test]
fn the_meter_is_sent_no_more_often_than_its_rate() {
    let s = server();
    let mut d = device(&s);
    s.publish_rec(Some(&view(5)), Some([0.0, 0.0]));
    hear(&mut d, "meter", |m| m["v"] == json!([0.0, 0.0]));
    let t0 = Instant::now();
    let mut n = 0;
    while t0.elapsed() < Duration::from_millis(400) {
        n += 1;
        s.publish_rec(Some(&view(5)), Some([(n % 100) as f32 / 100.0, 0.5]));
        std::thread::sleep(Duration::from_millis(2));
    }
    s.publish_rec(None, None);
    let mut heard = 0;
    loop {
        let m = d.message();
        if m["t"] == "rec" {
            break;
        }
        heard += usize::from(m["t"] == "meter");
    }
    let most = (400.0 / rec::METER_EVERY.as_millis() as f64).ceil() as usize + 1;
    assert!(n > 4 * most && heard <= most && heard >= 2, "{heard} meter messages for {n} changes");
}
