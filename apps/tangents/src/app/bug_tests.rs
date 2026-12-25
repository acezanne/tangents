//! The bug in the app (see `bug`): its button, drawn over everything, the window under it as
//! usable as ever, no work at all while it is away.

use crate::app::{Message, Tangents};
use crate::look::Look;
use iced::{Point, mouse};
use std::time::Instant;

/// The bug's button and its shell, in a 1440 × 900 window.
const BUTTON: Point = Point::new(41.0, 747.0);
const SHELL: &str = "735,430";

fn look() -> Option<Look> {
    let mut l = Look::new(Tangents::boot(None)).ok()?;
    l.step("scale=1").ok()?;
    l.settle(&[]);
    Some(l)
}

#[test]
fn its_button_brings_it_out_and_puts_it_away() {
    let Some(mut l) = look() else { return };
    assert!(!l.app.bug.out, "away at first");
    l.step(&format!("click={},{}", BUTTON.x, BUTTON.y)).unwrap();
    assert!(l.app.bug.out);
    l.step(&format!("click={},{}", BUTTON.x, BUTTON.y)).unwrap();
    assert!(!l.app.bug.out);
}

#[test]
fn away_it_is_nothing_and_asks_for_nothing() {
    let Some(mut l) = look() else { return };
    assert!(l.app.bug_fore().is_none(), "no widget");
    let (wanted, sent) = l.after_redraw(Instant::now());
    assert!(wanted.is_none() && sent == 0);
    // Out and stopped: still, and drawn without a graphics error.
    let errors = crate::ui::gpu_guard::count();
    let _ = l.app.update(Message::Bug);
    l.settle(&[]);
    let _ = l.pixels();
    let (wanted, sent) = l.after_redraw(Instant::now());
    assert!(wanted.is_none() && sent == 0, "{wanted:?}");
    assert!(l.app.frame_reasons().is_empty() && l.app.busy_reasons().is_empty());
    assert_eq!(crate::ui::gpu_guard::count(), errors);
}

/// A drag and a scroll on the bug are the bug's; beside it, the app's.
#[test]
fn it_takes_the_pointer_only_on_itself() {
    let Some(mut l) = look() else { return };
    let _ = l.app.update(Message::Bug);
    l.settle(&[]);
    let (shapes, zoom, tool) = (l.app.canvas.shapes.len(), l.app.view.canvas_scroll_y, l.app.view.canvas_tool);
    let (_, _, before) = l.pixels();
    l.step(&format!("drag={SHELL},790,440,840,440")).unwrap();
    l.step(&format!("wheel={SHELL},2")).unwrap();
    assert_eq!((l.app.canvas.shapes.len(), l.app.view.canvas_scroll_y), (shapes, zoom), "the canvas under it saw nothing");
    assert_ne!(before, l.pixels().2, "it turned");
    // Beside it, inside the window it is drawn over: the canvas draws, the rail's buttons press.
    l.step("drag=500,220,560,230,600,240").unwrap();
    assert_eq!(l.app.canvas.shapes.len(), shapes + 1, "a stroke beside it");
    l.step("click=41,176").unwrap();
    assert_ne!(l.app.view.canvas_tool, tool);
}

/// Over an open panel too, which keeps working beside it.
#[test]
fn it_stands_over_an_open_panel() {
    let Some(mut l) = look() else { return };
    l.step("msg=projects").unwrap();
    l.step("msg=bug").unwrap();
    l.step("move=735,430").unwrap();
    assert_eq!(l.interaction(), Some(mouse::Interaction::Grab), "the bug's");
    let with = l.pixels().2;
    l.step("msg=bug").unwrap();
    l.step("move=735,430").unwrap();
    assert_ne!(l.interaction(), Some(mouse::Interaction::Grab));
    let (w, _, without) = l.pixels();
    let i = ((430 * w + 735) * 4) as usize;
    assert_ne!(with[i..i + 3], without[i..i + 3], "drawn");
}

/// Its slider: over the button while it is out, clear of the tools and the zoom in the smallest
/// window too; away, nothing of it is there. What it is set to is kept for the next start.
#[test]
fn its_slider_is_there_with_it_and_its_value_is_kept() {
    use crate::app::bug::BugState;
    use crate::model::project::{Prefs, Store};
    let dir = crate::tempdir::TempDir::new("bug-dance");
    let root = dir.to_path_buf();
    let Ok(mut l) = Look::new(Tangents::boot(Some(Store::new(root.clone())))) else { return };
    l.step("scale=1").unwrap();
    l.settle(&[]);
    let on = |l: &mut Look, y: f32| {
        let m = l.press_messages(Point::new(BUTTON.x, y));
        l.step("release=").unwrap();
        m.iter().any(|m| matches!(m, Message::BugDance(_)))
    };
    let middle = BUTTON.y - 14.0 - 8.0 - 28.0;
    assert!(!on(&mut l, middle) && l.app.bug_slider().is_none(), "away: no slider");
    let _ = l.app.update(Message::Bug);
    l.settle(&[]);
    assert!(on(&mut l, middle), "out: over the button");
    l.step(&format!("click={},{}", BUTTON.x, middle + 27.0)).unwrap();
    let low = l.app.bug.dance;
    assert!(low < 0.1, "all the way down: {low}");
    assert_eq!(Store::new(root.clone()).prefs().bug_dance, Some(low), "kept when let go");
    assert_eq!(Tangents::boot(Some(Store::new(root))).bug.dance, low, "the next start has it");
    assert_eq!(Prefs::default().bug_dance, None, "nothing in a fresh file");
    assert_eq!(BugState::new(None).dance, 1.0, "in full at first");
}

/// The picture it reflects: made again only when what it shows changed.
#[test]
fn its_reflections_are_drawn_again_only_when_a_mark_changes() {
    use std::sync::Arc;
    let Some(mut l) = look() else { return };
    let _ = l.app.update(Message::Bug);
    let first = l.app.bug_picture();
    l.settle(&[]);
    assert!(Arc::ptr_eq(&first, &l.app.bug_picture()), "frames draw nothing again");
    // The document changed, no mark did.
    let rev = l.app.studio.engine.revision;
    let r = l.app.studio.action("bpm", |s, k| s.set_tempo(k, 97.0));
    r.unwrap();
    l.settle(&[]);
    assert_ne!(l.app.studio.engine.revision, rev);
    assert!(Arc::ptr_eq(&first, &l.app.bug_picture()), "another tempo is no other picture");
    // A shape drawn beside it is.
    l.step("drag=500,220,560,230,600,240").unwrap();
    let drawn = l.app.bug_picture();
    assert_ne!(first.id, drawn.id);
    assert_eq!(l.app.bug_marks().shapes.len(), l.app.canvas.shapes.len());
}

#[test]
fn its_reflections_hold_notes_hits_and_shapes() {
    let mut app = Tangents::boot(None);
    crate::app::stage_scene(&mut app, crate::shot::Scene::CanvasShapes);
    let marks = app.bug_marks();
    assert!(!marks.shapes.is_empty() && !marks.notes.is_empty() && !marks.hits.is_empty(), "{marks:?}");
    let lit = |p: &crate::ui::bug3d::picture::Picture| p.levels[0].chunks(4).filter(|c| c[..3].iter().any(|v| *v > 128)).count();
    let n = lit(&app.bug_picture());
    assert!(n > 500, "{n} bright pixels");
}
