use super::*;

#[test]
fn the_parts_never_overlap_and_stay_inside() {
    for w in [150.0, 200.0, 240.0, 300.0, WIDE - 1.0, WIDE, 700.0, 1200.0] {
        let b = boxes(w, (57, 69), None);
        let h = b.size.height;
        let keys = Rectangle::new(b.keys_at, Size::new(b.keys.width(), b.keys.height()));
        for r in [b.staff, b.tab, b.switch, keys] {
            assert!(r.x >= 0.0 && r.x + r.width <= w + 0.01 && r.y >= 0.0 && r.y + r.height <= h + 0.01, "{w}: {r:?}");
        }
        let apart = |a: &Rectangle, c: &Rectangle| a.intersection(c).is_none_or(|i| i.width < 0.5 || i.height < 0.5);
        assert!(apart(&b.staff, &b.tab) && apart(&b.tab, &b.switch) && apart(&b.staff, &b.switch), "{w}");
        assert!(keys.y >= b.staff.y + b.staff.height && keys.y >= b.tab.y + b.tab.height && keys.y >= b.switch.y + b.switch.height, "{w}");
    }
}

#[test]
fn one_part_alone_is_at_the_top_and_the_drawing_as_tall_whichever_it_is() {
    for w in [150.0, 207.0, 300.0] {
        let all = [Part::Keyboard, Part::Staff, Part::Tab].map(|p| boxes(w, (57, 69), Some(p)));
        assert!(all.iter().all(|b| b.size == all[0].size) && all[0].size.height < boxes(w, (57, 69), None).size.height, "{w}");
        assert_eq!(all.map(|b| [b.staff, b.tab, b.switch].map(|r| r.height > 0.0)), [[false; 3], [true, false, false], [false, true, true]]);
        assert!(all.iter().all(|b| b.keys_at.y == 0.0 && b.keys.height() <= b.size.height));
    }
}

#[test]
fn the_switch_is_stacked_right_of_the_tab() {
    for w in [180.0, 300.0, 700.0] {
        let b = boxes(w, (57, 69), None);
        let rows = switch_rows(b.switch);
        assert_eq!(rows.len(), 4);
        for pair in rows.windows(2) {
            assert_eq!(pair[0].1.x, pair[1].1.x, "{w}: one column");
            assert!(pair[1].1.y >= pair[0].1.y + pair[0].1.height - 0.01, "{w}: top to bottom");
        }
        assert!(b.switch.x >= b.tab.x + b.tab.width, "{w}: right of the tab");
        assert!(b.switch.y < b.tab.y + b.tab.height && b.switch.y + b.switch.height > b.tab.y, "{w}: beside it");
    }
}

#[test]
fn white_keys_have_a_real_pianos_proportions() {
    for w in [120.0, 180.0, 260.0, 400.0, 640.0] {
        let k = keys_for(w, 60, 72, KEY_WHITE);
        let ratio = k.height() / k.white;
        assert!((ratio - KEY_RATIO).abs() <= 0.5 / k.white + 0.01, "{w}: {ratio}");
        assert!(k.width() <= w + 0.01 && k.width() > w - k.whites() as f32, "{w}: fills the width (whole pixels a key)");
    }
}

#[test]
fn black_keys_sit_where_a_real_keyboard_has_them() {
    let k = Keys { from: 60, to: 83, white: 20.0, tall: None };
    let rects = k.rects(Point::ORIGIN);
    let get = |p: u8| rects.iter().find(|(q, _)| *q == p).map(|(_, r)| *r).unwrap();
    let white = get(60);
    let black = get(61);
    assert!((black.width / white.width - BLACK_W).abs() < 0.05, "width {}", black.width);
    assert!((black.height / white.height - BLACK_L).abs() < 0.02, "length {}", black.height);
    // Centres in white key widths from c: c♯ 0.9, d♯ 2.1, f♯ 3.857, g♯ 5, a♯ 6.143 (not
    // centred between their white keys, except g♯).
    let centre = |p: u8| (get(p).x + get(p).width / 2.0) / 20.0;
    for (p, want) in [(61, 0.9), (63, 2.1), (66, 3.857), (68, 5.0), (70, 6.143), (73, 7.9), (82, 13.143)] {
        assert!((centre(p) - want).abs() < 0.03, "{p}: {} not {want}", centre(p));
    }
    assert!(centre(61) < 1.0 && centre(63) > 2.0 && centre(66) < 4.0 && centre(70) > 6.0, "off centre as a real one");
}

#[test]
fn the_notes_always_show_and_the_octaves_follow_the_width() {
    // A wide box shows more octaves than a narrow one, at about the key width asked for.
    let narrow = keys_for(130.0, 60, 67, KEY_WHITE);
    let wide = keys_for(400.0, 60, 67, KEY_WHITE);
    assert!(wide.whites() > narrow.whites() + 14, "{narrow:?} {wide:?}");
    assert!(narrow.whites() >= 8, "an octave at least");
    // Every needed note is on it, however narrow (the keys narrow instead).
    for (w, lo, hi) in [(60.0, 48, 74), (100.0, 40, 79), (300.0, 61, 61), (200.0, 21, 30), (200.0, 100, 108)] {
        let k = keys_for(w, lo, hi, KEY_WHITE);
        assert!(k.from <= lo && k.to >= hi, "{w} {lo} {hi}: {k:?}");
        assert!(k.width() <= w + 0.01, "{w}: {k:?}");
        assert!(!is_black(k.from) && !is_black(k.to));
    }
    // The notes in the middle: as many keys below as above, within one.
    let k = keys_for(400.0, 60, 72, KEY_WHITE);
    let below = white_index(60) - white_index(k.from);
    let above = white_index(k.to) - white_index(72);
    assert!((below - above).abs() <= 1, "{k:?}");
}
