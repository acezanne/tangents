//! A curve's derivatives, as curves: what a derivative on a shape is when it is based on math
//! (see `model::physics::Tangent::math`; the matrix's own "tangent" toggle is
//! `matrix::tangent`).
//!
//! The curve comes as even points in its box (0 … 1). Its slope at a point is the least squares
//! line through the points within a 24th of its span either way, so the short straight pieces a
//! drawn curve is cut into do not show as steps in its second and third derivatives. Each
//! derivative is then **normalised**: its largest value, up or down, away from the curve's jumps
//! is the full reach, zero is the middle (0.5), above it rising, below it falling. So every one
//! fills the shape's own box, whatever the shape's length and height; one that is zero throughout
//! (a straight line's second) is the middle line.

/// The highest derivative offered.
pub const MOST: u8 = 3;

/// A step between neighbouring points this large is a jump (an upright in the drawing).
const JUMP: f32 = 0.25;
/// What is left of a curve's slope by rounding, and no slope at all: this small a share of the
/// box a point.
const NOTHING: f64 = 1e-6;

/// The least squares slope at each of `y`'s points over `w` points either way (per point).
fn slopes(y: &[f64], w: usize) -> Vec<f64> {
    // Running sums, so a long shape costs no more a point than a short one.
    let mut sums = Vec::with_capacity(y.len() + 1);
    let (mut s, mut t) = (0.0, 0.0);
    sums.push((s, t));
    for (k, v) in y.iter().enumerate() {
        s += v;
        t += k as f64 * v;
        sums.push((s, t));
    }
    (0..y.len())
        .map(|k| {
            let (a, b) = (k.saturating_sub(w), (k + w).min(y.len() - 1));
            let n = (b - a + 1) as f64;
            if n < 2.0 {
                return 0.0;
            }
            let mid = (a + b) as f64 / 2.0;
            let (sy, sky) = (sums[b + 1].0 - sums[a].0, sums[b + 1].1 - sums[a].1);
            (sky - mid * sy) / (n * (n * n - 1.0) / 12.0)
        })
        .collect()
}

/// The `order`th derivative of `src` (0: itself), normalised as the module notes say.
pub fn derivative(src: &[f32], order: u8) -> Vec<f32> {
    let order = order.min(MOST);
    if order == 0 || src.len() < 3 {
        return if order == 0 { src.to_vec() } else { vec![0.5; src.len()] };
    }
    let w = (src.len() / 24).max(1);
    let mut y: Vec<f64> = src.iter().map(|v| f64::from(*v)).collect();
    for _ in 0..order {
        y = slopes(&y, w);
        // Kept near 1, so what counts as nothing is the same for every order.
        y.iter_mut().for_each(|v| *v *= w as f64);
    }
    // Where a jump reaches: not what the reach is measured by (unless it is all there is).
    let reach = w * usize::from(order) + 1;
    let mut near = vec![false; src.len()];
    for k in (1..src.len()).filter(|k| (src[*k] - src[k - 1]).abs() > JUMP) {
        near[k.saturating_sub(reach)..(k + reach).min(src.len())].fill(true);
    }
    let top = |jumps: bool| y.iter().zip(&near).filter(|(_, n)| jumps || !**n).map(|(v, _)| v.abs()).fold(0.0, f64::max);
    let top = Some(top(false)).filter(|t| *t > NOTHING).unwrap_or_else(|| top(true));
    if top <= NOTHING {
        return vec![0.5; src.len()];
    }
    y.iter().map(|v| (0.5 + 0.5 * (v / top).clamp(-1.0, 1.0)) as f32).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn of(n: usize, f: impl Fn(f64) -> f64) -> Vec<f32> {
        (0..n).map(|k| f(k as f64 / (n - 1) as f64) as f32).collect()
    }

    /// The largest distance of two curves away from their ends (where the window is one-sided).
    fn apart(a: &[f32], b: &[f32]) -> f32 {
        let m = a.len() / 6;
        a[m..a.len() - m].iter().zip(&b[m..]).map(|(x, y)| (x - y).abs()).fold(0.0, f32::max)
    }

    #[test]
    fn a_sines_derivatives_are_the_sine_turned_on_a_quarter_each_time() {
        use std::f64::consts::TAU;
        let sine = |turn: f64| of(385, move |u| 0.5 + 0.5 * (TAU * 2.0 * u + turn * TAU / 4.0).sin());
        let src = sine(0.0);
        assert_eq!(derivative(&src, 0), src, "congruent");
        for order in 1..=MOST {
            let d = derivative(&src, order);
            assert!(apart(&d, &sine(f64::from(order))) < 0.06, "{order}: {}", apart(&d, &sine(f64::from(order))));
            assert!(d.iter().all(|v| (0.0..=1.0).contains(v)));
        }
    }

    #[test]
    fn lines_corners_and_jumps() {
        // A line up: full reach up throughout, then nothing.
        let up = of(97, |u| u);
        assert!(derivative(&up, 1).iter().all(|v| (v - 1.0).abs() < 1e-3));
        assert!(derivative(&up, 2).iter().all(|v| *v == 0.5) && derivative(&up, 3).iter().all(|v| *v == 0.5));
        assert!(derivative(&of(97, |_| 0.3), 1).iter().all(|v| *v == 0.5), "flat");
        // Up and down: above the middle, then below; the turn itself bends down.
        let tent = of(193, |u| 1.0 - (2.0 * u - 1.0).abs());
        let (one, two) = (derivative(&tent, 1), derivative(&tent, 2));
        assert!(one[40] > 0.99 && one[150] < 0.01 && two[96] < 0.05 && (two[30] - 0.5).abs() < 0.01);
        // A jump does not flatten the rest: the slopes beside it keep their reach.
        let saw = of(193, |u| (2.0 * u).fract() * 0.9);
        assert!(derivative(&saw, 1)[40] > 0.95, "{}", derivative(&saw, 1)[40]);
        assert_eq!(derivative(&[0.2], 1), [0.5]);
    }
}
