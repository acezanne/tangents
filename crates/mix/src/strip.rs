use super::automation::{Level, apply_gain, transport_at, volume_level};
use super::clips::{ClipFx, Speed, clip_fx_params, render_clip_at};
use super::drum_chains::{ChainB, Pair};
use super::instances::{INSTRUMENT_SLOT, PluginFailures, PreparedInstance, create_instance_for, is_third_party};
use super::instrument_automation::{INSTRUMENT_LANE_SLOT, apply_unmapped};
use super::live_midi::{LiveMidi, LiveNotes, MidiPorts, midi_thru};
use super::midi::{chase_controllers, schedule_notes};
use super::pan::{PanSpec, apply_matrix, build_matrix, identity_matrix};
use super::routing::solo_muted;
use super::send_automation::SignalAge;
use super::{
    AutoParam, BusId, ChannelFormat, MAX_CHANNELS, PanLaw, Plugin, Range, Route, Samples, Session, SourceAudio, Track, TrackId, TrackKind, Transport,
    db_to_gain,
};
use std::collections::HashMap;
use std::sync::Arc;

/// A bus: its format and one buffer per channel.
pub(crate) struct BusBuf {
    pub(crate) fmt: ChannelFormat,
    pub(crate) buf: Vec<Vec<f32>>,
    /// Age shared by the routed contributions in this block, or Mixed when they differ.
    pub(crate) age: SignalAge,
}

pub(crate) struct PluginSlot {
    pub(crate) id: String,
    /// Channel count the plugin was prepared for.
    pub(crate) ch: usize,
    pub(crate) plugin: Box<dyn Plugin>,
    /// Last values pushed to the plugin, in the insert's parameter-map order.
    applied: Vec<f32>,
    /// The stored parameters `applied` is for, in the same order (tangents fork): one that is
    /// no longer stored is put back to its default (see `apply_values`).
    keys: Vec<String>,
    /// What a hosted plugin itself had for each of `keys` before the stored value went over it
    /// (tangents fork; its state's, a preset's): what it goes back to when that is undone.
    own: Vec<Option<f32>>,
    /// Scratch for `apply_params`: indexes of the track's automation lanes for this slot, kept
    /// so the audio thread reuses its allocation.
    lanes: Vec<usize>,
    /// Instrument lanes on parameters missing from the stored map: (lane index, value bits) last
    /// sent (tangents fork, see `instrument_automation`).
    pub(crate) unmapped: Vec<(usize, u32)>,
    /// Modulated parameters missing from the stored map: the values last sent, in the order the
    /// slot's targets come (tangents fork, see `modulation`).
    pub(crate) modded: Vec<f32>,
    /// A contraption's shadows of the tracks its knocks are on (tangents fork, see `strikes`).
    pub(crate) knocks: Vec<super::duck::Feed>,
    pub(crate) failed: bool,
    /// A failed plugin is retried once on the next reset; a second failure keeps it out for the
    /// rest of the session, so a plugin that always fails stops oscillating the track's latency
    /// (and the compensation reallocations that go with it) on every stop or seek (#919).
    pub(crate) retried: bool,
}

impl PluginSlot {
    /// `plugin`, prepared for `ch` channels, nothing sent to it yet.
    pub(crate) fn holding(id: String, ch: usize, plugin: Box<dyn Plugin>) -> Self {
        Self { id, ch, knocks: super::strikes::feeds_for(plugin.as_ref()), plugin, applied: Vec::new(), keys: Vec::new(), own: Vec::new(), lanes: Vec::new(), unmapped: Vec::new(), modded: Vec::new(), failed: false, retried: false }
    }
}

pub(crate) struct Strip {
    pub(crate) buf: Vec<Vec<f32>>,
    /// Pre-fader copy for pre-fader sends; while tg-basics' send path feeds the sends (tangents
    /// fork, see `send_fx`), their feed whichever its tap.
    pub(crate) pre: Vec<Vec<f32>>,
    /// The send path feeds the sends from `pre` this block (tangents fork, see `send_fx`), the
    /// level it last applied there (NaN: none yet) and its send instance's compressor.
    pub(crate) send_fed: bool,
    pub(crate) send_gain: f32,
    pub(crate) send_reading: Option<soundcraft_dsp::BasicsReading>,
    pub(crate) scratch: Vec<f32>,
    pub(crate) plugins: Vec<Option<PluginSlot>>,
    pub(crate) instrument: Option<PluginSlot>,
    /// The pool audio handed to the instrument with `set_sample` (sample-playing instruments).
    pub(crate) sample: Option<Arc<SourceAudio>>,
    /// MIDI notes currently sounding on the instrument (pitch), for note-offs at stops/seek.
    pub(crate) held: Vec<u8>,
    /// What each written clip note sounds at (tangents fork, see `pitch_maps`).
    pub(crate) sounding: super::midi::Sounding,
    /// Notes held by live MIDI input.
    pub(crate) live: LiveNotes,
    /// The instrument's next block starts somewhere new: send it the controllers in effect there.
    pub(crate) chase: bool,
    /// Live controllers moved the instrument and were let go: the next block sends it the clips'
    /// controllers again, without striking the notes already sounding (that is `chase`).
    pub(crate) restore_controllers: bool,
    /// The last block played the clips: stopped monitoring has their sustain pedal to let go of.
    pub(crate) clips_played: bool,
    /// The part window the last block played (tangents fork, see `free_run`): when it changes,
    /// what sounds ends.
    pub(crate) part: Option<super::PartWindow>,
    pub(crate) muted: bool,
    pub(crate) gr: f32,
    /// The first readings of tangents' own inserts (on a split drum track chain a's), from the
    /// last block.
    pub(crate) read: super::meter::Readings,
    /// The levels along its effects in the last block (tangents fork).
    pub(crate) stages: super::meter::Stages,
    /// A drum track's chain b while a row is on it (tangents fork, see `drum_chains`).
    pub(crate) chain_b: Option<Box<super::drum_chains::ChainB>>,
    /// Clip notes that sounded on over a loop wrap (tangents fork): how many samples each has
    /// left and its pitch. Allocated once, here.
    pub(crate) carry: Vec<(Samples, u8)>,
    /// The loop has just wrapped: the instrument gets the clips' controllers at the start.
    pub(crate) wrapped: bool,
    /// What the track's moving device parameters last sent (tangents fork, see `device_out`).
    pub(crate) device: super::device_out::Sent,
    /// tg-duck inserts' shadows of their sources (tangents fork, see `duck`).
    pub(crate) ducks: [super::duck::Feed; super::duck::FEEDS],
    /// The instrument's shadow of its key source (tg-noise, see `duck::feed_key`).
    pub(crate) key_feed: [super::duck::Feed; super::duck::FEEDS],
    /// What strikes the contraptions among the inserts (tangents fork, see `strikes`).
    pub(crate) strikes: super::strikes::Strikes,
    /// A drum variation (tangents fork, see `variance`): whether it played last block, its
    /// note-offs to come, and room for a bar's written hits (both allocated once, here).
    pub(crate) var_on: bool,
    pub(crate) var_offs: Vec<(Samples, u8)>,
    pub(crate) var_src: Vec<super::variance::SrcHit>,
    /// Per-clip effect chains (Clip Effects) and a scratch buffer to render clips into.
    pub(crate) clip_fx: HashMap<u64, ClipFx>,
    clipbuf: Vec<Vec<f32>>,
    /// Total latency of the active inserts (samples).
    pub(crate) latency: usize,
    /// Sample ages of the selected send taps after their actual applied alignment.
    pub(crate) send_pre_age: SignalAge,
    pub(crate) send_post_age: SignalAge,
    /// Delay compensation: align this strip with the slowest one (post- and pre-fader paths),
    /// plus extra delay for direct-to-main outputs so they line up with aux returns.
    pub(crate) align: DelayLine,
    pub(crate) align_pre: DelayLine,
    pub(crate) out_extra: DelayLine,
    pub(crate) outbuf: Vec<Vec<f32>>,
    pub(crate) failures: PluginFailures,
    /// The track's stop fade (tangents fork, see `stops`), and whether its instrument's notes
    /// were ended by a stop (they are not struck again until it plays).
    pub(crate) fade: super::stops::Fade,
    pub(crate) stopped: bool,
    /// An audio track's last block, so a jump to a new layout is smoothed (tangents fork, see
    /// `jumps`).
    pub(crate) jumps: super::jumps::Jumps,
    /// The track's gain at the last sample (tangents fork, see `gain`; NaN: none yet).
    pub(crate) gain: f32,
}

/// Most latency delay compensation handles: 2^20 samples, about 22 s at 48 kHz. A strip reports
/// at most this, whatever its plugins claim, so a bogus value can't stall offline renders.
pub(crate) const MAX_LATENCY: usize = 1 << 20;

/// A multichannel delay line (samples). The rings only grow (keeping their contents), so a delay
/// change in the callback moves the read offset instead of reallocating and zeroing.
#[derive(Default)]
pub(crate) struct DelayLine {
    pub(crate) bufs: Vec<Vec<f32>>,
    /// Write position in the rings.
    idx: usize,
    /// Current delay (samples).
    pub(crate) len: usize,
}

impl DelayLine {
    pub(crate) fn set(&mut self, len: usize, ch: usize) {
        let len = len.min(MAX_LATENCY);
        self.len = len;
        let cap = self.bufs.first().map_or(0, Vec::len);
        if self.bufs.len() != ch {
            self.bufs.resize_with(ch, || vec![0.0; cap]);
        }
        let need = if len == 0 { 0 } else { len + 1 };
        if need > cap {
            let new_cap = need.next_power_of_two().min(MAX_LATENCY + 1);
            let start = self.idx.min(cap);
            for ring in &mut self.bufs {
                let mut grown = Vec::with_capacity(new_cap);
                grown.extend_from_slice(ring.get(start..).unwrap_or(&[]));
                grown.extend_from_slice(ring.get(..start).unwrap_or(&[]));
                grown.resize(new_cap, 0.0);
                *ring = grown;
            }
            self.idx = cap;
        }
    }
    pub(crate) fn process(&mut self, io: &mut [Vec<f32>], frames: usize) {
        if self.len == 0 {
            return;
        }
        let start = self.idx;
        let mut end = start;
        for (c, ch) in io.iter_mut().enumerate() {
            let Some(ring) = self.bufs.get_mut(c) else { continue };
            let cap = ring.len();
            if cap <= self.len {
                continue;
            }
            let mut i = start % cap;
            for x in ch.iter_mut().take(frames) {
                if let Some(w) = ring.get_mut(i) {
                    *w = *x;
                }
                if let Some(r) = ring.get((i + cap - self.len) % cap) {
                    *x = *r;
                }
                i += 1;
                if i >= cap {
                    i = 0;
                }
            }
            end = i;
        }
        self.idx = end;
    }
    pub(crate) fn clear(&mut self) {
        self.bufs.iter_mut().for_each(|b| b.fill(0.0));
    }
}

impl Strip {
    pub(crate) fn new() -> Self {
        Strip {
            buf: Vec::new(),
            pre: Vec::new(),
            send_fed: false,
            send_gain: f32::NAN,
            send_reading: None,
            scratch: Vec::new(),
            plugins: Vec::new(),
            instrument: None,
            sample: None,
            held: Vec::new(),
            sounding: super::midi::Sounding::default(),
            live: LiveNotes::default(),
            chase: true,
            restore_controllers: false,
            clips_played: false,
            part: None,
            muted: false,
            gr: 0.0,
            read: super::meter::Readings::default(),
            stages: super::meter::Stages::default(),
            chain_b: None,
            carry: Vec::with_capacity(128),
            wrapped: false,
            ducks: [super::duck::Feed::new(), super::duck::Feed::new()],
            key_feed: [super::duck::Feed::new(), super::duck::Feed::new()],
            strikes: super::strikes::Strikes::new(),
            device: super::device_out::Sent::new(),
            var_on: false,
            var_offs: Vec::with_capacity(super::variance::OFFS),
            var_src: Vec::with_capacity(super::BAR_HITS),
            clip_fx: HashMap::new(),
            clipbuf: Vec::new(),
            latency: 0,
            send_pre_age: SignalAge::Known(0),
            send_post_age: SignalAge::Known(0),
            align: DelayLine::default(),
            align_pre: DelayLine::default(),
            out_extra: DelayLine::default(),
            outbuf: Vec::new(),
            failures: PluginFailures::default(),
            fade: super::stops::Fade::default(),
            stopped: false,
            jumps: super::jumps::Jumps::default(),
            gain: f32::NAN,
        }
    }
}

/// What `sync` needs to fill a slot.
pub(crate) struct SlotCtx<'a> {
    pub(crate) sr: f32,
    pub(crate) mb: usize,
    pub(crate) external: bool,
    /// The engine renders offline: plugins it creates are told so.
    pub(crate) offline: bool,
    pub(crate) adopt: &'a mut HashMap<(TrackId, usize), PreparedInstance>,
    pub(crate) retired: &'a mut Vec<Box<dyn Plugin>>,
}

impl SlotCtx<'_> {
    pub(crate) fn retire(&mut self, slot: Option<PluginSlot>) {
        if let Some(s) = slot {
            self.retired.push(s.plugin);
        }
    }

    /// True when the host handed over a third-party instance for this slot. It replaces whatever
    /// the slot holds, even an instance of the same plugin: the host made it because it no longer
    /// tracks the old one (it was removed and re-added between two renders), and drives its editor.
    /// A built-in device (tangents fork: the host makes those as well, see `slot_specs`) never
    /// replaces a live one of its kind, which keeps its tail: the spare is retired with the
    /// instances nobody claimed.
    pub(crate) fn waiting(&self, t: TrackId, idx: usize, id: &str) -> bool {
        self.external && is_third_party(id) && self.adopt.contains_key(&(t, idx))
    }

    /// A new instance for `ins` on track `t`, slot `idx`, prepared for `ch` channels.
    pub(crate) fn make(&mut self, t: TrackId, idx: usize, ins: &soundcraft_model::Insert, ch: usize) -> Option<PluginSlot> {
        let third = is_third_party(&ins.plugin);
        let handed = if self.external {
            match self.adopt.remove(&(t, idx)) {
                Some(p) if p.id == ins.plugin && p.ch == ch => Some(p.plugin),
                Some(p) => {
                    self.retired.push(p.plugin);
                    None
                }
                None => None,
            }
        } else {
            None
        };
        // A hosted plugin is only ever made by the host. A built-in device the host did not hand
        // over (an engine that renders before its host's first session arrives) is made here.
        let plugin = match handed {
            Some(p) => Some(p),
            None if third && self.external => None,
            None => {
                let state = if third { ins.state_bytes() } else { None };
                create_instance_for(&ins.plugin, state.as_deref(), self.sr, self.mb, ch, self.offline).map(|n| n.plugin)
            }
        }?;
        Some(PluginSlot::holding(ins.plugin.clone(), ch, plugin))
    }
}

/// Source → trim → inserts → (pre-fader copy) → mute/fader for one strip. Independent of other
/// strips except that aux inputs read `busses`, so non-aux strips can run in parallel.
/// Live input routed to monitored tracks.
#[derive(Clone, Copy)]
pub(crate) struct LiveInput<'a> {
    pub(crate) input: &'a [Vec<f32>],
    pub(crate) midi: &'a [LiveMidi],
    pub(crate) ports: Option<&'a MidiPorts>,
    /// Ports whose events were dropped before this block.
    pub(crate) midi_lost: u64,
    pub(crate) monitor_only: bool,
    pub(crate) recording: bool,
    /// Pitches whose clip notes are not struck (tangents fork, see `note_mutes`).
    pub(crate) note_mutes: Option<&'a super::NoteMutes>,
    /// Swing of clip notes, per track (tangents fork, see `swing`).
    pub(crate) swing: Option<&'a super::Swing>,
    /// The tracks' time warps (tangents fork, see `warp`).
    pub(crate) warps: Option<&'a super::Warps>,
    /// Where a block's notes are in dense clips (tangents fork, see `note_index`).
    pub(crate) note_index: Option<&'a super::NoteIndex>,
    /// The overload watchdog (tangents fork, see `watchdog`).
    pub(crate) watchdog: Option<&'a super::Watchdog>,
    /// Which track the app's own MIDI port addresses, channel by channel (tangents fork, see
    /// `live_targets`).
    pub(crate) targets: Option<&'a super::LiveTargets>,
    /// Tracks sent to MIDI devices, tracks kept silent, and when the block is heard (tangents
    /// fork, see `midi_out`).
    pub(crate) midi_out: Option<&'a super::MidiOut>,
    pub(crate) out_ns: Option<f64>,
    pub(crate) sample_rate: f32,
    /// Free-running audio tracks and their clock (tangents fork, see `free_run`).
    pub(crate) free_run: Option<&'a super::FreeRun>,
    pub(crate) free_clock: Option<Samples>,
    pub(crate) free_shift: Samples,
    /// A loop region's wraps (tangents fork, see `MixEngine::region_back`).
    pub(crate) region_back: Samples,
    pub(crate) region: bool,
    /// Time-stretched audio tracks (tangents fork, see `grains`).
    pub(crate) grains: Option<&'a super::Grains>,
    /// Audio loops that keep their pitch (tangents fork, see `stretch`).
    pub(crate) stretches: Option<&'a super::Stretches>,
    /// Tracks stopped or armed to start on the bar (tangents fork, see `stops`).
    pub(crate) stops: Option<&'a super::Stops>,
    /// Instrument tracks re-pitched by the chord field (tangents fork, see `pitch_maps`).
    pub(crate) pitch_maps: Option<super::PitchesAt<'a>>,
    /// Audio clips are silent from here on (tangents fork, an export's tail).
    pub(crate) clips_until: Option<Samples>,
    /// The clips' notes end here, as at a stop (tangents fork, an export cut short).
    pub(crate) notes_until: Option<Samples>,
    /// The transport has stopped and what plays fades out (tangents fork, see `stopping`).
    pub(crate) stopping: Option<super::StopFade>,
    /// Drum tracks playing a variation (tangents fork, see `variance`).
    pub(crate) variance: Option<&'a super::Variance>,
    /// The modulation matrix as evaluated for this piece (tangents fork, see `modulation`).
    pub(crate) mods: super::Mods<'a>,
    /// The loop the transport goes round, if it does (tangents fork, for `duck`).
    pub(crate) looped: Option<(Samples, Samples)>,
}

impl<'a> LiveInput<'a> {
    /// How track `t`'s clip notes play around the grid (tangents fork).
    pub(crate) fn groove(&self, t: super::TrackId) -> super::Groove<'a> {
        super::Groove { swing: self.swing.map_or(0.0, |sw| f64::from(sw.amount_for(t))), warp: self.warps.and_then(|w| w.of(t)) }
    }

    /// Whether the transport runs: not stopped, nor fading out after a stop.
    pub(crate) fn running(&self) -> bool {
        !self.monitor_only && self.stopping.is_none()
    }

    /// Whether the clips' notes have ended at `pos`: at a stop, or where an export is cut short.
    fn notes_over(&self, pos: Samples) -> bool {
        self.stopping.is_some() || self.notes_until.is_some_and(|u| pos >= u)
    }

    /// The free clock running straight on through a loop region's wraps too (see
    /// `MixEngine::region_back`): what waits for a moment (chord and pitch changes) reads it.
    fn straight_clock(&self) -> Option<Samples> {
        self.free_clock.map(|c| c.saturating_add(self.region_back))
    }
}

/// How a block's drum variation plays (tangents fork, see `variance`): the muted pitches,
/// groove, the frame notes start from and a code pattern's pass.
pub(crate) struct Notes<'a> {
    pub(crate) muted: u128,
    pub(crate) groove: super::Groove<'a>,
    pub(crate) from: usize,
    pub(crate) passes: Option<(i64, i64)>,
}

/// The block being rendered: where it starts, its length, and whether any track is soloed.
#[derive(Clone, Copy)]
pub(crate) struct Block {
    pub(crate) pos: Samples,
    pub(crate) frames: usize,
    pub(crate) any_solo: bool,
}

fn zero_buf(buf: &mut [Vec<f32>], frames: usize) {
    for c in buf.iter_mut() {
        c.iter_mut().take(frames).for_each(|x| *x = 0.0);
    }
}

/// Input monitoring: the track hears its hardware input instead of its clips. With no input
/// (`Route::None`) it hears nothing.
fn monitor_input(t: &Track, strip: &mut Strip, live: &LiveInput<'_>, frames: usize) {
    let first = match &t.mixer.input {
        Route::None => return,
        Route::Hardware(h) => {
            h.trim_start_matches("In ").split(['-', ' ']).next().and_then(|n| n.parse::<usize>().ok()).map_or(0, |n| n.saturating_sub(1))
        }
        _ => 0,
    };
    let n_in = live.input.len().max(1);
    for (k, dst) in strip.buf.iter_mut().enumerate() {
        if let Some(src) = live.input.get((first + k) % n_in) {
            for (d, x) in dst.iter_mut().zip(src.iter()).take(frames) {
                *d = *x;
            }
        }
    }
}

/// How a free-running track's clips play this block: from clock time .0 on, cycling (repeat or
/// once) or bar-locked to an anchor; or cycling with each clip's beginning at an origin on the
/// clock (a track that came in on the bar, see `stops`).
#[derive(Clone, Copy)]
enum Free {
    Cycle(Samples, bool),
    Locked(Samples, Samples),
    From(Samples, Samples, bool),
}

/// A free-running clip's block (tangents fork, see `free_run`): from clock time `clock` on, in
/// the parts where it plays without a jump, each as the transport there would hear it.
fn render_free_clip(
    s: &Session,
    clip: &soundcraft_model::Clip,
    free: Free,
    frames: usize,
    buf: &mut [Vec<f32>],
    (speed, seams): (Speed<'_>, Option<super::seams::Neighbours>),
) {
    let mut done = 0;
    while done < frames {
        let (at, run) = match free {
            Free::Cycle(clock, repeat) => super::cycle_at(clip.start, clip.length, clock.saturating_add(done as i64), frames - done, repeat),
            Free::Locked(clock, anchor) => {
                super::free_run::locked_at(clip.start, clip.length, anchor, clock.saturating_add(done as i64), frames - done)
            }
            Free::From(clock, origin, repeat) => {
                let at = clock.saturating_add(done as i64).saturating_sub(origin).saturating_add(clip.start);
                super::cycle_at(clip.start, clip.length, at, frames - done, repeat)
            }
        };
        if let Some(p) = at {
            render_clip_at(s, clip, p, run, buf, done, speed, seams);
        }
        done += run;
    }
}

/// Render the audio clips overlapping the block into the strip, through their clip effects. A
/// free-running track's clips play on the free clock instead (tangents fork).
fn render_audio_clips(s: &Session, t: &Track, strip: &mut Strip, live: &LiveInput<'_>, blk: Block) {
    let Block { pos, frames, .. } = blk;
    let block = Range { start: pos, end: pos.saturating_add(frames as i64) };
    // A stopped track plays nothing once faded out; one that came in on the bar plays what runs
    // on the free clock from its origin (tangents fork, see `stops`).
    // Keep-playing one-shots run on their own speed's clock (see `MixEngine::free_shift`).
    let one_shot = live.free_run.is_some_and(|f| f.locked(t.id).is_none() && f.mode(t.id).is_some());
    let clock = live.free_clock.map(|c| if one_shot { c.saturating_add(live.free_shift).saturating_add(live.region_back) } else { c });
    let gate = super::stops::gate(live.stops, s, t.id, pos, frames, clock);
    if strip.fade.silent(gate) {
        strip.jumps.rest();
        return;
    }
    let origin = match gate {
        super::stops::Gate::Play { origin, .. } => origin.map(|(o, _)| o),
        super::stops::Gate::Silent => None,
    };
    // Bar-locked tracks take the timeline position for a clock offline (see `free_run`).
    let free = match live.free_run.and_then(|f| f.locked(t.id)) {
        Some(anchor) => Some(Free::Locked(clock.unwrap_or(pos), origin.unwrap_or(anchor))),
        None => clock.zip(live.free_run.and_then(|f| f.mode(t.id))).map(|(c, r)| match origin {
            Some(o) => Free::From(c, o, r),
            None => Free::Cycle(c, r),
        }),
    };
    // A loop keeping its pitch reads its stretched audio; a one-shot may stretch in grains.
    let fade = (super::Stretches::FADE_SECS * f64::from(live.sample_rate)).round() as i64;
    let speed = match (live.stretches.and_then(|k| k.plan(t.id, if one_shot { clock } else { live.straight_clock() }, frames, fade)), live.grains.and_then(|g| g.get(t.id))) {
        (Some(k), _) => Speed::Kept(k),
        (None, Some(g)) => Speed::Grains(g),
        (None, None) => Speed::Plain,
    };
    // A loop's seams are crossfaded unless its track says not (see `seams`); a bar-locked
    // loop's clip cycles into itself.
    let crossfade = !live.grains.is_some_and(|g| g.plain_seams(t.id));
    let cycles = matches!(free, Some(Free::Locked(..)));
    for clip in t.clips() {
        // A manual timing offset (tangents fork, see `timing`): on the timeline the clip sounds
        // that much earlier or later (not before the timeline's start); running free it does not.
        let nudge = if free.is_none() { super::timing::clip_offset(s, t.id, clip) } else { 0 };
        let at = Range { start: block.start.saturating_sub(nudge), end: block.end.saturating_sub(nudge) };
        if clip.muted || !clip.is_audio() || (free.is_none() && !clip.range().overlaps(&at)) {
            continue;
        }
        let seams = if crossfade && clip.loop_id.is_some() { super::seams::neighbours(t.clips(), clip, live.sample_rate, cycles) } else { None };
        let render = |buf: &mut [Vec<f32>], _scratch: &mut [f32]| match free {
            Some(clock) => render_free_clip(s, clip, clock, frames, buf, (speed, seams)),
            None => render_clip_at(s, clip, pos.saturating_sub(nudge), frames, buf, 0, speed, seams),
        };
        match clip_fx_params(s, clip.id.0) {
            None => render(&mut strip.buf, &mut strip.scratch),
            Some(params) => {
                let nch = strip.buf.len();
                if strip.clipbuf.len() != nch || strip.clipbuf.first().map_or(0, Vec::len) < frames {
                    strip.clipbuf = vec![vec![0.0; frames.max(strip.scratch.len())]; nch];
                }
                zero_buf(&mut strip.clipbuf, frames);
                render(&mut strip.clipbuf, &mut strip.scratch);
                let fx = strip.clip_fx.entry(clip.id.0).or_insert_with(|| ClipFx::new(s.sample_rate.as_f64() as f32, nch));
                fx.configure(params);
                fx.process(&mut strip.clipbuf, frames);
                for (d, c) in strip.buf.iter_mut().zip(strip.clipbuf.iter()) {
                    for (x, y) in d.iter_mut().zip(c.iter()).take(frames) {
                        *x += *y;
                    }
                }
            }
        }
    }
    strip.fade.apply(gate, &mut strip.buf, frames, live.sample_rate);
    // Laid out anew while it plays (tangents fork): the jump smoothed (see `jumps`).
    let print = super::jumps::print(t, live.free_run.and_then(|f| f.locked(t.id)));
    strip.jumps.after(print, (pos, frames), &mut strip.buf, live.sample_rate);
    if let Some(f) = live.stopping {
        super::stopping::fade_stop(&mut strip.buf, frames, f.done, live.sample_rate);
    }
}

/// An aux or folder reads the bus its input is routed from.
fn read_aux_bus(t: &Track, strip: &mut Strip, busses: &HashMap<BusId, BusBuf>, frames: usize) -> SignalAge {
    if let Route::Bus(b) = &t.mixer.input
        && let Some(src) = busses.get(b)
    {
        let input_age = src.age.input();
        let (ns, nd) = (src.buf.len(), strip.buf.len());
        let dst_fmt = strip_format(t, nd);
        let m = if src.fmt == dst_fmt && ns == nd {
            identity_matrix(ns)
        } else if ns == 1 && nd == 2 {
            // A mono bus feeds both sides of a stereo aux.
            let mut m = [[0.0; MAX_CHANNELS]; MAX_CHANNELS];
            m[0][0] = 1.0;
            m[0][1] = 1.0;
            m
        } else {
            let stereo = if ns == 1 { [0.0, 0.0] } else { [-1.0, 1.0] };
            build_matrix(src.fmt, ns, dst_fmt, nd, &PanSpec { stereo, surround: None }, PanLaw::Minus3)
        };
        apply_matrix(&src.buf, frames, &mut strip.buf, &m, 1.0);
        return input_age;
    }
    SignalAge::Known(0)
}

/// Render the track's instrument into the strip.
/// A piano roll part's window as the block finds it (tangents fork): another one, or none, ends
/// what sounds now (a key held live goes on); the new one plays from here.
fn switch_part(
    (was, held, sounding): (&mut Option<super::PartWindow>, &mut Vec<u8>, &mut super::midi::Sounding),
    live: &LiveNotes,
    part: Option<super::PartWindow>,
    tap: &mut dyn Plugin,
) {
    if was.is_some() && *was != part {
        for p in held.drain(..) {
            if !live.holds(p) {
                tap.note_off(0, p);
            }
        }
        sounding.clear();
    }
    *was = part;
}

/// A split kit's second instance is set as the first (tangents fork, see `drum_chains`).
fn apply_params_b(b: Option<&mut ChainB>, ins: &soundcraft_model::Insert, t: &Track, pos: Samples, live: &LiveInput<'_>) {
    if let Some(b) = b.and_then(|b| b.instrument.as_mut()).filter(|b| b.id == ins.plugin) {
        apply_params(b, ins, t, INSTRUMENT_SLOT, pos, live.mods.track(t.id).slot(INSTRUMENT_SLOT));
    }
}

fn zero_buf_b(b: Option<&mut ChainB>, frames: usize) {
    if let Some(b) = b {
        zero_buf(&mut b.buf, frames);
    }
}

fn render_instrument(s: &Session, t: &Track, strip: &mut Strip, live: &LiveInput<'_>, blk: Block, transport: &Transport) {
    let Block { pos, frames, .. } = blk;
    // A device's parameters on the timeline go out first, before the block's notes (tangents
    // fork, see `device_out`). Stopped, nothing moves.
    if live.running() {
        let out = super::midi_out::OutBlock::of(live.midi_out, t.id, live.out_ns, live.sample_rate);
        let mods = live.mods.track(t.id).slot(INSTRUMENT_SLOT);
        super::device_out::send(t, pos, frames, live.sample_rate, mods.params(), &mut strip.device, out);
    }
    if let Some(inst) = strip.instrument.as_mut().filter(|i| !i.failed) {
        // #152: push the instrument's stored parameter values into the live plugin
        // before processing, the same way inserts do below. Without this, the values
        // loaded from a session (or set via `mix.insert_state`) never reach the plugin
        // instance and the rendered audio matches the plugin's defaults — e.g. a saved
        // `level = -12 dB` sounds the same as `level = -6 dB`.
        if let Some(ins) = &t.instrument {
            apply_params(inst, ins, t, INSTRUMENT_SLOT, pos, live.mods.track(t.id).slot(INSTRUMENT_SLOT));
            apply_params_b(strip.chain_b.as_deref_mut(), ins, t, pos, live);
        }
        inst.plugin.set_transport(transport);
        // An instrument keyed by another track's hits (tg-noise's pump) hears of them first.
        super::duck::feed_key(s, t, INSTRUMENT_SLOT, inst, &mut strip.key_feed, live, blk);
        super::strikes::knocks(s, t, inst, live, blk);
        // Split over two chains, the kit's two instances are played as one.
        let mut pair;
        let played: &mut dyn Plugin = match strip.chain_b.as_deref_mut() {
            Some(ChainB { instrument: Some(b), rows, .. }) => {
                pair = Pair { a: inst.plugin.as_mut(), b: b.plugin.as_mut(), rows: *rows };
                &mut pair
            }
            _ => inst.plugin.as_mut(),
        };
        // Every event the instrument gets in this block, also to the track's MIDI out when it
        // sends (tangents fork, see `midi_out`).
        let out = super::midi_out::OutBlock::of(live.midi_out, t.id, live.out_ns, live.sample_rate);
        let range = super::slides::bend_range(s, t, Some(live.mods.track(t.id)));
        // Under pressure a costly track strikes only so many clip notes (tangents fork, see
        // `watchdog`); what it is sent besides, and the keys played live, always pass.
        let budget = live.watchdog.map_or(u32::MAX, |w| w.budget(t.id));
        let mut tap = super::midi_out::Tap { inner: played, out, range, budget, shed: 0, strikes: Some(&mut strip.strikes) };
        // Whether the clips' controller values were sent to the instrument for this block.
        // A start or seek: notes already sounding are struck again too (not when only a live
        // source went away, below; those notes are still held).
        let chase = std::mem::take(&mut strip.chase);
        let mut chased = chase | std::mem::take(&mut strip.restore_controllers);
        if chased {
            let from_clips = chase_controllers(s, t, pos, &mut tap);
            strip.live.restore_defaults(from_clips, &mut tap);
        } else if std::mem::take(&mut strip.wrapped) {
            // Round the loop (tangents fork): the controllers as the clips have them at its
            // start; nothing sounding is touched.
            let _ = chase_controllers(s, t, pos, &mut tap);
        }
        // Clip notes that sounded on over the loop wrap end when they would have, first (a note
        // struck again at the same pitch since owns its own note-off).
        end_carried((&mut strip.carry, &strip.sounding, &mut strip.held), &mut strip.live, &mut tap, frames);
        // Live sources that went away (a port that lost input, an input the track no longer
        // listens to) let go first, before anything of this block reaches the instrument. The
        // clip notes are the ones held when the block starts (told at the end of the last one).
        // When such a source had moved the instrument's controllers and the track still plays
        // live input, nothing else would set them back: the clips' values as they stand at the
        // start of the block, then those of the devices that are still there. The clips' own
        // events of this block come after that, so a controller a clip changes right at the
        // start of the block keeps its new value.
        strip.live.begin_block();
        if midi_thru(t) && strip.live.reconcile_to(t, live.targets, live.midi_lost, live.ports, &mut tap) {
            let from_clips = chase_controllers(s, t, pos, &mut tap);
            strip.live.restore_defaults(from_clips, &mut tap);
            strip.live.resend_controllers(&mut tap);
            chased = true;
        }
        let over = live.notes_over(pos);
        let gate = if live.monitor_only || over { super::stops::Gate::Silent } else { super::stops::gate(live.stops, s, t.id, pos, frames, live.free_clock) };
        if !live.monitor_only && gate == super::stops::Gate::Silent {
            // Stopped (tangents fork, see `stops`): what sounds gets its note-off now and rings
            // out; nothing new is struck.
            if !std::mem::replace(&mut strip.stopped, true) {
                strip.sounding.clear();
                strip.carry.clear();
                for note in strip.held.drain(..) {
                    if !strip.live.holds(note) {
                        tap.note_off(0, note);
                    }
                }
                if std::mem::take(&mut strip.clips_played) {
                    tap.midi(0, [0xB0, 64, 0]);
                }
            }
            if let Some(m) = live.pitch_maps {
                m.land(t.id, live.straight_clock().map(|c| c.saturating_add(frames as i64)));
            }
        } else if let super::stops::Gate::Play { from, origin } = gate {
            // Coming in (on the bar): notes already under way there are not struck.
            let came_in = std::mem::replace(&mut strip.stopped, false);
            let chase = chase && from == 0 && !came_in;
            // (The rows' mutes the matrix drives win over the host's own.)
            let muted = live.mods.track(t.id).muted(live.note_mutes.map_or(0, |m| m.get(t.id)));
            let groove = live.groove(t.id);
            let pitch = live.pitch_maps.map(|m| (m, live.straight_clock()));
            // A code pattern's passes (tangents fork, see `free_run`): the one this pass plays.
            let passes = live.free_run.and_then(|f| f.passes(t.id)).map(|(n, ticks)| {
                let len = s.tempo.tick_to_samples(ticks, s.sample_rate);
                let k = live.free_clock.map_or(0, |c| super::free_run::pass_at(c, pos, len));
                // Came in on the bar: its first pass there.
                let k = k - origin.map_or(0, |(_, ahead)| super::free_run::pass_at(ahead, 0, len));
                (k.rem_euclid(i64::from(n.max(1))), ticks)
            });
            // A piano roll part's window (tangents fork, see `free_run`): on the free clock while
            // it plays through, else on the timeline; offline the timeline is the clock.
            let part = live.free_run.and_then(|f| f.part(t.id));
            switch_part((&mut strip.part, &mut strip.held, &mut strip.sounding), &strip.live, part, &mut tap);
            // A drum variation (tangents fork, see `variance`): step by step, else the written
            // notes. Switching between them ends what sounds, so nothing hangs.
            let var = live.variance.and_then(|v| v.get(t.id));
            let mut state =
                super::variance::State { held: &mut strip.held, sounding: &mut strip.sounding, offs: &mut strip.var_offs, src: &mut strip.var_src };
            super::variance::switch(&mut state, (&mut strip.var_on, var.is_some()), chase, &strip.live, &mut tap);
            if let Some(kit) = var {
                let notes = Notes { muted, groove, from, passes };
                super::variance::schedule(s, t, (pos, frames), &mut tap, state, live, kit, (notes, origin));
            } else if let Some(w) = part {
                super::midi::schedule_part(
                    s,
                    t,
                    (pos, live.free_clock, frames),
                    w,
                    &mut tap,
                    (&mut strip.held, &mut strip.sounding),
                    &mut strip.live,
                    (chase, muted, groove, pitch, from),
                    (live.mods.track(t.id), live.note_index),
                );
            } else {
                schedule_notes(
                    s,
                    t,
                    pos,
                    frames,
                    &mut tap,
                    (&mut strip.held, &mut strip.sounding),
                    &mut strip.live,
                    (chase, muted, groove, pitch, from),
                    passes,
                    (Samples::MIN, Samples::MAX, live.note_index, super::midi::Only::All),
                    live.mods.track(t.id),
                );
            }
            if let Some(m) = live.pitch_maps {
                m.land(t.id, live.straight_clock().map(|c| c.saturating_add(frames as i64)));
            }
            strip.clips_played = true;
        } else {
            // Stopped: the clips are silent, only live MIDI input plays. Playback that ran to its
            // end left the clips' notes without their note-offs: end them here, except a pitch a
            // live key still holds.
            strip.sounding.clear();
            // A chord change waiting for a moment of the free clock lands: stopped, there is none.
            if let Some(m) = live.pitch_maps {
                m.land(t.id, None);
            }
            strip.carry.clear();
            for note in strip.held.drain(..) {
                if !strip.live.holds(note) {
                    tap.note_off(0, note);
                }
            }
            // The clips' sustain pedal goes up too (its own pedal-up will not be played), or the
            // instrument would hold those notes for good. Live input keeps its pedal in
            // `strip.live`, not on the instrument, so keys held live are not released by this.
            // The same after the clips' controllers were sent again while stopped (a live device
            // went away): a pedal the clips hold down there has no pedal-up coming either.
            if std::mem::take(&mut strip.clips_played) || chased {
                tap.midi(0, [0xB0, 64, 0]);
            }
        }
        strip.live.set_clip_notes(&strip.held);
        tap.lift(live.watchdog, t.id);
        if midi_thru(t) {
            let map = live.pitch_maps.and_then(|m| m.live_map(t.id));
            strip.live.play_to(t, live.targets, &mut tap, live.midi, live.ports, frames, map.as_ref());
        } else if strip.live.touched() && strip.live.release(&mut tap) {
            // Live controllers moved the instrument: the next block sets them from the clips.
            strip.restore_controllers = true;
        }
        let timed = super::watchdog::Timed::start(live.watchdog);
        if strip.buf.len() >= 2 {
            inst.plugin.process(&mut strip.buf, frames);
        } else if let Some(c0) = strip.buf.first_mut() {
            // Mono MIDI track: render the instrument in stereo and fold.
            let mut st = [std::mem::take(c0), std::mem::take(&mut strip.scratch)];
            inst.plugin.process(&mut st, frames);
            let [a, b] = st;
            *c0 = a;
            strip.scratch = b;
            for (x, y) in c0.iter_mut().zip(strip.scratch.iter()).take(frames) {
                *x = 0.5 * (*x + *y);
            }
        }
        let failed_b = strip.chain_b.as_deref_mut().is_some_and(|b| super::drum_chains::render(b, blk));
        timed.stop(t.id, Some(0), frames, live.sample_rate);
        if contain_failure(inst, &mut strip.buf, frames) || failed_b {
            strip.failures.record(INSTRUMENT_SLOT);
        }
        // Internal off: the instrument played (it keeps its state) and is not heard.
        if live.midi_out.is_some_and(|m| m.silent(t.id)) {
            zero_buf(&mut strip.buf, frames);
            zero_buf_b(strip.chain_b.as_deref_mut(), frames);
        }
    }
}

/// The transport has stopped: what the instrument plays fades out (tangents fork, see `stopping`).
fn fade_instrument(strip: &mut Strip, live: &LiveInput<'_>, frames: usize) {
    if let Some(f) = live.stopping.filter(|f| f.instruments) {
        super::stopping::fade_stop(&mut strip.buf, frames, f.done, live.sample_rate);
        if let Some(b) = strip.chain_b.as_deref_mut() {
            super::stopping::fade_stop(&mut b.buf, frames, f.done, live.sample_rate);
        }
    }
}

/// Ends the notes carried over a loop wrap that are due in the block of `frames`.
fn end_carried(
    (carry, sounding, held): (&mut Vec<(Samples, u8)>, &super::midi::Sounding, &mut Vec<u8>),
    live: &mut LiveNotes,
    inst: &mut dyn Plugin,
    frames: usize,
) {
    let mut i = 0;
    while let Some(&(left, p)) = carry.get(i) {
        let n = frames as i64;
        if left >= n {
            carry[i].0 = left - n;
            i += 1;
            continue;
        }
        carry.swap_remove(i);
        if sounding.sounds(p) {
            continue;
        }
        let at = usize::try_from(left.max(0)).unwrap_or(0);
        if live.holds(p) {
            live.clip_off_held_back(p, at);
        } else {
            inst.note_off(at, p);
        }
        held.retain(|h| *h != p);
    }
}

/// Run the active inserts in order; records their latency and the first gain reduction. A split
/// drum track's go through the chain each is on (tangents fork, see `drum_chains`), and the two
/// meet at the end.
fn run_inserts(s: &Session, t: &Track, strip: &mut Strip, blk: Block, transport: &Transport, input_age: SignalAge, live: &LiveInput<'_>) {
    let Block { pos, frames, .. } = blk;
    let mods = live.mods.track(t.id);
    let mut gr = 0.0f32;
    let inst_latency = strip.instrument.as_ref().filter(|i| !i.failed).map_or(0, |i| i.plugin.latency());
    let mut latency = inst_latency;
    let mut send_age = input_age.delayed(inst_latency);
    strip.read = super::meter::Readings::default();
    if let Some(inst) = strip.instrument.as_ref().filter(|i| !i.failed) {
        super::meter::take_contraption(&mut strip.read.contraptions, INSTRUMENT_SLOT, inst.plugin.as_ref());
    }
    let rows = strip.chain_b.as_deref().map_or(0, |b| b.rows);
    if let Some(b) = &mut strip.chain_b {
        b.latency = inst_latency;
        b.read = super::meter::Readings::default();
    }
    super::duck::release(&mut strip.ducks, &strip.plugins);
    let (mut duck_rank, mut struck_rank) = (0, 0);
    // The levels along the two chains (tangents fork, see `meter::Stages`).
    let mut levels = [super::meter::loudest(&strip.buf, frames), strip.chain_b.as_deref().map_or(0.0, |b| super::meter::loudest(&b.buf, frames))];
    strip.stages = super::meter::Stages { input: levels, ..Default::default() };
    for (i, ins) in t.mixer.inserts.iter().enumerate() {
        if let Some(ins) = ins {
            strip.stages.set_out(i, levels[usize::from(super::drum_chains::on_b(t, ins))]);
        }
        let (Some(ins), Some(Some(slot))) = (ins, strip.plugins.get_mut(i)) else { continue };
        if !ins.active || ins.bypass || slot.failed {
            continue;
        }
        // The chain it is on: its sound, latency and readings. One on b rests while b does.
        let on_b = super::drum_chains::on_b(t, ins);
        let (buf, latency, read) = match strip.chain_b.as_deref_mut().filter(|_| on_b) {
            Some(b) => (&mut b.buf, &mut b.latency, &mut b.read),
            None if on_b => continue,
            None => (&mut strip.buf, &mut latency, &mut strip.read),
        };
        apply_params(slot, ins, t, i, pos, mods.slot(i));
        slot.plugin.set_transport(transport);
        if slot.plugin.info().id == soundcraft_dsp::plugins::duck::DUCK_INFO.id {
            super::duck::feed_one(s, t, i, duck_rank, slot, &mut strip.ducks, live, blk);
            duck_rank += 1;
        } else if slot.plugin.wants_key() {
            // A contraption (tangents fork, see `strikes`): its track's notes or another's strike it.
            strip.strikes.feed(s, t, (i, struck_rank), (rows, on_b), slot, live, blk);
            struck_rank += 1;
        }
        let timed = super::watchdog::Timed::start(live.watchdog);
        slot.plugin.process(buf, frames);
        timed.stop(t.id, Some(i + 1), frames, live.sample_rate);
        let failed = contain_failure(slot, buf, frames);
        levels[usize::from(on_b)] = super::meter::loudest(buf, frames);
        strip.stages.set_out(i, levels[usize::from(on_b)]);
        if failed {
            strip.failures.record(i);
            continue;
        }
        let declared_latency = slot.plugin.latency();
        *latency = latency.saturating_add(declared_latency);
        if !on_b {
            send_age = send_age.delayed(declared_latency);
        }
        if gr == 0.0 {
            gr = slot.plugin.gain_reduction_db();
        }
        read.take(i, slot.plugin.as_ref());
    }
    strip.strikes.follow(t, live);
    strip.strikes.done();
    strip.gr = gr;
    if let Some(b) = strip.chain_b.as_deref_mut().filter(|b| b.sounds()) {
        latency = b.join(&mut strip.buf, latency.min(MAX_LATENCY), frames);
        send_age = input_age.delayed(latency);
    }
    strip.latency = latency.min(MAX_LATENCY);
    strip.send_pre_age = send_age;
    strip.send_post_age = send_age;
}

/// Fader gain (volume, trim and VCA automation), read at every sample of the block.
fn apply_fader(s: &Session, t: &Track, strip: &mut Strip, blk: Block, mods: super::Mods<'_>) {
    let Block { pos, frames, .. } = blk;
    // Trim automation (an offset on top of the volume curve).
    let trim = t
        .automation
        .iter()
        .find(|l| matches!(&l.param, AutoParam::Plugin { slot: u8::MAX, param } if param == "trim"))
        .filter(|l| !l.points.is_empty())
        .map_or(Level::Fixed(0.0), |l| Level::Lane(l, 0.0));
    // VCA master: its fader offsets the member's, and its mute mutes the member.
    let mut vca_level = Level::Fixed(0.0);
    if let Some(vid) = t.mixer.vca
        && let Some(vca) = s.tracks.iter().find(|x| x.id.0 == vid && x.kind == TrackKind::Vca)
    {
        vca_level = volume_level(vca, mods.track(vca.id));
        if vca.mixer.mute {
            strip.muted = true;
        }
    }
    let levels =
        if strip.muted { [Level::Fixed(-144.0), Level::Fixed(0.0), Level::Fixed(0.0)] } else { [volume_level(t, mods.track(t.id)), trim, vca_level] };
    apply_gain(&levels, pos, frames, 12.0, &mut strip.buf);
}

/// Track mute gates the audio and its pre-fader tap without splitting processor blocks.
/// Keep the existing curve interpolation, first-lane and mode policy, and render-position
/// clock. Processor/bus age and Master/VCA automation policy are separate concerns.
fn gate_mute_automation(t: &Track, strip: &mut Strip, blk: Block) {
    let Block { pos, frames, .. } = blk;
    if t.mixer.automation_mode.reads()
        && let Some(lane) = t.lane(&AutoParam::Mute).filter(|lane| !lane.points.is_empty())
    {
        for i in 0..frames {
            let at = pos.saturating_add(i64::try_from(i).unwrap_or(i64::MAX));
            if lane.value_at(at, 0.0) >= 0.5 {
                for channel in strip.buf.iter_mut().chain(strip.pre.iter_mut()) {
                    if let Some(sample) = channel.get_mut(i) {
                        *sample = 0.0;
                    }
                }
            }
        }
    }
}

pub(crate) fn process_strip(s: &Session, t: &Track, strip: &mut Strip, busses: &HashMap<BusId, BusBuf>, live: &LiveInput<'_>, blk: Block) {
    let Block { pos, frames, any_solo } = blk;
    zero_buf(&mut strip.buf, frames);
    zero_buf_b(strip.chain_b.as_deref_mut(), frames);
    let mut input_age = SignalAge::Known(0);
    let transport = transport_at(s, pos, !live.monitor_only, live.recording);
    match t.kind {
        TrackKind::Audio if !live.input.is_empty() && (t.mixer.input_monitor || (t.mixer.record_arm && (live.monitor_only || live.recording))) => {
            monitor_input(t, strip, live, frames);
        }
        TrackKind::Audio if live.monitor_only || live.clips_until.is_some_and(|u| pos >= u) => {}
        // Stopped: only a track that plays live MIDI input sounds (and one that just stopped
        // doing so, to release its notes).
        TrackKind::Instrument | TrackKind::Midi if live.monitor_only && !midi_thru(t) && !strip.live.touched() => {}
        TrackKind::Audio => render_audio_clips(s, t, strip, live, blk),
        TrackKind::Aux | TrackKind::Folder => {
            input_age = read_aux_bus(t, strip, busses, frames);
        }
        TrackKind::Instrument | TrackKind::Midi => {
            render_instrument(s, t, strip, live, blk, &transport);
            fade_instrument(strip, live, frames);
        }
        _ => {}
    }
    let trim = db_to_gain(t.mixer.trim_db) * if t.mixer.phase_invert { -1.0 } else { 1.0 };
    if (trim - 1.0).abs() > f32::EPSILON {
        for c in strip.buf.iter_mut().chain(strip.chain_b.iter_mut().flat_map(|b| b.buf.iter_mut())) {
            c.iter_mut().take(frames).for_each(|x| *x *= trim);
        }
    }
    super::gain::apply(s, t, strip, blk, live.mods.track(t.id), live.sample_rate);
    run_inserts(s, t, strip, blk, &transport, input_age, live);
    let soloed_out = solo_muted(s, t, any_solo);
    strip.muted = t.mixer.mute || soloed_out;
    // tg-basics' send path (tangents fork, see `send_fx`): its tap and level.
    let path = super::send_fx::path(t, strip, pos, live.mods.track(t.id));
    if t.mixer.sends.iter().flatten().any(|x| x.pre_fader) || super::send_fx::taps_pre(path) {
        strip.pre.resize_with(strip.buf.len(), Vec::new);
        for (d, src) in strip.pre.iter_mut().zip(strip.buf.iter()) {
            d.clear();
            d.extend_from_slice(src.get(..frames).unwrap_or(&[]));
        }
    }
    apply_fader(s, t, strip, blk, live.mods);
    gate_mute_automation(t, strip, blk);
    super::send_fx::feed(strip, path, frames);
}

/// Silences a block the plugin filled with NaN or infinity and takes the plugin out until the
/// next [`MixEngine::reset`]. True then.
pub(crate) fn contain_failure(slot: &mut PluginSlot, buf: &mut [Vec<f32>], frames: usize) -> bool {
    // A branch-free fold vectorizes; `all` runs about 8 times slower here.
    if buf.iter().all(|c| c.get(..frames).unwrap_or(c).iter().fold(true, |ok, x| ok & x.is_finite())) {
        return false;
    }
    for c in buf.iter_mut() {
        c.iter_mut().take(frames).for_each(|x| *x = 0.0);
    }
    slot.failed = true;
    true
}

pub(crate) fn strip_channels(t: &Track, main_ch: usize) -> usize {
    match t.kind {
        TrackKind::Master => main_ch,
        TrackKind::Instrument => t.channels().clamp(2, MAX_CHANNELS),
        _ => t.channels().clamp(1, MAX_CHANNELS),
    }
}

/// The format a strip's buffer actually carries (a mono instrument renders in stereo).
pub(crate) fn strip_format(t: &Track, n: usize) -> ChannelFormat {
    if t.format.channels().min(MAX_CHANNELS) == n { t.format } else { ChannelFormat::for_channels(n) }
}

/// Record insert latency without processing audio, so this block can compensate for it.
pub(crate) fn note_insert_latency(t: &Track, strip: &mut Strip, pos: Samples, mods: super::Mods<'_>) {
    let mut latency = 0usize;
    for (i, ins) in t.mixer.inserts.iter().enumerate() {
        let (Some(ins), Some(Some(slot))) = (ins, strip.plugins.get_mut(i)) else { continue };
        if !ins.active || ins.bypass || slot.failed {
            continue;
        }
        apply_params(slot, ins, t, i, pos, mods.slot(i));
        latency = latency.saturating_add(slot.plugin.latency());
    }
    strip.latency = latency.min(MAX_LATENCY);
}

///
/// `mods` (tangents fork): the slot's parameters the modulation matrix sets for this piece (see
/// `modulation`), by name. They win over the stored value and any lane; one missing from the
/// stored map is sent all the same, when it changed.
pub(crate) fn apply_params(slot: &mut PluginSlot, ins: &soundcraft_model::Insert, t: &Track, i: usize, pos: Samples, mods: super::Mods<'_>) {
    // Automation lanes address insert slots. The instrument (`INSTRUMENT_SLOT`) reads the lanes
    // of the reserved slot `INSTRUMENT_LANE_SLOT` (tangents fork; upstream gives it none), and
    // must not pick up slot A's lanes.
    let slot_u8 = if i == INSTRUMENT_SLOT {
        INSTRUMENT_LANE_SLOT
    } else {
        let Ok(s) = u8::try_from(i) else {
            let mut m = mods.params().peekable();
            apply_values(slot, ins, |k, v| {
                while m.next_if(|(n, _)| *n < k).is_some() {}
                m.peek().filter(|(n, _)| *n == k).map_or(v, |(_, x)| *x)
            });
            return apply_modded(slot, ins, mods);
        };
        s
    };
    let lanes = &t.automation;
    let name = |j: usize| match lanes.get(j).map(|l| &l.param) {
        Some(AutoParam::Plugin { param, .. }) => param.as_str(),
        _ => "",
    };
    // This slot's lanes, ordered by parameter name (the parameter map's order) and keeping only
    // the first lane per name (the one a lookup by name finds). Matching them to the parameters
    // in one merge costs O(lanes log lanes + params) per block, not O(lanes x params).
    let mut order = std::mem::take(&mut slot.lanes);
    order.clear();
    if t.mixer.automation_mode.reads() {
        order
            .extend(lanes.iter().enumerate().filter(|(_, l)| matches!(&l.param, AutoParam::Plugin { slot, .. } if *slot == slot_u8)).map(|(j, _)| j));
        if !order.iter().any(|&j| lanes.get(j).is_some_and(|l| !l.points.is_empty())) {
            order.clear();
        }
        order.sort_unstable_by(|&a, &b| name(a).cmp(name(b)).then(a.cmp(&b)));
        order.dedup_by(|later, kept| name(*later) == name(*kept));
    }
    let mut next = order.iter().copied().peekable();
    let mut m = mods.params().peekable();
    apply_values(slot, ins, |k, val| {
        while m.next_if(|(n, _)| *n < k).is_some() {}
        if let Some((_, x)) = m.peek().filter(|(n, _)| *n == k) {
            return *x;
        }
        while next.next_if(|&j| name(j) < k).is_some() {}
        if let Some(l) = next.peek().filter(|&&j| name(j) == k).and_then(|&j| lanes.get(j))
            && !l.points.is_empty()
        {
            return l.value_at(pos, val);
        }
        val
    });
    // A hosted plugin keeps its values in its own state, so its stored map is empty: its lanes
    // are sent all the same, on an insert as on the instrument.
    if i == INSTRUMENT_SLOT || is_third_party(&ins.plugin) {
        apply_unmapped(slot, ins, lanes, &order, pos);
    }
    slot.lanes = order;
    apply_modded(slot, ins, mods);
}

/// Sends the modulated parameters missing from the stored map (a hosted plugin keeps its values
/// in its own state) when they changed since last time (tangents fork).
fn apply_modded(slot: &mut PluginSlot, ins: &soundcraft_model::Insert, mods: super::Mods<'_>) {
    let mut j = 0usize;
    for (k, v) in mods.all_params() {
        if ins.params.contains_key(k) {
            continue;
        }
        if slot.modded.len() <= j {
            slot.modded.push(f32::NAN);
        }
        if slot.modded[j].to_bits() != v.to_bits() {
            if !v.is_nan() {
                slot.plugin.set_param(k, v);
            }
            slot.modded[j] = v;
        }
        j += 1;
    }
    slot.modded.truncate(j);
}

/// Sends each stored param (as mapped by `value`) to the plugin when it changed since last time.
pub(crate) fn apply_values(slot: &mut PluginSlot, ins: &soundcraft_model::Insert, mut value: impl FnMut(&str, f32) -> f32) {
    if slot.keys.len() != ins.params.len() || !slot.keys.iter().zip(ins.params.keys()).all(|(a, b)| a == b) {
        restore_dropped(slot, ins);
    }
    for ((k, v), last) in ins.params.iter().zip(slot.applied.iter_mut()) {
        let val = value(k, *v);
        if val.to_bits() != last.to_bits() {
            slot.plugin.set_param(k, val);
            *last = val;
        }
    }
}

/// The stored parameters changed (tangents fork): another document's track in this slot (a
/// project opened in the running player), an undo of a parameter's first edit. A parameter no
/// longer stored is put back to the plugin's default (a hosted plugin's to what it had itself
/// before the first edit: its state's value), as a new instance would have it: the
/// instance does not keep playing the value it was last sent (a new project's drum track, which
/// stores no kit, playing the kit of the project before). Every value is then sent again, and
/// the lanes and modulation missing from the map with them. Allocates, only when the stored set
/// changes.
fn restore_dropped(slot: &mut PluginSlot, ins: &soundcraft_model::Insert) {
    let info = slot.plugin.info();
    for (k, own) in slot.keys.iter().zip(&slot.own) {
        if !ins.params.contains_key(k)
            && let Some(v) = own.or_else(|| info.param(k).map(|p| p.default))
        {
            slot.plugin.set_param(k, v);
        }
    }
    let hosted = is_third_party(&ins.plugin);
    let own = ins
        .params
        .keys()
        .map(|k| match slot.keys.iter().position(|x| x == k) {
            Some(i) => slot.own.get(i).copied().flatten(),
            None => hosted.then(|| slot.plugin.param(k)).flatten(),
        })
        .collect();
    slot.own = own;
    slot.keys.clear();
    slot.keys.extend(ins.params.keys().cloned());
    slot.applied.clear();
    slot.applied.resize(ins.params.len(), f32::NAN);
    slot.unmapped.clear();
    slot.modded.clear();
}

#[cfg(test)]
mod apply_params_tests {
    use super::*;
    use soundcraft_model::{AutomationLane, Insert};
    use std::sync::Mutex;

    /// A built-in gain that logs every parameter set.
    struct Recorder {
        inner: Box<dyn Plugin>,
        sets: Arc<Mutex<Vec<(String, f32)>>>,
    }

    impl Plugin for Recorder {
        fn info(&self) -> &'static soundcraft_dsp::PluginInfo {
            self.inner.info()
        }
        fn prepare(&mut self, sr: f32, mb: usize, ch: usize) {
            self.inner.prepare(sr, mb, ch);
        }
        fn reset(&mut self) {
            self.inner.reset();
        }
        fn set_param(&mut self, id: &str, v: f32) -> bool {
            self.sets.lock().unwrap().push((id.to_string(), v));
            self.inner.set_param(id, v);
            true
        }
        fn param(&self, id: &str) -> Option<f32> {
            self.inner.param(id)
        }
        fn process(&mut self, io: &mut [Vec<f32>], frames: usize) {
            self.inner.process(io, frames);
        }
    }

    fn recorder() -> (PluginSlot, Arc<Mutex<Vec<(String, f32)>>>) {
        let sets = Arc::new(Mutex::new(Vec::new()));
        let plugin = Box::new(Recorder { inner: soundcraft_dsp::create("gain").unwrap(), sets: Arc::clone(&sets) });
        (
            PluginSlot {
                id: "gain".into(),
                ch: 2,
                plugin,
                applied: Vec::new(),
                keys: Vec::new(),
                own: Vec::new(),
                lanes: Vec::new(),
                unmapped: Vec::new(),
                modded: Vec::new(),
                knocks: Vec::new(),
                failed: false,
                retried: false,
            },
            sets,
        )
    }

    fn lane(slot: u8, param: &str, point: Option<f32>) -> AutomationLane {
        let mut l = AutomationLane::new(AutoParam::Plugin { slot, param: param.into() });
        if let Some(v) = point {
            l.set_point(0, v);
        }
        l
    }

    #[test]
    fn first_lane_per_param_of_this_slot_drives_it() {
        let mut s = Session::default();
        let t = s.add_track(TrackKind::Audio, ChannelFormat::Stereo, None);
        let tr = s.track_mut(t).unwrap();
        tr.automation = vec![
            lane(0, "c", None),
            lane(1, "a", Some(5.0)),
            lane(0, "b", Some(9.0)),
            lane(0, "c", Some(7.0)),
            lane(0, "zz", Some(1.0)),
            lane(0, "b", Some(8.0)),
        ];
        let mut ins = Insert::new("gain");
        for (k, v) in [("a", 1.0), ("b", 2.0), ("c", 3.0), ("d", 4.0)] {
            ins.params.insert(k.into(), v);
        }
        let (mut slot, sets) = recorder();
        apply_params(&mut slot, &ins, tr, 0, 0, crate::Mods::default());
        let got = sets.lock().unwrap().clone();
        let want: Vec<(String, f32)> = [("a", 1.0), ("b", 9.0), ("c", 3.0), ("d", 4.0)].iter().map(|(k, v)| (k.to_string(), *v)).collect();
        assert_eq!(got, want);
        // Unchanged values are not sent again.
        apply_params(&mut slot, &ins, tr, 0, 0, crate::Mods::default());
        assert_eq!(sets.lock().unwrap().len(), 4);
    }

    #[test]
    fn a_hosted_plugins_param_goes_back_to_its_own_value() {
        let mut s = Session::default();
        let t = s.add_track(TrackKind::Audio, ChannelFormat::Stereo, None);
        let tr = s.track_mut(t).unwrap();
        let (mut slot, _) = recorder();
        // As its state brought it, unlike its default.
        slot.plugin.set_param("gain", -9.0);
        let bare = Insert::new("clap:test.gain");
        let mut ins = bare.clone();
        apply_params(&mut slot, &bare, tr, 0, 0, crate::Mods::default());
        for v in [-6.0, -3.0] {
            ins.params.insert("gain".into(), v);
            apply_params(&mut slot, &ins, tr, 0, 0, crate::Mods::default());
            assert_eq!(slot.plugin.param("gain"), Some(v));
        }
        apply_params(&mut slot, &bare, tr, 0, 0, crate::Mods::default());
        assert_eq!(slot.plugin.param("gain"), Some(-9.0), "the first edit undone");
    }

    #[test]
    fn a_param_no_longer_stored_goes_back_to_its_default() {
        let mut s = Session::default();
        let t = s.add_track(TrackKind::Audio, ChannelFormat::Stereo, None);
        let tr = s.track_mut(t).unwrap();
        let (mut slot, sets) = recorder();
        let mut ins = Insert::new("gain");
        ins.params.insert("gain".into(), -6.0);
        apply_params(&mut slot, &ins, tr, 0, 0, crate::Mods::default());
        // Another document's track in the slot (or the first edit undone): nothing stored.
        let bare = Insert::new("gain");
        apply_params(&mut slot, &bare, tr, 0, 0, crate::Mods::default());
        apply_params(&mut slot, &bare, tr, 0, 0, crate::Mods::default());
        let want: Vec<(String, f32)> = vec![("gain".into(), -6.0), ("gain".into(), 0.0)];
        assert_eq!(*sets.lock().unwrap(), want, "back to the default, once");
        // As many stored, other names: the one gone is restored, the other sent.
        let mut other = Insert::new("gain");
        other.params.insert("x".into(), 2.0);
        apply_params(&mut slot, &ins, tr, 0, 0, crate::Mods::default());
        apply_params(&mut slot, &other, tr, 0, 0, crate::Mods::default());
        let got = sets.lock().unwrap().clone();
        assert_eq!(got[2..], [("gain".into(), -6.0), ("gain".into(), 0.0), ("x".into(), 2.0)]);
    }

    #[test]
    fn many_params_and_lanes_apply_without_a_quadratic_search() {
        let n = 40_000;
        let mut s = Session::default();
        let t = s.add_track(TrackKind::Audio, ChannelFormat::Stereo, None);
        let tr = s.track_mut(t).unwrap();
        tr.automation = (0..n).rev().map(|i| lane(0, &format!("p{i:06}"), Some(i as f32))).collect();
        let mut ins = Insert::new("gain");
        for i in 0..n {
            ins.params.insert(format!("p{i:06}"), -1.0);
        }
        let (mut slot, sets) = recorder();
        let start = std::time::Instant::now();
        apply_params(&mut slot, &ins, tr, 0, 0, crate::Mods::default());
        assert!(start.elapsed() < std::time::Duration::from_secs(5), "{:?}", start.elapsed());
        let got = sets.lock().unwrap();
        assert_eq!(got.len(), n);
        assert!(got.iter().all(|(k, v)| k == &format!("p{:06}", *v as usize)));
    }
}
