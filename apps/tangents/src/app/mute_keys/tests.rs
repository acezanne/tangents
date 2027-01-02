use super::*;
use crate::app::roll::tests_support::app;
use crate::model::mix::Channel;
use crate::state::Editor;
use iced::keyboard::{Location, Modifiers, key};

fn press(a: &mut Tangents, k: Key, code: key::Code) {
    let _ = a.update(Message::Key(keyboard::Event::KeyPressed {
        key: k.clone(),
        modified_key: k,
        physical_key: key::Physical::Code(code),
        location: Location::Standard,
        modifiers: Modifiers::empty(),
        text: None,
        repeat: false,
    }));
}

fn letter(a: &mut Tangents, c: &str, code: key::Code) {
    press(a, Key::Character(c.into()), code);
}

fn f5(a: &mut Tangents) {
    press(a, Key::Named(Named::F5), key::Code::F5);
}

fn menu_on(a: &mut Tangents, at: MuteAt) {
    let _ = a.update(msg(MuteKeyMsg::Menu(at, Point::new(40.0, 500.0))));
}

fn asked(a: &Tangents) -> bool {
    matches!(a.ctx.menu.as_ref().map(|m| &m.kind), Some(MenuKind::MuteKey { .. }))
}

#[test]
fn the_menu_takes_the_next_key_but_no_shortcuts() {
    let mut a = app();
    let bd = MuteAt::Row(a.studio.base_drums.0, 0);
    let tool = a.view.canvas_tool;
    menu_on(&mut a, bd);
    letter(&mut a, "b", key::Code::KeyB);
    assert!(asked(&a) && a.mute_key(bd) == Some(Hotkey::Digit(1)), "b stays the brush's");
    assert_eq!(a.view.canvas_tool, tool, "and does nothing here");
    f5(&mut a);
    assert!(!asked(&a) && a.mute_key(bd) == Some(Hotkey::F(5)));
    letter(&mut a, "1", key::Code::Digit1);
    assert!(!a.muted_at(bd), "1 is not its key any more");
    f5(&mut a);
    assert!(a.muted_at(bd));
    menu_on(&mut a, bd);
    press(&mut a, Key::Named(Named::Backspace), key::Code::Backspace);
    assert_eq!(a.mute_key(bd), None);
}

/// A drum, a piano roll track, a canvas layer on one key: muted together whatever each was,
/// then back together; the tracks in one undo step.
#[test]
fn what_shares_a_key_is_a_mute_group() {
    let mut a = app();
    let _ = a.update(Message::AddRollTrack);
    let _ = a.update(Message::AddInstrument);
    let roll = a.studio.roll_tracks()[0].track;
    let (layer, other) = (a.studio.instruments()[0].track, a.studio.instruments()[1].track);
    let all = [MuteAt::Row(a.studio.base_drums.0, 1), MuteAt::Track(roll.0), MuteAt::Track(layer.0)];
    for at in all {
        let _ = a.update(msg(MuteKeyMsg::Give(at, Some(Hotkey::F(5)))));
    }
    let _ = a.update(msg(MuteKeyMsg::Toggle(all[1])));
    assert!(a.muted_at(all[1]) && !a.muted_at(all[2]), "a click on a mark is that one's alone");
    f5(&mut a);
    assert!(all.iter().all(|p| a.muted_at(*p)) && !a.studio.muted(other));
    f5(&mut a);
    assert!(all.iter().all(|p| !a.muted_at(*p)));
    let _ = a.update(Message::Undo);
    assert!(a.muted_at(all[1]) && a.muted_at(all[2]), "one step for both tracks");
}

/// In the window: a mark at every header and layer, on one column, level with the chevron; a
/// right click on a header's, a layer's and a drum's opens its menu.
#[test]
fn in_the_window_every_track_layer_and_drum_has_its_mark_in_one_column() {
    use iced::advanced::widget::{Id, Operation};
    #[derive(Default)]
    struct Boxes(Vec<iced::Rectangle>, Vec<iced::Rectangle>);
    impl Operation for Boxes {
        fn traverse(&mut self, operate: &mut dyn FnMut(&mut dyn Operation)) {
            operate(self);
        }
        fn container(&mut self, id: Option<&Id>, bounds: iced::Rectangle) {
            if id == Some(&Id::new(MARK_ID)) {
                self.0.push(bounds);
            } else if id == Some(&Id::new(theme::CHEVRON_ID)) {
                self.1.push(bounds);
            }
        }
    }
    let Ok(mut l) = crate::look::Look::new(Tangents::boot(None)) else {
        eprintln!("no GPU: skipped");
        return;
    };
    l.step("size=1440x900").unwrap();
    let _ = l.app.update(Message::AddRollTrack);
    let _ = l.app.update(Message::AddInstrument);
    let _ = l.app.update(Message::SetEditor(Editor::Canvas));
    l.settle(&[]);
    let mut b = Boxes::default();
    l.operate(&mut b);
    let Boxes(marks, chevrons) = b;
    let layers = l.app.studio.instruments().len();
    assert_eq!(marks.len(), layers + chevrons.len(), "{marks:?}");
    assert!(marks.iter().all(|m| (m.x - marks[0].x).abs() < 0.01));
    for c in &chevrons {
        assert!(marks.iter().any(|m| (m.center_y() - c.center_y()).abs() < 1.0 && m.x + m.width <= c.center_x()), "{c:?} in {marks:?}");
    }
    let of = |l: &crate::look::Look| match l.app.ctx.menu.as_ref().map(|m| &m.kind) {
        Some(MenuKind::MuteKey { of, .. }) => Some(*of),
        _ => None,
    };
    let base = l.app.studio.base_drums;
    let (row_h, grid_y) = (l.app.drum_row_h_of(base), chevrons.iter().map(|c| c.center_y()).fold(0.0, f32::max) + HEADER_H / 2.0);
    let top = l.app.drum_rows(base).last().copied().unwrap();
    let drum = Point::new(marks[0].center_x(), grid_y + row_h / 2.0);
    let mut seen = Vec::new();
    for at in marks.iter().map(iced::Rectangle::center).chain([drum]) {
        l.step(&format!("rclick={},{}", at.x, at.y)).unwrap();
        seen.extend(of(&l));
        l.app.ctx.menu = None;
        l.settle(&[]);
    }
    assert_eq!(seen.len(), marks.len() + 1, "{seen:?}");
    assert!(seen.contains(&MuteAt::Track(l.app.studio.channel_track(Channel::Inst(0)).unwrap().0)) && seen.contains(&MuteAt::Track(base.0)));
    assert_eq!(seen.last(), Some(&MuteAt::Row(base.0, top)));
    // An alt click on the drum's name: its chain, not its mute; a plain one its mute.
    let name = (drum.x + KEY_W + 8.0, drum.y);
    let now = |l: &crate::look::Look| (crate::drum_fx::has(l.app.studio.rows_b(base), top), l.app.studio.row_mutes_of(base)[top]);
    for (held, want) in [(Modifiers::ALT, (true, false)), (Modifiers::empty(), (true, true)), (Modifiers::ALT, (false, true))] {
        l.settle(&[iced::Event::Keyboard(keyboard::Event::ModifiersChanged(held))]);
        l.step(&format!("click={},{}", name.0, name.1)).unwrap();
        assert_eq!(now(&l), want, "{held:?}");
    }
}

#[test]
fn an_added_drum_tracks_rows_and_a_reopened_project_keep_their_keys() {
    let root = crate::tempdir::TempDir::new("tangents-mute-keys");
    let store = || crate::model::project::Store::new(root.to_path_buf());
    let mut a = Tangents::boot(Some(store()));
    let _ = a.update(Message::AddDrumTrack);
    let t = a.studio.drums;
    let at = MuteAt::Row(t.0, 0);
    assert_eq!(a.mute_key(at), None, "only the default track's are preset");
    let _ = a.update(msg(MuteKeyMsg::Give(at, Some(Hotkey::Letter('m')))));
    let text = serde_json::to_string(&a.projects.meta).unwrap();
    a.projects.meta = serde_json::from_str(&text).unwrap();
    letter(&mut a, "m", key::Code::KeyM);
    assert!(a.muted_at(at) && !a.muted_at(MuteAt::Row(a.studio.base_drums.0, 0)));
}

/// The marks line up: empty ones and those of one key as wide as each other, a function key's
/// within the column.
#[test]
fn marks_begin_together_and_end_clear_of_the_mute_ring() {
    let w = |m: &Mark| theme::text_w_in(&m.words, m.size, fonts::mono());
    let empty = mark(None);
    for k in Hotkey::offered().into_iter().flatten() {
        let m = mark(Some(k));
        assert!(m.x == empty.x && m.x >= 0.0, "{}", m.words);
        if m.words.len() == 3 {
            assert!((w(&m) - w(&empty)).abs() < 0.1, "{}", m.words);
        } else {
            assert!(m.x + w(&m) <= KEY_W + 2.0, "{}: {}", m.words, m.x + w(&m));
        }
    }
}
