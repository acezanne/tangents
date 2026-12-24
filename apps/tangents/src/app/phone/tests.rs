use super::*;
use crate::app::perf::PerfMsg;
use crate::app::perf::tests::{level, pad_on_volume, tone};
use crate::app::roll::tests_support::app;
use crate::remote::tests::{Device, origin, wait_for};
use crate::ui::perf::SurfaceInput;
use std::net::Ipv4Addr;

fn on(a: &mut Tangents) -> String {
    a.phone_start(IpAddr::V4(Ipv4Addr::LOCALHOST));
    let s = a.phone.server.as_ref().expect("on");
    s.url().trim_start_matches("http://").split_once('/').map(|(_, t)| format!("/{t}/ws")).unwrap()
}

/// The next message of kind `t` that `ok` accepts, ticking the app meanwhile.
fn hear(a: &mut Tangents, d: &mut Device, t: &str, ok: impl Fn(&serde_json::Value) -> bool) -> serde_json::Value {
    a.phone_tick();
    loop {
        let m = d.message();
        if m["t"] == t && ok(&m) {
            return m;
        }
    }
}

#[test]
fn the_link_is_off_until_switched_on_and_a_phone_plays_the_panel() {
    let mut a = app();
    assert!(a.phone.server.is_none(), "off by default");
    tone(&mut a);
    let id = pad_on_volume(&mut a);
    let path = on(&mut a);
    let _ = a.view();
    assert!(a.phone.qr.as_ref().is_some_and(|q| q.version <= 5), "a code for the link");
    let s = a.phone.server.as_ref().unwrap();
    let mut d = Device::open(s, &path, &origin(s)).unwrap();
    let m = hear(&mut a, &mut d, "layout", |_| true);
    assert_eq!(m["controls"][0]["id"], id);
    assert_eq!(m["controls"][0]["name"], "pad 1");
    // The phone moves the pad: the panel's value, and the sound, follow.
    d.send(&format!(r#"{{"t":"vs","v":[[{id},1.0,0.3]]}}"#));
    wait_for("the move", || a.phone.server.as_ref().unwrap().moved(id));
    a.phone_tick();
    assert_eq!(a.projects.meta.perf.value(id), [1.0, 0.3], "kept in the project like a drag");
    let loud = level(&a);
    d.send(&format!(r#"{{"t":"vs","v":[[{id},0.0,0.3]]}}"#));
    wait_for("the move", || a.phone.server.as_ref().unwrap().moved(id));
    a.phone_tick();
    let quiet = level(&a);
    assert!(quiet < loud * 0.01 && loud > 1e-3, "{quiet} vs {loud}");
    // Its own move is not sent back as the app's.
    let seq = a.phone.server.as_ref().unwrap().seq();
    a.phone_tick();
    assert_eq!(a.phone.server.as_ref().unwrap().seq(), seq);
    // A drag on the panel, a rename, a new slider: the phone hears each.
    let _ = a.update(Message::Perf(PerfMsg::Surface(id, SurfaceInput::Set([0.7, 0.2]))));
    hear(&mut a, &mut d, "vs", |m| m["v"].as_array().unwrap().iter().any(|x| x[0] == id && (x[1].as_f64().unwrap() - 0.7).abs() < 1e-6));
    let _ = a.update(Message::Perf(PerfMsg::Name(id, "wobble".into())));
    hear(&mut a, &mut d, "layout", |m| m["controls"][0]["name"] == "wobble");
    let _ = a.update(Message::Perf(PerfMsg::NameDone));
    let _ = a.update(Message::Perf(PerfMsg::Add(PerfKind::Slider)));
    let m = hear(&mut a, &mut d, "layout", |m| m["controls"].as_array().unwrap().len() == 2);
    assert_eq!(m["controls"][1]["kind"], "slider");
    let _ = a.update(Message::Perf(PerfMsg::Remove(id)));
    hear(&mut a, &mut d, "layout", |m| m["controls"].as_array().unwrap().len() == 1);
    // Off: the phone is let go, the code gone.
    let _ = a.update(Message::Phone(PhoneMsg::Toggle));
    assert!(a.phone.server.is_none() && a.phone.qr.is_none());
    loop {
        match d.next() {
            Some((8, _)) | None => break,
            Some(_) => {}
        }
    }
    let _ = a.view();
}

/// When the computer's address changes the link moves to the new one (a new link to show); when
/// it has none the panel says so and the link waits.
#[test]
fn the_link_follows_the_network() {
    let mut a = app();
    a.phone_recheck(Err("no network".into()));
    assert!(a.phone.error.is_none(), "nothing to follow while off");
    // Loopback addresses stand in for the network's: the link is on one, the network gives another.
    a.phone.follow_loopback = true;
    let ip = IpAddr::V4(Ipv4Addr::LOCALHOST);
    a.phone_start(ip);
    let first = a.phone.link.clone();
    a.phone_recheck(Err("no network: join a wi-fi or wired network".into()));
    assert!(a.phone.error.as_ref().is_some_and(|e| e.starts_with("the network changed")), "{:?}", a.phone.error);
    assert_eq!(a.phone.link, first, "it waits on the old address");
    a.phone_recheck(Ok(ip));
    assert!(a.phone.error.is_none(), "back");
    a.phone_recheck(Ok(IpAddr::V6(std::net::Ipv6Addr::LOCALHOST)));
    assert_ne!(a.phone.link, first, "a new link");
    assert!(a.phone.link.contains("[::1]"), "{}", a.phone.link);
    a.phone_stop();
}

#[test]
fn how_a_phone_plays_is_kept_for_the_next_start_and_the_log_goes_to_the_log_folder() {
    let dir = crate::tempdir::TempDir::new("phone-setup");
    let with_store = || {
        let mut a = app();
        a.projects.store = Some(crate::model::project::Store::new(dir.to_path_buf()));
        a.phone_start(IpAddr::V4(Ipv4Addr::LOCALHOST));
        a
    };
    let mut a = with_store();
    a.phone_prefs(&[("flip", 1.0), ("log", 1.0)]);
    a.phone_tick();
    let logs: Vec<_> = std::fs::read_dir(crate::applog::folder(a.projects.store.as_ref().unwrap().data())).unwrap().collect();
    assert_eq!(logs.len(), 1);
    // The secure link: its code is the one shown, and at the next start too.
    let plain = a.phone.link.clone();
    let _ = a.update(Message::Phone(PhoneMsg::Secure));
    assert!(a.phone.link.starts_with("https:") && plain.starts_with("http:"), "{:?}", a.status);
    a.phone_stop();
    let mut b = with_store();
    assert!(b.phone.link.starts_with("https:"));
    let store = b.projects.store.as_ref().unwrap();
    assert_eq!(store.prefs().phone, std::collections::BTreeMap::from([("flip".to_string(), 1.0)]), "the log is off again");
    let _ = b.update(Message::Phone(PhoneMsg::Secure));
    assert!(b.phone.link.starts_with("http:"));
    b.phone_stop();
}
