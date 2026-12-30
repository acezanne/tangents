//! The inspector's tabs, two columns, the hotspots' column and the peek.

use super::{InspMsg, InspTab, PEEK_LEAVE, PEEK_REST, PEEK_SLIDE, two_width};
use crate::app::mixer::MixMsg;
use crate::app::{Message, Tangents};
use crate::look::Look;
use crate::model::mix::Channel;
use crate::ui::section_tabs::Rest;
use iced::Rectangle;
use iced::advanced::widget::{Id, Operation};
use std::time::Instant;

fn insp(a: &mut Tangents, m: InspMsg) {
    let _ = a.update(Message::Insp(m));
}

/// An app laid out in `room` (editors and panel), as after the first layout.
fn laid_out(room: f32) -> Tangents {
    let mut a = Tangents::boot(None);
    a.view.room = room;
    a.view.avail_w = room - a.view.pane_w;
    a.fit_pane();
    a
}

#[test]
fn two_columns_are_twice_as_wide_and_fall_back_to_tabs_where_the_window_is_narrow() {
    let mut a = laid_out(1600.0);
    let one = a.view.pane_w;
    let avail = a.view.avail_w;
    insp(&mut a, InspMsg::TwoColumns);
    assert!(a.two_cols());
    assert_eq!(a.view.pane_w, two_width(one));
    assert_eq!(a.col_w(), one, "the controls laid out for one column");
    assert_eq!(a.view.avail_w, avail - one, "the editors give up what the panel takes");
    assert!(a.view.room - a.view.pane_w >= crate::app::panel::MIN_CENTRAL_W);
    // Narrow: the editors would keep less than their least, the tabs show (the wish kept).
    a.view.room = 1000.0;
    a.fit_pane();
    assert!(!a.two_cols() && a.view.two_col);
    assert_eq!(a.view.pane_w, a.view.col_w);
    assert!(!a.hot_column(), "no hotspots' column in one");
    // Wide again: two.
    a.view.room = 1600.0;
    a.fit_pane();
    assert!(a.two_cols());
    insp(&mut a, InspMsg::HotColumn);
    assert!(a.hot_column());
    insp(&mut a, InspMsg::TwoColumns);
    assert!(!a.two_cols() && !a.hot_column());
    assert_eq!(a.view.pane_w, one);
}

#[test]
fn the_tab_and_the_columns_are_kept_in_the_prefs() {
    use crate::model::project::{InspectorPrefs, Prefs, Store};
    let root = crate::tempdir::TempDir::new("insp-prefs");
    let store = || Store::new(root.to_path_buf());
    let mut a = Tangents::boot(Some(store()));
    assert_eq!(a.view.insp_tab, InspTab::Sound, "sound first");
    assert_eq!(store().prefs().inspector, None, "the default is not written");
    insp(&mut a, InspMsg::Tab(InspTab::Fx));
    insp(&mut a, InspMsg::TwoColumns);
    insp(&mut a, InspMsg::HotColumn);
    assert_eq!(store().prefs().inspector, Some(InspectorPrefs { fx: true, two_columns: true, hotspots_column: true }));
    drop(a);
    let mut b = Tangents::boot(Some(store()));
    assert_eq!((b.view.insp_tab, b.view.two_col, b.view.hot_col), (InspTab::Fx, true, true), "the next start has them");
    // One choice for every channel: another channel inspected keeps the tab.
    let _ = b.update(Message::Mix(MixMsg::Tab(Channel::Drums)));
    assert_eq!(b.view.insp_tab, InspTab::Fx);
    insp(&mut b, InspMsg::Tab(InspTab::Sound));
    insp(&mut b, InspMsg::TwoColumns);
    insp(&mut b, InspMsg::HotColumn);
    assert_eq!(store().prefs().inspector, None, "back to the default: nothing written");
    let p: Prefs = serde_json::from_str("{}").unwrap_or_default();
    assert_eq!(p.inspector, None, "old prefs load");
}

#[test]
fn the_peek_shows_only_in_full_screen_folded_after_a_rest_and_hides_after_a_leave() {
    let mut a = Tangents::boot(None);
    let now = Instant::now();
    // Windowed or open: the edge does nothing.
    for (full, open) in [(false, false), (true, true), (false, true)] {
        (a.fullscreen, a.view.synth_open) = (full, open);
        insp(&mut a, InspMsg::Edge(true));
        a.peek_tick(now + PEEK_REST * 2);
        assert!(!a.view.peek.shown && !a.peek_waiting(), "full screen {full}, open {open}: no peek");
    }
    (a.fullscreen, a.view.synth_open) = (true, false);
    assert!(!a.peek_waiting(), "idle: no timer while nothing is at the edge");
    insp(&mut a, InspMsg::Edge(true));
    assert!(a.peek_waiting(), "the rest is timed");
    let at = a.view.peek.edge_at.unwrap_or(now);
    a.peek_tick(at + PEEK_REST / 2);
    assert!(!a.view.peek.shown, "not before the rest");
    a.peek_tick(at + PEEK_REST);
    assert!(a.view.peek.shown && a.peek_sliding(), "slides in");
    a.peek_tick(at + PEEK_REST + PEEK_SLIDE);
    assert!(a.view.peek.shown && !a.peek_sliding() && !a.peek_waiting(), "in, and quiet");
    // Off it and back within the wait: it stays.
    a.view.window_w = 1440.0;
    let (on, off) = (iced::Point::new(1400.0, 500.0), iced::Point::new(300.0, 500.0));
    insp(&mut a, InspMsg::Cursor(on));
    insp(&mut a, InspMsg::Cursor(off));
    insp(&mut a, InspMsg::Cursor(on));
    a.peek_tick(Instant::now() + PEEK_LEAVE * 2);
    assert!(a.view.peek.shown && !a.peek_sliding(), "coming back cancels the hide");
    // Off it while a popover of it is open: it stays until that closes.
    a.view.popup = Some(crate::state::Popup::Fx);
    insp(&mut a, InspMsg::Cursor(off));
    let left = a.view.peek.leave_at.unwrap_or(now);
    a.peek_tick(left + PEEK_LEAVE * 2);
    assert!(a.view.peek.shown && !a.peek_sliding(), "a popover of it open: it stays");
    a.view.popup = None;
    a.peek_tick(left + PEEK_LEAVE * 2);
    assert!(a.peek_sliding(), "then it slides out");
    let out = a.view.peek.slide.map_or(now, |(_, t)| t);
    a.peek_tick(out + PEEK_SLIDE);
    assert!(!a.view.peek.shown && !a.peek_waiting() && !a.peek_sliding(), "gone, and quiet");
    // Pinned by the chevron: the panel open, no peek left.
    insp(&mut a, InspMsg::Edge(true));
    a.peek_tick(Instant::now() + PEEK_REST * 2);
    assert!(a.view.peek.shown);
    let _ = a.update(Message::ToggleSynthPane);
    assert!(a.view.synth_open && !a.view.peek.shown && !a.peek_waiting());
}

// ---- through the window's real widgets (the offscreen `look` harness) --------------------------

/// The panel's texts (with where they are) and the inspector's scrollables.
#[derive(Default)]
struct Seen {
    texts: Vec<(String, Rectangle)>,
    scrolls: Vec<(String, Rectangle)>,
    /// The tabs' row across both columns, the head's three-way switch.
    bands: Vec<Rectangle>,
    capsules: Vec<Rectangle>,
}

impl Operation for Seen {
    fn traverse(&mut self, operate: &mut dyn FnMut(&mut dyn Operation)) {
        operate(self);
    }
    fn text(&mut self, _id: Option<&Id>, bounds: Rectangle, text: &str) {
        self.texts.push((text.to_string(), bounds));
    }
    fn container(&mut self, id: Option<&Id>, bounds: Rectangle) {
        if id == Some(&Id::new(crate::ui::section_tabs::ROW_ID)) {
            self.bands.push(bounds);
        }
        if id == Some(&Id::new(crate::app::head_switch::SWITCH_ID)) {
            self.capsules.push(bounds);
        }
    }
    fn scrollable(
        &mut self,
        id: Option<&Id>,
        bounds: Rectangle,
        _: Rectangle,
        _: iced::Vector,
        _: &mut dyn iced::advanced::widget::operation::Scrollable,
    ) {
        for name in [crate::app::autoauto::INSPECTOR_SCROLL, super::FX_SCROLL, super::HOT_SCROLL] {
            if id == Some(&Id::new(name)) {
                self.scrolls.push((name.to_string(), bounds));
            }
        }
    }
}

fn window(size: &str) -> Option<Look> {
    let mut look = Look::new(Tangents::boot(None)).ok()?;
    look.step(&format!("size={size}")).ok()?;
    look.settle(&[]);
    Some(look)
}

fn step(look: &mut Look, s: &str) {
    look.step(s).unwrap_or_else(|e| panic!("step {s}: {e}"));
}

/// What the panel shows now.
fn seen(look: &mut Look) -> Seen {
    look.settle(&[]);
    let mut s = Seen::default();
    look.operate(&mut s);
    let left = look.app.view.window_w - crate::ui::theme::OUTER - look.app.view.pane_w;
    s.texts.retain(|(_, r)| r.x >= left);
    s
}

fn count(s: &Seen, word: &str) -> usize {
    s.texts.iter().filter(|(t, _)| t == word).count()
}

#[test]
fn the_sound_tab_has_the_sound_and_the_fx_tab_the_effects_for_every_kind_of_track() {
    let Some(mut look) = window(LOW) else {
        eprintln!("no GPU: skipped");
        return;
    };
    // The synth and the drums with an effect, an audio track, a multitrack group: a word only
    // the sound has (a row's header), the effect's name only the fx.
    step(&mut look, "msg=add-fx:i0:tg-space");
    step(&mut look, "msg=add-fx:drums:tg-space");
    let kinds: [(&str, &str); 4] = [
        ("msg=inspect:i0", "oscillators"),
        ("msg=inspect:drums", "pads · level, on above"),
        ("msg=multi-mixer", "channels · on, solo and pan above the level"),
        ("msg=rec", "playback"),
    ];
    for (setup, sound_word) in kinds {
        step(&mut look, setup);
        if setup == "msg=rec" {
            step(&mut look, "msg=inspect:a0");
        }
        let with_fx = matches!(setup, "msg=inspect:i0" | "msg=inspect:drums");
        let _ = look.app.update(Message::Insp(InspMsg::Tab(InspTab::Sound)));
        let s = seen(&mut look);
        assert_eq!(count(&s, sound_word), 1, "{setup}: the sound tab shows its {sound_word:?} once");
        let audio = matches!(setup, "msg=multi-mixer" | "msg=rec");
        assert_eq!((count(&s, "AUDIO"), count(&s, "INSTRUMENT")), if audio { (1, 0) } else { (0, 1) }, "{setup}: the tab says what it holds");
        assert_eq!(count(&s, "FX"), 1, "{setup}: only the tab's word (the switch's, in capitals), no effects");
        assert_eq!(count(&s, "tg-space"), 0, "{setup}: no effect in the sound tab");
        let _ = look.app.update(Message::Insp(InspMsg::Tab(InspTab::Fx)));
        let s = seen(&mut look);
        assert_eq!(count(&s, sound_word), 0, "{setup}: not in the fx tab");
        assert_eq!((count(&s, "FX"), count(&s, "add fx")), (1, 1), "{setup}: the effects' chooser under the tab");
        assert_eq!(count(&s, "fx"), usize::from(setup == "msg=inspect:drums"), "{setup}: a caption only beside the chains' switch");
        assert_eq!(count(&s, "tg-space"), usize::from(with_fx), "{setup}: its effect, once");
        // Two columns: both, each once, each in its own scrollable.
        let _ = look.app.update(Message::Insp(InspMsg::TwoColumns));
        let s = seen(&mut look);
        assert!(look.app.two_cols(), "{setup}: two columns fit 1440 points");
        assert_eq!(count(&s, sound_word), 1, "{setup}: two columns: the sound once");
        assert_eq!(count(&s, "tg-space"), usize::from(with_fx), "{setup}: two columns: the effect once");
        let sound_at = s.texts.iter().find(|(t, _)| t == sound_word).map(|(_, r)| r.x);
        let fx_at = s.scrolls.iter().find(|(n, _)| n == super::FX_SCROLL).map(|(_, r)| r.x);
        assert!(sound_at < fx_at, "{setup}: sound on the left, fx on the right");
        assert_eq!(s.scrolls.len(), 2, "{setup}: each column scrolls on its own");
        let _ = look.app.update(Message::Insp(InspMsg::TwoColumns));
    }
}

#[test]
fn the_hotspots_column_shows_the_hotspots_left_and_the_tabs_right() {
    let Some(mut look) = window("1440x900") else {
        eprintln!("no GPU: skipped");
        return;
    };
    step(&mut look, "msg=hotspot:i0:synth.osc");
    step(&mut look, "msg=inspect:drums");
    step(&mut look, "msg=insp:two");
    step(&mut look, "msg=insp:hot");
    let s = seen(&mut look);
    assert!(look.app.hot_column());
    let hot = s.scrolls.iter().find(|(n, _)| n == super::HOT_SCROLL).map(|(_, r)| *r);
    let main = s.scrolls.iter().find(|(n, _)| n == crate::app::autoauto::INSPECTOR_SCROLL).map(|(_, r)| *r);
    let (Some(hot), Some(main)) = (hot, main) else { panic!("both columns: {:?}", s.scrolls) };
    assert!(hot.x + hot.width <= main.x, "the hotspots left, the inspector right");
    assert_eq!(count(&s, "hotspots"), 1);
    assert_eq!(count(&s, "oscillators"), 1, "the synth's gathered row, in the hotspots");
    assert_eq!(count(&s, "pads · level, on above"), 1, "the drums' sound, in the tabs");
    // Off: two columns, sound beside fx.
    step(&mut look, "msg=insp:hot");
    let s = seen(&mut look);
    assert!(s.scrolls.iter().any(|(n, _)| n == super::FX_SCROLL) && !s.scrolls.iter().any(|(n, _)| n == super::HOT_SCROLL));
}

#[test]
fn a_narrow_window_has_the_tabs() {
    let Some(mut look) = window("960x640") else {
        eprintln!("no GPU: skipped");
        return;
    };
    step(&mut look, "msg=insp:two");
    let s = seen(&mut look);
    assert!(look.app.view.two_col && !look.app.two_cols(), "wanted, but no room: the tabs");
    assert_eq!(count(&s, "FX"), 1, "the sound tab shows");
    assert_eq!(s.scrolls.len(), 1);
}

/// Time passing for the peek: `ms`, then a tick.
fn later(look: &mut Look, ms: u128) {
    step(look, &format!("wait={ms}"));
    look.app.peek_tick(Instant::now());
    look.settle(&[]);
}

#[test]
fn the_peeking_panel_stays_while_a_drag_from_it_leaves_it() {
    let Some(mut look) = window("1440x900") else {
        eprintln!("no GPU: skipped");
        return;
    };
    look.app.fullscreen = true;
    let _ = look.app.update(Message::ToggleSynthPane);
    look.settle(&[]);
    assert!(!look.app.view.synth_open);
    // The pointer to the window's last column of points, resting there.
    step(&mut look, "move=1000,500");
    assert!(!look.app.peek_waiting(), "elsewhere: nothing watched");
    step(&mut look, "move=1439.5,500");
    assert!(look.app.peek_waiting(), "the edge's rest is timed");
    later(&mut look, PEEK_REST.as_millis() + 20);
    later(&mut look, PEEK_SLIDE.as_millis() + 20);
    assert!(look.app.view.peek.shown && !look.app.peek_sliding(), "it peeks");
    // The synth's filter pad in it, dragged out over the editors and held there.
    let s = seen(&mut look);
    let Some((_, filter)) = s.texts.iter().find(|(t, _)| t == "filter").cloned() else { panic!("the synth's filter pad") };
    let (x, y) = (filter.x + 60.0, filter.y + filter.height + 60.0);
    assert!(x > 1440.0 - look.app.view.pane_w, "on the peeking panel");
    step(&mut look, &format!("move={x},{y}"));
    step(&mut look, &format!("hold={x},{y},{},{}", x - 500.0, y - 20.0));
    later(&mut look, PEEK_LEAVE.as_millis() * 2);
    assert!(look.app.view.peek.shown && !look.app.peek_sliding(), "held: it stays");
    step(&mut look, "release=");
    step(&mut look, &format!("move={},{}", x - 520.0, y));
    later(&mut look, PEEK_LEAVE.as_millis() + 20);
    later(&mut look, PEEK_SLIDE.as_millis() + 20);
    assert!(!look.app.view.peek.shown, "let go and away: it hides");
}

// ---- an audio track's playback section (see `audio_view::playback`) ---------------------------

/// The playback section's height before its revision (from "plays as" to the last description,
/// a four-bar loop at the default panel width, measured on the old layout).
const OLD_LOOP_H: f32 = 440.0;

fn find<'a>(s: &'a Seen, word: &str) -> Option<&'a Rectangle> {
    s.texts.iter().find(|(t, _)| t == word).map(|(_, r)| r)
}

#[test]
fn the_playback_section_is_compact_its_waveform_first_its_controls_all_there_and_lined_up() {
    let Some(mut look) = window("1440x1100") else {
        eprintln!("no GPU: skipped");
        return;
    };
    step(&mut look, "msg=part-audio");
    let s = seen(&mut look);
    // Every control: the mode, the length and its quick choices, start and the snap's chooser,
    // seams, tempo, transpose, pitch, fit arrangement.
    for w in [
        "loop",
        "one-shot",
        "4 bars",
        "½",
        "8",
        "1.1",
        "snap",
        "1/4",
        "crossfade",
        "tempo",
        "keep pitch",
        "follow key",
        "follow chords",
        "0",
        "fit arrangement",
    ] {
        assert_eq!(count(&s, w), 1, "{w:?} once");
    }
    // The waveform's line first, then the grid; one label column, one control column.
    let r = |w: &str| *find(&s, w).unwrap_or_else(|| panic!("{w}"));
    let plays = s.texts.iter().find(|(t, _)| t.starts_with("plays bars")).map(|(_, r)| *r).expect("what it plays");
    assert!(plays.y < r("plays as").y, "the waveform and what it plays on top");
    let labels = ["plays as", "length", "start", "seams", "transpose", "pitch"];
    for l in labels {
        assert_eq!(r(l).x, r("plays as").x, "{l}: one label column");
    }
    let ys: Vec<f32> = labels.iter().map(|l| r(l).center_y()).collect();
    let gaps: Vec<f32> = ys.windows(2).map(|w| w[1] - w[0]).collect();
    assert!(gaps.iter().all(|g| (g - gaps[0]).abs() < 0.6), "rows evenly spaced: {gaps:?}");
    // The steppers' values centred on one axis (their arrows on the control column's edge).
    let (len, start, pitch) = (r("4 bars"), r("1.1"), r("0"));
    assert!((len.center_x() - start.center_x()).abs() < 0.6 && (len.center_x() - pitch.center_x()).abs() < 0.6, "the steppers line up");
    assert!((r("½").center_y() - len.center_y()).abs() < 1.5, "the quick choices beside the stepper");
    // No paragraph shows, one faint line of state.
    assert!(!s.texts.iter().any(|(t, _)| t.starts_with("drag an end") || t.starts_with("fitted to the tempo")), "the descriptions folded");
    let status = s.texts.iter().find(|(t, _)| t.starts_with("fitted by")).map(|(_, r)| *r).expect("the state line");
    let h = status.y + status.height - r("plays as").y;
    assert!(h < OLD_LOOP_H * 0.6, "clearly smaller: {h} against {OLD_LOOP_H}");
    // An info icon unfolds its description, and folds it again.
    let _ = look.app.update(Message::Info("playback.tempo"));
    let s = seen(&mut look);
    assert_eq!(s.texts.iter().filter(|(t, _)| t.starts_with("fitted to the tempo by speed")).count(), 1, "unfolded under its row");
    let _ = look.app.update(Message::Info("playback.tempo"));
    let s = seen(&mut look);
    assert!(!s.texts.iter().any(|(t, _)| t.starts_with("fitted to the tempo")));
    // The snap's chooser opens its list; a pick sets it and closes it.
    let t = match look.app.tab() {
        Channel::Audio(t) => t,
        c => panic!("an audio track inspected, not {c:?}"),
    };
    // (The toolbar's grid may say "1/16" too: counted before.)
    let before = count(&seen(&mut look), "1/16");
    let _ = look.app.update(Message::Toggle(crate::state::Popup::PartSnap(t)));
    let s = seen(&mut look);
    assert_eq!(count(&s, "1/16"), before + 1, "the list");
    let _ = look.app.update(Message::Part(crate::app::parts::PartMsg::Snap(t, crate::model::settings::PartSnap::Bar)));
    let s = seen(&mut look);
    assert_eq!(look.app.view.popup, None, "picked: closed");
    assert_eq!(count(&s, "1/16"), before, "the list gone");
    assert_eq!(look.app.part_snap(soundcraft_engine::model::TrackId(t)), crate::model::settings::PartSnap::Bar, "set");
    // A one-shot: its controls, its description folded.
    step(&mut look, "msg=oneshot");
    let s = seen(&mut look);
    for w in ["plays as", "pitch", "time", "loop wraps", "keep playing", "repeat"] {
        assert_eq!(count(&s, w), 1, "one-shot: {w:?} once");
    }
    assert!(!s.texts.iter().any(|(t, _)| t.starts_with("plays once")), "folded by default");
    step(&mut look, "msg=info:oneshot");
    let s = seen(&mut look);
    assert!(s.texts.iter().any(|(t, _)| t.starts_with("plays once")), "unfolded");
}

// ---- the tabs (sound, both, fx) --------------------------------------------

#[test]
fn a_tab_shows_its_side_alone_the_edge_both() {
    let mut a = laid_out(1600.0);
    let one = a.view.pane_w;
    assert_eq!(a.insp_rest(), Rest::Left, "sound first");
    insp(&mut a, InspMsg::Show(InspTab::Fx));
    assert_eq!((a.view.insp_tab, a.insp_rest()), (InspTab::Fx, Rest::Right));
    // Both side by side: the panel twice as wide; and back, the tab as it was.
    insp(&mut a, InspMsg::Columns(true));
    assert!(a.two_cols() && a.insp_rest() == Rest::Middle);
    assert_eq!(a.view.pane_w, two_width(one));
    insp(&mut a, InspMsg::Columns(false));
    assert!(!a.two_cols() && a.insp_rest() == Rest::Right && a.view.pane_w == one);
    // A tab in two columns: one column again, that side.
    insp(&mut a, InspMsg::Columns(true));
    insp(&mut a, InspMsg::Show(InspTab::Sound));
    assert!(!a.two_cols() && a.view.insp_tab == InspTab::Sound && a.view.pane_w == one);
    // With the hotspots' column the tabs switch sound and fx in it.
    insp(&mut a, InspMsg::Columns(true));
    insp(&mut a, InspMsg::HotColumn);
    insp(&mut a, InspMsg::Show(InspTab::Fx));
    assert!(a.hot_column() && a.view.insp_tab == InspTab::Fx && a.insp_rest() == Rest::Right, "the hotspots kept");
    // Where two do not fit: as it was.
    let mut a = laid_out(1000.0);
    insp(&mut a, InspMsg::Columns(true));
    assert!(!a.two_cols() && !a.view.two_col && a.insp_rest() == Rest::Left);
}

/// In the window: the panel's left edge dragged out past the threshold snaps to two columns,
/// back in to one; less does nothing; kept in the prefs.
#[test]
fn the_panels_edge_dragged_snaps_between_one_and_two_columns() {
    use crate::model::project::Store;
    use crate::ui::pane_snap::SNAP;
    let root = crate::tempdir::TempDir::new("insp-edge");
    let store = || Store::new(root.to_path_buf());
    let Some(mut look) = Look::new(Tangents::boot(Some(store()))).ok() else {
        eprintln!("no GPU: skipped");
        return;
    };
    step(&mut look, "size=1440x900");
    look.settle(&[]);
    let mut drag = |by: f32| {
        let x = look.app.view.window_w - crate::ui::theme::OUTER - look.app.view.pane_w + 3.0;
        step(&mut look, &format!("drag={x},600,{},620", x + by));
        look.settle(&[]);
        let kept = store().prefs().inspector.unwrap_or_default().two_columns;
        assert_eq!(kept, look.app.two_cols(), "kept in the prefs");
        kept
    };
    assert!(!drag(-(SNAP - 4.0)), "a little: nothing");
    assert!(!drag(SNAP + 20.0), "in, from one column: nothing");
    assert!(drag(-(SNAP + 8.0)), "out: two");
    assert!(drag(SNAP - 4.0), "a little back: nothing");
    assert!(!drag(SNAP + 8.0), "in: one");
}

#[test]
fn the_prefs_as_they_were_written_map_onto_the_rests() {
    use crate::model::project::{InspectorPrefs, Store};
    let root = crate::tempdir::TempDir::new("insp-rests");
    let store = || Store::new(root.to_path_buf());
    for (p, wide, narrow) in [
        (InspectorPrefs::default(), Rest::Left, Rest::Left),
        (InspectorPrefs { fx: true, ..InspectorPrefs::default() }, Rest::Right, Rest::Right),
        (InspectorPrefs { two_columns: true, ..InspectorPrefs::default() }, Rest::Middle, Rest::Left),
        (InspectorPrefs { fx: true, two_columns: true, hotspots_column: false }, Rest::Middle, Rest::Right),
        (InspectorPrefs { fx: true, two_columns: true, hotspots_column: true }, Rest::Right, Rest::Right),
    ] {
        let s = store();
        let mut prefs = s.prefs();
        prefs.inspector = Some(p);
        s.write_prefs(&prefs).unwrap();
        let mut a = Tangents::boot(Some(store()));
        for (room, want) in [(1600.0, wide), (1000.0, narrow)] {
            a.view.room = room;
            a.view.avail_w = room - a.view.pane_w;
            a.fit_pane();
            assert_eq!(a.insp_rest(), want, "{p:?} in {room}");
        }
    }
}

/// The texts in one row: their centres.
fn row_centres(s: &Seen, left: &str, right: &str) -> Option<(f32, f32)> {
    let l = s.texts.iter().find(|(t, _)| t == left)?.1;
    let r = s.texts.iter().filter(|(t, _)| t == right).find(|(_, r)| (r.center_y() - l.center_y()).abs() < 1.0)?.1;
    Some((l.center_x(), r.center_x()))
}

#[test]
fn the_switch_is_laid_out_in_thirds_at_both_sizes() {
    for size in ["960x640", "1440x900"] {
        let Some(mut look) = window(size) else {
            eprintln!("no GPU: skipped");
            return;
        };
        let s = seen(&mut look);
        let Some((l, r)) = row_centres(&s, "INSTRUMENT", "FX") else { panic!("{size}: the switch's words in one row") };
        // Each word centred in its third: a row 1.5 times their distance wide, starting a
        // sixth of it before the left word's centre.
        let w = 1.5 * (r - l);
        let x0 = l - w / 6.0;
        let left = look.app.view.window_w - crate::ui::theme::OUTER - look.app.view.pane_w;
        assert!(x0 >= left && x0 < left + 40.0, "{size}: the row from the panel's left edge: {x0} vs {left}");
        assert!(w > look.app.view.pane_w - 90.0 && w < look.app.view.pane_w, "{size}: the row across the panel: {w} of {}", look.app.view.pane_w);
    }
}

// ---- the add-fx row at the chain's end ------------------------------------------------------

#[test]
fn the_add_fx_row_ends_every_chain_empty_or_not_and_opens_the_list() {
    let Some(mut look) = window("1440x1400") else {
        eprintln!("no GPU: skipped");
        return;
    };
    for (setup, name, ch) in [("msg=inspect:drums", "drums", Channel::Drums), ("msg=tab:main", "main", Channel::Main), ("msg=inspect:i0", "i0", Channel::Inst(0))] {
        step(&mut look, setup);
        let _ = look.app.update(Message::Insp(InspMsg::Tab(InspTab::Fx)));
        step(&mut look, &format!("msg=add-fx:{name}:tg-space"));
        let _ = look.app.update(Message::Mix(MixMsg::Tab(ch)));
        let s = seen(&mut look);
        let add = *find(&s, "add fx").unwrap_or_else(|| panic!("{setup}: the row"));
        let fx = *find(&s, "tg-space").unwrap_or_else(|| panic!("{setup}: the effect added"));
        assert!(fx.y < add.y, "{setup}: the row after the chain's last effect");
        assert!(add.height >= 10.0);
        // Empty: the row alone, no sentence.
        while let Some(fx) = look.app.studio.effects(ch).first().map(|f| f.slot) {
            let _ = look.app.update(Message::Mix(MixMsg::RemoveFx(fx)));
        }
        let s = seen(&mut look);
        assert_eq!(count(&s, "add fx"), if ch == Channel::Main { 2 } else { 1 }, "{setup}: empty chain: the row (main: one per section)");
        assert!(!s.texts.iter().any(|(t, _)| t.starts_with("no effects")), "{setup}: no sentence");
        // A press on it opens the list of effects, as the chooser did.
        let r = *find(&s, "add fx").unwrap_or_else(|| panic!("{setup}"));
        step(&mut look, &format!("click={},{}", r.center_x(), r.center_y()));
        assert_eq!(look.app.view.popup, Some(crate::state::Popup::Fx), "{setup}: a click opens the list");
        let s = seen(&mut look);
        assert!(count(&s, "tg-space") >= 1, "{setup}: the list open");
        let _ = look.app.update(Message::Dismiss);
    }
}

/// Main's effects dragged over the line between its sections: an insert goes to the mastering
/// preview and back, its place in the chain the same; tg-brick stays.
#[test]
fn a_drag_over_the_line_takes_an_effect_to_the_other_section() {
    let Some(mut look) = window("1440x1400") else {
        eprintln!("no GPU: skipped");
        return;
    };
    let _ = look.app.update(Message::Mix(MixMsg::Tab(Channel::Main)));
    let _ = look.app.update(Message::Mix(MixMsg::AddFx("tg-brick".into())));
    step(&mut look, "msg=main-sections");
    let order = |look: &Look| {
        let s = &look.app.studio;
        (s.effects(Channel::Main).into_iter().map(|f| f.plugin).collect::<Vec<_>>(), s.main_inserts())
    };
    let was = order(&look);
    assert_eq!(was.1, 1);
    let y = |look: &mut Look, w: &str| {
        let s = seen(look);
        let r = *find(&s, w).unwrap_or_else(|| panic!("{w}"));
        (r.x + 4.0, r.center_y())
    };
    let ((ex, ey), (_, line), (bx, by)) = (y(&mut look, "eq 1-band"), y(&mut look, "mastering preview"), y(&mut look, "tg-brick"));
    step(&mut look, &format!("drag={ex},{ey},{ex},{}", line + 8.0));
    assert_eq!(order(&look), (was.0.clone(), 0), "past the line, still the first");
    let ((ex, ey), (_, top)) = (y(&mut look, "eq 1-band"), y(&mut look, "inserts"));
    step(&mut look, &format!("drag={ex},{ey},{ex},{}", top + 10.0));
    assert_eq!(order(&look), was, "and back");
    step(&mut look, &format!("drag={bx},{by},{bx},{}", top + 10.0));
    assert_eq!(order(&look), was, "the brick stays");
}

// ---- two columns: the head across both, the switch across both; main; the synth's rows -----

fn scroll_of(s: &Seen, name: &str) -> Rectangle {
    s.scrolls.iter().find(|(n, _)| n == name).map(|(_, r)| *r).unwrap_or_else(|| panic!("{name}: {:?}", s.scrolls))
}

#[test]
fn in_two_columns_the_switch_spans_both_and_each_word_is_centred_over_its_column() {
    use crate::app::panel::INSPECTOR_RIGHT as R;
    let Some(mut look) = window("1440x900") else {
        eprintln!("no GPU: skipped");
        return;
    };
    let s = seen(&mut look);
    assert!(s.bands.is_empty(), "one column: the switch in its thirds, as before");
    step(&mut look, "msg=insp:two");
    let s = seen(&mut look);
    assert!(look.app.two_cols());
    let (left, right) = (scroll_of(&s, crate::app::autoauto::INSPECTOR_SCROLL), scroll_of(&s, super::FX_SCROLL));
    let [band] = s.bands[..] else { panic!("one band: {:?}", s.bands) };
    assert!((band.x - left.x).abs() < 1.5, "from the left column's edge: {band:?} {left:?}");
    assert!((band.x + band.width - (right.x + right.width - R)).abs() < 1.5, "to the right column's content edge: {band:?} {right:?}");
    let word = |w: &str| *find(&s, w).unwrap_or_else(|| panic!("{w}"));
    let centre = |c: Rectangle| c.x + (c.width - R) / 2.0;
    assert!((word("INSTRUMENT").center_x() - centre(left)).abs() < 1.5, "INSTRUMENT over the sound column: {} vs {}", word("INSTRUMENT").center_x(), centre(left));
    assert!((word("FX").center_x() - centre(right)).abs() < 1.5, "FX over the fx column: {} vs {}", word("FX").center_x(), centre(right));
    assert_eq!(count(&s, "fx"), 0, "no heading over the fx column");
}

#[test]
fn in_two_columns_the_toggles_and_the_three_way_switch_are_at_the_heads_top_right() {
    for setup in ["msg=inspect:i0", "msg=inspect:drums"] {
        let Some(mut look) = window("1440x900") else {
            eprintln!("no GPU: skipped");
            return;
        };
        step(&mut look, setup);
        step(&mut look, "msg=insp:two");
        let s = seen(&mut look);
        let right = scroll_of(&s, super::FX_SCROLL);
        let [band] = s.bands[..] else { panic!("{setup}: the band") };
        let [capsule] = s.capsules[..] else { panic!("{setup}: one three-way switch: {:?}", s.capsules) };
        assert!(capsule.x >= right.x - 1.0 && capsule.y + capsule.height <= band.y, "{setup}: the switch over the right column, above the band");
        // (The mixer's main strip says "mute" and "solo" too, up in the mixer.)
        let head = |w: &str| s.texts.iter().filter(|(t, r)| t == w && r.y > capsule.y - 60.0).map(|(_, r)| *r).collect::<Vec<_>>();
        for w in ["mute", "solo", "midi out"] {
            let [r] = head(w)[..] else { panic!("{setup}: {w} once in the head: {:?}", head(w)) };
            assert!(r.x >= right.x && r.y + r.height <= capsule.y, "{setup}: {w} at the top right, over the switch: {r:?}");
        }
        assert!(count(&s, "overrides") == 1, "{setup}");
        // One column: as before (the switch under the head, the toggles on its lines).
        step(&mut look, "msg=insp:two");
        let s = seen(&mut look);
        let [capsule] = s.capsules[..] else { panic!("{setup}: one column: the switch") };
        let mute = s.texts.iter().filter(|(t, r)| t == "mute" && r.y > capsule.y - 80.0).map(|(_, r)| *r).next().unwrap_or_else(|| panic!("{setup}"));
        assert!(mute.y + mute.height < capsule.y && count(&s, "midi out") == 1, "{setup}: one column unchanged");
    }
}

#[test]
fn main_has_no_switch_its_inserts_show_and_its_aux_sends_stay_reachable() {
    for two in [false, true] {
        let Some(mut look) = window("1440x900") else {
            eprintln!("no GPU: skipped");
            return;
        };
        if two {
            step(&mut look, "msg=insp:two");
        }
        let _ = look.app.update(Message::Insp(InspMsg::Tab(InspTab::Sound)));
        step(&mut look, "msg=tab:main");
        let s = seen(&mut look);
        assert_eq!(look.app.tab(), Channel::Main);
        assert!(count(&s, "INSTRUMENT") == 0 && count(&s, "FX") == 0 && s.bands.is_empty(), "two {two}: no switch");
        for (w, n) in [("inserts", 1), ("mastering preview", 1), ("add fx", 2), ("aux sends", 1), ("aux 1", 1), ("aux 2", 1)] {
            assert_eq!(count(&s, w), n, "two {two}: {w}");
        }
        if two {
            let ins = *find(&s, "inserts").unwrap_or_else(|| panic!("inserts"));
            assert!(ins.x < find(&s, "aux sends").map_or(0.0, |r| r.x), "the inserts left, the aux sends right");
        }
    }
}

/// The synth's parameter a press at `(x, y)` takes hold of, if any of `ids`.
fn pressed(look: &mut Look, x: f32, y: f32, ids: &[&'static str]) -> Option<&'static str> {
    let m = format!("{:?}", look.press_messages(iced::Point::new(x, y)));
    look.settle(&[iced::Event::Mouse(iced::mouse::Event::ButtonReleased(iced::mouse::Button::Left))]);
    ids.iter().copied().find(|id| m.contains(&format!("\"{id}\"")))
}

#[test]
fn the_synths_rows_glide_and_vel_flank_its_pads_voice_over_the_waves_level_by_mix() {
    let Some(mut look) = window("1440x1100") else {
        eprintln!("no GPU: skipped");
        return;
    };
    step(&mut look, "msg=inspect:i0");
    let _ = look.app.update(Message::Insp(InspMsg::Tab(InspTab::Sound)));
    let s = seen(&mut look);
    let top = |w: &str| s.texts.iter().filter(|(t, _)| t == w).map(|(_, r)| *r).min_by(|a, b| a.y.total_cmp(&b.y)).unwrap_or_else(|| panic!("{w}"));
    let (filter, env) = (top("filter"), top("filter env"));
    let side = look.app.pad_side(true);
    let pad_mid = filter.y + crate::ui::pads::CAPTION_H + crate::ui::pads::CELL_GAP + side / 2.0;
    // Left of the filter pad: glide; right of the envelope's: velocity (as tg-basics' row).
    let all = ["glide", "velocity", "osc_mix", "level", "osc2_detune", "osc2_semitones"];
    let left = (1..40).find_map(|k| pressed(&mut look, filter.x - 2.0 * k as f32, pad_mid, &all));
    let right = (1..40).find_map(|k| pressed(&mut look, env.x + side + 2.0 * k as f32, pad_mid, &all));
    assert_eq!((left, right), (Some("glide"), Some("velocity")), "glide · filter · filter env · vel");
    // The voice switch under the oscillators' heading, over their waves (labelled 1 and 2), no
    // section of its own.
    let (poly, osc, envs) = (top("poly"), top("oscillators"), top("envelopes"));
    let one = s.texts.iter().filter(|(t, r)| t == "1" && r.y > osc.y && r.y < envs.y).map(|(_, r)| *r).next().unwrap_or_else(|| panic!("the first wave's label"));
    assert!(filter.y < osc.y && osc.y + osc.height <= poly.y && poly.y + poly.height <= one.y, "the voice over the waves: {osc:?} {poly:?} {one:?}");
    assert_eq!(count(&s, "voice"), 0, "no voice section");
    // Along the oscillators' faders: pitch, detune, mix, then level.
    let x0 = look.app.view.window_w - crate::ui::theme::OUTER - look.app.view.pane_w;
    let order = [40.0, 60.0, 80.0].map(|d| osc.y + d).into_iter().find_map(|y| {
        let mut seen: Vec<&str> = Vec::new();
        for k in 0..((look.app.view.pane_w / 4.0) as usize) {
            if let Some(id) = pressed(&mut look, x0 + 4.0 * k as f32, y, &all)
                && seen.last() != Some(&id)
            {
                seen.push(id);
            }
        }
        (seen.len() >= 4).then_some(seen)
    });
    assert_eq!(order, Some(vec!["osc2_semitones", "osc2_detune", "osc_mix", "level"]), "level next to mix");
}

/// In the window: a tab is a target over all of it, from the panel's edge to the crossing.
#[test]
fn each_tab_is_a_target_over_its_whole_area() {
    use crate::ui::section_tabs::HEIGHT;
    let Some(mut look) = window(LOW) else {
        eprintln!("no GPU: skipped");
        return;
    };
    for two in [false, true] {
        let ends = |look: &mut Look| {
            if two {
                insp(&mut look.app, InspMsg::Columns(true));
            }
            let s = seen(look);
            let (l, r) = (*find(&s, "INSTRUMENT").unwrap_or_else(|| panic!("INSTRUMENT")), *find(&s, "FX").unwrap_or_else(|| panic!("FX")));
            let x0 = look.app.view.window_w - crate::ui::theme::OUTER - look.app.view.pane_w;
            (l, r, x0, x0 + look.app.view.pane_w)
        };
        let (l, r, x0, x1) = ends(&mut look);
        // (The panel's own edge, a drag's, takes the first points.)
        let mid = if two { (x0 + x1) / 2.0 } else { (l.center_x() + r.center_x()) / 2.0 };
        for (x, y) in [(x0 + 12.0, 0.0), (l.center_x(), HEIGHT / 2.0 - 2.0), (mid - 14.0, 0.0)] {
            ends(&mut look);
            insp(&mut look.app, InspMsg::Tab(InspTab::Fx));
            look.settle(&[]);
            step(&mut look, &format!("click={x},{}", l.center_y() + y));
            assert_eq!(look.app.insp_rest(), Rest::Left, "two {two}: the left tab at {x}");
        }
        for (x, y) in [(mid + 14.0, 0.0), (r.center_x(), 2.0 - HEIGHT / 2.0), (x1 - 12.0, 0.0)] {
            ends(&mut look);
            insp(&mut look.app, InspMsg::Tab(InspTab::Sound));
            look.settle(&[]);
            step(&mut look, &format!("click={x},{}", l.center_y() + y));
            assert_eq!(look.app.insp_rest(), Rest::Right, "two {two}: the right tab at {x}");
        }
    }
}

// ---- sound over fx, and the fx tab's round of folds ------------------------------------------

/// Too low for sound and fx one over the other; high enough for both, their effects folded.
const LOW: &str = "1440x640";
const HIGH: &str = "1440x1500";

/// The inspected channel's effects: open or not.
fn folds(a: &Tangents) -> Vec<bool> {
    a.chain_shown(a.tab()).iter().map(|f| a.fx_shown_open(a.tab(), f.slot)).collect()
}

#[test]
fn a_high_panel_has_sound_over_fx_until_they_do_not_fit() {
    let Some(mut look) = window(LOW) else {
        eprintln!("no GPU: skipped");
        return;
    };
    for fx in ["tg-space", "tg-dub", "tg-chop"] {
        step(&mut look, &format!("msg=add-fx:i0:{fx}"));
    }
    step(&mut look, "msg=inspect:i0");
    look.app.view.fx_open.clear();
    let shows = |look: &mut Look| {
        let s = seen(look);
        (count(&s, "oscillators") == 1, count(&s, "tg-dub") == 1)
    };
    insp(&mut look.app, InspMsg::Tab(InspTab::Sound));
    assert_eq!(shows(&mut look), (true, false), "low: the tab's alone");
    step(&mut look, &format!("size={HIGH}"));
    assert_eq!(shows(&mut look), (true, true), "high: both");
    let s = seen(&mut look);
    let y = |w: &str| find(&s, w).unwrap_or_else(|| panic!("{w}")).center_y();
    assert!(y("INSTRUMENT") < y("oscillators") && y("oscillators") < y("FX") && y("FX") < y("tg-dub"), "each under its own head");
    // The fx's head: all folded already, so all open; they do not fit then: the tabs, on fx (the
    // side the press was in).
    let fx = *find(&s, "FX").unwrap_or_else(|| panic!("FX"));
    step(&mut look, &format!("click={},{}", fx.center_x() - 80.0, fx.center_y()));
    assert_eq!(folds(&look.app), [true; 3]);
    assert_eq!((shows(&mut look), look.app.view.insp_tab), ((false, true), InspTab::Fx));
    let s = seen(&mut look);
    let (l, r) = row_centres(&s, "INSTRUMENT", "FX").unwrap_or_else(|| panic!("the tabs in one row"));
    assert!(l < r);
    // Back as they were: both again.
    let fx = *find(&s, "FX").unwrap_or_else(|| panic!("FX"));
    step(&mut look, &format!("click={},{}", fx.center_x(), fx.center_y()));
    assert_eq!(folds(&look.app), [false; 3]);
    assert_eq!(shows(&mut look), (true, true));
    // Main has its own two, and no tabs.
    step(&mut look, "msg=tab:main");
    let s = seen(&mut look);
    assert_eq!((count(&s, "FX"), count(&s, "inserts"), count(&s, "aux sends")), (0, 1, 1));
}

/// In the window: the sections stay as they stand while a press is held, whatever the heights.
#[test]
fn a_held_press_keeps_both_sections_in_their_places() {
    let Some(mut look) = window(HIGH) else {
        eprintln!("no GPU: skipped");
        return;
    };
    for fx in ["tg-space", "tg-dub", "tg-chop"] {
        step(&mut look, &format!("msg=add-fx:i0:{fx}"));
    }
    step(&mut look, "msg=inspect:i0");
    look.app.view.fx_open.clear();
    let both = |look: &mut Look| {
        let s = seen(look);
        count(&s, "oscillators") == 1 && count(&s, "tg-dub") == 1
    };
    assert!(both(&mut look));
    let at = seen(&mut look);
    let fx = *find(&at, "add fx").unwrap_or_else(|| panic!("add fx"));
    let _ = look.press_messages(iced::Point::new(fx.center_x(), fx.center_y()));
    look.app.view.fx_open = look.app.chain_shown(Channel::Inst(0)).iter().map(|f| f.slot).collect();
    assert!(both(&mut look), "held: as they stood");
    look.release_away();
    assert!(!both(&mut look), "let go: the tabs");
}

/// The fx tab clicked while it shows: all folded, all open, as before (tg-basics, kept with the
/// project, too); a click that comes from the other tab only shows it.
#[test]
fn the_fx_tab_clicked_again_goes_round_its_effects_folds() {
    let mut a = laid_out(1600.0);
    for fx in ["tg-basics", "tg-space", "tg-dub"] {
        let _ = a.update(Message::Mix(MixMsg::AddFx(fx.into())));
    }
    insp(&mut a, InspMsg::Tab(InspTab::Sound));
    let was = folds(&a);
    assert!(was.contains(&true) && was.contains(&false), "{was:?}");
    insp(&mut a, InspMsg::Show(InspTab::Fx));
    assert_eq!(folds(&a), was, "shown, no more");
    let (none, all) = (vec![false; was.len()], vec![true; was.len()]);
    for want in [&none, &all, &was, &none, &all] {
        insp(&mut a, InspMsg::Show(InspTab::Fx));
        assert_eq!(&folds(&a), want);
    }
    // One folded by hand leaves the others open.
    let slot = a.chain_shown(a.tab())[1].slot;
    let _ = a.update(Message::Mix(MixMsg::Expand(slot)));
    assert_eq!(folds(&a).iter().filter(|o| **o).count(), was.len() - 1);
}

/// A project from when the voice was a row of its own: its hotspot is the oscillators' (once),
/// its fold dropped.
#[test]
fn an_old_voice_hotspot_is_the_oscillators() {
    use crate::app::hotspots::{RowKind, row_key};
    let mut a = laid_out(1600.0);
    let chan = a.chan_key(Channel::Inst(0));
    let osc = row_key(&chan, &RowKind::Osc);
    for old in [vec![format!("{chan}:synth.out")], vec![osc.clone(), format!("{chan}:synth.out")]] {
        a.projects.edit_rows(|hot, rows, _| (*hot, *rows) = (old.clone(), std::iter::once(format!("{chan}:synth.out")).collect()));
        a.prune_rows();
        assert_eq!((&a.projects.meta.hotspots, a.projects.meta.rows_folded.len()), (&vec![osc.clone()], 0));
    }
}
