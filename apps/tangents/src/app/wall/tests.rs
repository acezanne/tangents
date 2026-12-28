use super::*;
use crate::app::roll::tests_support::app;
use soundcraft_engine::model::Insert;

const AREA: Size = Size::new(1400.0, 760.0);

/// An app whose drum track plays a third-party instrument through a third-party effect (neither
/// is installed: they have no editors), the wall open with nowhere to put editors.
fn walled() -> (Tangents, TrackId) {
    let mut a = app();
    let t = a.studio.base_drums;
    let track = a.studio.engine.session_mut().track_mut(t).unwrap();
    track.instrument = Some(Insert::new("clap:some.kit"));
    *track.mixer.inserts.iter_mut().find(|i| i.is_none()).unwrap() = Some(Insert::new("vst3:some.echo"));
    let _ = a.update(Message::Wall(WallMsg::Toggle));
    a.wall.parent = Some((None, 1.0));
    a.wall.area.set(AREA);
    a.wall_tick();
    (a, t)
}

/// The tiles as if their editors were on the wall, each of its own size.
fn with_editors(a: &mut Tangents) {
    for (t, own) in a.wall.tiles.iter_mut().zip([Size::new(600.0, 400.0), Size::new(900.0, 500.0)]) {
        (t.out, t.own) = (None, Some(own));
    }
}

#[test]
fn the_wall_opens_from_its_message_and_escape_closes_it() {
    let mut a = app();
    assert!(!a.wall.open);
    let _ = a.update(Message::Wall(WallMsg::Toggle));
    assert!(a.wall.open && a.busy_reasons().contains(&"plugin wall"));
    let _ = a.update(Message::Escape);
    assert!(!a.wall.open);
}

#[test]
fn its_tiles_are_the_projects_third_party_plugins_instrument_first() {
    let (mut a, t) = walled();
    let keys: Vec<Key> = a.wall.tiles.iter().map(|x| x.key).collect();
    assert_eq!(keys.len(), 2, "the built-in devices have no tile");
    assert_eq!(keys[0], (t, INSTRUMENT_SLOT));
    assert_eq!(keys[1].0, t);
    assert!(a.wall.tiles.iter().all(|x| x.name.contains(" · ") && x.name == x.name.to_lowercase()));
    // Without an editor they are names at the foot, and say why.
    let laid = a.wall.laid(AREA);
    assert!(laid.tiles.is_empty() && laid.small.len() == 2 && a.wall.tiles.iter().all(|x| x.out.is_some()));
    // A plugin taken off its track loses its tile.
    a.studio.engine.session_mut().track_mut(t).unwrap().mixer.inserts.iter_mut().for_each(|i| *i = None);
    a.wall_tick();
    assert_eq!(a.wall.tiles.len(), 1);
}

#[test]
fn the_switch_picks_instruments_effects_or_both() {
    let (mut a, _) = walled();
    with_editors(&mut a);
    let shown = |a: &Tangents| a.wall.laid(AREA).tiles.iter().map(|(i, ..)| a.wall.tiles[*i].key.1 == INSTRUMENT_SLOT).collect::<Vec<_>>();
    assert_eq!(shown(&a), [true, false]);
    let _ = a.update(Message::Wall(WallMsg::Show(Show::Instruments)));
    assert_eq!(shown(&a), [true]);
    let _ = a.update(Message::Wall(WallMsg::Show(Show::Fx)));
    assert_eq!(shown(&a), [false]);
}

#[test]
fn a_tile_grows_at_the_others_cost_and_goes_back_to_its_own_size() {
    let (mut a, _) = walled();
    with_editors(&mut a);
    let k = a.wall.tiles[0].key;
    let widths = |a: &Tangents| a.wall.laid(AREA).tiles.iter().map(|(_, _, c)| c.width).collect::<Vec<_>>();
    let before = widths(&a);
    for _ in 0..3 {
        let _ = a.update(Message::Wall(WallMsg::Step(k, true)));
    }
    let after = widths(&a);
    assert!(after[0] > before[0] && after[1] < before[1], "{before:?} {after:?}");
    // A drag on the grip resizes too, from where the pointer was first seen.
    let _ = a.update(Message::Wall(WallMsg::Grip(k)));
    let _ = a.update(Message::Wall(WallMsg::Drag(Point::new(500.0, 40.0))));
    let _ = a.update(Message::Wall(WallMsg::Drag(Point::new(380.0, 40.0))));
    let _ = a.update(Message::Wall(WallMsg::Release));
    assert!(widths(&a)[0] < after[0] && !a.wall_held());
    let _ = a.update(Message::Wall(WallMsg::OwnSize(k)));
    assert_eq!(widths(&a), before);
}

#[test]
fn a_minimized_tile_is_a_name_at_the_foot_until_it_is_brought_back() {
    let (mut a, _) = walled();
    with_editors(&mut a);
    let k = a.wall.tiles[1].key;
    let _ = a.update(Message::Wall(WallMsg::Minimize(k, true)));
    let laid = a.wall.laid(AREA);
    assert_eq!((laid.tiles.len(), laid.small.len()), (1, 1));
    assert!(laid.small[0].1.y > laid.tiles[0].1.y + laid.tiles[0].1.height, "under the tiles");
    let _ = a.update(Message::Wall(WallMsg::Minimize(k, false)));
    assert_eq!(a.wall.laid(AREA).tiles.len(), 2);
}

#[test]
fn a_click_on_a_head_with_a_modifier_is_a_shortcut() {
    use iced::keyboard::Modifiers;
    let (mut a, _) = walled();
    with_editors(&mut a);
    let k = a.wall.tiles[0].key;
    a.wall.tiles[0].factor = 2.0;
    let _ = a.update(Message::Wall(WallMsg::Head(k)));
    assert_eq!(a.wall.tiles[0].factor, 2.0, "a plain click does nothing");
    a.rolls_ui.keys.mods = Modifiers::COMMAND;
    let _ = a.update(Message::Wall(WallMsg::Head(k)));
    assert_eq!(a.wall.tiles[0].factor, 1.0);
    a.rolls_ui.keys.mods = Modifiers::ALT;
    let _ = a.update(Message::Wall(WallMsg::Head(k)));
    assert!(a.wall.tiles[0].minimized);
}

#[test]
fn the_wall_closes_when_another_screen_shows() {
    let (mut a, _) = walled();
    a.room.open = true;
    a.wall_tick();
    assert!(!a.wall.open);
}
