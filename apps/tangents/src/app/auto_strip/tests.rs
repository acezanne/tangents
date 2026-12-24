use super::*;
use crate::app::matrix::tests::{bounce, content, live, max_diff, rms};
use crate::app::roll::tests_support::app as base;
use crate::model::project::ProjectFile;
use crate::model::transform::Mods;

pub(in crate::app) const H: f32 = BODY_H;

/// Four bars on the canvas, a piano roll track beside the drums and the synth.
pub(in crate::app) fn app() -> Tangents {
    let mut a = base();
    let _ = a.update(Message::SetEditor(Editor::Canvas));
    let _ = a.update(Message::AddRollTrack);
    a.studio.action("setup", |s, k| s.set_bars(k, 4)).unwrap();
    let _ = a.update(Message::Scrolled);
    a.studio.reset_history();
    a
}

/// The canvas instrument, the piano roll, the drums.
fn kinds(a: &Tangents) -> [u64; 3] {
    [a.studio.instruments()[0].track.0, a.studio.roll_tracks()[0].track.0, a.studio.base_drums.0]
}

fn send(a: &mut Tangents, t: u64, m: AutoMsg) {
    let _ = a.update(Message::Autos(t, m));
}

/// A tab on track `t`'s parameter called `name`, chosen.
pub(in crate::app) fn add(a: &mut Tangents, t: u64, name: &str) -> TabId {
    let target = a.auto_offers(t).into_iter().find(|o| o.param == name).unwrap().target;
    send(a, t, AutoMsg::Add(target));
    a.auto_chosen(t).unwrap()
}

/// Where bar `bar` (from 0) and height `v` are on the strip.
fn at(a: &Tangents, bar: f64, v: f32) -> Point {
    let x = a.view.vp.x_of((bar * a.studio.ticks_per_bar() as f64) as i64);
    Point::new(x, PAD + (1.0 - v) * (H - 2.0 * PAD))
}

fn curve(a: &mut Tangents, t: u64, i: CurveInput) {
    send(a, t, AutoMsg::Input(StripInput::Curve(i)));
}

/// A drag with the tool in hand.
pub(in crate::app) fn drag(a: &mut Tangents, t: u64, from: (f64, f32), to: (f64, f32)) {
    let (size, mods) = (Size::new(1000.0, H), Mods::default());
    let (p, q) = (at(a, from.0, from.1), at(a, to.0, to.1));
    curve(a, t, CurveInput::Press { at: p, size, double: false, mods });
    curve(a, t, CurveInput::Drag { at: q, size, mods });
    curve(a, t, CurveInput::Release { at: q, size });
}

/// What tab `id` says at bar `bar` (0…1).
pub(in crate::app) fn heard(a: &Tangents, id: &TabId, bar: f64) -> f32 {
    let tab = a.auto_tabs(id.target.track).into_iter().find(|x| x.id.target == id.target).unwrap();
    a.auto_heard(&tab).at(bar * a.studio.ticks_per_bar() as f64)
}

fn near(a: f32, b: f32) -> bool {
    (a - b).abs() < 0.02
}

fn names(a: &Tangents, t: u64) -> Vec<String> {
    a.auto_tabs(t).into_iter().map(|x| x.name).collect()
}

/// An old timeline lane on the synth's cutoff, up over the arrangement.
fn old_lane(a: &mut Tangents) -> u64 {
    let t = a.studio.instruments()[0].track;
    let end = a.studio.samples_at(a.studio.total_ticks());
    a.studio
        .action("lane", |s, k| {
            s.write_point_of(k, t, "cutoff", 0, 200.0, None)?;
            s.write_point_of(k, t, "cutoff", end / 2, 8000.0, None).map(drop)
        })
        .unwrap();
    let _ = a.update(Message::Scrolled);
    a.studio.reset_history();
    t.0
}

#[test]
fn every_kind_of_track_has_its_strip_all_first_and_tabs_come_and_go() {
    for k in 0..3 {
        let mut a = app();
        let t = kinds(&a)[k];
        let key = a.auto_key(t);
        assert_eq!(key == CANVAS, k == 0, "the canvas instruments share one lane");
        assert!(!a.autos_open(key) && a.auto_chosen(t).is_none(), "folded with nothing in it, on all");
        // Folded, only a drum track's takes a row of its own: the others lie over the lane.
        assert_eq!(a.auto_strip_h(key), if k == 2 { FOLD_H } else { 0.0 });
        let (minis, dotted, word) = a.auto_grip_shows(key, false);
        assert!(minis.is_empty() && dotted && !word, "a dotted curve, no word");
        send(&mut a, t, AutoMsg::Over(true));
        assert!(a.auto_grip_shows(key, false).2, "the word under the pointer");
        send(&mut a, t, AutoMsg::Over(false));
        assert!(!a.auto_grip_shows(key, false).2 && a.auto_grip_shows(key, true).2, "and while open");
        let volume = a.target_travel(&Target { track: t, what: What::Volume }).unwrap();
        let v = add(&mut a, t, "volume");
        assert!(a.autos_open(key), "open now");
        assert!(near(heard(&a, &v, 1.5), volume), "flat where the control stands");
        let p = add(&mut a, t, "pan");
        assert_eq!(names(&a, t), ["volume", "pan"], "in the order they were made");
        let (minis, dotted, _) = a.auto_grip_shows(key, false);
        assert_eq!((minis.len(), dotted), (2, false), "its curves in place of the dotted one");
        assert!(a.auto_offers(t).iter().all(|o| o.target != v.target && o.target != p.target), "+ offers what has no tab");
        let first = a.auto_offers(t)[0].param.clone();
        let rate = add(&mut a, t, &first);
        assert_eq!(a.auto_tabs(t).len(), 3);
        // One off: kept, dim, the others as they were.
        send(&mut a, t, AutoMsg::Enable(p.clone(), false));
        assert_eq!(a.auto_tabs(t).iter().map(|x| x.on).collect::<Vec<_>>(), [true, false, true]);
        let _ = a.update(Message::Undo);
        assert!(a.auto_tabs(t)[1].on, "one step");
        // The chosen one taken away: back to all; undone, there again.
        send(&mut a, t, AutoMsg::Remove(rate));
        assert_eq!(names(&a, t), ["volume", "pan"]);
        assert!(a.auto_chosen(t).is_none());
        let _ = a.update(Message::Undo);
        assert_eq!(a.auto_tabs(t).len(), 3);
        // Kept with the project, and folds and heights too.
        send(&mut a, t, AutoMsg::Drag(-40.0));
        send(&mut a, t, AutoMsg::DragEnd);
        send(&mut a, t, AutoMsg::Fold);
        let json = serde_json::to_string(&a.projects.meta).unwrap();
        let back: ProjectFile = serde_json::from_str(&json).unwrap();
        assert_eq!(auto_tabs::tabs_of(&back.matrix, t), a.auto_ids(t));
        assert_eq!(back.autos[&key].open, Some(false));
        assert!(back.autos[&key].h.unwrap() > BODY_H);
    }
}

#[test]
fn what_a_control_makes_elsewhere_is_a_tab_and_a_file_without_strips_loads() {
    let mut a = app();
    let t = kinds(&a)[2];
    a.edit_matrix("elsewhere", |m| {
        let id = m.add_curve();
        m.add_row(matrix::Source::Curve { id }, vec![Target { track: t, what: What::Pan }, Target { track: t, what: What::Volume }]).unwrap();
    });
    assert_eq!(names(&a, t), ["pan", "volume"]);
    assert!(a.autos_open(t), "open by itself");
    let mut json = serde_json::to_value(&a.projects.meta).unwrap();
    json.as_object_mut().unwrap().remove("autos");
    let back: ProjectFile = serde_json::from_value(json).unwrap();
    assert!(back.autos.is_empty());
    // Drawing on one of two that share a curve leaves the other's.
    let tabs = a.auto_ids(t);
    send(&mut a, t, AutoMsg::Tab(Some(tabs[0].clone())));
    a.mx.tool = CanvasTool::Line;
    drag(&mut a, t, (0.0, 1.0), (4.0, 1.0));
    assert!(near(heard(&a, &tabs[0], 2.0), 1.0) && near(heard(&a, &tabs[1], 2.0), 0.5));
    let _ = a.update(Message::Undo);
    assert_eq!(a.auto_ids(t), tabs, "one step, the split with it");
}

#[test]
fn a_line_drawn_lands_on_the_grid_and_steps_on_their_values() {
    let mut a = app();
    let t = kinds(&a)[1];
    let id = add(&mut a, t, "volume");
    a.mx.tool = CanvasTool::Line;
    drag(&mut a, t, (1.01, 0.0), (2.01, 1.0));
    assert!(near(heard(&a, &id, 1.0), 0.0) && near(heard(&a, &id, 1.5), 0.5) && near(heard(&a, &id, 1.98), 0.98));
    let strokes = a.auto_strokes(&id).to_vec();
    assert!((strokes.last().unwrap().anchors[0].at.t - 0.25).abs() < 1e-9, "on the bar line");
    assert!(a.studio.engine.can_undo());
    let _ = a.update(Message::Undo);
    assert_eq!(a.auto_strokes(&id).len(), 1, "one step");
    // A press that drew nothing is none.
    let before = a.projects.meta.matrix.clone();
    drag(&mut a, t, (1.0, 0.5), (1.0, 0.5));
    assert_eq!(a.projects.meta.matrix, before);
    // A parameter in steps.
    let stepped = a.auto_offers(t).into_iter().find(|o| a.auto_levels(&o.target) > 2).unwrap();
    let n = a.auto_levels(&stepped.target) as f32 - 1.0;
    send(&mut a, t, AutoMsg::Add(stepped.target));
    let id = a.auto_chosen(t).unwrap();
    drag(&mut a, t, (0.0, 0.0), (4.0, 1.0));
    for k in 0..40 {
        let v = heard(&a, &id, f64::from(k) / 10.0) * n;
        assert!((v - v.round()).abs() < 1e-4, "{v}");
    }
}

#[test]
fn a_drawn_curve_is_heard_in_its_time_live_and_bounced_and_off_is_not() {
    let mut a = app();
    content(&mut a);
    let base = bounce(&a);
    // (The notes are the piano roll track's.)
    let [_, roll, drums] = kinds(&a);
    for t in [drums, roll] {
        add(&mut a, t, "volume");
        a.mx.tool = CanvasTool::Line;
        drag(&mut a, t, (2.0, 0.0), (4.0, 0.0));
    }
    let got = bounce(&a);
    let half = base.len() / 2;
    assert!(rms(&base[half..]) > 1e-3);
    assert!(max_diff(&got[..half - 2048], &base[..half - 2048]) < 0.02, "before it, as it was");
    // (Tails of what sounded before it ring out first.)
    assert!(rms(&got[half + 48_000..]) < 1e-3, "silent from bar 3 on: {}", rms(&got[half + 48_000..]));
    let n = got.len();
    assert!(max_diff(&live(&mut a, n, 512, |_, _, _| {}), &got) < 1e-3, "live as bounced");
    for t in [drums, roll] {
        let id = a.auto_chosen(t).unwrap();
        send(&mut a, t, AutoMsg::Enable(id, false));
    }
    assert!(max_diff(&bounce(&a), &base) < 1e-4, "off");
}

#[test]
fn an_old_timeline_lane_is_a_tab_and_the_first_edit_makes_it_a_curve() {
    let mut a = app();
    let t = old_lane(&mut a);
    assert_eq!(names(&a, t), ["cutoff"]);
    let id = a.auto_ids(t)[0].clone();
    assert_eq!(id.row, None);
    let range = a.resolve_target(&id.target).unwrap().range;
    assert!((heard(&a, &id, 1.0) - range.travel(4100.0)).abs() < 0.02, "as the lane goes, half way up");
    send(&mut a, t, AutoMsg::Tab(Some(id.clone())));
    // A click that changes nothing leaves it a lane.
    a.mx.tool = CanvasTool::Line;
    drag(&mut a, t, (1.0, 0.5), (1.0, 0.5));
    assert_eq!(a.auto_ids(t), std::slice::from_ref(&id));
    assert!(!a.studio.engine.can_undo());
    drag(&mut a, t, (3.0, 0.0), (4.0, 0.0));
    assert!(a.studio.lane_points(TrackId(t), "cutoff").is_empty(), "the lane is gone");
    let ids = a.auto_ids(t);
    assert!(ids.len() == 1 && ids[0].row.is_some());
    assert!((heard(&a, &id, 1.0) - range.travel(4100.0)).abs() < 0.02 && near(heard(&a, &id, 3.5), 0.0));
    let _ = a.update(Message::Undo);
    assert_eq!(a.auto_ids(t), std::slice::from_ref(&id), "one step back to the lane");
    assert_eq!(a.studio.lane_points(TrackId(t), "cutoff").len(), 2);
    // Turned off it is a curve too, off.
    send(&mut a, t, AutoMsg::Enable(id, false));
    assert!(!a.auto_tabs(t)[0].on && a.studio.lane_points(TrackId(t), "cutoff").is_empty());
}

#[test]
fn a_span_is_copied_cut_pasted_and_duplicated_within_a_tab_and_across() {
    let mut a = app();
    let [_, roll, drums] = kinds(&a);
    let id = add(&mut a, roll, "volume");
    a.mx.tool = CanvasTool::Line;
    drag(&mut a, roll, (0.0, 0.0), (1.0, 1.0));
    drag(&mut a, roll, (1.0, 0.5), (4.0, 0.5));
    let _ = a.update(Message::SetCanvasTool(CanvasTool::Select));
    assert_ne!(a.view.canvas_tool, CanvasTool::Select, "the strip's tool, not the canvas'");
    // Over nothing: a span.
    drag(&mut a, roll, (0.0, 0.95), (1.0, 0.95));
    let bar = a.studio.ticks_per_bar() as f64;
    assert_eq!(a.autos.span, Some((0.0, bar)));
    let _ = a.update(Message::Duplicate);
    assert!(near(heard(&a, &id, 1.25), 0.25) && near(heard(&a, &id, 1.75), 0.75) && near(heard(&a, &id, 2.5), 0.5));
    assert_eq!(a.autos.span, Some((bar, 2.0 * bar)), "the copy is selected: again goes on");
    let _ = a.update(Message::Duplicate);
    assert!(near(heard(&a, &id, 2.25), 0.25) && near(heard(&a, &id, 3.5), 0.5));
    let _ = a.update(Message::Undo);
    let _ = a.update(Message::Undo);
    assert!(near(heard(&a, &id, 1.25), 0.5), "a step each");
    // Copied, pasted on another track's tab: the playhead's bar (the first).
    a.autos.span = Some((0.5 * bar, bar));
    let _ = a.update(Message::Copy);
    let pan = add(&mut a, drums, "pan");
    let _ = a.update(Message::Paste);
    assert!(near(heard(&a, &pan, 0.25), 0.5) && near(heard(&a, &pan, 0.75), 0.75), "its place in the bar, its place in the range");
    let _ = a.update(Message::Undo);
    assert!(near(heard(&a, &pan, 0.75), 0.5));
    // Cut: what came before holds.
    send(&mut a, roll, AutoMsg::Tab(Some(id.clone())));
    a.autos.span = Some((0.5 * bar, bar));
    let _ = a.update(Message::Cut);
    assert!(near(heard(&a, &id, 0.75), 0.5) && near(heard(&a, &id, 0.25), 0.25));
    let _ = a.update(Message::Undo);
    assert!(near(heard(&a, &id, 0.75), 0.75));
    // Without the keys, they are the notes' again.
    let _ = a.update(Message::Escape);
    let _ = a.update(Message::Escape);
    assert_eq!(a.view.focus, Focus::Notes);
    let before = a.projects.meta.matrix.clone();
    let _ = a.update(Message::Duplicate);
    assert_eq!(a.projects.meta.matrix, before);
}

#[test]
fn the_canvas_lane_opens_the_selected_instruments_group() {
    let mut a = app();
    a.add_instrument();
    let _ = a.update(Message::Scrolled);
    let insts: Vec<u64> = a.studio.instruments().iter().map(|i| i.track.0).collect();
    assert_eq!(insts.len(), 2);
    assert!(insts.iter().all(|t| a.auto_key(*t) == CANVAS));
    add(&mut a, insts[0], "volume");
    assert_eq!(a.studio.active, 0, "its group opened with it");
    add(&mut a, insts[1], "pan");
    assert_eq!(a.studio.active, 1);
    assert_eq!((names(&a, insts[0]), names(&a, insts[1])), (vec!["volume".into()], vec!["pan".into()]), "a + each");
    assert!(a.list_compact(), "the list gives way to the lane");
    // Selecting the other: its group, and the keys are the canvas' again.
    a.set_active(0);
    let _ = a.update(Message::Scrolled);
    assert_eq!(a.view.focus, Focus::Notes);
    // A label's click does too.
    let tab = a.auto_chosen(insts[1]);
    send(&mut a, insts[1], AutoMsg::Tab(tab));
    assert_eq!(a.studio.active, 1);
    send(&mut a, CANVAS, AutoMsg::Fold);
    assert_eq!(a.canvas_lane_h(), 0.0, "over the canvas");
    assert!(a.canvas_grip_h() > FOLD_H, "the list makes room for its handle");
    assert!(!a.list_compact());
}

#[test]
fn the_canvas_keeps_its_least_height_and_the_list_fits_at_both_sizes() {
    use crate::app::fit_lanes::CANVAS_MIN_H;
    // What the editors' column gets of a 640 and a 900 point window.
    for h in [500.0, 760.0] {
        let mut a = app();
        let t = kinds(&a)[0];
        a.editors_h.set(h);
        add(&mut a, t, "volume");
        a.editors_h.set(h);
        let _ = a.update(Message::Scrolled);
        let above = a.key_panel_h() + a.chords_h();
        let canvas = h - above - a.lanes_natural_h().min(a.lanes_room(h)) - a.canvas_lane_h();
        assert!(canvas >= CANVAS_MIN_H - 0.5, "at {h}: {canvas}");
        assert!(canvas >= crate::model::notes::RULER_H + 20.0 * a.studio.instruments().len() as f32, "the compact rows fit");
    }
}

#[test]
fn a_strip_nobody_opened_shuts_for_room_before_a_track_folds() {
    let mut a = app();
    let [_, roll, drums] = kinds(&a);
    a.edit_matrix("elsewhere", |m| {
        let id = m.add_curve();
        m.add_row(matrix::Source::Curve { id }, vec![Target { track: drums, what: What::Pan }]).unwrap();
    });
    assert!(a.autos_open(drums));
    let rest = a.key_panel_h() + a.chords_h() + CANVAS_MIN;
    a.editors_h.set(a.lanes_natural_h() + rest - 20.0);
    a.lane_fit_follow();
    assert!(!a.autos_open(drums), "shut");
    assert!(!a.drum_folded(drums) && !a.rolls_ui.folded.contains(&roll), "the tracks as they were");
}
/// In a small window an opened strip is in view: the grid above it gives, only as shown.
#[test]
fn an_opened_strip_is_in_view_in_a_small_window() {
    for k in 0..3 {
        let mut a = app();
        let t = kinds(&a)[k];
        a.editors_h.set(498.0);
        a.lane_fit_follow();
        add(&mut a, t, "volume");
        let _ = a.update(Message::Scrolled);
        assert!(a.lanes_natural_h() <= a.lanes_room(498.0) + 1.0, "track {k}: {} in {}", a.lanes_natural_h(), a.lanes_room(498.0));
        let heights = a.projects.meta.heights.clone();
        a.editors_h.set(1200.0);
        a.lane_fit_follow();
        assert!(a.autos.grid_gives.is_empty() && a.autos.strip_gives.is_empty(), "room again");
        assert_eq!(a.projects.meta.heights, heights);
    }
}

const CANVAS_MIN: f32 = crate::app::fit_lanes::CANVAS_MIN_H;

#[test]
fn it_stands_under_the_links_strip() {
    let mut a = app();
    let [_, _, drums] = kinds(&a);
    let t = TrackId(drums);
    let bar = a.studio.ticks_per_bar();
    a.studio.action("hit", |s, k| s.add_drum_hits(k, t, &[(0, 3 * bar, 240, 100, 0)])).unwrap();
    let _ = a.update(Message::Scrolled);
    let grid = a.track_h(t);
    let _ = a.update(Message::Canvas(crate::ui::canvas::CanvasInput::Bars(crate::model::bars::BarStep::Add)));
    assert!(a.link_strip_h(t) > 0.0, "the bars are linked");
    add(&mut a, drums, "volume");
    assert_eq!(a.track_h(t), grid, "the grid and its links' strip as tall as before");
    assert_eq!(a.lane_h(t), grid + HEAD_H + BODY_H, "the automation under both");
}

/// [`app`] with an audio track playing a steady tone.
fn with_audio(root: &crate::tempdir::TempDir) -> (Tangents, u64) {
    let mut a = app();
    let p = root.join("tone.wav");
    // (48 kHz, 16-bit mono.)
    let samples: Vec<u8> = (0..48_000 * 9).map(|i| ((f64::from(i) * 220.0 * std::f64::consts::TAU / 48_000.0).sin() * 6500.0) as i16).flat_map(i16::to_le_bytes).collect();
    let n = samples.len() as u32;
    let head: [&[u8]; 10] = [
        b"RIFF",
        &(36 + n).to_le_bytes(),
        b"WAVEfmt ",
        &16u32.to_le_bytes(),
        &[1, 0, 1, 0],
        &48_000u32.to_le_bytes(),
        &96_000u32.to_le_bytes(),
        &[2, 0, 16, 0],
        b"data",
        &n.to_le_bytes(),
    ];
    std::fs::write(&p, [head.concat(), samples].concat()).unwrap();
    let t = a.studio.action("audio", |s, k| s.import_audio(k, p.to_str().unwrap())).unwrap();
    let _ = a.update(Message::Scrolled);
    a.studio.reset_history();
    (a, t.0)
}

#[test]
fn an_audio_tracks_strip_opens_on_its_gain_and_makes_nothing_until_it_is_drawn_on() {
    let root = crate::tempdir::TempDir::new("autos-gain");
    let (mut a, t) = with_audio(&root);
    let clean = a.projects.meta.matrix.clone();
    assert!(!a.autos_open(t), "folded with nothing drawn");
    assert!(a.auto_minis(t).is_empty(), "nothing drawn, no miniature");
    assert_eq!(a.lane_h(TrackId(t)), a.track_h(TrackId(t)), "its handle is over it");
    send(&mut a, t, AutoMsg::Fold);
    assert!(a.autos_open(t));
    let gain = a.auto_chosen(t).unwrap();
    assert_eq!((names(&a, t), gain.target.what.clone()), (vec!["gain".to_string()], What::Gain), "after all, chosen");
    assert!(near(heard(&a, &gain, 1.0), 0.5), "flat in the middle");
    assert!(a.auto_offers(t).iter().all(|o| o.target.what != What::Gain) && a.auto_offers(t).iter().any(|o| o.param == "volume"));
    // A press that draws nothing, as looking: nothing made.
    a.mx.tool = CanvasTool::Select;
    let (size, mods) = (Size::new(1000.0, H), Mods::default());
    let p = at(&a, 1.0, 0.5);
    curve(&mut a, t, CurveInput::Press { at: p, size, double: false, mods });
    curve(&mut a, t, CurveInput::Release { at: p, size });
    assert_eq!(a.projects.meta.matrix, clean, "the matrix as it was");
    assert!(!a.studio.engine.can_undo(), "no step");
    // Another added goes after it.
    add(&mut a, t, "volume");
    assert_eq!(names(&a, t), ["gain", "volume"]);
    let _ = a.update(Message::Undo);
    // The first line makes its curve, one step.
    send(&mut a, t, AutoMsg::Tab(Some(gain.clone())));
    a.mx.tool = CanvasTool::Line;
    drag(&mut a, t, (0.0, 0.0), (4.0, 1.0));
    let made = a.auto_chosen(t).unwrap();
    assert!(made.row.is_some() && near(heard(&a, &made, 2.0), 0.5) && heard(&a, &made, 3.5) > 0.8);
    assert_eq!(a.auto_minis(t).len(), 1);
    let _ = a.update(Message::Undo);
    assert_eq!(a.projects.meta.matrix, clean, "one step back: ready again");
    assert_eq!(a.auto_chosen(t), Some(gain.clone()));
    // Taken away it stays away, saved with the project; "+" has it again.
    send(&mut a, t, AutoMsg::Remove(gain));
    assert!(a.auto_tabs(t).is_empty() && a.auto_chosen(t).is_none());
    send(&mut a, t, AutoMsg::Fold);
    send(&mut a, t, AutoMsg::Fold);
    assert!(a.auto_tabs(t).is_empty(), "not back by itself");
    let back: ProjectFile = serde_json::from_str(&serde_json::to_string(&a.projects.meta).unwrap()).unwrap();
    assert!(back.autos[&t].no_gain);
    assert!(add(&mut a, t, "gain").row.is_some());
}

#[test]
fn a_gain_curve_plays_alike_live_and_bounced_and_the_slider_is_a_bound_control() {
    use crate::app::bind::{BoundEvent, BoundInput};
    use crate::ui::knob::KnobInput;
    let root = crate::tempdir::TempDir::new("autos-gain-heard");
    let (mut a, t) = with_audio(&root);
    let track = TrackId(t);
    let target = Target { track: t, what: What::Gain };
    let axes = vec![vec![target.clone()]];
    let knob = |a: &mut Tangents, k: KnobInput| {
        let _ = a.update(Message::Bound(Box::new(BoundEvent { axes: axes.clone(), input: BoundInput::Knob(k), host: None, apply: None })));
    };
    // Its ends, its middle, a reset, a step.
    assert_eq!((a.studio.gain(track), a.target_travel(&target)), (1.0, Some(0.5)));
    let solo = crate::app::mixer::MixMsg::Solo(crate::model::mix::Channel::Audio(t));
    let _ = a.update(Message::Mix(solo));
    let plain = bounce(&a);
    for (dy, want, says) in [(10_000.0, 0.0, "off"), (-20_000.0, 2.0, "+6.0 db")] {
        knob(&mut a, KnobInput::Begin);
        knob(&mut a, KnobInput::Drag { dy, fine: false });
        knob(&mut a, KnobInput::End);
        assert_eq!(a.studio.gain(track), want);
        assert_eq!(a.binding(axes.clone(), "gain", None).unwrap().axes[0].readout(), says);
        let (now, was) = (rms(&bounce(&a)), rms(&plain));
        assert!((now - was * want as f32).abs() < 1e-3, "{says}: {now} of {was}");
    }
    let copy = a.duplicate_track(track).unwrap();
    assert_eq!(a.studio.gain(copy), 2.0, "the copy's too");
    let _ = a.update(Message::Undo);
    knob(&mut a, KnobInput::Reset);
    assert_eq!(a.studio.gain(track), 1.0);
    assert!(a.studio.engine.session().edit.values.keys().all(|k| !k.starts_with("track.gain.")), "as an older project has it");
    // Up from silence to twice as loud over the four bars.
    send(&mut a, t, AutoMsg::Fold);
    a.mx.tool = CanvasTool::Line;
    drag(&mut a, t, (0.0, 0.0), (4.0, 1.0));
    let out = bounce(&a);
    let n = out.len();
    let part = |x: &[f32], at: f64| rms(&x[(n as f64 * at) as usize..(n as f64 * (at + 0.01)) as usize]);
    for at in [0.25, 0.5, 0.75] {
        assert!((part(&out, at) / part(&plain, at) - 2.0 * at as f32).abs() < 0.05, "at {at}");
    }
    assert!(max_diff(&live(&mut a, n, 256, |_, _, _| {}), &out) < 1e-4, "live as bounced");
}

#[test]
fn folded_a_strip_is_its_label_and_a_miniature_of_each_curve() {
    let mut a = app();
    let [synth, roll, drums] = kinds(&a);
    let ink = crate::ui::drums::row_name_ink();
    for t in [synth, roll, drums] {
        add(&mut a, t, "volume");
        let pan = add(&mut a, t, "pan");
        send(&mut a, t, AutoMsg::Enable(pan, false));
        let key = a.auto_key(t);
        a.open_autos(key, false);
        let minis = a.auto_minis(key);
        assert_eq!(minis.iter().map(|m| m.color == ink).collect::<Vec<_>>(), [true, false], "in the label's colour, one off fainter");
        // Only when the curve changes is it another picture.
        assert_eq!(a.auto_minis(key).iter().map(|m| m.id).collect::<Vec<_>>(), minis.iter().map(|m| m.id).collect::<Vec<_>>());
        let first = a.auto_ids(t)[0].clone();
        a.edit_auto(&first, "look", |_| auto_tabs::flat(0.9));
        let after = a.auto_minis(key);
        assert!(after[0].id != minis[0].id && after[1].id == minis[1].id);
    }
    // The canvas' lane: every instrument's.
    let _ = a.update(Message::AddInstrument);
    let other = a.studio.instruments()[1].track.0;
    add(&mut a, other, "volume");
    a.open_autos(CANVAS, false);
    assert_eq!(a.auto_minis(CANVAS).len(), 3);
}

/// The folded handle over a piano roll's lane: a press beside it is the lane's, one on it opens
/// the strip, and a drag up from it goes on to its release.
#[test]
fn the_handle_over_a_lane_takes_only_its_own_presses_and_drags_open() {
    let Ok(mut look) = crate::look::Look::new(app()) else { return };
    look.settle(&[]);
    let t = look.app.studio.roll_tracks()[0].track;
    struct Lane(Option<iced::Rectangle>);
    impl iced::advanced::widget::Operation for Lane {
        fn traverse(&mut self, operate: &mut dyn FnMut(&mut dyn iced::advanced::widget::Operation)) {
            operate(self);
        }
        fn container(&mut self, id: Option<&iced::advanced::widget::Id>, bounds: iced::Rectangle) {
            if id == Some(&iced::advanced::widget::Id::new(crate::app::roll_tracks::LANE_ID)) {
                self.0 = Some(bounds);
            }
        }
    }
    let handle = |look: &mut crate::look::Look| {
        let mut lane = Lane(None);
        look.operate(&mut lane);
        let r = lane.0.expect("the lane");
        Point::new(r.x + GUTTER + OVER_PAD + 10.0, r.y + r.height - OVER_PAD - FOLD_H / 2.0)
    };
    let on = handle(&mut look);
    let beside = Point::new(on.x + 120.0, on.y);
    let is_lane = |m: &Message| matches!(m, Message::OnRoll(..));
    assert!(look.press_messages(beside).iter().any(is_lane), "the lane's");
    look.settle(&[iced::Event::Mouse(iced::mouse::Event::ButtonReleased(iced::mouse::Button::Left))]);
    assert!(!look.press_messages(on).iter().any(is_lane), "the handle's");
    look.settle(&[iced::Event::Mouse(iced::mouse::Event::ButtonReleased(iced::mouse::Button::Left))]);
    assert!(look.app.autos_open(t.0), "a click opens it");
    look.app.open_autos(t.0, false);
    look.app.projects.set_auto_view(t.0, |v| v.h = None);
    std::thread::sleep(crate::ui::drag_value::DOUBLE + std::time::Duration::from_millis(30));
    look.settle(&[]);
    let on = handle(&mut look);
    look.step(&format!("drag={},{},{},{},{},{},{},{}", on.x, on.y, on.x, on.y - 30.0, on.x, on.y - 60.0, on.x, on.y - 90.0)).unwrap();
    assert!(look.app.autos_open(t.0) && look.app.view.resizing.is_none(), "open, and let go");
    assert_eq!(look.app.projects.meta.autos[&t.0].h, Some(90.0), "all of the drag");
}
