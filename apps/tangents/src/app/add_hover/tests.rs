use super::*;
use crate::app::roll::tests_support::app;

fn ms(t: Instant, n: u64) -> Instant {
    t + Duration::from_millis(n)
}

fn enter(a: &mut Tangents) {
    let _ = a.update(Message::AddHover(AddHoverMsg::Button(true)));
}

/// The pointer rests on the button long enough (the timer's time passed by hand).
fn rest(a: &mut Tangents) {
    enter(a);
    let _ = a.add_hover_tick(Instant::now() + OPEN_AFTER + Duration::from_millis(5));
}

#[test]
fn resting_on_the_button_opens_it_and_passing_over_does_not() {
    let t = Instant::now();
    let mut h = AddHover::default();
    h.moved(AddHoverMsg::Button(true), t, false);
    assert_eq!(h.due(ms(t, 60), false, true), Due::Nothing, "not yet");
    assert!(h.busy());
    assert_eq!(h.due(ms(t, 150), false, true), Due::Open);
    // Passing over: off again before the time.
    let mut h = AddHover::default();
    h.moved(AddHoverMsg::Button(true), t, false);
    h.moved(AddHoverMsg::Button(false), ms(t, 50), false);
    assert_eq!(h.due(ms(t, 400), false, true), Due::Nothing);
    assert!(!h.busy());
}

#[test]
fn it_stays_across_the_gap_and_closes_after_leaving_both() {
    let t = Instant::now();
    let mut h = AddHover::default();
    h.moved(AddHoverMsg::Button(true), t, false);
    assert_eq!(h.due(ms(t, 150), false, true), Due::Open);
    // Off the button, onto the menu within the grace: it stays.
    h.moved(AddHoverMsg::Button(false), ms(t, 200), true);
    assert_eq!(h.due(ms(t, 300), true, true), Due::Nothing);
    h.moved(AddHoverMsg::Panel(true), ms(t, 320), true);
    assert_eq!(h.due(ms(t, 2000), true, true), Due::Nothing, "on the menu it stays");
    // Off the menu: closes once the grace has passed, not before.
    h.moved(AddHoverMsg::Panel(false), ms(t, 3000), true);
    assert_eq!(h.due(ms(t, 3100), true, true), Due::Nothing);
    assert_eq!(h.due(ms(t, 3000) + CLOSE_AFTER, true, true), Due::Close);
    assert!(!h.busy());
}

#[test]
fn a_press_on_a_menu_hover_opened_keeps_it_then_closes_it() {
    let t = Instant::now();
    let mut h = AddHover::default();
    h.moved(AddHoverMsg::Button(true), t, false);
    assert_eq!(h.due(ms(t, 150), false, true), Due::Open);
    assert!(!h.press(true), "the first press keeps it open");
    assert!(h.press(true), "the next one closes it");
    // On a closed menu a press opens it as before.
    assert!(AddHover::default().press(false));
}

#[test]
fn hover_opens_the_menu_and_leaving_closes_it_in_the_app() {
    let mut a = app();
    rest(&mut a);
    assert_eq!(a.view.popup, Some(Popup::Add));
    let _ = a.update(Message::AddHover(AddHoverMsg::Button(false)));
    assert_eq!(a.view.popup, Some(Popup::Add), "not at once");
    let _ = a.add_hover_tick(Instant::now() + CLOSE_AFTER + Duration::from_millis(5));
    assert_eq!(a.view.popup, None);
    // A click on the button still opens it; escape closes it.
    let _ = a.update(Message::AddHover(AddHoverMsg::Press));
    assert_eq!(a.view.popup, Some(Popup::Add));
    let _ = a.update(Message::Escape);
    assert_eq!(a.view.popup, None);
    // Choosing an option closes it.
    rest(&mut a);
    assert_eq!(a.view.popup, Some(Popup::Add));
    let _ = a.update(Message::AddDrumTrack);
    assert_eq!(a.view.popup, None);
}

#[test]
fn hover_does_not_open_it_over_another_popup_a_menu_a_gesture_or_a_take() {
    // Another popup open.
    let mut a = app();
    let _ = a.update(Message::Toggle(Popup::Settings));
    rest(&mut a);
    assert_eq!(a.view.popup, Some(Popup::Settings));
    // The context menu open.
    let mut a = app();
    let _ = a.update(Message::Ctx(crate::app::context::CtxMsg::Open(iced::Point::new(300.0, 300.0))));
    assert!(a.ctx.menu.is_some());
    rest(&mut a);
    assert_eq!(a.view.popup, None);
    // A drag in progress (a fader held).
    let mut a = app();
    a.fader = Some(("look".into(), 0.5));
    assert!(a.gesture_in_progress());
    rest(&mut a);
    assert_eq!(a.view.popup, None);
    a.fader = None;
    rest(&mut a);
    assert_eq!(a.view.popup, Some(Popup::Add), "once the drag is over it does");
    // A take recording.
    let mut a = app();
    assert!(crate::app::look_step(&mut a, "rec:audio:recording"));
    rest(&mut a);
    assert_ne!(a.view.popup, Some(Popup::Add));
    // A session recording (it needs a project kept somewhere).
    let dir = crate::tempdir::TempDir::new("tangents-add-hover");
    let store = crate::model::project::Store::new(dir.to_path_buf());
    let (studio, projects, _) = crate::app::projects::Projects::boot(Some(store));
    let mut a = Tangents::with(studio, projects);
    a.dialogs = false;
    assert!(crate::app::look_step(&mut a, "session-rec"));
    assert!(a.sess.live.as_ref().is_some_and(|l| l.recording()));
    rest(&mut a);
    assert_ne!(a.view.popup, Some(Popup::Add));
}
