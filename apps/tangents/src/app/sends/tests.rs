//! Canvas shapes' notes sent to other tracks: what is written, kept and undone, that what plays
//! is what is bounced, and the wiring in the window.

use super::*;
use crate::app::context::CtxMsg;
use crate::app::matrix_window::MatrixMsg;
use crate::app::roll::tests_support::app;
use crate::model::shapes::{Anchor, Pt};
use crate::state::Editor;
use crate::ui::canvas::CanvasInput;
use iced::keyboard::{self, Key, Location, Modifiers, key};
use iced::{Point, Rectangle};

fn line(inst: usize, from: f64, to: f64) -> Shape {
    Shape::new(inst, vec![Anchor::corner(Pt::new(0.0, from)), Anchor::corner(Pt::new(4.0, to))])
}

/// Two canvas instruments and a piano roll track, `shapes` on the canvas.
fn rig(shapes: Vec<Shape>) -> Tangents {
    let mut a = app();
    let _ = a.update(Message::SetEditor(Editor::Canvas));
    let _ = a.update(Message::Canvas(CanvasInput::Resized(iced::Size::new(1000.0, 600.0))));
    let _ = a.update(Message::AddInstrument);
    let _ = a.update(Message::AddRollTrack);
    a.edit_shapes("setup", shapes);
    a.studio.reset_history();
    a
}

fn send(a: &mut Tangents, shape: usize, t: TrackId) {
    let _ = a.update(Message::Ctx(CtxMsg::AddTarget(shape)));
    let _ = a.update(Message::Ctx(CtxMsg::SendNotes(t.0)));
}

fn inst(a: &Tangents, i: usize) -> TrackId {
    a.studio.instruments()[i].track
}

fn roll(a: &Tangents) -> TrackId {
    a.studio.roll_tracks()[0].track
}

fn clip(a: &Tangents, t: TrackId) -> soundcraft_engine::model::ClipId {
    let drums = a.studio.drum_tracks().into_iter().map(|d| (d.track, d.clip));
    let all = a.studio.instruments().into_iter().chain(a.studio.roll_tracks()).map(|i| (i.track, i.clip)).chain(drums);
    all.into_iter().find(|x| x.0 == t).unwrap().1
}

fn sent(a: &Tangents, t: TrackId) -> Vec<Gen> {
    a.studio.generated_of(clip(a, t))
}

/// Instrument `i`'s rendered notes (start, length, pitch).
fn rendered(a: &Tangents, i: usize) -> Vec<(i64, i64, u8)> {
    let mut v: Vec<_> = a.studio.rendered().iter().filter(|r| r.inst == i).map(|r| (r.key.start, r.key.length, r.key.pitch)).collect();
    v.sort_unstable();
    v
}

fn keys(g: &[Gen]) -> Vec<(i64, i64, u8)> {
    g.iter().map(|x| (x.start, x.length, x.pitch)).collect()
}

#[test]
fn a_shape_plays_on_a_layer_and_a_roll_as_on_its_own_instrument_one_undo_step_each() {
    let mut s = line(0, 0.0, 5.0);
    s.velocity = Some(61);
    let mut a = rig(vec![s]);
    let own = rendered(&a, 0);
    assert!(own.len() > 2);
    for t in [inst(&a, 1), roll(&a)] {
        send(&mut a, 0, t);
        assert_eq!(keys(&sent(&a, t)), own);
        assert!(sent(&a, t).iter().all(|g| g.velocity == 61 && !g.verbatim && g.var == 0));
        assert_eq!(rendered(&a, 0), own, "and still on its own");
        assert_eq!(a.shown_generated(t).len(), own.len(), "drawn as a pattern's");
        assert!(a.ctx.picking.is_none());
    }
    assert!(!a.generated_marks().is_empty(), "on the canvas, in the other layer's colour");
    // Not the hand's: nothing to select or edit.
    assert!(a.studio.notes_of(clip(&a, roll(&a))).is_empty());
    let (one, two) = (inst(&a, 1), roll(&a));
    let _ = a.update(Message::Undo);
    assert_eq!((sent(&a, one).len(), sent(&a, two).len()), (own.len(), 0));
    let _ = a.update(Message::Undo);
    assert!(sent(&a, one).is_empty() && a.projects.meta.matrix.rows.is_empty());
    let _ = a.update(Message::Redo);
    assert_eq!(keys(&sent(&a, one)), own);
    // The row's switch, and its removal.
    let id = a.projects.meta.matrix.rows[0].id;
    let _ = a.update(Message::Matrix(MatrixMsg::Enable(id)));
    assert!(sent(&a, one).is_empty());
    let _ = a.update(Message::Matrix(MatrixMsg::Enable(id)));
    assert_eq!(keys(&sent(&a, one)), own);
    let _ = a.update(Message::Matrix(MatrixMsg::Remove(id)));
    assert!(sent(&a, one).is_empty());
}

#[test]
fn sent_notes_follow_the_shape_and_go_with_it() {
    let mut a = rig(vec![line(0, 0.0, 5.0)]);
    let t = roll(&a);
    send(&mut a, 0, t);
    let before = sent(&a, t);
    a.edit_shapes("move", vec![line(0, 7.0, 3.0)]);
    assert_eq!(keys(&sent(&a, t)), rendered(&a, 0));
    assert_ne!(sent(&a, t), before);
    a.edit_shapes("gone", vec![]);
    assert!(sent(&a, t).is_empty());
    let _ = a.update(Message::Undo);
    let _ = a.update(Message::Undo);
    assert_eq!(sent(&a, t), before);
}

#[test]
fn a_shapes_own_instrument_is_refused_and_such_a_row_plays_nothing_more() {
    let mut a = rig(vec![line(0, 0.0, 5.0)]);
    let own = inst(&a, 0);
    let _ = a.update(Message::Ctx(CtxMsg::AddTarget(0)));
    assert!(!a.pick_sends_to(own) && a.pick_sends_to(inst(&a, 1)) && a.pick_sends_to(a.studio.base_drums));
    let _ = a.update(Message::Ctx(CtxMsg::SendNotes(own.0)));
    assert!(a.projects.meta.matrix.rows.is_empty() && a.ctx.picking.is_some(), "nothing made, still picking");
    // Made in the matrix window anyway: it says why it does nothing.
    let target = Target { track: own.0, what: What::Notes };
    a.edit_matrix("row", |m| {
        m.add_row(Source::Shape { index: 0 }, vec![target.clone()]);
    });
    assert!(sent(&a, own).is_empty());
    let row = a.projects.meta.matrix.rows[0].clone();
    assert_eq!(a.link_status(&row, &target), Some(OWN));
    // Nor does a curve or a track without notes.
    assert_eq!(a.send_status(&Source::Curve { id: 1 }, inst(&a, 1).0), Some(NOT_A_SHAPE));
    let _ = a.update(Message::AddAudio);
    let audio = a.audio[0].track;
    assert_eq!(a.send_status(&Source::Shape { index: 0 }, audio.0), Some(NO_NOTES));
    // Two rows on one track: each note once.
    let t = roll(&a);
    send(&mut a, 0, t);
    a.edit_matrix("twice", |m| {
        m.add_row(Source::Shape { index: 0 }, vec![Target { track: t.0, what: What::Notes }]);
    });
    assert_eq!(keys(&sent(&a, t)), rendered(&a, 0));
}

#[test]
fn a_drum_track_plays_what_its_map_or_general_midi_has_a_row_for() {
    let mut a = rig(vec![line(0, -14.0, 6.0)]);
    let t = a.studio.base_drums;
    send(&mut a, 0, t);
    let map = a.studio.drum_map_of(t);
    let mut want: Vec<(i64, u8)> =
        rendered(&a, 0).iter().filter_map(|n| crate::model::drum_take::row_for_note(map, n.2).map(|row| (n.0, map.note(row)))).collect();
    want.sort_unstable();
    want.dedup();
    assert!(!want.is_empty() && want.len() < rendered(&a, 0).len(), "some have a row, some none: {want:?}");
    let mut got: Vec<(i64, u8)> = sent(&a, t).iter().map(|g| (g.start, g.pitch)).collect();
    got.sort_unstable();
    assert_eq!(got, want);
    assert_eq!(a.studio.generated_hits_of(t).len(), want.len(), "each on a row of the grid");
}

#[test]
fn a_muted_group_sends_nothing_and_a_modulation_curve_plays_where_it_is_sent() {
    let mut s = line(0, 0.0, 5.0);
    s.group = vec![3];
    let mut other = line(0, 2.0, 4.0);
    other.group = vec![3];
    let mut a = rig(vec![s, other]);
    let t = roll(&a);
    send(&mut a, 0, t);
    assert!(!sent(&a, t).is_empty());
    a.projects.set_group_flags(vec![3], Vec::new());
    let shapes = a.canvas.shapes.clone();
    a.edit_shapes("mute", shapes.clone());
    a.studio.action("again", |_, _| Ok(())).unwrap();
    let key = a.studio.gesture("mute");
    a.rerender(&key).unwrap();
    a.studio.end_gesture();
    assert!(sent(&a, t).is_empty());
    let mut c = line(0, 0.0, 5.0);
    c.mod_curve = true;
    let mut a = rig(vec![c]);
    let (own, t) = (inst(&a, 0), roll(&a));
    send(&mut a, 0, t);
    assert!(rendered(&a, 0).is_empty() && !sent(&a, t).is_empty());
    let _ = a.update(Message::Ctx(CtxMsg::AddTarget(0)));
    assert!(a.pick_sends_to(own), "it does not play there by itself");
}

#[test]
fn a_shapes_timing_goes_along() {
    let mut s = line(0, 0.0, 5.0);
    s.nudge_ms = Some(12.0);
    let mut a = rig(vec![s]);
    let t = roll(&a);
    send(&mut a, 0, t);
    let nudges = a.studio.nudges_of(clip(&a, t));
    assert_eq!(nudges.len(), sent(&a, t).len());
    assert!(nudges.iter().all(|(id, ms)| id.0 == PATTERN_CHANNEL && (ms - 12.0).abs() < 1e-6));
    let id = a.projects.meta.matrix.rows[0].id;
    let _ = a.update(Message::Matrix(MatrixMsg::Remove(id)));
    assert!(a.studio.nudges_of(clip(&a, t)).is_empty());
}

#[test]
fn a_pattern_and_sent_notes_share_a_track_every_pass() {
    let mut a = rig(vec![line(0, 0.0, 5.0)]);
    let t = inst(&a, 1);
    let bars = a.studio.bars() as usize;
    // Twice as long as the arrangement.
    let text = format!("<{}{}>", "0 ".repeat(bars), "7 ".repeat(bars).trim_end());
    a.set_pattern(t, &text).unwrap_or_else(|e| panic!("{e:?}"));
    let made = sent(&a, t);
    send(&mut a, 0, t);
    let (all, total, own) = (sent(&a, t), a.studio.total_ticks(), rendered(&a, 0));
    assert!(made.iter().all(|g| all.contains(g)), "the pattern's stay");
    for pass in 0..2 {
        assert!(own.iter().all(|n| all.iter().any(|g| (g.start, g.pitch) == (n.0 + pass * total, n.2))), "pass {pass}");
    }
    let mut at: Vec<_> = all.iter().map(|g| (g.start, g.pitch)).collect();
    at.sort_unstable();
    at.dedup();
    assert_eq!(at.len(), all.len(), "none doubled");
}

#[test]
fn a_tracks_notes_are_a_target_in_the_matrix_but_no_automation() {
    let mut a = rig(vec![]);
    let _ = a.update(Message::AddAudio);
    for t in [inst(&a, 0), roll(&a), a.studio.base_drums] {
        let target = Target { track: t.0, what: What::Notes };
        assert_eq!(a.matrix_offers().iter().filter(|o| o.target == target).count(), 1);
        assert!(a.target_label(&target).ends_with(" · notes"));
        assert!(a.auto_offers(t.0).iter().all(|o| o.target != target));
    }
    let audio = a.audio[0].track;
    assert!(!a.matrix_offers().iter().any(|o| o.target == Target { track: audio.0, what: What::Notes }));
}

#[test]
fn a_duplicate_does_not_keep_what_was_sent_to_the_original() {
    let mut a = rig(vec![line(0, 0.0, 5.0)]);
    let t = roll(&a);
    send(&mut a, 0, t);
    let copy = a.duplicate_track(t).unwrap();
    assert!(sent(&a, copy).is_empty() && !sent(&a, t).is_empty());
}

#[test]
fn sends_survive_save_and_reopen_and_the_file_keeps_its_version() {
    use crate::app::Projects;
    use crate::model::project::{Store, VERSION};
    let root = crate::tempdir::TempDir::new("tangents-sends");
    let boot = || Projects::boot(Some(Store::new(root.to_path_buf())));
    let (studio, projects, _) = boot();
    let mut a = Tangents::with(studio, projects);
    a.dialogs = false;
    let _ = a.update(Message::SetEditor(Editor::Canvas));
    let _ = a.update(Message::AddRollTrack);
    a.edit_shapes("setup", vec![line(0, 0.0, 5.0)]);
    let (t, drums) = (roll(&a), a.studio.base_drums);
    send(&mut a, 0, t);
    send(&mut a, 0, drums);
    a.projects.save(&mut a.studio).unwrap();
    let (again, p, note) = boot();
    assert!(note.is_none());
    let b = Tangents::with(again, p);
    assert_eq!(b.projects.meta.version, VERSION);
    assert_eq!(b.projects.meta.matrix, a.projects.meta.matrix);
    assert_eq!((sent(&b, t), sent(&b, drums)), (sent(&a, t), sent(&a, drums)));
    assert!(!b.studio.engine.can_undo(), "nothing to repair");
    // How it is written.
    let row = serde_json::to_value(&b.projects.meta.matrix.rows[0].targets[0].target).unwrap();
    assert_eq!(row, serde_json::json!({"track": t.0, "what": {"kind": "notes"}}));
}

/// What a device hears from the start (left), one pass.
fn live(a: &Tangents, frames: usize) -> Vec<f32> {
    let (player, mut driver) = soundcraft_playback::Player::driven_at(a.studio.engine.session_arc(), a.studio.engine.session().sample_rate.hz());
    player.play(0, None, None);
    let mut out = Vec::new();
    while out.len() < frames {
        out.extend(driver.render(480).chunks(2).map(|f| f[0]));
    }
    out.truncate(frames);
    out
}

#[test]
fn what_plays_live_is_what_is_bounced() {
    let mut s = line(0, -14.0, 6.0);
    s.nudge_ms = Some(9.0);
    let mut a = rig(vec![s]);
    // The shape's own instrument silent: only what is sent sounds.
    let _ = a.update(Message::CanvasFlag(0, crate::app::canvas_list::Flag::Mute));
    let end = a.studio.samples_at(a.studio.total_ticks());
    let bounce = |a: &Tangents| {
        let x = soundcraft_mix::render_range(a.studio.engine.session(), soundcraft_time::Range::new(0, end), 512);
        x.into_iter().next().unwrap_or_default()
    };
    // (A new project's own drum hits sound throughout.)
    let without = bounce(&a);
    for t in [inst(&a, 1), roll(&a), a.studio.base_drums] {
        send(&mut a, 0, t);
        let off = bounce(&a);
        assert!(off.iter().zip(&without).any(|(x, y)| (x - y).abs() > 1e-3), "heard");
        let on = live(&a, off.len());
        // (The device starts a few frames in at most.)
        let diff = |lag: usize| (4096..off.len() - lag).map(|i| (on[i + lag] - off[i]).abs()).fold(0.0f32, f32::max);
        let d = (0..4).map(diff).fold(f32::MAX, f32::min);
        assert!(d < 1e-3, "live and bounced differ by {d}");
        let id = a.projects.meta.matrix.rows[0].id;
        let _ = a.update(Message::Matrix(MatrixMsg::Remove(id)));
    }
}

fn escape() -> Message {
    let k = Key::Named(key::Named::Escape);
    Message::Key(keyboard::Event::KeyPressed {
        key: k.clone(),
        modified_key: k,
        physical_key: key::Physical::Code(key::Code::Escape),
        location: Location::Standard,
        modifiers: Modifiers::empty(),
        text: None,
        repeat: false,
    })
}

/// The outlines in the window.
#[derive(Default)]
struct Boxes(Vec<Rectangle>);

impl iced::advanced::widget::Operation for Boxes {
    fn traverse(&mut self, operate: &mut dyn FnMut(&mut dyn iced::advanced::widget::Operation)) {
        operate(self);
    }
    fn container(&mut self, id: Option<&iced::advanced::widget::Id>, bounds: Rectangle) {
        if id == Some(&iced::advanced::widget::Id::new(SEND_ID)) {
            self.0.push(bounds);
        }
    }
}

#[test]
fn in_the_window_every_header_that_plays_notes_and_every_other_layer_is_a_click_away() {
    for size in ["1440x900", "960x640"] {
        let Ok(mut l) = crate::look::Look::new(Tangents::boot(None)) else {
            eprintln!("no GPU: skipped");
            return;
        };
        l.step(&format!("size={size}")).unwrap();
        let _ = l.app.update(Message::SetEditor(Editor::Canvas));
        let _ = l.app.update(Message::AddInstrument);
        let _ = l.app.update(Message::AddRollTrack);
        let _ = l.app.update(Message::AddAudio);
        l.app.edit_shapes("setup", vec![line(0, 0.0, 5.0)]);
        let _ = l.app.update(Message::SetEditor(Editor::Canvas));
        l.settle(&[]);
        let boxes = |l: &mut crate::look::Look| {
            let mut b = Boxes::default();
            l.operate(&mut b);
            b.0
        };
        assert!(boxes(&mut l).is_empty());
        let n = l.app.studio.roll_tracks().len() + l.app.studio.drum_tracks().len() + l.app.studio.instruments().len() - 1;
        let mut wired = std::collections::BTreeSet::new();
        for k in 0..n {
            let _ = l.app.update(Message::Ctx(CtxMsg::AddTarget(0)));
            l.settle(&[]);
            let b = boxes(&mut l);
            assert_eq!(b.len(), n, "{size}: the rolls, the drums and the other layer; no audio, not its own");
            let at = Point::new(b[k].x + b[k].width.min(300.0) / 2.0, b[k].center_y());
            let Some(m) = l.click_messages(at).into_iter().find(|m| format!("{m:?}").contains("SendNotes")) else {
                // Scrolled out of a small window: below its edge.
                assert!(size == "960x640" && b[k].center_y() > 500.0, "{size}: nothing at {:?}", b[k]);
                let _ = l.app.update(escape());
                continue;
            };
            let _ = l.app.update(m);
            assert!(l.app.ctx.picking.is_none());
            wired.insert(l.app.projects.meta.matrix.rows.last().unwrap().targets[0].target.track);
            l.settle(&[]);
            assert!(boxes(&mut l).is_empty(), "pick mode over");
        }
        assert_eq!(wired.len(), l.app.projects.meta.matrix.rows.len());
        assert!(size == "960x640" || wired.len() == n);
        // Escape leaves without a row.
        let rows = l.app.projects.meta.matrix.rows.len();
        let _ = l.app.update(Message::Ctx(CtxMsg::AddTarget(0)));
        let _ = l.app.update(escape());
        l.settle(&[]);
        assert!(boxes(&mut l).is_empty() && l.app.projects.meta.matrix.rows.len() == rows);
    }
}

#[test]
fn a_tangents_ball_can_be_sent_and_the_target_button_ends_what_it_began() {
    let mut a = rig(vec![line(0, 0.0, 5.0)]);
    a.view.shape_sel = vec![0];
    let _ = a.update(Message::Phys(crate::app::physics::PhysMsg::Add));
    let id = a.canvas.shapes[0].tangents[0].id;
    a.physics_edit("free", |_, shapes| shapes[0].tangents[0].notes = false);
    let _ = a.update(Message::Phys(crate::app::physics::PhysMsg::Pick(id, None)));
    let t = roll(&a);
    assert!(a.pick_sends_to(t));
    let _ = a.update(Message::Ctx(CtxMsg::SendNotes(t.0)));
    assert!(a.projects.meta.matrix.rows.iter().any(|r| r.source == Source::Tangent { id } && r.targets[0].target.what == What::Notes));
    assert!(!sent(&a, t).is_empty());
    let _ = a.update(Message::Ctx(CtxMsg::AddTarget(0)));
    assert!(a.ctx.picking.is_some());
    let _ = a.update(Message::Ctx(CtxMsg::PickEnd));
    assert!(a.ctx.picking.is_none());
}

#[test]
fn a_shapes_slide_bends_the_layer_and_the_roll_it_is_sent_to_but_no_drums() {
    let mut s = line(0, 0.0, 5.0);
    s.anchors[0].note = Some(crate::model::shapes::NoteMark { slide_out: Some(1.0), ..Default::default() });
    let mut a = rig(vec![s]);
    assert!(a.studio.has_slides(clip(&a, inst(&a, 0))));
    let (layer, roll, drums) = (inst(&a, 1), roll(&a), a.studio.base_drums);
    for t in [layer, roll, drums] {
        send(&mut a, 0, t);
    }
    let bends = |a: &Tangents, t| a.studio.has_slides(clip(a, t));
    assert!(bends(&a, layer) && bends(&a, roll) && !bends(&a, drums));
    for _ in 0..3 {
        let _ = a.update(Message::Undo);
    }
    assert!(!bends(&a, layer) && !bends(&a, roll));
}

#[test]
fn a_session_unrolls_notes_sent_to_a_part_where_the_arrangement_has_them() {
    use crate::model::unroll::{Ev, Event};
    let mut a = rig(vec![line(0, 0.0, 5.0)]);
    // A part of four bars, a note a bar, over the arrangement.
    let t = crate::app::parts::tests::give_part(&mut a, 4);
    send(&mut a, 0, t);
    let want = rendered(&a, 0);
    let (start, end) = a.studio.loop_range();
    let (rate, frames) = (a.studio.engine.session().sample_rate.hz(), u64::try_from(end - start).unwrap());
    let meta = crate::model::sessions::SessionMeta {
        format: 1,
        id: "s".into(),
        project: a.projects.meta.id.clone(),
        name: "session 1".into(),
        number: 1,
        created: 0,
        start_step: None,
        rate,
        frames,
        seconds: frames as f64 / f64::from(rate),
        bars: a.studio.bars() as f64,
        bpm: a.studio.bpm(),
        beats_per_bar: 4,
        loop_bars: a.studio.bars(),
        passes: 1,
        edited: false,
        complete: true,
        recovered: false,
        dropped: 0,
        latency_ms: None,
        mastering: None,
        summary: Default::default(),
    };
    let (arr, _) = crate::app::unroll::unroll(&a, &meta, &[Event { f: 0, ev: Ev::Start { pos: start } }]);
    let mut notes: Vec<(i64, u8)> = Vec::new();
    for c in arr.track(t).unwrap().clips() {
        if let soundcraft_engine::model::ClipContent::Midi { sequence } = &c.content {
            notes.extend(sequence.notes.iter().filter(|n| soundcraft_mix::PATTERN_CHANNELS.contains(&n.channel)).map(|n| (n.start, n.pitch)));
        }
    }
    notes.sort_unstable();
    assert_eq!(notes, want.iter().map(|n| (n.0, n.2)).collect::<Vec<_>>());
}

#[test]
fn a_shape_on_no_drum_says_so_when_it_is_sent_to_drums() {
    let mut a = rig(vec![]);
    let t = a.studio.base_drums;
    let map = a.studio.drum_map_of(t);
    // A flat line at the first degree no drum is at.
    let none = (0..40).map(f64::from).find(|d| {
        a.edit_shapes("setup", vec![line(0, *d, *d)]);
        rendered(&a, 0).iter().all(|n| crate::model::drum_take::row_for_note(map, n.2).is_none())
    });
    assert!(none.is_some() && !rendered(&a, 0).is_empty());
    send(&mut a, 0, t);
    assert!(sent(&a, t).is_empty());
    assert!(a.status.as_ref().unwrap().0.contains("none of its notes is on a drum"));
    a.edit_shapes("lower", vec![line(0, -14.0, 6.0)]);
    assert!(!sent(&a, t).is_empty(), "the row stands: heard once it is on some");
}
