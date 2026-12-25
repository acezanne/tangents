//! A track's name edited in the inspector's head, in the window: every kind of track, kept by
//! enter and by a click elsewhere, called off by escape; the drum tracks stay drum tracks. And the
//! matrix' mark beside the colour.

use super::*;
use crate::app::mixer::MixMsg;
use crate::look::Look;
use crate::model::project::ProjectFile;
use iced::Rectangle;
use iced::advanced::widget::{Id, Operation, operation::Focusable};
use soundcraft_engine::Engine;

fn window() -> Option<Look> {
    let mut look = Look::new(Tangents::boot(None)).ok()?;
    look.step("size=1440x900").ok()?;
    look.settle(&[]);
    Some(look)
}

#[derive(Default)]
struct Seen {
    texts: Vec<(String, Rectangle)>,
    field: Option<Rectangle>,
    focused: bool,
    mark: Option<Rectangle>,
}

impl Operation for Seen {
    fn traverse(&mut self, operate: &mut dyn FnMut(&mut dyn Operation)) {
        operate(self);
    }
    fn text(&mut self, _: Option<&Id>, bounds: Rectangle, text: &str) {
        self.texts.push((text.to_string(), bounds));
    }
    fn focusable(&mut self, id: Option<&Id>, bounds: Rectangle, state: &mut dyn Focusable) {
        if id == Some(&Id::new(NAME_ID)) {
            (self.field, self.focused) = (Some(bounds), state.is_focused());
        }
    }
    fn container(&mut self, id: Option<&Id>, bounds: Rectangle) {
        if id == Some(&Id::new(crate::app::panel::MATRIX_MARK_ID)) {
            self.mark = Some(bounds);
        }
    }
}

fn seen(look: &mut Look) -> Seen {
    let mut s = Seen::default();
    look.operate(&mut s);
    let left = look.app.view.window_w - theme::OUTER - look.app.view.pane_w;
    s.texts.retain(|(_, r)| r.x >= left);
    s
}

/// `ch` inspected, its name in the head clicked: where the name was.
fn edit(look: &mut Look, ch: Channel) -> Rectangle {
    let _ = look.app.update(Message::Mix(MixMsg::Tab(ch)));
    look.settle(&[]);
    let name = look.app.channel_name(ch);
    let at = seen(look).texts.into_iter().find(|(t, _)| *t == name).unwrap_or_else(|| panic!("{ch:?}: {name}")).1;
    look.step(&format!("click={},{}", at.x + 4.0, at.center_y())).unwrap();
    at
}

fn steps(look: &Look) -> usize {
    look.app.studio.engine.undo_history().len()
}

#[test]
fn every_tracks_name_is_edited_in_place_one_undo_step() {
    let Some(mut look) = window() else { return };
    look.app.add_audio_track();
    look.app.add_roll_track();
    let kit = look.app.studio.instrument(look.app.studio.base_drums).unwrap();
    look.app.studio.action("drums", |s, k| s.add_drum_track(k, &kit)).unwrap();
    look.settle(&[]);
    let mut all = vec![Channel::Inst(0)];
    all.extend(look.app.studio.audio_channels());
    all.extend(look.app.studio.roll_channels());
    all.extend(look.app.studio.drum_channels());
    assert_eq!(all.len(), 5);
    for (i, ch) in all.into_iter().enumerate() {
        let (was, n) = (look.app.channel_name(ch), steps(&look));
        let (tool, drums, playing) = (look.app.view.tool, look.app.studio.drum_tracks(), look.app.player.is_playing());
        let at = edit(&mut look, ch);
        let s = seen(&mut look);
        let field = s.field.expect("a field");
        assert!(s.focused && (field.x - at.x).abs() < 1.0 && (field.center_y() - at.center_y()).abs() < 2.0, "{ch:?}: in place: {at:?} {field:?}");
        // (Letters that are shortcuts, a digit that mutes a row and the space bar.)
        look.step(&format!("type=vb {i}a")).unwrap();
        assert!(look.app.view.popup.is_none() && look.app.view.tool == tool && look.app.player.is_playing() == playing, "{ch:?}: no shortcut");
        assert_eq!((look.app.channel_name(ch), steps(&look)), (was.clone(), n), "{ch:?}: not before it is kept");
        look.step("key=enter").unwrap();
        let name = format!("vb {i}a");
        assert_eq!((look.app.channel_name(ch), steps(&look)), (name.clone(), n + 1), "{ch:?}");
        let s = seen(&mut look);
        assert!(s.field.is_none() && s.texts.iter().any(|(t, _)| *t == name), "{ch:?}: shown");
        assert_eq!(look.app.studio.drum_tracks(), drums, "{ch:?}: the same drum tracks");
        let _ = look.app.update(Message::Undo);
        assert_eq!(look.app.channel_name(ch), was, "{ch:?}: undone");
        let _ = look.app.update(Message::Redo);
        assert_eq!((look.app.channel_name(ch), look.app.studio.drum_tracks()), (name, drums), "{ch:?}: redone");
    }
}

#[test]
fn a_click_elsewhere_keeps_it_escape_and_nothing_typed_do_not() {
    let Some(mut look) = window() else { return };
    let ch = Channel::Inst(0);
    let was = look.app.channel_name(ch);
    let n = steps(&look);
    edit(&mut look, ch);
    look.step("type=pad").unwrap();
    look.step("key=escape").unwrap();
    assert!(look.app.head_name.is_none() && look.app.channel_name(ch) == was, "called off");
    let at = edit(&mut look, ch);
    look.step("key=backspace").unwrap();
    look.step("key=enter").unwrap();
    assert!(look.app.head_name.is_none() && look.app.channel_name(ch) == was, "empty: as it was");
    assert_eq!(steps(&look), n);
    edit(&mut look, ch);
    look.step("type=pad").unwrap();
    look.step(&format!("click={},{}", at.x + 8.0, at.center_y())).unwrap();
    assert!(look.app.head_name.is_some() && seen(&mut look).focused, "a click in the field stays in it");
    look.step(&format!("click={},{}", at.x + 60.0, at.y + 200.0)).unwrap();
    assert!(look.app.head_name.is_none());
    assert_eq!(look.app.channel_name(ch), "pad", "a click elsewhere keeps it");
    // Another channel inspected without a click: kept too, on its own track.
    edit(&mut look, ch);
    look.step("type=lead").unwrap();
    let _ = look.app.update(Message::Mix(MixMsg::Tab(Channel::Drums)));
    assert_eq!((look.app.channel_name(ch), look.app.channel_name(Channel::Drums)), ("lead".into(), "drums".into()));
}

#[test]
fn names_follow_the_rules_of_a_dropped_files() {
    let mut a = crate::app::roll::tests_support::app();
    let name = |a: &mut Tangents, ch: Channel, s: &str| {
        let _ = a.update(Message::Mix(MixMsg::Tab(ch)));
        let t = a.studio.channel_track(ch).unwrap();
        let _ = a.update(Message::HeadName(NameMsg::Edit(t.0)));
        let _ = a.update(Message::HeadName(NameMsg::Input(s.into())));
        let _ = a.update(Message::HeadName(NameMsg::Done));
        a.channel_name(ch)
    };
    assert_eq!(name(&mut a, Channel::Inst(0), "  Big   Bass "), "big bass");
    assert_eq!(name(&mut a, Channel::Inst(0), &"x".repeat(80)).chars().count(), NAME_LEN);
    assert_eq!(name(&mut a, Channel::Drums, "big bass"), "big bass");
    assert_eq!(name(&mut a, Channel::Inst(0), "big bass"), "big bass 2", "taken");
    assert_eq!(name(&mut a, Channel::Inst(0), "drums 2"), "drums 2 melody", "a drum track's");
    assert_eq!(a.studio.instruments().len(), 1);
}

/// Named by hand a drum track stays one: opened again, copied, and in the project's picture.
#[test]
fn a_drum_track_with_another_name_is_still_one() {
    let mut a = crate::app::roll::tests_support::app();
    let kit = a.studio.instrument(a.studio.base_drums).unwrap();
    let extra = a.studio.action("drums", |s, k| s.add_drum_track(k, &kit)).unwrap();
    let main = a.studio.base_drums;
    // (The added one even takes the main one's old name, and the main one an added one's.)
    for (t, name) in [(main, "drums 7"), (extra, "drums")] {
        a.studio.action("rename track", |s, k| s.rename_track(k, t, name)).unwrap();
    }
    let was = a.studio.drum_tracks();
    assert_eq!(was.iter().map(|d| d.track).collect::<Vec<_>>(), [extra, main]);
    let text = a.studio.engine.session().to_json().unwrap();
    let session = soundcraft_engine::model::Session::from_json(&text).unwrap();
    let (kinds, base) = crate::bring::kinds(&session, &ProjectFile::new("p".into(), 0));
    assert_eq!(base, Some(main.0));
    assert_eq!(kinds.iter().filter(|(_, k)| *k == crate::bring::Kind::Drums).count(), 2);
    let again = crate::studio::Studio::from_engine(Engine::new(session)).unwrap();
    assert_eq!((again.base_drums, again.drum_tracks()), (main, was));
    let copy = a.studio.action("copy", |s, k| s.duplicate_track(k, extra, Vec::new())).unwrap();
    assert!(a.studio.is_drum_track(copy) && a.studio.drum_tracks().len() == 3);
}

/// The matrix' mark stands beside the colour while the track is driven or sent notes, says which,
/// and opens the matrix.
#[test]
fn the_matrix_mark_stands_beside_the_colour() {
    use crate::app::context::CtxMsg;
    use crate::model::matrix::{Source, Target, What};
    use crate::model::shapes::{Anchor, Pt, Shape};
    let Some(mut look) = window() else { return };
    look.app.add_roll_track();
    let shape = Shape::new(0, vec![Anchor::corner(Pt::new(0.0, 60.0)), Anchor::corner(Pt::new(4.0, 64.0))]);
    look.app.edit_shapes("setup", vec![shape]);
    let (synth, roll, drums) = (look.app.studio.synth, look.app.studio.roll_channels()[0], Channel::Drums);
    let mark = |look: &mut Look, ch: Channel| {
        let _ = look.app.update(Message::Mix(MixMsg::Tab(ch)));
        look.settle(&[]);
        let s = seen(look);
        assert!(!s.texts.iter().any(|(t, _)| t == "matrix"), "{ch:?}: no word");
        s.mark.map(|r| (r, s.texts.iter().find(|(t, _)| *t == look.app.channel_name(ch)).unwrap().1))
    };
    let inst = Channel::Inst(0);
    let synth = look.app.studio.channel_track(inst).unwrap_or(synth);
    assert!(mark(&mut look, inst).is_none() && mark(&mut look, roll).is_none() && mark(&mut look, drums).is_none());
    // A parameter driven.
    look.app.edit_matrix("t", |m| {
        m.add_row(Source::Shape { index: 0 }, vec![Target { track: synth.0, what: What::Volume }]);
    });
    let (r, name) = mark(&mut look, inst).expect("the mark");
    assert!(r.y > name.y + name.height && r.x > name.x + 15.0 && r.x < name.x + 32.0, "beside the colour, under the name: {r:?} {name:?}");
    assert_eq!(look.app.matrix_cables(synth.0).len(), 1);
    assert!(mark(&mut look, roll).is_none(), "the source's row does not reach this one");
    // Notes sent.
    for ch in [roll, drums] {
        let t = look.app.studio.channel_track(ch).unwrap();
        let _ = look.app.update(Message::Ctx(CtxMsg::AddTarget(0)));
        let _ = look.app.update(Message::Ctx(CtxMsg::SendNotes(t.0)));
        assert_eq!(look.app.matrix_driven(t.0), ["notes"]);
        assert!(mark(&mut look, ch).is_some(), "{ch:?}");
    }
    let (r, _) = mark(&mut look, drums).unwrap();
    assert!(!look.app.matrix_open());
    look.step(&format!("click={},{}", r.center_x(), r.center_y())).unwrap();
    assert!(look.app.matrix_open(), "a click opens the matrix");
}
