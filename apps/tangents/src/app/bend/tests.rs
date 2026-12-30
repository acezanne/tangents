use crate::app::physics::{PhysMsg, look_step};
use crate::app::roll::tests_support::app;
use crate::app::{Message, Tangents};
use crate::model::bend;
use crate::model::physics as phys;
use crate::model::shapes::{Anchor, Pt, Shape, Side};
use crate::model::transform::Mods;
use crate::state::Editor;
use crate::ui::canvas::CanvasInput;
use iced::Point;
use soundcraft_mix::physics::Param;

/// A zig-zag over the first 8 beats, between degrees 0 and 10.
fn zigzag(inst: usize) -> Shape {
    let pts = [(0.0, 0.0), (1.0, 10.0), (2.0, 2.0), (3.0, 9.0), (4.0, 0.0), (5.0, 0.0), (6.0, 10.0), (7.5, 4.0)];
    Shape::new(inst, pts.iter().map(|&(t, d)| Anchor::corner(Pt::new(t, d))).collect())
}

/// `a` on the canvas with the zig-zag drawn and selected, a swinging tangent on it moving the
/// cutoff, open: its id.
fn swing_on(mut a: Tangents) -> (Tangents, u64) {
    let _ = a.update(Message::SetEditor(Editor::Canvas));
    let _ = a.update(Message::SetCanvasTool(crate::state::CanvasTool::Select));
    let _ = a.update(Message::Canvas(CanvasInput::Resized(iced::Size::new(1000.0, 600.0))));
    let inst = a.studio.active;
    a.edit_shapes("draw", vec![zigzag(inst)]);
    a.view.shape_sel = vec![0];
    assert!(look_step(&mut a, "tangent:cutoff:0,0.5,0.2,1"));
    let id = a.canvas.shapes[0].tangents[0].id;
    assert_eq!(a.phys.open, Some(id));
    (a, id)
}

fn swinging() -> (Tangents, u64) {
    swing_on(app())
}

fn tangent(a: &Tangents, id: u64) -> phys::Tangent {
    phys::find(&a.canvas.shapes, id).expect("the tangent").1
}

fn signal(a: &Tangents, id: u64) -> Vec<f32> {
    let n = crate::model::matrix::points_for(a.arrangement_beats());
    a.tangent_source(id, n, 0).expect("its signal")
}

/// A canvas point on the screen.
fn scr(a: &Tangents, p: Pt) -> Point {
    let (x, y) = a.canvas_view().to_screen(p);
    Point::new(x, y)
}

fn alt() -> Mods {
    Mods { alt: true, ..Mods::default() }
}

fn press(a: &mut Tangents, at: Point, mods: Mods, double: bool) {
    let _ = a.update(Message::Canvas(CanvasInput::Press { at, mods, double }));
    let _ = a.update(Message::Canvas(CanvasInput::Release { at }));
}

/// A drag from `from` by `by` (points) in steps, with `mods`; `mid` sees the app half way.
fn drag(a: &mut Tangents, at: Pt, by: (f32, f32), mods: Mods, mid: impl FnOnce(&Tangents)) {
    let from = scr(a, at);
    let _ = a.update(Message::Canvas(CanvasInput::Press { at: from, mods, double: false }));
    let mut mid = Some(mid);
    for k in 1..=6 {
        let f = k as f32 / 6.0;
        let _ = a.update(Message::Canvas(CanvasInput::Drag { at: Point::new(from.x + by.0 * f, from.y + by.1 * f), mods }));
        if k == 3
            && let Some(m) = mid.take()
        {
            m(a);
        }
    }
    let _ = a.update(Message::Canvas(CanvasInput::Release { at: Point::new(from.x + by.0, from.y + by.1) }));
}

/// The open tangent's anchors on the canvas.
fn marks(a: &Tangents) -> Vec<Anchor> {
    a.bend_marks().expect("its anchors show").anchors
}

/// The open tangent's middle anchor pulled 40 points down (alt: free): edited.
pub(crate) fn edit(a: &mut Tangents) {
    let m = marks(a);
    drag(a, m[m.len() / 2].at, (0.0, 40.0), alt(), |_| {});
}

#[test]
fn an_unedited_tangent_is_read_drawn_and_played_exactly_as_solved() {
    let (a, id) = swinging();
    let t = tangent(&a, id);
    assert!(t.curve.is_none());
    // Its row reads the ball as before this change (not through the fit).
    let s = &a.canvas.shapes[0];
    let n = crate::model::matrix::points_for(a.arrangement_beats());
    let p = t.settings.physics();
    assert_eq!(signal(&a, id), phys::tangent_signal(&[s], 0, (a.arrangement_beats(), 4.0), n, |_| p));
    // Drawn as solved, point for point; its anchors are the fit of that path, close to it.
    let paths = a.ball_paths();
    assert_eq!(paths.len(), 1);
    assert_eq!(Some(paths[0].pts.clone()), phys::path_points(s, &phys::Tangent { curve: None, ..t.clone() }));
    assert!(!paths[0].edited);
    let m = marks(&a);
    assert!(m.len() >= 3 && m.len() < 60, "{} anchors", m.len());
    let f = phys::Frame::of(s).unwrap();
    let c = f.space().in_frame(&m);
    let (lo, hi) = paths[0].pts.iter().fold((f64::MAX, f64::MIN), |(lo, hi), q| (lo.min(q.d), hi.max(q.d)));
    for q in &paths[0].pts {
        let fit = f.degree(bend::value_at(&c, (q.t - f.t0) / (f.t1 - f.t0)));
        assert!((fit - q.d).abs() <= 0.01 * (hi - lo), "at {}: {fit} against {}", q.t, q.d);
    }
}

#[test]
fn a_notes_tangent_unedited_plays_the_ball_and_edited_plays_its_curve() {
    let (mut a, id) = swinging();
    let _ = a.update(Message::Phys(PhysMsg::Notes(id)));
    let ball = a.studio.rendered();
    let s = a.canvas.shapes[0].clone();
    let pts = phys::path_points(&s, &phys::Tangent { curve: None, ..tangent(&a, id).clone() }).unwrap();
    assert_eq!(phys::played(&s).anchors.iter().map(|x| x.at).collect::<Vec<_>>(), pts, "the solved path, exactly");
    let m = marks(&a);
    drag(&mut a, m[m.len() / 2].at, (0.0, 80.0), alt(), |_| {});
    assert!(tangent(&a, id).curve.is_some());
    assert_ne!(a.studio.rendered(), ball, "the notes follow the curve");
}

#[test]
fn a_drag_makes_the_curve_the_users_own_live_in_one_undo_step() {
    let (mut a, id) = swinging();
    let before = signal(&a, id);
    let settings = tangent(&a, id).settings;
    let m = marks(&a);
    let i = m.len() / 2;
    let from = scr(&a, m[i].at);
    let mut live = Vec::new();
    drag(&mut a, m[i].at, (0.0, -60.0), alt(), |a| live = signal(a, id));
    assert_ne!(live, before, "the matrix follows while dragging");
    let t = tangent(&a, id);
    let c = t.curve.clone().expect("its own curve now");
    assert_eq!(c.len(), m.len(), "the same anchors");
    assert_eq!(t.settings, settings, "the settings stay");
    let after = scr(&a, marks(&a)[i].at);
    assert!((after.y - (from.y - 60.0)).abs() < 1.0 && (after.x - from.x).abs() < 0.5, "the anchor follows: {after:?} from {from:?}");
    let now = signal(&a, id);
    assert_ne!(now, before);
    assert!(a.ball_paths()[0].edited, "marked as edited");
    // One undo step: the solved path again, exactly.
    let _ = a.update(Message::Undo);
    assert!(tangent(&a, id).curve.is_none(), "one undo step");
    assert_eq!(signal(&a, id), before);
    let _ = a.update(Message::Redo);
    assert_eq!(tangent(&a, id).curve, Some(c));
    assert_eq!(signal(&a, id), now);
    // A click that does not move changes nothing; it selects.
    let rev = a.studio.engine.revision;
    let p = marks(&a)[i].at;
    drag(&mut a, p, (0.0, 0.0), Mods::default(), |_| {});
    assert_eq!(a.studio.engine.revision, rev);
    assert_eq!(a.phys.bend_sel, Some(i), "selected");
    assert!(a.canvas.drag.is_none());
}

#[test]
fn anchors_keep_their_order_ends_their_time_and_time_snaps_unless_alt() {
    let (mut a, id) = swinging();
    let m = marks(&a);
    let i = 1;
    // Far right: held short of its right neighbour.
    let far = (scr(&a, m[i + 1].at).x - scr(&a, m[i].at).x) + 200.0;
    drag(&mut a, m[i].at, (far, 0.0), alt(), |_| {});
    let n = marks(&a);
    assert!(n[i].at.t < n[i + 1].at.t && n[i].at.t > n[i + 1].at.t - 0.05, "{} against {}", n[i].at.t, n[i + 1].at.t);
    // The first anchor moves in value only.
    let t0 = n[0].at.t;
    drag(&mut a, n[0].at, (80.0, -30.0), alt(), |_| {});
    let n = marks(&a);
    assert!((n[0].at.t - t0).abs() < 1e-9 && n[0].at.d > m[0].at.d);
    // With snap on (and no alt) an anchor lands on the grid in time; its value stays free.
    a.view.snap = true;
    let step = a.steps().beats();
    let j = n.len() / 2;
    drag(&mut a, n[j].at, (13.0, 7.0), Mods::default(), |_| {});
    let t = marks(&a)[j].at.t;
    assert!(((t / step).round() * step - t).abs() < 1e-6, "on the grid: {t}");
    // The curve is still a function of time.
    let c = tangent(&a, id).curve.unwrap();
    assert!(bend::flatten(&c).windows(2).all(|w| w[1].t >= w[0].t - 1e-9));
}

#[test]
fn handles_keep_a_smooth_joint_smooth_and_alt_breaks_it() {
    let (mut a, id) = swinging();
    let v = a.canvas_view();
    let f = phys::Frame::of(&a.canvas.shapes[0]).unwrap();
    let (sx, sy) = (f64::from(v.vp.px_per_beat) * (f.t1 - f.t0), f64::from(v.row_h) * f.extent);
    let m = marks(&a);
    let c = f.space().in_frame(&m);
    let long = |i: usize| m[i].h_out.is_some_and(|h| (h.t * f64::from(v.vp.px_per_beat)).abs() > 12.0);
    let i = (1..m.len() - 1).find(|i| bend::is_smooth(&c[*i], sx, sy) && long(*i)).expect("a smooth joint with a handle to take");
    // Selected (a click), its handles show and are taken.
    drag(&mut a, m[i].at, (0.0, 0.0), Mods::default(), |_| {});
    assert_eq!(a.bend_marks().unwrap().sel, Some(i));
    let h = m[i].at.add(m[i].h_out.unwrap());
    let grip = bend::grip_under(&m, Some(i), (scr(&a, h).x, scr(&a, h).y), 7.0, |q| v.to_screen(q));
    assert_eq!(grip, Some((i, Some(Side::Out))));
    drag(&mut a, h, (0.0, -25.0), Mods::default(), |_| {});
    let c2 = tangent(&a, id).curve.expect("edited");
    assert!(bend::is_smooth(&c2[i], sx, sy), "still smooth");
    assert_ne!(c2[i].h_out, c[i].h_out);
    // Alt: a corner.
    let m = marks(&a);
    let h = m[i].at.add(m[i].h_out.unwrap());
    drag(&mut a, h, (0.0, 30.0), alt(), |_| {});
    let c3 = tangent(&a, id).curve.unwrap();
    assert!(!bend::is_smooth(&c3[i], sx, sy), "broken");
    assert_eq!(c3[i].h_in, c2[i].h_in, "the other handle stayed");
}

#[test]
fn double_clicks_add_and_remove_anchors_delete_too_but_not_the_ends() {
    let (mut a, id) = swinging();
    let m = marks(&a);
    let n = m.len();
    let sp = phys::Frame::of(&a.canvas.shapes[0]).unwrap().space();
    let c = sp.in_frame(&m);
    // A double-click on the path between two anchors: one more, the curve unchanged.
    let u = (c[1].at.t + c[2].at.t) / 2.0;
    let on = sp.on_canvas(&[Anchor::corner(Pt::new(u, bend::value_at(&c, u)))])[0].at;
    let p = scr(&a, on);
    press(&mut a, p, Mods::default(), false);
    press(&mut a, p, Mods::default(), true);
    let more = tangent(&a, id).curve.expect("an anchor added makes the curve the user's");
    assert_eq!(more.len(), n + 1);
    assert!((bend::value_at(&more, u) - bend::value_at(&c, u)).abs() < 1e-3);
    assert_eq!(a.canvas.shapes[0].anchors.len(), 8, "not the shape's");
    // Double-click on it: gone.
    let q = scr(&a, marks(&a)[2].at);
    press(&mut a, q, Mods::default(), true);
    assert_eq!(tangent(&a, id).curve.unwrap().len(), n);
    // Delete with one selected: gone; an end stays.
    let q = scr(&a, marks(&a)[2].at);
    press(&mut a, q, Mods::default(), false);
    let _ = a.update(Message::DeleteSelection);
    assert_eq!(tangent(&a, id).curve.unwrap().len(), n - 1);
    assert_eq!(a.canvas.shapes.len(), 1, "the shape stays");
    let q = scr(&a, marks(&a)[0].at);
    press(&mut a, q, Mods::default(), false);
    let _ = a.update(Message::DeleteSelection);
    assert_eq!(tangent(&a, id).curve.unwrap().len(), n - 1, "an end stays");
    assert_eq!(a.canvas.shapes.len(), 1);
}

#[test]
fn settings_moved_under_a_curve_keep_it_and_reset_solves_from_them_and_undo_brings_it_back() {
    let (mut a, id) = swinging();
    edit(&mut a);
    let edited = signal(&a, id);
    let c = tangent(&a, id).curve.unwrap();
    // A setting moved: stored and shown, the curve kept, the signal as it was.
    let _ = a.update(Message::Phys(PhysMsg::Set(id, Param::Gravity, -0.6)));
    let _ = a.update(Message::Phys(PhysMsg::Done));
    assert_eq!(tangent(&a, id).settings.gravity, -0.6);
    assert_eq!(tangent(&a, id).curve, Some(c.clone()), "kept");
    assert_eq!(signal(&a, id), edited);
    // Reset: the path solved from the settings as they are now; one undo step.
    let _ = a.update(Message::Phys(PhysMsg::Reset(id)));
    assert!(tangent(&a, id).curve.is_none());
    let s = &a.canvas.shapes[0];
    let n = crate::model::matrix::points_for(a.arrangement_beats());
    let p = tangent(&a, id).settings.physics();
    assert_eq!(signal(&a, id), phys::tangent_signal(&[s], 0, (a.arrangement_beats(), 4.0), n, |_| p));
    assert!(!a.ball_paths()[0].edited);
    let _ = a.update(Message::Undo);
    assert_eq!(tangent(&a, id).curve, Some(c), "undo: the curve back");
    assert_eq!(tangent(&a, id).settings.gravity, -0.6, "the settings as they were");
}

#[test]
fn a_double_click_on_the_mark_resets() {
    let (mut a, id) = swinging();
    edit(&mut a);
    assert!(tangent(&a, id).curve.is_some());
    let pts = bend::flatten(&marks(&a));
    let ring = crate::ui::canvas::badge_spot(scr(&a, pts[0]), scr(&a, pts[3]));
    press(&mut a, ring, Mods::default(), true);
    assert!(tangent(&a, id).curve.is_none(), "reset");
    let _ = a.update(Message::Undo);
    assert!(tangent(&a, id).curve.is_some());
}

#[test]
fn the_curve_is_saved_and_reopened_and_an_old_file_loads() {
    use crate::app::Projects;
    use crate::model::project::Store;
    let root = crate::tempdir::TempDir::new("bend-save");
    let (studio, projects, _) = Projects::boot(Some(Store::new(root.to_path_buf())));
    let mut a = Tangents::with(studio, projects);
    // The test clicks at the plain default view, not a new project's home.
    (a.view.new_home, a.view.canvas_centre) = (false, true);
    let (mut a, id) = swing_on(a);
    edit(&mut a);
    let c = tangent(&a, id).curve.expect("edited");
    let sig = signal(&a, id);
    a.projects.save(&mut a.studio).unwrap();
    let (again, p2, _) = Projects::boot(Some(Store::new(root.to_path_buf())));
    let b = Tangents::with(again, p2);
    assert_eq!(b.canvas.shapes, a.canvas.shapes);
    assert_eq!(tangent(&b, id).curve, Some(c));
    assert_eq!(signal(&b, id), sig);
    // A tangent from before curves: none; none is not written.
    let old: phys::Tangent = serde_json::from_str(r#"{"id":4,"gravity":-0.5,"notes":true}"#).unwrap();
    assert!(old.curve.is_none() && old.notes);
    let text = serde_json::to_string(&phys::Tangent::new(9, false)).unwrap();
    assert!(!text.contains("curve"), "{text}");
}

#[test]
fn copies_moves_and_transforms_carry_the_curve() {
    let (mut a, id) = swinging();
    edit(&mut a);
    let c = tangent(&a, id).curve.unwrap();
    // Duplicated and unlinked: the copy's tangent gets an id and a row of its own, the same curve.
    let _ = a.update(Message::Duplicate);
    let _ = a.update(Message::Canvas(CanvasInput::Unlink(1)));
    assert_eq!(a.canvas.shapes.len(), 2);
    let copy = a.canvas.shapes[1].tangents[0].clone();
    assert_ne!(copy.id, id);
    assert_eq!(copy.curve.as_ref(), Some(&c));
    assert_eq!(a.projects.meta.matrix.rows.iter().filter(|r| r.source == crate::model::matrix::Source::Tangent { id: copy.id }).count(), 1);
    // Moved: the curve moves with its shape (kept in its frame).
    let s = a.canvas.shapes[0].clone();
    let before = phys::path_points(&s, &s.tangents[0]).unwrap();
    let moved = s.shifted(2.0, 3.0);
    let after = phys::path_points(&moved, &moved.tangents[0]).unwrap();
    assert!(before.iter().zip(&after).all(|(p, q)| (q.t - p.t - 2.0).abs() < 1e-9 && (q.d - p.d - 3.0).abs() < 1e-9));
    // Stretched by its own transform: drawn over its shown span.
    let mut w = s.clone();
    w.xf.sx = 200.0;
    let shown = crate::model::shape_xf::applied(&w, 1.0).into_owned();
    let (f0, f1) = (phys::Frame::of(&s).unwrap(), phys::Frame::of(&shown).unwrap());
    let wide = phys::path_points(&shown, &shown.tangents[0]).unwrap();
    assert!((wide.last().unwrap().t - f1.t1).abs() < 1e-9 && f1.t1 - f1.t0 > 1.5 * (f0.t1 - f0.t0));
}

#[test]
fn a_curve_signal_turns_with_its_shape() {
    // Held from its end round to its start: a shape moved whole turns its signal with it.
    let s = zigzag(0);
    let c = phys::solved_curve(&s, &phys::Tangent { settings: phys::Settings { inertia: 0.5, friction: 0.2, ..Default::default() }, ..phys::Tangent::new(0, false) }).unwrap();
    let (beats, n) = (16.0, 256usize);
    let sig = phys::curve_signal(&[&s], &c, beats, n);
    let shift = 40usize;
    let turned = phys::curve_signal(&[&s.shifted(beats * shift as f64 / n as f64, 0.0)], &c, beats, n);
    for k in 0..n {
        assert!((turned[(k + shift) % n] - sig[k]).abs() < 1e-4, "at {k}");
    }
}
