//! tg-match: reference matching for the mastering chain.
//!
//! The mix is shaped so its tonal balance, loudness and stereo width come close to a reference
//! track's. The method is the published one: match the long-term average spectrum with a
//! smoothed correction filter, match the level, match the balance of side to mid, and leave the
//! peaks to the limiter that follows (tg-brick). Everything here is written from that
//! description and from first principles.
//!
//! **Analysis** ([`analysis`]) is not the device's work: whoever hosts it analyses the reference
//! and the mix (each to a [`Profile`]: 64 bands a sixth of an octave wide, a loudness, a side
//! balance) off the audio thread and stores both profiles in the device's own parameters
//! ([`stored`]; the `ref_…` and `mix_…` ones). They are plain parameters, so an analysis is
//! saved, undone and copied with the insert like any setting, and reaches the device the way
//! every setting does; the reference's audio is needed only while it is analysed. With either
//! profile missing the device has nothing to do.
//!
//! **The correction** ([`curve`]) is worked out from the two profiles and the settings inside
//! the device, so every setting can be moved (and automated) without a new analysis:
//! `smoothing` (how closely the correction follows the difference: 0 a third of an octave, 1 a
//! tilt), `limit` (the most any band is boosted or cut, dB), `low` and `high` (the corrected
//! range, Hz; the correction fades out over an octave beyond), `level` (the loudness brought to
//! the reference's, or left alone), `width` (how much of the side balance is matched)
//! and `amount` (how much of all of it is applied).
//!
//! **Signal path**:
//!
//! 1. a linear-phase FIR of the correction ([`fir`]), run as a partitioned convolution;
//! 2. `amount`: the corrected sound blended with the sound as it was, delayed alike (the two are
//!    in phase at every frequency, so a blend is a smaller correction and nothing else);
//! 3. the side (half the difference of the first two channels) at its gain;
//! 4. the level's gain.
//!
//! **Latency** is fixed for a sample rate ([`fir::Sizes::latency`]: half the kernel and one
//! block, 4352 samples at 44.1 and 48 kHz) whatever the settings, so nothing ever jumps in time.
//! With no analysis, or `amount` at 0, the output is the input, bit for bit, that much later.
//!
//! **A change of the correction** (an analysis arriving, a setting moved) is designed over three
//! blocks and crossfaded in over [`FADE_BLOCKS`] more (about 20 ms): two kernels run on the same
//! history meanwhile. All of it is counted in samples of the sound, never in calls, so the same
//! sound gives the same output in blocks of any size (an export is what was heard). When the
//! device starts, the correction is in place from the first sample.
//!
//! `process` allocates nothing and takes no lock; a design costs one transform of the kernel's
//! length and one of each partition, spread over three blocks.

pub mod analysis;
pub mod curve;
pub mod fir;
pub mod profile;

use crate::params::{Params, lin, log, toggle};
use crate::util::{DelayLine, frames_in, sane_channels, sane_sr};
use crate::{Category, ParamInfo, Plugin, PluginInfo, Unit, db_to_gain};
use curve::{Plan, Settings};
use fir::{Convolver, Designer, Sizes};
use profile::{BANDS, LOUD_DB, NO_DATA, Profile, UNKNOWN};
use rustfft::num_complex::Complex;

/// How long the amount and the gains take to a new value, in seconds.
const GLIDE_S: f32 = 0.03;

/// Blocks a new correction is crossfaded in over.
pub const FADE_BLOCKS: usize = 4;

const AMOUNT: usize = 0;
const SMOOTHING: usize = 1;
const LIMIT: usize = 2;
const LEVEL: usize = 3;
const WIDTH: usize = 4;
const LOW: usize = 5;
const HIGH: usize = 6;
const REF_LUFS: usize = 7;
const MIX_LUFS: usize = 8;
const REF_SIDE: usize = 9;
const MIX_SIDE: usize = 10;
const REF_SECS: usize = 11;
const MIX_SECS: usize = 12;
const REF_BANDS: usize = 13;
const MIX_BANDS: usize = REF_BANDS + BANDS;
const COUNT: usize = MIX_BANDS + BANDS;

/// The settings: the parameters a panel shows and a lane moves. The rest hold an analysis.
pub const SETTINGS: [&str; 7] = ["amount", "smoothing", "limit", "level", "width", "low", "high"];

/// The band parameters' ids and names: a prefix and the band's number.
macro_rules! bands {
    ($prefix:literal) => {
        bands!($prefix;
            "00" "01" "02" "03" "04" "05" "06" "07" "08" "09" "10" "11" "12" "13" "14" "15"
            "16" "17" "18" "19" "20" "21" "22" "23" "24" "25" "26" "27" "28" "29" "30" "31"
            "32" "33" "34" "35" "36" "37" "38" "39" "40" "41" "42" "43" "44" "45" "46" "47"
            "48" "49" "50" "51" "52" "53" "54" "55" "56" "57" "58" "59" "60" "61" "62" "63")
    };
    ($prefix:literal; $($n:literal)*) => {
        [$(concat!($prefix, $n)),*]
    };
}

/// The reference's bands' parameters, by band.
pub const REF_IDS: [&str; BANDS] = bands!("ref_");
/// The mix's.
pub const MIX_IDS: [&str; BANDS] = bands!("mix_");
const REF_NAMES: [&str; BANDS] = bands!("Reference band ");
const MIX_NAMES: [&str; BANDS] = bands!("Mix band ");

const fn params() -> [ParamInfo; COUNT] {
    const BLANK: ParamInfo = lin("", "", 0.0, 0.0, 0.0, Unit::None);
    let mut t = [BLANK; COUNT];
    t[AMOUNT] = lin("amount", "Amount", 0.0, 1.0, 1.0, Unit::None);
    t[SMOOTHING] = lin("smoothing", "Smoothing", 0.0, 1.0, 0.35, Unit::None);
    t[LIMIT] = lin("limit", "Limit", 0.0, 12.0, 6.0, Unit::Db);
    t[LEVEL] = toggle("level", "Level", true);
    t[WIDTH] = lin("width", "Width", 0.0, 1.0, 1.0, Unit::None);
    t[LOW] = log("low", "Low", 20.0, 500.0, 30.0, Unit::Hz);
    t[HIGH] = log("high", "High", 2000.0, 20_000.0, 16_000.0, Unit::Hz);
    t[REF_LUFS] = lin("ref_lufs", "Reference loudness", UNKNOWN, 20.0, UNKNOWN, Unit::Db);
    t[MIX_LUFS] = lin("mix_lufs", "Mix loudness", UNKNOWN, 20.0, UNKNOWN, Unit::Db);
    t[REF_SIDE] = lin("ref_side", "Reference side", UNKNOWN, 20.0, UNKNOWN, Unit::Db);
    t[MIX_SIDE] = lin("mix_side", "Mix side", UNKNOWN, 20.0, UNKNOWN, Unit::Db);
    t[REF_SECS] = lin("ref_secs", "Reference length", 0.0, 86_400.0, 0.0, Unit::Seconds);
    t[MIX_SECS] = lin("mix_secs", "Mix length", 0.0, 86_400.0, 0.0, Unit::Seconds);
    let mut i = 0;
    while i < BANDS {
        t[REF_BANDS + i] = lin(REF_IDS[i], REF_NAMES[i], NO_DATA, LOUD_DB, NO_DATA, Unit::Db);
        t[MIX_BANDS + i] = lin(MIX_IDS[i], MIX_NAMES[i], NO_DATA, LOUD_DB, NO_DATA, Unit::Db);
        i += 1;
    }
    t
}

/// The settings, then the two profiles (see the module notes).
static MATCH_PARAMS: [ParamInfo; COUNT] = params();

pub static MATCH_INFO: PluginInfo = PluginInfo {
    id: "tg-match",
    name: "tg-match",
    short_name: "tg-match",
    category: Category::Eq,
    params: &MATCH_PARAMS,
    is_instrument: false,
    audiosuite: false,
};

/// Which of the two profiles.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side {
    Reference,
    Mix,
}

/// Whether parameter `id` holds a part of an analysis (not a setting: nothing to show a control
/// for, or to automate).
pub fn is_data(id: &str) -> bool {
    MATCH_INFO.param(id).is_some() && !SETTINGS.contains(&id)
}

/// `profile` as the parameters that hold it (`which` of the two).
pub fn stored(which: Side, profile: &Profile) -> Vec<(&'static str, f32)> {
    let (ids, lufs, side, secs) = match which {
        Side::Reference => (&REF_IDS, "ref_lufs", "ref_side", "ref_secs"),
        Side::Mix => (&MIX_IDS, "mix_lufs", "mix_side", "mix_secs"),
    };
    let mut out: Vec<(&'static str, f32)> = ids.iter().copied().zip(profile.bands).collect();
    out.extend([(lufs, profile.lufs), (side, profile.side_db), (secs, profile.secs)]);
    out
}

/// The profile (`which` of the two) the parameters `get` gives hold; a parameter it does not
/// have is at its default (nothing analysed).
pub fn profile_of(which: Side, get: impl Fn(&str) -> Option<f32>) -> Profile {
    let (ids, lufs, side, secs) = match which {
        Side::Reference => (&REF_IDS, "ref_lufs", "ref_side", "ref_secs"),
        Side::Mix => (&MIX_IDS, "mix_lufs", "mix_side", "mix_secs"),
    };
    let mut p = Profile::NONE;
    for (band, id) in p.bands.iter_mut().zip(ids) {
        *band = get(id).unwrap_or(NO_DATA);
    }
    p.lufs = get(lufs).unwrap_or(UNKNOWN);
    p.side_db = get(side).unwrap_or(UNKNOWN);
    p.secs = get(secs).unwrap_or(0.0);
    p
}

/// The settings the parameters `get` gives hold (a missing one at its default).
pub fn settings_of(get: impl Fn(&str) -> Option<f32>) -> Settings {
    let v = |id: &str| get(id).unwrap_or_else(|| MATCH_INFO.param(id).map_or(0.0, |p| p.default));
    Settings {
        amount: v("amount"),
        smoothing: v("smoothing"),
        limit_db: v("limit"),
        level: v("level") >= 0.5,
        width: v("width"),
        low_hz: v("low"),
        high_hz: v("high"),
    }
}

/// One channel's lines.
struct Line {
    /// The sound as it came, as late as the filter makes it.
    dry: DelayLine,
    /// Two blocks of input: the one before, and the one being filled.
    input: Vec<f32>,
    /// The last blocks' spectra.
    history: Vec<Complex<f32>>,
    /// The block of filtered sound being played: through the kernel in use, and through the one
    /// coming in.
    wet: Vec<f32>,
    next: Vec<f32>,
}

impl Line {
    fn new(sizes: Sizes) -> Line {
        let mut dry = DelayLine::default();
        dry.allocate(sizes.latency() + 2);
        Line {
            dry,
            input: vec![0.0; 2 * sizes.block],
            history: vec![Complex::default(); sizes.kernel_len()],
            wet: vec![0.0; sizes.block],
            next: vec![0.0; sizes.block],
        }
    }

    fn clear(&mut self) {
        self.dry.clear();
        self.input.fill(0.0);
        self.history.fill(Complex::default());
        self.wet.fill(0.0);
        self.next.fill(0.0);
    }
}

/// A value on its way to another in a straight line, there exactly when the line ends (a one-pole
/// smoother stops short of 1.0 in single precision, and "bit for bit" needs it to arrive).
#[derive(Clone, Copy, Debug)]
struct Glide {
    cur: f32,
    target: f32,
    step: f32,
    left: usize,
    len: usize,
}

impl Glide {
    fn new(v: f32) -> Self {
        Glide { cur: v, target: v, step: 0.0, left: 0, len: 1 }
    }

    fn set_time(&mut self, secs: f32, rate: f32) {
        self.len = ((secs * rate) as usize).max(1);
    }

    fn set(&mut self, v: f32) {
        if v.is_finite() && v != self.target {
            self.target = v;
            self.left = self.len;
            self.step = (v - self.cur) / self.len as f32;
        }
    }

    fn snap(&mut self) {
        self.cur = self.target;
        self.left = 0;
    }

    #[inline]
    fn next(&mut self) -> f32 {
        if self.left > 0 {
            self.left -= 1;
            self.cur = if self.left == 0 { self.target } else { self.cur + self.step };
        }
        self.cur
    }
}

/// Where a change of the correction stands (it moves on once a block).
#[derive(Clone, Copy, Debug, PartialEq)]
enum Stage {
    /// Nothing under way.
    Rest,
    /// The new kernel's spectrum is made: its impulse response next.
    Impulse,
    /// Then its partitions.
    Parts,
    /// The kernel in slot `to` (none: the sound as it was) is fading in, `done` blocks so far.
    Fade { to: Option<usize>, done: usize },
}

pub struct Match {
    p: Params,
    sr: f32,
    sizes: Sizes,
    /// The two profiles the parameters hold, and the plan they and the settings make.
    reference: Profile,
    mix: Profile,
    plan: Plan,
    /// A parameter the correction's shape depends on changed; one only the gains depend on.
    reshape: bool,
    regain: bool,
    /// Nothing has played since it was prepared or reset: a correction is in place at once.
    fresh: bool,
    designer: Designer,
    convolver: Convolver,
    /// Two kernels' spectra: the one in use (`cur`; none: the sound passes as it was) and room
    /// for the next.
    kernels: [Vec<Complex<f32>>; 2],
    cur: Option<usize>,
    stage: Stage,
    lines: Vec<Line>,
    /// The place in the block being filled, and the newest spectrum's place in the histories.
    pos: usize,
    newest: usize,
    amount: Glide,
    level: Glide,
    side: Glide,
}

impl Default for Match {
    fn default() -> Self {
        Self::new()
    }
}

impl Match {
    pub fn new() -> Self {
        let sr = 48_000.0;
        let designer = Designer::new(sr);
        let sizes = designer.sizes();
        Match {
            p: Params::new(&MATCH_PARAMS),
            sr,
            sizes,
            reference: Profile::NONE,
            mix: Profile::NONE,
            plan: Plan::NONE,
            reshape: false,
            regain: false,
            fresh: true,
            designer,
            convolver: Convolver::new(sizes),
            kernels: [Vec::new(), Vec::new()],
            cur: None,
            stage: Stage::Rest,
            lines: Vec::new(),
            pos: 0,
            newest: 0,
            amount: Glide::new(1.0),
            level: Glide::new(1.0),
            side: Glide::new(1.0),
        }
    }

    fn settings(&self) -> Settings {
        Settings {
            amount: self.p.v(AMOUNT),
            smoothing: self.p.v(SMOOTHING),
            limit_db: self.p.v(LIMIT),
            level: self.p.on(LEVEL),
            width: self.p.v(WIDTH),
            low_hz: self.p.v(LOW),
            high_hz: self.p.v(HIGH),
        }
    }

    /// The plan as the parameters have it now.
    pub fn plan(&self) -> Plan {
        Plan::of(&self.reference, &self.mix, &self.settings())
    }

    /// The plan made again, and the gains aimed at it.
    fn replan(&mut self) {
        self.plan = self.plan();
        self.aim();
    }

    /// The smoothed values aimed at what the amount and the plan ask.
    fn aim(&mut self) {
        let a = self.p.v(AMOUNT);
        self.amount.set(a);
        self.level.set(db_to_gain(a * self.plan.level_db));
        self.side.set(db_to_gain(a * self.plan.side_db));
    }

    /// The kernel slot not in use.
    fn spare(&self) -> usize {
        match self.cur {
            Some(0) => 1,
            _ => 0,
        }
    }

    /// Starting: the correction the parameters ask for in place at once, nothing to fade.
    fn settle(&mut self) {
        self.reshape = false;
        self.regain = false;
        self.replan();
        self.amount.snap();
        self.level.snap();
        self.side.snap();
        self.stage = Stage::Rest;
        self.cur = if self.plan.shapes() {
            let slot = self.spare();
            if let Some(k) = self.kernels.get_mut(slot) {
                self.designer.design(&self.plan, k);
            }
            Some(slot)
        } else {
            None
        };
    }

    /// A block is complete: a change of the correction moves on a step.
    fn turn(&mut self) {
        match self.stage {
            Stage::Rest => {
                if !self.reshape {
                    return;
                }
                self.reshape = false;
                self.replan();
                if self.plan.shapes() {
                    self.designer.spectrum(&self.plan);
                    self.stage = Stage::Impulse;
                } else if self.cur.is_some() {
                    self.stage = Stage::Fade { to: None, done: 0 };
                }
            }
            Stage::Impulse => {
                self.designer.impulse();
                self.stage = Stage::Parts;
            }
            Stage::Parts => {
                let slot = self.spare();
                if let Some(k) = self.kernels.get_mut(slot) {
                    self.designer.partitions(k);
                }
                self.stage = Stage::Fade { to: Some(slot), done: 0 };
            }
            Stage::Fade { to, done } => {
                if done + 1 >= FADE_BLOCKS {
                    self.cur = to;
                    self.stage = Stage::Rest;
                    // (What changed meanwhile starts at once.)
                    self.turn();
                } else {
                    self.stage = Stage::Fade { to, done: done + 1 };
                }
            }
        }
    }

    /// A block of input is complete on `ch` channels: its spectra are kept, the next block of
    /// filtered sound is made (through the kernel in use, and the one fading in).
    fn block(&mut self, ch: usize) {
        self.turn();
        let (block, bins) = (self.sizes.block, self.sizes.bins());
        self.newest = (self.newest + 1) % self.sizes.parts;
        let at = self.newest * bins;
        let coming = match self.stage {
            Stage::Fade { to, .. } => to,
            _ => None,
        };
        for line in self.lines.iter_mut().take(ch) {
            if let Some(spectrum) = line.history.get_mut(at..at + bins) {
                self.convolver.analyse(&line.input, spectrum);
            }
            if let Some(k) = self.cur.and_then(|k| self.kernels.get(k)) {
                self.convolver.render(&line.history, self.newest, k, &mut line.wet);
            }
            if let Some(k) = coming.and_then(|k| self.kernels.get(k)) {
                self.convolver.render(&line.history, self.newest, k, &mut line.next);
            }
            line.input.copy_within(block.., 0);
        }
        self.pos = 0;
    }
}

impl Plugin for Match {
    fn info(&self) -> &'static PluginInfo {
        &MATCH_INFO
    }

    fn set_param(&mut self, id: &str, value: f32) -> bool {
        let before = self.p.get(id);
        let Some(i) = self.p.set(id, value) else { return false };
        let v = self.p.v(i);
        // (A value sent again asks for nothing: no kernel is made over for it.)
        if before.is_some_and(|b| b.to_bits() == v.to_bits()) {
            return true;
        }
        match i {
            AMOUNT => self.aim(),
            LEVEL | WIDTH => self.regain = true,
            SMOOTHING | LIMIT | LOW | HIGH => self.reshape = true,
            REF_LUFS => self.reference.lufs = v,
            MIX_LUFS => self.mix.lufs = v,
            REF_SIDE => self.reference.side_db = v,
            MIX_SIDE => self.mix.side_db = v,
            REF_SECS => self.reference.secs = v,
            MIX_SECS => self.mix.secs = v,
            _ => {
                let (profile, band) = if i >= MIX_BANDS { (&mut self.mix, i - MIX_BANDS) } else { (&mut self.reference, i - REF_BANDS) };
                if let Some(b) = profile.bands.get_mut(band) {
                    *b = v;
                }
                self.reshape = true;
            }
        }
        if matches!(i, REF_LUFS | MIX_LUFS | REF_SIDE | MIX_SIDE) {
            self.regain = true;
        }
        true
    }

    fn param(&self, id: &str) -> Option<f32> {
        self.p.get(id)
    }

    fn prepare(&mut self, sample_rate: f32, _max_block: usize, channels: usize) {
        self.sr = sane_sr(sample_rate);
        let ch = sane_channels(channels).min(8);
        self.designer = Designer::new(self.sr);
        self.sizes = self.designer.sizes();
        self.convolver = Convolver::new(self.sizes);
        self.kernels = [vec![Complex::default(); self.sizes.kernel_len()], vec![Complex::default(); self.sizes.kernel_len()]];
        self.lines = (0..ch).map(|_| Line::new(self.sizes)).collect();
        self.amount.set_time(GLIDE_S, self.sr);
        self.level.set_time(GLIDE_S, self.sr);
        self.side.set_time(GLIDE_S, self.sr);
        // (The kernels are for this rate: whatever is asked for is designed anew.)
        self.cur = None;
        self.reshape = true;
        self.reset();
    }

    fn reset(&mut self) {
        self.lines.iter_mut().for_each(Line::clear);
        self.pos = 0;
        self.newest = 0;
        // A change under way is made anew, at once, when the sound starts.
        if self.stage != Stage::Rest {
            self.reshape = true;
            self.stage = Stage::Rest;
        }
        self.replan();
        self.amount.snap();
        self.level.snap();
        self.side.snap();
        self.fresh = true;
    }

    fn process(&mut self, io: &mut [Vec<f32>], frames: usize) {
        let ch = self.lines.len().min(io.len());
        let frames = frames_in(io, frames, ch);
        if ch == 0 || frames == 0 {
            return;
        }
        if self.fresh {
            if self.reshape {
                self.settle();
            }
            self.fresh = false;
        }
        if self.regain {
            self.regain = false;
            // (The shape as it is: a change of it comes with its kernel.)
            let shape = self.plan;
            let now = self.plan();
            self.plan = Plan { level_db: now.level_db, side_db: now.side_db, ..shape };
            self.aim();
        }
        let (block, latency) = (self.sizes.block, self.sizes.latency());
        let fade_step = 1.0 / (FADE_BLOCKS * block) as f32;
        for n in 0..frames {
            let a = self.amount.next();
            let g = self.level.next();
            let s = self.side.next();
            let (filtered, fade) = match self.stage {
                Stage::Fade { to, done } => (true, Some((to.is_some(), (done * block + self.pos + 1) as f32 * fade_step))),
                _ => (self.cur.is_some(), None),
            };
            let in_use = self.cur.is_some();
            let mut y = [0.0f32; 8];
            for ((buf, line), y) in io.iter().zip(self.lines.iter_mut()).zip(y.iter_mut()).take(ch) {
                let x = buf.get(n).copied().filter(|v| v.is_finite()).unwrap_or(0.0);
                if let Some(slot) = line.input.get_mut(block + self.pos) {
                    *slot = x;
                }
                line.dry.push(x);
                let dry = line.dry.tap(latency + 1);
                *y = dry;
                if filtered && a != 0.0 {
                    let mut wet = if in_use { line.wet.get(self.pos).copied().unwrap_or(dry) } else { dry };
                    if let Some((kernel, t)) = fade {
                        let next = if kernel { line.next.get(self.pos).copied().unwrap_or(dry) } else { dry };
                        wet += (next - wet) * t;
                    }
                    *y = dry + a * (wet - dry);
                }
            }
            if ch >= 2 && s != 1.0 {
                let [l, r, ..] = &mut y;
                let d = 0.5 * (s - 1.0) * (*l - *r);
                *l += d;
                *r -= d;
            }
            for (buf, y) in io.iter_mut().zip(y).take(ch) {
                if let Some(v) = buf.get_mut(n) {
                    *v = if g != 1.0 { y * g } else { y };
                }
            }
            self.pos += 1;
            if self.pos >= block {
                self.block(ch);
            }
        }
    }

    fn latency(&self) -> usize {
        self.sizes.latency()
    }

    fn tail_samples(&self) -> usize {
        self.sizes.taps
    }
}

#[cfg(test)]
mod tests;
