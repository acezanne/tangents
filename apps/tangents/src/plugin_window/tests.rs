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
