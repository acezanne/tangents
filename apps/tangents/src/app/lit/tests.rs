use super::*;
use crate::app::events::EventsMsg;
use crate::look::Look;
use std::time::Duration;

fn look(size: &str) -> Option<Look> {
    let Ok(mut l) = Look::new(Tangents::boot(None)) else {
        eprintln!("no GPU: skipped");
        return None;
    };
    l.step(&format!("size={size}")).unwrap();
    l.step("msg=events:pick").unwrap();
    Some(l)
}

/// The words `says`, with where they are.
fn words(l: &mut Look, says: &str) -> Vec<Rectangle> {
    struct Texts(String, Vec<Rectangle>);
    impl Operation for Texts {
        fn traverse(&mut self, operate: &mut dyn FnMut(&mut dyn Operation)) {
            operate(self);
        }
        fn text(&mut self, _: Option<&Id>, bounds: Rectangle, text: &str) {
            if text.contains(&self.0) {
                self.1.push(bounds);
            }
        }
    }
    let mut t = Texts(says.into(), Vec::new());
    l.operate(&mut t);
    t.1
}

fn apply(l: &mut Look, m: EventsMsg) {
    let _ = l.app.update(Message::Events(m));
    // (A tick looks for where they are, as the window's does.)
    l.settle(&[]);
    l.settle(&[]);
}

fn marks(l: &Look) -> &[Mark] {
    &l.app.lit.as_ref().expect("lit").marks
}

#[test]
fn applied_chords_light_their_new_parts_chip_and_say_so_beside_it() {
    for size in ["1440x900", "960x640"] {
        let Some(mut l) = look(size) else { return };
        apply(&mut l, EventsMsg::ApplyChords);
        let id = l.app.projects.meta.sections.last().unwrap().id;
        assert_eq!(marks(&l), [Mark::Part(id)]);
        let (rects, _) = l.app.lit_shows();
        assert_eq!(rects.len(), 1, "{size}: the chip");
        assert!(l.app.status_beside());
        let said = words(&mut l, "kept as part");
        assert_eq!(said.len(), 1, "{size}: said once");
        let far = (said[0].center_x() - rects[0].center_x()).abs().max((said[0].center_y() - rects[0].center_y()).abs());
        assert!(far < 200.0 && said[0].intersection(&rects[0]).is_none(), "{size}: {said:?} by {rects:?}");
    }
}

#[test]
fn applied_notes_light_the_tracks_header_curves_their_control_else_its_automation_handle() {
    let Some(mut l) = look("1440x900") else { return };
    apply(&mut l, EventsMsg::NotesNew);
    let t = l.app.studio.synth;
    assert_eq!(marks(&l), [Mark::Track(t.0)]);
    let (rects, _) = l.app.lit_shows();
    assert!(rects.len() == 1 && rects[0].width > 300.0, "its header: {rects:?}");
    // The level's slider in the inspector (a taller window: a test's instrument switch has a line
    // more than the app's, see `inst_switch`).
    let Some(mut l) = look("1440x960") else { return };
    if !l.app.view.synth_open {
        let _ = l.app.update(Message::ToggleSynthPane);
    }
    apply(&mut l, EventsMsg::Curves(crate::model::events::Cat::Controls.index()));
    let level = l.app.lit.as_ref().unwrap().marks[0].clone();
    assert!(matches!(level, Mark::Control(_)));
    let seen = l.app.lit_shows().0;
    assert!(!seen.is_empty() && seen.iter().all(|r| r.x > 700.0), "in the inspector: {seen:?}");
    // The inspector shut: the handle, without anything opened for it.
    let Some(mut l) = look("1440x900") else { return };
    if l.app.view.synth_open {
        let _ = l.app.update(Message::ToggleSynthPane);
    }
    apply(&mut l, EventsMsg::Curves(crate::model::events::Cat::Controls.index()));
    assert!(!l.app.view.synth_open);
    let seen = l.app.lit_shows().0;
    assert!(seen.len() == 1 && seen[0].width < 120.0 && seen[0].y > 200.0, "the handle: {seen:?}");
}

#[test]
fn with_none_in_sight_the_message_is_where_it_was() {
    let Some(mut l) = look("1440x900") else { return };
    l.app.say_lit("away".into(), vec![Mark::Part(999)], vec![Mark::Track(999)]);
    l.settle(&[]);
    l.settle(&[]);
    assert!(!l.app.status_beside() && l.app.lit_shows().0.is_empty());
    assert_eq!(words(&mut l, "away").len(), 1, "over the lane");
}

#[test]
fn it_fades_and_goes_with_its_message_and_another_message_ends_it() {
    let mut a = crate::app::roll::tests_support::app();
    a.say_lit("kept".into(), vec![Mark::Part(1)], Vec::new());
    let (t0, r) = (a.status.as_ref().unwrap().1, Rectangle::new(Point::new(10.0, 10.0), Size::new(40.0, 20.0)));
    a.lit_found(t0, &[(0, r)]);
    let at = |a: &mut Tangents, ms: u64| {
        let _ = a.update(Message::Tick(t0 + Duration::from_millis(ms)));
        a.lit_shows().1
    };
    assert_eq!(at(&mut a, 1000), 1.0);
    let fading = at(&mut a, 2700);
    assert!(fading > 0.0 && fading < 0.6);
    assert_eq!(at(&mut a, 3100), 0.0, "the outline is gone");
    assert!(a.status_beside(), "its message still there");
    let _ = at(&mut a, crate::app::STATUS_FOR.as_millis() as u64 + 20);
    assert!(a.lit.is_none() && a.status.is_none() && !a.busy_reasons().contains(&"status"));
    a.say_lit("kept".into(), vec![Mark::Part(1)], Vec::new());
    a.status = Some(("else".into(), Instant::now() + Duration::from_millis(5)));
    assert!(a.lit_shows().0.is_empty() && !a.status_beside());
}
