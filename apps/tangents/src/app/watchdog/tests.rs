use super::*;

#[test]
fn the_next_longer_buffer_stays_inside_what_the_device_takes() {
    assert_eq!(longer_buffer(256, None), Some(512));
    // Between standard sizes: the next one up, not the next but one.
    assert_eq!(longer_buffer(480, None), Some(512));
    assert_eq!(longer_buffer(256, Some((64, 256))), None, "already the device's longest");
    assert_eq!(longer_buffer(128, Some((64, 1024))), Some(256));
    assert_eq!(longer_buffer(8192, None), None);
}

#[test]
fn the_dog_comes_when_the_load_is_heavy_and_leaves_a_while_after() {
    let mut a = crate::app::roll::tests_support::app();
    let start = Instant::now();
    a.watchdog_tick(start);
    assert_eq!(a.watchdog_dog(), None, "calm: no dog");
    // Heavy callbacks: the dog is there, not yet dropping.
    let table = Arc::clone(&a.guard.table);
    table.observe(0.6 * 256.0 / 48_000.0, 256, 48_000.0);
    a.watchdog_tick(start + REFRESH);
    assert_eq!(a.watchdog_dog().map(|d| d.dropping), Some(false));
    // Overloaded: dropping. The drum tracks are protected by then.
    table.observe(2.0 * 256.0 / 48_000.0, 256, 48_000.0);
    a.watchdog_tick(start + REFRESH * 2);
    assert_eq!(a.watchdog_dog().map(|d| d.dropping), Some(true));
    let drums = a.studio.drum_tracks();
    assert!(!drums.is_empty() && drums.iter().all(|d| table.protected(d.track)));
    assert!(!table.protected(a.studio.synth));
    // It eases off: the dog stays for a while, then goes.
    for _ in 0..40_000 {
        table.observe(0.1 * 256.0 / 48_000.0, 256, 48_000.0);
    }
    let eased = start + REFRESH * 3;
    a.watchdog_tick(eased);
    assert!(a.watchdog_dog().is_some(), "still there right after");
    a.watchdog_tick(eased + LINGER + REFRESH);
    a.watchdog_tick(eased + LINGER + REFRESH * 3);
    assert_eq!(a.watchdog_dog(), None);
    // Its popover open keeps it there to read.
    let _ = a.update(Message::Toggle(Popup::Watchdog));
    assert!(a.watchdog_dog().is_some());
}

#[test]
fn dropped_notes_pulse_the_dog_and_it_settles() {
    let mut a = crate::app::roll::tests_support::app();
    let start = Instant::now();
    let tick = |a: &mut Tangents, t: Instant| {
        a.last_tick = Some(t);
        a.watchdog_tick(t);
    };
    tick(&mut a, start);
    assert!(!a.watchdog_pulsing());
    let table = Arc::clone(&a.guard.table);
    // Heavy alone does not pulse.
    table.observe(0.6 * 256.0 / 48_000.0, 256, 48_000.0);
    tick(&mut a, start + REFRESH);
    assert!(!a.watchdog_pulsing() && a.watchdog_dog().is_some_and(|d| d.pulse == 0.0));
    table.shed(a.studio.synth, 3);
    let hit = start + REFRESH * 2;
    tick(&mut a, hit);
    assert!(a.watchdog_pulsing() && a.frame_reasons().contains(&"watchdog pulse"));
    assert_eq!(a.watchdog_dog().map(|d| d.pulse), Some(0.0), "from nothing");
    tick(&mut a, hit + PULSE / 2);
    assert!(a.watchdog_dog().is_some_and(|d| d.pulse > 0.99), "red half a beat on");
    tick(&mut a, hit + PULSE_FOR - Duration::from_millis(10));
    assert!(a.watchdog_dog().is_some_and(|d| d.pulse < 0.05), "dying away");
    tick(&mut a, hit + PULSE_FOR);
    assert!(!a.watchdog_pulsing() && a.watchdog_dog().is_some_and(|d| d.pulse == 0.0), "settled, the dog still there");
}
