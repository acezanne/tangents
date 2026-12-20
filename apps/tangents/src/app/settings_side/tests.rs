use super::*;
use crate::look::Look;
use iced::advanced::widget::{Id, Operation};

const CMD: &str = if cfg!(target_os = "macos") { "cmd" } else { "ctrl" };

/// The boxes of the containers with these ids, in the order met.
struct Boxes(Vec<&'static str>, Vec<(&'static str, Rectangle)>);
impl Operation for Boxes {
    fn traverse(&mut self, operate: &mut dyn FnMut(&mut dyn Operation)) {
        operate(self);
    }
    fn container(&mut self, id: Option<&Id>, bounds: Rectangle) {
        if let Some(name) = self.0.iter().find(|n| id == Some(&Id::new(n))) {
            self.1.push((*name, bounds));
        }
    }
}

fn boxes(l: &mut Look, ids: &[&'static str]) -> Vec<(&'static str, Rectangle)> {
    let mut b = Boxes(ids.to_vec(), Vec::new());
    l.operate(&mut b);
    b.1
}

/// The panel's room (none laid out while it is out: an empty row's slot takes no part).
fn side_box(l: &mut Look) -> Rectangle {
    boxes(l, &[SIDE_ID]).first().map_or(Rectangle::default(), |b| b.1)
}

#[test]
fn it_slides_in_eased_over_its_time_and_out_again() {
    let mut a = Tangents::boot(None);
    let t0 = Instant::now();
    let _ = a.update(Message::Toggle(Popup::Settings));
    assert!(a.view.settings_side.open && a.settings_side_sliding(), "the gear starts the slide");
    a.settings_side_tick(t0);
    assert_eq!(a.view.settings_side.shown, 0.0, "from out");
    a.settings_side_tick(t0 + SLIDE / 2);
    let half = a.view.settings_side.shown;
    assert!(half > 0.5 && half < 1.0, "eased out: past half way at half the time ({half})");
    assert!(a.frame_reasons().contains(&"settings slide"));
    a.settings_side_tick(t0 + SLIDE);
    assert_eq!(a.view.settings_side.shown, 1.0);
    assert!(!a.settings_side_sliding() && !a.frame_reasons().contains(&"settings slide"), "at rest: no frames");
    // Escape closes it, as any popup.
    let _ = a.update(Message::Dismiss);
    assert!(!a.view.settings_side.open && a.settings_side_sliding());
    let t1 = t0 + SLIDE * 2;
    a.settings_side_tick(t1);
    a.settings_side_tick(t1 + SLIDE);
    assert_eq!(a.view.settings_side.shown, 0.0);
    assert!(a.frame_reasons().is_empty() || !a.frame_reasons().contains(&"settings slide"));
}

#[test]
fn in_the_window_it_takes_the_right_and_squeezes_the_rest_at_both_sizes() {
    for size in ["1440x900", "960x640"] {
        let Ok(mut l) = Look::new(Tangents::boot(None)) else {
            eprintln!("no GPU: skipped");
            return;
        };
        l.step(&format!("size={size}")).unwrap();
        let window = l.app.view.window_size();
        let (avail, pane, vp) = (l.app.view.avail_w, l.app.view.synth_open, l.app.view.vp);
        assert!(pane && avail > 0.0, "{size}: the inspector open, the editors laid out");
        assert_eq!(side_box(&mut l).width, 0.0, "{size}: no room for it while closed");
        l.step("msg=settings").unwrap();
        let side = side_box(&mut l);
        assert!((side.width - ROOM_W).abs() <= 0.5, "{size}: in, its whole width: {side:?}");
        assert!((side.x + side.width - window.width).abs() <= 0.5, "{size}: at the window's right edge: {side:?}");
        assert!(side.y >= theme::TOOLBAR_TOP + theme::TOOLBAR_H, "{size}: under the toolbar: {side:?}");
        // The rest squeezed: the editors narrower, still there; at the least size the inspector
        // folds to leave them their room.
        let now = l.app.view.avail_w;
        assert!(now > 0.0 && now < avail, "{size}: the editors {avail} → {now}");
        if size == "960x640" {
            assert!(!l.app.view.synth_open, "{size}: the inspector folded");
        } else {
            assert!(l.app.view.synth_open, "{size}: the inspector stays");
        }
        // The gear lit, and the quick tool switch waits while it is open (as for any popup).
        let (ox, oy) = l.app.canvas_origin();
        let sz = l.app.view.roll_size;
        l.move_once(iced::Point::new(ox + sz.width * 0.5, oy + sz.height * 0.5));
        l.step("keydown=q").unwrap();
        assert!(l.app.qt.phase.is_none(), "{size}: no quick tool switch while it is open");
        l.step("keyup=q").unwrap();
        // Escape: out, everything back.
        l.step("key=escape").unwrap();
        assert_eq!(side_box(&mut l).width, 0.0, "{size}: out");
        assert_eq!(l.app.view.synth_open, pane, "{size}: the inspector back");
        assert_eq!(l.app.view.vp, vp, "{size}: the zoom back");
    }
}

#[test]
fn the_screens_keys_keep_their_guards_and_leaving_closes_it() {
    let Ok(mut l) = Look::new(Tangents::boot(None)) else {
        eprintln!("no GPU: skipped");
        return;
    };
    l.step("size=1440x900").unwrap();
    l.step("msg=settings").unwrap();
    // A text field focused: the key is typing, no step.
    let mut focus = iced::advanced::widget::operation::focusable::focus::<()>(Id::new(crate::ui::toolbar::TEMPO_ID));
    l.operate(&mut focus);
    l.step(&format!("key={CMD}+backspace")).unwrap();
    assert_eq!(l.app.screen(), Screen::Main, "typing: no step");
    // No field: the step, and the panel goes with the main screen; the welcome screen's gear
    // hangs it again.
    let _ = l.app.update(Message::Dismiss);
    l.settle(&[]);
    l.step("msg=settings").unwrap();
    let mut unfocus = iced::advanced::widget::operation::focusable::unfocus::<()>();
    l.operate(&mut unfocus);
    l.step(&format!("key={CMD}+backspace")).unwrap();
    assert_eq!(l.app.screen(), Screen::Welcome, "the step");
    assert_eq!(side_box(&mut l).width, 0.0, "the panel gone with the main screen");
}
