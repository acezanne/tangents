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

    /// The input fed up to free-clock `p`, the clock moved there, the app ticked.
    fn at(&mut self, p: i64) {
        let (h, ns) = self.a.rec.fake_clock.unwrap();
        let rate = i64::from(self.a.studio.engine.session().sample_rate.hz());
        let r = self.a.rec.recorder.as_ref().unwrap();
        let mut q = h;
        while q < p {
            let n = (p - q).min(4096);
            let data: Vec<f32> = (0..n).flat_map(|_| [0.25f32, 0.25]).collect();
            r.feed(&data, (ns as i64 + (q - h) * 1_000_000_000 / rate) as u64);
            q += n;
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
        self.a.rec.fake_clock = Some((p, (ns as i64 + (p - h) * 1_000_000_000 / rate) as u64));
        self.a.rec_tick();
    }
}

#[test]
fn a_phone_is_a_remote_for_the_open_recording_helper_both_ways() {
    let mut r = rig();
    assert!(r.hear(|_| true).is_null(), "no helper: nothing shown");
    r.ask_refused(r#""a":"start""#);
    assert!(r.a.rec.take.is_none(), "no helper: nothing started");
    // Rec in the app: a take records at once, and the phone shows it.
    let _ = r.a.update(Message::Rec(RecMsg::Toggle(r.t.0)));
    let start = r.a.rec.take.as_ref().map(|k| k.start).expect("a take");
    let v = r.hear(|r| !r.is_null());
    assert_eq!((v["track"].as_u64(), v["take"]["s"].as_str()), (Some(r.t.0), Some("recording")));
    // Monitoring from the phone reaches the helper; the app's reaches the phone.
    r.ask(r#""a":"monitor","v":true"#);
    assert!(r.a.rec_of(r.t).monitor);
    r.hear(|v| v["monitor"] == true);
    // Two and a half bars in: stop keeps the whole bars played, the helper stays open.
    r.at(start + 2 * r.bar + r.bar / 2);
    let v = r.take_state("recording");
    assert_eq!(v["take"]["bars"].as_i64(), Some(2));
    r.ask(r#""a":"stop""#);
    r.a.rec_tick();
    assert!(r.a.rec.lane.is_none() && r.a.rec.open == Some(r.t), "{:?}", r.a.status);
    assert!(r.a.audio_of(r.t).unwrap().source.is_some(), "kept");
    r.hear(|v| v["take"]["s"] == "idle" && v["note"].as_str().is_some_and(|n| n.starts_with("kept ")));
    let first = r.a.audio_of(r.t).unwrap().source;
    // Again from the phone: thrown away, as esc; the first take stays.
    r.ask(r#""a":"start""#);
    r.take_state("recording");
    r.ask(r#""a":"cancel""#);
    assert!(r.a.rec.take.is_none() && r.a.rec.lane.is_none());
    r.hear(|v| v["note"] == "take thrown away");
    assert_eq!(r.a.audio_of(r.t).unwrap().source, first);
    // The rec button closes the helper: gone from the phone, and its asks do nothing.
    let _ = r.a.update(Message::Rec(RecMsg::Toggle(r.t.0)));
    r.hear(Value::is_null);
    r.ask_refused(r#""a":"start""#);
    assert!(r.a.rec.take.is_none());
}

#[test]
fn an_ask_for_a_helper_that_is_no_longer_open_does_nothing() {
    let mut r = rig();
    let _ = r.a.update(Message::AddAudio);
    let other = r.a.audio.iter().map(|x| x.track).find(|&x| x != r.t).unwrap();
    let _ = r.a.update(Message::Rec(RecMsg::Toggle(r.t.0)));
    r.hear(|v| !v.is_null());
    // The take is thrown away and another track records before the app takes the phone's stop.
    r.d.send(&format!(r#"{{"t":"rec","track":{},"a":"stop"}}"#, r.t.0));
    let s = r.a.phone.server.as_ref().unwrap();
    wait_for("the ask", || s.rec_waiting() > 0);
    assert!(r.a.rec_escape());
    let _ = r.a.update(Message::Rec(RecMsg::Toggle(other.0)));
    r.a.phone_tick();
    assert!(r.a.rec.lane.as_ref().is_some_and(|l| l.track == other && l.capturing()), "the other's take goes on");
    r.hear(|v| v["track"].as_u64() == Some(other.0));
}
