//! The 3D object experiment in the app (see `object`): hidden from the interface, its
//! inspector section (a look step's) on instrument tracks only, popping out and closing (escape), drawn in the middle of the window over the
//! arrangement, and the window at rest while it floats still and after a spin coasts out.

use crate::app::Tangents;
use crate::look::Look;

fn look() -> Option<Look> {
    let mut l = Look::new(Tangents::boot(None)).ok()?;
    l.step("scale=1").ok()?;
    l.settle(&[]);
    Some(l)
}

#[test]
fn the_section_is_on_instrument_tracks_only_and_last() {
    let mut app = Tangents::boot(None);
    assert!(app.object_section().is_none() && !app.object.open, "hidden from the interface");
    app.object.shown = true;
    assert!(app.object_section().is_some(), "the synth (an instrument) shows it");
    let _ = app.update(crate::app::Message::Mix(crate::app::mixer::MixMsg::Tab(crate::model::mix::Channel::Drums)));
    assert!(app.object_section().is_none(), "the drums do not");
    let _ = app.update(crate::app::Message::Mix(crate::app::mixer::MixMsg::Tab(crate::model::mix::Channel::Main)));
    assert!(app.object_section().is_none(), "main does not");
    assert!(!app.object.section_open && !app.object.open, "folded and put away at first");
}

#[test]
fn it_pops_out_and_escape_puts_it_away() {
    let Some(mut l) = look() else { return };
    l.step("msg=object").unwrap();
    assert!(l.app.object.open);
    l.step("key=escape").unwrap();
    assert!(!l.app.object.open, "escape closed it");
    // The pop-out button toggles.
    let _ = l.app.update(crate::app::Message::Object(super::object::ObjMsg::PopOut));
    assert!(l.app.object.open);
    let _ = l.app.update(crate::app::Message::Object(super::object::ObjMsg::PopOut));
    assert!(!l.app.object.open);
}

/// The middle of the window, drawn with the object out and without: the object is there (the
/// headless renderer draws the shader widget) and the window's edges are untouched.
#[test]
fn the_object_is_drawn_in_the_middle_over_the_app() {
    let Some(mut l) = look() else { return };
    let (w, h, before) = l.pixels();
    l.step("msg=object").unwrap();
    l.settle(&[]);
    let (_, _, after) = l.pixels();
    let differs = |x0: u32, x1: u32, y0: u32, y1: u32| {
        (y0..y1)
            .flat_map(|y| (x0..x1).map(move |x| (x, y)))
            .filter(|&(x, y)| {
                let i = ((y * w + x) * 4) as usize;
                before[i..i + 3] != after[i..i + 3]
            })
            .count()
    };
    let middle = differs(w / 2 - 60, w / 2 + 60, h / 2 - 40, h / 2 + 60);
    assert!(middle > 120 * 100 / 3, "the object covers the middle: {middle} pixels changed");
    // A strip along the left edge (the rail) is as it was.
    assert_eq!(differs(0, 40, 0, h), 0, "the edge is untouched");
}

#[test]
fn every_material_draws_without_a_graphics_error() {
    let Some(mut l) = look() else { return };
    let errors = crate::ui::gpu_guard::count();
    for m in ["glossy", "chrome", "glass"] {
        l.step(&format!("msg=object:{m}")).unwrap();
        l.settle(&[]);
        let _ = l.pixels();
    }
    l.step("msg=theme:light").unwrap();
    let _ = l.pixels();
    assert_eq!(crate::ui::gpu_guard::count(), errors, "no graphics errors");
}

/// A drag on the object is the object's: the editors under it see nothing of it.
#[test]
fn a_drag_on_the_object_is_the_objects() {
    let Some(mut l) = look() else { return };
    l.step("msg=object").unwrap();
    l.settle(&[]);
    let (sel, shapes) = (l.app.view.selection.clone(), l.app.canvas.shapes.len());
    l.step("drag=640,470,700,480,760,490").unwrap();
    assert_eq!(l.app.view.selection, sel, "the arrangement under it saw nothing");
    assert_eq!(l.app.canvas.shapes.len(), shapes, "nothing was drawn under it");
    assert!(l.app.object.open);
    // A quick drag is a flick: the widget asks for frames while it coasts.
    l.step("drag=640,470,720,474,800,478").unwrap();
    let (wanted, _) = l.after_redraw(std::time::Instant::now());
    assert!(wanted.is_some(), "the flick spins on");
}

/// Outside the object's bounds the app takes the pointer as before: the tool rail's line tool.
#[test]
fn a_click_beside_the_object_reaches_the_app() {
    let Some(mut l) = look() else { return };
    l.step("msg=object").unwrap();
    l.settle(&[]);
    let before = l.app.view.canvas_tool;
    l.step("click=41,176").unwrap();
    assert_ne!(l.app.view.canvas_tool, before, "the rail's button took the click");
    assert!(l.app.object.open);
}

/// What a frame costs with the object out, against without (offscreen, read back to memory:
/// the whole window drawn and copied each time). A measurement, not a check: run it with
/// `-- --ignored --nocapture object_tests::frame_cost`.
#[test]
#[ignore = "a measurement"]
fn frame_cost() {
    let Some(mut l) = look() else { return };
    l.step("size=1440x900").unwrap();
    for scale in ["1", "2"] {
        l.step(&format!("scale={scale}")).unwrap();
        for out in [false, true] {
            l.app.object.open = out;
            l.settle(&[]);
            let _ = l.pixels();
            let n = 20;
            let t = std::time::Instant::now();
            for _ in 0..n {
                let _ = l.pixels();
            }
            let per = t.elapsed() / n;
            println!("scale {scale}, object {}: {per:?} a frame (drawn and read back)", if out { "out" } else { "away" });
        }
    }
    let m = crate::ui::object3d::mesh::ribbon();
    println!("{} triangles, {} vertices", m.triangles(), m.vertices.len());
}
