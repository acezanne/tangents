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
    look.app.auto.available = true;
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
            // (Not on it: a header under the probe would fold.)
            look.release_away();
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
    let from = row_top(&mut look, "oscillators");
    let p = find(&mut look, from, |m| in_row(m, false, osc_mix)).expect("the mix fader");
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

/// Where the inspector's list is on screen and how far scrolled, and where the open lane's slot
/// is (unscrolled, as laid out).
#[derive(Default)]
struct Where {
    list: Option<(iced::Rectangle, iced::Rectangle, iced::Vector)>,
    slot: Option<iced::Rectangle>,
    texts: Vec<(String, iced::Rectangle)>,
}

impl iced::advanced::widget::Operation for Where {
    fn traverse(&mut self, operate: &mut dyn FnMut(&mut dyn iced::advanced::widget::Operation)) {
        operate(self);
    }
    fn text(&mut self, _id: Option<&iced::advanced::widget::Id>, bounds: iced::Rectangle, text: &str) {
        self.texts.push((text.to_string(), bounds));
    }
    fn scrollable(
        &mut self,
        id: Option<&iced::advanced::widget::Id>,
        bounds: iced::Rectangle,
        content: iced::Rectangle,
        t: iced::Vector,
        _: &mut dyn iced::advanced::widget::operation::Scrollable,
    ) {
        if id == Some(&iced::advanced::widget::Id::new(INSPECTOR_SCROLL)) {
            self.list = Some((bounds, content, t));
        }
    }
    fn container(&mut self, id: Option<&iced::advanced::widget::Id>, bounds: iced::Rectangle) {
        if id == Some(&iced::advanced::widget::Id::new(AUTO_SLOT)) {
            self.slot = Some(bounds);
        }
    }
}

/// The top of the inspector's row header `title` on screen, scrolled as the list is (where the
/// probes for its controls start, so they follow the rows above it: the track head's).
fn row_top(look: &mut Look, title: &str) -> f32 {
    let mut w = Where::default();
    look.operate(&mut w);
    let scrolled = w.list.map_or(0.0, |(_, _, t)| t.y);
    let found = w.texts.iter().filter(|(t, _)| t == title).max_by(|a, b| a.1.x.total_cmp(&b.1.x));
    found.map(|(_, r)| r.y - scrolled).unwrap_or_else(|| panic!("the {title} row among {:?}", w.texts.iter().map(|t| &t.0).collect::<Vec<_>>()))
}

/// The open lane on screen (top, bottom) and the inspector list's visible (top, bottom).
fn lane_on_screen(look: &mut Look) -> ((f32, f32), (f32, f32)) {
    let mut w = Where::default();
    look.operate(&mut w);
    let (list, _, t) = w.list.expect("the inspector's list");
    let slot = w.slot.expect("the lane's slot");
    let top = slot.y - t.y;
    ((top, top + scope_lane::HEIGHT + GAP), (list.y, list.y + list.height))
}

/// A fader low in the visible inspector, from the bottom up (an inspector row's knob).
fn low_fader(look: &mut Look, h: f32) -> Option<Point> {
    let x0 = look.app.view.window_w - look.app.view.pane_w + 40.0;
    let x1 = look.app.view.window_w - 30.0;
    let mut y = h - 24.0;
    while y > h * 0.5 {
        let mut x = x0;
        while x < x1 {
            let p = Point::new(x, y);
            let found = look.press_messages(p).iter().any(|m| {
                in_row(m, false, |m| matches!(crate::app::bind::applied(m), Message::Knob(KnobEvent { input: KnobInput::Begin, .. })))
            });
            look.settle(&[RELEASE]);
            if found {
                std::thread::sleep(Duration::from_millis(400));
                return Some(p);
            }
            x += 8.0;
        }
        y -= 6.0;
    }
    None
}

#[test]
fn a_fader_low_in_the_inspector_opens_its_lane_where_the_hand_can_reach_it_at_both_sizes() {
    for (size, h) in [("1440x900", 900.0), ("960x640", 640.0)] {
        let Some(mut look) = window() else {
            eprintln!("no GPU: skipped");
            return;
        };
        look.step(&format!("size={size}")).unwrap();
        assert_eq!(look.app.inst_pos(look.app.studio.synth), crate::app::inst_switch::Pos::Synth, "tg-synth on the track");
        let _ = look.app.update(Message::TogglePlay);
        look.settle(&[]);
        // A fader low in the inspector: the list scrolled (a line at a time) until the
        // oscillators' row is in the window's upper part, so faders fill its lower half (in a short
        // window the synth's pads would) and the probes, from the foot up, meet one first.
        for _ in 0..12 {
            if row_top(&mut look, "oscillators") < h * 0.6 {
                break;
            }
            let mut w = Where::default();
            look.operate(&mut w);
            let (list, _, _) = w.list.expect("the inspector's list");
            look.step(&format!("wheel={},{},-1", list.x + list.width - 2.0, list.y + 40.0)).unwrap();
        }
        let p = low_fader(&mut look, h);
        let p = p.unwrap_or_else(|| panic!("{size}: a fader low in the inspector"));
        let v = drag(&mut look, p, (0.0, 30.0), |l| l.app.auto.lane.as_ref().map_or(0.0, |l| l.cap.end() as f32 + 1.0));
        assert!(look.app.auto.lane.is_some(), "{size}: the lane opened ({v:?})");
        look.settle(&[]);
        grace(&mut look);
        let ((top, bottom), (lt, lb)) = lane_on_screen(&mut look);
        assert!(top >= lt - 0.5 && bottom <= lb + 0.5, "{size}: the lane {top}..{bottom} in the list's view {lt}..{lb} (fader at {})", p.y);
        // And the hand reaches it: a press on it picks.
        let at = Point::new(p.x.max(look.app.view.window_w - look.app.view.pane_w + 60.0), top + 6.0 + scope_lane::HEIGHT * 0.3);
        let picks = look.press_messages(at).iter().any(|m| matches!(m, Message::Auto(AutoMsg::Lane(LaneInput::Pick { .. }))));
        look.settle(&[RELEASE]);
        assert!(picks, "{size}: a press on the lane at {at:?} picks");
    }
}

