//! tangents fork: the main channel's two sections, and the second one on its own.
//!
//! A master track's insert chain is split in two: **inserts**, heard and captured (see
//! `MixEngine::captured`), and after them the **mastering preview**, heard only. Where the second
//! starts is read from the chain itself ([`starts_at`]): at the first insert that is marked
//! ([`mark`]) or is tg-brick or tg-match, which are always mastering. Everything from there on is
//! mastering, so a project saved before the split keeps its effects in their order.
//!
//! The mark is a reserved entry of the insert's own parameters ([`MARK`]): it moves, is undone and
//! is saved with the insert, needs no change of the session format, and a build that does not know
//! it ignores it as any parameter a plugin does not have.
//!
//! [`Chain`] is a mastering section outside a session: a finished capture is played and exported
//! through it.

use super::instances::create_instance_for;
use super::strip::{PluginSlot, apply_values, contain_failure};
use super::{Transport, is_third_party};
use soundcraft_model::Insert;

/// The reserved parameter that marks an insert as mastering (no plugin parameter starts so).
pub const MARK: &str = "@mastering";

/// Whether effect `plugin` is mastering wherever it is.
pub fn always(plugin: &str) -> bool {
    use soundcraft_dsp::plugins::{brick::BRICK_INFO, matching::MATCH_INFO};
    plugin == BRICK_INFO.id || plugin == MATCH_INFO.id
}

/// The slot the mastering section of a master track's `inserts` starts at (their count: it has
/// none). Does not allocate.
pub fn starts_at(inserts: &[Option<Insert>]) -> usize {
    inserts.iter().position(|i| i.as_ref().is_some_and(|i| always(&i.plugin) || marked(i))).unwrap_or(inserts.len())
}

/// Whether `ins` carries the mark.
pub fn marked(ins: &Insert) -> bool {
    ins.params.contains_key(MARK)
}

/// Marks `ins` as mastering, or takes the mark off.
pub fn mark(ins: &mut Insert, on: bool) {
    if on {
        ins.params.insert(MARK.into(), 1.0);
    } else {
        ins.params.remove(MARK);
    }
}

/// Whether `a` and `b` are the same insert, whichever section each is in.
pub fn same(a: &Insert, b: &Insert) -> bool {
    let params = |i: &Insert, j: &Insert| i.params.iter().filter(|(k, _)| *k != MARK).all(|(k, v)| j.params.get(k) == Some(v));
    a.plugin == b.plugin
        && (a.bypass, a.active) == (b.bypass, b.active)
        && a.preset == b.preset
        && a.sample == b.sample
        && a.params.len() - usize::from(marked(a)) == b.params.len() - usize::from(marked(b))
        && params(a, b)
        && a.state == b.state
}

/// Effects in a row outside a session, stereo, for an export: made once, at their settings, and
/// not in realtime. Not for the audio thread.
pub struct Chain {
    list: Vec<Fx>,
    buf: Vec<Vec<f32>>,
    rate: f32,
    bpm: f64,
    pos: i64,
}

struct Fx {
    ins: Insert,
    /// None: it could not be made here (a plug-in that is not installed); sound passes through.
    slot: Option<PluginSlot>,
}

/// Frames a [`Chain`] processes at once.
pub const CHAIN_BLOCK: usize = 512;

impl Chain {
    /// The effects `inserts`, in order, at `rate`; a tempo-synced one hears `bpm`.
    pub fn new(rate: u32, bpm: f64, inserts: &[Insert]) -> Chain {
        let rate = rate.max(1) as f32;
        let make = |ins: &Insert| {
            let state = if is_third_party(&ins.plugin) { ins.state_bytes() } else { None };
            let new = create_instance_for(&ins.plugin, state.as_deref(), rate, CHAIN_BLOCK, 2, true);
            let slot = new.map(|n| {
                let mut slot = PluginSlot::holding(ins.plugin.clone(), 2, n.plugin);
                apply_values(&mut slot, ins, |_, v| v);
                slot
            });
            Fx { ins: ins.clone(), slot }
        };
        Chain { list: inserts.iter().map(make).collect(), buf: vec![vec![0.0; CHAIN_BLOCK]; 2], rate, bpm, pos: 0 }
    }

    /// The effects switched on that could not be made here (sound passes through them).
    pub fn missing(&self) -> usize {
        self.list.iter().filter(|f| f.on() && f.slot.is_none()).count()
    }

    /// Forgets the sound so far; one that failed is tried again.
    pub fn reset(&mut self) {
        for slot in self.list.iter_mut().filter_map(|f| f.slot.as_mut()) {
            slot.plugin.reset();
            slot.failed = false;
        }
    }

    /// The delay of the effects switched on, in frames.
    pub fn latency(&self) -> usize {
        self.list.iter().filter(|f| f.on()).filter_map(|f| f.slot.as_ref()).map(|s| s.plugin.latency()).sum()
    }

    /// The song position, in frames, the next sound is at.
    pub fn seek(&mut self, pos: u64) {
        self.pos = i64::try_from(pos).unwrap_or(0);
    }

    /// `io` (stereo, interleaved) through the effects, in place.
    pub fn process(&mut self, io: &mut [f32]) {
        for part in io.chunks_mut(CHAIN_BLOCK * 2) {
            let n = part.len() / 2;
            for (i, f) in part.as_chunks::<2>().0.iter().enumerate() {
                for (c, x) in self.buf.iter_mut().zip(f) {
                    if let Some(d) = c.get_mut(i) {
                        *d = *x;
                    }
                }
            }
            let seconds = self.pos as f64 / f64::from(self.rate.max(1.0));
            let quarters = seconds * self.bpm / 60.0;
            let bar = (quarters / 4.0).floor();
            let t = Transport {
                playing: true,
                tempo: self.bpm,
                numerator: 4,
                denominator: 4,
                samples: self.pos,
                seconds,
                quarters,
                bar_start: bar * 4.0,
                bar: bar as i64,
                ..Transport::default()
            };
            for f in self.list.iter_mut().filter(|f| f.on()) {
                if let Some(slot) = f.slot.as_mut().filter(|s| !s.failed) {
                    slot.plugin.set_transport(&t);
                    slot.plugin.process(&mut self.buf, n);
                    contain_failure(slot, &mut self.buf, n);
                    slot.plugin.idle();
                }
            }
            for (i, f) in part.as_chunks_mut::<2>().0.iter_mut().enumerate() {
                for (c, x) in self.buf.iter().zip(f) {
                    *x = c.get(i).copied().unwrap_or(0.0);
                }
            }
            self.pos = self.pos.saturating_add(n as i64);
        }
    }
}

impl Fx {
    fn on(&self) -> bool {
        self.ins.active && !self.ins.bypass
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::MixEngine;
    use soundcraft_model::{ChannelFormat, Clip, Session, SourceAudio, SourceId, TrackKind};
    use std::sync::Arc;

    fn insert(plugin: &str, params: &[(&str, f32)]) -> Insert {
        let mut i = Insert::new(plugin);
        i.params.extend(params.iter().map(|(k, v)| ((*k).to_string(), *v)));
        i
    }

    /// Three seconds of a sine that swells, through `chain` on main, main's fader at `db`.
    fn song(chain: &[Option<Insert>], db: f32) -> Session {
        let mut s = Session::default();
        s.edit.click = false;
        let t = s.add_track(TrackKind::Audio, ChannelFormat::Mono, None);
        let wave = (0..144_000).map(|i| (i as f32 * 0.05).sin() * (0.1 + 0.8 * i as f32 / 144_000.0)).collect();
        s.pool.insert(SourceId(7), Arc::new(SourceAudio::new(craft_audio::AudioBuffer { sample_rate: 48_000, channels: vec![wave] })));
        let id = s.new_clip_id();
        s.track_mut(t).unwrap().playlist_mut().unwrap().clips.push(Clip::audio(id, "x", SourceId(7), 0, 0, 144_000));
        let m = s.add_track(TrackKind::Master, ChannelFormat::Stereo, None);
        let m = s.track_mut(m).unwrap();
        for (slot, c) in m.mixer.inserts.iter_mut().zip(chain) {
            slot.clone_from(c);
        }
        m.mixer.volume_db = db;
        s
    }

    /// What `s` plays, and what is captured of it (interleaved), in blocks of `block`.
    fn play(s: &Session, block: usize) -> (Vec<f32>, Vec<f32>) {
        let mut e = MixEngine::new(48_000.0, 1024);
        e.capturing = true;
        let (mut heard, mut kept) = (Vec::new(), Vec::new());
        let mut out = vec![vec![0.0; 1024]; 2];
        let mut pos = 0;
        while pos < 96_000 {
            e.render(s, pos, block, &mut out);
            for i in 0..block {
                heard.extend([out[0][i], out[1][i]]);
                kept.extend([e.captured()[0][i], e.captured()[1][i]]);
            }
            pos += block as i64;
        }
        (heard, kept)
    }

    fn far(a: &[f32], b: &[f32]) -> f32 {
        a.iter().zip(b).map(|(x, y)| (x - y).abs()).fold(0.0, f32::max)
    }

    #[test]
    fn the_section_starts_at_a_mark_or_at_the_brick() {
        let (gain, brick) = (insert("trim", &[]), insert("tg-brick", &[]));
        let mut marked = gain.clone();
        mark(&mut marked, true);
        let at = |v: &[&Insert]| starts_at(&v.iter().map(|i| Some((*i).clone())).chain([None]).collect::<Vec<_>>());
        assert_eq!(at(&[&gain, &gain]), 3, "none");
        assert_eq!(at(&[&gain, &brick, &gain]), 1, "what follows the brick is mastering");
        assert_eq!(at(&[&gain, &marked, &brick]), 1);
        assert!(same(&gain, &marked) && gain != marked);
        assert!(!same(&gain, &brick));
        mark(&mut marked, false);
        assert_eq!(gain, marked);
    }

    /// What is captured is the sound at the divider: the inserts in it, the mastering not.
    #[test]
    fn the_capture_is_the_sound_at_the_divider() {
        let first = insert("trim", &[("gain", 3.0)]);
        let brick = insert("tg-brick", &[("amount", 0.8)]);
        let (dry, all) = play(&song(&[Some(first.clone())], -2.0), 500);
        assert_eq!(dry, all, "no mastering: what is heard");
        let (heard, kept) = play(&song(&[Some(first.clone()), Some(brick.clone())], -2.0), 500);
        assert!(far(&heard, &kept) > 0.01, "the brick works");
        assert_eq!(kept, dry, "and is not in the capture");
        // A marked effect likewise, before the brick.
        let mut second = insert("trim", &[("gain", -4.0)]);
        mark(&mut second, true);
        let (_, kept) = play(&song(&[Some(first), Some(second), Some(brick)], -2.0), 333);
        assert!(far(&kept, &dry) < 1e-6);
    }

    /// The capture through the same effects on their own is what was heard (the fader after them).
    #[test]
    fn the_capture_through_the_chain_is_what_was_heard() {
        let brick = insert("tg-brick", &[("amount", 0.8), ("character", 0.3)]);
        let (heard, mut kept) = play(&song(&[None, Some(brick.clone())], 0.0), 480);
        let mut chain = Chain::new(48_000, 120.0, &[brick]);
        assert!(chain.latency() > 0);
        chain.process(&mut kept);
        assert!(far(&heard, &kept) < 1e-4, "{}", far(&heard, &kept));
    }

    /// tg-match, a reference analysed into it, is mastering where it sits; and the export (the
    /// capture through the chain, in the chain's own blocks) is the live playback sample for
    /// sample, each as late as the chain reports: the correction's filter and the brick's
    /// lookahead. So is the correction itself: the capture, as late as tg-match alone reports,
    /// against what it made of it.
    #[test]
    fn a_match_exports_as_it_plays_at_the_delay_it_reports() {
        use soundcraft_dsp::plugins::matching::{self, Side, profile::Profile};
        // A reference brighter and louder than the mix, from 60 Hz up.
        let shape = |tilt: f32| std::array::from_fn(|i| if i >= 12 { -40.0 + tilt * i as f32 } else { matching::profile::NO_DATA });
        let reference = Profile { bands: shape(0.1), lufs: -12.0, side_db: -9.0, secs: 30.0 };
        let mix = Profile { bands: shape(0.0), lufs: -15.0, side_db: -12.0, secs: 30.0 };
        let mut stored = matching::stored(Side::Reference, &reference);
        stored.extend(matching::stored(Side::Mix, &mix));
        let matched = insert("tg-match", &stored);
        let brick = insert("tg-brick", &[("amount", 0.6)]);
        let chain = [Some(insert("trim", &[("gain", -3.0)])), Some(matched.clone()), Some(brick.clone())];
        assert_eq!(starts_at(&chain), 1, "mastering from tg-match on");
        let live = song(&chain, 0.0);
        let (heard, kept) = play(&live, 333);
        let mut export = Chain::new(48_000, 120.0, &[matched.clone(), brick]);
        let late = export.latency();
        let mut e = MixEngine::new(48_000.0, 1024);
        e.render(&live, 0, 64, &mut vec![vec![0.0; 1024]; 2]);
        assert_eq!(e.main_latency(&live), late, "what playback is told is what the export is");
        let mut out = kept.clone();
        export.process(&mut out);
        assert!(far(&heard, &out) < 1e-4, "{}", far(&heard, &out));
        assert!(far(&heard, &kept) > 0.01, "and the match works");
        // The correction alone: the capture's own shape at its delay (a steady tone keeps its
        // form through a linear-phase filter, and is nowhere else in time).
        let mut alone = Chain::new(48_000, 120.0, std::slice::from_ref(&matched));
        let delay = alone.latency();
        assert!(delay > 0 && delay < late);
        let mut out = kept.clone();
        alone.process(&mut out);
        // (The tone's level rises slowly: the gain is read where it has settled, as a ratio of
        // sums over whole cycles, and must be the same at two places.)
        let gain = |at: usize| {
            let power = |x: &[f32]| x.iter().map(|v| f64::from(*v).powi(2)).sum::<f64>();
            (power(&out[(at + delay) * 2..(at + delay + 4000) * 2]) / power(&kept[at * 2..(at + 4000) * 2])).sqrt()
        };
        let (a, b) = (gain(30_000), gain(70_000));
        assert!((a / b - 1.0).abs() < 1e-3 && (a - 1.0).abs() > 0.05, "{a} {b}");
        let pairs = kept.iter().zip(&out[delay * 2..]).skip(60_000).take(40_000);
        let shifted = pairs.map(|(x, y)| (f64::from(*x) * a - f64::from(*y)).abs()).fold(0.0, f64::max);
        assert!(shifted < 2e-3, "the capture, scaled, at the reported delay: {shifted}");
    }

    /// The same section on main of a session fed the capture is what was heard, too.
    #[test]
    fn the_capture_fed_to_main_is_what_was_heard() {
        let brick = insert("tg-brick", &[("amount", 0.8)]);
        let (heard, kept) = play(&song(&[Some(brick.clone())], 0.0), 480);
        let mut s = song(&[Some(brick)], 0.0);
        s.tracks.retain(|t| t.kind == TrackKind::Master);
        let mut e = MixEngine::new(48_000.0, 1024);
        e.feed = Some(vec![vec![0.0; 1024]; 2]);
        let mut out = vec![vec![0.0; 1024]; 2];
        let mut got = Vec::new();
        for (k, part) in kept.chunks(960).enumerate() {
            for (i, f) in part.as_chunks::<2>().0.iter().enumerate() {
                let feed = e.feed.as_mut().unwrap();
                (feed[0][i], feed[1][i]) = (f[0], f[1]);
            }
            e.render(&s, k as i64 * 480, 480, &mut out);
            got.extend((0..480).flat_map(|i| [out[0][i], out[1][i]]));
        }
        assert!(e.main_latency(&s) > 0);
        assert!(far(&heard, &got) < 1e-4, "{}", far(&heard, &got));
    }

    /// One switched off does nothing; one that is not here passes sound and says so.
    #[test]
    fn what_is_off_or_missing_passes_sound() {
        let mut brick = insert("tg-brick", &[("amount", 1.0)]);
        brick.bypass = true;
        let mut chain = Chain::new(48_000, 120.0, &[insert("trim", &[("gain", 6.0)]), brick, insert("clap:not-here", &[])]);
        assert_eq!((chain.latency(), chain.missing()), (0, 1));
        let mut io = vec![0.25; 4000];
        chain.reset();
        chain.process(&mut io);
        assert!(io.iter().all(|x| (x - 0.25 * 1.995_262).abs() < 1e-4));
    }
}
