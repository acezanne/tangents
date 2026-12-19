//! tangents fork: a click on the output clock, apart from the transport.
//!
//! A metronome that asks nothing of the transport: [`Beats`] says when each beat is heard on
//! [`super::clock::now_ns`] (one beat, a period, the bar), and the audio thread adds a blip to
//! the device buffer wherever one falls, to the frame, after the mix. Starting it, stopping it,
//! moving it never starts, stops, seeks or resets anything else the player sounds: a note held
//! through the instruments rings on.
//!
//! - **One click a beat.** However often the beats are set again (the same ones, or moved a
//!   little), no click starts within [`Clicks::gap`] of the last one.
//! - **Late by a little.** Beats set when their first is already due (a metronome switched on
//!   "now" is heard an output buffer later) sound that one at once, when it is at most
//!   [`CATCH_NS`] late.
//! - **A steady clock.** The time a device reports for its buffers jitters; a buffer is placed
//!   where the one before ended, eased toward the reported time ([`EASE`]), and at the reported
//!   time when that is more than [`JUMP_NS`] off (a drop-out, another device).

/// The blip's length (seconds), as the mix's click.
const LEN_S: f64 = 0.03;
/// A beat this late at most (ns) still sounds, at once.
pub const CATCH_NS: u64 = 150_000_000;
/// How far the reported time may be from the expected one (ns) before it is taken as it is.
const JUMP_NS: f64 = 5_000_000.0;
/// The share of the difference to the reported time taken each buffer.
const EASE: f64 = 0.05;
/// The blips ringing at once at most.
const VOICES: usize = 4;
/// The accent's and the other beats' pitch (Hz: MIDI notes 84 and 72) and level, as the mix's
/// click at its defaults.
const ACCENT: (f64, f32) = (1_046.502_261, 1.0);
const NORMAL: (f64, f32) = (523.251_131, 100.0 / 127.0);

/// The beats to click: beat 0 heard at `origin_ns` (the first: none before it), one every
/// `period_ns` after it; `bar` beats to a bar, beat 0 the bar's beat `phase` (0: the accent);
/// none at or after `until_ns`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Beats {
    pub origin_ns: u64,
    pub period_ns: u64,
    pub bar: u32,
    pub phase: u32,
    /// The click's level (0 … 1).
    pub gain: f32,
    pub until_ns: Option<u64>,
}

impl Beats {
    /// Whether `other` clicks the same beats as these, within `slack_ns` (so setting it would
    /// change nothing to the ear).
    pub fn same(&self, other: &Beats, slack_ns: u64) -> bool {
        if self.bar != other.bar || self.period_ns.abs_diff(other.period_ns) > 1_000 || (self.gain - other.gain).abs() > 1e-4 || self.period_ns == 0 {
            return false;
        }
        let until = match (self.until_ns, other.until_ns) {
            (None, None) => true,
            (Some(a), Some(b)) => a.abs_diff(b) <= slack_ns,
            _ => false,
        };
        let d = other.origin_ns as f64 - self.origin_ns as f64;
        let k = (d / self.period_ns as f64).round();
        let off = (d - k * self.period_ns as f64).abs();
        let bar = i64::from(self.bar.max(1));
        let phase = (i64::from(self.phase) + k as i64).rem_euclid(bar);
        until && off <= slack_ns as f64 && phase == i64::from(other.phase).rem_euclid(bar)
    }
}

#[derive(Debug, Clone, Copy)]
struct Blip {
    /// Device frames until it starts (0: sounding), frames sounded.
    wait: usize,
    i: usize,
    w: f64,
    amp: f32,
}

/// The click's state on the audio thread.
#[derive(Debug, Default)]
pub(crate) struct Clicks {
    beats: Option<Beats>,
    voices: [Option<Blip>; VOICES],
    /// When the next buffer's first frame is heard (the steady clock), if known.
    next_ns: Option<f64>,
    /// When the last beat's click began.
    last_ns: Option<f64>,
}

impl Clicks {
    pub(crate) fn set(&mut self, beats: Option<Beats>) {
        self.beats = beats.filter(|b| b.period_ns > 0);
    }

    /// No click of the beats within this (ns) of the last one.
    fn gap(period_ns: u64) -> f64 {
        (period_ns as f64 * 0.5).min(250_000_000.0)
    }

    /// One click now (a beat line scrubbed over), whatever the beats.
    pub(crate) fn shot(&mut self, accent: bool, gain: f32, rate: f64) -> bool {
        self.strike(0, accent, gain, rate)
    }

    fn strike(&mut self, wait: usize, accent: bool, gain: f32, rate: f64) -> bool {
        let (hz, level) = if accent { ACCENT } else { NORMAL };
        let blip = Blip { wait, i: 0, w: std::f64::consts::TAU * hz / rate.max(1.0), amp: gain.clamp(0.0, 1.0) * level };
        // A free voice, else the one furthest on.
        let slot = self.voices.iter().position(Option::is_none).or_else(|| (0..VOICES).max_by_key(|i| self.voices[*i].map_or(0, |b| b.i)));
        match slot.and_then(|i| self.voices.get_mut(i)) {
            Some(v) => {
                *v = Some(blip);
                true
            }
            None => false,
        }
    }

    /// The clicks of one device buffer added to `out` (interleaved, `channels` wide, at `rate`
    /// frames a second), its first frame heard at `heard_ns` (None: where the last buffer
    /// ended). How many clicks of the beats began in it.
    pub(crate) fn fill(&mut self, out: &mut [f32], channels: usize, rate: f64, heard_ns: Option<u64>) -> u64 {
        let channels = channels.max(1);
        let frames = out.len() / channels;
        let rate = rate.max(1.0);
        let per = 1e9 / rate;
        let start = match (self.next_ns, heard_ns) {
            (Some(p), Some(m)) if (p - m as f64).abs() < JUMP_NS => Some(p + (m as f64 - p) * EASE),
            (_, Some(m)) => Some(m as f64),
            (p, None) => p,
        };
        self.next_ns = start.map(|s| s + frames as f64 * per);
        let mut begun = 0;
        if let (Some(b), Some(start)) = (self.beats, start) {
            begun = self.due(&b, start, frames, per, rate);
        }
        self.render(out, channels, frames, rate);
        begun
    }

    /// The beats falling in the buffer from `start` struck (and one a little late, at once).
    fn due(&mut self, b: &Beats, start: f64, frames: usize, per: f64, rate: f64) -> u64 {
        let (origin, period) = (b.origin_ns as f64, b.period_ns as f64);
        let end = start + frames as f64 * per;
        let gap = Self::gap(b.period_ns);
        let catch = (CATCH_NS as f64).min(period * 0.5);
        // The first beat not more than `catch` before the buffer.
        let mut k = ((start - catch - origin) / period).ceil().max(0.0);
        let mut begun = 0;
        // (A buffer holds a few beats at most.)
        for _ in 0..64 {
            let t = origin + k * period;
            if t >= end || b.until_ns.is_some_and(|u| t >= u as f64) {
                break;
            }
            if self.last_ns.is_none_or(|l| t >= l + gap) {
                let wait = ((t - start).max(0.0) / per).round() as usize;
                let accent = (i64::from(b.phase) + k as i64).rem_euclid(i64::from(b.bar.max(1))) == 0;
                if wait < frames && self.strike(wait, accent, b.gain, rate) {
                    self.last_ns = Some(start.max(t));
                    begun += 1;
                }
            }
            k += 1.0;
        }
        begun
    }

    fn render(&mut self, out: &mut [f32], channels: usize, frames: usize, rate: f64) {
        let len = (LEN_S * rate) as usize;
        for v in &mut self.voices {
            let Some(b) = v else { continue };
            let first = b.wait.min(frames);
            b.wait -= first;
            for f in first..frames {
                if b.i >= len {
                    break;
                }
                let env = (-6.0 * b.i as f64 / len.max(1) as f64).exp() as f32;
                let x = ((b.w * b.i as f64).sin() as f32) * env * b.amp;
                if let Some(frame) = out.get_mut(f * channels..(f + 1) * channels) {
                    frame.iter_mut().for_each(|s| *s += x);
                }
                b.i += 1;
            }
            if b.i >= len {
                *v = None;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const RATE: f64 = 48_000.0;

    fn beats(origin_ns: u64) -> Beats {
        Beats { origin_ns, period_ns: 500_000_000, bar: 4, phase: 0, gain: 1.0, until_ns: None }
    }

    /// The frames where a click starts in `x` (mono): loud after 10 ms of quiet.
    fn onsets(x: &[f32]) -> Vec<usize> {
        let (mut out, mut quiet) = (Vec::new(), usize::MAX);
        for (i, v) in x.iter().enumerate() {
            if v.abs() > 0.02 {
                if quiet >= 480 {
                    out.push(i);
                }
                quiet = 0;
            } else {
                quiet = quiet.saturating_add(1);
            }
        }
        out
    }

    /// `secs` of output in buffers of `frames`, each reported `jitter(n)` ns off its true time.
    fn run(c: &mut Clicks, frames: usize, secs: f64, t0_ns: u64, jitter: impl Fn(usize) -> i64) -> Vec<f32> {
        let mut out = Vec::new();
        let total = (secs * RATE) as usize;
        let mut n = 0;
        while out.len() < total {
            let mut buf = vec![0.0f32; frames * 2];
            let truth = t0_ns as i64 + (out.len() as f64 * 1e9 / RATE) as i64;
            c.fill(&mut buf, 2, RATE, Some((truth + jitter(n)).max(0) as u64));
            out.extend(buf.chunks(2).map(|f| f[0]));
            n += 1;
        }
        out.truncate(total);
        out
    }

    #[test]
    fn a_click_on_each_beat_to_the_frame_whatever_the_buffer() {
        for frames in [64, 256, 441, 2048, 4096] {
            let mut c = Clicks::default();
            c.set(Some(beats(1_000_000_000)));
            let x = run(&mut c, frames, 4.0, 1_000_000_000, |_| 0);
            let on = onsets(&x);
            assert_eq!(on.len(), 8, "{frames}: {on:?}");
            for (k, at) in on.iter().enumerate() {
                assert!(at.abs_diff(k * 24_000) <= 2, "{frames}: beat {k} at {at}");
            }
        }
    }

    #[test]
    fn a_jittering_buffer_clock_moves_no_click_by_more_than_a_millisecond() {
        let mut c = Clicks::default();
        c.set(Some(beats(1_000_000_000)));
        // ± 2 ms, a different amount every buffer.
        let x = run(&mut c, 512, 6.0, 1_000_000_000, |n| ((n.wrapping_mul(2_654_435_761) >> 7) % 4001) as i64 * 1000 - 2_000_000);
        let on = onsets(&x);
        assert_eq!(on.len(), 12, "{on:?}");
        for (k, at) in on.iter().enumerate() {
            // (The first buffer is placed as reported.)
            assert!(at.abs_diff(k * 24_000) <= if k == 0 { 100 } else { 48 }, "beat {k} at {at}");
        }
    }

    #[test]
    fn the_same_beats_set_over_and_over_or_moved_a_little_click_once_a_beat() {
        let mut c = Clicks::default();
        let mut out = Vec::new();
        for n in 0..(4 * 48_000 / 256) {
            // Set again before every buffer, 0 … 3 ms off.
            c.set(Some(beats(2_000_000_000 + (n as u64 % 4) * 1_000_000)));
            let mut buf = vec![0.0f32; 512];
            c.fill(&mut buf, 2, RATE, Some(2_000_000_000 + (out.len() as f64 * 1e9 / RATE) as u64));
            out.extend(buf.chunks(2).map(|f| f[0]));
        }
        assert_eq!(onsets(&out).len(), 8, "{:?}", onsets(&out));
    }

    #[test]
    fn beats_set_a_little_late_sound_their_first_at_once_and_off_is_silent() {
        let mut c = Clicks::default();
        // The first beat 40 ms before the first buffer.
        c.set(Some(beats(1_000_000_000)));
        let x = run(&mut c, 512, 1.2, 1_040_000_000, |_| 0);
        let on = onsets(&x);
        assert_eq!(on.len(), 3, "{on:?}");
        assert!(on[0] < 4, "the late one at once: {on:?}");
        assert!(on[1].abs_diff(24_000 - 1920) <= 2, "the next on its beat: {on:?}");
        c.set(None);
        let x = run(&mut c, 512, 1.0, 2_240_000_000, |_| 0);
        assert!(onsets(&x[2400..]).is_empty(), "off: none");
        // Too late (a beat and more): not that one.
        let mut c = Clicks::default();
        c.set(Some(beats(1_000_000_000)));
        let x = run(&mut c, 512, 0.2, 1_200_000_000, |_| 0);
        assert!(onsets(&x).is_empty());
    }

    #[test]
    fn the_bars_first_beat_is_the_accent_and_none_sounds_from_until_on() {
        let mut c = Clicks::default();
        c.set(Some(Beats { bar: 3, phase: 2, until_ns: Some(2_900_000_000), ..beats(1_000_000_000) }));
        let x = run(&mut c, 256, 3.0, 1_000_000_000, |_| 0);
        let on = onsets(&x);
        assert_eq!(on.len(), 4, "beats at 1.0, 1.5, 2.0, 2.5; none at 3.0: {on:?}");
        let peak = |at: usize| x[at..at + 960].iter().fold(0.0f32, |m, v| m.max(v.abs()));
        assert!(peak(on[1]) > peak(on[0]) * 1.15 && peak(on[1]) > peak(on[2]) * 1.15, "beat 1 (phase 2 + 1 = the bar's first) is the accent");
        let b = beats(1_000_000_000);
        assert!(b.same(&Beats { origin_ns: 3_000_500_000, ..b }, 2_000_000), "four beats on, half a millisecond off: the same");
        assert!(!b.same(&Beats { origin_ns: 1_500_000_000, ..b }, 2_000_000), "a beat on is another place in the bar");
        assert!(b.same(&Beats { origin_ns: 1_500_000_000, phase: 1, ..b }, 2_000_000));
        assert!(!b.same(&Beats { origin_ns: 1_010_000_000, ..b }, 2_000_000));
        assert!(!b.same(&Beats { period_ns: 400_000_000, ..b }, 2_000_000));
    }

    #[test]
    fn a_shot_sounds_at_once() {
        let mut c = Clicks::default();
        assert!(c.shot(true, 0.5, RATE));
        let x = run(&mut c, 256, 0.1, 0, |_| 0);
        assert_eq!(onsets(&x), vec![1]);
    }

    /// A player's own clicks through its device callbacks: a session at one rate on a device at
    /// another clicks on the output's time all the same, and nothing is reset by setting, moving
    /// or ending the beats.
    #[test]
    fn a_players_beats_click_on_the_output_clock_and_reset_nothing() {
        use soundcraft_model::Session;
        use soundcraft_time::SampleRate;
        for (session, device) in [(48_000u32, 48_000u32), (44_100, 48_000), (48_000, 44_100)] {
            let s = Session::new("t", SampleRate::new(session).unwrap());
            let (p, mut d) = crate::Player::driven_at(std::sync::Arc::new(s), device);
            let frames = 480usize;
            let per = frames as f64 * 1e9 / f64::from(device);
            let mut out = Vec::new();
            for n in 0..(3 * device as usize / frames) {
                match n {
                    0 => p.set_beats(Some(beats(5_000_000_000))),
                    // Set again; then off and on again.
                    50 => p.set_beats(Some(beats(5_000_000_000))),
                    120 => p.set_beats(None),
                    121 => p.set_beats(Some(beats(5_000_000_000))),
                    _ => {}
                }
                let buf = d.render_at(frames, 5_000_000_000 + (n as f64 * per) as u64);
                out.extend(buf.chunks(2).map(|f| f[0]));
            }
            assert_eq!(p.clicks(), 6, "{session} on {device}");
            assert_eq!(p.resets(), 0, "{session} on {device}: nothing silenced");
            let half = device as usize / 2;
            let on: Vec<usize> = {
                let (mut on, mut quiet) = (Vec::new(), usize::MAX);
                for (i, v) in out.iter().enumerate() {
                    if v.abs() > 0.02 {
                        if quiet >= 480 {
                            on.push(i);
                        }
                        quiet = 0;
                    } else {
                        quiet = quiet.saturating_add(1);
                    }
                }
                on
            };
            assert_eq!(on.len(), 6, "{session} on {device}: {on:?}");
            for (k, at) in on.iter().enumerate() {
                assert!(at.abs_diff(k * half) <= 3, "{session} on {device}: beat {k} at {at}");
            }
            assert!(p.handed_over().beats == Some(Some(beats(5_000_000_000))), "handed to a player opened in its place");
        }
    }
}
