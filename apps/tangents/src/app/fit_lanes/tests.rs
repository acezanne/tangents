use super::*;
use crate::app::heights::HeightMsg;
use crate::app::{Message, Projects};
use crate::model::project::Store;

fn app(root: &std::path::Path) -> Tangents {
    let (studio, projects, _) = Projects::boot(Some(Store::new(root.to_path_buf())));
    Tangents::with(studio, projects)
}

/// Whether track `t` shows folded.
fn folded(a: &Tangents, t: TrackId) -> bool {
    a.lane_kind(t).is_some_and(|k| a.shows_folded(t.0, k))
}

/// An alt-click on a handle: that track open, every other one folded, no undo step.
#[test]
fn an_alt_click_opens_the_track_alone() {
    let root = crate::tempdir::TempDir::new("fit-solo");
    let mut a = app(&root);
    let _ = a.update(Message::AddRollTrack);
    let _ = a.update(Message::AddAudio);
    let _ = a.update(Message::AddDrumTrack);
    let r = a.studio.roll_tracks()[0].track;
    let _ = a.update(Message::OnRoll(r.0, crate::app::roll_tracks::RollMsg::Fold));
    assert!(folded(&a, r));
    let undo = a.studio.engine.undo_history();
    let _ = a.update(Message::TrackHeight(r.0, HeightMsg::Solo));
    let lanes = a.lane_tracks();
    assert!(lanes.len() >= 4);
    for t in &lanes {
        assert_eq!(folded(&a, *t), *t != r, "{t:?}");
    }
    // Again, while it is open: it stays open.
    let _ = a.update(Message::TrackHeight(r.0, HeightMsg::Solo));
    assert!(!folded(&a, r));
    assert_eq!(a.studio.engine.undo_history(), undo, "no undo step");
}

/// The least recently touched track folds first; never the one touched last.
#[test]
fn the_least_recently_touched_track_folds_first() {
    let root = crate::tempdir::TempDir::new("fit-recency");
    let mut a = app(&root);
    let _ = a.update(Message::AddRollTrack);
    let _ = a.update(Message::AddAudio);
    let (d, r, au) = (a.studio.base_drums, a.studio.roll_tracks()[0].track, a.audio[0].track);
    // The drum track touched last (resized).
    let _ = a.update(Message::TrackHeight(d.0, HeightMsg::Drag(-4.0)));
    let _ = a.update(Message::TrackHeight(d.0, HeightMsg::End));
    let order: Vec<u64> = a.lane_fit.touched.clone();
    assert_eq!(order.last(), Some(&d.0));
    // Room for just less than all of them: one folds, the least recently touched of the others.
    let room = a.lanes_natural_h() - 1.0;
    let h = room + (a.editor_floor(0.0) + a.key_panel_h() + a.chords_h() + a.canvas_lane_h());
    a.editors_h.set(h);
    assert!((a.lanes_room(h) - room).abs() < 0.01);
    let _ = a.update(Message::Tick(std::time::Instant::now()));
    let first = [r, au].into_iter().min_by_key(|t| order.iter().position(|x| *x == t.0)).unwrap();
    assert!(folded(&a, first), "the least recently touched folded");
    assert!(!folded(&a, d), "not the one touched last");
    assert_eq!([r, au, d].iter().filter(|t| folded(&a, **t)).count(), 1, "only as many as needed");
    // Room again: nothing opens by itself.
    a.editors_h.set(h + 2000.0);
    let _ = a.update(Message::Tick(std::time::Instant::now()));
    assert!(folded(&a, first));
}

/// Through the window's real widgets (the offscreen `look` harness), at two window sizes.
mod window {
    use super::*;
    use crate::look::Look;
    use iced::{Event, Point, keyboard, mouse};

    const PRESS: Event = Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left));
    const RELEASE: Event = Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left));
    const SIZES: [&str; 2] = ["1440x900", "960x640"];

    fn size_h(size: &str) -> f32 {
        size.split_once('x').and_then(|(_, h)| h.parse().ok()).unwrap_or(900.0)
    }

    fn window(size: &str) -> Option<Look> {
        let mut look = Look::new(Tangents::boot(None)).ok()?;
        look.step(&format!("size={size}")).unwrap();
        look.settle(&[]);
        Some(look)
    }

    fn to(look: &mut Look, p: Point) {
        look.step(&format!("move={},{}", p.x, p.y)).unwrap();
    }

    /// The canvas' height now, and the degrees it shows.
    fn canvas(look: &Look) -> (f32, (f64, f64)) {
        let h = look.app.view.roll_size.height;
        (h, look.app.canvas_span(h))
    }

    fn add(look: &mut Look, k: usize) {
        let m = match k % 3 {
            0 => Message::AddRollTrack,
            1 => Message::AddAudio,
            _ => Message::AddDrumTrack,
        };
        let _ = look.app.update(m);
        look.settle(&[]);
        look.settle(&[]);
    }

    /// Tracks added one by one: the canvas gives way first, showing the same pitches; then the
    /// least recently touched tracks fold (never the one just added); the tracks never scroll
    /// until everything else is folded; the canvas never under its least; no undo steps but
    /// the adds'.
    #[test]
    fn added_tracks_shrink_the_canvas_then_fold_the_oldest_and_never_scroll() {
        for size in SIZES {
            let Some(mut look) = window(size) else {
                eprintln!("no GPU: fit window test skipped");
                return;
            };
            assert_eq!(look.app.view.editor, crate::state::Editor::Canvas);
            let mut shrank = false;
            let mut folds_before_min = 0;
            for k in 0..9 {
                let (h0, span0) = canvas(&look);
                let all = look.app.lane_tracks();
                let was: Vec<TrackId> = all.iter().copied().filter(|t| !folded(&look.app, *t)).collect();
                add(&mut look, k);
                let (h1, span1) = canvas(&look);
                let lanes = look.app.lane_tracks();
                let new = *lanes.iter().find(|t| !all.contains(t)).expect("a track added");
                assert!(!folded(&look.app, new), "{size} #{k}: the track just added stays open");
                assert!(h1 >= CANVAS_MIN_H - 0.5, "{size} #{k}: the canvas at least its least ({h1})");
                if (h1 - h0).abs() > 0.5 {
                    shrank |= h1 < h0;
                    assert!(
                        (span1.0 - span0.0).abs() < 0.01 && (span1.1 - span0.1).abs() < 0.01,
                        "{size} #{k}: the same pitches show ({span0:?} at {h0} → {span1:?} at {h1})"
                    );
                }
                let newly: Vec<TrackId> = was.iter().copied().filter(|t| folded(&look.app, *t)).collect();
                if !newly.is_empty() {
                    // Folded only when the canvas at its least could not make the room.
                    let added = look.app.track_h(new) + crate::model::drums::HEADER_H;
                    assert!(h0 - CANVAS_MIN_H < added, "{size} #{k}: folded too soon ({h0}, {added})");
                    folds_before_min += 1;
                }
                let others_open = lanes.iter().any(|t| *t != new && !folded(&look.app, *t));
                if look.app.lanes_scroll.get() {
                    assert!(!others_open && h1 <= CANVAS_MIN_H + 0.5, "{size} #{k}: a scrollbar only as the last resort");
                }
            }
            assert!(shrank, "{size}: the canvas gave way");
            assert!(look.app.lane_tracks().iter().filter(|t| folded(&look.app, **t)).count() > 0, "{size}: tracks folded");
            eprintln!("{size}: {folds_before_min} adds folded tracks");
            // No undo steps but the adds'.
            let mut b = Tangents::boot(None);
            for k in 0..9 {
                let _ = b.update(match k % 3 {
                    0 => Message::AddRollTrack,
                    1 => Message::AddAudio,
                    _ => Message::AddDrumTrack,
                });
            }
            assert_eq!(look.app.studio.engine.undo_history(), b.studio.engine.undo_history(), "{size}: no undo steps");
        }
    }

    /// Where the default drum track's handle is in the window (the last track, at the bottom).
    fn handle(look: &mut Look, size: &str) -> Option<Point> {
        let t = look.app.studio.base_drums;
        let h = size_h(size);
        let w = size.split_once('x').and_then(|(w, _)| w.parse::<f32>().ok()).unwrap_or(1440.0);
        let top = (0..60).flat_map(|k| [0.45, 0.6].map(|f| Point::new(w * f, h - 4.0 - k as f32 * 10.0))).find_map(|probe| {
            let top = look.press_messages(probe).into_iter().find_map(|m| match m {
                Message::OnDrums(x, m) if x == t.0 => match *m {
                    Message::Drums(crate::ui::drums::DrumInput::Press { at, .. }) => Some(Point::new(probe.x - at.x, probe.y - at.y)),
                    _ => None,
                },
                _ => None,
            });
            look.settle(&[RELEASE]);
            top
        });
        let top = top?;
        let y = top.y - crate::model::drums::HEADER_H / 2.0;
        let x = (0..60).map(|k| top.x - 40.0 + k as f32 * 5.0).find(|x| {
            to(look, Point::new(*x, y));
            look.interaction() == Some(mouse::Interaction::ResizingVertically)
        })?;
        Some(Point::new(x + 4.0, y))
    }

    /// A header dragged taller: the canvas gives way, then the tracks above it fold, never the
    /// dragged one; its bottom stays; no scrollbar; no undo step.
    #[test]
    fn a_header_dragged_taller_makes_room_and_never_folds_itself() {
        for size in SIZES {
            let Some(mut look) = window(size) else { return };
            add(&mut look, 0);
            // Both open, short enough to fit even the small window.
            let (d, r) = (look.app.studio.base_drums, look.app.studio.roll_tracks()[0].track);
            look.app.set_track_height(r, Some(0.0));
            look.app.set_track_height(d, Some(84.0));
            look.app.fold_lane(r, false);
            look.app.fold_lane(d, false);
            look.settle(&[]);
            look.settle(&[]);
            assert!(!folded(&look.app, r) && !folded(&look.app, d), "{size}: both open to begin with");
            assert!(!look.app.lanes_scroll.get(), "{size}: no scrollbar to begin with");
            let undo = look.app.studio.engine.undo_history();
            let at = handle(&mut look, size).unwrap_or_else(|| panic!("{size}: the handle"));
            let bottom = at.y + crate::model::drums::HEADER_H / 2.0 + look.app.track_h(d);
            let (h0, span0) = canvas(&look);
            to(&mut look, at);
            look.settle(&[PRESS]);
            let mut last_h = look.app.track_h(d);
            for k in 1..=30 {
                to(&mut look, Point::new(at.x, at.y - 12.0 * k as f32));
                assert!(!folded(&look.app, d), "{size}: never the dragged track");
                let th = look.app.track_h(d);
                assert!(th >= last_h - 0.01, "{size}: it only grows");
                last_h = th;
                assert!(look.app.view.roll_size.height >= CANVAS_MIN_H - 0.5, "{size}: the canvas at least its least");
            }
            look.settle(&[RELEASE]);
            look.settle(&[]);
            let (h1, span1) = canvas(&look);
            assert!(h1 >= CANVAS_MIN_H - 0.5, "{size}: the canvas at least its least");
            let _ = h0;
            assert!((span1.0 - span0.0).abs() < 0.01 && (span1.1 - span0.1).abs() < 0.01, "{size}: the same pitches show");
            assert!(look.app.lane_tracks().iter().any(|t| folded(&look.app, *t)), "{size}: tracks above folded");
            assert!(!look.app.lanes_scroll.get(), "{size}: no scrollbar");
            assert_eq!(look.app.studio.engine.undo_history(), undo, "{size}: no undo step");
            // Its bottom stayed where it was.
            let now = handle(&mut look, size).expect("the handle");
            let bottom_now = now.y + crate::model::drums::HEADER_H / 2.0 + look.app.track_h(d);
            assert!((bottom_now - bottom).abs() <= 1.5, "{size}: the bottom stayed ({bottom} → {bottom_now})");
        }
    }

    /// Alt-click on a header's fold handle through the widgets.
    #[test]
    fn an_alt_click_on_the_handle_opens_it_alone() {
        let Some(mut look) = window("1440x900") else { return };
        add(&mut look, 0);
        let d = look.app.studio.base_drums;
        assert!(look.app.lane_tracks().iter().all(|t| !folded(&look.app, *t)), "all open to begin with");
        let at = handle(&mut look, "1440x900").expect("the handle");
        to(&mut look, at);
        look.settle(&[Event::Keyboard(keyboard::Event::ModifiersChanged(keyboard::Modifiers::ALT))]);
        look.settle(&[PRESS]);
        look.settle(&[RELEASE]);
        look.settle(&[Event::Keyboard(keyboard::Event::ModifiersChanged(keyboard::Modifiers::empty()))]);
        assert!(!folded(&look.app, d), "opened");
        for t in look.app.lane_tracks().into_iter().filter(|t| *t != d) {
            assert!(folded(&look.app, t), "{t:?} folded");
        }
    }
}
