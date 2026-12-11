use super::*;

const SR: f32 = 48_000.0;
/// At 120 bpm: a quarter note.
const Q: usize = 24_000;

fn chop(params: &[(&str, f32)]) -> Chop {
    let mut c = Chop::new();
    for (id, v) in params {
        assert!(c.set_param(id, *v), "{id}");
    }
    c.prepare(SR, 512, 2);
    c.set_transport(&Transport { playing: true, tempo: 120.0, quarters: 0.0, ..Transport::default() });
    c
}

/// Runs `input` (both sides alike) through in blocks of 240 (a quarter is 100 of them), `before(c, frame)` called before
/// each block.
fn run(c: &mut Chop, input: &[f32], mut before: impl FnMut(&mut Chop, usize)) -> Vec<f32> {
    let mut out = Vec::with_capacity(input.len());
    for (k, part) in input.chunks(240).enumerate() {
        before(c, k * 240);
        let mut io = vec![part.to_vec(), part.to_vec()];
        c.process(&mut io, part.len());
        out.extend_from_slice(&io[0]);
    }
    out
}

fn noise(n: usize) -> Vec<f32> {
    let mut s = 0x2545_f491u32;
    (0..n)
        .map(|_| {
            s ^= s << 13;
            s ^= s >> 17;
            s ^= s << 5;
            (s as f32 / u32::MAX as f32) * 1.6 - 0.8
        })
        .collect()
}

fn sine(hz: f32, n: usize) -> Vec<f32> {
    (0..n).map(|i| (std::f32::consts::TAU * hz * i as f32 / SR).sin() * 0.5).collect()
}

/// Rising zero crossings per second over `x`.
fn hz(x: &[f32]) -> f32 {
    let c = x.windows(2).filter(|w| w[0] < 0.0 && w[1] >= 0.0).count();
    c as f32 * SR / x.len() as f32
}

fn rms(x: &[f32]) -> f32 {
    (x.iter().map(|v| v * v).sum::<f32>() / x.len().max(1) as f32).sqrt()
}

#[test]
fn at_rest_it_is_bit_transparent() {
    let mut c = chop(&[]);
    let input = noise(4 * Q);
    let mut io = vec![input[..512].to_vec(), input[..512].to_vec()];
    c.process(&mut io, 512);
    let out = run(&mut c, &input[512..], |_, _| {});
    assert!(out.iter().zip(&input[512..]).all(|(a, b)| a.to_bits() == b.to_bits()));
    // Busy too: repeating, pitched, filtered, a sample playing.
    samples::publish(900, ChopSample::new(SR, vec![vec![0.25; 4800]]).map(Arc::new));
    for (id, v) in [("repeat", -0.5), ("pitch", 5.0), ("shape", 0.6), ("lowpass", 0.5), ("left_sample", 900.0), ("left", 1.0)] {
        c.set_param(id, v);
    }
    let mut io = vec![input[..512].to_vec(), input[..512].to_vec()];
    for _ in 0..20 {
        c.process(&mut io, 512);
    }
    assert!(io[0].iter().all(|x| x.is_finite()));
}

#[test]
fn steps_shifts_and_pitch_read_from_the_axes() {
    assert_eq!(repeat_step(0.05), None);
    assert_eq!(repeat_step(-0.2).map(|s| s.2), Some("1/4"));
    assert_eq!(repeat_step(-1.0).map(|s| s.2), Some("1/64"));
    assert_eq!(repeat_step(1.0).map(|s| s.2), Some("1/32t"));
    assert_eq!(repeat_step(0.5).map(|s| s.2), Some("1/8t"));
    assert_eq!(shift_quarters(0.0), 0);
    assert_eq!(shift_quarters(1.0), -MAX_SHIFT);
    assert_eq!(shift_quarters(-0.15), 1);
    assert_eq!((semitones(0.6), semitones(-12.4), semitones(7.49)), (1, -12, 7));
    assert_eq!(stretch(0.0), 1.0);
    assert!((stretch(1.0) - 4.0).abs() < 1e-6);
    assert!(decay_ms(0.5).is_none() && decay_ms(-1.0).is_some_and(|ms| (ms - 8.0).abs() < 0.01));
}

/// The output's period: the smallest lag at which it repeats exactly over `span`.
fn repeats_at(x: &[f32], lag: usize) -> bool {
    x.len() > lag && x.iter().zip(&x[lag..]).all(|(a, b)| (a - b).abs() < 1e-6)
}

#[test]
fn repeats_are_exactly_their_note_values_straight_and_triplet() {
    for (x, want) in [(-0.55, Q / 4), (-0.75, Q / 8), (0.45, Q / 3), (0.65, Q / 6)] {
        let mut c = chop(&[]);
        let input = noise(3 * Q);
        let out = run(&mut c, &input, |c, at| {
            if at == Q {
                c.set_param("repeat", x);
            }
        });
        assert_eq!(repeat_step(x).map(|s| (s.0 * Q as f64).round() as usize), Some(want), "{x}");
        // Once the first pass is over and the fade in done, it loops at its length.
        let tail = &out[2 * Q..];
        assert!(repeats_at(tail, want), "{x}: period {want}");
        assert!(!repeats_at(tail, want - 1) && !repeats_at(tail, want + 1));
    }
}

#[test]
fn the_slice_moves_back_a_quarter_at_a_time_and_forward_only_as_far_as_recorded() {
    // The input counts its samples: what plays says where it was read.
    let input: Vec<f32> = (0..4 * Q).map(|i| i as f32).collect();
    let mut c = chop(&[]);
    // A quarter-note repeat engaged at the start of the third quarter, a quarter back.
    let out = run(&mut c, &input, |c, at| {
        if at == 2 * Q {
            c.set_param("repeat", -0.2);
            c.set_param("shift", 0.15);
        }
    });
    let at = 3 * Q + Q / 2;
    assert_eq!(out[at], (Q + Q / 2) as f32, "the quarter before the captured one");
    assert_eq!(c.reading().shift, -1);
    // Forward: none recorded past the capture yet in the first pass, a quarter after it.
    let mut c = chop(&[]);
    let out = run(&mut c, &input, |c, at| {
        if at == 2 * Q {
            c.set_param("repeat", -0.2);
            c.set_param("shift", -1.0);
        }
    });
    assert_eq!(out[2 * Q + 100], (2 * Q + 100) as f32, "first pass: live");
    assert_eq!(out[3 * Q + 100], (3 * Q + 100) as f32, "a pass on: a quarter forward, just recorded");
}

#[test]
fn pitch_moves_by_semitones_and_stretch_keeps_it() {
    let input = sine(441.0, 4 * Q);
    let measure = |params: &[(&str, f32)]| {
        let mut c = chop(&[]);
        let p: Vec<(String, f32)> = params.iter().map(|(a, b)| ((*a).to_string(), *b)).collect();
        let out = run(&mut c, &input, |c, at| {
            if at == Q {
                for (id, v) in &p {
                    c.set_param(id, *v);
                }
            }
        });
        hz(&out[2 * Q..])
    };
    let plain = measure(&[("repeat", -0.2)]);
    assert!((plain - 441.0).abs() < 15.0, "{plain}");
    let up = measure(&[("repeat", -0.2), ("pitch", 12.0)]);
    assert!((up / plain - 2.0).abs() < 0.12, "an octave up: {up}");
    let down = measure(&[("repeat", -0.2), ("pitch", -7.0)]);
    assert!((down / plain - 2f32.powf(-7.0 / 12.0)).abs() < 0.06, "a fifth down: {down}");
    let slow = measure(&[("repeat", -0.2), ("shape", 1.0)]);
    assert!((slow / plain - 1.0).abs() < 0.06, "stretched, the same pitch: {slow}");
    // Live, no repeat: shifted too.
    let live = measure(&[("pitch", 12.0)]);
    assert!((live / plain - 2.0).abs() < 0.12, "{live}");
}

#[test]
fn decay_gates_each_repeat() {
    let input = sine(441.0, 4 * Q);
    let mut c = chop(&[]);
    let out = run(&mut c, &input, |c, at| {
        if at == Q {
            c.set_param("repeat", -0.2);
            c.set_param("shape", -1.0);
        }
    });
    let pass = &out[2 * Q..3 * Q];
    assert!(rms(&pass[..Q / 50]) > 0.1);
    assert!(rms(&pass[Q / 2..]) < 1e-3, "a short stab, then quiet");
}

#[test]
fn the_filters_close_and_open() {
    let at = |params: &[(&str, f32)], f: f32| {
        let mut c = chop(params);
        let input = sine(f, Q);
        let out = run(&mut c, &input, |_, _| {});
        20.0 * (rms(&out[Q / 2..]) / rms(&input[Q / 2..])).log10()
    };
    assert!(at(&[("lowpass", 1.0)], 3000.0) < -40.0);
    assert!(at(&[("lowpass", 1.0)], 60.0).abs() < 3.0);
    assert!(at(&[("highpass", 1.0)], 300.0) < -40.0);
    assert!(at(&[("highpass", 1.0)], 12_000.0).abs() < 3.0);
    assert!(at(&[("lowpass", 0.5)], 5000.0) < -10.0, "{}", lowpass_hz(0.5));
}

#[test]
fn samples_play_while_held_with_their_trim_and_fade_on_release() {
    samples::publish(901, ChopSample::new(SR / 2.0, vec![vec![0.5; 48_000]]).map(Arc::new));
    let mut c = chop(&[("right_sample", 901.0), ("right_trim", -6.0)]);
    let silence = vec![0.0; 2 * Q];
    let out = run(&mut c, &silence, |c, at| {
        if at == 0 {
            c.set_param("right", 1.0);
        }
        if at == Q {
            c.set_param("right", 0.0);
        }
    });
    let level = 0.5 * 10f32.powf(-6.0 / 20.0);
    assert!((out[1000] - level).abs() < 1e-4, "{}", out[1000]);
    assert!(out[Q + 1000] == 0.0, "faded away 10 ms after the release");
    assert!(out[Q + 100] > 0.0 && out[Q + 100] < level, "fading");
    // A press again plays it from its start; an unknown number is silent.
    let mut c = chop(&[("left_sample", 7777.0)]);
    let out = run(&mut c, &silence, |c, at| {
        if at == 0 {
            c.set_param("left", 1.0);
        }
    });
    assert!(out.iter().all(|x| *x == 0.0));
}

/// The largest step between neighbouring samples of `x`.
fn jump(x: &[f32]) -> f32 {
    x.windows(2).map(|w| (w[1] - w[0]).abs()).fold(0.0, f32::max)
}

#[test]
fn a_length_change_while_repeating_crossfades_without_a_click() {
    // 230 Hz: a 1/8 repeat (57.5 cycles) is out of phase with the live sine when it changes.
    let input = sine(230.0, 3 * Q);
    let smooth = jump(&input);
    let at = Q + 240 * 7;
    let mut c = chop(&[]);
    let out = run(&mut c, &input, |c, f| {
        if f == Q / 2 {
            c.set_param("repeat", -0.55);
        }
        if f == at {
            c.set_param("repeat", -0.75);
        }
    });
    let around = &out[at - 480..at + 4800];
    assert!(jump(around) < smooth * 2.5, "{} vs a sine's {}", jump(around), smooth);
    // (Without the crossfade the step is about 0.3 here: the old repeat and the new meet at once.)
    let k = ms_to_samples(FADE_MS, SR) as usize;
    assert!(rms(&out[at + k..at + k + 2400]) > 0.2, "the new repeat plays");
}

#[test]
fn stepped_axes_hold_their_step_near_an_edge() {
    // The first straight step's edge (1/4 to 1/8) on the left.
    let edge = -(DEAD + (1.0 - DEAD) / STRAIGHT.len() as f32);
    let k = |x: f32, held: i32| stepped(x, STRAIGHT.len(), TRIPLETS.len(), held);
    assert_eq!(k(edge + 0.01, 0), -1, "1/4 from rest");
    assert_eq!(k(edge - 0.01, -1), -1, "just over the edge: held");
    assert_eq!(k(edge - 0.05, -1), -2, "well over: 1/8");
    assert_eq!(k(edge + 0.01, -2), -2, "back just over: held");
    assert_eq!(k(edge + 0.05, -2), -1);
    // Agrees with the plain steps away from the edges.
    for x in [-0.9f32, -0.5, 0.0, 0.3, 0.8] {
        assert_eq!(step_of(k(x, 0)).map(|s| s.2), repeat_step(x).map(|s| s.2), "{x}");
    }
    assert_eq!(-stepped(0.5, 16, 16, 0), shift_quarters(0.5));
    // The dead centre has its hysteresis too.
    assert_eq!(k(-DEAD - 0.01, 0), 0, "a stick resting near the centre stays off");
    assert_eq!(k(-DEAD + 0.01, -1), -1);
}
