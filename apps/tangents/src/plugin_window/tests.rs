use super::*;
use soundcraft_dsp::Plugin;
use std::sync::Mutex;

/// A plugin as the window sees one: the device itself, and all that was said to it.
struct Fake {
    device: Mutex<Box<dyn Plugin>>,
    values: Mutex<Vec<(&'static str, f32)>>,
    said: Mutex<Vec<String>>,
}

impl Fake {
    fn new() -> Arc<Fake> {
        let info = soundcraft_dsp::plugin_info("tg-plate").unwrap();
        Arc::new(Fake {
            device: Mutex::new(soundcraft_dsp::create("tg-plate").unwrap()),
            values: Mutex::new(info.params.iter().map(|p| (p.id, p.default)).collect()),
            said: Mutex::new(Vec::new()),
        })
    }

    fn said(&self) -> Vec<String> {
        self.said.lock().unwrap().clone()
    }

    /// The loudest of the next second.
    fn peak(&self) -> f32 {
        let mut device = self.device.lock().unwrap();
        let mut loudest = 0.0f32;
        for _ in 0..47 {
            let mut io = vec![vec![0.0f32; 1024]; 2];
            device.process(&mut io, 1024);
            loudest = io.iter().flatten().fold(loudest, |m, s| m.max(s.abs()));
        }
        loudest
    }
}

impl Link for Fake {
    fn instrument(&self) -> bool {
        false
    }
    fn value(&self, id: &str) -> f32 {
        self.values.lock().unwrap().iter().find(|(i, _)| *i == id).map_or(0.0, |(_, v)| *v)
    }
    fn hold(&self, id: &str, held: bool) {
        self.said.lock().unwrap().push(format!("{} {id}", if held { "hold" } else { "free" }));
    }
    fn set(&self, id: &str, value: f32) {
        if let Some((_, v)) = self.values.lock().unwrap().iter_mut().find(|(i, _)| *i == id) {
            *v = value;
        }
        self.device.lock().unwrap().set_param(id, value);
        self.said.lock().unwrap().push(format!("set {id}"));
    }
    fn control(&self, controller: u8, value: u8) {
        self.device.lock().unwrap().midi(0, [0xB0, controller, value]);
    }
    fn sounds(&self) -> Option<ContraptionReading> {
        self.device.lock().unwrap().contraption_reading()
    }
    fn wave(&self, _into: &mut Vec<f32>) {}
    fn room(&self) -> Option<(f32, f32)> {
        None
    }
}

#[test]
fn a_knock_in_the_window_is_heard() {
    let fake = Fake::new();
    let mut w = Window::new(fake.clone());
    assert!(fake.peak() < 1e-6, "silent until it is struck");
    let _ = w.update(Msg::Hand(Hand::Knock { body: 0, at: [0.3, 0.6], strength: 0.9 }));
    assert!(fake.peak() > 1e-3, "the plate rings");
    // (A second one too: the device takes a strike by its changed number.)
    while fake.peak() > 1e-6 {}
    let _ = w.update(Msg::Hand(Hand::Knock { body: 0, at: [0.3, 0.6], strength: 0.9 }));
    assert!(fake.peak() > 1e-3, "and again");
}

#[test]
fn a_spring_set_off_in_the_window_is_heard() {
    let fake = Fake::new();
    let mut w = Window::new(fake.clone());
    let _ = w.update(Msg::Hand(Hand::Trigger { exciter: 0, strength: 1.0 }));
    assert!(fake.peak() > 1e-3);
}

#[test]
fn a_dragged_mark_is_one_gesture_on_both_of_its_parameters() {
    let fake = Fake::new();
    let mut w = Window::new(fake.clone());
    let ids = w.marks().iter().find(|(mark, _, _)| *mark == Mark::Pickup).map(|(_, _, ids)| *ids).unwrap();
    let before = (fake.value(ids[0]), fake.value(ids[1]));
    let _ = w.update(Msg::Mark(ids, XyInput::Begin(None)));
    let _ = w.update(Msg::Mark(ids, XyInput::Drag { dx: 5.0, dy: 0.1, fine: false }));
    let _ = w.update(Msg::Mark(ids, XyInput::End));
    let after = (fake.value(ids[0]), fake.value(ids[1]));
    assert!(after.0 > before.0 && after.0 <= 1.0, "moved, and no further than the plate's edge: {after:?}");
    assert!(after.1 < before.1, "{before:?} {after:?}");
    let said = fake.said();
    assert_eq!(said.first().unwrap(), &format!("hold {}", ids[0]));
    assert_eq!(said.last().unwrap(), &format!("free {}", ids[1]));
    assert!(said.contains(&format!("set {}", ids[0])) && said.contains(&format!("set {}", ids[1])));
    // The window draws it where it now is.
    let at = w.marks().iter().find(|(_, _, i)| *i == ids).map(|(_, at, _)| (at.x, at.y)).unwrap();
    assert_eq!(at, after);
}

/// The microphones' holder, from the press to the release: a host is told of every parameter it takes along.
#[test]
fn the_microphones_are_held_while_they_are_moved() {
    use crate::ui::contraption3d::mics::Grip;
    let fake = Fake::new();
    let mut w = Window::new(fake.clone());
    let mut say = |input, values| drop(w.update(Msg::Air(Air { grip: Grip::Knot, input, values })));
    say(XyInput::Begin(None), [0.0; 3]);
    say(XyInput::Drag { dx: 0.0, dy: 0.0, fine: false }, [30.0, 20.0, 4.0]);
    say(XyInput::End, [30.0, 20.0, 4.0]);
    let told = |what: &str| ["mic_turn", "mic_up", "mic_far"].map(|id| format!("{what} {id}"));
    assert_eq!(fake.said(), [told("hold"), told("set"), told("free")].concat());
    assert_eq!(w.plate.mics.far, 4.0, "and it is drawn there");
}

#[test]
fn the_instrument_has_no_transducer_to_drag() {
    struct Played(Arc<Fake>);
    impl Link for Played {
        fn instrument(&self) -> bool {
            true
        }
        fn value(&self, id: &str) -> f32 {
            self.0.value(id)
        }
        fn hold(&self, _: &str, _: bool) {}
        fn set(&self, _: &str, _: f32) {}
        fn control(&self, _: u8, _: u8) {}
        fn wave(&self, _: &mut Vec<f32>) {}
        fn sounds(&self) -> Option<ContraptionReading> {
            None
        }
        fn room(&self) -> Option<(f32, f32)> {
            None
        }
    }
    let fake = Fake::new();
    let has = |w: &Window| w.marks().iter().any(|(mark, _, _)| *mark == Mark::Transducer);
    assert!(has(&Window::new(fake.clone())));
    assert!(!has(&Window::new(Arc::new(Played(fake)))));
}

#[test]
fn a_slider_of_the_panel_is_one_gesture_and_stays_in_its_range() {
    use crate::ui::range::RangeInput;
    use panel::PanelMsg;
    let fake = Fake::new();
    let mut w = Window::new(fake.clone());
    let before = fake.value("damping");
    let _ = w.update(Msg::Panel(PanelMsg::Slide("damping", RangeInput::Begin(0))));
    let _ = w.update(Msg::Panel(PanelMsg::Slide("damping", RangeInput::Drag(0, 0.2))));
    let mid = fake.value("damping");
    let _ = w.update(Msg::Panel(PanelMsg::Slide("damping", RangeInput::Drag(0, 5.0))));
    let _ = w.update(Msg::Panel(PanelMsg::Slide("damping", RangeInput::End(0))));
    let p = soundcraft_dsp::plugin_info("tg-plate").unwrap().param("damping").unwrap();
    assert!(mid > before && fake.value("damping") == p.max, "{before} {mid} {}", fake.value("damping"));
    let said = fake.said();
    assert_eq!((said.first().unwrap().as_str(), said.last().unwrap().as_str()), ("hold damping", "free damping"));
    assert_eq!(said.iter().filter(|s| s.starts_with("hold")).count(), 1);
    // Back to where it is made: a gesture of its own.
    let _ = w.update(Msg::Panel(PanelMsg::Slide("damping", RangeInput::Reset(0))));
    assert_eq!(fake.value("damping"), p.default);
    assert_eq!(fake.said()[said.len()..], ["hold damping", "set damping", "free damping"]);
}

#[test]
fn a_choice_of_the_panel_changes_the_plate_the_window_draws() {
    use panel::PanelMsg;
    let fake = Fake::new();
    let mut w = Window::new(fake.clone());
    let exciters = |w: &Window| w.marks().iter().filter(|(mark, _, _)| *mark == Mark::Exciter).count();
    let before = exciters(&w);
    let _ = w.update(Msg::Panel(PanelMsg::Pick("exciters", 1)));
    assert!(exciters(&w) > before, "a second exciter stands on the plate");
    assert_eq!(fake.said(), ["hold exciters", "set exciters", "free exciters"]);
    // The same again is no gesture.
    let _ = w.update(Msg::Panel(PanelMsg::Pick("exciters", 1)));
    assert_eq!(fake.said().len(), 3);
}

/// A cymbal's lanes in the plugin's window: a preset sets all there is of it, and a point dragged is one gesture on the
/// parameters it moves, in their own units.
#[test]
fn a_cymbals_presets_and_points_are_gestures_on_its_parameters() {
    use crate::ui::cymbal_curves::Lane;
    use soundcraft_dsp::plugins::plate::CYMBALS;
    let link = Fake::new();
    let mut w = Window::new(link.clone());
    let _ = w.update(Msg::Panel(panel::PanelMsg::Cymbal(3)));
    assert!(CYMBALS[3].is(|id| link.value(id)));
    assert_eq!(w.plate.bodies[0].formed, CYMBALS[3].formed);
    let (was, said) = (link.value("s5"), link.said().len());
    for input in [XyInput::Begin(None), XyInput::Drag { dx: 0.0, dy: 0.1, fine: false }, XyInput::End] {
        let _ = w.update(Msg::Panel(panel::PanelMsg::Curve((Lane::Shape, 4), input)));
    }
    assert!((was - link.value("s5") - 4.0).abs() < 0.05, "{was} {}", link.value("s5"));
    assert_eq!(link.said()[said..], ["hold r5", "hold s5", "set r5", "set s5", "free r5", "free s5"]);
    let _ = w.update(Msg::Panel(panel::PanelMsg::Curve((Lane::Thick, 8), XyInput::Reset)));
    assert!((link.value("t9") - panel::param("t9").unwrap().default).abs() < 1e-3);
    drop(w.view());
}

#[test]
fn two_columns_make_the_panel_wider_and_nothing_else() {
    use panel::PanelMsg;
    let mut w = Window::new(Fake::new());
    let one = w.panel_width();
    let _ = w.update(Msg::Panel(PanelMsg::Columns(true)));
    assert!(w.panel_width() > one + panel::COLUMN_W - 1.0);
    let _ = w.update(Msg::Panel(PanelMsg::Columns(false)));
    assert_eq!(w.panel_width(), one);
}

mod pad {
    use super::*;
    use crate::controls::pads::{PadEvent, PadInfo};
    use crate::controls::{Axis, PadButton, Side};
    use gamepad::PadMsg;
    use std::time::{Duration, Instant};

    const PAD: &str = "a gamepad";

    /// A window whose gamepad is on, a pad connected, and the time it is.
    fn played() -> (Arc<Fake>, Window, Instant) {
        let fake = Fake::new();
        let mut w = Window::new(fake.clone());
        w.pad_on_by_hand();
        let info = PadInfo {
            name: PAD.into(),
            sticks: Vec::new(),
            triggers: Vec::new(),
            buttons: PadButton::ALL.to_vec(),
            extra: Vec::new(),
            backend: "fake",
        };
        w.pad_feed(vec![PadEvent::Connected(info)]);
        (fake, w, Instant::now())
    }

    fn ticks(w: &mut Window, now: &mut Instant, n: usize) {
        for _ in 0..n {
            *now += Duration::from_millis(16);
            w.pad_tick(*now);
        }
    }

    fn stick(value: f32) -> PadEvent {
        PadEvent::Stick { pad: PAD.into(), side: Side::Left, axis: Axis::X, value }
    }

    fn press(button: PadButton) -> Vec<PadEvent> {
        [true, false].map(|pressed| PadEvent::Button { pad: PAD.into(), button, pressed }).to_vec()
    }

    #[test]
    fn a_stick_pushes_its_exciter_on_as_one_gesture_and_it_stays() {
        let (fake, mut w, mut now) = played();
        let before = fake.value("exciter1_x");
        w.pad_feed(vec![stick(1.0)]);
        ticks(&mut w, &mut now, 10);
        let pushed = fake.value("exciter1_x");
        assert!(pushed > before, "{before} {pushed}");
        assert!(!fake.said().contains(&"free exciter1_x".to_string()), "held while it is pushed");
        w.pad_feed(vec![stick(0.0)]);
        ticks(&mut w, &mut now, 3);
        assert_eq!(fake.value("exciter1_x"), pushed, "let go, it stays");
        let said = fake.said();
        assert_eq!(said.iter().filter(|s| *s == "hold exciter1_x").count(), 1);
        assert_eq!(said.last().unwrap(), "free exciter1_x");
    }

    #[test]
    fn with_snap_back_what_was_pushed_is_back_where_it_was_to_the_bit() {
        let (fake, mut w, mut now) = played();
        w.pad_feed(press(PadButton::Touchpad));
        ticks(&mut w, &mut now, 1);
        assert!(w.pad_snaps(), "the touchpad pressed switches it on");
        let before = (fake.value("exciter1_x"), fake.value("size"));
        w.pad_feed(vec![stick(1.0), PadEvent::Trigger { pad: PAD.into(), side: Side::Right, value: 1.0 }]);
        ticks(&mut w, &mut now, 10);
        assert!(fake.value("exciter1_x") > before.0 && fake.value("size") > before.1);
        w.pad_feed(vec![stick(0.0), PadEvent::Trigger { pad: PAD.into(), side: Side::Right, value: 0.0 }]);
        ticks(&mut w, &mut now, 3);
        assert_eq!((fake.value("exciter1_x"), fake.value("size")), before);
    }

    #[test]
    fn the_bumpers_set_the_exciters_off_and_the_right_one_brings_the_second_in() {
        let (fake, mut w, mut now) = played();
        assert!(fake.peak() < 1e-6);
        w.pad_feed(press(PadButton::LeftShoulder));
        ticks(&mut w, &mut now, 1);
        assert!(fake.peak() > 1e-3, "exciter 1 struck the plate");
        assert!(fake.value("exciters") < 0.5);
        w.pad_feed(press(PadButton::RightShoulder));
        ticks(&mut w, &mut now, 1);
        assert!(fake.value("exciters") >= 0.5, "the second exciter is there");
    }

    /// On a cymbal the triggers are the rebound and roll, and a held bumper is told to the device.
    #[test]
    fn on_a_cymbal_the_pad_is_played_as_in_the_app() {
        let (fake, mut w, mut now) = played();
        fake.set("body", 1.0);
        ticks(&mut w, &mut now, 2);
        let size = fake.value("size");
        let pull = |value| PadEvent::Trigger { pad: PAD.into(), side: Side::Left, value };
        w.pad_feed(vec![pull(0.02)]);
        ticks(&mut w, &mut now, 3);
        assert!(fake.peak() < 1e-6 && fake.value("exciter1_rebound") == 0.0, "it rests");
        w.pad_feed(vec![pull(1.0)]);
        ticks(&mut w, &mut now, 3);
        assert!(fake.peak() > 1e-3, "it rolls");
        assert_eq!((fake.value("exciter1_rebound"), fake.value("size")), (0.0, size));
        w.pad_feed(vec![pull(0.0)]);
        ticks(&mut w, &mut now, 2);
        assert_eq!(fake.value("exciter1_rebound"), 0.0);
        let button = |pressed| vec![PadEvent::Button { pad: PAD.into(), button: PadButton::LeftShoulder, pressed }];
        w.pad_feed(button(true));
        ticks(&mut w, &mut now, 2);
        assert!(w.pad_holds()[0]);
        w.pad_feed(vec![pull(0.5)]);
        ticks(&mut w, &mut now, 2);
        assert!(fake.value("exciter1_rebound") > 0.05, "held, it is the rebound");
        w.pad_feed(vec![pull(0.0)]);
        w.pad_feed(button(false));
        ticks(&mut w, &mut now, 2);
        assert!(!w.pad_holds()[0]);
        let touch = |pressed| vec![PadEvent::Button { pad: PAD.into(), button: PadButton::Touchpad, pressed }];
        w.pad_feed(touch(true));
        ticks(&mut w, &mut now, 3);
        assert!(w.pad_grabs() && !w.pad_snaps(), "the touchpad grabs it");
        w.pad_feed(touch(false));
        ticks(&mut w, &mut now, 1);
        assert!(!w.pad_grabs());
    }

    #[test]
    fn the_d_pad_goes_through_the_plates_materials_round_and_round() {
        let (fake, mut w, mut now) = played();
        let many = soundcraft_dsp::plugin_info("tg-plate").unwrap().param("material").unwrap().choices.len() as f32;
        let first = fake.value("material");
        w.pad_feed(press(PadButton::DPadRight));
        ticks(&mut w, &mut now, 1);
        assert_eq!(fake.value("material"), (first + 1.0) % many);
        w.pad_feed(press(PadButton::DPadLeft));
        w.pad_feed(press(PadButton::DPadLeft));
        ticks(&mut w, &mut now, 1);
        assert_eq!(fake.value("material"), (first + many - 1.0) % many);
    }

    #[test]
    fn switched_off_mid_push_it_lets_go_and_reads_nothing_more() {
        let (fake, mut w, mut now) = played();
        w.pad_feed(vec![stick(1.0)]);
        ticks(&mut w, &mut now, 5);
        let _ = w.update(Msg::Pad(PadMsg::On(false)));
        assert_eq!(fake.said().last().unwrap(), "free exciter1_x");
        let at = fake.value("exciter1_x");
        ticks(&mut w, &mut now, 5);
        assert_eq!(fake.value("exciter1_x"), at);
    }
}

mod look {
    use super::display::{Chosen, Which, palette, wanted};
    use crate::model::theme::Mode;
    use crate::ui::oklch::Oklch;
    use crate::ui::theme::Palette;
    use crate::ui::theme_rules;

    fn points() -> impl Iterator<Item = (f32, f32)> {
        (0..=10).flat_map(|x| (0..=4).map(move |y| (x as f32 / 10.0, y as f32 / 4.0)))
    }

    #[test]
    fn whatever_is_picked_in_the_fields_keeps_the_themes_rules() {
        for light in [false, true] {
            for a in points() {
                for g in points().step_by(7) {
                    let p = palette(Chosen { light, accent: Some(a), ground: Some(g) });
                    assert!(theme_rules::valid(&p), "light {light}, accent at {a:?}, ground at {g:?}: {p:?}");
                }
            }
        }
    }

    #[test]
    fn nothing_picked_is_the_modes_own_look_and_a_pick_changes_it() {
        for light in [false, true] {
            let mode = if light { Mode::Light } else { Mode::Dark };
            let plain = palette(Chosen { light, ..Chosen::default() });
            assert_eq!(plain, Palette::defaults(mode));
            let picked = palette(Chosen { light, accent: Some((0.1, 0.5)), ground: Some((0.9, 0.5)) });
            assert_ne!(picked.accent, plain.accent);
            assert_ne!(picked.background, plain.background);
        }
    }

    #[test]
    fn on_paper_the_accents_are_inks_darker_and_duller_than_the_wordmarks() {
        for (x, y) in points() {
            let (ink, glow) = (wanted(Mode::Light, Which::Accent, x, y), wanted(Mode::Dark, Which::Accent, x, y));
            assert!(ink.l < glow.l && ink.c < glow.c, "at {x} {y}");
            let paper = Oklch::of(wanted(Mode::Light, Which::Ground, x, y).fitted());
            assert!(paper.l > ink.l + 0.3, "an ink shows on every paper, at {x} {y}");
        }
    }
}

/// A window whose looks are taken at once is looked at at its pace; one kept waiting rests,
/// longer the longer it waited, and never without end.
#[test]
fn a_window_kept_waiting_asks_for_less() {
    assert_eq!(rest_after(Duration::ZERO), Duration::ZERO);
    let (some, more, most) = (rest_after(LATE), rest_after(LATE * 3), rest_after(Duration::from_secs(60)));
    assert!(some > LATE, "most of the thread's time is left to its host: {some:?}");
    assert!(more > some && most >= more && most <= REST_MOST, "{some:?} {more:?} {most:?}");
}

/// A window nothing of can be seen is sent no looks (each would have it drawn, and a hidden
/// window's frame holds its host up); shown again, they come again.
#[test]
fn a_window_that_cannot_be_seen_is_not_looked_at() {
    struct Hidden(std::sync::atomic::AtomicBool);
    impl Link for Hidden {
        fn instrument(&self) -> bool {
            true
        }
        fn value(&self, _id: &str) -> f32 {
            0.0
        }
        fn hold(&self, _id: &str, _held: bool) {}
        fn set(&self, _id: &str, _value: f32) {}
        fn control(&self, _controller: u8, _value: u8) {}
        fn sounds(&self) -> Option<ContraptionReading> {
            None
        }
        fn wave(&self, _into: &mut Vec<f32>) {}
        fn shown(&self) -> bool {
            self.0.load(Ordering::Relaxed)
        }
        fn room(&self) -> Option<(f32, f32)> {
            None
        }
    }
    let link = Arc::new(Hidden(false.into()));
    let every = Duration::from_millis(2);
    let mut sent = looks(&Looks { link: link.clone(), every, rest: Arc::new(AtomicU64::new(0)) });
    std::thread::sleep(every * 25);
    assert!(sent.try_recv().is_err(), "nothing is sent while it is hidden");
    link.0.store(true, Ordering::Relaxed);
    let came = (0..500).any(|_| {
        std::thread::sleep(every);
        matches!(sent.try_recv(), Ok(Msg::Look(_)))
    });
    assert!(came, "shown again, it is looked at again");
}
