use super::super::super::record::RecMsg;
use super::super::super::{Message, Tangents};
use crate::app::roll::tests_support::app;
use crate::remote::tests::{Device, origin, wait_for};
use serde_json::Value;
use soundcraft_engine::model::TrackId;
use soundcraft_playback::record::Recorder;
use std::net::{IpAddr, Ipv4Addr};

struct Rig {
    a: Tangents,
    t: TrackId,
    d: Device,
    bar: i64,
}

/// An app with an audio track on a detached input, the free clock still half a bar in, and a
/// device on the link (on loopback).
fn rig() -> Rig {
    let mut a = app();
    let _ = a.update(Message::AddAudio);
    let t = a.audio.first().map(|x| x.track).unwrap();
    let rate = a.studio.engine.session().sample_rate.hz();
    a.use_recorder(Recorder::detached(rate, 2));
    let bar = a.studio.samples_at(a.studio.ticks_per_bar());
    let origin_at = a.studio.samples_at(a.studio.loop_range().0);
    a.rec.fake_clock = Some((origin_at + bar / 2, 1_000_000_000));
    a.phone_start(IpAddr::V4(Ipv4Addr::LOCALHOST));
    let s = a.phone.server.as_ref().unwrap();
    let path = s.url().trim_start_matches("http://").split_once('/').map(|(_, t)| format!("/{t}/ws")).unwrap();
    let d = Device::open(s, &path, &origin(s)).unwrap();
    Rig { a, t, d, bar }
}

impl Rig {
    /// The next helper message `ok` accepts, ticking the app meanwhile.
    fn hear(&mut self, ok: impl Fn(&Value) -> bool) -> Value {
        self.a.phone_tick();
        loop {
            let m = self.d.message();
            if m["t"] == "rec" && ok(&m["rec"]) {
                return m["rec"].clone();
            }
        }
    }

    /// The device asks, the server takes it, the app applies it at its tick.
    fn ask(&mut self, a: &str) {
        self.d.send(&format!(r#"{{"t":"rec","track":{},{a}}}"#, self.t.0));
        let s = self.a.phone.server.as_ref().unwrap();
        wait_for("the ask", || s.rec_waiting() > 0);
        self.a.phone_tick();
    }

    /// The device asks while the server is to refuse it.
    fn ask_refused(&mut self, a: &str) {
        self.d.send(&format!(r#"{{"t":"rec","track":{},{a}}}"#, self.t.0));
        std::thread::sleep(std::time::Duration::from_millis(60));
        assert_eq!(self.a.phone.server.as_ref().unwrap().rec_waiting(), 0, "{a}");
        self.a.phone_tick();
    }

    fn take_state(&mut self, s: &str) -> Value {
        self.hear(|r| r["take"]["s"] == s)
    }

    /// The free clock moved to `p`.
    fn at(&mut self, p: i64) {
        let (_, ns) = self.a.rec.fake_clock.unwrap();
        self.a.rec.fake_clock = Some((p, ns));
    }
}

#[test]
fn a_phone_is_a_remote_for_the_open_recording_helper_both_ways() {
    let mut r = rig();
    assert!(r.hear(|_| true).is_null(), "no helper: nothing shown");
    r.ask_refused(r#""a":"start""#);
    assert!(r.a.rec.take.is_none(), "no helper: nothing started");
    // The helper opens in the app: the phone shows it.
    let _ = r.a.update(Message::Rec(RecMsg::Toggle(r.t.0)));
    let v = r.hear(|r| !r.is_null());
    assert_eq!((v["track"].as_u64(), v["take"]["s"].as_str()), (Some(r.t.0), Some("idle")));
    // Settings from the phone reach the helper; those from the app reach the phone.
    r.ask(r#""a":"wait","v":3"#);
    r.ask(r#""a":"bars","v":null"#);
    r.ask(r#""a":"monitor","v":true"#);
    let rec = r.a.rec_of(r.t);
    assert_eq!((rec.wait, rec.bars, rec.monitor), (3, None, true));
    r.hear(|v| v["wait"] == 3 && v["bars"].is_null() && v["monitor"] == true);
    let _ = r.a.update(Message::Rec(RecMsg::UntilStopped(r.t.0)));
    r.hear(|v| v["bars"] == 2);
    r.ask(r#""a":"bars","v":5"#);
    r.ask(r#""a":"wait","v":0"#);
    let rec = r.a.rec_of(r.t);
    assert_eq!((rec.wait, rec.bars), (0, Some(5)));
    r.ask(r#""a":"wait","v":1"#);
    // Start, as the helper's button: a take counting in; stop calls it off, as space does.
    r.ask(r#""a":"start""#);
    let start = r.a.rec.take.as_ref().map(|k| k.start).expect("a take");
    let v = r.take_state("waiting");
    assert!(v["take"]["bars"].as_i64().unwrap() + v["take"]["beats"].as_i64().unwrap() > 0, "{v}");
    r.ask(r#""a":"stop""#);
    assert!(r.a.rec.take.is_none());
    r.hear(|v| v["take"]["s"] == "idle" && v["note"] == "take called off before it began");
    // Again, into its second bar: stop keeps the whole bar so far.
    r.ask(r#""a":"start""#);
    let take_start = r.a.rec.take.as_ref().map(|k| k.start).unwrap();
    assert_eq!(take_start, start, "the same bar line as the first time");
    r.at(take_start + r.bar + r.bar / 2);
    let v = r.take_state("recording");
    assert_eq!((v["take"]["bar"].as_i64(), v["take"]["of"].as_i64()), (Some(2), Some(5)));
    r.ask(r#""a":"stop""#);
    assert_eq!(r.a.rec.take.as_ref().and_then(|k| k.stopping).map(|s| s.0), Some(1));
    r.take_state("keeping");
    // Discard, as esc.
    r.ask(r#""a":"cancel""#);
    assert!(r.a.rec.take.is_none());
    r.hear(|v| v["note"] == "take cancelled");
    // The helper closes: gone from the phone, and its asks do nothing.
    let _ = r.a.update(Message::Rec(RecMsg::Toggle(r.t.0)));
    r.hear(Value::is_null);
    r.ask_refused(r#""a":"start""#);
    r.ask_refused(r#""a":"wait","v":7"#);
    assert!(r.a.rec.take.is_none() && r.a.rec_of(r.t).wait == 1);
}

#[test]
fn an_ask_for_a_helper_that_is_no_longer_open_does_nothing() {
    let mut r = rig();
    let _ = r.a.update(Message::AddAudio);
    let other = r.a.audio.iter().map(|x| x.track).find(|&x| x != r.t).unwrap();
    let _ = r.a.update(Message::Rec(RecMsg::Toggle(r.t.0)));
    r.hear(|v| !v.is_null());
    // The helper moves to the other track before the app takes the phone's start.
    r.d.send(&format!(r#"{{"t":"rec","track":{},"a":"start"}}"#, r.t.0));
    let s = r.a.phone.server.as_ref().unwrap();
    wait_for("the ask", || s.rec_waiting() > 0);
    let _ = r.a.update(Message::Rec(RecMsg::Toggle(other.0)));
    r.a.phone_tick();
    assert!(r.a.rec.take.is_none());
    r.hear(|v| v["track"].as_u64() == Some(other.0));
}
