//! The passive bass / mid / treble stack (the classic three-knob network of 1950s–70s tube
//! amps), solved here from its parts by nodal analysis, not from a published formula.
//!
//! The network, driven from a low-impedance source `vin`:
//!
//! ```text
//!  vin ──C_T── n1 ──┐ treble pot R_T (wiper = out, at t of the way up from n3)
//!                   │
//!  vin ──R_S── n2   n3 ── bass pot R_B·l ── n4 ── mid pot R_M·m ── ground
//!              ├──C_B──── n3                │
//!              └──C_M───────────────────────┘
//! ```
//!
//! Four unknown node voltages, so a 4×4 nodal matrix whose entries are polynomials in `s` of
//! degree one (a conductance, or a capacitance times `s`). Cramer's rule gives each node's
//! voltage as a ratio of two determinants; the output is the treble wiper, `t·V1 + (1−t)·V3`
//! (unloaded). The result is a third-order transfer function `N(s)/D(s)` (three capacitors),
//! taken to the oversampled rate by the bilinear transform and run as a direct-form filter in
//! double precision.
//!
//! **Assumed parts** (the real schematic was not consulted; typical values for a stack of this
//! kind): slope resistor 100 kΩ, treble cap 250 pF, bass cap 47 nF, mid cap 22 nF, treble pot
//! 250 kΩ and bass pot 1 MΩ (audio taper), mid pot 25 kΩ (linear). The source impedance (the
//! driving plate's) and the next grid's load are left out: the stack is driven ideally and
//! unloaded.

/// The parts (ohms, farads).
pub const R_SLOPE: f64 = 100e3;
pub const R_TREBLE: f64 = 250e3;
pub const R_BASS: f64 = 1e6;
pub const R_MID: f64 = 25e3;
pub const C_TREBLE: f64 = 250e-12;
pub const C_BASS: f64 = 47e-9;
pub const C_MID: f64 = 22e-9;
/// The least a rheostat leg goes to (its end resistance, as a fraction of the pot).
const POT_END: f64 = 1e-3;

/// An audio-taper pot's resistance fraction at knob travel `k` (about 15 % at noon).
pub fn audio_taper(k: f64) -> f64 {
    let k = if k.is_finite() { k.clamp(0.0, 1.0) } else { 0.5 };
    k.powf(2.7)
}

/// The knobs (travel 0 … 1) and, for the condition's drift, a factor on each capacitor and on
/// the slope resistor (1: as built).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Knobs {
    pub bass: f64,
    pub mid: f64,
    pub treble: f64,
    pub drift: [f64; 4],
}

impl Default for Knobs {
    fn default() -> Self {
        Knobs { bass: 0.5, mid: 0.5, treble: 0.5, drift: [1.0; 4] }
    }
}

/// A polynomial in `s`, lowest power first.
type Poly = [f64; 5];
/// A matrix entry: `a + b·s`.
type Lin = (f64, f64);

fn mul(p: &Poly, q: Lin) -> Poly {
    let mut r = [0.0; 5];
    for i in 0..5 {
        r[i] += p[i] * q.0;
        if i + 1 < 5 {
            r[i + 1] += p[i] * q.1;
        }
    }
    r
}

fn add(p: &Poly, q: &Poly, sign: f64) -> Poly {
    let mut r = *p;
    for (a, b) in r.iter_mut().zip(q) {
        *a += sign * b;
    }
    r
}

/// The determinant of a 3×3 matrix of linear entries.
fn det3(m: [[Lin; 3]; 3]) -> Poly {
    let one: Poly = [1.0, 0.0, 0.0, 0.0, 0.0];
    let term = |a: Lin, b: Lin, c: Lin| mul(&mul(&mul(&one, a), b), c);
    let mut d = [0.0; 5];
    d = add(&d, &term(m[0][0], m[1][1], m[2][2]), 1.0);
    d = add(&d, &term(m[0][1], m[1][2], m[2][0]), 1.0);
    d = add(&d, &term(m[0][2], m[1][0], m[2][1]), 1.0);
    d = add(&d, &term(m[0][2], m[1][1], m[2][0]), -1.0);
    d = add(&d, &term(m[0][0], m[1][2], m[2][1]), -1.0);
    d = add(&d, &term(m[0][1], m[1][0], m[2][2]), -1.0);
    d
}

/// The determinant of a 4×4 matrix of linear entries (expanded along the first row).
fn det4(m: &[[Lin; 4]; 4]) -> Poly {
    let mut d = [0.0; 5];
    for j in 0..4 {
        let mut minor = [[(0.0, 0.0); 3]; 3];
        for (r, row) in minor.iter_mut().enumerate() {
            let mut c = 0;
            for (k, v) in m[r + 1].iter().enumerate() {
                if k != j {
                    row[c] = *v;
                    c += 1;
                }
            }
        }
        let sign = if j % 2 == 0 { 1.0 } else { -1.0 };
        d = add(&d, &mul(&det3(minor), m[0][j]), sign);
    }
    d
}

/// The stack's transfer function: numerator and denominator in `s` (rad/s), lowest power
/// first, degree three.
pub fn analog(k: &Knobs) -> ([f64; 4], [f64; 4]) {
    let clamp = |v: f64| if v.is_finite() { v.clamp(0.0, 1.0) } else { 0.5 };
    let drift = |i: usize| k.drift.get(i).copied().filter(|v| v.is_finite()).unwrap_or(1.0).clamp(0.5, 1.5);
    let t = audio_taper(clamp(k.treble));
    let l = audio_taper(clamp(k.bass)).max(POT_END);
    let m = clamp(k.mid).max(POT_END);
    // Conductances in units of 1/(100 kΩ) keep the numbers near one.
    let unit = 100e3;
    let g_t = unit / R_TREBLE;
    let g_s = unit / (R_SLOPE * drift(3));
    let g_b = unit / (R_BASS * l);
    let g_m = unit / (R_MID * m);
    let (c_t, c_b, c_m) = (C_TREBLE * drift(0) * unit, C_BASS * drift(1) * unit, C_MID * drift(2) * unit);
    let z = (0.0, 0.0);
    // Rows: Kirchhoff's current law at n1, n2, n3, n4; columns: V1, V2, V3, V4.
    let a: [[Lin; 4]; 4] = [
        [(g_t, c_t), z, (-g_t, 0.0), z],
        [z, (g_s, c_b + c_m), (0.0, -c_b), (0.0, -c_m)],
        [(-g_t, 0.0), (0.0, -c_b), (g_t + g_b, c_b), (-g_b, 0.0)],
        [z, (0.0, -c_m), (-g_b, 0.0), (g_b + g_m, c_m)],
    ];
    // What the source drives into each node (vin = 1).
    let rhs: [Lin; 4] = [(0.0, c_t), (g_s, 0.0), z, z];
    let with = |col: usize| {
        let mut b = a;
        for (row, v) in b.iter_mut().zip(rhs) {
            row[col] = v;
        }
        det4(&b)
    };
    let d = det4(&a);
    let (n1, n3) = (with(0), with(2));
    let mut num = [0.0; 4];
    let mut den = [0.0; 4];
    for i in 0..4 {
        num[i] = t * n1[i] + (1.0 - t) * n3[i];
        den[i] = d[i];
    }
    (num, den)
}

/// The magnitude (dB) of the analog stack at `hz`.
pub fn response_db(k: &Knobs, hz: f64) -> f64 {
    let (n, d) = analog(k);
    let w = 2.0 * std::f64::consts::PI * hz;
    let eval = |p: &[f64; 4]| {
        // s = jw: powers 1, j, -1, -j.
        let re = p[0] - p[2] * w * w;
        let im = p[1] * w - p[3] * w * w * w;
        (re * re + im * im).sqrt()
    };
    20.0 * (eval(&n) / eval(&d).max(1e-300)).max(1e-15).log10()
}

/// The stack at sample rate `fs`: a third-order filter, direct form (transposed), f64.
#[derive(Debug, Clone, Copy, Default)]
pub struct ToneStack {
    b: [f64; 4],
    a: [f64; 4],
    z: [f64; 3],
}

impl ToneStack {
    /// New coefficients for `k` at `fs` (the state is kept: small steps glide).
    pub fn set(&mut self, k: &Knobs, fs: f64) {
        let (n, d) = analog(k);
        let kk = 2.0 * fs;
        // (1 − z⁻¹)^i (1 + z⁻¹)^(3−i), i = 0 … 3.
        const P: [[f64; 4]; 4] = [[1.0, 3.0, 3.0, 1.0], [1.0, 1.0, -1.0, -1.0], [1.0, -1.0, -1.0, 1.0], [1.0, -3.0, 3.0, -1.0]];
        let mut b = [0.0; 4];
        let mut a = [0.0; 4];
        let mut kp = 1.0;
        for i in 0..4 {
            for j in 0..4 {
                b[j] += n[i] * kp * P[i][j];
                a[j] += d[i] * kp * P[i][j];
            }
            kp *= kk;
        }
        if !(a[0].is_finite() && a[0].abs() > 1e-300) {
            return;
        }
        let a0 = a[0];
        let nb = b.map(|v| v / a0);
        let na = a.map(|v| v / a0);
        if nb.iter().chain(na.iter()).all(|v| v.is_finite()) {
            self.b = nb;
            self.a = na;
        }
    }

    pub fn reset(&mut self) {
        self.z = [0.0; 3];
    }

    #[inline]
    pub fn run(&mut self, x: f32) -> f32 {
        let x = f64::from(x);
        let y = self.b[0] * x + self.z[0];
        self.z[0] = self.b[1] * x - self.a[1] * y + self.z[1];
        self.z[1] = self.b[2] * x - self.a[2] * y + self.z[2];
        self.z[2] = self.b[3] * x - self.a[3] * y;
        if !y.is_finite() {
            self.reset();
            return 0.0;
        }
        for z in &mut self.z {
            if z.abs() < 1e-30 {
                *z = 0.0;
            }
        }
        y as f32
    }
}
