//! tangents fork: tg-duck's triggers. A tg-duck insert ducks its strip when its source track
//! plays a note; nothing listens to audio. Each block, before the insert runs, the source's
//! notes are scheduled a second time, silently, into the insert: the same clips, drum
//! variation, mutes, swing, pattern passes and stops as the source's own instrument gets, but a
//! lookahead ([`LOOKAHEAD_MS`]) further on, so the insert knows each hit before it sounds and can
//! start to duck ahead of it with no latency. Live MIDI the source plays arrives when it does.
//!
//! The shadow schedule covers each timeline sample once: from where the last block's reached to
//! the lookahead past this block's end, round the loop when the transport loops. A jump (a seek,
//! a start) drops what the insert was told and starts again from the block. Stopped, only live
//! input ducks. The first [`FEEDS`] tg-duck inserts of a strip that run (active, not bypassed) are
//! fed, in insert order; the rest stay still.
//!
//! A muted source still ducks: a track's mute, solo elsewhere and its drum rows' mutes silence
//! what it plays, not its schedule, so a muted kick can drive the pump unheard (a "ghost
//! kick"). Stopped (`stops`) or inactive tracks strike nothing, and so duck nothing.

use super::live_midi::{LiveNotes, midi_thru};
use super::live_targets::Listen;
use super::midi::{Sounding, schedule_notes};
use super::stops::Phase;
use super::strip::{Block, LiveInput, Notes, PluginSlot};
use soundcraft_dsp::plugins::duck::{DUCK_INFO, LOOKAHEAD_MS};
use soundcraft_dsp::{Plugin, PluginInfo};
use soundcraft_model::{Session, Track, TrackKind};
use soundcraft_time::Samples;

/// tg-duck inserts fed per strip.
pub(crate) const FEEDS: usize = soundcraft_dsp::plugins::duck::FED_PER_CHANNEL;

/// One tg-duck insert's shadow of its source: where the schedule has reached, and the notes'
/// bookkeeping (allocated once, with the strip).
pub(crate) struct Feed {
    slot: usize,
    source: u64,
    next: Option<Samples>,
    held: Vec<u8>,
    sounding: Sounding,
    live: LiveNotes,
    var_on: bool,
    offs: Vec<(Samples, u8)>,
    src: Vec<super::variance::SrcHit>,
}

impl Feed {
    pub(crate) fn new() -> Feed {
        Feed {
            slot: usize::MAX,
            source: 0,
            next: None,
            held: Vec::with_capacity(128),
            sounding: Sounding::default(),
            live: LiveNotes::default(),
            var_on: false,
            offs: Vec::with_capacity(super::variance::OFFS),
            src: Vec::with_capacity(super::BAR_HITS),
        }
    }

    fn restart(&mut self) {
        self.next = None;
        self.held.clear();
        self.sounding.clear();
        self.var_on = false;
        self.offs.clear();
    }
}

/// Hands the note-ons a schedule makes to the insert, `shift` frames later (where the piece of
/// the window starts in the block); everything else is dropped.
struct Fwd<'a> {
    inner: &'a mut dyn Plugin,
    shift: usize,
    /// The insert is an instrument keyed by the source (tg-noise): hits go to `key_on`, never to
    /// `note_on` (its own played notes).
    key: bool,
}

impl Plugin for Fwd<'_> {
    fn info(&self) -> &'static PluginInfo {
        &DUCK_INFO
    }
    fn prepare(&mut self, _sample_rate: f32, _max_block: usize, _channels: usize) {}
    fn reset(&mut self) {}
    fn set_param(&mut self, _id: &str, _value: f32) -> bool {
        false
    }
    fn param(&self, _id: &str) -> Option<f32> {
        None
    }
    fn process(&mut self, _io: &mut [Vec<f32>], _frames: usize) {}
    fn note_on(&mut self, offset: usize, note: u8, velocity: u8) {
        let at = offset.saturating_add(self.shift);
        if self.key {
            self.inner.key_on(at, note, velocity);
        } else {
            self.inner.note_on(at, note, velocity);
        }
    }
    fn note_on_variant(&mut self, offset: usize, note: u8, velocity: u8, _variant: u8) {
        self.note_on(offset, note, velocity);
    }
}

fn is_duck(slot: Option<&Option<PluginSlot>>) -> bool {
    slot.and_then(Option::as_ref).is_some_and(|p| p.plugin.info().id == DUCK_INFO.id)
}

/// Frees the feeds whose insert is no longer a tg-duck (call before the inserts run).
/// The strip's inserts were put in another order (`to`: where each old slot went): each feed
/// follows its tg-duck.
pub(crate) fn moved(feeds: &mut [Feed; FEEDS], to: &[usize]) {
    for f in feeds.iter_mut() {
        if let Some(&k) = to.get(f.slot) {
            f.slot = k;
        }
    }
}

pub(crate) fn release(feeds: &mut [Feed; FEEDS], plugins: &[Option<PluginSlot>]) {
    for f in feeds.iter_mut() {
        if f.slot != usize::MAX && !is_duck(plugins.get(f.slot)) {
            f.slot = usize::MAX;
        }
    }
}

/// Feeds the track's instrument, one that wants a key (tg-noise: `source` and `note` as
/// tg-duck's), the hits of its source: as `feed_one`, but through `key_on`, so they can never be
/// taken for the instrument's own notes. Call after its parameters are set and before it
/// processes; `slot` is the instrument's, `i` its slot number.
pub(crate) fn feed_key(s: &Session, t: &Track, i: usize, slot: &mut PluginSlot, feeds: &mut [Feed; FEEDS], live: &LiveInput<'_>, blk: Block) {
    if slot.plugin.wants_key() {
        feed(s, t, (i, 0, true), slot, feeds, live, blk);
    }
}

/// Feeds tg-duck insert `i` of track `t`, the `rank`th of the strip's that run (from 0), the
/// triggers of the block `blk` (call after its parameters are set and before it processes).
/// From the [`FEEDS`]th on, nothing.
#[allow(clippy::too_many_arguments)]
pub(crate) fn feed_one(
    s: &Session,
    t: &Track,
    i: usize,
    rank: usize,
    slot: &mut PluginSlot,
    feeds: &mut [Feed; FEEDS],
    live: &LiveInput<'_>,
    blk: Block,
) {
    feed(s, t, (i, rank, false), slot, feeds, live, blk);
}

fn feed(s: &Session, t: &Track, (i, rank, key): (usize, usize, bool), slot: &mut PluginSlot, feeds: &mut [Feed; FEEDS], live: &LiveInput<'_>, blk: Block) {
    let reset = |p: &mut dyn Plugin| if key { p.key_reset() } else { p.all_notes_off() };
    let Some(f) = feeds.get_mut(rank) else { return };
    if f.slot != i {
        // Another insert now (inserts moved, one went or came): start afresh.
        f.slot = i;
        f.source = u64::MAX;
    }
    let id = slot.plugin.param("source").unwrap_or(0.0).round().max(0.0) as u64;
    let src = (id != 0 && id != t.id.0)
        .then(|| s.tracks.iter().find(|x| x.id.0 == id && matches!(x.kind, TrackKind::Instrument | TrackKind::Midi) && !x.inactive))
        .flatten();
    if id != f.source {
        f.source = id;
        f.restart();
        reset(slot.plugin.as_mut());
    }
    let Some(src) = src else { return };
    if live.monitor_only {
        f.next = None;
    } else {
        shadow(s, src, slot.plugin.as_mut(), f, live, blk, key);
    }
    // Live input the source plays: when it arrives.
    if midi_thru(src) {
        let input = Listen::of(src, live.targets);
        for e in live.midi {
            if e.status & 0xF0 == 0x90 && e.data2 & 0x7F > 0 && input.accepts(live.ports.and_then(|p| p.name(e.port)), e.channel()) {
                let at = usize::try_from(e.offset).unwrap_or(0).min(blk.frames.saturating_sub(1));
                if key {
                    slot.plugin.key_on(at, e.data1 & 0x7F, e.data2 & 0x7F);
                } else {
                    slot.plugin.note_on(at, e.data1 & 0x7F, e.data2 & 0x7F);
                }
            }
        }
    }
}

/// The window of timeline the insert is told about this block, in up to two pieces (round the
/// loop): each its timeline start, length, and where it falls after the block's start (frames
/// of play).
fn window(next: Option<Samples>, blk: Block, ahead: Samples, looped: Option<(Samples, Samples)>) -> ([(Samples, usize, Samples); 2], usize) {
    let pos = blk.pos;
    let end_play = blk.frames as i64 + ahead;
    // Where the window starts, in frames of play after `pos`.
    let from = match next {
        Some(n) => {
            let d = match looped {
                Some((a, b)) if n < pos && n >= a && pos + blk.frames as i64 <= b => n - a + (b - pos),
                _ => n - pos,
            };
            if (0..=end_play).contains(&d) { d } else { 0 }
        }
        None => 0,
    };
    let mut out = [(0, 0, 0); 2];
    let mut k = 0;
    let mut d = from;
    while d < end_play && k < 2 {
        let at = pos + d;
        let (at, room) = match looped {
            Some((a, b)) if b > a && at >= b => {
                let at = a + (at - b).rem_euclid(b - a);
                (at, b - at)
            }
            Some((_, b)) if at < b => (at, b - at),
            _ => (at, i64::MAX),
        };
        let n = (end_play - d).min(room);
        out[k] = (at, usize::try_from(n).unwrap_or(0), d);
        k += 1;
        d += n;
    }
    (out, k)
}

fn shadow(s: &Session, src: &Track, plugin: &mut dyn Plugin, f: &mut Feed, live: &LiveInput<'_>, blk: Block, key: bool) {
    let ahead = (f64::from(LOOKAHEAD_MS) * s.sample_rate.as_f64() / 1000.0).round() as i64;
    let looped = live.looped.filter(|(a, b)| b > a && blk.pos >= *a && blk.pos < *b);
    let (pieces, n) = window(f.next, blk, ahead, looped);
    if n == 0 || pieces[0].2 == 0 {
        // A start or a jump: what the insert was told no longer holds.
        f.restart();
        if key {
            plugin.key_reset();
        } else {
            plugin.all_notes_off();
        }
    }
    for &(at, len, d) in pieces.iter().take(n) {
        if len == 0 {
            continue;
        }
        piece(s, src, plugin, f, live, (at, len, d), blk.pos, key);
        f.next = Some(at.saturating_add(len as i64));
    }
}

#[allow(clippy::too_many_arguments)]
fn piece(s: &Session, t: &Track, plugin: &mut dyn Plugin, f: &mut Feed, live: &LiveInput<'_>, (pos, frames, d): (Samples, usize, Samples), at_block: Samples, key: bool) {
    // The source's gate, without its side effects: a stopped or armed track strikes nothing.
    // (An armed track's first hits on the bar it comes in on are not anticipated.)
    let running = live.free_clock.is_some();
    let origin = match live.stops.map(|x| x.phase(t.id)) {
        Some(Phase::Stopped) => return,
        Some(Phase::Armed) if running => return,
        Some(Phase::Landed { origin, ahead }) if running => Some((origin, ahead)),
        _ => None,
    };
    // (Past a region's end the clock goes back with the timeline, see `MixEngine::region_back`.)
    let clock = live.free_clock.map(|c| c.saturating_add(if live.region { pos - at_block } else { d }));
    let at = LiveInput { free_clock: clock, ..*live };
    // Row mutes silence the source, not its schedule (see the module text).
    let muted = 0;
    let swing = live.swing.map_or(0.0, |sw| f64::from(sw.amount_for(t.id)));
    let passes = live.free_run.and_then(|fr| fr.passes(t.id)).map(|(n, ticks)| {
        let len = s.tempo.tick_to_samples(ticks, s.sample_rate);
        let k = clock.map_or(0, |c| super::free_run::pass_at(c, pos, len));
        let k = k - origin.map_or(0, |(_, ahead)| super::free_run::pass_at(ahead, 0, len));
        (k.rem_euclid(i64::from(n.max(1))), ticks)
    });
    let mut fwd = Fwd { inner: plugin, shift: usize::try_from(d).unwrap_or(0), key };
    let var = live.variance.and_then(|v| v.get(t.id));
    let mut state = super::variance::State { held: &mut f.held, sounding: &mut f.sounding, offs: &mut f.offs, src: &mut f.src };
    super::variance::switch(&mut state, (&mut f.var_on, var.is_some()), false, &f.live, &mut fwd);
    if let Some(kit) = var {
        let notes = Notes { muted, swing, from: 0, passes };
        super::variance::schedule(s, t, (pos, frames), &mut fwd, state, &at, kit, (notes, origin));
    } else {
        schedule_notes(
            s,
            t,
            pos,
            frames,
            &mut fwd,
            (&mut f.held, &mut f.sounding),
            &mut f.live,
            (false, muted, swing, None, 0),
            passes,
            (Samples::MIN, Samples::MAX, live.note_index),
            live.mods.track(t.id),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_window_runs_on_from_where_it_reached_and_round_the_loop() {
        let blk = |pos, frames| Block { pos, frames, any_solo: false };
        // A start: the block and the lookahead.
        let (p, n) = window(None, blk(1000, 256), 100, None);
        assert_eq!((n, p[0]), (1, (1000, 356, 0)));
        // Going on: from where it reached.
        let (p, n) = window(Some(1356), blk(1256, 256), 100, None);
        assert_eq!((n, p[0]), (1, (1356, 256, 100)));
        // Round a loop of 0..2000: the end of the loop, then its start.
        let (p, n) = window(Some(1900), blk(1800, 200), 100, Some((0, 2000)));
        assert_eq!((n, p[0], p[1]), (2, (1900, 100, 100), (0, 100, 200)));
        // After the wrap it goes on from there.
        let (p, n) = window(Some(100), blk(0, 200), 100, Some((0, 2000)));
        assert_eq!((n, p[0]), (1, (100, 200, 100)));
    }
}
