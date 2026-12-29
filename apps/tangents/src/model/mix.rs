//! The mixer's rules, with no window and no engine: the channels (each instrument, the drums,
//! the main output), the fader's dB taper, the stereo pan of a track's two panners, the meters'
//! ballistics, the aux sends' levels, and which instruments are heard (mute and solo), for dimming
//! what is not.

/// A strip of the mixer, and a tab of the inspector under it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Channel {
    /// The `i`th instrument (arrangement order).
    Inst(usize),
    /// The default drum track.
    #[default]
    Drums,
    /// An added drum track ("drums 2"...), by its track id.
    DrumTrack(u64),
    /// An audio track (a dropped file), by its track id.
    Audio(u64),
    /// A piano roll instrument, by its track id.
    Roll(u64),
    Main,
    /// Aux return 1 or 2 (0-based): a send effect, fed by every track's send and returned into
    /// main. Not a strip or a tab of its own: it shows on the main tab.
    Aux(usize),
}

impl Channel {
    /// The name kept in the tangents file ("inst", "drums", "main").
    pub fn name(self) -> &'static str {
        match self {
            Channel::Inst(_) | Channel::Roll(_) => "inst",
            Channel::Drums | Channel::DrumTrack(_) => "drums",
            Channel::Audio(_) => "audio",
            Channel::Main | Channel::Aux(_) => "main",
        }
    }

    /// The channel a saved tab name stands for (`active` for an instrument).
    pub fn parse(s: &str, active: usize) -> Channel {
        match s {
            "drums" => Channel::Drums,
            "main" => Channel::Main,
            _ => Channel::Inst(active),
        }
    }
}

/// The fader's bottom (below it: off) and top, in dB.
pub const DB_LOW: f32 = -60.0;
pub const DB_HIGH: f32 = 12.0;
/// What "off" is for the engine.
pub const DB_OFF: f32 = -144.0;

/// Fader travel 0..1 for a level in dB: even in dB from -60 to +12 (0 dB sits at 5/6), and 0 for
/// anything quieter. The meters use the same scale, so a level lights the track to the same mark.
pub fn db_to_pos(db: f32) -> f32 {
    if !db.is_finite() || db <= DB_LOW {
        return 0.0;
    }
    ((db - DB_LOW) / (DB_HIGH - DB_LOW)).clamp(0.0, 1.0)
}

/// The level in dB for fader travel `n` (bottom: off).
pub fn pos_to_db(n: f32) -> f32 {
    if n <= 0.0 { DB_OFF } else { DB_LOW + n.min(1.0) * (DB_HIGH - DB_LOW) }
}

/// A peak (linear gain) in dB.
pub fn gain_db(g: f32) -> f32 {
    if g > 1e-7 { 20.0 * g.log10() } else { DB_OFF }
}

/// The level as the fader reads it: "-6.0 db", "off".
pub fn db_text(db: f32) -> String {
    if db <= DB_LOW { "off".into() } else { format!("{db:+.1} db").replace("+0.0", "0.0") }
}

/// A track's gain (0 silence, 1 as it is, 2 twice as loud) as the faders read theirs.
pub fn gain_text(gain: f32) -> String {
    db_text(if gain > 0.0 { 20.0 * gain.log10() } else { DB_LOW })
}

/// The aux sends' top level (the xy pad's far edge), and their bottom (just above off).
pub const SEND_HIGH: f32 = 0.0;
pub const SEND_LOW: f32 = -48.0;

/// The send level in dB for pad travel `n` (0..1, even in dB from -48 to 0; 0 is off).
pub fn send_db(n: f32) -> f32 {
    if n <= 0.0 { DB_OFF } else { SEND_LOW + n.min(1.0) * (SEND_HIGH - SEND_LOW) }
}

/// Pad travel 0..1 for a send level in dB (the inverse of [`send_db`]; off and quieter is 0).
pub fn send_pos(db: f32) -> f32 {
    if !db.is_finite() || db <= SEND_LOW { 0.0 } else { ((db - SEND_LOW) / (SEND_HIGH - SEND_LOW)).clamp(0.0, 1.0) }
}

/// A send's level as the pad reads it: "off", "-12 db".
pub fn send_text(db: f32) -> String {
    if db <= SEND_LOW { "off".into() } else { format!("{db:.0} db").replace("-0 db", "0 db") }
}

/// The one pan of a stereo track (-1 left .. 1 right) for its two panners: centred, they are hard
/// left and right; panned right, the left channel moves across (at 1 both are right).
pub fn pans_for(pan: f32) -> (f32, f32) {
    let p = pan.clamp(-1.0, 1.0);
    if p >= 0.0 { ((-1.0 + 2.0 * p).min(1.0), 1.0) } else { (-1.0, (1.0 + 2.0 * p).max(-1.0)) }
}

/// The one pan of a track's panners (the inverse of [`pans_for`]; a mono track's own).
pub fn pan_of(pans: &[f32]) -> f32 {
    match pans {
        [p] => *p,
        [l, _, ..] if *l > -1.0 => (l + 1.0) / 2.0,
        [_, r, ..] => (r - 1.0) / 2.0,
        [] => 0.0,
    }
}

/// The pan as text: "c", "l 40", "r 100".
pub fn pan_text(pan: f32) -> String {
    let n = (pan * 100.0).round() as i32;
    match n {
        0 => "c".into(),
        n if n < 0 => format!("l {}", -n),
        n => format!("r {n}"),
    }
}

/// A meter as drawn: the level (fader travel), the held peak that falls after a moment, and a
/// flash when a new hit arrives (a jump of more than 6 dB), all 0..1.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Meter {
    pub level: f32,
    pub peak: f32,
    pub flash: f32,
    /// Seconds the peak has been held.
    held: f32,
}

/// How long a peak is held, then how fast it and the level fall (travel per second), and how fast
/// a flash fades.
const HOLD: f32 = 0.6;
const PEAK_FALL: f32 = 0.5;
const LEVEL_FALL: f32 = 1.6;
const FLASH_FADE: f32 = 6.0;

impl Meter {
    /// A hit's mark drawn as a meter: lit to `level`, flashing by `flash` (see `pad_glow`).
    pub fn hit(level: f32, flash: f32) -> Meter {
        Meter { level: level.clamp(0.0, 1.0), peak: 0.0, flash: flash.clamp(0.0, 1.0), held: 0.0 }
    }

    /// Moves `dt` seconds on with `peak_db`, the loudest sample since the last step (`None`: no
    /// new block arrived, which reads as silence).
    pub fn step(&mut self, peak_db: Option<f32>, dt: f32) {
        let target = peak_db.map_or(0.0, db_to_pos);
        if target > self.level + 6.0 / (DB_HIGH - DB_LOW) {
            self.flash = 1.0;
        }
        self.level = if target >= self.level { target } else { (self.level - LEVEL_FALL * dt).max(target) };
        if self.level >= self.peak {
            self.peak = self.level;
            self.held = 0.0;
        } else {
            self.held += dt;
            if self.held > HOLD {
                self.peak = (self.peak - PEAK_FALL * dt).max(self.level);
            }
        }
        self.flash = (self.flash - FLASH_FADE * dt).max(0.0);
    }

    /// Fixed readings (screenshots).
    pub fn fixed(level: f32, peak: f32, flash: f32) -> Meter {
        Meter { level, peak: peak.max(level), flash, held: 0.0 }
    }

    /// Anything left to show (so frames are still needed).
    pub fn live(&self) -> bool {
        self.level > 0.0 || self.peak > 0.0 || self.flash > 0.0
    }
}

/// A quiet meter as drawn (a level line, see `ui::level_line`): the level swells to a peak and
/// ebbs from it, never jumping, and an afterglow ebbs slower behind it. Both 0..1 of the travel.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct SoftMeter {
    pub level: f32,
    pub glow: f32,
}

/// The seconds a [`SoftMeter`] takes for most of its way up, down, and its afterglow's down; under
/// `SOFT_REST` it is at rest.
const SOFT_RISE: f32 = 0.07;
const SOFT_FALL: f32 = 0.45;
const GLOW_FALL: f32 = 1.1;
const SOFT_REST: f32 = 0.004;

impl SoftMeter {
    /// Moves `dt` seconds on with `peak_db` (see [`Meter::step`]).
    pub fn step(&mut self, peak_db: Option<f32>, dt: f32) {
        let target = peak_db.map_or(0.0, db_to_pos);
        let toward = |at: f32, to: f32, time: f32| {
            let v = to + (at - to) * (-dt / time).exp();
            if v < SOFT_REST && to < SOFT_REST { 0.0 } else { v }
        };
        self.level = toward(self.level, target, if target > self.level { SOFT_RISE } else { SOFT_FALL });
        self.glow = toward(self.glow, self.level, GLOW_FALL).max(self.level);
    }

    /// Anything left to show (so frames are still needed).
    pub fn live(&self) -> bool {
        self.level > 0.0 || self.glow > 0.0
    }
}

/// Which instruments are not heard: muted, or not soloed while something is (`solo_elsewhere`:
/// another track, the drums say, is soloed). Their shapes and notes are drawn receded.
pub fn quiet(mutes: &[bool], solos: &[bool], solo_elsewhere: bool) -> Vec<bool> {
    let any = solo_elsewhere || solos.iter().any(|s| *s);
    mutes.iter().enumerate().map(|(i, m)| *m || (any && !solos.get(i).copied().unwrap_or(false))).collect()
}

/// The scroll offset that shows content from `lo` to `hi` (offsets from the content's top,
/// `lo` <= `hi`) in a view `h` tall scrolled to `top`: none if all of it shows already, else
/// centred on it, or, when it is taller than the view, its nearest part brought in.
pub fn scroll_to_show(lo: f32, hi: f32, top: f32, h: f32) -> Option<f32> {
    if h <= 0.0 || (lo >= top && hi <= top + h) {
        return None;
    }
    if hi - lo <= h {
        return Some((lo + hi) / 2.0 - h / 2.0);
    }
    // Taller than the view: the edge nearest to what shows comes to the view's edge.
    Some(if hi < top + h { hi - h } else { lo })
}

#[cfg(test)]
mod tests {
    #[test]
    fn send_levels_map_to_the_pad_and_back() {
        use super::{DB_OFF, send_db, send_pos, send_text};
        assert_eq!(send_db(0.0), DB_OFF, "the pad's corner is off");
        assert_eq!(send_db(1.0), 0.0);
        assert_eq!(send_db(0.5), -24.0);
        for n in [0.1, 0.5, 0.9, 1.0] {
            assert!((send_pos(send_db(n)) - n).abs() < 1e-5);
        }
        assert_eq!(send_pos(DB_OFF), 0.0);
        assert_eq!(send_pos(6.0), 1.0, "louder than the top sits at the top");
        assert_eq!((send_text(DB_OFF).as_str(), send_text(-12.2).as_str(), send_text(-0.2).as_str()), ("off", "-12 db", "0 db"));
    }

    use super::{Channel, Meter, db_text, db_to_pos, pan_of, pan_text, pans_for, pos_to_db, quiet, scroll_to_show};

    #[test]
    fn the_fader_is_even_in_db_with_off_at_the_bottom() {
        assert_eq!(db_to_pos(-60.0), 0.0);
        assert_eq!(db_to_pos(-144.0), 0.0);
        assert_eq!(db_to_pos(12.0), 1.0);
        assert!((db_to_pos(0.0) - 5.0 / 6.0).abs() < 1e-6);
        for db in [-48.0, -12.0, -3.5, 0.0, 6.0] {
            assert!((pos_to_db(db_to_pos(db)) - db).abs() < 1e-4, "{db}");
        }
        assert_eq!(pos_to_db(0.0), -144.0);
        assert_eq!(db_text(-144.0), "off");
        assert_eq!(db_text(0.0), "0.0 db");
        assert_eq!(db_text(-6.04), "-6.0 db");
    }

    #[test]
    fn one_pan_moves_both_panners_of_a_stereo_track_and_reads_back() {
        assert_eq!(pans_for(0.0), (-1.0, 1.0), "centred: hard left and right");
        assert_eq!(pans_for(1.0), (1.0, 1.0));
        assert_eq!(pans_for(-1.0), (-1.0, -1.0));
        assert_eq!(pans_for(0.25), (-0.5, 1.0));
        for p in [-1.0, -0.4, 0.0, 0.3, 1.0] {
            let (l, r) = pans_for(p);
            assert!((pan_of(&[l, r]) - p).abs() < 1e-6, "{p}");
        }
        assert_eq!(pan_of(&[0.2]), 0.2, "mono: its own");
        assert_eq!((pan_text(0.0), pan_text(-0.4), pan_text(1.0)), ("c".into(), "l 40".into(), "r 100".into()));
    }

    #[test]
    fn a_soft_meter_swells_and_ebbs_without_a_jump_and_comes_to_rest() {
        let mut m = super::SoftMeter::default();
        let (dt, top) = (1.0 / 60.0, db_to_pos(0.0));
        let mut was = m;
        for _ in 0..60 {
            m.step(Some(0.0), dt);
            assert!(m.level >= was.level && m.level < top && m.level - was.level < 0.3 * top, "{m:?}");
            was = m;
        }
        assert!(m.level > 0.95 * top);
        for _ in 0..20 {
            m.step(None, dt);
            assert!(m.level < was.level && was.level - m.level < 0.1 * top && m.glow > m.level, "{m:?}");
            was = m;
        }
        (0..60 * 20).for_each(|_| m.step(None, dt));
        assert!(!m.live(), "at rest, so no more frames");
    }

    #[test]
    fn meters_rise_at_once_fall_slowly_hold_the_peak_and_flash_on_a_hit() {
        let mut m = Meter::default();
        m.step(Some(-6.0), 0.016);
        assert!((m.level - db_to_pos(-6.0)).abs() < 1e-6 && m.peak == m.level && m.flash > 0.9);
        m.step(Some(-7.0), 0.016);
        assert!(m.flash < 1.0 && m.level < m.peak, "no flash for a small step");
        let peak = m.peak;
        m.step(None, 0.1);
        assert_eq!(m.peak, peak, "held");
        for _ in 0..40 {
            m.step(None, 0.05);
        }
        assert!(!m.live(), "{m:?}");
    }

    #[test]
    fn muted_and_not_soloed_instruments_are_quiet() {
        assert_eq!(quiet(&[false, false, false], &[false, false, false], false), vec![false; 3]);
        assert_eq!(quiet(&[false, true, false], &[false, false, false], false), vec![false, true, false], "mute");
        assert_eq!(quiet(&[false, false, false], &[false, true, false], false), vec![true, false, true], "solo");
        assert_eq!(quiet(&[false, false, false], &[true, false, true], false), vec![false, true, false], "two solos");
        assert_eq!(quiet(&[false, true, false], &[false, true, false], false), vec![true, true, true], "muted wins over its solo");
        assert_eq!(quiet(&[false, false], &[false, false], true), vec![true, true], "the drums soloed");
    }

    #[test]
    fn scrolling_brings_shapes_into_view() {
        assert_eq!(scroll_to_show(100.0, 200.0, 50.0, 300.0), None, "already shown");
        assert_eq!(scroll_to_show(600.0, 700.0, 0.0, 300.0), Some(500.0), "centred");
        assert_eq!(scroll_to_show(0.0, 1000.0, 2000.0, 300.0), Some(700.0), "taller, above: its bottom");
        assert_eq!(scroll_to_show(500.0, 1500.0, 0.0, 300.0), Some(500.0), "taller, below: its top");
        assert_eq!(Channel::parse("main", 2), Channel::Main);
        assert_eq!(Channel::parse("inst", 2), Channel::Inst(2));
    }
}
