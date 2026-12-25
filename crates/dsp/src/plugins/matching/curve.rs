//! tg-match's correction: from two profiles and the settings to what the device applies.
//!
//! Plain arithmetic over the bands (no allocation), shared by the device, which follows its
//! parameters with it, and the panel, which draws the same curve.
//!
//! 1. **The difference**: the reference's band over the mix's, dB, each first taken relative to
//!    its own K-weighted level over the bands both have, so the difference is about the balance
//!    between the bands and not about which sound is louder. One band counts for at most
//!    [`PRE_DB`], so a band one of them has nothing in cannot bend its neighbours.
//! 2. **Smoothed** over the corrected range: at each band a straight line is fitted to the
//!    differences around it, weighted by a bell as wide as `smoothing` says
//!    ([`smoothing_octaves`]), and its value there is taken. A wide bell gives the one line that
//!    fits the whole range (a tilt), a narrow one follows a third of an octave; a line, not a
//!    mean, so the ends of the range are not pulled towards the middle.
//! 3. **Limited** to `limit` dB either way.
//! 4. **Bounded**: whole between `low` and `high` (and never past the bands both profiles have),
//!    fading to nothing over [`FADE_OCT`] beyond ([`Plan::weight`]).
//!
//! **Level** ([`Plan::level_db`], with `level` on): the gain after the correction that brings
//! the mix's loudness to the reference's, at most [`MAX_LEVEL_DB`] either way: the loudness the
//! correction and the side's gain add is worked out from the mix's own bands under the K
//! weighting and taken off. Off, there is no such gain. **Width** ([`Plan::side_db`]): the reference's side balance over the mix's, at
//! most [`MAX_SIDE_DB`] either way, as much of it as `width` says; nothing for a mono mix or a
//! mono reference.

use super::profile::{BANDS, PER_OCTAVE, Profile, band_hz, band_pos, has_data, k_weight};

/// The most one band's difference counts for before smoothing, dB.
pub const PRE_DB: f32 = 24.0;
/// The correction fades out over this much beyond the corrected range, octaves.
pub const FADE_OCT: f32 = 1.0;
/// The most the level is moved, dB.
pub const MAX_LEVEL_DB: f32 = 24.0;
/// The most the side is moved, dB.
pub const MAX_SIDE_DB: f32 = 6.0;
/// The bell's width (full, at half its height) at `smoothing` 0 and 1, octaves.
pub const FINEST_OCT: f32 = 1.0 / 3.0;
pub const BROADEST_OCT: f32 = 8.0;

/// The bell's width for `smoothing` (0 … 1), octaves.
pub fn smoothing_octaves(smoothing: f32) -> f32 {
    let s = if smoothing.is_finite() { smoothing.clamp(0.0, 1.0) } else { 0.0 };
    FINEST_OCT * (BROADEST_OCT / FINEST_OCT).powf(s)
}

/// The device's settings (its parameters of the same names).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Settings {
    /// How much of everything is applied, 0 … 1.
    pub amount: f32,
    pub smoothing: f32,
    pub limit_db: f32,
    pub level: bool,
    pub width: f32,
    pub low_hz: f32,
    pub high_hz: f32,
}

/// What the device applies at full amount.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Plan {
    /// Per band: the correction, dB, smoothed and limited (past the corrected range the value at
    /// its end; [`Plan::weight`] fades it).
    pub shape: [f32; BANDS],
    /// The corrected range, as places among the bands (`from` over `to`: there is none).
    pub from: f32,
    pub to: f32,
    /// The gain after the correction, dB.
    pub level_db: f32,
    /// The side's gain, dB.
    pub side_db: f32,
}

impl Plan {
    /// Nothing to do.
    pub const NONE: Plan = Plan { shape: [0.0; BANDS], from: 1.0, to: 0.0, level_db: 0.0, side_db: 0.0 };

    /// The plan for `mix` towards `reference` under `set` (its amount aside: see [`applied_db`]).
    pub fn of(reference: &Profile, mix: &Profile, set: &Settings) -> Plan {
        let mut plan = Plan::NONE;
        let limit = if set.limit_db.is_finite() { set.limit_db.clamp(0.0, PRE_DB) } else { 0.0 };
        if let Some((diff, first, last)) = difference(reference, mix) {
            let ordered = |a: f32, b: f32| if a <= b { (a, b) } else { (b, a) };
            let (low, high) = ordered(band_pos(set.low_hz), band_pos(set.high_hz));
            plan.from = low.max(first as f32);
            plan.to = high.min(last as f32);
            if plan.from <= plan.to && limit > 0.0 {
                plan.shape = smoothed(&diff, plan.from, plan.to, smoothing_octaves(set.smoothing));
                plan.shape.iter_mut().for_each(|v| *v = v.clamp(-limit, limit));
            }
        }
        plan.side_db = side_gain(reference, mix) * if set.width.is_finite() { set.width.clamp(0.0, 1.0) } else { 0.0 };
        if set.level && reference.has_level() && mix.has_level() {
            plan.level_db = (reference.lufs - mix.lufs - plan.added_db(mix)).clamp(-MAX_LEVEL_DB, MAX_LEVEL_DB);
        }
        plan
    }

    /// How much of the correction a place among the bands gets: all of it in the corrected
    /// range, none an octave beyond.
    pub fn weight(&self, pos: f32) -> f32 {
        if self.from > self.to {
            return 0.0;
        }
        let beyond = (self.from - pos).max(pos - self.to) / (PER_OCTAVE * FADE_OCT);
        if beyond <= 0.0 {
            1.0
        } else if beyond >= 1.0 || beyond.is_nan() {
            0.0
        } else {
            0.5 + 0.5 * (std::f32::consts::PI * beyond).cos()
        }
    }

    /// The correction at full amount at a place among the bands, dB.
    pub fn full_db(&self, pos: f32) -> f32 {
        let w = self.weight(pos);
        if w <= 0.0 {
            return 0.0;
        }
        let p = pos.clamp(0.0, (BANDS - 1) as f32);
        let i = (p as usize).min(BANDS - 2);
        let t = p - i as f32;
        let (a, b) = (self.shape.get(i).copied().unwrap_or(0.0), self.shape.get(i + 1).copied().unwrap_or(0.0));
        (a + (b - a) * t) * w
    }

    /// Whether any frequency is corrected.
    pub fn shapes(&self) -> bool {
        self.from <= self.to && self.shape.iter().any(|v| *v != 0.0)
    }

    /// Whether there is nothing to do at any amount.
    pub fn idle(&self) -> bool {
        !self.shapes() && self.level_db == 0.0 && self.side_db == 0.0
    }

    /// The loudness the correction and the side's gain add to `mix` at full amount, dB: its
    /// bands under the K weighting after the correction over before, and its side's share of
    /// its power after the side's gain over before.
    fn added_db(&self, mix: &Profile) -> f32 {
        let (mut before, mut after) = (0.0f64, 0.0f64);
        for (i, db) in mix.bands.iter().enumerate().filter(|(_, db)| has_data(**db)) {
            let power = 10f64.powf(f64::from(*db) / 10.0) * f64::from(k_weight(band_hz(i)));
            before += power;
            after += power * 10f64.powf(f64::from(self.full_db(i as f32)) / 10.0);
        }
        let bands = if before > 0.0 && after > 0.0 { 10.0 * (after / before).log10() } else { 0.0 };
        let side = if mix.has_side() && self.side_db != 0.0 {
            let share = 10f64.powf(f64::from(mix.side_db) / 10.0);
            10.0 * ((1.0 + share * 10f64.powf(f64::from(self.side_db) / 10.0)) / (1.0 + share)).log10()
        } else {
            0.0
        };
        (bands + side) as f32
    }
}

/// What a correction of `full_db` at full amount is at `amount` (0 … 1), dB: the device blends
/// the corrected sound with the sound as it was, so the gains blend, not the decibels.
pub fn applied_db(full_db: f32, amount: f32) -> f32 {
    let a = if amount.is_finite() { amount.clamp(0.0, 1.0) } else { 0.0 };
    let gain = 1.0 + a * (crate::db_to_gain(full_db) - 1.0);
    crate::gain_to_db(gain)
}

/// The side's gain that brings `mix`'s side balance to `reference`'s, dB (limited); nothing when
/// either has no side.
pub fn side_gain(reference: &Profile, mix: &Profile) -> f32 {
    if reference.has_side() && mix.has_side() { (reference.side_db - mix.side_db).clamp(-MAX_SIDE_DB, MAX_SIDE_DB) } else { 0.0 }
}

/// Per band the reference over the mix, dB, each relative to its own level (see the module
/// notes; 0 where either has no data), and the first and last band both have. None: no band.
pub fn difference(reference: &Profile, mix: &Profile) -> Option<([f32; BANDS], usize, usize)> {
    let both = |i: usize| has_data(reference.bands.get(i).copied().unwrap_or(f32::NAN)) && has_data(mix.bands.get(i).copied().unwrap_or(f32::NAN));
    let first = (0..BANDS).find(|i| both(*i))?;
    let last = (0..BANDS).rfind(|i| both(*i))?;
    let level = |p: &Profile| {
        let sum: f64 = p
            .bands
            .iter()
            .enumerate()
            .filter(|(i, _)| both(*i))
            .map(|(i, db)| 10f64.powf(f64::from(*db) / 10.0) * f64::from(k_weight(band_hz(i))))
            .sum();
        if sum > 0.0 { (10.0 * sum.log10()) as f32 } else { 0.0 }
    };
    let offset = level(reference) - level(mix);
    let mut diff = [0.0f32; BANDS];
    for (i, (d, (r, m))) in diff.iter_mut().zip(reference.bands.iter().zip(&mix.bands)).enumerate() {
        if both(i) {
            *d = (r - m - offset).clamp(-PRE_DB, PRE_DB);
        }
    }
    Some((diff, first, last))
}

/// `diff` smoothed between the places `from` and `to` (see the module notes), the value at
/// either end kept beyond it.
fn smoothed(diff: &[f32; BANDS], from: f32, to: f32, octaves: f32) -> [f32; BANDS] {
    let lo = (from.floor().max(0.0) as usize).min(BANDS - 1);
    let hi = (to.ceil().max(0.0) as usize).clamp(lo, BANDS - 1);
    // The bell by distance in bands (its width is its full width at half height).
    let sigma = (octaves * PER_OCTAVE / 2.355).max(1.0e-3);
    let bell: [f32; BANDS] = std::array::from_fn(|d| (-0.5 * (d as f32 / sigma).powi(2)).exp());
    let mut out = [0.0f32; BANDS];
    for (i, o) in out.iter_mut().enumerate().take(hi + 1).skip(lo) {
        // The weighted least-squares line through the differences, read at band i.
        let (mut s0, mut s1, mut s2, mut t0, mut t1) = (0.0f64, 0.0f64, 0.0f64, 0.0f64, 0.0f64);
        for (j, y) in diff.iter().enumerate().take(hi + 1).skip(lo) {
            let w = f64::from(bell.get(i.abs_diff(j)).copied().unwrap_or(0.0));
            let d = j as f64 - i as f64;
            s0 += w;
            s1 += w * d;
            s2 += w * d * d;
            t0 += w * f64::from(*y);
            t1 += w * d * f64::from(*y);
        }
        let det = s0 * s2 - s1 * s1;
        *o = if det > 1.0e-9 * s0 * s0 { ((s2 * t0 - s1 * t1) / det) as f32 } else { (t0 / s0.max(1.0e-30)) as f32 };
    }
    let (first, last) = (out.get(lo).copied().unwrap_or(0.0), out.get(hi).copied().unwrap_or(0.0));
    out.iter_mut().take(lo).for_each(|v| *v = first);
    out.iter_mut().skip(hi + 1).for_each(|v| *v = last);
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::plugins::matching::profile::{NO_DATA, UNKNOWN};

    fn flat(db: f32) -> Profile {
        Profile { bands: [db; BANDS], lufs: db + 10.0, side_db: -12.0, secs: 10.0 }
    }

    fn set(smoothing: f32, limit_db: f32) -> Settings {
        Settings { amount: 1.0, smoothing, limit_db, level: true, width: 1.0, low_hz: 30.0, high_hz: 16_000.0 }
    }

    #[test]
    fn a_louder_reference_of_the_same_balance_moves_the_level_only() {
        let plan = Plan::of(&flat(-20.0), &flat(-32.0), &set(0.3, 6.0));
        assert!(!plan.shapes(), "{:?}", plan.shape);
        assert!((plan.level_db - 12.0).abs() < 1e-3, "{}", plan.level_db);
        assert_eq!(plan.side_db, 0.0);
    }

    #[test]
    fn a_tilt_is_followed_inside_the_range_and_fades_beyond_it() {
        let mut mix = flat(-30.0);
        // A tenth of a decibel a band less towards the top: the reference is brighter.
        mix.bands.iter_mut().enumerate().for_each(|(i, b)| *b -= 0.1 * i as f32);
        for smoothing in [0.0, 0.5, 1.0] {
            let plan = Plan::of(&flat(-30.0), &mix, &set(smoothing, 12.0));
            let slope = plan.shape[40] - plan.shape[30];
            assert!((slope - 1.0).abs() < 0.02, "{smoothing}: {slope}");
            assert!(plan.shape[50] > 0.0 && plan.shape[12] < 0.0);
            // Whole in the range, less beyond, nothing an octave out.
            let inside = band_pos(1000.0);
            assert_eq!(plan.weight(inside), 1.0);
            let (edge, out) = (band_pos(16_000.0), band_pos(16_000.0) + 3.0);
            assert!(plan.full_db(out).abs() < plan.full_db(edge).abs());
            assert_eq!(plan.full_db(band_pos(30.0) - 6.5), 0.0);
        }
    }

    #[test]
    fn the_limit_holds_where_one_has_nothing() {
        let (mut reference, mut mix) = (flat(-30.0), flat(-30.0));
        // The mix has nothing above band 40, the reference nothing under band 10.
        mix.bands.iter_mut().skip(40).for_each(|b| *b = -140.0);
        reference.bands.iter_mut().take(10).for_each(|b| *b = -140.0);
        for limit in [1.0, 6.0, 12.0] {
            for smoothing in [0.0, 0.4, 1.0] {
                let plan = Plan::of(&reference, &mix, &set(smoothing, limit));
                assert!(plan.shape.iter().all(|v| v.abs() <= limit), "{limit} {smoothing}");
                assert!(plan.shape[50] > 0.0 && plan.shape[9] < 0.0);
                assert!((0..640).all(|k| plan.full_db(k as f32 / 10.0).abs() <= limit));
            }
        }
        // No limit, no correction.
        assert!(!Plan::of(&reference, &mix, &set(0.3, 0.0)).shapes());
    }

    #[test]
    fn without_both_profiles_there_is_nothing_to_do() {
        assert!(Plan::of(&Profile::NONE, &flat(-30.0), &set(0.3, 6.0)).idle());
        assert!(Plan::of(&flat(-30.0), &Profile::NONE, &set(0.3, 6.0)).idle());
        // Bands the reference's rate does not reach are left alone, and near them the
        // correction fades.
        let (mut reference, mut mix) = (flat(-30.0), flat(-30.0));
        reference.bands.iter_mut().skip(48).for_each(|b| *b = NO_DATA);
        mix.bands.iter_mut().skip(30).for_each(|b| *b -= 5.0);
        let plan = Plan::of(&reference, &mix, &set(0.0, 6.0));
        assert!(plan.shapes() && plan.to <= 47.0);
        assert_eq!(plan.full_db(47.0 + 6.0), 0.0);
        assert!(plan.full_db(45.0) > 1.0);
    }

    #[test]
    fn a_mono_sound_has_no_width_to_match() {
        let (mut reference, mut mix) = (flat(-30.0), flat(-30.0));
        reference.side_db = -6.0;
        assert_eq!(side_gain(&reference, &mix), MAX_SIDE_DB);
        mix.side_db = UNKNOWN;
        assert_eq!(side_gain(&reference, &mix), 0.0);
        mix.side_db = -12.0;
        reference.side_db = UNKNOWN;
        assert_eq!(side_gain(&reference, &mix), 0.0);
    }

    #[test]
    fn the_amount_blends_gains() {
        assert_eq!(applied_db(6.0, 0.0), 0.0);
        assert!((applied_db(6.0, 1.0) - 6.0).abs() < 1e-4);
        let half = applied_db(6.0, 0.5);
        assert!(half > 3.0 && half < 4.0, "{half}");
        assert!(applied_db(-6.0, 0.5) < 0.0 && applied_db(-6.0, 0.5) > -6.0);
    }
}
