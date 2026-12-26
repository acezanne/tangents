use super::clips::{ClipFx, clip_fx_params, render_clip};
use super::pan::itu_stereo_fold;
use super::{AutoParam, BusId, ChannelFormat, MixEngine, Range, Route, Samples, Session, TrackId, main_channels};

/// Ceiling on one in-memory offline render (samples summed over channels): 2^29 f32 = 2 GiB, about
/// 93 minutes of stereo at 48 kHz. Longer requests are truncated rather than exhausting memory;
/// [`RangeRender`] streams any length.
pub const MAX_RENDER_SAMPLES: usize = 1 << 29;

/// Offline render of the main mix over `range` (planar, [`main_channels`] channels in SMPTE/WAV
/// order). The mix's delay-compensation latency is removed, so the result lines up with the
/// timeline.
pub fn render_range(s: &Session, range: Range, block: usize) -> Vec<Vec<f32>> {
    render_in_memory(s, None, range, block)
}

/// Offline render of one bus over `range` (planar, the bus format's channel count).
/// The compensation delay written onto the bus is removed (track inserts, and the aux returns
/// when an aux returns onto it), so the bus lines up with the timeline. An unknown bus is silent.
pub fn render_bus(s: &Session, bus: BusId, range: Range, block: usize) -> Vec<Vec<f32>> {
    render_in_memory(s, Some(bus), range, block)
}

fn render_in_memory(s: &Session, bus: Option<BusId>, range: Range, block: usize) -> Vec<Vec<f32>> {
    let nch = source_channels(s, bus);
    let len = usize::try_from(range.len().max(0)).unwrap_or(0).min(MAX_RENDER_SAMPLES / nch.max(1));
    let mut out: Vec<Vec<f32>> = (0..nch).map(|_| Vec::with_capacity(len)).collect();
    let mut render = RangeRender::new(s, bus, Range::new(range.start, range.start + len as i64), block);
    while let Some((chunk, n)) = render.next_block(s) {
        for (o, c) in out.iter_mut().zip(chunk) {
            o.extend_from_slice(c.get(..n).unwrap_or_default());
        }
    }
    out
}

/// Channels of the main mix, or of `bus` (none for an unknown bus).
pub fn source_channels(s: &Session, bus: Option<BusId>) -> usize {
    match bus {
        Some(id) => s.bus(id).map_or(0, |b| b.format.channels()),
        None => main_channels(s),
    }
}

/// How many times [`RangeRender`] renders its first block again while a plugin's latency changes.
const FIRST_BLOCK_TRIES: usize = 4;

/// [`render_range`] or [`render_bus`] of any length, a block at a time.
pub struct RangeRender {
    eng: MixEngine,
    bus: Option<BusId>,
    tmp: Vec<Vec<f32>>,
    start: Samples,
    done: usize,
    total: usize,
    latency: usize,
    /// tangents fork: looped renders ([`RangeRender::set_passes`]): passes of the range (0: a
    /// plain render), its length, and the tail after the last pass: the most it may last and
    /// what it lasted so far, and how long it has been silent.
    passes: usize,
    /// Where the passes end early (see [`RangeRender::set_body`]).
    body: Option<usize>,
    len: usize,
    tail_max: usize,
    tail_done: usize,
    quiet: usize,
    /// tangents fork: pitch map changes to tell the table as the render reaches them (see
    /// [`RangeRender::set_pitch_plan`]), and the next one to tell.
    pitch_plan: Option<std::sync::Arc<[super::PitchChange]>>,
    plan_next: usize,
}

/// Below this (about -100 dBFS) a sample of a tail counts as silent.
const TAIL_FLOOR: f32 = 1e-5;
/// A tail ends after this much silence, in seconds.
const TAIL_QUIET_S: f64 = 0.5;

impl RangeRender {
    /// Renders the main mix over `range`, or `bus` when one is named.
    pub fn new(s: &Session, bus: Option<BusId>, range: Range, block: usize) -> Self {
        let nch = source_channels(s, bus);
        let mut eng = MixEngine::new(s.sample_rate.as_f64() as f32, block);
        eng.set_offline(true);
        let tmp = vec![vec![0.0f32; eng.max_block()]; nch];
        let len = if nch == 0 { 0 } else { usize::try_from(range.len().max(0)).unwrap_or(0) };
        RangeRender {
            eng,
            bus,
            tmp,
            start: range.start,
            done: 0,
            total: len,
            latency: 0,
            passes: 0,
            body: None,
            len,
            tail_max: 0,
            tail_done: 0,
            quiet: 0,
            pitch_plan: None,
            plan_next: 0,
        }
    }

    /// tangents fork: renders the range `passes` times as playback loops it: the position wraps
    /// to the start after each pass while the free clock runs straight on (so free-running and
    /// bar-locked tracks go on as they do live, and effects ring across the seams), then a tail
    /// of at most `tail` samples past the range, until it has been silent for half a second
    /// (audio clips and free-running tracks stop there, as the transport would; instruments' last
    /// notes and effects ring out). Call before the first block.
    pub fn set_passes(&mut self, passes: u32, tail: usize) {
        self.passes = usize::try_from(passes.max(1)).unwrap_or(1);
        self.total = self.len.saturating_mul(self.passes);
        self.tail_max = if self.len == 0 { 0 } else { tail };
    }

    /// tangents fork: the passes end after `body` samples of them (none: with the last), the
    /// transport stopping there wherever the range is then; the tail follows. Call after
    /// [`RangeRender::set_passes`], before the first block.
    pub fn set_body(&mut self, body: Option<usize>) {
        self.body = body;
        self.total = self.body_len();
    }

    /// Samples of the passes, all told.
    fn body_len(&self) -> usize {
        let all = self.len.saturating_mul(self.passes.max(1));
        self.body.map_or(all, |b| b.min(all))
    }

    /// How far into the range the passes end.
    fn stop(&self) -> usize {
        match self.body_len() % self.len.max(1) {
            0 => self.len,
            w => w,
        }
    }

    /// Samples of the passes (not the tail) rendered so far, and in all.
    pub fn passes_progress(&self) -> (usize, usize) {
        let body = self.body_len();
        (self.done.min(body), body)
    }

    /// Where the next block starts, how much may follow before a wrap, and whether it is tail.
    fn place(&self) -> (Samples, usize, bool) {
        if self.passes == 0 {
            return (self.start + self.done as i64, usize::MAX, false);
        }
        let body = self.body_len();
        if self.done < body && self.len > 0 {
            let w = self.done % self.len;
            (self.start + w as i64, (self.len - w).min(body - self.done), false)
        } else {
            (self.start + self.stop() as i64 + self.done.saturating_sub(body) as i64, usize::MAX, true)
        }
    }

    /// Bar-locked and free-running tracks (tangents fork, see `free_run`; offline only the
    /// bar-locked ones differ from the timeline).
    pub fn set_free_run(&mut self, free: Option<std::sync::Arc<super::FreeRun>>) {
        self.eng.free_run = free;
    }

    /// Drum tracks playing a variation (tangents fork, see `variance`): their kits and resting
    /// controls (lanes are read from the session).
    pub fn set_variance(&mut self, variance: Option<std::sync::Arc<super::Variance>>) {
        self.eng.variance = variance;
    }
    /// Keeps the tracks `out` silences silent (tangents fork, see `midi_out`). Nothing is sent
    /// from a render: it has no `out_ns`.
    pub fn set_midi_out(&mut self, out: Option<std::sync::Arc<super::MidiOut>>) {
        self.eng.midi_out = out;
    }

    /// Plays audio loops from their pitch-keeping stretches (tangents fork, see `stretch`).
    /// tangents fork: the global modulation matrix (see `modulation`).
    pub fn set_modulation(&mut self, modulation: Option<std::sync::Arc<super::Modulation>>) {
        self.eng.modulation = modulation;
    }

    pub fn set_stretches(&mut self, stretches: Option<std::sync::Arc<super::Stretches>>) {
        self.eng.stretches = stretches;
    }

    /// Time-stretches audio tracks by `grains` (tangents fork, see `grains`).
    pub fn set_grains(&mut self, grains: Option<std::sync::Arc<super::Grains>>) {
        self.eng.grains = grains;
    }

    /// Re-pitches clip notes by `maps` (tangents fork, see `pitch_maps`): give it a
    /// [`super::PitchMaps::snapshot`], whose maps play from the start.
    pub fn set_pitch_maps(&mut self, maps: Option<std::sync::Arc<super::PitchMaps>>) {
        self.eng.pitch_maps = maps;
    }

    /// tangents fork: pitch map changes as the render plays (a progression, see `pitch_maps`):
    /// each change, in time order, is told to the table (made if there is none) just before the
    /// block it falls in, waiting for its sample on the free clock as a live change does, so a
    /// note starting from that sample on plays the new maps. A block holding two changes of one
    /// track is cut short at the second, so none is lost. Only a looped render
    /// ([`RangeRender::set_passes`]) has the free clock the changes wait on. Call after
    /// [`RangeRender::set_pitch_maps`] (the maps it starts from), before the first block.
    pub fn set_pitch_plan(&mut self, plan: Option<std::sync::Arc<[super::PitchChange]>>) {
        if plan.as_ref().is_some_and(|p| !p.is_empty()) && self.eng.pitch_maps.is_none() {
            self.eng.pitch_maps = Some(std::sync::Arc::new(super::PitchMaps::new()));
        }
        self.pitch_plan = plan.filter(|p| !p.is_empty());
        self.plan_next = 0;
    }

    /// Tells the table the plan's changes falling in the block of `n` samples from free-clock
    /// sample `clock` (a change with a lead-in: its lead-in's start); returns the block's length, cut short at a second change of one track.
    fn tell_pitch_plan(&mut self, clock: Samples, n: usize) -> usize {
        let (Some(plan), Some(maps)) = (&self.pitch_plan, &self.eng.pitch_maps) else { return n };
        let mut n = n;
        let mut told: [Option<TrackId>; 8] = [None; 8];
        let mut k = 0;
        while let Some(c) = plan.get(self.plan_next) {
            let at = self.start.saturating_add(c.at);
            // A change with a lead-in is told by its lead-in's start.
            let lead = c.lead.map(|l| super::PitchLead { from: self.start.saturating_add(l.from), ..l });
            let tell = lead.map_or(at, |l| l.from.min(at));
            if tell >= clock.saturating_add(n as i64) {
                break;
            }
            let again = told.iter().flatten().any(|t| *t == c.track);
            if tell > clock && (again || k == told.len()) {
                n = usize::try_from(tell - clock).unwrap_or(n).clamp(1, n);
                break;
            }
            maps.set_noted(c.track, (&c.maps, c.notes.clone()), Some(at), lead);
            if !again && k < told.len() {
                told[k] = Some(c.track);
                k += 1;
            }
            self.plan_next += 1;
        }
        n
    }

    /// Plays clip notes with `swing` (tangents fork, see `swing`).
    pub fn set_swing(&mut self, swing: Option<std::sync::Arc<super::Swing>>) {
        self.eng.swing = swing;
    }

    /// Plays clip notes with the tracks' time warps (tangents fork, see `warp`).
    pub fn set_warps(&mut self, warps: Option<std::sync::Arc<super::Warps>>) {
        self.eng.warps = warps;
    }

    /// The engine, for tests that hand it fake hosted plugins.
    #[cfg(test)]
    pub(crate) fn engine(&mut self) -> &mut MixEngine {
        &mut self.eng
    }

    fn render(&mut self, s: &Session, pos: Samples, n: usize) {
        match self.bus {
            Some(id) => {
                self.eng.render_bus_out(s, pos, n, id, &mut self.tmp);
            }
            None => self.eng.render(s, pos, n, &mut self.tmp),
        }
    }

    /// Renders one more block of the mix of `s` (the session given to [`RangeRender::new`]) and
    /// returns it as `(channels, n)`: the next `n` samples of the range lead each channel (none
    /// while the mix's latency is still being skipped). `None` once the range is done.
    pub fn next_block(&mut self, s: &Session) -> Option<(&[Vec<f32>], usize)> {
        let tail = self.passes > 0 && self.done >= self.total;
        if self.done >= self.total {
            let quiet = (TAIL_QUIET_S * f64::from(self.eng.sample_rate)) as usize;
            if !tail || self.tail_done >= self.tail_max || self.quiet >= quiet {
                return None;
            }
        }
        let (pos, room, past) = self.place();
        // Round the loop, as playback goes round it (seamless, see `MixEngine::loop_wrap`).
        if self.passes > 0 && self.done > 0 && !past && pos == self.start && self.done.is_multiple_of(self.len.max(1)) {
            self.eng.loop_wrap(self.start + self.len as i64, pos);
        }
        let left = if tail { self.tail_max - self.tail_done } else { self.total - self.done };
        let mut n = left.min(room).min(self.eng.max_block());
        if self.passes > 0 {
            // Past the last pass the transport has stopped: no free clock, nothing runs free.
            self.eng.free_clock = (!past).then(|| self.start + self.done as i64);
            if past {
                self.eng.free_run = None;
                let stop = self.start + self.stop() as i64;
                self.eng.clips_until = Some(stop);
                // Cut short, the clips have more notes past the stop: those are not struck.
                self.eng.notes_until = self.body.map(|_| stop);
            }
        }
        // A progression's changes in this block, told as the app tells the live table.
        if let Some(clock) = self.eng.free_clock.filter(|_| self.pitch_plan.is_some()) {
            n = self.tell_pitch_plan(clock, n);
        }
        self.render(s, pos, n);
        // Hosted plugins may only find their latency once they process, and apply it when they
        // are restarted. If one did on the first block, start over from a clean state, so that
        // block and the latency trimmed off it line up too. The head trim is the first block's:
        // a later change (an automated lookahead) moves the alignment from that block on, as in
        // playback, since the audio before it has already gone out.
        if self.eng.idle_plugins() && self.done == 0 {
            // A plugin may settle in more than one step: start over until none changes, a few
            // times at most.
            let mut settled = false;
            for _ in 0..FIRST_BLOCK_TRIES {
                self.eng.reset_and_reprepare();
                self.render(s, self.start, n);
                if !self.eng.idle_plugins() {
                    settled = true;
                    break;
                }
            }
            if !settled {
                log::warn!("a plugin's latency kept changing on the first block; the render may not line up with the timeline");
            }
        }
        if self.done == 0 {
            // The first block tells the mix's latency: render that much more and drop the head.
            self.latency = match self.bus {
                Some(b) => self.eng.bus_latency(b),
                None => self.eng.latency,
            };
            self.total = self.total.saturating_add(self.latency);
        }
        let skip = self.latency.saturating_sub(self.done).min(n);
        self.done += n;
        if tail {
            self.tail_done += n;
            let loud = self.tmp.iter().any(|c| c.iter().take(n).any(|x| x.abs() > TAIL_FLOOR));
            self.quiet = if loud { 0 } else { self.quiet + n };
        }
        if skip > 0 && skip < n {
            for c in &mut self.tmp {
                c.copy_within(skip..n, 0);
            }
        }
        Some((&self.tmp, n - skip))
    }
}

/// ITU-R BS.775 stereo fold-down of planar audio in `fmt` (C and surrounds at -3 dB, LFE dropped;
/// Ambisonics play their W channel). Mono/stereo input is returned unchanged.
pub fn fold_down_stereo(fmt: ChannelFormat, ch: &[Vec<f32>]) -> Vec<Vec<f32>> {
    if ch.len() <= 2 {
        return ch.to_vec();
    }
    let len = ch.iter().map(Vec::len).max().unwrap_or(0);
    let mut out = vec![vec![0.0f32; len]; 2];
    let sp = fmt.speakers();
    let h = std::f32::consts::FRAC_1_SQRT_2;
    for (c, src) in ch.iter().enumerate() {
        let (gl, gr) = match sp.get(c) {
            Some(x) if sp.len() == ch.len() => itu_stereo_fold(*x),
            _ if c == 0 => (h, h),
            _ => (0.0, 0.0),
        };
        for (g, dst) in [(gl, 0usize), (gr, 1)] {
            if g == 0.0 {
                continue;
            }
            if let Some(d) = out.get_mut(dst) {
                for (o, x) in d.iter_mut().zip(src.iter()) {
                    *o += x * g;
                }
            }
        }
    }
    out
}

/// Block size for clip effects in [`render_clips`].
const CLIP_FX_BLOCK: usize = 4096;
/// Most a clip effect keeps rendering past its clip's end in [`render_clips`], in seconds.
const MAX_CLIP_FX_TAIL_SECONDS: f64 = 10.0;
/// Silent lead-in run before a clip with effects so smoothed parameters (EQ) settle, in seconds
/// (the smoothers settle within ~0.3 s).
const CLIP_FX_SETTLE_SECONDS: f64 = 1.0;
/// Frames an effect advances its smoothed parameters by at a time (the EQ's chunk). Processing starts on a
/// multiple of it from the selection's start, as a render of the whole selection would, so the smoothers
/// step at the same samples.
const CLIP_FX_CHUNK: usize = 32;
/// A tail block whose peak is below this (-180 dBFS) ends a clip effect's tail.
const CLIP_FX_TAIL_FLOOR: f32 = 1e-9;

/// Render only one track's clips (no mixer processing) — Consolidate.
pub fn render_clips(s: &Session, track: TrackId, range: Range) -> Vec<Vec<f32>> {
    let Some(t) = s.track(track) else { return Vec::new() };
    let len = usize::try_from(range.len().max(0)).unwrap_or(0).min(MAX_RENDER_SAMPLES / t.channels().max(1));
    let mut out = vec![vec![0.0f32; len]; t.channels().max(1)];
    let mut scratch = Vec::new();
    // One reusable block for every clip with effects.
    let mut block: Vec<Vec<f32>> = Vec::new();
    let max_tail = s.sample_rate.samples(MAX_CLIP_FX_TAIL_SECONDS).max(0);
    for c in t.clips().iter().filter(|c| !c.muted && c.range().overlaps(&range)) {
        match clip_fx_params(s, c.id.0) {
            None => render_clip(s, c, range.start, len, &mut out, &mut scratch),
            Some(params) => {
                if block.len() != out.len() {
                    block = vec![vec![0.0f32; CLIP_FX_BLOCK]; out.len()];
                }
                let mut fx = ClipFx::new(s.sample_rate.as_f64() as f32, out.len());
                fx.configure(params);
                // The effects start from silence, so nothing comes out before the clip starts:
                // process from there through the clip and a bounded tail, not the whole selection.
                let offset = |at: Samples| usize::try_from(at.saturating_sub(range.start).max(0)).unwrap_or(usize::MAX).min(len);
                let first = offset(c.start);
                let clip_end = offset(c.end());
                let tail_end = offset(c.end().saturating_add(max_tail));
                // Smoothed parameters start at their defaults; settle them on silence, as the
                // full-span render did, so the clip opens at the configured setting.
                // (the clip's own samples start inside the first chunk when `first` is not on the grid)
                let grid = first - first % CLIP_FX_CHUNK;
                let mut lead = grid.min(usize::try_from(s.sample_rate.samples(CLIP_FX_SETTLE_SECONDS).max(0)).unwrap_or(0));
                lead -= lead % CLIP_FX_CHUNK;
                // a gain-only effect has no smoother to settle
                if !fx.has_smoothed_modules() {
                    lead = 0;
                }
                while lead > 0 {
                    let n = lead.min(CLIP_FX_BLOCK);
                    for ch in &mut block {
                        ch.fill(0.0);
                    }
                    fx.process(&mut block, n);
                    lead -= n;
                }
                let mut done = grid;
                while done < len {
                    let n = (len - done).min(CLIP_FX_BLOCK);
                    for ch in &mut block {
                        ch.fill(0.0);
                    }
                    if done < clip_end {
                        render_clip(s, c, range.start.saturating_add(done as i64), n, &mut block, &mut scratch);
                    }
                    fx.process(&mut block, n);
                    let mut peak = 0.0f32;
                    for (o, b) in out.iter_mut().zip(block.iter()) {
                        if let Some(dst) = o.get_mut(done..done + n) {
                            for (x, y) in dst.iter_mut().zip(b.iter()) {
                                *x += *y;
                                peak = peak.max(y.abs());
                            }
                        }
                    }
                    done += n;
                    if done >= clip_end && (done >= tail_end || peak < CLIP_FX_TAIL_FLOOR) {
                        break;
                    }
                }
            }
        }
    }
    out
}

/// Render one track through its inserts (pre-fader) — Commit / Freeze.
pub fn render_track_pre_fader(s: &Session, track: TrackId, range: Range) -> Vec<Vec<f32>> {
    let mut solo = s.clone();
    // Multichannel tracks render into a main mix of their own format (straight through).
    let fmt = s.track(track).map_or(ChannelFormat::Stereo, |t| if t.channels() > 2 { t.format } else { ChannelFormat::Stereo });
    solo.outputs = vec![soundcraft_model::OutputPath { name: "Out".into(), first_channel: 0, format: fmt }];
    for t in &mut solo.tracks {
        if t.id == track {
            t.mixer.volume_db = 0.0;
            t.mixer.mute = false;
            t.mixer.solo = false;
            t.mixer.output = Route::Main;
            t.mixer.pan = match t.channels() {
                1 => vec![0.0],
                _ => vec![-1.0, 1.0],
            };
            t.automation.retain(|l| matches!(l.param, AutoParam::Plugin { .. }));
            t.mixer.sends.iter_mut().for_each(|x| *x = None);
            t.mixer.surround = None;
        } else {
            t.inactive = true;
        }
    }
    let mut out = render_range(&solo, range, 1024);
    // Mono tracks: fold back to one channel (undo the centre pan law).
    if s.track(track).is_some_and(|t| t.channels() == 1)
        && let Some(l) = out.first().cloned()
    {
        let g = std::f32::consts::SQRT_2;
        out = vec![l.iter().map(|x| x * g).collect()];
    }
    out
}
