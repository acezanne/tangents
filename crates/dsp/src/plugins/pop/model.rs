//! tg-pop's bodies, from their physics (plain functions, no state):
//!
//! - **The stick**: a round beam clamped at its foot and free at its tip (Euler–Bernoulli). Its
//!   modes are the clamped-free beam's: `cosh βξ − cos βξ − σ (sinh βξ − sin βξ)` with
//!   `cos β cosh β = −1`; mode `n` rings at `β_n² / L² · sqrt(E I / ρ A)`, and `sqrt(I / A)` is a
//!   quarter of the diameter for a round section.
//! - **The plate**: a thin rectangular plate with free edges. A free plate has no closed-form
//!   modes; the usual engineering approximation is used: products of free-free beam shapes
//!   along its two sides (the two rigid ones, a constant and a tilt, among them), each with
//!   Rayleigh's frequency for that product (Warburton's coefficients for free edges). The three
//!   products of rigid shapes are the plate's motions as a whole: a bounce and two tilts.
//! - **The springs**: one at each corner. They are what holds the three rigid motions (a free
//!   plate has no stiffness against them), and they add a little stiffness and loss to every
//!   other mode by how far it moves the corners.
//!
//! Lengths in metres, masses in kilograms, frequencies in radians a second.

use std::f64::consts::PI;

/// Bending modes of the stick, each way it can bend.
pub const STICK_MODES: usize = 6;
/// Beam shapes along each side of the plate (two rigid, four bending), and their products.
pub const SIDE: usize = 6;
pub const PLATE_MODES: usize = SIDE * SIDE;

/// The plate's Poisson's ratio (about right for metals and glass).
pub const POISSON: f64 = 0.3;

/// `β_n` of the clamped-free beam: the roots of `cos β cosh β = −1`.
pub const CLAMPED: [f64; STICK_MODES] =
    [1.875_104_068_711_961, 4.694_091_132_974_175, 7.854_757_438_237_613, 10.995_540_734_875_467, 14.137_168_391_046_47, 17.278_759_532_088_237];
/// `β` of the free-free beam's bending modes: the roots of `cos β cosh β = 1`.
const FREE: [f64; SIDE - 2] = [4.730_040_744_862_704, 7.853_204_624_095_838, 10.995_607_838_001_671, 14.137_165_491_257_464];

/// The stick's mode `n` at `xi` (0 the foot … 1 the tip): its shape, of mean square 1 along the
/// stick (so ±2 at the tip).
pub fn stick_shape(n: usize, xi: f64) -> f64 {
    let b = CLAMPED[n.min(STICK_MODES - 1)];
    let s = (b.cosh() + b.cos()) / (b.sinh() + b.sin());
    let x = b * xi.clamp(0.0, 1.0);
    x.cosh() - x.cos() - s * (x.sinh() - x.sin())
}

/// The stick's mode `n` over its fundamental: `(β_n / β_1)²`.
pub fn stick_ratio(n: usize) -> f64 {
    let r = CLAMPED[n.min(STICK_MODES - 1)] / CLAMPED[0];
    r * r
}

/// How much mode `n` of a stick of mass 1 and length 1 turns with its foot: the integral of
/// `ξ φ_n(ξ)`, which is `2 / β_n²`. Their squares add up to a rigid stick's `1 / 3`.
pub fn stick_turn(n: usize) -> f64 {
    let b = CLAMPED[n.min(STICK_MODES - 1)];
    2.0 / (b * b)
}

/// How far mode `n` gives when the stick is pulled sideways at `xi` and held: the static shape
/// in modes, `φ_n(ξ) / β_n⁴` (stiffer modes give less).
pub fn stick_pull(n: usize, xi: f64) -> f64 {
    let b = CLAMPED[n.min(STICK_MODES - 1)];
    stick_shape(n, xi) / (b * b * b * b)
}

/// The fundamental (rad/s) of a round stick clamped at its foot: Young's modulus `e` (Pa),
/// density `rho` (kg/m³), length and diameter (m).
pub fn stick_omega(e: f64, rho: f64, length: f64, diameter: f64) -> f64 {
    let b = CLAMPED[0];
    b * b / (length * length) * (diameter / 4.0) * (e / rho).sqrt()
}

/// The stick's mass: a round rod.
pub fn stick_mass(rho: f64, length: f64, diameter: f64) -> f64 {
    rho * PI * diameter * diameter / 4.0 * length
}

/// A free-free beam's shape `i` at `xi` (0 … 1), of mean square 1: `(value, slope)`. 0: the
/// constant; 1: the tilt; from 2: bending.
pub fn side_shape(i: usize, xi: f64) -> (f64, f64) {
    let xi = xi.clamp(0.0, 1.0);
    match i {
        0 => (1.0, 0.0),
        1 => (3f64.sqrt() * (2.0 * xi - 1.0), 2.0 * 3f64.sqrt()),
        _ => {
            let b = FREE[(i - 2).min(SIDE - 3)];
            let s = (b.cosh() - b.cos()) / (b.sinh() - b.sin());
            let x = b * xi;
            (x.cosh() + x.cos() - s * (x.sinh() + x.sin()), b * (x.sinh() - x.sin() - s * (x.cosh() + x.cos())))
        }
    }
}

/// Warburton's coefficients for a free-free side with `i` nodal lines: `(G, H, J)`.
fn warburton(i: usize) -> (f64, f64, f64) {
    match i {
        0 => (0.0, 0.0, 0.0),
        1 => (0.0, 0.0, 12.0 / (PI * PI)),
        2 => (1.506, 1.248, 5.017),
        _ => {
            let g = i as f64 - 0.5;
            (g, g * g * (1.0 - 2.0 / (g * PI)), g * g * (1.0 + 6.0 / (g * PI)))
        }
    }
}

/// The plate as given: its sides `a` and `b` (m), thickness `h` (m), Young's modulus `e` (Pa),
/// density `rho` (kg/m³).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PlateSpec {
    pub a: f64,
    pub b: f64,
    pub h: f64,
    pub e: f64,
    pub rho: f64,
}

impl PlateSpec {
    pub fn mass(&self) -> f64 {
        self.rho * self.h * self.a * self.b
    }

    /// The free plate's mode `(i, j)` (shapes along `a` and `b`), rad/s; 0 for the three rigid
    /// motions.
    pub fn omega(&self, i: usize, j: usize) -> f64 {
        let d = self.e * self.h * self.h * self.h / (12.0 * (1.0 - POISSON * POISSON));
        let (gx, hx, jx) = warburton(i);
        let (gy, hy, jy) = warburton(j);
        let r = self.a / self.b;
        let l2 = gx.powi(4) + gy.powi(4) * r.powi(4) + 2.0 * r * r * (POISSON * hx * hy + (1.0 - POISSON) * jx * jy);
        PI * PI / (self.a * self.a) * (d / (self.rho * self.h)).sqrt() * l2.max(0.0).sqrt()
    }
}

/// The frequency (rad/s) the trapezoid rule has to be given so that a mode rings at `omega` at
/// the step `dt` (the rule's own warp, undone).
pub fn prewarp(omega: f64, dt: f64) -> f64 {
    2.0 / dt * (0.5 * omega * dt).min(1.55).tan()
}

/// A material: Young's modulus (GPa), density (kg/m³), loss factor.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Material {
    pub name: &'static str,
    pub stiffness: f32,
    pub density: f32,
    pub damping: f32,
}

/// The materials on offer (rounded handbook values; the loss factors include what a mounting
/// typically adds). A project may hold one by its number: new ones go at the end.
pub static MATERIALS: [Material; 13] = [
    Material { name: "rubber", stiffness: 0.05, density: 1100.0, damping: 0.15 },
    Material { name: "plastic", stiffness: 3.0, density: 1200.0, damping: 0.02 },
    Material { name: "wood", stiffness: 11.0, density: 600.0, damping: 0.01 },
    Material { name: "glass", stiffness: 70.0, density: 2500.0, damping: 0.0015 },
    Material { name: "steel", stiffness: 200.0, density: 7850.0, damping: 0.0008 },
    Material { name: "copper", stiffness: 120.0, density: 8960.0, damping: 0.002 },
    Material { name: "aluminum", stiffness: 69.0, density: 2700.0, damping: 0.0005 },
    Material { name: "gold", stiffness: 78.0, density: 19_300.0, damping: 0.003 },
    Material { name: "cork", stiffness: 0.02, density: 200.0, damping: 0.12 },
    // (What cymbals are made of: a fifth and a twelfth tin, two fifths zinc, an eighth nickel. How much they
    // lose is an estimate: the harder the alloy, the less.)
    Material { name: "bell bronze", stiffness: 100.0, density: 8600.0, damping: 0.0004 },
    Material { name: "light bronze", stiffness: 110.0, density: 8800.0, damping: 0.0007 },
    Material { name: "brass", stiffness: 103.0, density: 8440.0, damping: 0.0012 },
    Material { name: "nickel silver", stiffness: 125.0, density: 8700.0, damping: 0.0009 },
];
