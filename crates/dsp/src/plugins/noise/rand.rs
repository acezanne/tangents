//! The noise instrument's random numbers: a 64-bit xorshift with a multiplicative output
//! (deterministic for a seed, allocation free), written for this plugin alone.

#[derive(Debug, Clone, Copy)]
pub(crate) struct Rand(u64);

impl Rand {
    /// A stream for `seed`; every seed (0 too) gives its own.
    pub(crate) fn new(seed: u64) -> Rand {
        // Mixed once so near seeds start far apart.
        let mut z = seed.wrapping_add(0x9E37_79B9_7F4A_7C15);
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^= z >> 31;
        Rand(if z == 0 { 0x2545_F491_4F6C_DD1D } else { z })
    }

    #[inline]
    pub(crate) fn next_u64(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        self.0 = x;
        x.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }

    /// Uniform in [0, 1).
    #[inline]
    pub(crate) fn unit(&mut self) -> f32 {
        (self.next_u64() >> 40) as f32 * (1.0 / 16_777_216.0)
    }

    /// Uniform in [-1, 1).
    #[inline]
    pub(crate) fn bipolar(&mut self) -> f32 {
        self.unit() * 2.0 - 1.0
    }

    /// White noise of unit variance (uniform).
    #[inline]
    pub(crate) fn white(&mut self) -> f32 {
        self.bipolar() * 1.732_050_8
    }

    /// Exponentially distributed with mean 1.
    #[inline]
    pub(crate) fn exp1(&mut self) -> f64 {
        let u = (self.next_u64() >> 11) as f64 * (1.0 / 9_007_199_254_740_992.0);
        -(1.0 - u).ln()
    }
}
