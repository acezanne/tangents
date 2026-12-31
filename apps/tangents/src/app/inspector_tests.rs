//! The inspector's chrome through the window's real widgets (the offscreen `look` harness): the
//! window's right margin folds the panel (and, folded, shows it again) and leaves the inspector's
//! scrollbar alone; the head has no fold chevron and no level/pan line, its action strip starts
//! with the colour; the head sits at the same place for every kind of channel.

use super::mixer::MixMsg;
use super::{Message, Tangents};
use crate::look::Look;
use crate::model::mix::Channel;
use iced::advanced::widget::{Id, Operation};
use iced::{Event, Point, Rectangle, Vector, mouse};

const RELEASE: Event = Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left));

fn window(size: &str) -> Option<Look> {
    let mut look = Look::new(Tangents::boot(None)).ok()?;
    look.step(&format!("size={size}")).ok()?;
    let _ = look.app.update(Message::Mix(MixMsg::Tab(Channel::Inst(0))));
    look.settle(&[]);
    Some(look)
}

fn tab(look: &mut Look, ch: Channel) {
    let _ = look.app.update(Message::Mix(MixMsg::Tab(ch)));
    look.settle(&[]);
}

/// The texts with where they are, and the inspector's scrollable (bounds, offset).
#[derive(Default)]
struct Where {
    texts: Vec<(String, Rectangle)>,
    list: Option<(Rectangle, Vector)>,
    /// The pads alone in their rows (see `pads::alone`).
    alone: Vec<Rectangle>,
    /// The track head's switch, its segments, its open panel's well (see `head_switch`).
    switch: Vec<Rectangle>,
    segments: Vec<Rectangle>,
    wells: Vec<Rectangle>,
    /// The pads' footers (see `pads::footed`).
    feet: Vec<Rectangle>,
    /// The mixer's tabs' targets (a dot each, see `panel::tabs`), left to right.
    tabs: Vec<Rectangle>,
}

impl Operation for Where {
    fn traverse(&mut self, operate: &mut dyn FnMut(&mut dyn Operation)) {
        operate(self);
    }
    fn text(&mut self, _id: Option<&Id>, bounds: Rectangle, text: &str) {
        self.texts.push((text.to_string(), bounds));
    }
    fn container(&mut self, id: Option<&Id>, bounds: Rectangle) {
        if id == Some(&Id::new(crate::ui::pads::ALONE_ID)) {
            self.alone.push(bounds);
        }
        if id == Some(&Id::new(crate::ui::pads::FOOT_ID)) {
            self.feet.push(bounds);
        }
        if id == Some(&Id::new(super::panel::MIX_TAB_ID)) {
            self.tabs.push(bounds);
        }
        use super::head_switch::{SEGMENT_ID, SWITCH_ID, WELL_ID};
        for (want, into) in [(SWITCH_ID, &mut self.switch), (SEGMENT_ID, &mut self.segments), (WELL_ID, &mut self.wells)] {
            if id == Some(&Id::new(want)) {
                into.push(bounds);
            }
        }
    }
    fn scrollable(
        &mut self,
        id: Option<&Id>,
        bounds: Rectangle,
        _content: Rectangle,
        t: Vector,
        _: &mut dyn iced::advanced::widget::operation::Scrollable,
    ) {
        if id == Some(&Id::new(super::autoauto::INSPECTOR_SCROLL)) {
            self.list = Some((bounds, t));
        }
    }
}

/// What the window shows, the texts only the panel's.
fn where_(look: &mut Look) -> Where {
    let mut w = Where::default();
    look.operate(&mut w);
    let left = look.app.view.window_w - crate::ui::theme::OUTER - look.app.view.pane_w;
    w.texts.retain(|(_, r)| r.x >= left);
    w
}

fn toggles(look: &mut Look, at: Point) -> bool {
    let m = look.press_messages(at);
    look.settle(&[RELEASE]);
    m.iter().any(|m| matches!(m, Message::ToggleSynthPane))
}

#[test]
fn the_margin_right_of_the_panel_folds_it_and_shows_it_again_and_spares_the_scrollbar() {
    for (size, w, h) in [("1440x900", 1440.0, 900.0), ("960x640", 960.0, 640.0)] {
        let Some(mut look) = window(size) else {
            eprintln!("no GPU: skipped");
            return;
        };
        assert!(look.app.view.synth_open);
        // Across the whole margin, the window's last pixel column included, top to bottom.
        for x in [w - crate::ui::theme::OUTER + 1.0, w - 9.0, w - 0.5] {
            for y in [120.0, h / 2.0, h - 40.0] {
                assert!(toggles(&mut look, Point::new(x, y)), "{size}: a press at {x},{y} folds the panel");
            }
        }
        // The pointer shows it is a button there.
        look.step(&format!("move={},{}", w - 9.0, h / 2.0)).unwrap();
        assert_eq!(look.interaction(), Some(mouse::Interaction::Pointer), "{size}");
        // The inspector's scrollbar is the panel's, not the margin's: a drag on its rail scrolls.
        let (list, t0) = where_(&mut look).list.expect("the inspector's list");
        // (On the thumb, at the list's middle: a press on the rail off the thumb grabs it by its
        // middle, and a big thumb (a short list) then only moves once past the list's top.)
        let rail = Point::new(list.x + list.width - 2.0, list.y + list.height / 2.0);
        assert!(rail.x < w - crate::ui::theme::OUTER, "{size}: the rail inside the panel");
        assert!(!toggles(&mut look, rail), "{size}: a press on the rail does not fold");
        look.step(&format!("drag={},{},{},{}", rail.x, rail.y, rail.x, rail.y + 120.0)).unwrap();
        let (_, t1) = where_(&mut look).list.expect("the inspector's list");
        assert!(t1.y > t0.y + 10.0, "{size}: the rail's drag scrolled the inspector ({t0:?} → {t1:?})");
        // Folded: the margin, now beside the panel's folded edge, shows it again; so does the edge.
        let _ = look.app.update(Message::ToggleSynthPane);
        look.settle(&[]);
        assert!(!look.app.view.synth_open);
        for x in [w - 0.5, w - 9.0, w - crate::ui::theme::OUTER - crate::ui::theme::PANE_HANDLE_W / 2.0] {
            assert!(toggles(&mut look, Point::new(x, h / 2.0)), "{size}: folded, a press at {x} shows the panel");
        }
        look.step(&format!("click={},{}", w - 9.0, h / 2.0)).unwrap();
        assert!(look.app.view.synth_open, "{size}: a click shows it again");
    }
}

#[test]
fn the_inspectors_scrollbar_runs_at_the_panels_edge_clear_of_the_controls() {
    use crate::ui::theme::{OUTER, SCROLL_MARGIN, SCROLL_RAIL, SCROLL_THUMB};
    for (size, w) in [("1440x900", 1440.0), ("960x640", 960.0)] {
        let Some(mut look) = window(size) else {
            eprintln!("no GPU: skipped");
            return;
        };
        let (list, _) = where_(&mut look).list.expect("the inspector's list");
        // The panel's right edge, inside its 1-point border.
        let inside = w - OUTER - 1.0;
        let right = list.x + list.width;
        // The thick thumb: centred in the rail's room at the scrollable's right edge.
        let room = SCROLL_RAIL + 2.0 * SCROLL_MARGIN;
        let (thumb_l, thumb_r) = (right - room / 2.0 - SCROLL_THUMB / 2.0, right - room / 2.0 + SCROLL_THUMB / 2.0);
        let inset = inside - thumb_r;
        assert!((3.0..=4.0).contains(&inset), "{size}: the thumb {inset} inside the border");
        assert!((inset - super::panel::RAIL_INSET).abs() < 0.01, "{size}");
        // The content keeps its right edge (the panel's own padding and the inspector's margin,
        // as before: 23 points) and the thumb is clear of it.
        let content_r = right - super::panel::INSPECTOR_RIGHT;
        assert!((inside - content_r - 23.0).abs() < 0.01, "{size}: the content's right edge {content_r}");
        assert!(thumb_l - content_r >= 10.0, "{size}: the thumb {thumb_l} clear of the controls {content_r}");
        // And nothing of the panel's words runs under it.
        let w_ = where_(&mut look);
        let under = w_.texts.iter().filter(|(_, r)| r.y >= list.y && r.y + r.height <= list.y + list.height).find(|(_, r)| r.x + r.width > thumb_l);
        assert!(under.is_none(), "{size}: {under:?} under the scrollbar");
    }
}

#[test]
fn a_wheel_in_the_margin_right_of_the_panel_scrolls_the_inspector_and_a_click_there_still_folds() {
    let (w, h) = (1440.0, 900.0);
    let Some(mut look) = window("1440x900") else {
        eprintln!("no GPU: skipped");
        return;
    };
    let x = w - crate::ui::theme::OUTER / 2.0;
    let (_, t0) = where_(&mut look).list.expect("the inspector's list");
    look.step(&format!("wheel={x},{},-2", h / 2.0)).unwrap();
    let (_, t1) = where_(&mut look).list.expect("the inspector's list");
    // As far as the same turn over the panel goes: 60 points a line.
    assert!((t1.y - t0.y - 120.0).abs() < 0.5, "two lines down from the margin: {t0:?} → {t1:?}");
    assert!(look.app.view.synth_open, "the turn did not fold the panel");
    assert!(look.app.scroll_seen.is_some() && look.app.scroll_from_margin, "the thumb shows its fade");
    look.step(&format!("wheel={x},{},1", h / 2.0)).unwrap();
    let (_, t2) = where_(&mut look).list.expect("the inspector's list");
    assert!((t1.y - t2.y - 60.0).abs() < 0.5, "a line back up: {t1:?} → {t2:?}");
    // The same turn over the panel scrolls as far.
    let (list, _) = where_(&mut look).list.expect("the inspector's list");
    look.step(&format!("wheel={},{},-1", list.x + 40.0, list.y + 40.0)).unwrap();
    let (_, t3) = where_(&mut look).list.expect("the inspector's list");
    assert!((t3.y - t2.y - 60.0).abs() < 0.5, "a line over the panel: {t2:?} → {t3:?}");
    // A click there still folds; folded, a turn there does nothing (and does not show it).
    assert!(toggles(&mut look, Point::new(x, h / 2.0)), "a press in the margin folds the panel");
    let _ = look.app.update(Message::ToggleSynthPane);
    look.settle(&[]);
    assert!(!look.app.view.synth_open);
    let before = look.app.scroll_from_margin;
    let _ = look.app.update(Message::MarginWheel(mouse::ScrollDelta::Lines { x: 0.0, y: -1.0 }));
    look.step(&format!("wheel={x},{},-1", h / 2.0)).unwrap();
    assert!(!look.app.view.synth_open, "folded, the wheel leaves it folded");
    assert_eq!(look.app.scroll_from_margin, before, "folded, the wheel does nothing");
}

#[test]
fn the_head_has_no_chevron_nor_level_line_and_its_strip_starts_with_the_colour() {
    let Some(mut look) = window("1440x900") else {
        eprintln!("no GPU: skipped");
        return;
    };
    let w = where_(&mut look);
    assert!(!w.texts.iter().any(|(t, _)| t.contains(" db") && t.contains("pan ")), "no level and pan line");
    let (name_text, name) = w.texts.iter().find(|(t, _)| *t == look.app.channel_name(Channel::Inst(0))).cloned().expect("the name");
    // The strip: the colour first (flush with the name's left edge), then duplicate. Buttons
    // act when let go: clicked, what they did is read off the app.
    let click = |look: &mut Look, p: Point| {
        look.step(&format!("click={},{}", p.x, p.y)).unwrap();
        std::thread::sleep(std::time::Duration::from_millis(400));
    };
    let mut y = name.y + name.height;
    while y < name.y + 50.0 && look.app.view.popup != Some(crate::state::Popup::Colour) {
        click(&mut look, Point::new(name.x + 6.0, y));
        y += 2.0;
    }
    assert_eq!(look.app.view.popup, Some(crate::state::Popup::Colour), "{name_text}: the colour first, under the name");
    look.app.view.popup = None;
    let y = y + 1.0;
    let n = look.app.studio.instruments().len();
    let mut x = name.x + 6.0 + 9.0;
    while x < name.x + 60.0 && look.app.studio.instruments().len() == n {
        click(&mut look, Point::new(x, y));
        look.app.view.popup = None;
        x += 3.0;
    }
    assert_eq!(look.app.studio.instruments().len(), n + 1, "then duplicate");
    // No fold chevron in the head: nothing across its line folds the panel.
    let pane_x = look.app.view.window_w - crate::ui::theme::OUTER - look.app.view.pane_w;
    let mut x = pane_x + 10.0;
    while x < look.app.view.window_w - crate::ui::theme::OUTER - 2.0 {
        for y in [name.center_y(), y] {
            assert!(!toggles(&mut look, Point::new(x, y)), "no fold in the head at {x},{y}");
        }
        x += 6.0;
    }
}

#[test]
fn the_head_sits_at_the_same_place_for_every_kind_of_channel() {
    for size in ["1440x900", "960x640"] {
        let Some(mut look) = window(size) else {
            eprintln!("no GPU: skipped");
            return;
        };
        look.app.add_audio_track();
        look.app.add_roll_track();
        look.settle(&[]);
        let audio = look.app.studio.audio_channels()[0];
        let roll = look.app.studio.roll_channels()[0];
        let mut seen: Vec<(Channel, f32, f32, f32)> = Vec::new();
        for ch in [Channel::Inst(0), Channel::Drums, audio, roll, Channel::Main, Channel::Aux(0)] {
            tab(&mut look, ch);
            let name = look.app.channel_name(ch);
            let w = where_(&mut look);
            let (list, _) = w.list.expect("the inspector's list");
            // The head's name: the lowest such text above the list (the mixer's labels are higher).
            let (_, at) = w
                .texts
                .iter()
                .filter(|(t, r)| *t == name && r.y + r.height <= list.y)
                .max_by(|a, b| a.1.y.total_cmp(&b.1.y))
                .cloned()
                .unwrap_or_else(|| panic!("{size}: {name}"));
            seen.push((ch, at.x, at.y + at.height, list.y));
        }
        let (_, x0, base0, list0) = seen[0];
        for (ch, x, base, list) in &seen {
            assert!((x - x0).abs() < 0.5 && (base - base0).abs() < 0.5, "{size}: {ch:?}'s name at {x},{base}, the synth's at {x0},{base0}");
            assert!((list - list0).abs() < 0.5, "{size}: {ch:?}'s first row at {list}, the synth's at {list0}");
        }
    }
}

#[test]
fn a_drum_pads_dot_chooses_it_and_its_line_drops_from_the_chosen_dot_only() {
    for (size, h) in [("1440x900", 900.0), ("960x640", 640.0)] {
        let Some(mut look) = window(size) else {
            eprintln!("no GPU: skipped");
            return;
        };
        tab(&mut look, Channel::Drums);
        assert_eq!(look.app.view.pad, 0);
        // The pads' columns share the inspector's width (see `rows::drum_levels`).
        let left = look.app.view.window_w - crate::ui::theme::OUTER - look.app.view.pane_w + crate::ui::theme::PANEL_PAD;
        let inner = look.app.view.pane_w - 40.0;
        let col = |i: usize| left + (i as f32 + 0.5) * inner / crate::model::drums::ROWS.len() as f32;
        let hh = crate::model::drums::ROWS.iter().position(|r| *r == "hh").unwrap();
        let mutes = look.app.studio.row_mutes_of(look.app.studio.drums);
        // The pads in view (a short window scrolls the inspector to them: the wheel on its rail).
        let (list, _) = where_(&mut look).list.expect("the inspector's list");
        if h < 800.0 {
            look.step(&format!("wheel={},{},-2.8", list.x + list.width - 2.0, list.y + 40.0)).unwrap();
        }
        // From the chosen pad's header up (a click on it folds it): the first click that chooses
        // hh is its dot.
        let w = where_(&mut look);
        let scrolled = w.list.expect("the inspector's list").1.y;
        let head = w.texts.iter().find(|(t, _)| t.starts_with("bd · ")).map(|(_, r)| r.y - scrolled).expect("bd's panel");
        let mut y = f32::min(h - 30.0, head - 5.0);
        while y > 200.0 && look.app.view.pad != hh {
            look.step(&format!("click={},{y}", col(hh))).unwrap();
            std::thread::sleep(std::time::Duration::from_millis(400));
            y -= 3.0;
        }
        assert_eq!(look.app.view.pad, hh, "{size}: hh's dot chooses it");
        assert_eq!(look.app.studio.row_mutes_of(look.app.studio.drums), mutes, "{size}: no mute on the way");
        let dot_y = y + 3.0;
        // Its panel follows: its header names it.
        let w = where_(&mut look);
        assert!(w.texts.iter().any(|(t, _)| t.starts_with("hh · ")), "{size}: hh's panel");
        // The line drops under hh's dot, not under its neighbour's.
        look.step("move=5,5").unwrap();
        let (pw, _, px) = look.pixels();
        let k = pw as f32 / look.app.view.window_w;
        let at = |x: f32, y: f32| {
            let i = (((y * k).round() as u32 * pw + (x * k).round() as u32) * 4) as usize;
            [px[i] as i32, px[i + 1] as i32, px[i + 2] as i32]
        };
        let lit = |x: f32| {
            (0..7).map(|k| dot_y + 9.0 + k as f32).any(|y| {
                let (a, b) = (at(x, y), at(x + 4.0, y));
                (a[0] - b[0]).abs() + (a[1] - b[1]).abs() + (a[2] - b[2]).abs() > 60
            })
        };
        assert!(lit(col(hh).floor()) || lit(col(hh).floor() + 1.0) || lit(col(hh).floor() - 1.0), "{size}: a line under hh's dot");
        assert!(!lit(col(hh - 1).floor()) && !lit(col(hh - 1).floor() + 1.0), "{size}: none under its neighbour's");
    }
}

#[test]
fn a_long_list_folds_to_one_row_keeping_the_chosen_one_and_a_short_one_never_folds() {
    use super::panel::{Fold, variation_fold};
    let labels: Vec<String> = (1..=24).map(|i| format!("v{i:02}")).collect();
    let refs: Vec<&str> = labels.iter().map(String::as_str).collect();
    let room = 320.0 - 40.0 - 20.0;
    let Fold::Shut(shown) = variation_fold(&refs, 0, room, false) else { panic!("folded") };
    assert!(shown.len() > 3 && shown.len() < 24 && shown == (0..shown.len()).collect::<Vec<_>>(), "{shown:?}");
    assert!(crate::ui::controls::group_width(&shown.iter().map(|&v| refs[v]).collect::<Vec<_>>(), 9.0) <= room, "one row");
    // The chosen one past the fold takes the last place.
    let Fold::Shut(far) = variation_fold(&refs, 20, room, false) else { panic!() };
    assert_eq!(far.last(), Some(&20));
    assert_eq!(far.len(), shown.len());
    assert_eq!(&far[..far.len() - 1], &shown[..shown.len() - 1]);
    // Unfolded: all of them, in rows that each fit.
    let Fold::Open(rows) = variation_fold(&refs, 20, room, true) else { panic!() };
    assert_eq!(rows.iter().sum::<usize>(), 24);
    assert!(rows.len() > 1);
    // A list that fits is one row, unfolded or not, with no chevron.
    assert_eq!(variation_fold(&refs[..3], 2, room, false), Fold::All(vec![3]));
    assert_eq!(variation_fold(&refs[..3], 2, room, true), Fold::All(vec![3]));
}

/// A window on a custom kit whose kick has 24 variations ("v01"...), the drums inspected.
fn window_with_variations(size: &str) -> Option<(Look, crate::tempdir::TempDir)> {
    use crate::kits::{Kit, Source, Store};
    let dir = crate::tempdir::TempDir::new("tangents-inspector-variations");
    let store = Store::new(&dir);
    let mut kit = Kit::new(Store::new_id(), store.free_number(), "many");
    kit.instruments[0].samples = (1..=24).map(|i| format!("v{i:02}.wav")).collect();
    let tone = std::sync::Arc::new(crate::kits::tests::tone_wav(80.0, 1200));
    store.save(&kit, &[(0..24).map(|_| Source::Bytes(tone.clone())).collect()]).ok()?;
    let mut a = Tangents::boot(None);
    a.kits = super::kits::KitsState::new(Some(&dir));
    a.kits.sync = true;
    let _ = a.update(Message::Kits(super::kits::KitMsg::Use(kit.id.clone())));
    a.use_kits(true);
    let mut look = Look::new(a).ok()?;
    look.step(&format!("size={size}")).ok()?;
    tab(&mut look, Channel::Drums);
    look.app.view.pad = 0;
    look.settle(&[]);
    Some((look, dir))
}

/// The variations' labels shown, where.
fn shown(look: &mut Look) -> Vec<(String, Rectangle)> {
    where_(look).texts.into_iter().filter(|(t, _)| t.len() == 3 && t.starts_with('v') && t[1..].parse::<u32>().is_ok()).collect()
}

#[test]
fn the_variations_row_is_one_row_high_its_chevron_unfolds_it_and_the_chosen_one_shows() {
    for size in ["1440x900", "960x640"] {
        let Some((mut look, _dir)) = window_with_variations(size) else {
            eprintln!("no GPU: skipped");
            return;
        };
        assert_eq!(look.app.variation_labels(look.app.studio.drums, 0).len(), 24, "{size}");
        let folded = shown(&mut look);
        assert!(folded.len() > 3 && folded.len() < 24, "{size}: {folded:?}");
        let y0 = folded[0].1.y;
        assert!(folded.iter().all(|(_, r)| (r.y - y0).abs() < 0.5), "{size}: one row high");
        // It ends before the chevron, inside the sound's panel (its option's padding and frame after the words).
        let content = look.app.view.window_w - crate::ui::theme::OUTER - crate::ui::theme::PANEL_PAD - crate::ui::theme::WELL_PAD;
        let ends = |s: &[(String, Rectangle)]| s.iter().map(|(_, r)| r.x + r.width + 9.0 + 1.0).fold(0.0, f32::max);
        assert!(ends(&folded) <= content - 20.0, "{size}: {} past {}", ends(&folded), content - 20.0);
        // The chosen one past the fold is shown.
        let _ = look.app.update(super::drum_variations::choose(0, 20));
        look.settle(&[]);
        assert!(shown(&mut look).iter().any(|(t, _)| t == "v21"), "{size}: the chosen one in the row");
        // The chevron at the row's end unfolds it all; again folds it.
        let key = format!("{}.variations", look.app.chan_key(Channel::Drums));
        let _ = look.app.update(Message::Mix(MixMsg::ToggleList(key.clone())));
        look.settle(&[]);
        let open = shown(&mut look);
        assert_eq!(open.len(), 24, "{size}: all of them");
        assert!(open.iter().any(|(_, r)| r.y > y0 + 10.0), "{size}: wrapping");
        let _ = look.app.update(Message::Mix(MixMsg::ToggleList(key)));
        look.settle(&[]);
        assert!(shown(&mut look).len() < 24, "{size}: folded again");
        // The chevron is where the row ends: a click there unfolds (the row scrolled into view).
        let (list, _) = where_(&mut look).list.expect("the inspector's list");
        let (_, last) = shown(&mut look).into_iter().max_by(|a, b| a.1.x.total_cmp(&b.1.x)).unwrap();
        // (Laid out unscrolled: on screen, less the list's offset.)
        let on_screen = |look: &mut Look| last.center_y() - where_(look).list.expect("the inspector's list").1.y;
        let mut turns = 0;
        while on_screen(&mut look) > list.y + list.height - 12.0 && turns < 40 {
            look.step(&format!("wheel={},{},-1", list.x + list.width - 2.0, list.y + 40.0)).unwrap();
            turns += 1;
        }
        // A scrollable just scrolled lets its content's presses be for a moment.
        look.step("wait=400").unwrap();
        let y = on_screen(&mut look);
        assert!(y > list.y && y < list.y + list.height, "{size}: in view at {y}");
        // (The sound's panel padded inside the inspector: its row that much narrower.)
        let x_end = look.app.view.window_w - crate::ui::theme::OUTER - look.app.view.pane_w + crate::ui::theme::PANEL_PAD + look.app.view.pane_w
            - 40.0
            - 10.0
            - crate::ui::theme::WELL_PAD;
        assert!(x_end > last.x + last.width, "{size}: the chevron after the options");
        look.step(&format!("click={x_end},{y}")).unwrap();
        assert_eq!(shown(&mut look).len(), 24, "{size}: the chevron's click unfolds");
    }
}

/// A flanked row's (slider · pad · pad · slider) pads, named `a` and `b`, measured: their
/// sides across and down, the row's content edges, and the pads' values lines' middles.
fn flanked_row(look: &mut Look, a: &str, b: &str) -> Option<(f32, f32, f32, f32)> {
    let w = where_(look);
    let find = |name: &str| w.texts.iter().find(|(t, _)| t == name).map(|(_, r)| *r);
    let (ra, rb) = (find(a)?, find(b)?);
    // The values line under pad `a`: the lowest texts starting at its left edge, under it.
    let under = w.texts.iter().filter(|(_, r)| (r.x - ra.x).abs() < 0.5 && r.y > ra.y + 20.0).map(|(_, r)| r.y).fold(f32::MAX, f32::min);
    let across = rb.x - ra.x - crate::ui::pads::PAD_GAP;
    // Each line is `CAPTION_H` tall, the pad `CELL_GAP` under the name's and over the values'.
    let down = under - ra.y - crate::ui::pads::CAPTION_H - 2.0 * crate::ui::pads::CELL_GAP;
    Some((across, down, ra.x, rb.x + across))
}

#[test]
fn every_slider_pad_pad_slider_row_has_square_pads_spanning_the_inspector() {
    for (size, panel_w) in [("1440x900", 1440.0), ("960x640", 960.0)] {
        for (step, a, b) in [
            ("noise", "colour · focus", "grain · drop"),
            ("chop", "pitch · move", "repeat · shape"),
            ("stack", "volume", "tone"),
            ("basics", "compress", "modulate"),
        ] {
            let Some(mut look) = window(size) else {
                eprintln!("no GPU: skipped");
                return;
            };
            assert!(super::look_step(&mut look.app, step), "{step}");
            look.settle(&[]);
            let Some((across, down, left, right)) = flanked_row(&mut look, a, b) else {
                let texts: Vec<String> = where_(&mut look).texts.into_iter().map(|(t, _)| t).collect();
                panic!("{size} {step}: its pads, among {texts:?}");
            };
            let side = look.app.pad_side(true);
            assert!((across - side).abs() <= 0.5 && (down - side).abs() <= 0.5, "{size} {step}: {across} × {down}, not {side} square");
            // Slider column, gap, pads, gap, slider column: the row spans the content.
            let inner = crate::ui::pads::inner(look.app.view.pane_w);
            let content = panel_w - crate::ui::theme::OUTER - look.app.view.pane_w + crate::ui::theme::PANEL_PAD;
            let column = crate::ui::pads::side_column(inner, side);
            assert!((left - (content + column + crate::ui::pads::PAD_GAP)).abs() <= 1.0, "{size} {step}: the first pad at {left}");
            assert!((right + crate::ui::pads::PAD_GAP + column - (content + inner)).abs() <= 1.0, "{size} {step}: the last pad ends at {right}");
            if step == "basics" {
                // The graph over them as tall as a pad: its name's line, the graph, its values'
                // line, the rows' gap, then the pads' names.
                let w = where_(&mut look);
                let at = |name: &str| w.texts.iter().find(|(t, _)| t == name).map(|(_, r)| *r).expect(name);
                let (eq, comp) = (at("eq"), at(a));
                // (The sliders' labels reach a little under the values' line: the row that much taller.)
                let labels = (crate::ui::fader::LABEL_H / 2.0 + 1.0 - crate::ui::pads::CAPTION_H / 2.0).max(0.0);
                let lines = 2.0 * crate::ui::pads::CAPTION_H + 2.0 * crate::ui::pads::CELL_GAP + 8.0 + labels;
                assert!((comp.y - eq.y - lines - side).abs() <= 0.5, "{size}: the graph {} tall, not {side}", comp.y - eq.y - lines);
                assert!((eq.x - left).abs() <= 0.5, "{size}: the graph starts where the pads do");
                // Under each pad its own options, in its column: the makeup's under compress, the
                // modulation's kinds under modulate, every word inside the pad's width.
                let feet = &w.feet;
                assert_eq!(feet.len(), 2, "{size}: a footer under each pad");
                let pad_b = left + side + crate::ui::pads::PAD_GAP;
                for (foot, x, words) in [(feet[0], left, &["auto makeup", "+0.0 db"][..]), (feet[1], pad_b, &["phaser", "flanger", "chorus"][..])] {
                    assert!((foot.x - x).abs() <= 1.0 && (foot.width - side).abs() <= 1.0, "{size}: the footer {foot:?}, its pad at {x}, {side} wide");
                    let values = comp.y + crate::ui::pads::CAPTION_H + side;
                    assert!(foot.y > values, "{size}: the footer under the values line");
                    for word in words {
                        let r = at(word);
                        assert!(r.x >= foot.x - 0.5 && r.x + r.width <= foot.x + side + 0.5, "{size}: {word} {r:?} inside its pad's column {foot:?}");
                        assert!(r.y >= foot.y - 0.5, "{size}: {word} in the footer");
                    }
                }
                assert!((feet[0].y - feet[1].y).abs() <= 0.5, "{size}: both footers start on one line");
            }
        }
    }
}

#[test]
fn a_pad_alone_in_its_row_spans_the_inspectors_content_one_pad_side_tall() {
    // (The variance pad, in the head's padded well: that well's inner width.)
    for (size, panel_w) in [("1440x900", 1440.0), ("960x640", 960.0)] {
        for step in ["brick", "space", "dub", "variance"] {
            let Some(mut look) = window(size) else {
                eprintln!("no GPU: skipped");
                return;
            };
            if step == "variance" {
                tab(&mut look, Channel::Drums);
                look.app.view.head_open = Some(crate::state::HeadPanel::Variance);
            } else {
                assert!(super::look_step(&mut look.app, step), "{step}");
            }
            look.settle(&[]);
            let alone = where_(&mut look).alone;
            assert!(!alone.is_empty(), "{size} {step}: a pad alone in its row");
            let side = look.app.pad_side(false);
            let mut inner = crate::ui::pads::inner(look.app.view.pane_w);
            let mut content = panel_w - crate::ui::theme::OUTER - look.app.view.pane_w + crate::ui::theme::PANEL_PAD;
            if step == "variance" {
                // In the head's well (see `head_switch`): the well spans the content, the pad its
                // inner width.
                let pad = crate::ui::theme::WELL_PAD;
                (inner, content) = (inner - 2.0 * pad, content + pad);
            }
            for r in alone {
                assert!((r.width - inner).abs() <= 1.0, "{size} {step}: {} wide, not the content's {inner}", r.width);
                assert!((r.height - side).abs() <= 0.5, "{size} {step}: {} tall, not a pad's side {side}", r.height);
                assert!((r.x - content).abs() <= 1.0, "{size} {step}: its left edge at {}, the content's at {content}", r.x);
            }
        }
    }
}

/// Every text in the window, the open context menu's with them (laid out, not scrolled).
fn menu_texts(look: &mut Look) -> Vec<(String, Rectangle)> {
    let mut w = Where::default();
    look.operate(&mut w);
    w.texts
}

#[test]
fn context_menus_are_as_wide_as_their_content_and_stay_in_the_window() {
    use super::context::{CtxMenu, MenuKind};
    let mut widths: Vec<Vec<f32>> = Vec::new();
    for (size, ww, wh) in [("1440x900", 1440.0, 900.0), ("960x640", 960.0, 640.0)] {
        // The demo's shapes on the canvas, the last one selected (its menu is the longest).
        let mut app = Tangents::boot(None);
        super::shots::stage(&mut app, &crate::shot::Plan { path: std::path::PathBuf::new(), scene: crate::shot::Scene::CanvasShapes });
        let Ok(mut look) = Look::new(app) else {
            eprintln!("no GPU: skipped");
            return;
        };
        look.step(&format!("size={size}")).unwrap();
        assert!(super::look_step(&mut look.app, "select-last"));
        let last = look.app.canvas.shapes.len().checked_sub(1);
        assert!(last.is_some(), "shapes on the canvas");
        let kinds = [
            MenuKind::Arrange { shape: None, under: Default::default() },
            MenuKind::Arrange { shape: last, under: Default::default() },
            MenuKind::Head { ticks: 0 },
            MenuKind::Todo,
            MenuKind::Fx { ch: Channel::Inst(0), slot: 0 },
            MenuKind::DrumSound { sound: super::kit_add::SoundAt { track: look.app.studio.drums, row: 0, var: 0 }, name: None },
        ];
        let mut row = Vec::new();
        for kind in kinds {
            for at in [
                Point::new(30.0, 90.0),
                Point::new(ww - 30.0, 90.0),
                Point::new(30.0, wh - 30.0),
                Point::new(ww - 30.0, wh - 30.0),
                Point::new(ww / 2.0, wh / 2.0),
            ] {
                look.app.ctx.menu = Some(CtxMenu { at, kind: kind.clone() });
                look.settle(&[]);
                let texts = menu_texts(&mut look);
                let todo =
                    texts.iter().find(|(t, _)| t == "create to-do").map(|(_, r)| *r).unwrap_or_else(|| panic!("{size} {kind:?}: create to-do"));
                let keys = texts.iter().find(|(t, _)| t == "⇧⌘t").map(|(_, r)| *r).expect("its keys");
                // The entry spans the menu's content: its words to its keys, and its padding.
                let width = keys.x + keys.width - todo.x + 20.0;
                assert!(width < 360.0, "{size} {kind:?} at {at:?}: the menu {width} wide");
                assert!(todo.x >= 0.0 && keys.x + keys.width <= ww, "{size} {kind:?} at {at:?}: inside the window across");
                if at == Point::new(ww / 2.0, wh / 2.0) {
                    row.push(width);
                }
                // Every entry reachable: scrolled to its foot, "create to-do" is inside the window.
                look.step(&format!("wheel={},{},-30", todo.x + 4.0, (todo.y).min(wh - 40.0).max(40.0))).unwrap();
                look.step("wait=400").unwrap();
                let shown = shown_bounds(&mut look, "create to-do");
                assert!(shown.y >= 0.0 && shown.y + shown.height <= wh, "{size} {kind:?} at {at:?}: create to-do at {shown:?}");
            }
        }
        widths.push(row);
    }
    assert_eq!(widths[0], widths[1], "the same menus as wide at 1440 and 960");
}

/// Where text `t` is drawn now (its scrollables' offsets taken off).
fn shown_bounds(look: &mut Look, t: &str) -> Rectangle {
    #[derive(Default)]
    struct Find {
        want: String,
        offset: Vec<f32>,
        found: Option<Rectangle>,
    }
    impl Operation for Find {
        fn traverse(&mut self, operate: &mut dyn FnMut(&mut dyn Operation)) {
            operate(self);
        }
        fn scrollable(
            &mut self,
            _id: Option<&Id>,
            _bounds: Rectangle,
            _content: Rectangle,
            t: Vector,
            _: &mut dyn iced::advanced::widget::operation::Scrollable,
        ) {
            self.offset.push(t.y);
        }
        fn text(&mut self, _id: Option<&Id>, bounds: Rectangle, text: &str) {
            if text == self.want {
                self.found = Some(bounds);
            }
        }
    }
    let mut f = Find { want: t.to_string(), ..Find::default() };
    look.operate(&mut f);
    let r = f.found.expect("the text");
    // The menu's own scrollable is the last one met (the overlay comes last).
    Rectangle { y: r.y - f.offset.last().copied().unwrap_or(0.0), ..r }
}

/// The lowest text `t` in the panel above `below` (y), or the first one anywhere.
fn text_at(w: &Where, t: &str) -> Option<Rectangle> {
    w.texts.iter().filter(|(s, _)| s == t).map(|(_, r)| *r).max_by(|a, b| a.y.total_cmp(&b.y))
}

/// The sends pad's left edge in the window (its column's: main's and the auxes' kept empty).
fn sends_pad_left(look: &Look) -> f32 {
    let v = &look.app.view;
    let right = v.window_w - crate::ui::theme::OUTER - 1.0 - super::panel::INSPECTOR_EDGE - super::panel::INSPECTOR_RIGHT;
    right - crate::ui::xy::WIDTH
}

#[test]
fn the_track_head_comes_in_one_order_at_the_same_places_for_drums_and_instruments() {
    for size in ["1440x900", "960x640"] {
        let Some(mut look) = window(size) else {
            eprintln!("no GPU: skipped");
            return;
        };
        let mut seen: Vec<(Channel, [f32; 4])> = Vec::new();
        for ch in [Channel::Inst(0), Channel::Drums] {
            tab(&mut look, ch);
            let w = where_(&mut look);
            let (list, _) = w.list.expect("the inspector's list");
            let name = look.app.channel_name(ch);
            let name = w.texts.iter().filter(|(t, r)| *t == name && r.y + r.height <= list.y).map(|(_, r)| *r).max_by(|a, b| a.y.total_cmp(&b.y));
            let name = name.unwrap_or_else(|| panic!("{size} {ch:?}: the name"));
            let at = |t: &str| text_at(&w, t).unwrap_or_else(|| panic!("{size} {ch:?}: {t}"));
            let (midi, over, var, code, sound) = (at("midi out"), at("overrides"), at("variance"), at("code pattern"), at("sound"));
            // 1 the name; 2 its strip with midi out; 3 the three-way switch; 4 the sound.
            assert!(name.y + name.height <= midi.y, "{size} {ch:?}: midi out under the name");
            assert!(midi.y + midi.height <= over.y, "{size} {ch:?}: the switch under the strip");
            assert!((over.y - var.y).abs() < 0.5 && (var.y - code.y).abs() < 0.5, "{size} {ch:?}: one switch, one line");
            assert!(over.x < var.x && var.x < code.x, "{size} {ch:?}: overrides · variance · code pattern");
            assert!(over.y + over.height <= sound.y, "{size} {ch:?}: the sound under the switch");
            // Midi out right-aligned: its words end on the words' column's right edge, left of the
            // sends pad's column (12 apart), clear of it.
            let pad = sends_pad_left(&look);
            let end = midi.x + midi.width;
            assert!(end <= pad - 11.0 && end >= pad - 13.5, "{size} {ch:?}: midi out ends at {end}, the pad starts at {pad}");
            assert!(text_at(&w, "aux").is_none(), "{size}: the pad's word is drawn, not a text widget");
            // Mute and solo on the name's line, centred on it, side by side, their words ending
            // where midi out's do.
            let (mute, solo) = (at("mute"), at("solo"));
            assert!(mute.x + mute.width < solo.x, "{size} {ch:?}: mute, then solo");
            assert!((solo.x + solo.width - end).abs() <= 1.0, "{size} {ch:?}: solo ends at {}, midi out at {end}", solo.x + solo.width);
            for r in [mute, solo] {
                assert!((r.center_y() - name.center_y()).abs() <= 1.0, "{size} {ch:?}: {r:?} centred on the name's line {name:?}");
            }
            if ch == Channel::Drums {
                // 5 the instrument's panels: the kit first, then the pads.
                let kit = at("kit");
                assert!(sound.y + sound.height <= kit.y, "{size}: the kit under the sound");
                let pads = w.texts.iter().filter(|(t, _)| t.starts_with("pads")).map(|(_, r)| *r).min_by(|a, b| a.y.total_cmp(&b.y));
                let pads = pads.unwrap_or_else(|| panic!("{size}: the pads' row"));
                assert!(kit.y + kit.height <= pads.y, "{size}: the pads under the kit");
            } else {
                assert!(text_at(&w, "kit").is_none(), "{size}: no kit on an instrument");
            }
            seen.push((ch, [name.y, midi.y, over.y, sound.y]));
        }
        let (_, a) = seen[0];
        let (_, b) = seen[1];
        for (i, (y0, y1)) in a.iter().zip(b).enumerate() {
            assert!((y0 - y1).abs() < 0.5, "{size}: row {} at {y0} on the synth, {y1} on the drums", i + 1);
        }
    }
}

#[test]
fn midi_out_on_shows_its_channel_and_port_under_the_strip_and_off_takes_them_away() {
    for size in ["1440x900", "960x640"] {
        let Some(mut look) = window(size) else {
            eprintln!("no GPU: skipped");
            return;
        };
        for ch in [Channel::Inst(0), Channel::Drums] {
            tab(&mut look, ch);
            let w = where_(&mut look);
            let over = text_at(&w, "overrides").expect("the switch");
            assert!(!w.texts.iter().any(|(t, _)| t.starts_with("ch ")), "{size} {ch:?}: off, no channel row");
            let midi = text_at(&w, "midi out").expect("midi out");
            look.step(&format!("click={},{}", midi.center_x(), midi.center_y())).unwrap();
            let t = look.app.studio.channel_track(ch).expect("its track");
            assert!(look.app.midi_of(t).out, "{size} {ch:?}: the toggle turns it on");
            let w = where_(&mut look);
            let chan = w.texts.iter().find(|(s, _)| s.starts_with("ch ")).map(|(_, r)| *r).unwrap_or_else(|| panic!("{size} {ch:?}: the channel"));
            let over2 = text_at(&w, "overrides").expect("the switch");
            assert!(chan.y > midi.y + midi.height && chan.y + chan.height <= over2.y, "{size} {ch:?}: the channel between the strip and the switch");
            assert!(over2.y > over.y + 10.0, "{size} {ch:?}: the switch moves down for it");
            let midi2 = text_at(&w, "midi out").expect("midi out");
            assert!((midi2.y - midi.y).abs() < 0.5 && (midi2.x - midi.x).abs() < 1.0, "{size} {ch:?}: the toggle stays put");
            look.step(&format!("click={},{}", midi.center_x(), midi.center_y())).unwrap();
            assert!(!look.app.midi_of(t).out, "{size} {ch:?}: and off");
            let w = where_(&mut look);
            assert!(!w.texts.iter().any(|(t, _)| t.starts_with("ch ")), "{size} {ch:?}: off again, no channel row");
            assert!((text_at(&w, "overrides").expect("the switch").y - over.y).abs() < 0.5, "{size} {ch:?}: the switch back");
        }
    }
}

#[test]
fn the_three_way_switch_opens_folds_and_switches_its_panels_and_lights_what_is_active() {
    use crate::state::HeadPanel;
    let Some(mut look) = window("960x640") else {
        eprintln!("no GPU: skipped");
        return;
    };
    tab(&mut look, Channel::Drums);
    let t = look.app.studio.drums;
    let click = |look: &mut Look, label: &str| {
        let w = where_(look);
        let r = text_at(&w, label).unwrap_or_else(|| panic!("{label}"));
        look.step(&format!("click={},{}", r.center_x(), r.center_y())).unwrap();
    };
    // What each panel shows of its own.
    let shows = |look: &mut Look, what: &str| where_(look).texts.iter().any(|(t, _)| t == what);
    let (over, var, code) = ("shuffle", "lane", "apply");
    assert_eq!(look.app.view.head_open, None, "all folded at first");
    assert!(!shows(&mut look, over) && !shows(&mut look, var) && !shows(&mut look, code));
    let sound = text_at(&where_(&mut look), "sound").expect("sound").y;
    click(&mut look, "variance");
    assert_eq!(look.app.view.head_open, Some(HeadPanel::Variance));
    assert!(shows(&mut look, var) && !shows(&mut look, over) && !shows(&mut look, code), "variance's panel alone");
    let w = where_(&mut look);
    let (seg, lane, snd) = (text_at(&w, "variance").unwrap(), text_at(&w, var).unwrap(), text_at(&w, "sound").unwrap());
    assert!(lane.y > seg.y + seg.height && lane.y < snd.y, "its panel right under the switch, above the sound");
    assert!(snd.y > sound + 40.0, "the sound moves down for it");
    click(&mut look, "overrides");
    assert_eq!(look.app.view.head_open, Some(HeadPanel::Overrides), "another segment switches");
    assert!(shows(&mut look, over) && !shows(&mut look, var), "overrides' panel alone");
    click(&mut look, "code pattern");
    assert_eq!(look.app.view.head_open, Some(HeadPanel::Pattern));
    assert!(shows(&mut look, code) && !shows(&mut look, over));
    click(&mut look, "code pattern");
    assert_eq!(look.app.view.head_open, None, "the same segment again folds it");
    assert!(!shows(&mut look, code));
    assert!((text_at(&where_(&mut look), "sound").unwrap().y - sound).abs() < 0.5, "back where it was");
    // The LEDs: each segment lit by what is active on the track.
    let lit = |look: &Tangents| look.head_segments().expect("a track").map(|s| s.active);
    assert_eq!(lit(&look.app), [false, false, false]);
    // Midi out is kept in the track's settings but is no override: no LED.
    let _ = look.app.update(Message::Midi(super::midi::MidiMsg::Out(t.0)));
    assert_eq!(lit(&look.app), [false, false, false], "midi out on lights nothing");
    let _ = look.app.update(Message::Midi(super::midi::MidiMsg::Out(t.0)));
    let _ = look.app.update(Message::Override(t.0, super::settings::Ov::Swing(Some(0.3))));
    assert_eq!(lit(&look.app), [true, false, false], "a setting overridden");
    let _ = look.app.update(Message::Variance(super::variance::VarianceMsg::On(t.0)));
    assert_eq!(lit(&look.app), [true, true, false], "variance on");
    super::pattern::tests::apply(&mut look.app, t.0, "bd*4");
    assert_eq!(lit(&look.app), [true, true, true], "a pattern applied");
    // On an instrument variance is there, dim and disabled (drum tracks only).
    tab(&mut look, Channel::Inst(0));
    let segs = look.app.head_segments().expect("a track");
    assert_eq!(segs.map(|s| s.fits), [true, false, true]);
    let before = look.app.view.head_open;
    click(&mut look, "variance");
    assert_eq!(look.app.view.head_open, before, "a disabled segment does nothing");
    // A piano roll instrument has no code pattern.
    look.app.add_roll_track();
    look.settle(&[]);
    let roll = look.app.studio.roll_channels()[0];
    tab(&mut look, roll);
    assert_eq!(look.app.head_segments().expect("a track").map(|s| s.fits), [true, false, false]);
}

#[test]
fn the_head_switch_and_its_open_panels_well_span_the_content_and_its_segments_share_it() {
    use super::head_switch::LABELS;
    use crate::state::HeadPanel;
    for size in ["1440x900", "960x640"] {
        let Some(mut look) = window(size) else {
            eprintln!("no GPU: skipped");
            return;
        };
        look.app.add_roll_track();
        look.settle(&[]);
        let roll = look.app.studio.roll_channels()[0];
        for ch in [Channel::Inst(0), Channel::Drums, roll] {
            tab(&mut look, ch);
            look.app.view.head_open = None;
            look.settle(&[]);
            let v = &look.app.view;
            let left = v.window_w - crate::ui::theme::OUTER - v.pane_w + crate::ui::theme::PANEL_PAD;
            let right = left + crate::ui::pads::inner(v.pane_w);
            let spans = |r: Rectangle| (r.x - left).abs() <= 1.0 && (r.x + r.width - right).abs() <= 1.0;
            let w = where_(&mut look);
            let [switch] = w.switch[..] else { panic!("{size} {ch:?}: one switch, not {:?}", w.switch) };
            assert!(spans(switch), "{size} {ch:?}: the switch {}..{}, the content {left}..{right}", switch.x, switch.x + switch.width);
            assert!(w.wells.is_empty(), "{size} {ch:?}: closed, no well");
            assert_eq!(w.segments.len(), 3, "{size} {ch:?}: three segments");
            for s in &w.segments {
                assert!((s.width - w.segments[0].width).abs() <= 1.0, "{size} {ch:?}: segments {:?} as wide", w.segments);
            }
            // Each word whole inside its segment (none clipped at the narrow inspector).
            for ((_, label), s) in LABELS.iter().zip(&w.segments) {
                let t = text_at(&w, label).unwrap_or_else(|| panic!("{size} {ch:?}: {label}"));
                assert!(t.x >= s.x && t.x + t.width <= s.x + s.width, "{size} {ch:?}: {label} {t:?} inside {s:?}");
            }
            // Each panel the track has, open: its well spans the same edges, just under the switch.
            let fits = look.app.head_segments().expect("a track").map(|s| s.fits);
            for (p, fit) in [HeadPanel::Overrides, HeadPanel::Variance, HeadPanel::Pattern].into_iter().zip(fits) {
                if !fit {
                    continue;
                }
                look.app.view.head_open = Some(p);
                look.settle(&[]);
                let w = where_(&mut look);
                let [well] = w.wells[..] else { panic!("{size} {ch:?} {p:?}: one well, not {:?}", w.wells) };
                assert!(spans(well), "{size} {ch:?} {p:?}: the well {}..{}, the content {left}..{right}", well.x, well.x + well.width);
                let gap = well.y - (w.switch[0].y + w.switch[0].height);
                assert!((0.0..=8.0).contains(&gap), "{size} {ch:?} {p:?}: the well {gap} under the switch");
            }
            look.app.view.head_open = None;
        }
    }
}

#[test]
fn the_heads_mute_and_solo_are_the_mixers_and_a_long_name_gives_way_to_them() {
    let Some(mut look) = window("960x640") else {
        eprintln!("no GPU: skipped");
        return;
    };
    let mut line = 0.0;
    for ch in [Channel::Inst(0), Channel::Drums] {
        tab(&mut look, ch);
        let t = look.app.studio.channel_track(ch).expect("its track");
        line = text_at(&where_(&mut look), "mute").expect("mute").y;
        let click = |look: &mut Look, word: &str| {
            let r = text_at(&where_(look), word).unwrap_or_else(|| panic!("{ch:?}: {word}"));
            look.step(&format!("click={},{}", r.center_x(), r.center_y())).unwrap();
        };
        let steps = look.app.studio.engine.undo_history().len();
        click(&mut look, "mute");
        assert!(look.app.studio.muted(t), "{ch:?}: the head's mute mutes the track");
        assert_eq!(look.app.studio.engine.undo_history().len(), steps + 1, "{ch:?}: one undo step, as the mixer's");
        let _ = look.app.update(Message::Mix(MixMsg::Mute(ch)));
        assert!(!look.app.studio.muted(t), "{ch:?}: the mixer's mute is the same state");
        click(&mut look, "solo");
        assert!(look.app.studio.soloed(t), "{ch:?}: the head's solo solos it");
        click(&mut look, "solo");
        assert!(!look.app.studio.soloed(t), "{ch:?}: and again unsolos");
    }
    // Main has neither: its name's line is whole (the mixer's own words "mute" and "solo" above).
    tab(&mut look, Channel::Main);
    let w = where_(&mut look);
    let on_line = w.texts.iter().any(|(t, r)| (t == "mute" || t == "solo") && (r.y - line).abs() < 4.0);
    assert!(!on_line, "main: no mute nor solo in its head");
    // A long name is cut short with "…", clear of them.
    tab(&mut look, Channel::Inst(0));
    let t = look.app.studio.channel_track(Channel::Inst(0)).expect("its track");
    let long = "a very long instrument name that goes on and on";
    look.app.studio.rename_track("rename", t, long).unwrap();
    look.settle(&[]);
    let w = where_(&mut look);
    let mute = text_at(&w, "mute").expect("mute");
    let (shown, r) = w.texts.iter().find(|(s, _)| s.ends_with('…') && long.starts_with(s.trim_end_matches('…'))).cloned().expect("the name cut short");
    assert!(shown.chars().count() > 8, "{shown}: still most of it");
    assert!(r.x + r.width < mute.x - 4.0, "the name {r:?} clear of mute {mute:?}");
}

/// The mixer's channel dots sit lower than they did, clear of the strips' play/stop buttons,
/// each with a target at least 24 pt tall and its strip's whole width (no gaps or overlaps
/// between neighbours); a click anywhere in a target picks its channel; the inspector under
/// them still ends inside the window.
#[test]
fn the_mixers_dots_sit_lower_with_generous_targets_that_pick_their_channel() {
    use super::panel::MIX_TAB_H;
    for (size, h) in [("1440x900", 900.0), ("960x640", 640.0)] {
        let Some(mut look) = window(size) else {
            eprintln!("no GPU: skipped");
            return;
        };
        let w = where_(&mut look);
        let order = look.app.tab_order();
        assert_eq!(w.tabs.len(), order.len(), "{size}: a target per channel");
        for (i, r) in w.tabs.iter().enumerate() {
            assert!(r.height >= 24.0 && (r.height - MIX_TAB_H).abs() < 0.5, "{size}: {r:?}");
            assert!(r.width >= 24.0_f32.min(crate::app::panel::strip_width(order.len(), look.app.view.pane_w)) - 0.5, "{size}: {r:?}");
            if let Some(next) = w.tabs.get(i + 1) {
                assert!(r.x + r.width <= next.x + 0.5, "{size}: no overlap ({r:?} {next:?})");
            }
        }
        // The dot at its target's middle: 7 pt lower than a tab row's middle would put it.
        let row = w.tabs[0];
        assert!((row.height / 2.0 - 15.0).abs() < 0.5, "{size}: the dot's centre 15 pt under the row's top");
        // A click anywhere in a target, its corners too, picks that channel.
        for (r, ch) in w.tabs.iter().zip(&order) {
            for (dx, dy) in [(1.5, 1.5), (r.width - 1.5, 1.5), (r.width / 2.0, r.height / 2.0), (1.5, r.height - 1.5), (r.width - 1.5, r.height - 1.5)] {
                let p = Point::new(r.x + dx, r.y + dy);
                let msgs = look.click_messages(p);
                assert!(msgs.iter().any(|m| matches!(m, Message::Mix(MixMsg::Tab(c)) if c == ch)), "{size}: {ch:?} at {p:?}: {msgs:?}");
            }
        }
        // Nothing under them pushed out of the window: the inspector's list ends inside it.
        let (list, _) = w.list.expect("the inspector's list");
        assert!(list.y + list.height <= h, "{size}: {list:?}");
        assert!(list.y > row.y + row.height, "{size}: the inspector under the dots");
    }
}

/// Where section `key` shows in the inspector's list: its top and bottom from the list's top,
/// the list's height, how far it is scrolled, and what stands over its top.
fn section(look: &mut Look, key: &str) -> (f32, f32, f32, f32, f32) {
    struct At(Id, Option<Rectangle>, Option<(Rectangle, Vector)>, f32);
    impl Operation for At {
        fn traverse(&mut self, operate: &mut dyn FnMut(&mut dyn Operation)) {
            operate(self);
        }
        fn container(&mut self, id: Option<&Id>, bounds: Rectangle) {
            if id == Some(&self.0) {
                self.1 = Some(bounds);
            } else if id == Some(&Id::new(crate::ui::unfold::STANDING_ID)) {
                self.3 = bounds.height;
            }
        }
        fn scrollable(&mut self, id: Option<&Id>, bounds: Rectangle, _: Rectangle, t: Vector, _: &mut dyn iced::advanced::widget::operation::Scrollable) {
            if id == Some(&Id::new(super::autoauto::INSPECTOR_SCROLL)) {
                self.2 = Some((bounds, t));
            }
        }
    }
    let mut at = At(crate::ui::unfold::id(key), None, None, 0.0);
    look.operate(&mut at);
    let (s, (list, t)) = (at.1.unwrap_or_else(|| panic!("{key} is there")), at.2.expect("the list"));
    let top = s.y - t.y - list.y;
    (top, top + s.height, list.height, t.y, at.3)
}

#[test]
fn a_section_unfolded_scrolls_into_view_as_far_as_it_must_and_folded_scrolls_nothing() {
    use super::hotspots::{HotMsg, row_key};
    for size in ["1440x900", "960x640"] {
        let Some(mut look) = window(size) else {
            eprintln!("no GPU: skipped");
            return;
        };
        let ch = Channel::Inst(0);
        let chan = look.app.chan_key(ch);
        let keys: Vec<String> = look.app.sound_rows(ch).iter().map(|k| row_key(&chan, k)).collect();
        assert!(keys.len() >= 3, "{keys:?}");
        let fold = |look: &mut Look, k: &String| {
            let _ = look.app.update(Message::Hot(HotMsg::Fold(k.clone())));
            look.settle(&[]);
        };
        let mut scrolled = 0;
        for k in &keys {
            let before = section(&mut look, k).3;
            fold(&mut look, k);
            assert!(section(&mut look, k).3 <= before, "{size}: {k} folded: no scroll but the list's own end");
            // From the list's top.
            let mut up = iced::advanced::widget::operation::scrollable::scroll_to::<()>(
                Id::new(super::autoauto::INSPECTOR_SCROLL),
                iced::advanced::widget::operation::scrollable::AbsoluteOffset { x: None, y: Some(0.0) },
            );
            look.operate(&mut up);
            let folded = section(&mut look, k);
            assert_eq!(folded.3, 0.0);
            fold(&mut look, k);
            let (top, bottom, view, by, covered) = section(&mut look, k);
            let covered = if by > 0.0 { covered } else { 0.0 };
            scrolled += usize::from(by > 0.0);
            let whole = top >= covered - 0.5 && bottom <= view + 0.5;
            let tall = bottom - top + 16.0 > view - covered && (top - covered).abs() <= 8.5;
            assert!(whole || tall, "{size}: {k} from {top} to {bottom} in {view} ({covered} covered, scrolled {by})");
            assert!(by == 0.0 || folded.0 + (bottom - top) > view, "{size}: {k} needed no scroll, yet {by}");
        }
        assert!(scrolled > 0, "{size}: some section lies low");
        // Another track inspected, its sections open already: the list stays put.
        let was = section(&mut look, &keys[0]).3;
        tab(&mut look, Channel::Drums);
        tab(&mut look, ch);
        assert!(section(&mut look, &keys[0]).3 <= was, "{size}: nothing scrolls by itself");
    }
}

#[test]
fn an_audio_tracks_input_opens_from_the_end_of_its_info_line() {
    let Some(mut look) = window("960x640") else {
        eprintln!("no GPU: skipped");
        return;
    };
    let _ = look.app.update(Message::AddAudio);
    let t = look.app.audio.first().map(|a| a.track).unwrap();
    tab(&mut look, Channel::Audio(t.0));
    let find = |look: &mut Look, words: &str| where_(look).texts.into_iter().find(|(s, _)| s == words).map(|(_, r)| r);
    let input = find(&mut look, "input").expect("the input head");
    assert!(find(&mut look, "stereo").is_none(), "folded at first");
    // On the info line's height, right of it and the monitor dot between them.
    let info = look.app.audio_words(t).and_then(|w| find(&mut look, &w)).expect("the info line");
    assert!((info.center_y() - input.center_y()).abs() < 1.5 && info.x < input.x, "{info:?} {input:?}");
    for on in [true, false] {
        look.step(&format!("click={},{}", input.x - 12.0, input.center_y())).unwrap();
        assert!(look.app.monitoring(t) == on && !look.app.view.input_open, "the dot switches monitoring, nothing else");
    }
    look.step(&format!("click={},{}", input.center_x(), input.center_y())).unwrap();
    assert!(look.app.view.input_open);
    // The helper's controls, all inside the panel's narrowest inspector.
    let (list, _) = where_(&mut look).list.unwrap();
    let right = list.x + list.width - super::panel::INSPECTOR_RIGHT;
    for words in ["mono", "stereo", "multi", "+0 db", "monitor"] {
        let r = find(&mut look, words).unwrap_or_else(|| panic!("{words}"));
        assert!(r.y > input.y && r.x + r.width <= right + 0.5, "{words}: {r:?} in {right}");
    }
}
