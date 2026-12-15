//! Through the window's real widgets (the offscreen `look` harness): a fader's and a pad's drag
//! in the inspector and in the hotspots panel work at the first press and go on while the lane
//! opens under their row mid-drag; the lane's picks work by pointer.

use super::*;
use crate::ui::knob::KnobInput;
use crate::ui::xy::XyInput;
use crate::ui::knob::KnobEvent;
use crate::app::hotspots::{RowKind, row_key};
use crate::look::Look;
use iced::{Event, Point, mouse};

const PRESS: Event = Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left));
const RELEASE: Event = Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left));

fn to(look: &mut Look, p: Point) {
    look.step(&format!("move={},{}", p.x, p.y)).unwrap();
}

fn window() -> Option<Look> {
    let mut look = Look::new(Tangents::boot(None)).ok()?;
    let _ = look.app.update(Message::Mix(MixMsg::Tab(Channel::Inst(0))));
    look.settle(&[]);
    Some(look)
}

/// Where in the inspector a press makes a message `hit` takes (its row's wrapper included).
fn find(look: &mut Look, from_y: f32, hit: impl Fn(&Message) -> bool) -> Option<Point> {
    // Clear of the headers' buttons (a probe's press, let go, would press them).
    let x0 = look.app.view.window_w - look.app.view.pane_w + 70.0;
    let x1 = x0 + look.app.view.pane_w * 0.55;
    let mut y = from_y;
    while y < 890.0 {
        let mut x = x0;
        while x < x1 {
            let p = Point::new(x, y);
            let found = look.press_messages(p).iter().any(&hit);
            look.settle(&[RELEASE]);
            if found {
                // The probe's press is no first click of a double-click.
                std::thread::sleep(Duration::from_millis(400));
                return Some(p);
            }
            x += 9.0;
        }
        y += 9.0;
    }
    None
}

fn in_row(m: &Message, hot: bool, inner: impl Fn(&Message) -> bool) -> bool {
    match m {
        Message::InRow(r, m) if r.hot == hot => match &**m {
            Message::Hot(HotMsg::Via(_, m)) if hot => inner(m),
            m => !hot && inner(m),
        },
        _ => false,
    }
}

fn osc_mix(m: &Message) -> bool {
    matches!(crate::app::bind::applied(m), Message::Knob(KnobEvent { id: "osc_mix", input: KnobInput::Begin }))
}

fn filter_pad(m: &Message) -> bool {
    matches!(crate::app::bind::applied(m), Message::SynthPad(crate::ui::synth_pads::Which::Filter, XyInput::Begin(_)))
}

/// Pressed at `from`, moved by `by` in six steps (the value after each), let go.
fn drag(look: &mut Look, from: Point, by: (f32, f32), value: impl Fn(&Look) -> f32) -> Vec<f32> {
    to(look, from);
    look.settle(&[PRESS]);
    let mut out = vec![value(look)];
    for k in 1..=6 {
        let f = k as f32 / 6.0;
        to(look, Point::new(from.x + by.0 * f, from.y + by.1 * f));
        out.push(value(look));
    }
    look.settle(&[RELEASE]);
    out
}

fn param(look: &Look, id: &str) -> f32 {
    look.app.studio.param_of(look.app.studio.synth, id).unwrap()
}

/// The values went one way all along and kept going after the lane opened (at the first step).
fn kept_going(v: &[f32], up: bool) {
    let step = |a: f32, b: f32| if up { b > a } else { b < a };
    assert!(v.windows(2).skip(1).all(|w| step(w[0], w[1])), "moved at every step, the lane open from the first: {v:?}");
}

fn grace(look: &mut Look) {
    look.app.auto.skew += GRACE + Duration::from_millis(100);
    look.settle(&[]);
}

#[test]
fn a_fader_drags_on_while_the_lane_opens_and_the_lane_picks_by_pointer() {
    let Some(mut look) = window() else {
        eprintln!("no GPU: skipped");
        return;
    };
    // The pads folded: the oscillators' row in view.
    let key = row_key(&look.app.chan_key(Channel::Inst(0)), &RowKind::SynthPads);
    let _ = look.app.update(Message::Hot(HotMsg::Fold(key)));
    look.app.studio.reset_history();
    look.settle(&[]);
    let p = find(&mut look, 600.0, |m| in_row(m, false, osc_mix)).expect("the mix fader");
    let v = drag(&mut look, p, (0.0, 40.0), |l| param(l, "osc_mix"));
    kept_going(&v, false);
    let l = look.app.auto.lane.as_ref().expect("the lane opened");
    assert_eq!(l.row.key, row_key(&look.app.chan_key(Channel::Inst(0)), &RowKind::Osc));
    assert_eq!(look.app.studio.engine.undo_history().len(), 1, "one drag, one step");
    grace(&mut look);
    assert!(!look.app.auto.lane.as_ref().unwrap().capturing());
    // The lane is under the fader: a click on its upper half picks a beat.
    // (Below the faders' readouts: a press there would move a fader and open its own lane.)
    let lane = find(&mut look, p.y + 85.0, |m| matches!(m, Message::Auto(AutoMsg::Lane(LaneInput::Pick { bars: false, .. })))).expect("the lane");
    to(&mut look, lane);
    look.settle(&[PRESS]);
    look.settle(&[RELEASE]);
    let r = look.app.auto.lane.as_ref().unwrap().region.expect("picked");
    assert_eq!(r.unit, 1.0);
    assert!(!look.app.matrix.preview.is_empty(), "it loops at once");
    // A drag along its lower half picks bars.
    // (Clear of the picked loop's start handle, which sits at the lane's left edge where the
    // first pick was made and takes presses over most of the lane's height there.)
    let low = Point::new(lane.x + 60.0, lane.y + scope_lane::HEIGHT * 0.8);
    look.step(&format!("drag={},{},{},{}", low.x, low.y, low.x + 30.0, low.y)).unwrap();
    assert_eq!(look.app.auto.lane.as_ref().unwrap().region.unwrap().unit, 4.0);
    // The fader drags again at the first press: a new capture.
    std::thread::sleep(Duration::from_millis(400));
    let v = drag(&mut look, p, (0.0, -30.0), |l| param(l, "osc_mix"));
    kept_going(&v, true);
    assert!(look.app.auto.lane.as_ref().unwrap().capturing());
    assert!(look.app.matrix.preview.is_empty());
}

#[test]
fn a_pad_drags_on_while_the_lane_opens_in_the_inspector() {
    let Some(mut look) = window() else {
        eprintln!("no GPU: skipped");
        return;
    };
    look.app.studio.reset_history();
    let p = find(&mut look, 600.0, |m| in_row(m, false, filter_pad)).expect("the filter pad");
    let p = Point::new(p.x + 6.0, p.y + 8.0);
    let v = drag(&mut look, p, (36.0, 0.0), |l| param(l, "cutoff"));
    kept_going(&v, true);
    let l = look.app.auto.lane.as_ref().expect("the lane opened");
    assert_eq!(l.cap.axes, 2);
    assert_eq!(look.app.studio.engine.undo_history().len(), 1);
}

#[test]
fn in_the_hotspots_panel_too() {
    let Some(mut look) = window() else {
        eprintln!("no GPU: skipped");
        return;
    };
    let chan = look.app.chan_key(Channel::Inst(0));
    for kind in [RowKind::Osc, RowKind::SynthPads] {
        let _ = look.app.update(Message::Hot(HotMsg::Flame(row_key(&chan, &kind))));
    }
    let _ = look.app.update(Message::Hot(HotMsg::Toggle));
    look.app.studio.reset_history();
    look.settle(&[]);
    let p = find(&mut look, 440.0, |m| in_row(m, true, filter_pad)).expect("the pad in the hotspots");
    let v = drag(&mut look, Point::new(p.x + 6.0, p.y + 8.0), (36.0, 0.0), |l| param(l, "cutoff"));
    kept_going(&v, true);
    assert!(look.app.auto.lane.as_ref().is_some_and(|l| l.row.hot && l.cap.axes == 2));
    std::thread::sleep(Duration::from_millis(400));
    let p = find(&mut look, 440.0, |m| in_row(m, true, osc_mix)).expect("the mix fader in the hotspots");
    let v = drag(&mut look, p, (0.0, 40.0), |l| param(l, "osc_mix"));
    kept_going(&v, false);
    let l = look.app.auto.lane.as_ref().unwrap();
    assert!(l.row.hot && l.row.key == row_key(&chan, &RowKind::Osc) && l.cap.axes == 1);
    assert_eq!(look.app.studio.engine.undo_history().len(), 2);
}
