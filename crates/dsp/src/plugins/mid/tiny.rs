//! A tiny SoundFont 2 made in code, for tests and self-checks (no file needed): three
//! samples and three presets.
//!
//! - program 0: a sine, 440 Hz at its root key 69, looping, released over 0.3 s;
//! - program 1: a bright saw, 220 Hz at key 57, looping, released over 0.2 s, a 5 ms attack;
//! - kit 0 (bank 128): a decaying noise burst on keys 36 (kick), 42 and 46 (the hi-hats, one
//!   exclusive class), played once.

/// A sample: its name, frames, rate, root key, loop (start, end; none: plays once).
struct Sample {
    data: Vec<i16>,
    rate: u32,
    root: u8,
    looped: Option<(u32, u32)>,
}

/// SoundFont generators (type, amount).
type Gens = Vec<(u16, u16)>;

const KEY_RANGE: u16 = 43;
const INSTRUMENT: u16 = 41;
const SAMPLE_ID: u16 = 53;
const SAMPLE_MODES: u16 = 54;
const ATTACK_VOL: u16 = 34;
const RELEASE_VOL: u16 = 38;
const EXCLUSIVE: u16 = 57;
const SCALE_TUNING: u16 = 56;

fn keys(lo: u8, hi: u8) -> (u16, u16) {
    (KEY_RANGE, u16::from(lo) | u16::from(hi) << 8)
}

/// Seconds as SoundFont timecents.
fn timecents(s: f32) -> u16 {
    let tc = (1200.0 * s.log2()).round() as i16;
    tc as u16
}

fn chunk(id: &[u8; 4], body: &[u8]) -> Vec<u8> {
    let mut v = id.to_vec();
    v.extend_from_slice(&u32::try_from(body.len()).unwrap_or(0).to_le_bytes());
    v.extend_from_slice(body);
    if body.len() % 2 == 1 {
        v.push(0);
    }
    v
}

fn list(kind: &[u8; 4], chunks: &[Vec<u8>]) -> Vec<u8> {
    let mut body = kind.to_vec();
    chunks.iter().for_each(|c| body.extend_from_slice(c));
    chunk(b"LIST", &body)
}

fn name20(s: &str) -> [u8; 20] {
    let mut n = [0u8; 20];
    for (d, b) in n.iter_mut().zip(s.bytes().take(19)) {
        *d = b;
    }
    n
}

/// Zones' bags and generators: (bag chunk, generator chunk), the terminal entries included.
fn bags(zones: &[&Gens]) -> (Vec<u8>, Vec<u8>) {
    let (mut bag, mut gens) = (Vec::new(), Vec::new());
    let mut n = 0u16;
    for z in zones {
        bag.extend_from_slice(&n.to_le_bytes());
        bag.extend_from_slice(&0u16.to_le_bytes());
        for (t, a) in z.iter() {
            gens.extend_from_slice(&t.to_le_bytes());
            gens.extend_from_slice(&a.to_le_bytes());
            n += 1;
        }
    }
    bag.extend_from_slice(&n.to_le_bytes());
    bag.extend_from_slice(&0u16.to_le_bytes());
    gens.extend_from_slice(&[0; 4]);
    (bag, gens)
}

/// The file's bytes.
pub fn bytes() -> Vec<u8> {
    let rate = 44_000u32;
    let tau = std::f32::consts::TAU;
    // 440 Hz at 44 kHz: 100 samples a cycle; looped over ten cycles.
    let sine: Vec<i16> = (0..4_000).map(|i| ((tau * i as f32 / 100.0).sin() * 20_000.0) as i16).collect();
    // 220 Hz: 200 samples a cycle, a falling ramp (every harmonic).
    let saw: Vec<i16> = (0..4_000).map(|i| ((1.0 - 2.0 * ((i % 200) as f32 / 200.0)) * 16_000.0) as i16).collect();
    // A noise burst falling over a tenth of a second.
    let mut seed = 0x1234_5678u32;
    let noise: Vec<i16> = (0..4_400)
        .map(|i| {
            seed ^= seed << 13;
            seed ^= seed >> 17;
            seed ^= seed << 5;
            let x = (seed >> 8) as f32 / (1u32 << 24) as f32 * 2.0 - 1.0;
            (x * 24_000.0 * (-(i as f32) / 900.0).exp()) as i16
        })
        .collect();
    let samples = [
        Sample { data: sine, rate, root: 69, looped: Some((1_000, 2_000)) },
        Sample { data: saw, rate, root: 57, looped: Some((2_000, 4_000)) },
        Sample { data: noise, rate, root: 60, looped: None },
    ];
    // The sample data (each followed by 46 zeros, as the format asks) and its headers.
    let (mut smpl, mut shdr) = (Vec::new(), Vec::new());
    let mut at = 0u32;
    for (i, s) in samples.iter().enumerate() {
        let n = u32::try_from(s.data.len()).unwrap_or(0);
        s.data.iter().for_each(|x| smpl.extend_from_slice(&x.to_le_bytes()));
        smpl.extend_from_slice(&[0; 92]);
        let (ls, le) = s.looped.unwrap_or((0, 0));
        shdr.extend_from_slice(&name20(&format!("s{i}")));
        for v in [at, at + n, at + ls, at + le, s.rate] {
            shdr.extend_from_slice(&v.to_le_bytes());
        }
        shdr.extend_from_slice(&[s.root, 0, 0, 0, 1, 0]);
        at += n + 46;
    }
    shdr.extend_from_slice(&name20("EOS"));
    shdr.extend_from_slice(&[0; 26]);
    // Instruments: the sine, the saw, the kit (three zones).
    let sine_zone: Gens = vec![(RELEASE_VOL, timecents(0.3)), (SAMPLE_MODES, 1), (SAMPLE_ID, 0)];
    let saw_zone: Gens = vec![(ATTACK_VOL, timecents(0.005)), (RELEASE_VOL, timecents(0.2)), (SAMPLE_MODES, 1), (SAMPLE_ID, 1)];
    // Drums: every key at the sample's own pitch (no key tracking), as kits are made.
    let kick: Gens = vec![keys(36, 36), (SCALE_TUNING, 0), (SAMPLE_ID, 2)];
    let closed: Gens = vec![keys(42, 42), (SCALE_TUNING, 0), (EXCLUSIVE, 1), (SAMPLE_ID, 2)];
    let open: Gens = vec![keys(46, 46), (SCALE_TUNING, 0), (EXCLUSIVE, 1), (SAMPLE_ID, 2)];
    let inst_zones: Vec<&Gens> = vec![&sine_zone, &saw_zone, &kick, &closed, &open];
    let (ibag, igen) = bags(&inst_zones);
    let mut inst = Vec::new();
    for (name, bag) in [("sine", 0u16), ("saw", 1), ("kit", 2), ("EOI", 5)] {
        inst.extend_from_slice(&name20(name));
        inst.extend_from_slice(&bag.to_le_bytes());
    }
    // Presets: program 0 and 1 of bank 0, program 0 of bank 128.
    let p0: Gens = vec![(INSTRUMENT, 0)];
    let p1: Gens = vec![(INSTRUMENT, 1)];
    let p2: Gens = vec![(INSTRUMENT, 2)];
    let (pbag, pgen) = bags(&[&p0, &p1, &p2]);
    let mut phdr = Vec::new();
    for (name, program, bank, bag) in [("sine", 0u16, 0u16, 0u16), ("saw", 1, 0, 1), ("kit", 0, 128, 2), ("EOP", 0, 0, 3)] {
        phdr.extend_from_slice(&name20(name));
        for v in [program, bank, bag] {
            phdr.extend_from_slice(&v.to_le_bytes());
        }
        phdr.extend_from_slice(&[0; 12]);
    }
    let info = list(b"INFO", &[chunk(b"ifil", &[2, 0, 1, 0]), chunk(b"isng", b"EMU8000\0"), chunk(b"INAM", b"tiny\0\0")]);
    let sdta = list(b"sdta", &[chunk(b"smpl", &smpl)]);
    let pdta = list(
        b"pdta",
        &[
            chunk(b"phdr", &phdr),
            chunk(b"pbag", &pbag),
            chunk(b"pmod", &[0; 10]),
            chunk(b"pgen", &pgen),
            chunk(b"inst", &inst),
            chunk(b"ibag", &ibag),
            chunk(b"imod", &[0; 10]),
            chunk(b"igen", &igen),
            chunk(b"shdr", &shdr),
        ],
    );
    let mut body = b"sfbk".to_vec();
    for part in [info, sdta, pdta] {
        body.extend_from_slice(&part);
    }
    chunk(b"RIFF", &body)
}
