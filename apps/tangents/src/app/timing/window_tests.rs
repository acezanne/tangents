//! Alt + scroll through the window's real widgets (the offscreen `look` harness): over a drum
//! hit and over a canvas shape it reaches the item's timing; without alt it is the plain
//! wheel (no offset).

use crate::app::{Message, Projects, Tangents};
use crate::look::Look;
use crate::model::shapes::{Anchor, Pt, Shape};
use crate::state::{CanvasTool, Editor};
use crate::ui::canvas::CanvasInput;
use iced::{Event, Point, Vector, keyboard, mouse};

fn mods(alt: bool) -> Event {
    Event::Keyboard(keyboard::Event::ModifiersChanged(if alt { keyboard::Modifiers::ALT } else { keyboard::Modifiers::empty() }))
}

/// A wheel notch up at `p` (window points).
fn notch(look: &mut Look, p: Point) {
    look.step(&format!("wheel={},{},1", p.x, p.y)).unwrap();
}

fn nudges(look: &Look) -> usize {
    look.app.studio.engine.session().edit.values.keys().filter(|k| k.starts_with(soundcraft_mix::timing::PREFIX)).count()
}

fn boot() -> Option<Look> {
    let (studio, projects, _) = Projects::boot(None);
    let mut a = Tangents::with(studio, projects);
    a.dialogs = false;
    Look::new(a).ok()
}

#[test]
fn alt_scroll_over_a_drum_hit_reaches_its_timing_and_a_plain_wheel_does_not() {
    let Some(mut look) = boot() else {
        eprintln!("no GPU: skipped");
        return;
    };
    // Every step of every row a hit, so wherever the grid is, the pointer is on one.
    let t = look.app.studio.drums;
    let all = look.app.studio.drum_hits();
    look.app.studio.delete_drum_hits("setup", t, &all).unwrap();
    let hits: Vec<crate::studio::FullHit> = (0..14).flat_map(|r| (0..64).map(move |k| (r, k * 120, 120, 100, 0))).collect();
    look.app.studio.add_drum_hits("setup", t, &hits).unwrap();
    look.settle(&[]);
    let x = 500.0;
    // Down the window until alt + scroll gives a hit an offset.
    let mut found = None;
    for y in (40..look.app.view.window_h as i32).step_by(8) {
        let p = Point::new(x, y as f32);
        look.settle(&[mods(true)]);
        notch(&mut look, p);
        look.settle(&[mods(false)]);
        look.app.timing.rest();
        if look.app.studio.drum_hits().iter().any(|h| look.app.studio.hit_nudge(t, *h).is_some()) {
            found = Some(p);
            break;
        }
    }
    let Some(p) = found else { panic!("no drum hit took alt + scroll") };
    assert_eq!(nudges(&look), 1, "one hit, one offset");
    let before = look.app.studio.engine.session().edit.values.clone();
    notch(&mut look, p);
    assert_eq!(look.app.studio.engine.session().edit.values, before, "without alt: the plain wheel");
}

fn line(inst: usize, a: (f64, f64), b: (f64, f64)) -> Shape {
    Shape {
        nudge_ms: None, block: None, mod_curve: false, group: Vec::new(),
        tangents: Vec::new(),
        wave: None,
        env: None,
        velocity: None,
        tidy: None,
        ink: None,
        inst,
        anchors: vec![Anchor::corner(Pt::new(a.0, a.1)), Anchor::corner(Pt::new(b.0, b.1))],
        ..Default::default()
    }
}

#[test]
fn alt_scroll_over_a_canvas_shape_reaches_its_timing_and_a_plain_wheel_does_not() {
    let Some(mut look) = boot() else { return };
    let _ = look.app.update(Message::SetEditor(Editor::Canvas));
    let _ = look.app.update(Message::SetCanvasTool(CanvasTool::Select));
    look.settle(&[]);
    look.app.edit_shapes("setup", vec![line(0, (0.0, 0.0), (2.0, 0.0))]);
    look.settle(&[]);
    // A press on the canvas' empty grid says where the canvas is in the window.
    let probe = Point::new(700.0, 300.0);
    let at = look
        .press_messages(probe)
        .into_iter()
        .find_map(|m| match m {
            Message::Canvas(CanvasInput::Press { at, .. }) => Some(at),
            _ => None,
        })
        .expect("the canvas");
    look.settle(&[Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left))]);
    let off = Vector::new(probe.x - at.x, probe.y - at.y);
    let on_shape = |look: &Look| {
        let (x, y) = look.app.canvas_view().to_screen(Pt::new(1.0, 0.0));
        Point::new(x + off.x, y + off.y)
    };
    let p0 = on_shape(&look);
    notch(&mut look, p0);
    assert_eq!(look.app.canvas.shapes[0].nudge_ms, None, "a plain wheel (it scrolls the view)");
    let p = on_shape(&look);
    look.settle(&[mods(true)]);
    notch(&mut look, p);
    notch(&mut look, p);
    look.settle(&[mods(false)]);
    assert_eq!(look.app.canvas.shapes[0].nudge_ms, Some(2.0), "two notches up: 2 ms late");
    assert!(nudges(&look) > 0, "its notes play it");
}
