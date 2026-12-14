//! A headless measure of horizontal zoom frames: a moderately busy project (shapes on the
//! canvas, a piano roll part, the drum pattern, two audio clips) drawn offscreen frame after
//! frame while the zoom changes, as during a wheel glide.
//!
//! Run by hand (it takes a GPU and a few seconds):
//! `cargo test --release --offline -p tangents zoom_frames -- --ignored --nocapture`

use crate::app::Message;
use crate::look::Look;
use crate::shot::{Plan, Scene};
use std::time::Instant;

/// The busy project, offscreen, on the canvas (`canvas`) or the piano roll.
fn busy(canvas: bool) -> Option<Look> {
    let mut look = Look::new(crate::app::Tangents::boot(None)).ok()?;
    let plan = Plan { path: std::path::PathBuf::from("unused.png"), scene: Scene::AudioLanes };
    super::shots::stage(&mut look.app, &plan);
    look.step("msg=roll-chords").ok()?;
    for _ in 0..2 {
        let _ = look.app.update(Message::AddInstrument);
    }
    look.app.edit_shapes("bench", crate::demo::shapes());
    look.app.sync();
    let editor = if canvas { crate::state::Editor::Canvas } else { crate::state::Editor::Roll };
    let _ = look.app.update(Message::SetEditor(editor));
    look.draw();
    Some(look)
}

/// Milliseconds per frame over `n` frames whose zoom differs from the last one's, in then out
/// again about a point in the grid (as a glide does: every frame a new zoom).
fn frames(look: &mut Look, n: usize, zoom: bool) -> f64 {
    let start = Instant::now();
    for i in 0..n {
        let f = if !zoom { 1.0 } else if i < n / 2 { 1.012 } else { 1.0 / 1.012 };
        let total = look.app.studio.total_ticks();
        let avail = look.app.view.avail();
        look.app.view.vp = look.app.view.vp.zoomed_at(500.0, f, total, avail);
        let _ = look.app.update(Message::Tick(Instant::now()));
        look.draw();
    }
    start.elapsed().as_secs_f64() * 1000.0 / n as f64
}

#[test]
#[ignore = "a measure: run by hand with --ignored --nocapture"]
fn zoom_frames() {
    for canvas in [true, false] {
        let Some(mut look) = busy(canvas) else { return };
        let _ = frames(&mut look, 20, true);
        let still = frames(&mut look, 120, false);
        let ms = frames(&mut look, 240, true);
        let what = if canvas { "canvas" } else { "piano roll" };
        println!("{what} editor: {ms:.2} ms per zoom frame ({still:.2} ms per frame unchanged)");
    }
}
