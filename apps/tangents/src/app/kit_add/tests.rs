use super::*;
use crate::app::kits::tests::app_with_kit;
use crate::kits::MAX_VARIATIONS;

fn send(a: &mut Tangents, m: SoundMsg) {
    let _ = a.update(msg(m));
}

fn sound(a: &Tangents, row: usize, var: usize) -> SoundAt {
    SoundAt { track: a.studio.drums, row, var }
}

fn stored(a: &Tangents, id: &str) -> Kit {
    a.kits.store.as_ref().unwrap().load(id).unwrap()
}

#[test]
fn a_bundled_sound_goes_after_those_on_the_same_drum_of_the_kit_chosen() {
    let (mut a, _dir, kit) = app_with_kit();
    let long = sound(&a, 0, 3);
    send(&mut a, SoundMsg::Menu(long, Point::ORIGIN));
    assert!(matches!(a.ctx.menu.as_ref().map(|m| &m.kind), Some(MenuKind::DrumSound { sound, name: None }) if *sound == long));
    send(&mut a, SoundMsg::Add(long, kit.id.clone()));
    assert!(a.ctx.menu.is_none());
    let now = stored(&a, &kit.id);
    assert_eq!(now.variation_names(0), ["k1", "k2", "k3", "tg-808 kick long"], "the others keep their numbers");
    assert_eq!(now.on_row(1), kit.on_row(1));
    assert_eq!(a.kits.find(&kit.id), Some(&now), "listed as stored");
    let copy = a.kits.store.as_ref().unwrap().sample_path(&kit.id, "tg-808 kick long.wav").unwrap();
    assert_eq!(std::fs::read(copy).unwrap(), variation_file(0, 0, 3).unwrap());
    assert!(!a.on_custom(a.studio.drums), "the track stays on its kit");
    // The same sound again is refused, and said.
    send(&mut a, SoundMsg::Add(long, kit.id.clone()));
    assert_eq!(stored(&a, &kit.id), now);
    assert!(a.status.as_ref().is_some_and(|s| s.0.contains("already")), "{:?}", a.status);
    // A drum the kit has no instrument for gets one.
    let store = a.kits.store.clone().unwrap();
    let mut few = Kit::new(Store::new_id(), store.free_number(), "few");
    few.instruments.retain(|i| i.row == 5);
    store.save(&few, &[Vec::new()]).unwrap();
    send(&mut a, SoundMsg::Add(long, few.id.clone()));
    assert_eq!((stored(&a, &few.id).variations(0), stored(&a, &few.id).variations(5)), (1, 0));
}

#[test]
fn a_full_drum_takes_no_more() {
    let (mut a, _dir, kit) = app_with_kit();
    let store = a.kits.store.clone().unwrap();
    let mut full = kit.clone();
    full.instruments[0].samples = (0..MAX_VARIATIONS).map(|i| format!("{i}.wav")).collect();
    let sources = [
        vec![Source::Bytes(Arc::new(crate::kits::tests::tone_wav(60.0, 100))); MAX_VARIATIONS],
        vec![Source::File(store.sample_path(&kit.id, "snare.wav").unwrap())],
    ];
    store.save(&full, &sources).unwrap();
    let at = sound(&a, 0, 0);
    send(&mut a, SoundMsg::Add(at, kit.id.clone()));
    assert_eq!(stored(&a, &kit.id), full);
    assert!(a.status.as_ref().is_some_and(|s| s.0.contains("at most")), "{:?}", a.status);
}

#[test]
fn a_custom_kits_sound_makes_a_new_kit_under_the_name_typed() {
    let (mut a, _dir, kit) = app_with_kit();
    let _ = a.update(Message::Kits(KitMsg::Use(kit.id.clone())));
    let second = sound(&a, 0, 1);
    send(&mut a, SoundMsg::Menu(second, Point::ORIGIN));
    send(&mut a, SoundMsg::New);
    send(&mut a, SoundMsg::Name("mine".into()));
    send(&mut a, SoundMsg::Create);
    let new = a.kits.list.iter().find(|k| k.name == "mine").expect("made").clone();
    assert_eq!(new.variation_names(0), ["k2"]);
    assert!((1..ROWS.len()).all(|r| new.variations(r) == 0));
    assert_ne!(new.number, kit.number);
    assert_eq!(a.kit_ref(a.studio.drums).map(|r| r.id), Some(kit.id.clone()), "the track stays on its kit");
    assert_eq!(stored(&a, &kit.id), kit, "and that is as it was");
}

#[test]
fn a_right_click_in_either_switch_opens_the_menu_and_a_bundled_ones_leads_to_its_own() {
    let mut app = Tangents::boot(None);
    let _ = app.update(Message::Mix(crate::app::mixer::MixMsg::Tab(crate::model::mix::Channel::Drums)));
    app.view.pad = 0;
    let Ok(mut l) = crate::look::Look::new(app) else {
        eprintln!("no GPU: skipped");
        return;
    };
    // Tall enough that the sound's panel shows unscrolled.
    l.step("size=1440x1500").unwrap();
    // The kick's own sounds are "1", "2", "3", "long", "long 2": "long 2" is only there.
    let p = crate::app::kits::tests::chip_at(&mut l, "long 2");
    l.step(&format!("rclick={},{}", p.x, p.y)).unwrap();
    assert!(
        matches!(l.app.ctx.menu.as_ref().map(|m| &m.kind), Some(MenuKind::DrumSound { sound: SoundAt { row: 0, var: 4, .. }, .. })),
        "{:?}",
        l.app.ctx.menu
    );
    let more = crate::app::kits::tests::chip_at(&mut l, "movement and modulation…");
    l.step(&format!("click={},{}", more.x, more.y)).unwrap();
    assert!(l.app.ctx.menu.is_none() && l.app.movement.menu.is_some(), "the choice's own menu");
    // A custom kit's.
    let dir = crate::tempdir::TempDir::new("tangents-kit-add");
    let kit = crate::kits::tests::sample_kit(&Store::new(&dir));
    l.app.movement.menu = None;
    l.app.kits = crate::app::kits::KitsState::new(Some(&dir));
    l.app.kits.sync = true;
    let _ = l.app.update(Message::Kits(KitMsg::Use(kit.id)));
    l.settle(&[]);
    let p = crate::app::kits::tests::chip_at(&mut l, "k3");
    l.step(&format!("rclick={},{}", p.x, p.y)).unwrap();
    assert!(
        matches!(l.app.ctx.menu.as_ref().map(|m| &m.kind), Some(MenuKind::DrumSound { sound: SoundAt { row: 0, var: 2, .. }, .. })),
        "{:?}",
        l.app.ctx.menu
    );
}
