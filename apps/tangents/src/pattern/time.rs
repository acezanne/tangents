//! Exact time for patterns: rational numbers of cycles, so a third of a bar stays a third and
//! nested speeds never drift.

use std::cmp::Ordering;
use std::ops::{Add, Div, Mul, Neg, Sub};

/// A rational number, kept reduced with a positive denominator.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Rat {
    n: i128,
    d: i128,
}

/// Past this a numerator or denominator is cut back (to the nearest fraction with a smaller
/// denominator): only absurd nesting gets there, and it must never overflow.
const LIMIT: i128 = 1 << 60;

fn gcd(a: i128, b: i128) -> i128 {
    let (mut a, mut b) = (a.abs(), b.abs());
    while b != 0 {
        (a, b) = (b, a % b);
    }
    a
}

impl Rat {
    pub const ZERO: Rat = Rat { n: 0, d: 1 };
    pub const ONE: Rat = Rat { n: 1, d: 1 };

    /// `n / d` (0 when `d` is 0).
    pub fn new(n: i128, d: i128) -> Rat {
        if d == 0 {
            return Rat::ZERO;
        }
        let g = gcd(n, d).max(1);
        let (n, d) = (n / g, d / g);
        let (n, d) = if d < 0 { (-n, -d) } else { (n, d) };
        if n.abs() > LIMIT || d > LIMIT {
            return Rat::from_f64(n as f64 / d as f64);
        }
        Rat { n, d }
    }

    pub fn int(n: i64) -> Rat {
        Rat { n: i128::from(n), d: 1 }
    }

    /// The nearest fraction with a denominator of at most a million (continued fractions).
    pub fn from_f64(x: f64) -> Rat {
        if !x.is_finite() {
            return Rat::ZERO;
        }
        let (mut h0, mut h1, mut k0, mut k1) = (0i128, 1i128, 1i128, 0i128);
        let mut v = x.abs();
        for _ in 0..40 {
            let a = v.floor();
            if a > 1e15 {
                break;
            }
            let a = a as i128;
            let (h2, k2) = (a * h1 + h0, a * k1 + k0);
            if k2 > 1_000_000 {
                break;
            }
            (h0, h1, k0, k1) = (h1, h2, k1, k2);
            let f = v - v.floor();
            if f < 1e-12 {
                break;
            }
            v = 1.0 / f;
        }
        let sign = if x < 0.0 { -1 } else { 1 };
        if k1 == 0 { Rat::ZERO } else { Rat::new(sign * h1, k1) }
    }

    pub fn to_f64(self) -> f64 {
        self.n as f64 / self.d as f64
    }

    /// The whole number at or below.
    pub fn floor(self) -> i64 {
        i64::try_from(self.n.div_euclid(self.d)).unwrap_or(if self.n < 0 { i64::MIN } else { i64::MAX })
    }

    /// The start of the cycle this falls in.
    pub fn sam(self) -> Rat {
        Rat::int(self.floor())
    }

    pub fn numer(self) -> i128 {
        self.n
    }

    pub fn denom(self) -> i128 {
        self.d
    }

    pub fn positive(self) -> bool {
        self.n > 0
    }

    pub fn min(self, o: Rat) -> Rat {
        if self <= o { self } else { o }
    }

    pub fn max(self, o: Rat) -> Rat {
        if self >= o { self } else { o }
    }

    /// The least common multiple of two positive rationals (the shortest time both repeat in):
    /// lcm of the numerators over gcd of the denominators.
    pub fn lcm(self, o: Rat) -> Rat {
        let (a, b) = (self.n.abs(), o.n.abs());
        if a == 0 || b == 0 {
            return self.max(o);
        }
        let l = a / gcd(a, b) * b;
        Rat::new(l, gcd(self.d, o.d).max(1))
    }
}

impl Ord for Rat {
    fn cmp(&self, o: &Rat) -> Ordering {
        (self.n * o.d).cmp(&(o.n * self.d))
    }
}

impl PartialOrd for Rat {
    fn partial_cmp(&self, o: &Rat) -> Option<Ordering> {
        Some(self.cmp(o))
    }
}

impl Add for Rat {
    type Output = Rat;
    fn add(self, o: Rat) -> Rat {
        Rat::new(self.n * o.d + o.n * self.d, self.d * o.d)
    }
}

impl Sub for Rat {
    type Output = Rat;
    fn sub(self, o: Rat) -> Rat {
        Rat::new(self.n * o.d - o.n * self.d, self.d * o.d)
    }
}

impl Mul for Rat {
    type Output = Rat;
    fn mul(self, o: Rat) -> Rat {
        Rat::new(self.n * o.n, self.d * o.d)
    }
}

impl Div for Rat {
    type Output = Rat;
    fn div(self, o: Rat) -> Rat {
        Rat::new(self.n * o.d, self.d * o.n)
    }
}

impl Neg for Rat {
    type Output = Rat;
    fn neg(self) -> Rat {
        Rat { n: -self.n, d: self.d }
    }
}

#[cfg(test)]
mod tests {
    use super::Rat;

    #[test]
    fn arithmetic_is_exact_and_reduced() {
        let third = Rat::new(1, 3);
        assert_eq!(third + third + third, Rat::ONE);
        assert_eq!(Rat::new(2, -4), Rat::new(-1, 2));
        assert_eq!((Rat::new(7, 2).floor(), Rat::new(-1, 2).floor()), (3, -1));
        assert_eq!(Rat::from_f64(0.125), Rat::new(1, 8));
        assert_eq!(Rat::from_f64(1.0 / 3.0), third);
        assert_eq!(Rat::new(3, 2).lcm(Rat::int(1)), Rat::int(3));
        assert_eq!(Rat::int(4).lcm(Rat::int(6)), Rat::int(12));
        assert!(Rat::new(1, 3) < Rat::new(1, 2));
    }
}
