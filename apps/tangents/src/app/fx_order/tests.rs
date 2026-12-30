use super::*;
use crate::app::Message;
use crate::app::hotspots::{HotMsg, RowKind, row_key};
use crate::app::mixer::MixMsg;
use crate::app::roll::tests_support::app;
use crate::model::matrix::{Slot, Source, Target, What};
use crate::model::notes::NoteKey;

const CH: Channel = Channel::Inst(0);

/// A chord over the first bar on the synth.
fn notes(a: &mut Tangents) {
    let q = a.studio.ticks_per_beat();
    a.studio
        .action("notes", |s, k| {
            for p in [45u8, 52, 57, 60] {
                s.add_note(k, &NoteKey { pitch: p, start: 0, length: 4 * q })?;
            }
            Ok(())
        })
        .unwrap();
}

fn bounce(a: &mut Tangents) -> Vec<Vec<f32>> {
    let path = crate::tempdir::TempFile::new("tangents-fx-order", "b.wav");
    a.studio.bounce(&path).unwrap();
    crate::recording::read_wav(&path).unwrap().0
}

fn add(a: &mut Tangents, plugin: &str) -> usize {
    let _ = a.update(Message::Mix(MixMsg::AddFx(plugin.into())));
    a.studio.effects(CH).last().unwrap().slot
}

fn chain(a: &Tangents) -> Vec<String> {
    a.studio.effects(CH).into_iter().map(|f| f.plugin).collect()
}

fn param(a: &mut Tangents, slot: usize, id: &str, v: f32) {
    a.studio.action("p", |s, k| s.set_fx_param(k, CH, slot, id, v)).unwrap();
}

fn mv(a: &mut Tangents, from: usize, to: usize) {
    let _ = a.update(Message::Mix(MixMsg::MoveFx(CH, from, to)));
}

fn differ(x: &[Vec<f32>], y: &[Vec<f32>]) -> f32 {
    x.iter().zip(y).flat_map(|(a, b)| a.iter().zip(b).map(|(p, q)| (p - q).abs())).fold(0.0, f32::max)
}

#[test]
fn the_order_is_heard_and_one_undo_puts_it_back() {
    let mut a = app();
    let _ = a.update(Message::Mix(MixMsg::Tab(CH)));
    notes(&mut a);
    let eq = add(&mut a, "eq_1band");
    param(&mut a, eq, "gain", 18.0);
    let sat = add(&mut a, "saturator");
    param(&mut a, sat, "drive", 30.0);
    let n = chain(&a).len();
    let before = bounce(&mut a);
    // The saturator before the eq.
    mv(&mut a, n - 1, n - 2);
    assert_eq!(chain(&a)[n - 2..], ["saturator".to_string(), "eq_1band".to_string()]);
    assert_eq!(a.studio.fx_param(CH, eq, "drive"), Some(30.0), "the saturator, with its drive, in the eq's slot");
    let after = bounce(&mut a);
    assert!(differ(&before, &after) > 1e-3, "saturating then boosting is not boosting then saturating");
    let _ = a.update(Message::Undo);
    assert_eq!(chain(&a)[n - 2..], ["eq_1band".to_string(), "saturator".to_string()], "one undo step");
    assert_eq!(bounce(&mut a), before);
    let _ = a.update(Message::Redo);
    assert_eq!(bounce(&mut a), after);
}

#[test]
fn automation_plays_on_the_same_effect_after_a_move() {
    let lane = |a: &mut Tangents, slot: usize| {
        let bar = a.studio.samples_at(a.studio.ticks_per_bar());
        a.studio
            .action("lane", |s, k| {
                s.write_fx_point(k, (CH, slot), "gain", 0, -12.0, None)?;
                s.write_fx_point(k, (CH, slot), "gain", bar, 12.0, None)
            })
            .unwrap();
    };
    let mut a = app();
    let _ = a.update(Message::Mix(MixMsg::Tab(CH)));
    notes(&mut a);
    let first = add(&mut a, "eq_1band");
    param(&mut a, first, "freq", 300.0);
    lane(&mut a, first);
    let second = add(&mut a, "eq_1band");
    param(&mut a, second, "freq", 3000.0);
    param(&mut a, second, "gain", 6.0);
    let n = chain(&a).len();
    mv(&mut a, n - 2, n - 1);
    assert!(a.studio.fx_automated(CH, second, "gain"), "the lane is in the slot its eq went to");
    assert!(!a.studio.fx_automated(CH, first, "gain"), "and not on the eq now in the first's slot");
    // The same as a project made in that order from the start.
    let mut b = app();
    let _ = b.update(Message::Mix(MixMsg::Tab(CH)));
    notes(&mut b);
    let s0 = add(&mut b, "eq_1band");
    param(&mut b, s0, "freq", 3000.0);
    param(&mut b, s0, "gain", 6.0);
    let s1 = add(&mut b, "eq_1band");
    param(&mut b, s1, "freq", 300.0);
    lane(&mut b, s1);
    let t = |x: &Tangents| {
        let s = x.studio.engine.session();
        let t = s.track(x.studio.channel_track(CH).unwrap()).unwrap();
        (t.mixer.inserts.clone(), t.automation.clone())
    };
    assert_eq!(t(&a), t(&b));
    assert_eq!(bounce(&mut a), bounce(&mut b));
}

#[test]
fn the_matrix_the_folds_the_hotspots_and_the_gamepad_follow_the_effect() {
    let mut a = app();
    let _ = a.update(Message::Mix(MixMsg::Tab(CH)));
    let t = a.studio.channel_track(CH).unwrap();
    let basics = a.studio.effects(CH).iter().find(|f| f.plugin == "tg-basics").map(|f| f.slot);
    let sat = add(&mut a, "saturator");
    let dub = add(&mut a, "tg-dub");
    // A matrix row on the saturator's drive.
    let target = Target { track: t.0, what: What::Param { slot: Slot::Insert { slot: sat as u8, plugin: "saturator".into() }, param: "drive".into() } };
    a.edit_matrix("row", |m| {
        let c = m.add_curve();
        m.add_row(Source::Curve { id: c }, vec![target.clone()]);
    });
    // The saturator open, in the hotspots, tg-dub on a gamepad (a made-up one).
    a.view.fx_open = [sat].into();
    let key = row_key(&a.chan_key(CH), &RowKind::Fx(sat, "saturator".into()));
    let _ = a.update(Message::Hot(HotMsg::Flame(key.clone())));
    assert!(a.projects.meta.hotspots.contains(&key));
    let pad =
        crate::app::pad_map::PadDevice { track: t.0, slot: dub as u8, plugin: "tg-dub".into(), armed: true, gyro: false, sticky: false, snap: false };
    a.projects.set_pad_devices(vec![pad]);
    // tg-basics folded (it shows open until folded).
    if let Some(b) = basics {
        let _ = a.update(Message::Mix(MixMsg::Expand(b)));
        assert!(a.projects.meta.folded.contains(&crate::app::mixer::fold_key(t, b)));
    }
    let n = chain(&a).len();
    // tg-dub to the top.
    mv(&mut a, n - 1, 0);
    let at = |a: &Tangents, p: &str| a.studio.effects(CH).iter().find(|f| f.plugin == p).map(|f| f.slot).unwrap();
    let (sat2, dub2) = (at(&a, "saturator"), at(&a, "tg-dub"));
    assert_ne!(sat2, sat);
    let row_slot = |a: &Tangents| match &a.projects.meta.matrix.rows[0].targets[0].target.what {
        What::Param { slot: Slot::Insert { slot, .. }, .. } => usize::from(*slot),
        _ => usize::MAX,
    };
    assert_eq!(row_slot(&a), sat2, "the matrix row still moves the saturator");
    assert_eq!(a.view.fx_open, [sat2].into(), "the open row stays open");
    assert!(a.projects.meta.hotspots.contains(&row_key(&a.chan_key(CH), &RowKind::Fx(sat2, "saturator".into()))));
    assert_eq!(usize::from(a.projects.meta.pad_devices[0].slot), dub2, "the gamepad holds tg-dub still");
    if let Some(b) = basics {
        let b2 = at(&a, "tg-basics");
        assert_ne!(b2, b);
        assert!(a.projects.meta.folded.contains(&crate::app::mixer::fold_key(t, b2)), "tg-basics stays folded");
        assert_eq!(a.default_open(CH, b2), Some(false));
    }
    // Undo: the order, the matrix and the view's settings all back.
    let _ = a.update(Message::Undo);
    assert_eq!((at(&a, "saturator"), at(&a, "tg-dub")), (sat, dub));
    assert_eq!(row_slot(&a), sat);
    assert_eq!(a.view.fx_open, [sat].into());
    assert!(a.projects.meta.hotspots.contains(&key));
    assert_eq!(usize::from(a.projects.meta.pad_devices[0].slot), dub);
    let _ = a.update(Message::Redo);
    assert_eq!(row_slot(&a), sat2);
    assert_eq!(a.view.fx_open, [sat2].into());
}

#[test]
fn the_menu_and_the_keys_move_one_place_and_not_past_the_ends() {
    let mut a = app();
    let _ = a.update(Message::Mix(MixMsg::Tab(CH)));
    let sat = add(&mut a, "saturator");
    add(&mut a, "phaser");
    let before = chain(&a);
    let n = before.len();
    let _ = a.update(Message::Mix(MixMsg::NudgeFx(CH, sat, false)));
    assert_eq!(chain(&a)[n - 1], "saturator");
    let last = a.studio.effects(CH).last().unwrap().slot;
    let _ = a.update(Message::Mix(MixMsg::NudgeFx(CH, last, false)));
    assert_eq!(chain(&a)[n - 1], "saturator", "already last");
    let _ = a.update(Message::Mix(MixMsg::NudgeFx(CH, last, true)));
    assert_eq!(chain(&a), before);
    // The header's menu.
    let _ = a.update(Message::Ctx(crate::app::context::CtxMsg::FxMenu(CH, sat, iced::Point::new(700.0, 500.0))));
    assert!(matches!(a.ctx.menu.as_ref().map(|m| &m.kind), Some(crate::app::context::MenuKind::Fx { .. })));
}

#[test]
fn a_saved_project_opens_in_the_new_order() {
    let mut a = app();
    let _ = a.update(Message::Mix(MixMsg::Tab(CH)));
    add(&mut a, "saturator");
    add(&mut a, "phaser");
    let n = chain(&a).len();
    mv(&mut a, n - 1, n - 2);
    let moved = chain(&a);
    let dir = crate::tempdir::TempDir::new("tangents-fx-order-save");
    let path = dir.join("session.scraft");
    a.studio.save(&path).unwrap();
    let o = crate::studio::Studio::open(&path).unwrap();
    let plugins: Vec<String> = o.effects(CH).into_iter().map(|f| f.plugin).collect();
    assert_eq!(plugins, moved);
}

#[test]
fn chains_in_another_order_are_found_and_nothing_else() {
    let mut a = app();
    let _ = a.update(Message::Mix(MixMsg::Tab(CH)));
    add(&mut a, "saturator");
    let was = a.studio.engine.session_arc();
    add(&mut a, "phaser");
    assert!(moved_chains(&was, a.studio.engine.session()).is_empty(), "an effect added is not a move");
    let was = a.studio.engine.session_arc();
    let n = chain(&a).len();
    mv(&mut a, n - 1, 0);
    let moved = moved_chains(&was, a.studio.engine.session());
    assert_eq!(moved.len(), 1);
    assert_eq!(moved[0].0, a.studio.channel_track(CH).unwrap());
}

#[test]
fn keys_name_the_slot_they_followed() {
    let t = TrackId(12);
    assert_eq!(fold_key_moved("12:1", t, &[1, 2, 0]), "12:2");
    assert_eq!(fold_key_moved("13:1", t, &[1, 2, 0]), "13:1");
    assert_eq!(row_key_moved("t12:fx.0.saturator", "t12", &[1, 0]), "t12:fx.1.saturator");
    assert_eq!(row_key_moved("t120:fx.0.saturator", "t12", &[1, 0]), "t120:fx.0.saturator");
    assert_eq!(row_key_moved("t12:synth.pads", "t12", &[1, 0]), "t12:synth.pads");
}

/// Through the real widgets (a headless window; skipped where there is no GPU): the drag of a
/// header moves it, a click on its light only switches it. (Scrolled to the fx tab's end, the
/// window tall enough for all three rows there; the points are down from the saturator's header.)
#[test]
fn a_header_dragged_moves_its_effect_and_a_click_does_not() {
    let Ok(mut l) = crate::look::Look::new(Tangents::boot(None)) else { return };
    for s in ["size=960x760", "msg=fx-chain", "msg=insp:fx", "wheel=780,500,-60"] {
        l.step(s).unwrap();
    }
    let texts = |l: &mut crate::look::Look, name: &str| {
        // The texts, and the inspector's scroll (texts in it are reported where they would be
        // unscrolled).
        struct Texts(Vec<(String, iced::Rectangle)>, f32);
        impl iced::advanced::widget::Operation for Texts {
            fn traverse(&mut self, operate: &mut dyn FnMut(&mut dyn iced::advanced::widget::Operation)) {
                operate(self);
            }
            fn text(&mut self, _id: Option<&iced::advanced::widget::Id>, bounds: iced::Rectangle, text: &str) {
                self.0.push((text.to_string(), bounds));
            }
            fn scrollable(
                &mut self,
                id: Option<&iced::advanced::widget::Id>,
                _bounds: iced::Rectangle,
                _content: iced::Rectangle,
                t: iced::Vector,
                _: &mut dyn iced::advanced::widget::operation::Scrollable,
            ) {
                if id == Some(&iced::advanced::widget::Id::new(crate::app::autoauto::INSPECTOR_SCROLL)) {
                    self.1 = t.y;
                }
            }
        }
        let mut t = Texts(Vec::new(), 0.0);
        l.operate(&mut t);
        let y = t.0.iter().find(|(s, _)| s == name).map(|(_, r)| r.center_y()).expect("its header");
        (y - t.1).round()
    };
    // The first header's line, and a folded row's height with the gap after it.
    let y = texts(&mut l, "saturator");
    let step = texts(&mut l, "eq 1-band") - y;
    let at = |x: f32, rows: f32| format!("{x},{}", y + rows * step);
    let names = |l: &crate::look::Look| -> Vec<String> { l.app.studio.effects(CH).into_iter().map(|f| f.plugin).skip_while(|p| p == "tg-basics").collect() };
    assert_eq!(names(&l), ["saturator", "eq_1band", "phaser"]);
    // A click on the saturator's light: bypassed, not moved.
    l.step(&format!("click={}", at(645.0, 0.0))).unwrap();
    assert_eq!(names(&l), ["saturator", "eq_1band", "phaser"]);
    let sat = l.app.studio.effects(CH).into_iter().find(|f| f.plugin == "saturator").unwrap();
    assert!(sat.bypass, "the click switched it (the header at {y})");
    // Its header dragged below the phaser.
    l.step(&format!("drag={},{}", at(720.0, 0.0), at(720.0, 2.4))).unwrap();
    assert_eq!(names(&l), ["eq_1band", "phaser", "saturator"]);
    // From the grip at once; escape cancels a drag.
    l.step(&format!("hold={},{}", at(633.0, 0.0), at(633.0, 2.4))).unwrap();
    l.step("key=escape").unwrap();
    l.step("release").unwrap();
    assert_eq!(names(&l), ["eq_1band", "phaser", "saturator"]);
    // A right click on a header: its menu.
    l.step(&format!("rclick={}", at(720.0, 1.0))).unwrap();
    let menu = l.app.ctx.menu.as_ref().map(|m| format!("{:?}", m.kind));
    assert_eq!(menu.as_deref(), Some("Fx { ch: Inst(0), slot: 1 }"), "the phaser's menu (slot 1 after the move)");
    let at = l.app.ctx.menu.as_ref().unwrap().at;
    assert_eq!((at.x, at.y), (720.0, y + step), "where the click was in the window (not in the scrolled content)");
}


/// Where effect row `key` shows in the window, its section found by its id, with the inspector
/// scrolled to its top (a control touched opens its lane, which may scroll it).
fn row_at(l: &mut crate::look::Look, key: &str) -> iced::Rectangle {
    use iced::advanced::widget::{Id, Operation, operation};
    struct At(Id, Option<iced::Rectangle>, f32);
    impl Operation for At {
        fn traverse(&mut self, operate: &mut dyn FnMut(&mut dyn Operation)) {
            operate(self);
        }
        fn container(&mut self, id: Option<&Id>, bounds: iced::Rectangle) {
            if id == Some(&self.0) {
                self.1 = Some(bounds);
            }
        }
        fn scrollable(&mut self, id: Option<&Id>, _: iced::Rectangle, _: iced::Rectangle, by: iced::Vector, _: &mut dyn operation::Scrollable) {
            if id == Some(&Id::new(crate::app::autoauto::INSPECTOR_SCROLL)) {
                self.2 = by.y;
            }
        }
    }
    let top = operation::scrollable::AbsoluteOffset { x: None, y: Some(0.0) };
    l.operate(&mut operation::scrollable::scroll_to::<()>(Id::new(crate::app::autoauto::INSPECTOR_SCROLL), top));
    let mut at = At(crate::ui::unfold::id(key), None, 0.0);
    l.operate(&mut at);
    assert_eq!(at.2, 0.0, "at its top");
    at.1.unwrap_or_else(|| panic!("{key} is there"))
}

/// Through the real widgets: an open effect is dragged by its header's words and line only. A
/// press beside a slider, between the pads, on a pad or on a header's button never takes the row
/// (tg-basics, open at the top of the synth's chain; the points are from its row's corner).
#[test]
fn an_open_effect_is_dragged_by_its_header_and_never_by_its_body() {
    use iced::mouse::Interaction;
    let Ok(mut l) = crate::look::Look::new(Tangents::boot(None)) else { return };
    let _ = l.app.update(Message::Mix(MixMsg::Tab(CH)));
    add(&mut l.app, "tg-basics");
    // (Tall enough that the rows under the open one show: a drop needs them.)
    for s in ["size=1440x1400", "msg=fx-chain", "msg=insp:fx"] {
        l.step(s).unwrap();
    }
    let slot = l.app.studio.effects(CH).into_iter().find(|f| f.plugin == "tg-basics").expect("tg-basics").slot;
    let was = chain(&l.app);
    assert!(was[0] == "tg-basics" && was.len() >= 4, "{was:?}");
    let key = row_key(&l.app.chan_key(CH), &RowKind::Fx(slot, "tg-basics".into()));
    // A press at a point of the row, dragged to `down` in the window: the cursor while held.
    let hold = |l: &mut crate::look::Look, x: f32, y: f32, down: f32| {
        let r = row_at(l, &key);
        l.step(&format!("hold={},{},{},{down}", r.x + x, r.y + y, r.x + x)).unwrap();
        let shown = l.interaction();
        l.step("release").unwrap();
        shown
    };
    let click = |l: &mut crate::look::Look, x: f32, y: f32| {
        let r = row_at(l, &key);
        l.step(&format!("click={},{}", r.x + x, r.y + y)).unwrap();
    };
    let r = row_at(&mut l, &key);
    assert!(r.height > 200.0, "open: {r:?}");
    let (head, right, low) = (10.0, r.width, 1390.0);
    let lowpass = |l: &crate::look::Look| l.app.studio.fx_param(CH, slot, "lowpass").unwrap_or(0.0);
    // The slider takes its own drag.
    let open_at = lowpass(&l);
    hold(&mut l, 13.0, 134.0, r.y + 70.0);
    let raised = lowpass(&l);
    assert!(raised > open_at, "the lp slider dragged up: {raised}");
    assert_eq!(chain(&l.app), was);
    for (what, x, y) in [
        ("beside the lp slider", 30.0, 90.0),
        ("between the pads", 120.0, 155.0),
        ("the equalizer's empty ground", 60.0, 60.0),
        ("a pad's empty ground", 60.0, 215.0),
        ("the header's bin", right - 36.0, head),
        ("the header's chevron", right - 1.0, head),
    ] {
        let shown = hold(&mut l, x, y, low);
        // (A pad under the press takes it, with the same cursor.)
        assert!(what.starts_with("a pad") || shown != Some(Interaction::Grabbing), "{what}: no drag");
        assert_eq!(chain(&l.app), was, "{what}: the order stays");
        assert_eq!(lowpass(&l), raised, "{what}: not on the slider");
    }
    // The header's chevron and its name still click.
    click(&mut l, right - 1.0, head);
    assert!(row_at(&mut l, &key).height < 60.0, "folded");
    click(&mut l, right - 1.0, head);
    assert!(row_at(&mut l, &key).height > 200.0, "open again");
    // So do its name, its line and, folded, the line under them.
    for (x, y, folded) in [(30.0, head, true), (95.0, 27.0, false), (95.0, head, true), (30.0, head, false)] {
        click(&mut l, x, y);
        assert_eq!(row_at(&mut l, &key).height < 60.0, folded, "a click at {x},{y}");
    }
    assert!(!l.app.studio.insert(CH, slot).unwrap().bypass, "none of them switched it");
    click(&mut l, 4.0, head);
    assert!(l.app.studio.insert(CH, slot).unwrap().bypass, "its light switched it");
    assert!(row_at(&mut l, &key).height > 200.0, "and did not fold it");
    assert_eq!(chain(&l.app), was);
    // Its header dragged, by the line and by the name: moved.
    for x in [95.0, 30.0] {
        assert_eq!(hold(&mut l, x, head, low), Some(Interaction::Grabbing), "from the header at {x}");
        let now = chain(&l.app);
        assert_ne!(now, was);
        assert_eq!(now.last(), was.first(), "the first effect went last");
        let _ = l.app.update(Message::Undo);
        l.settle(&[]);
        assert_eq!(chain(&l.app), was);
    }
}
