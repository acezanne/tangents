use super::{Field, Xf, applied, applied_with, back, per_semitone};
use crate::model::block::Block;
use crate::model::render::{ScaleMap, render};
use crate::model::shapes::{Anchor, Pt, Shape, smooth};
use std::borrow::Cow;

fn poly(pts: &[(f64, f64)]) -> Shape {
    Shape { anchors: pts.iter().map(|&(t, d)| Anchor::corner(Pt::new(t, d))).collect(), ..Default::default() }
}

fn notes(s: &Shape) -> Vec<(u8, i64, i64)> {
    let scale = ScaleMap::new(0, "major");
    let k = per_semitone(scale.len());
    let shown = applied(s, k).into_owned();
    render(&[shown], &scale, crate::model::grid::Steps::per_cycle(16), 16 * 960).iter().map(|n| (n.key.pitch, n.key.start, n.key.length)).collect()
}

fn close(a: Pt, b: Pt) -> bool {
    (a.t - b.t).abs() < 1e-9 && (a.d - b.d).abs() < 1e-9
}

#[test]
fn neutral_leaves_the_shape_and_its_notes_untouched() {
    let s = Shape { anchors: smooth(&[Pt::new(0.0, 0.0), Pt::new(1.3, 2.7), Pt::new(3.1, -1.2)]), ..Default::default() };
    assert!(matches!(applied(&s, 7.0 / 12.0), Cow::Borrowed(_)));
    // Another anchor alone changes nothing either.
    let other = Shape { xf: Xf { anchor: 0, ..Xf::default() }, ..s.clone() };
    assert!(matches!(applied(&other, 7.0 / 12.0), Cow::Borrowed(_)));
    assert_eq!(notes(&s), notes(&other));
    let text = serde_json::to_string(&s).unwrap();
    assert!(!text.contains("xf"), "nothing saved when neutral");
}

#[test]
fn offsets_move_by_beats_and_semitones() {
    // c for a beat at degree 0 (c3 = 48).
    let s = poly(&[(0.0, 0.0), (1.0, 0.0)]);
    assert_eq!(notes(&s), vec![(48, 0, 960)]);
    let later = Shape { xf: Xf { dx: 2.0, ..Xf::default() }, ..s.clone() };
    assert_eq!(notes(&later), vec![(48, 2 * 960, 960)]);
    let octave = Shape { xf: Xf { dy: 12.0, ..Xf::default() }, ..s.clone() };
    assert_eq!(notes(&octave), vec![(60, 0, 960)], "twelve semitones: an octave in any scale");
    let down = Shape { xf: Xf { dy: -24.0, ..Xf::default() }, ..s.clone() };
    assert_eq!(notes(&down), vec![(24, 0, 960)]);
    // In a pentatonic scale too.
    let penta = ScaleMap::new(0, "major pentatonic");
    let k = per_semitone(penta.len());
    let shown = applied(&octave, k).into_owned();
    assert_eq!(render(&[shown], &penta, crate::model::grid::Steps::per_cycle(16), 4 * 960)[0].key.pitch, 60);
}

#[test]
fn semitones_off_the_scale_snap_back_to_its_lines() {
    let s = poly(&[(0.0, 0.0), (1.0, 0.0)]);
    // One semitone up from c in c major: 7/12 of a degree, nearest line d (50); five: f (53).
    let one = Shape { xf: Xf { dy: 1.0, ..Xf::default() }, ..s.clone() };
    assert_eq!(notes(&one)[0].0, 50);
    let five = Shape { xf: Xf { dy: 5.0, ..Xf::default() }, ..s.clone() };
    assert_eq!(notes(&five)[0].0, 53);
    let notes_all: Vec<u8> = (-24..=24).map(|st| notes(&Shape { xf: Xf { dy: f64::from(st), ..Xf::default() }, ..s.clone() })[0].0).collect();
    let scale = ScaleMap::new(0, "major");
    assert!(notes_all.iter().all(|p| scale.degree_of(*p).is_some()), "always in the scale");
}

#[test]
fn scales_work_about_each_of_the_nine_anchors() {
    // A box from (0, 0) to (4, 2).
    let s = poly(&[(0.0, 0.0), (4.0, 2.0)]);
    for anchor in 0..9u8 {
        let xf = Xf { sx: 50.0, sy: 200.0, anchor, ..Xf::default() };
        let a = xf.anchor_in((0.0, 4.0, 0.0, 2.0));
        let col = f64::from(anchor % 3);
        let row = f64::from(anchor / 3);
        assert!(close(a, Pt::new(2.0 * col, 2.0 - row)), "anchor {anchor}");
        let out = applied_with(&s, &xf, 1.0).into_owned();
        let (t0, t1, d0, d1) = out.bounds().unwrap();
        assert!((t1 - t0 - 2.0).abs() < 1e-9 && (d1 - d0 - 4.0).abs() < 1e-9, "half as wide, twice as tall");
        // The anchor stays put.
        let back_a = xf.anchor_in((t0, t1, d0, d1));
        assert!(close(back_a, a), "anchor {anchor}: {back_a:?} vs {a:?}");
    }
    // The default (centre): the middle stays.
    let out = applied_with(&s, &Xf { sx: 200.0, ..Xf::default() }, 1.0).into_owned();
    assert_eq!(out.bounds().map(|b| (b.0, b.1)), Some((-2.0, 6.0)));
}

#[test]
fn x_scale_stretches_the_notes() {
    // Left anchor (3: middle left), twice as long: a beat of c becomes two.
    let s = poly(&[(0.0, 0.0), (1.0, 0.0), (1.0, 2.0), (2.0, 2.0)]);
    let wide = Shape { xf: Xf { sx: 200.0, anchor: 3, ..Xf::default() }, ..s.clone() };
    assert_eq!(notes(&s), vec![(48, 0, 960), (52, 960, 960)]);
    assert_eq!(notes(&wide), vec![(48, 0, 1920), (52, 1920, 1920)]);
}

#[test]
fn the_fields_clamp_and_go_through_their_travel() {
    let x = Xf::default().with(Field::Sx, 1000.0).with(Field::Dx, -99.0).with(Field::Dy, f64::NAN);
    assert_eq!((x.sx, x.dx, x.dy), (400.0, -16.0, 0.0));
    for f in Field::XF {
        let (lo, hi, n) = f.range();
        for v in [lo, n, hi, (lo + hi) / 3.0] {
            assert!((f.value(f.norm(v)) - v).abs() < 1e-9, "{f:?} {v}");
        }
    }
    assert_eq!(Field::Sx.text(125.0), "125 %");
    assert_eq!(Field::Dy.text(-3.0), "-3 st");
    assert_eq!(Field::Dx.text(1.5), "+1.50 beats");
}

#[test]
fn an_edit_made_on_the_shown_shape_comes_back_exactly() {
    let base = Shape { anchors: smooth(&[Pt::new(0.0, 0.0), Pt::new(1.0, 3.0), Pt::new(2.0, 1.0)]), xf: Xf { dx: 1.0, dy: 3.0, sx: 250.0, sy: 40.0, anchor: 8 }, ..Default::default() };
    let k = 7.0 / 12.0;
    let shown = applied(&base, k).into_owned();
    // Drag the last anchor (an end of the box) somewhere else on the shown shape.
    let mut edited = shown.clone();
    edited.anchors[2].at = Pt::new(9.0, -4.0);
    let b = back(&edited, &base, k);
    assert_eq!(b.xf, base.xf);
    let again = applied(&b, k).into_owned();
    for (x, y) in again.anchors.iter().zip(&edited.anchors) {
        assert!(close(x.at, y.at), "{:?} vs {:?}", x.at, y.at);
    }
    // Neutral: the edit is the shape.
    let plain = Shape { xf: Xf::default(), ..base.clone() };
    assert_eq!(back(&edited, &plain, k).anchors, edited.anchors);
}

#[test]
fn block_chords_lean_and_roll_first_then_transform() {
    let mut b = Block::new(Pt::new(0.0, 0.0), Pt::new(2.0, 4.0));
    b.skew = 0.25;
    b.roll = 0.5;
    let s = Shape::of_block(0, b);
    let moved = Shape { xf: Xf { dx: 1.0, dy: 12.0, ..Xf::default() }, ..s.clone() };
    let scale = ScaleMap::new(0, "major");
    let k = per_semitone(scale.len());
    let shown = applied(&moved, k).into_owned();
    let nb = shown.block.as_ref().unwrap();
    assert!((nb.skew - 0.25).abs() < 1e-9 && (nb.roll - 0.5).abs() < 1e-6, "lean and roll kept");
    let steps = crate::model::grid::Steps::per_cycle(16);
    let base_notes = s.block.as_ref().unwrap().notes(&scale, steps, 16 * 960);
    let new_notes = nb.notes(&scale, steps, 16 * 960);
    assert_eq!(base_notes.len(), new_notes.len());
    for (a, b) in base_notes.iter().zip(&new_notes) {
        assert_eq!((a.pitch + 12, a.start + 960, a.length), (b.pitch, b.start, b.length));
    }
    // Wider about the left: the notes get longer, their starts (and the lean) stretch.
    let wide = Shape { xf: Xf { sx: 200.0, anchor: 3, ..Xf::default() }, ..s.clone() };
    let w = applied(&wide, k).into_owned();
    let wb = w.block.as_ref().unwrap();
    assert!((wb.t1 - wb.t0 - 4.0).abs() < 1e-9 && (wb.skew - 0.5).abs() < 1e-9);
}

#[test]
fn old_files_load_and_the_transform_round_trips() {
    let old = r#"{"inst":0,"anchors":[{"at":{"t":0.0,"d":0.0}},{"at":{"t":1.0,"d":0.0}}]}"#;
    let s: Shape = serde_json::from_str(old).unwrap();
    assert!(s.xf.is_default());
    let t = Shape { xf: Xf { dx: -2.5, dy: 7.0, sx: 33.0, sy: 120.0, anchor: 2 }, ..s.clone() };
    let text = serde_json::to_string(&t).unwrap();
    let r: Shape = serde_json::from_str(&text).unwrap();
    assert_eq!(r.xf, t.xf);
    assert_ne!(r, s, "a transformed shape plays differently");
    // A partial one fills in the neutral values.
    let part: Xf = serde_json::from_str(r#"{"dx":1.0}"#).unwrap();
    assert_eq!(part, Xf { dx: 1.0, ..Xf::default() });
}

#[test]
fn copies_mirrors_and_shape_edits_keep_the_transform() {
    let xf = Xf { dx: 1.0, sy: 150.0, anchor: 0, ..Xf::default() };
    let s = Shape { anchors: smooth(&[Pt::new(0.0, 0.0), Pt::new(1.0, 3.0), Pt::new(2.0, 1.0)]), xf, ..Default::default() };
    assert_eq!(s.shifted(4.0, 0.0).xf, xf);
    assert_eq!(s.plain().xf, xf);
    assert_eq!(s.reversed().xf, xf);
    assert_eq!(s.split(0, 0.5).xf, xf);
    assert_eq!(s.on_layer(2, true).xf, xf);
    assert_eq!(crate::model::transform::mirror_time(std::slice::from_ref(&s))[0].xf, xf);
    assert_eq!(crate::model::shapes::with_last_bar_copied(std::slice::from_ref(&s), 4.0, 4.0)[1].xf, xf);
}

#[test]
fn the_shape_fields_travel_name_and_save_by_name() {
    use super::{Moving, base_time, shape_value, shape_with};
    // Names in the file: the old four as before, the new five by name.
    let names: Vec<String> = Field::ALL.iter().map(|f| serde_json::to_string(f).unwrap()).collect();
    assert_eq!(names, ["\"dx\"", "\"dy\"", "\"sx\"", "\"sy\"", "\"velocity\"", "\"smooth\"", "\"simplify\"", "\"steps\"", "\"roll\"", "\"notes\""]);
    for f in Field::ALL {
        let (lo, hi, n) = f.range();
        assert!(lo <= n && n <= hi, "{f:?}");
        for v in [lo, n, hi] {
            assert!((f.value(f.norm(v)) - v).abs() < 1e-6, "{f:?} {v}");
        }
    }
    // Steps in equal zones, each value at its zone's middle.
    assert_eq!(Field::Steps.value(0.0), 0.0);
    assert_eq!(Field::Steps.value(1.0), 8.0);
    assert_eq!(Field::Steps.value(0.5), 4.0);
    assert!((Field::Steps.norm(0.0) - 0.5 / 9.0).abs() < 1e-9);
    assert_eq!((Field::Velocity.text(96.0), Field::Smooth.text(0.0), Field::Simplify.text(0.35), Field::Roll.text(-0.4)), ("96".into(), "off".into(), "35 %".into(), "↓40%".into()));
    // On a drawn line: velocity, smooth and simplify; no steps or roll.
    let s = poly(&[(0.0, 0.0), (1.0, 2.0), (2.0, 0.0), (3.0, 2.0)]);
    assert!(Field::Smooth.of_shape(&s) && !Field::Steps.of_shape(&s));
    assert_eq!(shape_value(&s, Field::Velocity), Some(100.0));
    assert_eq!(shape_value(&s, Field::Steps), None);
    let loud = shape_with(&s, Field::Velocity, 120.0);
    assert_eq!(loud.velocity, Some(120));
    assert_eq!(shape_with(&loud, Field::Velocity, 100.0).velocity, None, "the default is no setting");
    let smoothed = shape_with(&s, Field::Smooth, 0.5);
    assert!(shape_value(&smoothed, Field::Smooth).is_some_and(|v| (v - 0.5).abs() < 1e-6));
    assert_eq!(shape_with(&smoothed, Field::Smooth, 0.0).anchors, s.anchors, "back to the drawing");
    // A block chord's steps and roll.
    let b = Shape::of_block(0, Block::new(Pt::new(0.0, 0.0), Pt::new(2.0, 4.0)));
    assert_eq!(shape_value(&shape_with(&b, Field::Steps, 5.0), Field::Steps), Some(5.0));
    assert_eq!(shape_value(&shape_with(&b, Field::Roll, 0.5), Field::Roll), Some(0.5));
    // The base time of a moved shape: the inverse of its transform across.
    let moved = Shape { xf: Xf { dx: 1.0, sx: 200.0, anchor: 0, ..Xf::default() }, ..s.clone() };
    assert!((base_time(&moved, None, 1.0 + 2.0 * 1.5) - 1.5).abs() < 1e-9);
    assert_eq!(base_time(&s, None, 2.25), 2.25);
    // A moving smooth: one version a level, each note's version by its start.
    let sig: std::sync::Arc<[f64]> = vec![0.0, 0.0, 0.6, 0.6].into();
    let mut m = Moving { beats: 4.0, ..Moving::default() };
    m.fields[Field::Smooth.index()] = Some(sig);
    assert!(m.reshapes() && m.xf_still());
    let v = m.versions(&s);
    assert_eq!(v.len(), 2);
    assert_ne!(m.version_at(0.5), m.version_at(3.5));
    assert!(shape_value(&m.reshaped_at(&s, 3.5), Field::Smooth).is_some_and(|v| (v - 0.6).abs() < 1e-6));
}
