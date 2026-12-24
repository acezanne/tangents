use super::*;
use crate::app::Message;
use crate::app::roll::tests_support::app;
use crate::model::grid::CYCLE;
use crate::model::notes::NoteKey;
use crate::remote::jam::{Finger, Repeat};
use crate::remote::tests::{Device, origin, wait_for};
use serde_json::Value;
use std::net::{IpAddr, Ipv4Addr};

const Q: i64 = soundcraft_time::TICKS_PER_QUARTER;

/// An app with the link on, the song "playing" from its start (by the canvas' clock), and a
/// phone.
struct Rig {
    a: Tangents,
    d: Device,
    t0: Instant,
    /// The song's straight tick.
    t: i64,
}

fn rig(roll: bool) -> Rig {
    let mut a = app();
    if roll {
        let _ = a.update(Message::AddRollTrack);
    }
    a.phone_start(IpAddr::V4(Ipv4Addr::LOCALHOST));
    let s = a.phone.server.as_ref().unwrap();
    let path = s.url().trim_start_matches("http://").split_once('/').map(|(_, t)| format!("/{t}/ws")).unwrap();
    let d = Device::open(s, &path, &origin(s)).unwrap();
    let t0 = Instant::now();
    a.phone.canvas.repeat = None;
    a.phone.canvas.now = Some(t0);
    a.shot_play = Some(0);
    let mut r = Rig { a, d, t0, t: 0 };
    r.a.phone_tick();
    r
}

impl Rig {
    /// The song at straight tick `t` (it goes round), the app ticked on the way there.
    fn at(&mut self, t: i64) -> Instant {
        self.t = t;
        let rate = self.a.phone.canvas.clock.unwrap().rate;
        let when = self.t0 + Duration::from_secs_f64(t as f64 / rate);
        self.a.phone.canvas.now = Some(when);
        self.a.shot_play = Some(t.rem_euclid(self.a.studio.total_ticks()));
        self.a.phone_tick();
        when
    }

    /// `pitch` held from straight tick `a` to `b`.
    fn play(&mut self, pitch: u8, a: i64, b: i64) {
        for (t, held) in [(a, vec![Finger { id: 0, pitch, vel: 100, repeat: Repeat::Shared }]), (b, vec![])] {
            let when = self.at(t);
            self.a.phone.server.as_ref().unwrap().jam().fingers_at(7, &held, None, when);
        }
    }

    fn ask(&mut self, ask: &str) {
        self.d.send(&format!(r#"{{"t":"jam",{ask}}}"#));
        let s = self.a.phone.server.as_ref().unwrap();
        wait_for("the ask", || s.jam_waiting() > 0);
        self.a.phone_tick();
    }

    fn hear(&mut self, t: &str, ok: impl Fn(&Value) -> bool) -> Value {
        // (The lane is sent now and then while the song plays.)
        self.at(self.t + Q / 4);
        loop {
            let m = self.d.message();
            if m["t"] == t && ok(&m) {
                return m;
            }
        }
    }

    fn notes(&self) -> Vec<NoteKey> {
        let t = self.a.phone.canvas.inst.unwrap();
        let clip = self.a.studio.instruments().into_iter().chain(self.a.studio.roll_tracks()).find(|i| i.track == t).unwrap().clip;
        let mut n = self.a.studio.notes_of(clip);
        n.extend(self.a.studio.rendered_notes_of(clip).into_iter().map(|n| n.0));
        n.sort_by_key(|n| (n.start, n.pitch));
        n
    }
}

/// Two bars played, the second one picked, heard, picked anew, applied: on both kinds of
/// instrument, once in the undo history.
#[test]
fn bars_played_loop_on_the_instrument_and_are_kept_or_thrown_away() {
    for roll in [false, true] {
        let mut r = rig(roll);
        let m = r.hear("canvas", |_| true);
        let lines: Vec<u8> = m["lines"].as_array().unwrap().iter().map(|l| l[0].as_u64().unwrap() as u8).collect();
        let k = lines.iter().position(|p| *p >= 57).unwrap();
        let (p1, p2) = (lines[k], lines[k + 2]);
        assert_eq!(m["quant"], m["project"], "the project's grid to begin with");
        let before = r.notes();
        let depth = r.a.studio.engine.stack_serials().0.len();
        r.play(p1, 30, Q - 20);
        r.play(p2, CYCLE + Q + 25, CYCLE + 2 * Q - 30);
        let m = r.hear("lane", |m| m["notes"].as_array().is_some_and(|n| n.len() == 2 && n[1][2] == CYCLE + 2 * Q));
        assert_eq!((m["bars"].as_i64(), m["from"].as_i64()), (Some(2), Some(0)));
        assert_eq!(m["notes"][0], json!([p1, 0, Q]), "on the grid's lines");
        // The second bar: heard at once in every bar, only as an undo step more.
        r.ask(&format!(r#""a":"pick","v":[{CYCLE},{}]"#, 2 * CYCLE));
        r.hear("lane", |m| m["pick"] == json!([CYCLE, 2 * CYCLE]));
        assert_eq!(r.a.studio.engine.stack_serials().0.len(), depth + 1);
        let total = r.a.studio.total_ticks();
        let loops: Vec<NoteKey> = (0..total / CYCLE).map(|b| NoteKey { pitch: p2, start: b * CYCLE + Q, length: Q }).collect();
        let new = |r: &Rig| r.notes().into_iter().filter(|n| !before.contains(n)).collect::<Vec<_>>();
        assert_eq!(new(&r), loops, "roll: {roll}");
        // Both bars instead: still one step.
        r.ask(&format!(r#""a":"pick","v":[0,{}]"#, 2 * CYCLE));
        assert_eq!(r.a.studio.engine.stack_serials().0.len(), depth + 1);
        // (A piano roll's part is two bars long then, in an arrangement of one: all its notes.)
        let clip = r.a.studio.roll_tracks().first().map(|i| i.clip).filter(|_| roll);
        let all = clip.map_or_else(|| r.notes(), |c| r.a.studio.hand_notes_of(c).into_iter().map(|n| n.0).collect());
        let at = |p: u8| all.iter().filter(|n| n.pitch == p && !before.contains(n)).map(|n| n.start).min();
        assert_eq!((at(p1), at(p2)), (Some(0), Some(CYCLE + Q)), "one bar after the other: {all:?}");
        // Thrown away: as it was, the lane empty.
        r.ask(r#""a":"discard""#);
        assert_eq!(r.notes(), before);
        assert_eq!((r.a.studio.engine.stack_serials().0.len(), r.a.studio.total_ticks()), (depth, total));
        r.hear("lane", |m| m["bars"] == 0);
        // Played again, kept; one undo takes it all back.
        r.play(p1, 4 * CYCLE, 4 * CYCLE + Q);
        r.ask(&format!(r#""a":"pick","v":[{},{}]"#, 4 * CYCLE, 5 * CYCLE));
        r.ask(r#""a":"keep""#);
        assert!(r.a.rec.lane.is_none() && !new(&r).is_empty());
        r.a.history(false);
        r.a.sync();
        assert_eq!(r.notes(), before);
    }
}

#[test]
fn a_loop_tried_ends_with_the_apps_own_keys_and_the_link() {
    let mut r = rig(false);
    let p = r.hear("canvas", |_| true)["lines"][20][0].as_u64().unwrap() as u8;
    let before = r.notes();
    let pick = format!(r#""a":"pick","v":[0,{CYCLE}]"#);
    r.play(p, 0, Q);
    r.ask(&pick);
    assert_ne!(r.notes(), before);
    // Escape in the app: the phone hears that it is over.
    assert!(r.a.rec_escape());
    r.hear("lane", |m| m["pick"].is_null());
    assert_eq!(r.notes(), before);
    // The link switched off: thrown away.
    r.play(p, 2 * CYCLE, 2 * CYCLE + Q);
    r.ask(&format!(r#""a":"pick","v":[{},{}]"#, 2 * CYCLE, 3 * CYCLE));
    assert_ne!(r.notes(), before);
    r.a.phone_stop();
    assert!(r.a.rec.lane.is_none());
    assert_eq!(r.notes(), before);
}

#[test]
fn a_quantisation_chosen_moves_the_loop_tried() {
    let mut r = rig(false);
    let p = r.hear("canvas", |_| true)["lines"][20][0].as_u64().unwrap() as u8;
    let before = r.notes();
    r.play(p, Q / 2, Q);
    r.ask(&format!(r#""a":"pick","v":[0,{CYCLE}]"#));
    let first = |r: &Rig| r.notes().into_iter().find(|n| !before.contains(n)).unwrap();
    assert_eq!(first(&r).start, Q / 2);
    r.ask(r#""a":"quant","v":"1/4""#);
    assert_eq!(first(&r).start % Q, 0);
    // Back to the project's.
    r.ask(r#""a":"quant","v":null"#);
    assert_eq!(first(&r).start, Q / 2);
}

#[test]
fn an_empty_bar_and_a_take_in_the_app_are_refused_with_a_word() {
    let mut r = rig(false);
    let p = r.hear("canvas", |_| true)["lines"][20][0].as_u64().unwrap() as u8;
    r.play(p, 0, Q);
    r.play(p, 2 * CYCLE, 2 * CYCLE + Q);
    let before = r.notes();
    r.ask(&format!(r#""a":"pick","v":[{CYCLE},{}]"#, 2 * CYCLE));
    r.hear("canvas", |m| m["note"].is_string());
    assert_eq!(r.notes(), before);
    // The lane is as it was.
    assert_eq!(r.a.phone.server.as_ref().unwrap().jam().log().notes.len(), 2);
}
