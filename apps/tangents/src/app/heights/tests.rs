use super::*;
use crate::app::Projects;
use crate::model::project::Store;

fn app(root: &std::path::Path) -> Tangents {
    let (studio, projects, _) = Projects::boot(Some(Store::new(root.to_path_buf())));
    Tangents::with(studio, projects)
}

fn drag(a: &mut Tangents, t: TrackId, steps: &[f32]) {
    for dy in steps {
        let _ = a.update(Message::TrackHeight(t.0, HeightMsg::Drag(*dy)));
    }
    let _ = a.update(Message::TrackHeight(t.0, HeightMsg::End));
}

#[test]
fn a_drag_resizes_a_drum_track_and_its_rows_follow() {
    let root = crate::tempdir::TempDir::new("heights-drums");
    let mut a = app(&root);
    let t = a.studio.base_drums;
    let n = a.drum_rows(t).len() as f32;
    let before = a.track_h(t);
    assert_eq!(before, n * a.drum_row_h(), "the zoom's rows at first");
    let undo = a.studio.engine.can_undo();
    drag(&mut a, t, &[-10.0, -10.0, 20.0 - n * 2.0]);
    assert_eq!(a.track_h(t), before + n * 2.0, "followed the pointer");
    assert_eq!(a.drum_row_h_of(t), a.drum_row_h() + 2.0, "the rows scale");
    assert!(a.view.resizing.is_none(), "over");
    assert_eq!(a.studio.engine.can_undo(), undo, "not an undo step");
    // The zoom moves the others, not this one.
    let _ = a.update(Message::ZoomV(0.0));
    assert_eq!(a.track_h(t), before + n * 2.0);
}

#[test]
fn heights_are_clamped_per_kind() {
    let root = crate::tempdir::TempDir::new("heights-clamp");
    let mut a = app(&root);
    let t = a.studio.base_drums;
    let n = a.drum_rows(t).len() as f32;
    drag(&mut a, t, &[10_000.0]);
    assert_eq!(a.track_h(t), n * DRUM_ROW_MIN);
    drag(&mut a, t, &[-10_000.0]);
    assert_eq!(a.track_h(t), n * DRUM_ROW_MAX);
    // Back down at once from past the most: it follows the pointer from where it was let go.
    let _ = a.update(Message::AddRollTrack);
    let r = a.studio.roll_tracks()[0].track;
    drag(&mut a, r, &[10_000.0]);
    assert_eq!(a.roll_body_h(r), ROLL_MIN);
    drag(&mut a, r, &[-10_000.0]);
    assert_eq!(a.roll_body_h(r), ROLL_MAX);
    let _ = a.update(Message::AddAudio);
    let au = a.audio[0].track;
    drag(&mut a, au, &[10_000.0]);
    assert_eq!(a.audio_body_h(au), AUDIO_MIN);
    drag(&mut a, au, &[-10_000.0]);
    assert_eq!(a.audio_body_h(au), AUDIO_MAX);
}

#[test]
fn a_double_click_gives_the_track_its_own_height_back() {
    let root = crate::tempdir::TempDir::new("heights-reset");
    let mut a = app(&root);
    let _ = a.update(Message::AddAudio);
    let t = a.audio[0].track;
    let own = a.audio_body_h(t);
    drag(&mut a, t, &[-50.0]);
    assert_eq!(a.audio_body_h(t), own + 50.0);
    // Its first click folded it at once; the second press undoes that and gives the height back.
    a.toggle_fold(true, t.0);
    assert!(a.audio_folded(t.0));
    let _ = a.update(Message::TrackHeight(t.0, HeightMsg::Double));
    assert_eq!(a.audio_body_h(t), own);
    assert!(!a.audio_folded(t.0), "open, as before the double click");
    assert!(a.projects.meta.heights.is_empty());
}

#[test]
fn a_folded_track_dragged_opens_from_its_least_height() {
    let root = crate::tempdir::TempDir::new("heights-folded");
    let mut a = app(&root);
    let _ = a.update(Message::AddRollTrack);
    let t = a.studio.roll_tracks()[0].track;
    let _ = a.update(Message::OnRoll(t.0, super::super::roll_tracks::RollMsg::Fold));
    assert!(a.rolls_ui.folded.contains(&t.0));
    drag(&mut a, t, &[-20.0]);
    assert!(!a.rolls_ui.folded.contains(&t.0), "opened");
    assert_eq!(a.roll_body_h(t), ROLL_MIN + 20.0);
    // Folded again, it keeps its height for when it opens.
    let _ = a.update(Message::OnRoll(t.0, super::super::roll_tracks::RollMsg::Fold));
    assert_eq!(a.track_h(t), OVERVIEW_H);
    let _ = a.update(Message::OnRoll(t.0, super::super::roll_tracks::RollMsg::Fold));
    assert_eq!(a.roll_body_h(t), ROLL_MIN + 20.0);
}

#[test]
fn heights_are_kept_in_the_tangents_file_and_old_files_open_as_they_were() {
    let root = crate::tempdir::TempDir::new("heights-kept");
    let mut a = app(&root);
    let t = a.studio.base_drums;
    let own = a.track_h(t);
    drag(&mut a, t, &[-56.0]);
    a.projects.save(&mut a.studio).unwrap();
    let b = app(&root);
    assert_eq!(b.track_h(t), own + 56.0, "reopened as it was");
    // An older file: no heights, every track its own.
    let mut v = serde_json::to_value(&b.projects.meta).unwrap();
    v.as_object_mut().unwrap().remove("heights");
    let old: crate::model::project::ProjectFile = serde_json::from_value(v).unwrap();
    assert!(old.heights.is_empty());
    // And none written while there are none.
    let mut c = app(&root);
    c.toggle_fold(false, t.0);
    let _ = c.update(Message::TrackHeight(t.0, HeightMsg::Double));
    assert!(!c.drum_folded(t.0));
    assert!(!serde_json::to_string(&c.projects.meta).unwrap().contains("\"heights\""));
}

#[test]
fn fit_leaves_heights_set_by_hand_alone() {
    let root = crate::tempdir::TempDir::new("heights-fit");
    let mut a = app(&root);
    a.editors_h.set(900.0);
    let _ = a.update(Message::AddAudio);
    let (d, au) = (a.studio.base_drums, a.audio[0].track);
    drag(&mut a, d, &[-30.0]);
    drag(&mut a, au, &[-40.0]);
    let (hd, ha) = (a.track_h(d), a.track_h(au));
    let _ = a.update(Message::ZoomFit);
    assert_eq!((a.track_h(d), a.track_h(au)), (hd, ha));
}

#[test]
fn the_look_step_sets_a_tracks_height_by_its_place() {
    let root = crate::tempdir::TempDir::new("heights-look");
    let mut a = app(&root);
    let last = a.lane_tracks().len() - 1;
    assert!(crate::app::look_step(&mut a, &format!("height:{last}:400")));
    let t = a.lane_tracks()[last];
    assert_eq!(a.projects.height_of(t), Some(400.0));
    assert!(!crate::app::look_step(&mut a, "height:99:400"));
}

/// Through the window's real widgets (the offscreen `look` harness).
mod window {
    use super::*;
    use crate::look::Look;
    use iced::{Event, Point, mouse};

    const PRESS: Event = Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left));
    const RELEASE: Event = Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left));

    fn to(look: &mut Look, p: Point) {
        look.step(&format!("move={},{}", p.x, p.y)).unwrap();
    }

    /// The app offscreen, and where the default drum track's handle is in the window.
    fn window() -> Option<(Look, Point)> {
        let mut look = Look::new(Tangents::boot(None)).ok()?;
        look.settle(&[]);
        let at = handle(&mut look).expect("the default drum track's handle");
        Some((look, at))
    }

    /// Where the default drum track's handle is in the window now.
    fn handle(look: &mut Look) -> Option<Point> {
        let top = grid_top(look)?;
        let y = top.y - HEADER_H / 2.0;
        // Along the header from the grid's left edge, for the resize cursor.
        let x = (0..60).map(|k| top.x - 40.0 + k as f32 * 5.0).find(|x| {
            to(look, Point::new(*x, y));
            look.interaction() == Some(mouse::Interaction::ResizingVertically)
        })?;
        Some(Point::new(x + 4.0, y))
    }

    /// Where the default drum grid's top left corner is in the window now (above the tracks'
    /// area, scrolled out of it, too): a press on it says.
    fn grid_top(look: &mut Look) -> Option<Point> {
        let t = look.app.studio.base_drums;
        (0..30).map(|k| Point::new(700.0, 880.0 - k as f32 * 20.0)).find_map(|probe| {
            let top = look.press_messages(probe).into_iter().find_map(|m| match m {
                Message::OnDrums(x, m) if x == t.0 => match *m {
                    Message::Drums(crate::ui::drums::DrumInput::Press { at, .. }) => Some(Point::new(probe.x - at.x, probe.y - at.y)),
                    _ => None,
                },
                _ => None,
            });
            look.settle(&[RELEASE]);
            top
        })
    }

    /// The double click's time passes (a click held back is passed on).
    fn wait_double(look: &mut Look) {
        std::thread::sleep(crate::ui::drag_value::DOUBLE + std::time::Duration::from_millis(20));
        look.settle(&[]);
    }

    fn drag(look: &mut Look, from: Point, dy: f32) {
        to(look, from);
        look.settle(&[PRESS]);
        for k in 1..=6 {
            to(look, Point::new(from.x, from.y + dy * k as f32 / 6.0));
        }
        look.settle(&[RELEASE]);
    }

    #[test]
    fn the_handle_drags_at_the_first_press_and_a_click_still_folds() {
        let Some((mut look, at)) = window() else {
            eprintln!("no GPU: heights window test skipped");
            return;
        };
        let t = look.app.studio.base_drums;
        let before = look.app.track_h(t);
        drag(&mut look, at, -42.0);
        assert_eq!(look.app.track_h(t), before + 42.0, "resized by the first drag");
        assert!(!look.app.view.folded_drums.contains(&t.0), "a drag does not fold");
        assert!(look.app.view.resizing.is_none(), "its release came through");
        // A tremble within the slop is a click: it folds, the height stays.
        let at = handle(&mut look).expect("the handle");
        to(&mut look, at);
        look.settle(&[PRESS]);
        to(&mut look, Point::new(at.x + 2.0, at.y + 3.0));
        look.settle(&[RELEASE]);
        assert!(look.app.view.folded_drums.contains(&t.0), "folded by the click, at once");
        wait_double(&mut look);
        assert!(look.app.view.folded_drums.contains(&t.0), "and nothing more once a double click's time is over");
        assert_eq!(look.app.projects.height_of(t).map(|h| h.round()), Some((before + 42.0).round()));
    }

    /// A single click on the chevron folds the track in the very update that delivers it: the
    /// press and release in one batch of events make the fold's message (no time passes, no
    /// frame is waited for), and the next frame lays the folded track out.
    #[test]
    fn a_single_chevron_click_folds_in_the_same_update() {
        let Some((mut look, at)) = window() else { return };
        let t = look.app.studio.base_drums;
        let open_h = look.app.track_h(t);
        let started = std::time::Instant::now();
        let msgs = look.click_messages(at);
        let made = started.elapsed();
        assert!(
            msgs.iter().any(|m| matches!(m, Message::OnDrums(x, m) if *x == t.0 && matches!(**m, Message::ToggleDrums))),
            "the fold is made by the click itself: {msgs:?}"
        );
        for m in msgs {
            let _ = look.app.update(m);
        }
        assert!(look.app.view.folded_drums.contains(&t.0), "folded in the same update");
        assert!(look.app.track_h(t) < open_h, "and laid out folded");
        // What it costs: the frame that draws the folded track, and the frames until the window
        // is at rest again (no animation runs after a fold).
        let drawn = std::time::Instant::now();
        look.draw();
        let frame = drawn.elapsed();
        let mut frames = 0;
        while frames < 20 && look.after_redraw(std::time::Instant::now()).0.is_some() {
            frames += 1;
        }
        eprintln!("chevron click: messages in {made:?}, the folded frame drawn in {frame:?}, {frames} more frames asked for");
        assert!(frames <= 2, "no animation after a fold ({frames} frames)");
    }

    #[test]
    fn a_double_click_on_the_handle_gives_the_height_back_and_leaves_the_fold() {
        let Some((mut look, at)) = window() else { return };
        let t = look.app.studio.base_drums;
        let own = look.app.track_h(t);
        drag(&mut look, at, -30.0);
        assert_eq!(look.app.track_h(t), own + 30.0);
        let at = handle(&mut look).expect("the handle");
        to(&mut look, at);
        look.settle(&[PRESS]);
        look.settle(&[RELEASE]);
        assert!(look.app.view.folded_drums.contains(&t.0), "the first click folds at once");
        // The second press, where the first was (the folded header may have moved from under
        // it): the double click's, and nothing else of it reaches the app.
        let second = look.press_messages(at);
        let double = |m: &Message| matches!(m, Message::TrackHeight(x, HeightMsg::Double) if *x == t.0);
        let ours = |m: &Message| double(m) || matches!(m, Message::OnDrums(_, inner) if double(inner));
        assert!(second.iter().any(ours), "{second:?}");
        assert!(second.iter().all(|m| ours(m) || matches!(m, Message::Quick(_))), "only the double click: {second:?}");
        for m in second {
            let _ = look.app.update(m);
        }
        look.settle(&[RELEASE]);
        wait_double(&mut look);
        assert_eq!(look.app.projects.height_of(t), None, "its own height again");
        assert!(!look.app.view.folded_drums.contains(&t.0), "a double click does not fold");
        assert_eq!(look.app.track_h(t), own);
    }

    /// The header follows the pointer and the track's bottom stays where it was: in a window
    /// the tracks fit (they sit on its bottom) and in one where their area scrolls.
    #[test]
    fn a_dragged_header_follows_the_pointer_and_the_tracks_bottom_stays() {
        let mut scrolled = Vec::new();
        for size in ["1440x900", "1440x560"] {
            let Some((mut look, _)) = window() else {
                eprintln!("no GPU: heights window test skipped");
                return;
            };
            look.step(&format!("size={size}")).unwrap();
            look.settle(&[]);
            let t = look.app.studio.base_drums;
            let h = look.app.track_h(t);
            let at = handle(&mut look).expect("the handle");
            let top = grid_top(&mut look).expect("the grid").y;
            scrolled.push(look.app.lanes_scroll.get());
            drag(&mut look, at, -30.0);
            look.settle(&[]);
            assert_eq!(look.app.track_h(t), h + 30.0, "{size}: up is taller");
            let now = grid_top(&mut look).expect("the grid").y;
            assert!((now - (top - 30.0)).abs() <= 1.0, "{size}: the header followed the pointer ({top} → {now})");
            assert!((now + h + 30.0 - (top + h)).abs() <= 1.0, "{size}: the bottom stayed");
        }
        assert_eq!(scrolled, vec![false, true], "one window of each kind");
    }

    #[test]
    fn a_drag_that_makes_the_tracks_scroll_goes_on_to_its_release() {
        let Some((mut look, at)) = window() else { return };
        let t = look.app.studio.base_drums;
        let n = look.app.drum_rows(t).len() as f32;
        // Far up: the tracks would outgrow their room on the way; with nothing else to fold
        // and the canvas at its least, the track grows no further than the room (see
        // `fit_lanes`).
        drag(&mut look, at, -2000.0);
        let room = look.app.lanes_room(look.app.editors_h.get());
        let most = (n * DRUM_ROW_MAX).min(room - crate::model::drums::HEADER_H - crate::app::auto_strip::FOLD_H);
        assert!((look.app.track_h(t) - most).abs() <= n, "as tall as there is room for ({} of {most})", look.app.track_h(t));
        assert!(look.app.view.resizing.is_none(), "the release came through");
        // And back down, at the first try again.
        look.settle(&[]);
        let at = handle(&mut look).expect("the handle");
        drag(&mut look, at, 2000.0);
        assert_eq!(look.app.track_h(t), n * DRUM_ROW_MIN);
        assert!(look.app.view.resizing.is_none());
    }
}
