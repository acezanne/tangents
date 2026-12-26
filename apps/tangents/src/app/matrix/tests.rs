use super::*;
use crate::app::Message;
use crate::app::roll::tests_support::app;
use crate::model::mix::Channel;
use crate::model::shapes::{Anchor, Pt, Shape};
use soundcraft_playback::Player;
use soundcraft_time::Range;

type App = Tangents;

/// A curve flat at `v` (0 bottom … 1 top): its id.
fn flat(a: &mut App, v: f64) -> u64 {
    let mut id = 0;
    a.edit_matrix("curve", |m| {
        id = m.add_curve();
        m.curve_mut(id).unwrap().strokes = vec![line((0.0, v), (1.0, v))];
    });
    id
}

fn line(p: (f64, f64), q: (f64, f64)) -> Shape {
    Shape {
        nudge_ms: None, block: None, mod_curve: false, group: Vec::new(),
        tangents: Vec::new(),
        wave: None,
        env: None,
        velocity: None,
        tidy: None,
        ink: None,
        inst: 0,
        anchors: vec![Anchor::corner(Pt::new(p.0, p.1)), Anchor::corner(Pt::new(q.0, q.1))],
        ..Default::default()
    }
}

fn connect(a: &mut App, source: Source, targets: Vec<Target>) -> u64 {
    let mut id = 0;
    a.edit_matrix("connect", |m| id = m.add_row(source, targets).unwrap());
    id
}

fn on(track: TrackId, what: What) -> Target {
    Target { track: track.0, what }
}

fn param(slot: Slot, p: &str) -> What {
    What::Param { slot, param: p.into() }
}

/// A note on every beat of the synth, and a groove on the drums, all through the arrangement.
pub(in crate::app) fn content(a: &mut App) {
    let bar = a.studio.ticks_per_bar();
    let key = a.studio.gesture("notes");
    for b in 0..a.studio.bars() {
        for k in 0..4 {
            a.studio.add_note(&key, &crate::model::notes::NoteKey { pitch: 57, start: b * bar + k * 960, length: 900 }).unwrap();
        }
    }
    a.studio.end_gesture();
    let drums = a.studio.base_drums;
    let mut hits = Vec::new();
    for b in 0..a.studio.bars() {
        let at = b * bar;
        hits.extend([(0, at, 240, 110, 0), (0, at + 1920, 240, 110, 0), (1, at + 960, 240, 100, 0), (1, at + 2880, 240, 100, 0)]);
        hits.extend((0..8).map(|i| (7, at + i * 480, 240, 90, 0)));
    }
    let key = a.studio.gesture("hits");
    a.studio.add_drum_hits(&key, drums, &hits).unwrap();
    a.studio.end_gesture();
    let _ = a.update(Message::Tick(std::time::Instant::now()));
}

/// The left channel of the arrangement bounced (the offline renderer, as a bounce sets it up).
pub(in crate::app) fn bounce(a: &App) -> Vec<f32> {
    let (s, e) = a.studio.loop_range();
    let mut r = soundcraft_mix::RangeRender::new(a.studio.engine.session(), None, Range::new(s, e), 1024);
    r.set_variance(a.studio.engine.variance.clone());
    r.set_swing(Some(a.studio.swing_arc()));
    r.set_modulation(a.studio.engine.modulation.clone());
    r.set_warps(a.studio.engine.warps.clone());
    let mut out = Vec::new();
    while let Some((c, n)) = r.next_block(a.studio.engine.session()) {
        out.extend_from_slice(&c[0][..n]);
    }
    out
}

pub(in crate::app) fn rms(x: &[f32]) -> f32 {
    (x.iter().map(|v| v * v).sum::<f32>() / x.len().max(1) as f32).sqrt()
}

pub(in crate::app) fn max_diff(a: &[f32], b: &[f32]) -> f32 {
    a.iter().zip(b).map(|(x, y)| (x - y).abs()).fold(0.0, f32::max)
}

fn mute(a: &mut App, t: TrackId) {
    let r = a.studio.action("mute", |s, k| s.merged(k, "mix.mute", &serde_json::json!({"tracks": [t.0], "value": true})).map(drop));
    a.report(r);
}

type Setup = fn(&mut App) -> (Target, f64);
type Moved = fn(f32, f32, f32) -> bool;

#[test]
fn every_kind_of_target_moves_the_sound_in_a_bounce() {
    let cases: [(&str, bool, Setup, Moved); 8] = [
        ("synth volume", true, |a| (on(a.studio.synth, What::Volume), 0.0), |base, got, _| got < base * 0.01),
        ("synth cutoff", true, |a| (on(a.studio.synth, param(Slot::Instrument, "cutoff")), 0.0), |base, got, _| got < base * 0.5),
        ("drum pan", false, |a| (on(a.studio.base_drums, What::Pan), 0.0), |_, _, diff| diff > 0.05),
        ("sampler row tune", false, |a| (on(a.studio.base_drums, param(Slot::Instrument, "bd_tune")), 1.0), |_, _, diff| diff > 0.05),
        (
            "row velocity",
            false,
            |a| (on(a.studio.base_drums, What::Velocity { pitch: a.studio.drum_map_of(a.studio.base_drums).notes[0] }), 0.0),
            |base, got, _| got < base * 0.9,
        ),
        (
            "a built-in effect",
            true,
            |a| {
                let slot = a.studio.action("fx", |s, k| s.add_effect(k, Channel::Inst(0), "gain")).unwrap();
                (on(a.studio.synth, param(Slot::Insert { slot: slot as u8, plugin: "gain".into() }, "gain")), 0.0)
            },
            // The gain glides down over its first 20 ms.
            |base, got, _| got < base * 0.1,
        ),
        (
            "tg-brick",
            true,
            |a| {
                let slot = a.studio.action("fx", |s, k| s.add_effect(k, Channel::Inst(0), "tg-brick")).unwrap();
                (on(a.studio.synth, param(Slot::Insert { slot: slot as u8, plugin: "tg-brick".into() }, "amount")), 1.0)
            },
            |_, _, diff| diff > 0.05,
        ),
        (
            "variance",
            false,
            |a| {
                let t = a.studio.base_drums;
                let _ = a.update(Message::Variance(crate::app::variance::VarianceMsg::On(t.0)));
                (on(t, What::Variance { which: 0 }), 1.0)
            },
            |_, _, diff| diff > 0.05,
        ),
    ];
    for (name, synth, setup, moved) in cases {
        let mut a = app();
        content(&mut a);
        let other = if synth { a.studio.base_drums } else { a.studio.synth };
        mute(&mut a, other);
        let (target, v) = setup(&mut a);
        assert_eq!(a.target_status(&target), None, "{name}: there");
        assert!(a.matrix_offers().iter().any(|o| o.target == target), "{name}: the picker offers it");
        let base = bounce(&a);
        let c = flat(&mut a, v);
        connect(&mut a, Source::Curve { id: c }, vec![target]);
        let got = bounce(&a);
        assert!(rms(&base) > 1e-3, "{name}: something plays");
        assert!(moved(rms(&base), rms(&got), max_diff(&base, &got)), "{name}: rms {} -> {}, diff {}", rms(&base), rms(&got), max_diff(&base, &got));
        // Bypassed, it is as before.
        let row = a.projects.meta.matrix.rows[0].id;
        a.edit_matrix("bypass", |m| m.row_mut(row).unwrap().enabled = false);
        assert!(max_diff(&bounce(&a), &base) < 1e-4, "{name}: bypassed");
    }
}

#[test]
fn one_row_drives_several_targets_and_rows_add_up() {
    let mut a = app();
    content(&mut a);
    let (synth, drums) = (a.studio.synth, a.studio.base_drums);
    let c = flat(&mut a, 0.0);
    connect(&mut a, Source::Curve { id: c }, vec![on(synth, What::Volume), on(drums, What::Volume)]);
    assert!(rms(&bounce(&a)) < 1e-4, "both silent");
    // Two rows on one fader add their deviations: 0.75 and 0.75 → the top (clamped); with one
    // turned upside down they cancel to the middle.
    let mut a = app();
    content(&mut a);
    let c = flat(&mut a, 0.75);
    let r1 = connect(&mut a, Source::Curve { id: c }, vec![on(synth, What::Volume)]);
    connect(&mut a, Source::Curve { id: c }, vec![on(synth, What::Volume)]);
    let mut v = Vec::new();
    a.matrix.table.clone().unwrap().evaluate(0.3, &mut v);
    assert_eq!(v, [crate::model::mix::DB_HIGH], "clamped at the top");
    a.edit_matrix("pad", |m| m.row_mut(r1).unwrap().standard_mut().depth = -1.0);
    a.matrix.table.clone().unwrap().evaluate(0.3, &mut v);
    let mid = (crate::model::mix::DB_LOW + crate::model::mix::DB_HIGH) / 2.0;
    assert!((v[0] - mid).abs() < 1e-3, "cancelled to the middle: {v:?}");
}

/// The left channel of the arrangement's first `frames` played live, in blocks of `block`,
/// `each` called before every block (with the frames done).
pub(in crate::app) fn live(a: &mut App, frames: usize, block: usize, mut each: impl FnMut(&mut App, &Player, usize)) -> Vec<f32> {
    let (player, mut driver) = Player::driven(a.studio.engine.session_arc());
    player.set_swing(a.studio.swing_arc());
    if let Some(t) = &a.matrix.table {
        player.set_modulation(Arc::clone(t));
    }
    if let Some(w) = &a.studio.engine.warps {
        player.set_warps(Arc::clone(w));
    }
    let (s, e) = a.studio.loop_range();
    player.play(s, None, Some(Range::new(s, e)));
    let mut out = Vec::new();
    while out.len() < frames {
        each(a, &player, out.len());
        out.extend(driver.render(block).chunks(2).map(|f| f[0]));
    }
    out.truncate(frames);
    out
}

#[test]
fn a_bounce_plays_what_playback_plays_and_drawing_lands_within_a_block() {
    let mut a = app();
    content(&mut a);
    let synth = a.studio.synth;
    // A rising curve on the cutoff at double speed, and half upside down on the drums' fader
    // (kept below full scale: the live output is clipped there, a bounce is not).
    let mut up = 0;
    a.edit_matrix("curve", |m| {
        up = m.add_curve();
        m.curve_mut(up).unwrap().strokes = vec![line((0.0, 0.1), (1.0, 0.9))];
    });
    let r = connect(&mut a, Source::Curve { id: up }, vec![on(synth, param(Slot::Instrument, "cutoff"))]);
    a.edit_matrix("pad", |m| m.row_mut(r).unwrap().standard_mut().speed = -2);
    let drums = a.studio.base_drums;
    let r2 = connect(&mut a, Source::Curve { id: up }, vec![on(drums, What::Volume)]);
    a.edit_matrix("pad", |m| m.row_mut(r2).unwrap().standard_mut().depth = -0.5);
    let (s, e) = a.studio.loop_range();
    let len = (e - s) as usize;
    let off = bounce(&a);
    let on_air = live(&mut a, len, 512, |_, _, _| {});
    assert_eq!(off.len(), len);
    assert!(max_diff(&off, &on_air) < 1e-4, "bounce = live: {}", max_diff(&off, &on_air));
    // Drawing while playing: the curve flat at the bottom from a block on reaches the sound in
    // the very next block.
    let at = 20 * 512;
    let changed = live(&mut a, at + 1024, 512, |a, p, done| {
        if done == at {
            a.edit_matrix("draw", |m| m.curve_mut(up).unwrap().strokes = vec![line((0.0, 0.0), (1.0, 0.0))]);
            p.set_modulation(Arc::clone(a.matrix.table.as_ref().unwrap()));
        }
    });
    assert!(max_diff(&changed[..at], &on_air[..at]) < 1e-4, "before the edit, as it was");
    assert!(max_diff(&changed[at..at + 512], &on_air[at..at + 512]) > 1e-3, "the block after the edit plays it");
}

#[test]
fn edits_are_undo_steps_kept_in_the_file_and_missing_things_say_so() {
    use crate::app::projects::Projects;
    use crate::model::project::Store;
    let root = crate::tempdir::TempDir::new("tangents-matrix");
    let (studio, projects, _) = Projects::boot(Some(Store::new(root.to_path_buf())));
    let mut a = Tangents::with(studio, projects);
    let synth = a.studio.synth;
    let c = flat(&mut a, 0.2);
    let row = connect(&mut a, Source::Curve { id: c }, vec![on(synth, What::Volume)]);
    assert_eq!(a.projects.meta.matrix.rows.len(), 1);
    assert!(a.studio.engine.modulation.is_some(), "the bounce plays it");
    let _ = a.update(Message::Undo);
    assert!(a.projects.meta.matrix.rows.is_empty(), "undo: the row");
    assert!(a.studio.engine.modulation.is_none(), "and the table");
    let _ = a.update(Message::Redo);
    assert_eq!(a.projects.meta.matrix.rows[0].id, row, "redo");
    // The transformer's settings: one step.
    a.edit_matrix("pad", |m| {
        *m.row_mut(row).unwrap().standard_mut() = matrix::Standard { speed: 3, depth: -0.5, tangent: true, gain: 2.0, slew: 0.0 }
    });
    let _ = a.update(Message::Undo);
    assert_eq!(a.projects.meta.matrix.rows[0].standard(), matrix::Standard::default());
    let _ = a.update(Message::Redo);
    assert!(a.projects.meta.matrix.rows[0].standard().tangent);
    // Kept in the tangents file.
    a.projects.save(&mut a.studio).unwrap();
    let (again, p2, _) = Projects::boot(Some(Store::new(root.to_path_buf())));
    assert_eq!(p2.meta.matrix, a.projects.meta.matrix);
    let b = Tangents::with(again, p2);
    assert!(b.studio.engine.modulation.is_some() && b.matrix.table.as_ref().is_some_and(|t| !t.is_empty()), "reopened, it plays");
    drop(b);
    // An effect removed takes its targets and lanes with it, in one undo step.
    let slot = a.studio.action("fx", |s, k| s.add_effect(k, Channel::Inst(0), "tg-brick")).unwrap();
    let brick = on(synth, param(Slot::Insert { slot: slot as u8, plugin: "tg-brick".into() }, "amount"));
    a.edit_matrix("target", |m| m.row_mut(row).unwrap().targets.push(matrix::Link::full(brick.clone())));
    let r = a.studio.action("lane", |s, k| s.write_fx_point(k, (Channel::Inst(0), slot), "amount", 0, 0.7, None));
    a.report(r);
    assert!(a.studio.fx_automated(Channel::Inst(0), slot, "amount"));
    let _ = a.update(Message::Mix(crate::app::mixer::MixMsg::RemoveFx(slot)));
    assert!(!a.projects.meta.matrix.rows[0].targets.contains(&matrix::Link::full(brick.clone())), "the target went");
    let lanes = |a: &App| a.studio.engine.session().track(synth).unwrap().automation.iter().filter(|l| !l.points.is_empty()).count();
    assert_eq!(lanes(&a), 0, "and the lane");
    // A new effect in the slot is not driven by either.
    let again = a.studio.action("fx", |s, k| s.add_effect(k, Channel::Inst(0), "tg-brick")).unwrap();
    assert_eq!(again, slot);
    assert!(!a.studio.fx_automated(Channel::Inst(0), slot, "amount"));
    let _ = a.update(Message::Undo);
    let _ = a.update(Message::Undo);
    assert!(a.projects.meta.matrix.rows[0].targets.contains(&matrix::Link::full(brick.clone())), "undo: the target is back");
    assert!(a.studio.fx_automated(Channel::Inst(0), slot, "amount"), "and the lane");
    assert_eq!(a.target_status(&brick), None);
    // A plugin of another kind in the slot: the target is missing, not moved over.
    let other = Target { track: synth.0, what: param(Slot::Insert { slot: slot as u8, plugin: "gain".into() }, "gain") };
    assert_eq!(a.target_status(&other), Some("effect gone"));
    // A track gone: its targets say so and play nothing; an undo brings them back.
    let t2 = a.studio.action("drums-add", |s, k| s.add_drum_track(k, "drum_sampler")).unwrap();
    let vol2 = on(t2, What::Volume);
    a.edit_matrix("target", |m| m.row_mut(row).unwrap().targets.push(matrix::Link::full(vol2.clone())));
    assert_eq!(a.target_status(&vol2), None);
    let r = a.studio.action("drums-remove", |s, k| s.remove_drum_track(k, t2));
    a.report(r);
    a.sync();
    assert_eq!(a.target_status(&vol2), Some("track gone"));
    assert!(!a.matrix.table.as_ref().unwrap().targets().iter().any(|t| t.track == t2), "not in the table");
    let _ = a.update(Message::Undo);
    assert_eq!(a.target_status(&vol2), None, "undo: back");
    // A canvas shape as the source: it follows the canvas; deleted, the source is missing.
    let shape = line((0.0, 2.0), (4.0, 7.0));
    a.edit_shapes("draw-shape", vec![shape.clone()]);
    let srow = connect(&mut a, Source::Shape { index: 0 }, vec![on(synth, What::Pan)]);
    assert_eq!(a.source_status(&Source::Shape { index: 0 }), None);
    assert!(a.source_label(&Source::Shape { index: 0 }).ends_with("· shape 1"), "{}", a.source_label(&Source::Shape { index: 0 }));
    let sig = a.source_signal(&Source::Shape { index: 0 }).unwrap();
    assert_eq!(sig[0], 0.0);
    a.edit_shapes("draw-shape", vec![line((0.0, 1.0), (0.5, 1.0)), shape.clone()]);
    a.edit_shapes("delete", vec![line((0.0, 1.0), (0.5, 1.0))]);
    let src = a.projects.meta.matrix.rows.iter().find(|r| r.id == srow).unwrap().source.clone();
    assert_eq!(src, Source::Shape { index: usize::MAX }, "the shape deleted: its rows lose it");
    assert_eq!(a.source_status(&src), Some("source missing"));
    let _ = a.update(Message::Undo);
    let src = a.projects.meta.matrix.rows.iter().find(|r| r.id == srow).unwrap().source.clone();
    assert_eq!(src, Source::Shape { index: 1 }, "undo: the row has it back");
    drop(a);
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn the_picker_offers_every_kind_of_target_and_finds_them() {
    let mut a = app();
    let _ = a.studio.action("fx", |s, k| s.add_effect(k, Channel::Inst(0), "tg-tune"));
    let _ = a.studio.action("aux", |s, k| s.set_aux_effect(k, 0, "plate_reverb"));
    let _ = a.studio.action("send", |s, k| s.set_send(k, Channel::Inst(0), 0, -6.0));
    a.sync();
    let offers = a.matrix_offers();
    for kind in [Kind::Mixer, Kind::Instrument, Kind::DrumRow, Kind::Effect, Kind::Variance] {
        assert!(offers.iter().any(|o| o.kind == kind), "{}", kind.label());
    }
    let find = |q: &str| offers.iter().filter(|o| o.matches(q)).map(Offer::label).collect::<Vec<_>>();
    assert!(!find("hh tune").is_empty(), "a row's tune");
    assert_eq!(find("hh velocity").len(), 1);
    assert!(!find("tg-tune throat").is_empty());
    assert!(!find("aux 1 plate").is_empty(), "the aux's effect: {:?}", find("aux 1"));
    assert!(!find("send aux 1").is_empty(), "the send");
    assert!(!offers.iter().any(|o| o.param == "custom" || o.target.what == param(Slot::Instrument, "custom")), "not the kit number");
    for o in &offers {
        assert_eq!(a.target_status(&o.target), None, "{}", o.label());
    }
}

#[test]
fn sixty_four_rows_of_eight_targets_cost_little() {
    let mut a = app();
    content(&mut a);
    let offers: Vec<Target> = a.matrix_offers().into_iter().map(|o| o.target).collect();
    a.edit_matrix("curves", |m| {
        let curve = m.add_curve();
        m.curve_mut(curve).unwrap().strokes = vec![line((0.0, 0.3), (0.5, 0.7)), line((0.6, 0.1), (1.0, 0.9))];
        for i in 0..matrix::MAX_ROWS {
            let ts: Vec<Target> = offers.iter().cycle().skip(i * 3).take(matrix::MAX_TARGETS).cloned().collect();
            m.add_row(Source::Curve { id: curve }, ts);
        }
    });
    let table = a.matrix.table.clone().unwrap();
    assert!(table.targets().len() > 64);
    let mut v = Vec::with_capacity(512);
    let t0 = std::time::Instant::now();
    for k in 0..10_000 {
        table.evaluate(k as f64 * 0.0001, &mut v);
    }
    let per = t0.elapsed().as_secs_f64() / 10_000.0;
    // Twice per 128-sample cell: at 48 kHz 750 evaluations a second.
    eprintln!("matrix: 64 rows × 8 targets: {:.2} µs an evaluation, {:.3} % of a core", per * 1e6, per * 750.0 * 100.0);
    assert!(per < 50e-6, "{per}");
    let with = std::time::Instant::now();
    let _ = bounce(&a);
    let with = with.elapsed();
    a.edit_matrix("off", |m| m.rows.iter_mut().for_each(|r| r.enabled = false));
    let without = std::time::Instant::now();
    let _ = bounce(&a);
    let without = without.elapsed();
    eprintln!("matrix: a bounce of the arrangement with it {with:?}, without {without:?}");
}

/// A negative gain turns the modulation over at the target: in the table playback reads and in the
/// bounce, as the depth upside down does.
#[test]
fn a_negative_gain_inverts_the_target_live_and_in_the_bounce() {
    let mut a = app();
    content(&mut a);
    let synth = a.studio.synth;
    let mut c = 0;
    a.edit_matrix("curve", |m| {
        c = m.add_curve();
        m.curve_mut(c).unwrap().strokes = vec![line((0.0, 0.0), (1.0, 1.0))];
    });
    let row = connect(&mut a, Source::Curve { id: c }, vec![on(synth, What::Pan)]);
    let mut heard = |gain: f32, depth: f32| {
        a.edit_matrix("gain", |m| {
            let s = m.row_mut(row).unwrap().standard_mut();
            (s.gain, s.depth) = (gain, depth);
        });
        let mut v = Vec::new();
        a.matrix.table.as_ref().unwrap().evaluate(0.25, &mut v);
        (v[0], bounce(&a))
    };
    let (drawn, over, depth, twice) = (heard(1.0, 1.0), heard(-1.0, 1.0), heard(1.0, -1.0), heard(-1.0, -1.0));
    assert!((drawn.0 + 0.5).abs() < 1e-2 && (over.0 + drawn.0).abs() < 1e-5, "{} {}", drawn.0, over.0);
    assert!(max_diff(&over.1, &drawn.1) > 1e-3);
    assert!(max_diff(&over.1, &depth.1) < 1e-6 && max_diff(&twice.1, &drawn.1) < 1e-6);
}

#[test]
fn the_stages_run_in_order_source_tangent_speed_depth_gain_range() {
    let mut a = app();
    let synth = a.studio.synth;
    let mut c = 0;
    a.edit_matrix("curve", |m| {
        c = m.add_curve();
        m.curve_mut(c).unwrap().strokes = vec![line((0.0, 0.0), (1.0, 1.0))];
    });
    let row = connect(&mut a, Source::Curve { id: c }, vec![on(synth, What::Pan)]);
    // ×2, upside down, gain ×4, mapped onto 0.2 … 0.6 of the pan's travel (-1 … 1).
    a.edit_matrix("pad", |m| {
        *m.row_mut(row).unwrap().standard_mut() = matrix::Standard { speed: -2, depth: -1.0, tangent: false, gain: 4.0, slew: 0.0 }
    });
    a.edit_matrix("range", |m| {
        let l = &mut m.row_mut(row).unwrap().targets[0];
        (l.min, l.max) = (0.2, 0.6);
    });
    let pan_at = |a: &App, passes: f64| {
        let mut v = Vec::new();
        a.matrix.table.as_ref().unwrap().evaluate(passes, &mut v);
        v[0]
    };
    // passes 0.1: the source 0.2 (×2) → upside down and ×4: clipped at the top → 0.6 → pan 0.2.
    assert!((pan_at(&a, 0.1) - 0.2).abs() < 1e-3, "{}", pan_at(&a, 0.1));
    // passes 0.25: the source in the middle stays there → 0.4 → pan -0.2.
    assert!((pan_at(&a, 0.25) + 0.2).abs() < 1e-3, "{}", pan_at(&a, 0.25));
    // passes 0.3: the source 0.6 → 0.1 → 0.24 → pan -0.52.
    assert!((pan_at(&a, 0.3) + 0.52).abs() < 2e-3, "{}", pan_at(&a, 0.3));
    // The tangent first: a steady rise is +1 throughout → upside down and ×4 → 0 → 0.2 → -0.6.
    a.edit_matrix("tangent", |m| m.row_mut(row).unwrap().standard_mut().tangent = true);
    assert!((pan_at(&a, 0.3) + 0.6).abs() < 1e-3, "{}", pan_at(&a, 0.3));
    // Each is an undo step.
    let _ = a.update(Message::Undo);
    assert!(!a.projects.meta.matrix.rows[0].standard().tangent);
    let _ = a.update(Message::Undo);
    assert_eq!((a.projects.meta.matrix.rows[0].targets[0].min, a.projects.meta.matrix.rows[0].targets[0].max), (0.0, 1.0), "undo: the range");
    let _ = a.update(Message::Undo);
    assert_eq!(a.projects.meta.matrix.rows[0].standard(), matrix::Standard::default(), "undo: pad and gain");
}

#[test]
fn sends_are_offered_before_they_exist_and_connecting_makes_them_in_the_same_step() {
    let mut a = app();
    content(&mut a);
    let drums = a.studio.base_drums;
    mute(&mut a, drums);
    let synth = a.studio.synth;
    let slot = |a: &App| a.studio.engine.session().track(synth).map(|t| t.mixer.sends.iter().flatten().count()).unwrap_or(0);
    assert_eq!(slot(&a), 0, "no send made yet");
    let send = on(synth, What::Send { n: 0 });
    let offers = a.matrix_offers();
    assert!(offers.iter().any(|o| o.target == send), "send 1 offered without a slot");
    assert!(offers.iter().any(|o| o.target == on(synth, What::Send { n: 1 })), "send 2 too");
    let main = a.studio.channel_track(Channel::Main);
    assert!(!offers.iter().any(|o| Some(TrackId(o.target.track)) == main && matches!(o.target.what, What::Send { .. })), "main sends nowhere");
    assert_eq!(a.target_status(&send), None, "not reported missing");
    // Aux 1 with an effect (an empty aux return is silent).
    let _ = a.studio.action("aux", |s, k| s.set_aux_effect(k, 0, "plate_reverb"));
    a.sync();
    let base = bounce(&a);
    a.studio.reset_history();
    let c = flat(&mut a, 1.0);
    connect(&mut a, Source::Curve { id: c }, vec![send.clone()]);
    assert_eq!(slot(&a), 1, "the send made on connecting");
    assert_eq!(a.target_status(&send), None);
    let got = bounce(&a);
    assert!(max_diff(&base, &got) > 0.01, "the send heard in a bounce: {}", max_diff(&base, &got));
    // Unconnected: nothing more is heard than before (the send stays, off).
    let row = a.projects.meta.matrix.rows[0].id;
    a.edit_matrix("remove", |m| m.rows.retain(|r| r.id != row));
    assert_eq!(slot(&a), 1, "the send stays");
    assert!(max_diff(&bounce(&a), &base) < 1e-4, "at off");
    // The connection and the send were one undo step: undo the removal, then the connection.
    let _ = a.update(Message::Undo);
    assert_eq!((slot(&a), a.projects.meta.matrix.rows.len()), (1, 1));
    let _ = a.update(Message::Undo);
    assert_eq!((slot(&a), a.projects.meta.matrix.rows.len()), (0, 0), "row and send gone together");
}

#[test]
fn a_drum_row_target_follows_its_row_when_the_kit_instrument_changes_in_the_same_step() {
    let mut a = app();
    let drums = a.studio.base_drums;
    let lt = a.studio.drum_map_of(drums).note(4);
    let curve = flat(&mut a, 0.5);
    let id = connect(&mut a, Source::Curve { id: curve }, vec![on(drums, What::Velocity { pitch: lt })]);
    let pitch = |a: &App| match &a.projects.meta.matrix.rows.iter().find(|r| r.id == id).unwrap().targets[0].target.what {
        What::Velocity { pitch } => *pitch,
        other => panic!("not a velocity target: {other:?}"),
    };
    let other = if a.studio.instrument(drums).as_deref() == Some(crate::model::drums::DRUM_SYNTH) {
        crate::model::drums::DRUM_SAMPLER
    } else {
        crate::model::drums::DRUM_SYNTH
    };
    let _ = a.update(Message::SetInstrument(crate::app::Part::Drums, other.into()));
    let now = a.studio.drum_map_of(drums).note(4);
    assert_ne!(now, lt, "the toms moved");
    assert_eq!(pitch(&a), now, "still lt");
    let _ = a.update(Message::Undo);
    assert_eq!(a.studio.drum_map_of(drums).note(4), lt);
    assert_eq!(pitch(&a), lt, "one step with the switch");
}
