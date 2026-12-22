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
    assert!(!l.app.bug, "away at first");
    l.step(&format!("click={},{}", BUTTON.x, BUTTON.y)).unwrap();
    assert!(l.app.bug);
    l.step(&format!("click={},{}", BUTTON.x, BUTTON.y)).unwrap();
    assert!(!l.app.bug);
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
