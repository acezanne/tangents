use super::*;
use crate::app::Tangents;
use crate::model::viewport::GUTTER;
use iced::Vector;

/// An app laid out in a room 1100 wide, the canvas 1000 by 400, two bars (8 beats) of 4/4.
fn app() -> Tangents {
    let mut a = Tangents::boot(None);
    a.view.avail_w = 1100.0;
    a.view.roll_size = Size::new(1000.0, 400.0);
    a.view.vp = Viewport { px_per_beat: 60.0, scroll_x: 0.0 };
    a.studio.reset_history();
    a
}

fn send(a: &mut Tangents, w: Which, i: HandleInput) {
    let _ = a.update(Message::Edge(EdgeMsg(w, i)));
}

/// The room x of the grid's left and right edges now.
fn edges(a: &Tangents) -> (f32, f32) {
    let b = a.view.block(a.studio.total_ticks());
    (b.left + GUTTER, b.left + GUTTER + b.grid_w)
}

#[test]
fn a_time_handle_drags_its_edge_one_to_one_the_other_stays_and_it_settles_after() {
    for (w, dx) in [(Which::Right, 90.0f32), (Which::RightLow, -60.0), (Which::Left, -80.0), (Which::Left, 50.0)] {
        let mut a = app();
        let (l0, r0) = edges(&a);
        send(&mut a, w, HandleInput::Press);
        for k in 1..=4 {
            let d = dx * k as f32 / 4.0;
            send(&mut a, w, HandleInput::Drag(Vector::new(d, 3.0)));
            let (l, r) = edges(&a);
            if w == Which::Left {
                assert!((r - r0).abs() < 1.01 && (l - (l0 + d)).abs() < 1.01, "{w:?} {d}: left {l} (from {l0}), right {r} (stays {r0})");
            } else {
                assert!((l - l0).abs() < 1.01 && (r - (r0 + d)).abs() < 1.01, "{w:?} {d}: left {l} (stays {l0}), right {r} (from {r0})");
            }
        }
        let zoomed_in = (w == Which::Left) == (dx < 0.0);
        assert_eq!(a.view.vp.px_per_beat > 60.0, zoomed_in, "{w:?} {dx}: wider is closer");
        assert!(a.frame_reasons().is_empty(), "held: nothing animates ({:?})", a.frame_reasons());
        send(&mut a, w, HandleInput::Release);
        assert!(!a.studio.engine.can_undo(), "not an undo step");
        assert_eq!(a.projects.meta.zoom.map(|z| z.h), Some(a.view.vp.px_per_beat), "kept with the zoom");
        // Let go: the block glides back to its place (centred), then rests.
        assert!(a.view.edge_settle.is_some() && a.frame_reasons().contains(&"zoom glide"));
        a.view.edge_settle = a.view.edge_settle.map(|(f, t)| (f, t - SETTLE));
        a.edge_tick();
        assert!(a.view.edge_settle.is_none() && a.frame_reasons().is_empty());
        let r = a.view.reserve();
        let natural = a.view.vp.block(a.studio.total_ticks(), a.view.avail(), a.view.centre_shift() - r / 2.0);
        assert_eq!(a.view.block(a.studio.total_ticks()), crate::model::viewport::Block { left: natural.left + r, ..natural });
    }
}

#[test]
fn a_double_click_on_a_time_handle_fits_across_and_leaves_the_heights() {
    let mut a = app();
    let v = (a.view.v_zoom, a.view.canvas_v, a.view.drum_v);
    send(&mut a, Which::Right, HandleInput::Reset);
    a.finish_glide();
    let b = a.view.block(a.studio.total_ticks());
    assert!(b.grid_w > crate::model::viewport::grid_room(a.view.avail()) - 20.0, "the arrangement across the room: {b:?}");
    assert_eq!((a.view.v_zoom, a.view.canvas_v, a.view.drum_v), v);
    assert!(!a.studio.engine.can_undo());
}

#[test]
fn the_canvas_handle_zooms_the_canvas_alone_and_resets() {
    let mut a = app();
    a.clamp_view();
    let (row, drums, roll, v) = (a.view.canvas_row_h, a.drum_row_h(), a.view.row_h, a.view.v_zoom);
    send(&mut a, Which::Canvas, HandleInput::Press);
    send(&mut a, Which::Canvas, HandleInput::Drag(Vector::new(4.0, -80.0)));
    assert!(a.view.canvas_v > 1.0 && a.view.canvas_row_h > row, "up: the canvas' lines further apart");
    assert_eq!((a.drum_row_h(), a.view.row_h, a.view.v_zoom), (drums, roll, v), "the lanes and the slider untouched");
    send(&mut a, Which::Canvas, HandleInput::Drag(Vector::new(0.0, 120.0)));
    assert!(a.view.canvas_v < 1.0 && a.view.canvas_row_h < row, "down: closer");
    send(&mut a, Which::Canvas, HandleInput::Release);
    assert_eq!(a.projects.meta.zoom.and_then(|z| z.canvas), Some(a.view.canvas_v), "kept with the zoom");
    assert!(!a.studio.engine.can_undo(), "not an undo step");
    send(&mut a, Which::Canvas, HandleInput::Reset);
    assert_eq!(a.view.canvas_v, 1.0);
    assert!((a.view.canvas_row_h - row).abs() < 1e-3);
    assert_eq!(a.projects.meta.zoom.and_then(|z| z.canvas), None, "the default is not written");
    // Older files (no canvas factor) load at 1; a wild one is clamped.
    let old = crate::state::View::default().with_zoom(Some(crate::model::project::Zoom { h: 100.0, v: 2.0, drums: None, canvas: None }));
    assert_eq!(old.canvas_v, 1.0);
    let wild = crate::state::View::default().with_zoom(Some(crate::model::project::Zoom { h: 100.0, v: 2.0, drums: None, canvas: Some(f32::NAN) }));
    assert_eq!(wild.canvas_v, 1.0);
}

#[test]
fn the_handles_keep_clear_of_the_pitch_labels_the_bar_buttons_and_each_other() {
    let list = 46.0;
    for (w, h, lanes) in [(1000.0, 520.0, 300.0), (700.0, 190.0, 140.0), (700.0, 150.0, 0.0)] {
        let block = Block { left: 40.0, grid_w: w - GUTTER - TAIL };
        let top = 60.0;
        let s = spots(block, top, h, lanes, list);
        let rect = |(x, y): (f32, f32), lie: Lie| {
            let (hw, hh) = lie.size();
            iced::Rectangle { x: x - hw / 2.0, y: y - hh / 2.0, width: hw, height: hh }
        };
        let (left, canvas, right) = (rect(s.left.unwrap(), Lie::Upright), rect(s.canvas.unwrap(), Lie::Lying), rect(s.right, Lie::Upright));
        // In the gutter, the grid's to their right untouched, centred on the chevrons' axis (the
        // lines are drawn on their hit area's centre), left of the pitch labels (right-aligned at
        // GUTTER - 10, two letters at the least).
        for r in [left, canvas] {
            assert!(r.x >= 0.0 && r.x + r.width <= GUTTER - 10.0 - 12.0, "{r:?}");
            assert!((r.center_x() - crate::ui::theme::CHEVRON_X).abs() <= 0.01, "{r:?}");
        }
        assert!(left.intersection(&canvas).is_none(), "{h}: the ‖ and the = apart");
        for r in [left, canvas, right] {
            assert!(r.y >= top - 0.01 && r.y + r.height <= top + h + 0.01, "{h}: on the canvas' height: {r:?}");
        }
        // A little over the list's mute and solo, the = over the ‖; the right ‖ level with it.
        let foot = left.y + left.height;
        assert!((top + h - list - foot - LIST_GAP).abs() < 0.01 && canvas.y + canvas.height <= left.y, "{h}: {left:?}, {canvas:?}");
        assert!(s.right.1 == s.left.unwrap().1 || h < 160.0, "{h}: level: {s:?}");
        // Not on the bar buttons.
        let (_, toggle, _) = crate::ui::piano_roll::folding_buttons(Size::new(block.width(), h), bars_shift(Size::new(block.width(), h), list));
        let c = iced::Point::new(toggle.x, toggle.y + top);
        let near = iced::Point::new(c.x.clamp(right.x, right.x + right.width), c.y.clamp(right.y, right.y + right.height));
        assert!(near.distance(c) > 14.0, "{h}: the ‖ clear of the bar button at {c:?}: {right:?}");
        assert!(right.x >= block.unit() && right.x + right.width <= block.width(), "in the tail");
        assert_eq!(s.right_low.is_some(), lanes > 0.0, "the low one only beside lanes");
    }
}

#[test]
fn in_the_window_the_left_handles_stand_on_the_chevrons_axis_at_both_sizes() {
    use iced::advanced::widget::{Id, Operation};
    struct B(Vec<iced::Rectangle>, Vec<(Which, iced::Rectangle)>);
    impl Operation for B {
        fn traverse(&mut self, operate: &mut dyn FnMut(&mut dyn Operation)) {
            operate(self);
        }
        fn container(&mut self, id: Option<&Id>, bounds: iced::Rectangle) {
            if id == Some(&Id::new(crate::ui::theme::CHEVRON_ID)) {
                self.0.push(bounds);
            }
            for w in [Which::Left, Which::Canvas] {
                if id == Some(&Id::new(handle_id(w))) {
                    self.1.push((w, bounds));
                }
            }
        }
    }
    for size in ["1440x900", "960x640"] {
        let Ok(mut look) = crate::look::Look::new(Tangents::boot(None)) else {
            eprintln!("no GPU: skipped");
            return;
        };
        look.step(&format!("size={size}")).unwrap();
        let _ = look.app.update(Message::SetEditor(crate::state::Editor::Canvas));
        look.settle(&[]);
        let mut b = B(Vec::new(), Vec::new());
        look.operate(&mut b);
        let B(chevrons, handles) = b;
        assert!(!chevrons.is_empty() && handles.len() == 2, "{size}: {} chevrons, {handles:?}", chevrons.len());
        let axis = chevrons[0].center_x();
        for (w, r) in handles {
            assert!((r.center_x() - axis).abs() <= 0.01, "{size}: {w:?} centred at {}, the chevrons at {axis}", r.center_x());
        }
    }
}

/// Where the bar buttons stood level with the left ‖ they move aside, as far as the canvas has room
/// for them, and the right ‖ is level with it; clear of them whether they could or not.
#[test]
fn the_bar_buttons_step_aside_for_the_right_handle() {
    let block = Block { left: 40.0, grid_w: 900.0 };
    for (h, lists) in [(220.0, 54..90), (240.0, 70..110), (360.0, 54..230)] {
        let size = Size::new(block.width(), h);
        let mut moved = 0;
        for list in lists.step_by(4).map(|l| l as f32) {
            let s = spots(block, 0.0, h, 0.0, list);
            let shift = bars_shift(size, list);
            let (label, toggle, six) = folding_buttons(size, shift);
            if shift != 0.0 {
                moved += 1;
                assert_eq!(Some(s.right.1), s.left.map(|l| l.1), "{h} {list}");
                assert!(label.y > RULER_H && six.iter().all(|b| b.1.y > RULER_H && b.1.y + 14.0 < h), "{h} {list}");
            }
            let half = edge_handle::HIT_H / 2.0;
            assert!(s.right.1 - half >= toggle.y + 14.0 || s.right.1 + half <= toggle.y - 14.0, "{h} {list}: {s:?}, {toggle:?}");
        }
        assert!(moved > 0, "{h}");
    }
}

/// Where the list leaves no room over it the ‖ gives way first, then the =; the right ‖ stays on
/// the canvas, clear of the bar buttons.
#[test]
fn in_a_short_canvas_the_left_handles_give_way_to_the_list() {
    let block = Block { left: 40.0, grid_w: 600.0 };
    let at = |h: f32, list: f32| spots(block, 10.0, h, 0.0, list);
    assert!(at(130.0, 46.0).left.is_some());
    let s = at(130.0, 86.0);
    assert!(s.left.is_none() && s.canvas.is_some());
    let s = at(130.0, 120.0);
    assert!(s.left.is_none() && s.canvas.is_none());
    assert!(s.right.1 - 16.0 >= 10.0 && s.right.1 + 16.0 <= 140.0, "{s:?}");
}

/// In the window: a little over the rec button over the list's mute and solo, with any number of
/// instruments; the right ‖ level with the left one.
#[test]
fn in_the_window_the_handles_stand_just_over_the_rec_button() {
    use iced::advanced::widget::{Id, Operation};
    #[derive(Default)]
    struct Seen(Vec<iced::Rectangle>, Vec<(Which, iced::Rectangle)>);
    impl Operation for Seen {
        fn traverse(&mut self, operate: &mut dyn FnMut(&mut dyn Operation)) {
            operate(self);
        }
        fn container(&mut self, id: Option<&Id>, bounds: iced::Rectangle) {
            if id == Some(&Id::new(crate::app::canvas_list::REC_ID)) {
                self.0.push(bounds);
            }
            for w in [Which::Left, Which::Canvas, Which::Right] {
                if id == Some(&Id::new(handle_id(w))) && bounds.height > 0.0 {
                    self.1.push((w, bounds));
                }
            }
        }
    }
    for (size, more) in [("1440x900", 0), ("960x640", 0), ("1440x900", 2)] {
        let Ok(mut look) = crate::look::Look::new(Tangents::boot(None)) else { return };
        look.step(&format!("size={size}")).unwrap();
        for _ in 0..more {
            let _ = look.app.update(Message::AddInstrument);
        }
        look.settle(&[]);
        let mut s = Seen::default();
        look.operate(&mut s);
        let list = s.0.iter().map(|r| r.y).fold(f32::MAX, f32::min);
        let of = |w: Which| s.1.iter().find(|h| h.0 == w).unwrap_or_else(|| panic!("{size}: {w:?} in {:?}", s.1)).1;
        let (left, canvas, right) = (of(Which::Left), of(Which::Canvas), of(Which::Right));
        let gap = list - (left.y + left.height);
        assert!((LIST_GAP - 0.6..=LIST_GAP + 0.6).contains(&gap), "{size}, {more} more: {gap} over the list");
        assert!(canvas.y + canvas.height <= left.y);
        assert!((left.center_y() - right.center_y()).abs() < 0.6, "{size}: level: {left:?}, {right:?}");
    }
}
