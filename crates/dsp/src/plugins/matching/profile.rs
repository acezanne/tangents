//! tg-match's band grid, and what an analysis keeps of a sound.
//!
//! A sound's long-term average spectrum is kept as the power in [`BANDS`] bands a sixth of an
//! octave wide, side by side from about 15 Hz to about 23 kHz: fine enough for a correction that
//! follows a third of an octave, and few enough to be stored as plain parameters. The bands are
//! on absolute frequencies, so a profile does not depend on the sample rate it was taken at; a
//! band the rate does not reach has no data ([`NO_DATA`]).

/// Bands of a profile.
pub const BANDS: usize = 64;
/// Bands in an octave.
pub const PER_OCTAVE: f32 = 6.0;
/// The first band's centre, Hz (1 kHz, six octaves down).
pub const FIRST_HZ: f32 = 15.625;
/// A band the sound's sample rate does not reach, dB (the parameters' lowest value).
pub const NO_DATA: f32 = -150.0;
/// The quietest a measured band is kept as, dB.
pub const QUIET_DB: f32 = -140.0;
/// The loudest, dB.
pub const LOUD_DB: f32 = 30.0;
/// A loudness or a side balance that is not known, or does not exist (a mono sound's side).
pub const UNKNOWN: f32 = -100.0;

/// Band `i`'s centre, Hz.
pub fn band_hz(i: usize) -> f32 {
    pos_hz(i as f32)
}

/// A frequency as a place among the bands: band `i`'s centre is at `i`, its edges half a band
/// either side.
pub fn band_pos(hz: f32) -> f32 {
    PER_OCTAVE * (hz.max(1.0e-3) / FIRST_HZ).log2()
}

/// The frequency at a place among the bands, Hz.
pub fn pos_hz(pos: f32) -> f32 {
    FIRST_HZ * (pos / PER_OCTAVE).exp2()
}

/// What an analysis keeps of a sound.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Profile {
    /// Per band: its power (the mean square of the two channels, added), dB; [`NO_DATA`] where
    /// the sound's sample rate does not reach.
    pub bands: [f32; BANDS],
    /// Integrated loudness (BS.1770, as a stereo sound), LUFS; [`UNKNOWN`] when there is none.
    pub lufs: f32,
    /// The side's power over the mid's, dB; [`UNKNOWN`] for a mono sound.
    pub side_db: f32,
    /// Its length, seconds.
    pub secs: f32,
}

impl Profile {
    /// Nothing analysed.
    pub const NONE: Profile = Profile { bands: [NO_DATA; BANDS], lufs: UNKNOWN, side_db: UNKNOWN, secs: 0.0 };

    /// Whether any band has data (something was analysed).
    pub fn known(&self) -> bool {
        self.bands.iter().any(|b| has_data(*b))
    }

    /// Whether its loudness is known.
    pub fn has_level(&self) -> bool {
        known(self.lufs)
    }

    /// Whether it has a side (it is not mono).
    pub fn has_side(&self) -> bool {
        known(self.side_db)
    }
}

impl Default for Profile {
    fn default() -> Self {
        Profile::NONE
    }
}

/// Whether a band's stored value is a measurement.
pub fn has_data(db: f32) -> bool {
    db.is_finite() && db > NO_DATA + 0.5
}

/// Whether a stored loudness or side balance is one.
pub fn known(v: f32) -> bool {
    v.is_finite() && v > UNKNOWN + 0.5
}

/// The K weighting of BS.1770 at `hz`, as a gain of power: the shelf that lifts the highs by
/// 4 dB, then the high-pass at 38 Hz (the analogue curves the standard's two filters are made
/// from). What a band's power counts for in a loudness.
pub fn k_weight(hz: f32) -> f32 {
    let hz = f64::from(hz.max(0.0));
    // The shelf.
    let (f0, gain_db, q) = (1_681.974_450_955_533, 3.999_843_853_973_347, 0.707_175_236_955_419_6);
    let vh = 10f64.powf(gain_db / 20.0);
    let vb = vh.powf(0.499_666_774_154_541_6);
    let x = hz / f0;
    let shelf = ((1.0 - vh * x * x).powi(2) + (vb * x / q).powi(2)) / ((1.0 - x * x).powi(2) + (x / q).powi(2));
    // The high-pass.
    let (f0, q) = (38.135_470_876_024_44, 0.500_327_037_323_877_3);
    let x = hz / f0;
    let pass = x.powi(4) / ((1.0 - x * x).powi(2) + (x / q).powi(2));
    (shelf * pass) as f32
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_bands_are_sixths_of_an_octave_around_one_kilohertz() {
        assert!((band_hz(36) - 1000.0).abs() < 0.01);
        assert!((band_hz(42) / band_hz(36) - 2.0).abs() < 1e-4);
        for i in [0, 17, 63] {
            assert!((band_pos(band_hz(i)) - i as f32).abs() < 1e-3);
        }
        assert!(band_hz(0) < 20.0 && band_hz(BANDS - 1) > 20_000.0);
    }

    #[test]
    fn the_weighting_is_the_standards_curve() {
        // BS.1770: about +4 dB at the top, 0 dB near 1 kHz (0.7 dB above, which the -0.691 of a
        // loudness takes off), and falling under 100 Hz.
        let db = |hz: f32| 10.0 * k_weight(hz).log10();
        assert!((db(1000.0) - 0.69).abs() < 0.1, "{}", db(1000.0));
        assert!((db(10_000.0) - 4.0).abs() < 0.1, "{}", db(10_000.0));
        assert!(db(38.0) < -5.0 && db(20.0) < db(38.0));
        assert_eq!(k_weight(0.0), 0.0);
    }
}
