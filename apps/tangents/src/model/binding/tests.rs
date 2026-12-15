use super::{Axis, Drive, Spec};
use crate::model::matrix::{Target, What};
use crate::model::shape_xf::Field;
use soundcraft_mix::ModRange;

fn axis(f: Field, base: &[f64]) -> Axis {
    let t = |shape| Target { track: 0, what: What::ShapeXf { shape, field: f } };
    Axis { targets: (1..=base.len() as u64).map(t).collect(), spec: Spec::of_field(f), base: base.to_vec(), driven: None, drive: Drive::Idle }
}

#[test]
fn a_spec_maps_travel_both_ways_and_reads_in_its_units() {
    let sx = Spec::of_field(Field::Sx);
    assert!((sx.value(sx.norm(250.0)) - 250.0).abs() < 1e-6);
    assert_eq!(sx.text(125.0), "125 %");
    assert_eq!(sx.texts(&[50.0, 200.0]), "50–200 %");
    assert_eq!(Spec::of_field(Field::Dy).texts(&[-3.0, 5.0]), "-3–+5 st");
    assert_eq!(Spec::of_field(Field::Velocity).texts(&[64.0, 110.0]), "64–110");
    let steps = Spec::of_field(Field::Steps);
    assert!(steps.stepped() && !sx.stepped());
    assert_eq!(steps.value(steps.norm(3.0)), 3.0);
    // A matrix range: a pan.
    let pan = Spec::of_range(ModRange::Linear { min: -1.0, max: 1.0 }, 0.0, 2, "");
    assert_eq!((pan.norm(0.0), pan.value(1.0), pan.text(0.5)), (0.5, 1.0, "0.50".to_string()));
    let db = Spec::of_range(ModRange::Linear { min: -60.0, max: 6.0 }, 0.0, 1, "db");
    assert_eq!(db.text(-3.0), "-3.0 db");
}

#[test]
fn an_axis_shows_the_driven_value_with_its_own_setting_as_a_mark() {
    let mut a = axis(Field::Dx, &[1.0, 2.0]);
    assert_eq!(a.readout(), "+1.0–+2.0");
    assert_eq!(a.set_mark(), None);
    assert_eq!(a.shown(), 1.0);
    a.driven = Some(-4.0);
    a.drive = Drive::Rows;
    assert_eq!(a.readout(), "-4.00 beats");
    assert_eq!(a.travel(), a.spec.norm(-4.0));
    assert_eq!(a.set_mark(), Some(a.spec.norm(1.0)));
}

#[test]
fn a_drag_sets_every_target_or_moves_them_together() {
    // Absolute: all to the value under the thumb.
    let a = axis(Field::Sx, &[50.0, 200.0]);
    let to = a.moved_to(&a.base, a.spec.norm(50.0), a.spec.norm(100.0));
    assert!(to.iter().all(|v| (v - 100.0).abs() < 1e-6), "{to:?}");
    // Relative (a velocity): each by as much, within the travel.
    let v = axis(Field::Velocity, &[64.0, 100.0, 120.0]);
    let to = v.moved_to(&v.base, v.spec.norm(64.0), v.spec.norm(74.0));
    assert_eq!(to, vec![74.0, 110.0, 127.0]);
}

#[test]
fn a_physics_setting_reads_in_its_range_with_gravitys_detent() {
    use soundcraft_mix::physics::Param;
    let g = Spec::of_physics(Param::Gravity);
    assert_eq!((g.norm(0.0), g.norm(-1.0), g.norm(1.0)), (0.5, 0.0, 1.0));
    assert_eq!(g.value(0.51), 0.0, "near the centre: off (the detent)");
    assert!((g.value(0.75) - 0.5).abs() < 1e-6);
    assert_eq!(g.text(0.5), "↑50%");
    assert_eq!(g.text(0.0), "off");
    assert!(!g.stepped());
    let f = Spec::of_physics(Param::Friction);
    assert_eq!((f.norm(0.25), f.text(0.25)), (0.25, "25%".to_string()));
    assert_eq!(f.default, f64::from(Param::Friction.default_value()));
}
