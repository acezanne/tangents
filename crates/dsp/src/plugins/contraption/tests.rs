use super::presets::{PLATE, POP, PRESETS};
use super::*;
use crate::Plugin;

const SR: f32 = 48_000.0;

fn rig(c: Contraption, sr: f32, mix: f32) -> Rig {
    let mut r = Rig::new();
    r.prepare(sr, 2, c, 0.0, mix);
    r
}

fn run(r: &mut Rig, seconds: f32, sr: f32, mut input: impl FnMut(usize) -> f32) -> [Vec<f32>; 2] {
    let n = (seconds * sr) as usize;
    let mut out = [Vec::with_capacity(n), Vec::with_capacity(n)];
    let mut at = 0;
    while at < n {
        let k = 256.min(n - at);
        let x: Vec<f32> = (0..k).map(|i| input(at + i)).collect();
        let mut io = vec![x.clone(), x];
        r.process(&mut io, k);
        out[0].extend_from_slice(&io[0]);
        out[1].extend_from_slice(&io[1]);
        at += k;
    }
    out
}

fn rms(x: &[f32]) -> f32 {
    (x.iter().map(|v| v * v).sum::<f32>() / x.len().max(1) as f32).sqrt()
}

/// Noise with as much in every octave (seven one-poles; no two seeds alike).
fn pink(seed: u32) -> impl FnMut(usize) -> f32 {
    let mut s = seed | 1;
    let mut b = [0.0f32; 7];
    move |_| {
        s ^= s << 13;
        s ^= s >> 17;
        s ^= s << 5;
        let w = (s as f32 / u32::MAX as f32) * 2.0 - 1.0;
        b[0] = 0.99886 * b[0] + w * 0.0555179;
        b[1] = 0.99332 * b[1] + w * 0.0750759;
        b[2] = 0.96900 * b[2] + w * 0.153852;
        b[3] = 0.86650 * b[3] + w * 0.3104856;
        b[4] = 0.55000 * b[4] + w * 0.5329522;
        b[5] = -0.7616 * b[5] - w * 0.0168980;
        let y = b.iter().sum::<f32>() + w * 0.5362;
        b[6] = w * 0.115926;
        y * 0.11
    }
}

/// How much of `hz` there is in `x`.
fn tone(x: &[f32], hz: f64, sr: f32) -> f64 {
    let w = std::f64::consts::TAU * hz / f64::from(sr);
    let (mut re, mut im) = (0.0, 0.0);
    let n = x.len() as f64;
    for (i, v) in x.iter().enumerate() {
        let win = 0.5 - 0.5 * (std::f64::consts::TAU * i as f64 / n).cos();
        re += f64::from(*v) * win * (w * i as f64).cos();
        im += f64::from(*v) * win * (w * i as f64).sin();
    }
    (re * re + im * im).sqrt() * 4.0 / n
}

fn plate(size: f32, thickness: f32, material: usize) -> Contraption {
    let mut c = PLATE;
    c.bodies[0].size = size;
    c.bodies[0].thickness = thickness;
    c.bodies[0].stuff = Stuff::of(material);
    c
}

#[test]
fn the_constants_the_configs_read_are_the_tables() {
    for (i, m) in MATERIALS.iter().enumerate() {
        assert_eq!(Stuff::of(i), Stuff { stiffness: m.stiffness, density: m.density, loss: m.damping });
    }
    assert_eq!(TIPS.map(|t| t.name), TIP_NAMES);
}

#[test]
fn tg_pop_put_together_from_parts_sounds_as_the_device() {
    for (note, velocity) in [(48u8, 60u8), (60, 100), (71, 127)] {
        let mut a = super::super::pop::Pop::new();
        a.prepare(SR, 256, 2);
        a.note_on(0, note, velocity);
        let mut io = vec![vec![0.0f32; 48_000]; 2];
        a.process(&mut io, 48_000);
        let mut b = rig(POP, SR, 1.0);
        b.note_on(0, note, velocity);
        let y = run(&mut b, 1.0, SR, |_| 0.0);
        for (x, y) in io.iter().zip(&y) {
            let apart: Vec<f32> = x.iter().zip(y).map(|(x, y)| x - y).collect();
            assert!(rms(x) > 0.005, "it sounds");
            println!("{note} {:.4} {:.4} {:.4}", rms(&apart) / rms(x), rms(y) / rms(x), rms(&apart[..4800]) / rms(&x[..4800]));
            assert!(rms(&apart) < 0.25 * rms(x), "note {note}: {:.5} of {:.5}", rms(&apart), rms(x));
        }
    }
}

#[test]
fn no_contraption_gains_energy_and_each_comes_to_exact_rest() {
    for p in &PRESETS {
        let mut c = p.contraption;
        // (Air enough that the wait is short.)
        c.air = 12.0;
        let mut r = rig(c, SR, 1.0);
        for note in [50, 61, 74] {
            r.note_on(0, note, 127);
        }
        let _ = run(&mut r, 0.1, SR, |_| 0.0);
        let mut was = r.machine().energy();
        assert!(was > 1e-6, "{}: struck", p.name);
        for _ in 0..40 {
            let _ = run(&mut r, 0.01, SR, |_| 0.0);
            let now = r.machine().energy();
            assert!(now <= was * 1.0001, "{}: {now} after {was}", p.name);
            was = now;
        }
        let _ = run(&mut r, 4.0, SR, |_| 0.0);
        assert!(r.machine().at_rest(), "{}", p.name);
        let y = run(&mut r, 0.1, SR, |_| 0.0);
        assert!(y.iter().flatten().all(|v| v.abs() < 1e-6), "{}", p.name);
    }
}

#[test]
fn music_through_a_plate_comes_out_about_as_loud_whatever_the_plate() {
    let mut heard = Vec::new();
    for (size, thickness, material) in [(100.0, 0.5, 4), (30.0, 0.5, 4), (250.0, 2.0, 4), (80.0, 3.0, 3), (100.0, 3.0, 2)] {
        let mut r = rig(plate(size, thickness, material), SR, 1.0);
        let y = run(&mut r, 3.0, SR, pink(9));
        heard.push(rms(&y[0][48_000..]).max(rms(&y[1][48_000..])));
    }
    let (lo, hi) = heard.iter().fold((f32::MAX, 0.0f32), |(l, h), v| (l.min(*v), h.max(*v)));
    let mut p = pink(9);
    let dry = rms(&(0..96_000).map(&mut p).collect::<Vec<_>>());
    assert!(hi < 4.0 * lo, "within 12 db of each other: {heard:?}");
    assert!(lo > 0.15 * dry && hi < 1.5 * dry, "{heard:?} against {dry}");
}

#[test]
fn a_larger_thinner_plate_is_denser_and_more_damping_ends_it_sooner() {
    let modes = |c: Contraption| rig(c, SR, 1.0).machine().modes().1;
    assert!(modes(plate(100.0, 0.5, 4)) > 4 * modes(plate(20.0, 2.0, 4)));
    let tail = |air: f32| {
        let mut r = rig(Contraption { air, ..PLATE }, SR, 1.0);
        let _ = run(&mut r, 1.0, SR, pink(3));
        let y = run(&mut r, 1.0, SR, |_| 0.0);
        rms(&y[0][24_000..]) / rms(&y[0][..4_800])
    };
    assert!(tail(12.0) < 0.2 * tail(0.5));
}

#[test]
fn stiffer_springs_lift_the_lowest_modes() {
    // The share of a soft knock under 60 Hz.
    let deep = |stiffness: f32| {
        let mut c = PLATE;
        c.bodies[0].springs.stiffness = stiffness;
        c.exciters[0].tip = 4;
        let mut r = rig(c, SR, 1.0);
        r.note_on(0, 60, 100);
        let y = &run(&mut r, 0.6, SR, |_| 0.0)[0];
        (26..60).map(|hz| tone(y, f64::from(hz), SR)).sum::<f64>() / f64::from(rms(y))
    };
    let (soft, stiff) = (deep(20.0), deep(200_000.0));
    assert!(stiff < 0.6 * soft, "{stiff} after {soft}");
}

#[test]
fn a_thinned_plate_keeps_its_highs() {
    // The high half of the hearing of a plate with three times the modes, thinned or not.
    let highs = |detail: usize| {
        let mut r = rig(
            Contraption { detail, transducer: Transducer { low_cut: 2000.0, high_cut: 20_000.0, ..PLATE.transducer }, ..plate(45.0, 0.8, 4) },
            SR,
            1.0,
        );
        let y = run(&mut r, 2.0, SR, pink(5));
        rms(&y[0][24_000..])
    };
    let (all, thinned) = (highs(DETAIL_MAX), highs(DETAIL_MAX / 3));
    assert!(thinned > 0.6 * all && thinned < 1.6 * all, "{thinned} for {all}");
}

#[test]
fn a_joint_carries_the_sound_from_one_body_to_another() {
    let two = PRESETS[4].contraption;
    let mut cut = two;
    cut.joints[0].hold = Hold::None;
    let struck = |c: Contraption| {
        let mut r = rig(c, SR, 1.0);
        r.note_on(0, 48, 127);
        rms(&run(&mut r, 0.5, SR, |_| 0.0)[0])
    };
    assert!(struck(two) > 1e-3);
    assert_eq!(struck(cut), 0.0, "the glass is not heard in the steel without its spring");
}

#[test]
fn a_tuned_body_plays_the_notes_pitch() {
    for (which, note) in [(0usize, 55u8), (0, 64), (3, 57), (3, 69)] {
        let mut r = rig(PRESETS[which].contraption, SR, 1.0);
        r.note_on(0, note, 90);
        let y = run(&mut r, 0.5, SR, |_| 0.0);
        let hz = 440.0 * 2f64.powf((f64::from(note) - 69.0) / 12.0);
        let at = |cents: f64| tone(&y[0], hz * 2f64.powf(cents / 1200.0), SR);
        let best = (-60..=60).map(f64::from).max_by(|a, b| at(*a).total_cmp(&at(*b))).unwrap();
        assert!(best.abs() <= 6.0, "{} note {note}: {best} cents off", PRESETS[which].name);
    }
}

#[test]
fn the_tips_go_from_dull_to_bright() {
    // (The share of a hit above 2 kHz.)
    let bright = |tip: usize| {
        let mut c = PLATE;
        c.exciters[0].tip = tip;
        c.exciters[1] = Exciter::NONE;
        let mut r = rig(c, SR, 1.0);
        r.note_on(0, 60, 100);
        let y = &run(&mut r, 0.3, SR, |_| 0.0)[0];
        let step: Vec<f32> = y.windows(2).map(|w| w[1] - w[0]).collect();
        rms(&step) / rms(y)
    };
    let by: Vec<f32> = (0..TIPS.len()).map(bright).collect();
    let [wood, metal, glass, felt, rubber, cork] = by[..] else { panic!() };
    assert!(rubber < felt && felt < cork && cork < wood && wood < metal && metal < glass, "{by:?}");
}

#[test]
fn notes_go_to_the_exciters_they_are_for() {
    // The first strikes a body that is heard, the second one that is not.
    let mut c = PLATE;
    c.bodies[1] = c.bodies[0];
    c.exciters[1].at = Spot::on(1, 0.5, 0.4);
    let heard = |notes: Notes, played: &[u8]| {
        let mut r = rig(Contraption { notes, ..c }, SR, 1.0);
        let mut out = Vec::new();
        for n in played {
            r.reset_sound();
            r.note_on(0, *n, 100);
            out.push(rms(&run(&mut r, 0.05, SR, |_| 0.0)[0]) > 0.0);
        }
        out
    };
    assert_eq!(heard(Notes::Both, &[40, 80]), [true, true]);
    assert_eq!(heard(Notes::First, &[40, 80]), [true, true]);
    assert_eq!(heard(Notes::Split, &[59, 60]), [true, false]);
    assert_eq!(heard(Notes::Turns, &[60, 60, 60]), [true, false, true]);
    assert_eq!(heard(Notes::Place, &[60, EXCITER_NOTE, EXCITER_NOTE + 1, 127]), [true, true, false, false]);
}

#[test]
fn a_knock_kept_as_a_note_sounds_as_it_did() {
    let c = Contraption { notes: Notes::Place, ..PLATE };
    assert!((0..EXCITER_NOTE).all(|n| place_of(n).is_some_and(|at| note_at(at) == n)));
    // What `by` does, against the note.
    let alike = |note: u8, velocity: u8, by: &[(u8, u8)]| {
        let (mut hand, mut kept) = (rig(c, SR, 1.0), rig(c, SR, 1.0));
        by.iter().for_each(|&(cc, v)| hand.midi(0, [0xB0, cc, v]));
        kept.note_on(0, note, velocity);
        let [a, b] = [&mut hand, &mut kept].map(|r| run(r, 0.3, SR, |_| 0.0)[0].clone());
        let dot = |x: &[f32], y: &[f32]| x.iter().zip(y).map(|(a, b)| f64::from(a * b)).sum::<f64>();
        dot(&a, &b) / dot(&a, &a).max(dot(&b, &b)).max(1e-12)
    };
    for (at, velocity) in [([0.2, 0.7], 100), ([0.8, 0.3], 30)] {
        let note = note_at(at);
        let aim = place_of(note).unwrap().map(|v| super::super::pop::aim_value(2.0 * v - 1.0));
        let knock = |x: u8| [(hand::X, x), (hand::Y, aim[1]), (hand::HARD, velocity), (hand::KNOCK, 1)];
        // (The hand's place is a little coarse too.)
        assert!(alike(note, velocity, &knock(aim[0])) > 0.9, "{at:?}");
        assert!(alike(note, velocity, &knock(aim[0] / 2 + 32)) < 0.8, "and elsewhere otherwise");
    }
    assert!(alike(EXCITER_NOTE, 90, &[(hand::WITH, 1), (hand::HARD, 90), (hand::KNOCK, 1)]) > 0.999, "an exciter set off");
}

#[test]
fn a_moved_pickup_fades_and_a_resized_plate_rings_on() {
    let step = |r: &mut Rig, c: Contraption| {
        r.set(c, 0.0, 1.0);
        let y = run(r, 0.02, SR, |_| 0.0);
        y[0].windows(2).map(|w| (w[1] - w[0]).abs()).fold(0.0f32, f32::max)
    };
    let mut c = PLATE;
    c.exciters[0].tip = 4;
    let mut r = rig(c, SR, 1.0);
    r.note_on(0, 60, 127);
    let _ = run(&mut r, 0.3, SR, |_| 0.0);
    let still = step(&mut r, c);
    let mut moved = c;
    moved.pickups[0].at = Spot::on(0, 0.9, 0.9);
    let jumped = step(&mut r, moved);
    assert!(jumped < 12.0 * still, "{jumped} against {still}: no click");
    moved.bodies[0].size = 60.0;
    let _ = step(&mut r, moved);
    assert!(rms(&run(&mut r, 0.05, SR, |_| 0.0)[0]) > 1e-3, "it goes on ringing");
}

/// A low tone through a plate whose size (or thickness) goes on in steps, sixty a second, as a hand on a
/// gamepad or a slider sends them: nothing is heard far over the tone but what is there at rest too.
#[test]
fn a_plate_resized_as_it_sounds_neither_scratches_nor_clicks() {
    let tone = |i: usize| 0.2 * (i as f32 * std::f32::consts::TAU * 110.0 / SR).sin();
    // What is over a few kHz, against all of it.
    let over = |y: &[f32]| {
        let mut y = y.to_vec();
        let all = rms(&y);
        for _ in 0..3 {
            y = y.windows(2).map(|w| w[1] - w[0]).collect();
        }
        rms(&y) / all
    };
    type Resize = fn(&mut Body, f32);
    let sizes: [(&str, Resize); 5] = [
        ("large", |b, t| b.size = 160.0 * 1.75f32.powf(t)),
        ("smaller", |b, t| b.size = 200.0 * 0.3f32.powf(t)),
        ("small", |b, t| b.size = 30.0 * 2f32.powf(t)),
        ("thicker", |b, t| b.thickness = 0.4 * 4f32.powf(t)),
        ("a cymbal", |b, t| (b.kind, b.size) = (Kind::Cymbal, 160.0 * 0.5f32.powf(t))),
    ];
    for (name, size) in sizes {
        let at = |t: f32| {
            let mut c = PLATE;
            size(&mut c.bodies[0], t);
            c
        };
        let mut r = rig(at(0.0), SR, 1.0);
        let _ = run(&mut r, 0.5, SR, tone);
        let (step, steps) = (800, 36);
        let mut moved = Vec::new();
        for k in 0..steps {
            r.set(at(k as f32 / steps as f32), 0.0, 1.0);
            let y = run(&mut r, step as f32 / SR, SR, |i| tone(24_000 + k * step + i));
            moved.extend_from_slice(&y[0]);
        }
        let over = over(&moved);
        assert!(over < 0.002, "{name}: {over}");
    }
}

/// A cymbal struck on its bell pings: a few tones are most of it, where on its bow there are many. And what is off
/// it in a corner of the square round it is on its rim.
#[test]
fn a_cymbal_pings_on_its_bell_and_washes_on_its_bow() {
    let c = PRESETS[5].contraption;
    let struck = |x: f32, y: f32| {
        let mut r =
            rig(Contraption { exciters: [Exciter { at: Spot::on(0, x, y), ..c.exciters[0] }, Exciter::NONE], notes: Notes::First, ..c }, SR, 1.0);
        r.note_on(0, 60, 100);
        run(&mut r, 0.5, SR, |_| 0.0)[0].clone()
    };
    // (How much of what is between 200 and 3000 Hz is in its ten strongest tones.)
    let clear = |y: &[f32]| {
        let mut all: Vec<f64> = (200..3000).step_by(4).map(|hz| tone(y, f64::from(hz), SR).powi(2)).collect();
        all.sort_by(|a, b| b.total_cmp(a));
        all[..10].iter().sum::<f64>() / all.iter().sum::<f64>()
    };
    let (bow, bell) = (struck(0.2, 0.3), struck(0.55, 0.52));
    assert!(rms(&bow) > 1e-3 && rms(&bell) > 1e-3);
    assert!(clear(&bell) > 1.3 * clear(&bow), "{} on the bell, {} on the bow", clear(&bell), clear(&bow));
    let rim = 0.5 - 0.5 * 0.5f32.sqrt();
    let apart: Vec<f32> = struck(0.0, 0.0).iter().zip(struck(rim, rim)).map(|(a, b)| a - b).collect();
    assert!(rms(&apart) < 1e-3 * rms(&struck(rim, rim)));
}

/// A sheet made a cymbal while it sounds, and back: no more than a start from rest, and in tune it has its notes'
/// pitches as the sheet has.
#[test]
fn tg_plate_becomes_a_cymbal_and_back() {
    use crate::plugins::plate::Plate;
    let mut p = Plate::new();
    let sound = |p: &mut Plate| {
        let mut io = vec![vec![0.0f32; 9600]; 2];
        p.process(&mut io, 9600);
        io.swap_remove(0)
    };
    p.set_param("mix", 100.0);
    p.note_on(0, 60, 100);
    let sheet = sound(&mut p);
    p.set_param("body", 1.0);
    sound(&mut p);
    p.note_on(0, 60, 100);
    let cymbal = sound(&mut p);
    p.set_param("body", 0.0);
    sound(&mut p);
    p.note_on(0, 60, 100);
    let again = sound(&mut p);
    let apart = |a: &[f32], b: &[f32]| rms(&a.iter().zip(b).map(|(a, b)| a - b).collect::<Vec<_>>()) / rms(a);
    assert!(apart(&sheet, &cymbal) > 0.5 && apart(&sheet, &again) < 0.01, "{} {}", apart(&sheet, &cymbal), apart(&sheet, &again));
    for note in [52u8, 64] {
        let mut p = Plate::new();
        for (id, v) in [("body", 1.0), ("pitch", 1.0), ("mix", 100.0), ("exciter1_x", 0.1), ("exciter1_y", 0.1)] {
            p.set_param(id, v);
        }
        p.note_on(0, note, 100);
        let y = sound(&mut p);
        let at = |n: u8| tone(&y[1000..], 440.0 * 2f64.powf((f64::from(n) - 69.0) / 12.0), SR);
        assert!(at(note) > 4.0 * at(note - 2) && at(note) > 4.0 * at(note + 2), "{note}: {} {} {}", at(note - 2), at(note), at(note + 2));
    }
}

#[test]
fn hits_told_early_wait_for_their_time() {
    let mut r = rig(PLATE, SR, 1.0);
    r.note_on(1000, 60, 100);
    let y = run(&mut r, 0.05, SR, |_| 0.0);
    let first = y[0].iter().position(|v| *v != 0.0).unwrap();
    assert!((1000..1004).contains(&first), "{first}");
}

/// Everything at its ends and beyond, at every rate: bounded, finite, no panic.
#[test]
fn nothing_sent_breaks_it() {
    let info = &super::super::workshop::WORKSHOP_INFO;
    let mut s = 0x9E37_79B9u32;
    let mut next = move || {
        s ^= s << 13;
        s ^= s >> 17;
        s ^= s << 5;
        s
    };
    for (round, sr) in [44_100.0, 48_000.0, 96_000.0, 192_000.0, 8000.0].into_iter().cycle().take(40).enumerate() {
        let mut w = crate::create(info.id).unwrap();
        w.prepare(sr, 64, 2);
        for step in 0..6 {
            for p in info.params {
                let v = match next() % 5 {
                    0 => p.min,
                    1 => p.max,
                    2 => f32::NAN,
                    3 => p.from_normalized((next() % 1000) as f32 / 999.0),
                    _ => continue,
                };
                w.set_param(p.id, v);
            }
            for cc in 20..28 {
                w.midi((next() % 100) as usize, [0xB0, cc, (next() % 128) as u8]);
            }
            w.note_on((next() % 5000) as usize, (next() % 128) as u8, (next() % 128) as u8);
            w.key_on(3, 60, 100);
            w.note_off(9, 60);
            let bad = if step == 3 { f32::NAN } else { 1.0 };
            w.set_param("mix", 100.0);
            for _ in 0..4 {
                let mut io = vec![(0..512).map(|i| if i % 7 == 0 { bad } else { -1.0 }).collect::<Vec<f32>>(); 2];
                w.process(&mut io, 512);
                assert!(io.iter().flatten().all(|v| v.is_finite() && v.abs() <= 2.0), "round {round} step {step}");
            }
        }
    }
}

/// tg-plate's sheet with a sensor near a corner.
fn sensed(smooth: f32, scale: f32) -> Contraption {
    let mut c = PLATE;
    c.sensors[0] = Sensor { at: Spot::on(0, 0.85, 0.8), smooth, scale };
    c
}

/// How far from rest the first sensor's readings get at the most over `seconds`.
fn swing(r: &mut Rig, seconds: f32) -> [f32; sway::READS] {
    let mut most = [0.0f32; sway::READS];
    for _ in 0..(seconds * SR / 256.0) as usize {
        run(r, 256.0 / SR, SR, |_| 0.0);
        let now = r.reading().sensors[0];
        most = std::array::from_fn(|k| most[k].max((now[k] - 0.5).abs()));
    }
    most
}

#[test]
fn a_sensor_rests_at_a_half_moves_with_a_strike_and_comes_back() {
    let mut r = rig(sensed(0.0, 1.0), SR, 1.0);
    run(&mut r, 0.1, SR, |_| 0.0);
    assert_eq!(r.reading().sensors, [[0.5; sway::READS]; SENSORS], "at rest, and where no sensor is");
    r.note_on(0, 60, 127);
    let most = swing(&mut r, 1.0);
    assert!(most.iter().all(|m| *m > 0.05), "its height and both its tilts are read: {most:?}");
    assert_eq!(r.reading().sensors[1], [0.5; sway::READS], "the sensor that is not there reads nothing");
    run(&mut r, 20.0, SR, |_| 0.0);
    assert_eq!(r.reading().sensors[0], [0.5; sway::READS], "exactly at rest again");
    assert!(!r.machine().sway().moving());
}

#[test]
fn a_sensor_is_scaled_and_smoothed_as_it_says() {
    let most = |smooth: f32, scale: f32| {
        let mut r = rig(sensed(smooth, scale), SR, 1.0);
        r.note_on(0, 60, 100);
        swing(&mut r, 1.5)
    };
    let (plain, small, slow) = (most(0.0, 1.0), most(0.0, 0.25), most(0.6, 1.0));
    for k in 0..sway::READS {
        assert!(small[k] < 0.5 * plain[k], "scaled down: {small:?} against {plain:?}");
        assert!(slow[k] < 0.8 * plain[k], "smoothed: {slow:?} against {plain:?}");
    }
    assert_eq!(most(0.0, 0.0), [0.0; sway::READS], "scaled to nothing");
}

#[test]
fn sensors_change_nothing_that_is_heard_and_nothing_moves_for_none() {
    let heard = |c: Contraption| {
        let mut r = rig(c, SR, 1.0);
        r.note_on(0, 60, 100);
        let out = run(&mut r, 0.5, SR, pink(3));
        (out, r.machine().sway().moving())
    };
    let ((with, moving), (without, still)) = (heard(sensed(0.2, 1.0)), heard(PLATE));
    assert_eq!(with, without);
    assert!(moving && !still, "kept moving only where a sensor is");
}

/// A bounce renders in other blocks than the device played in: the sensors must say the same.
#[test]
fn sensors_read_the_same_in_blocks_of_any_length() {
    let read = |block: usize| {
        let mut r = rig(sensed(0.1, 1.0), SR, 1.0);
        r.note_on(40, 60, 110);
        let mut at = 0;
        while at < 24_000 {
            let k = block.min(24_000 - at);
            let mut io = vec![vec![0.0f32; k]; 2];
            r.process(&mut io, k);
            at += k;
        }
        r.reading().sensors[0]
    };
    let (a, b) = (read(64), read(1000));
    assert!(a.iter().all(|v| (v - 0.5).abs() > 1e-3), "still moving: {a:?}");
    assert_eq!(a, b);
}

/// The sound through the transducer shivers the sheet, and a sensor on it.
#[test]
fn the_sound_shaking_the_sheet_moves_its_sensors() {
    let mut r = rig(sensed(0.0, 1.0), SR, 1.0);
    let mut noise = pink(9);
    let mut most = 0.0f32;
    for _ in 0..200 {
        run(&mut r, 256.0 / SR, SR, &mut noise);
        most = most.max((r.reading().sensors[0][0] - 0.5).abs());
    }
    assert!(most > 0.01, "{most}");
}

/// Notes in tune strike the sheet's copy: the sheet that is seen moves all the same.
#[test]
fn notes_in_tune_move_the_sensors_too() {
    use crate::plugins::plate::Plate;
    let mut p = Plate::new();
    p.set_param("sensors", 1.0);
    p.set_param("pitch", 1.0);
    p.note_on(0, 60, 120);
    let mut io = vec![vec![0.0f32; 4800]; 2];
    p.process(&mut io, 4800);
    let read = p.contraption_reading().unwrap().sensors[0];
    assert!(read.iter().any(|v| (v - 0.5).abs() > 0.02), "{read:?}");
}

/// Where the plate is struck, in samples: what the pulses put in, by the steps of the sound's own energy.
fn struck_at(rebound: [f32; 2], play: impl Fn(&mut Rig), seconds: f32) -> (Vec<(usize, f32)>, [Vec<f32>; 2]) {
    let mut c = PLATE;
    c.exciters[0].rebound = rebound[0];
    c.exciters[1].rebound = rebound[1];
    let mut r = rig(c, SR, 1.0);
    play(&mut r);
    let (mut hits, mut count, mut out) = (Vec::new(), r.reading().exciters[0].0, [Vec::new(), Vec::new()]);
    for block in 0..(seconds * SR) as usize / 64 {
        let [a, b] = run(&mut r, 64.0 / SR, SR, |_| 0.0);
        out[0].extend(a);
        out[1].extend(b);
        let (now, hard) = r.reading().exciters[0];
        if now != count {
            hits.push((block * 64, hard));
            count = now;
        }
    }
    (hits, out)
}

fn set_off(r: &mut Rig) {
    for (cc, v) in [(hand::WITH, 1), (hand::HARD, 110), (hand::KNOCK, 1)] {
        r.midi(0, [0xB0, cc, v]);
    }
}

/// An exciter pushed back down lands again and again, softer and sooner each time; pushed harder it lands
/// sooner; not pushed it strikes once.
#[test]
fn a_rebound_lands_softer_and_sooner() {
    let (none, _) = struck_at([0.0; 2], set_off, 1.5);
    assert!(none.is_empty(), "{none:?}");
    let mut before = usize::MAX;
    for push in [0.1, 0.4, 0.7] {
        let (hits, _) = struck_at([push, 0.0], set_off, 1.5);
        assert!(hits.len() >= 3, "{push}: {hits:?}");
        assert!(hits.windows(2).all(|w| w[1].1 < w[0].1), "{push}: {hits:?}");
        let gaps: Vec<_> = std::iter::once(hits[0].0).chain(hits.windows(2).map(|w| w[1].0 - w[0].0)).collect();
        assert!(gaps.windows(2).all(|w| w[1] <= w[0] + 64), "{push}: {gaps:?}");
        assert!(hits[0].0 < before, "{push}: {hits:?}");
        before = hits[0].0;
    }
}

/// The push may come a moment after the hit, change while it bounces, and go: then it lands no more.
#[test]
fn a_rebound_follows_the_push() {
    let mut c = PLATE;
    let mut r = rig(c, SR, 1.0);
    set_off(&mut r);
    let lands = |r: &mut Rig, seconds| {
        let was = r.reading().exciters[0].0;
        run(r, seconds, SR, |_| 0.0);
        r.reading().exciters[0].0 - was
    };
    assert_eq!(lands(&mut r, 0.03), 0);
    c.exciters[0].rebound = 0.5;
    r.set(c, 0.0, 1.0);
    assert!(lands(&mut r, 0.25) >= 1, "caught in the air");
    c.exciters[0].rebound = 0.0;
    r.set(c, 0.0, 1.0);
    assert_eq!(lands(&mut r, 1.0), 0, "let go");
    c.exciters[0].rebound = 0.5;
    r.set(c, 0.0, 1.0);
    assert_eq!(lands(&mut r, 1.0), 0, "gone for good");
}

/// An exciter held strikes on the song's own lines while it plays, and stopped in its tempo from the knock on,
/// whatever the blocks; let go, no more.
#[test]
fn an_exciter_held_strikes_on_the_beat() {
    for playing in [true, false] {
        for block in [64, 441, 1024] {
            let mut r = rig(PLATE, SR, 1.0);
            // (At 120 an eighth is 12000 samples; the song is 3000 before one.)
            let (mut at, mut hits, mut count) = (9000usize, Vec::new(), 0);
            set_off(&mut r);
            r.midi(0, [0xB0, hand::HELD, 1]);
            while at < 9000 + 60_000 {
                let quarters = if playing { at as f64 / 24_000.0 } else { 0.0 };
                r.transport(&crate::Transport { playing, tempo: 120.0, quarters, ..Default::default() });
                let mut io = vec![vec![0.0; block]; 2];
                r.process(&mut io, block);
                let now = r.reading().exciters[0].0;
                if now != count {
                    assert_eq!(now, count + 1);
                    (count, _) = (now, hits.push(at));
                }
                at += block;
            }
            let first = if playing { 24_000 } else { 21_000 };
            for (i, hit) in hits.iter().enumerate() {
                let line = first + i * 12_000;
                assert!((*hit..*hit + block).contains(&line), "{playing} {block}: {hits:?}");
            }
            assert!(hits.len() >= 3, "{playing} {block}: {hits:?}");
            r.midi(0, [0xB0, hand::HELD, 0]);
            run(&mut r, 1.0, SR, |_| 0.0);
            assert_eq!(r.reading().exciters[0].0, count, "let go");
        }
    }
}

/// Rolled, an exciter strikes at once and goes on by itself, whatever the blocks: sooner and a little softer the
/// more it is pressed, from where it is when that changes. While it is held the beats have it, and the roll goes
/// on after the last of them.
#[test]
fn an_exciter_rolled_goes_on_faster_the_more_it_is_pressed() {
    let press = |r: &mut Rig, value| [(hand::WITH, 1), (hand::HARD, 110), (hand::ROLL, value)].map(|(cc, v)| r.midi(0, [0xB0, cc, v]));
    let count = |r: &mut Rig, seconds, block: usize| {
        let was = r.reading().exciters[0].0;
        for _ in 0..(seconds * SR) as usize / block {
            let mut io = vec![vec![0.0; block]; 2];
            r.process(&mut io, block);
        }
        r.reading().exciters[0].0 - was
    };
    for block in [64, 441, 1024] {
        let mut r = rig(PLATE, SR, 1.0);
        press(&mut r, 1);
        assert_eq!(count(&mut r, 0.05, block), 1, "at once");
        let mut before = (count(&mut r, 2.0, block), r.reading().exciters[0].1);
        assert!(before.0 >= 3, "{before:?}");
        for value in [40, 80, 127] {
            press(&mut r, value);
            let now = (count(&mut r, 2.0, block), r.reading().exciters[0].1);
            assert!(now.0 > before.0 && now.1 < before.1, "{block} {value}: {before:?} {now:?}");
            assert!((f64::from(now.0) - 2.0 / rebound::roll(f32::from(value as u8) / 127.0, 0, 0.5).0).abs() <= 1.5, "{now:?}");
            before = now;
        }
        r.midi(0, [0xB0, hand::HELD, 1]);
        assert!((3..=5).contains(&count(&mut r, 1.0, block)), "eighths at 120");
        r.midi(0, [0xB0, hand::HELD, 0]);
        assert!(count(&mut r, 1.0, block) > 10, "and on");
        press(&mut r, 0);
        assert_eq!(count(&mut r, 1.0, block), 0, "let go");
    }
}

/// Kept in time, a roll strikes on the song's lines, closer ones the more it is pressed.
#[test]
fn a_roll_in_time_strikes_on_the_lines() {
    for (value, quarters) in [(1, 1.0), (64, 1.0 / 3.0), (127, 0.125)] {
        let mut r = rig(PLATE, SR, 1.0);
        r.set_in_time(true);
        let (mut at, mut count, mut hits) = (9000usize, 0, 0);
        for (cc, v) in [(hand::WITH, 1), (hand::HARD, 110), (hand::ROLL, value)] {
            r.midi(0, [0xB0, cc, v]);
        }
        while at < 120_000 {
            r.transport(&crate::Transport { playing: true, tempo: 120.0, quarters: at as f64 / 24_000.0, ..Default::default() });
            let mut io = vec![vec![0.0; 64]; 2];
            r.process(&mut io, 64);
            let now = r.reading().exciters[0].0;
            if now != count && at > 9000 {
                let off = (at as f64 / 24_000.0 / quarters).rem_euclid(1.0) * quarters * 24_000.0;
                assert!(off > quarters * 24_000.0 - 65.0 || off < 1.0, "{value}: {off}");
                hits += 1;
            }
            count = now;
            at += 64;
        }
        assert!((f64::from(hits) - 4.6 / quarters).abs() <= 2.0, "{value}: {hits}");
    }
}

/// An exciter lighter than they once were stays on shorter, so that it sounds brighter, and is softer.
#[test]
fn the_lightest_exciter_is_the_brightest() {
    let sound = |weight| {
        let mut c = PLATE;
        c.exciters[0].weight = weight;
        struck_at_with(c)
    };
    let (light, was) = (sound(LIGHTEST), sound(0.0));
    let bright = |x: &[f32]| rms(&x.windows(2).map(|w| w[1] - w[0]).collect::<Vec<_>>()) / rms(x);
    assert!(bright(&light) > 1.1 * bright(&was), "{} {}", bright(&light), bright(&was));
    assert!(rms(&light) < rms(&was));
}

fn struck_at_with(c: Contraption) -> Vec<f32> {
    let mut r = rig(c, SR, 1.0);
    set_off(&mut r);
    let [out, _] = run(&mut r, 0.2, SR, |_| 0.0);
    out
}

/// The hand on a cymbal strikes where it is, bounces as the first exciter does, and kept there goes on on the
/// beat wherever it is moved to.
#[test]
fn the_hand_on_a_cymbal_bounces_and_goes_on() {
    let mut c = PLATE;
    c.bodies[0].kind = Kind::Cymbal;
    c.exciters[0].rebound = 0.5;
    let mut r = rig(c, SR, 1.0);
    for (cc, v) in [(hand::X, 90), (hand::Y, 64), (hand::HARD, 110), (hand::KNOCK, 1)] {
        r.midi(0, [0xB0, cc, v]);
    }
    run(&mut r, 0.4, SR, |_| 0.0);
    let seen = r.reading();
    assert!(seen.places >= 3, "{}", seen.places);
    assert!(seen.struck[0].0.x > 0.6 && seen.struck[1].1 < seen.struck[0].1, "{:?}", seen.struck);
    c.exciters[0].rebound = 0.0;
    r.set(c, 0.0, 1.0);
    run(&mut r, 1.0, SR, |_| 0.0);
    let before = r.reading().places;
    r.midi(0, [0xB0, hand::KEEP, 127]);
    r.midi(0, [0xB0, hand::X, 20]);
    run(&mut r, 1.1, SR, |_| 0.0);
    let seen = r.reading();
    assert_eq!(seen.places - before, 4, "eighths at 120");
    assert!(seen.struck[before as usize % SEEN].0.x < 0.4, "where it was moved to");
    r.midi(0, [0xB0, hand::KEEP, 0]);
    run(&mut r, 1.0, SR, |_| 0.0);
    assert_eq!(r.reading().places, seen.places);
}

/// A cymbal held between the fingers falls silent soon and stays dull however it is struck; let go, it rings.
#[test]
fn a_cymbal_grabbed_is_damped_until_it_is_let_go() {
    let mut c = PLATE;
    c.bodies[0].kind = Kind::Cymbal;
    let tail = |hold: &[(f32, u8)]| {
        let mut r = rig(c, SR, 1.0);
        set_off(&mut r);
        run(&mut r, 0.1, SR, |_| 0.0);
        for (seconds, on) in hold {
            r.midi(0, [0xB0, hand::HOLD, *on]);
            run(&mut r, *seconds, SR, |_| 0.0);
        }
        // Struck again, whatever holds it.
        let left = rms(&run(&mut r, 0.05, SR, |_| 0.0)[0]);
        for (cc, v) in [(hand::WITH, 1), (hand::HARD, 110), (hand::KNOCK, 2)] {
            r.midi(0, [0xB0, cc, v]);
        }
        run(&mut r, 0.25, SR, |_| 0.0);
        (left, rms(&run(&mut r, 0.05, SR, |_| 0.0)[0]))
    };
    let (rings, struck) = tail(&[(0.3, 0)]);
    let (held, dull) = tail(&[(0.3, 127)]);
    let (_, free) = tail(&[(0.3, 127), (0.1, 0)]);
    assert!(held < 0.01 * rings, "{held} {rings}");
    assert!(dull < 0.05 * struck, "{dull} {struck}");
    assert!(free > 0.5 * struck, "{free} {struck}");
}
