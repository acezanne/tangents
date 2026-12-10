//! tg-space: a convolution reverb. The sound of a real (or generated) space, from its impulse
//! response, at zero latency.
//!
//! **Spaces.** The `space` parameter names a response by number: the generated spaces have
//! small numbers ([`ir::GENERATED`]); every other response (a file from the spaces folder, the
//! app's bundle or the user's own) is decoded by the host and handed over with [`publish`]
//! under a number of its own ([`ir::number_for`] its id). A space not (yet) published leaves
//! the effect dry.
//!
//! **Threads.** One worker thread serves every instance ([`start_worker`]). The parameters
//! that change the response itself (`space`, `size`, `decay`, `length`) go to it as atomics;
//! it reshapes the response (resampling it to the session's rate on the way), builds its
//! spectra and a convolver, and leaves that in a slot the audio thread takes from without
//! waiting (`try_lock`). It builds an instance's at most every [`REBUILD_GAP_MS`], so a drag
//! is followed at that rate with the latest values. In realtime nothing is built in `prepare`
//! (built-in plugins may be made on the audio thread): the effect is dry until the first build
//! arrives, a few milliseconds later. On a swap the input moves from the old convolver to the
//! new one over [`RAMP_MS`] and the old one's output fades over [`FADE_MS`]: what was played
//! before keeps ringing in the old space, what is played now sounds in the new one, and
//! nothing clicks. The old convolver goes back to the worker through a second slot: no memory
//! is freed on the audio thread. Offline (a bounce), the audio thread builds the response
//! itself, at once in `prepare` and then at most every [`REBUILD_GAP_MS`] of audio, so a bounce
//! does not depend on timing.
//!
//! The other parameters are smoothed per sample (`pre_delay`, `width`, `mix`) or per block
//! (`low_cut`, `high_cut`), on the wet signal only.

pub mod conv;
pub mod ir;
#[cfg(test)]
mod tests;

use crate::biquad::{Biquad, FilterType};
use crate::params::{Params, lin, log, param_plumbing};
use crate::util::{DelayLine, Smoother, frames_in, ms_to_samples, sane_channels, sane_sr};
use crate::{Category, ParamInfo, Plugin, PluginInfo, Unit};
use conv::Conv;
use ir::{Shape, SpaceIr};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex, OnceLock, PoisonError, Weak};
use std::time::{Duration, Instant};

/// The longest pre-delay, ms.
pub const MAX_PREDELAY_MS: f32 = 250.0;
/// An old convolver's fade after a swap, ms.
pub const FADE_MS: f32 = 300.0;
/// How long the input takes to move from the old convolver to the new one in a swap, ms.
pub const RAMP_MS: f32 = 40.0;
/// The shortest time between two rebuilds of the response, ms.
pub const REBUILD_GAP_MS: f32 = 100.0;
/// The largest space number.
pub const MAX_SPACE: u32 = 1 << 24;

static SPACE_PARAMS: [ParamInfo; 9] = [
    lin("space", "Space", 0.0, MAX_SPACE as f32, ir::DEFAULT_SPACE as f32, Unit::None),
    lin("size", "Size", 0.0, 1.0, 0.5, Unit::None),
    lin("decay", "Decay", 0.0, 1.0, 0.5, Unit::None),
    log("length", "Length", 0.1, ir::MAX_SECONDS, ir::MAX_SECONDS, Unit::Seconds),
    lin("pre_delay", "Pre-Delay", 0.0, MAX_PREDELAY_MS, 0.0, Unit::Ms),
    log("low_cut", "Low Cut", 20.0, 2000.0, 20.0, Unit::Hz),
    log("high_cut", "High Cut", 1000.0, 20000.0, 20000.0, Unit::Hz),
    lin("width", "Width", 0.0, 200.0, 100.0, Unit::Percent),
    lin("mix", "Mix", 0.0, 100.0, 30.0, Unit::Percent),
];

pub static SPACE_INFO: PluginInfo = PluginInfo {
    id: "tg-space",
    name: "tg-space",
    short_name: "tg-space",
    category: Category::Reverb,
    params: &SPACE_PARAMS,
    is_instrument: false,
    audiosuite: true,
};

// ---- the registry ----------------------------------------------------------------------------

/// The published responses (each at its own rate), read only by workers (never the audio
/// thread), so a plain lock will do. Replaced ones are dropped here, off the audio thread.
static REGISTRY: Mutex<Vec<(u32, Arc<SpaceIr>)>> = Mutex::new(Vec::new());

/// Makes `ir` the response numbered `number` (none: withdraws it). Not for the audio thread.
pub fn publish(number: u32, ir: Option<Arc<SpaceIr>>) {
    let mut r = REGISTRY.lock().unwrap_or_else(PoisonError::into_inner);
    r.retain(|(n, _)| *n != number);
    if let Some(ir) = ir {
        r.push((number, ir));
    }
}

/// Whether a response is published under `number`.
pub fn is_published(number: u32) -> bool {
    REGISTRY.lock().unwrap_or_else(PoisonError::into_inner).iter().any(|(n, _)| *n == number)
}

/// The response numbered `number`, as published (the generated ones are not; see [`base`]).
fn published(number: u32) -> Option<Arc<SpaceIr>> {
    REGISTRY.lock().unwrap_or_else(PoisonError::into_inner).iter().find(|(n, _)| *n == number).map(|(_, ir)| Arc::clone(ir))
}

// ---- building ------------------------------------------------------------------------------

/// What a convolver is built from.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Request {
    space: u32,
    rate: f32,
    shape: Shape,
}

/// A worker's memory of the generated responses it made (each once per rate).
#[derive(Default)]
struct Bases {
    generated: Vec<(u32, u32, Arc<SpaceIr>)>,
}

impl Bases {
    /// The response numbered `space`, unshaped, if there is one.
    fn base(&mut self, space: u32, rate: f32) -> Option<Arc<SpaceIr>> {
        if let Some(g) = ir::generated(space) {
            let key = (space, rate.to_bits());
            if let Some((_, _, ir)) = self.generated.iter().find(|(s, r, _)| (*s, *r) == key) {
                return Some(Arc::clone(ir));
            }
            let ir = Arc::new(g.make(rate));
            self.generated.push((space, rate.to_bits(), Arc::clone(&ir)));
            return Some(ir);
        }
        published(space)
    }
}

/// Which response a build is from: none, a generated one (the same for every worker), or a
/// published one (by its address: republished, it is another).
fn identity(space: u32, base: Option<&Arc<SpaceIr>>) -> usize {
    match base {
        None => 0,
        Some(_) if ir::generated(space).is_some() => 1,
        Some(b) => Arc::as_ptr(b) as usize,
    }
}

/// A convolver for `req` from `base` (none: no response, the effect stays dry).
fn build(base: Option<&Arc<SpaceIr>>, req: Request) -> Box<Built> {
    let conv = base.filter(|b| !b.is_empty()).map(|b| {
        let ir = ir::reshaped(b, req.rate, req.shape);
        Conv::new(Arc::new(ir.kernel()))
    });
    Box::new(Built { req, from: identity(req.space, base), conv })
}

/// A finished build: what it was for, and its convolver.
struct Built {
    req: Request,
    from: usize,
    conv: Option<Conv>,
}

/// The worker's own notes on an instance: what it built last, and when.
#[derive(Default)]
struct Side {
    done: Option<(Request, usize)>,
    last: Option<Instant>,
}

/// What the audio thread and the worker share.
struct Shared {
    side: Mutex<Side>,
    /// The wanted response: space, rate, size, decay, length (f32 bits but the space).
    space: AtomicU32,
    rate: AtomicU32,
    size: AtomicU32,
    decay: AtomicU32,
    length: AtomicU32,
    /// A build waiting for the audio thread.
    ready: Mutex<Option<Box<Built>>>,
    /// A build the audio thread is done with, for the worker to free.
    retired: Mutex<Option<Box<Built>>>,
}

impl Shared {
    fn request(&self) -> Request {
        let f = |a: &AtomicU32| f32::from_bits(a.load(Ordering::Acquire));
        Request {
            space: self.space.load(Ordering::Acquire),
            rate: f(&self.rate),
            shape: Shape { size: f(&self.size), decay: f(&self.decay), length: f(&self.length) },
        }
    }

    fn store(&self, r: Request) {
        let f = |a: &AtomicU32, v: f32| a.store(v.to_bits(), Ordering::Release);
        self.space.store(r.space, Ordering::Release);
        f(&self.rate, r.rate);
        f(&self.size, r.shape.size);
        f(&self.decay, r.shape.decay);
        f(&self.length, r.shape.length);
    }
}

/// The instances the worker serves (dropped ones fall out), and the worker.
static JOBS: Mutex<Vec<Weak<Shared>>> = Mutex::new(Vec::new());
static WORKER: OnceLock<Option<std::thread::Thread>> = OnceLock::new();

/// Starts tg-space's worker thread (once; it serves every instance). A host calls it at start,
/// off the audio thread; otherwise the first instance prepared for realtime starts it.
pub fn start_worker() -> Option<&'static std::thread::Thread> {
    WORKER.get_or_init(|| std::thread::Builder::new().name("tg-space".into()).spawn(worker).ok().map(|h| h.thread().clone())).as_ref()
}

/// The worker: for each instance, builds what is wanted (when the request or the published
/// response changed, at most every [`REBUILD_GAP_MS`]) and frees what it is done with.
fn worker() {
    let mut bases = Bases::default();
    loop {
        std::thread::park_timeout(Duration::from_millis(10));
        let jobs: Vec<Arc<Shared>> = {
            let mut j = JOBS.lock().unwrap_or_else(PoisonError::into_inner);
            j.retain(|w| w.strong_count() > 0);
            j.iter().filter_map(Weak::upgrade).collect()
        };
        for sh in jobs {
            serve(&sh, &mut bases);
        }
    }
}

fn serve(sh: &Shared, bases: &mut Bases) {
    drop(sh.retired.lock().unwrap_or_else(PoisonError::into_inner).take());
    let req = sh.request();
    if req.rate <= 0.0 {
        return;
    }
    let mut side = sh.side.lock().unwrap_or_else(PoisonError::into_inner);
    if side.last.is_some_and(|t| t.elapsed() < Duration::from_secs_f32(REBUILD_GAP_MS / 1000.0)) {
        return;
    }
    let base = bases.base(req.space, req.rate);
    // A build is for the request and the very response (republished: built again).
    let key = (req, identity(req.space, base.as_ref()));
    if side.done == Some(key) {
        return;
    }
    let built = build(base.as_ref(), req);
    let old = sh.ready.lock().unwrap_or_else(PoisonError::into_inner).replace(built);
    drop(old);
    side.done = Some(key);
    side.last = Some(Instant::now());
}

// ---- the plugin ------------------------------------------------------------------------------

pub struct Space {
    p: Params,
    sr: f32,
    ch: usize,
    offline: bool,
    shared: Arc<Shared>,
    /// Served by the worker (realtime only).
    served: bool,
    /// The playing convolver (and what it was built for), the fading one, and one waiting to
    /// go back to the worker.
    cur: Option<Box<Built>>,
    old: Option<Box<Built>>,
    spare: Option<Box<Built>>,
    fade: usize,
    fade_len: usize,
    ramp_len: usize,
    /// Offline: the samples since the last build, and the request built last.
    since_build: usize,
    pre: [DelayLine; 2],
    pre_s: Smoother,
    low: [Biquad; 2],
    high: [Biquad; 2],
    low_s: Smoother,
    high_s: Smoother,
    width: Smoother,
    mix: Smoother,
    inp: [Vec<f32>; 2],
    wet: [Vec<f32>; 2],
    wet_old: [Vec<f32>; 2],
    inp_old: [Vec<f32>; 2],
    /// Bounces built offline, kept for freeing outside `process` (in `idle`).
    #[allow(clippy::vec_box)] // the boxes move in whole, without copying the convolver
    offline_trash: Vec<Box<Built>>,
}

impl Default for Space {
    fn default() -> Self {
        Self::new()
    }
}

/// Wet-signal buffers' length: the work is done in chunks of at most this.
const CHUNK: usize = 1024;

impl Space {
    pub fn new() -> Space {
        let shared = Arc::new(Shared {
            side: Mutex::new(Side::default()),
            space: AtomicU32::new(0),
            rate: AtomicU32::new(0),
            size: AtomicU32::new(0),
            decay: AtomicU32::new(0),
            length: AtomicU32::new(0),
            ready: Mutex::new(None),
            retired: Mutex::new(None),
        });
        let mut s = Space {
            p: Params::new(&SPACE_PARAMS),
            sr: 48_000.0,
            ch: 2,
            offline: false,
            shared,
            served: false,
            cur: None,
            old: None,
            spare: None,
            fade: 0,
            fade_len: 1,
            ramp_len: 1,
            since_build: 0,
            pre: [DelayLine::default(), DelayLine::default()],
            pre_s: Smoother::new(0.0),
            low: [Biquad::default(), Biquad::default()],
            high: [Biquad::default(), Biquad::default()],
            low_s: Smoother::new(20.0),
            high_s: Smoother::new(20_000.0),
            width: Smoother::new(1.0),
            mix: Smoother::new(0.3),
            inp: [Vec::new(), Vec::new()],
            wet: [Vec::new(), Vec::new()],
            wet_old: [Vec::new(), Vec::new()],
            inp_old: [Vec::new(), Vec::new()],
            offline_trash: Vec::new(),
        };
        s.update();
        s
    }

    fn request(&self) -> Request {
        Request {
            space: self.p.v(0).round().clamp(0.0, MAX_SPACE as f32) as u32,
            rate: self.sr,
            shape: Shape { size: self.p.v(1), decay: self.p.v(2), length: self.p.v(3) },
        }
    }

    fn update(&mut self) {
        let req = self.request();
        if self.shared.request() != req {
            self.shared.store(req);
            if self.served
                && let Some(t) = WORKER.get().and_then(Option::as_ref)
            {
                t.unpark();
            }
        }
        self.pre_s.set(ms_to_samples(self.p.v(4), self.sr));
        self.low_s.set(self.p.v(5));
        self.high_s.set(self.p.v(6));
        self.width.set(self.p.v(7) / 100.0);
        self.mix.set(self.p.v(8) / 100.0);
    }

    /// The response length playing now (samples).
    fn ir_len(&self) -> usize {
        self.cur.as_ref().and_then(|b| b.conv.as_ref()).map_or(0, |c| c.kernel.len)
    }

    /// Takes a waiting build, should one be ready and the last swap be done (never waits).
    fn take_ready(&mut self) {
        if self.offline {
            let req = self.request();
            let stale = self.cur.as_ref().is_none_or(|b| b.req != req);
            let gap = ms_to_samples(REBUILD_GAP_MS, self.sr) as usize;
            if stale && self.old.is_none() && (self.cur.is_none() || self.since_build >= gap) {
                let base = Bases::default().base(req.space, req.rate);
                let b = build(base.as_ref(), req);
                self.since_build = 0;
                self.swap_in(b);
            }
            return;
        }
        if let Some(spare) = self.spare.take() {
            match self.shared.retired.try_lock() {
                Ok(mut slot) if slot.is_none() => *slot = Some(spare),
                _ => self.spare = Some(spare),
            }
        }
        if self.old.is_some() || self.spare.is_some() {
            return;
        }
        let Ok(mut slot) = self.shared.ready.try_lock() else { return };
        if let Some(b) = slot.take() {
            drop(slot);
            // The same as playing (the worker's first build, after the one made in `prepare`):
            // kept as it is.
            if self.cur.as_ref().is_some_and(|c| (c.req, c.from) == (b.req, b.from)) {
                self.spare = Some(b);
            } else {
                self.swap_in(b);
            }
        }
    }

    fn swap_in(&mut self, b: Box<Built>) {
        if let Some(cur) = self.cur.take() {
            if cur.conv.is_some() {
                self.old = Some(cur);
                self.fade = self.fade_len;
            } else {
                self.retire(cur);
            }
        }
        self.cur = Some(b);
    }

    fn retire(&mut self, b: Box<Built>) {
        if self.offline {
            self.offline_trash.push(b);
        } else {
            self.spare = Some(b);
        }
    }

    /// Builds what is wanted now and installs it at once, no fade (outside `process`).
    fn build_now(&mut self) {
        let req = self.request();
        let base = Bases::default().base(req.space, req.rate);
        self.cur = Some(build(base.as_ref(), req));
        self.old = None;
        self.since_build = 0;
    }

    /// Processes up to [`CHUNK`] frames from `at`.
    fn chunk(&mut self, io: &mut [Vec<f32>], ch: usize, at: usize, n: usize) {
        // The input, pre-delayed.
        for i in 0..n {
            let l = io.first().and_then(|b| b.get(at + i)).copied().filter(|v| v.is_finite()).unwrap_or(0.0);
            let r = if ch > 1 { io.get(1).and_then(|b| b.get(at + i)).copied().filter(|v| v.is_finite()).unwrap_or(0.0) } else { l };
            let d = self.pre_s.next() + 1.0;
            for (c, x) in [l, r].into_iter().enumerate() {
                self.pre[c].push(x);
                self.inp[c][i] = self.pre[c].read(d);
            }
        }
        // In a swap, the input moves from the old convolver to the new one over [`RAMP_MS`]:
        // where the two responses differ, a sudden move would sound the difference's
        // response to a step (a click); a smooth one keeps it below hearing.
        if self.old.is_some() {
            let ramp = self.ramp_len as f32;
            for i in 0..n {
                let elapsed = (self.fade_len - self.fade.saturating_sub(i)) as f32;
                let a = if elapsed >= ramp { 1.0 } else { 0.5 - 0.5 * (std::f32::consts::PI * elapsed / ramp).cos() };
                for c in 0..2 {
                    self.inp_old[c][i] = self.inp[c][i] * (1.0 - a);
                    self.inp[c][i] *= a;
                }
            }
        }
        let [wl, wr] = &mut self.wet;
        match self.cur.as_mut().and_then(|b| b.conv.as_mut()) {
            Some(c) => c.process([&self.inp[0][..n], &self.inp[1][..n]], [&mut wl[..n], &mut wr[..n]], n),
            None => {
                wl[..n].fill(0.0);
                wr[..n].fill(0.0);
            }
        }
        if let Some(old) = self.old.as_mut().and_then(|b| b.conv.as_mut()) {
            let [ol, or] = &mut self.wet_old;
            old.process([&self.inp_old[0][..n], &self.inp_old[1][..n]], [&mut ol[..n], &mut or[..n]], n);
            for i in 0..n {
                let g = 0.5 - 0.5 * (std::f32::consts::PI * self.fade as f32 / self.fade_len as f32).cos();
                self.fade = self.fade.saturating_sub(1);
                wl[i] += ol[i] * g;
                wr[i] += or[i] * g;
            }
            if self.fade == 0
                && let Some(b) = self.old.take()
            {
                self.retire(b);
            }
        }
        // Tone, per block.
        let (lo, hi) = (self.low_s.advance(n), self.high_s.advance(n));
        let sr = self.sr;
        for c in 0..2 {
            self.low[c].set(FilterType::HighPass, lo, 0.707, 0.0, sr);
            self.high[c].set(FilterType::LowPass, hi.min(0.45 * sr), 0.707, 0.0, sr);
        }
        let open = (lo <= 20.5, hi >= 19_999.0);
        for i in 0..n {
            let mut y = [self.wet[0][i], self.wet[1][i]];
            for c in 0..2 {
                if !open.0 {
                    y[c] = self.low[c].process_sample(y[c]);
                }
                if !open.1 {
                    y[c] = self.high[c].process_sample(y[c]);
                }
            }
            let w = self.width.next();
            let (m, s) = (0.5 * (y[0] + y[1]), 0.5 * (y[0] - y[1]) * w);
            let mix = self.mix.next();
            let wet = [m + s, m - s];
            for (c, b) in io.iter_mut().take(ch).enumerate() {
                let w = if ch == 1 { m } else { wet[c % 2] };
                if let Some(x) = b.get_mut(at + i) {
                    let dry = if x.is_finite() { *x } else { 0.0 };
                    *x = dry * (1.0 - mix) + w * mix;
                }
            }
        }
    }
}

impl Plugin for Space {
    param_plumbing!(SPACE_INFO);

    fn prepare(&mut self, sample_rate: f32, _max_block: usize, channels: usize) {
        self.sr = sane_sr(sample_rate);
        self.ch = sane_channels(channels);
        let sr = self.sr;
        self.pre.iter_mut().for_each(|d| d.allocate(ms_to_samples(MAX_PREDELAY_MS, sr) as usize + 4));
        for v in [&mut self.inp, &mut self.inp_old, &mut self.wet, &mut self.wet_old] {
            v.iter_mut().for_each(|b| *b = vec![0.0; CHUNK]);
        }
        self.fade_len = ms_to_samples(FADE_MS, sr).max(1.0) as usize;
        self.ramp_len = (ms_to_samples(RAMP_MS, sr) as usize).clamp(1, self.fade_len);
        self.pre_s.set_time(80.0, sr);
        self.low_s.set_time(30.0, sr);
        self.high_s.set_time(30.0, sr);
        self.width.set_time(30.0, sr);
        self.mix.set_time(30.0, sr);
        self.update();
        if self.offline {
            // A bounce builds its response here, at once.
            self.build_now();
        } else {
            // Realtime (perhaps on the audio thread: built-in plugins are made where the
            // session renders): the worker builds it; until then the effect is dry.
            if self.cur.as_ref().is_some_and(|b| b.req.rate != self.sr) {
                self.cur = None;
            }
            if !self.served {
                JOBS.lock().unwrap_or_else(PoisonError::into_inner).push(Arc::downgrade(&self.shared));
                self.served = true;
            }
            if let Some(t) = start_worker() {
                t.unpark();
            }
        }
        self.reset();
    }

    fn set_offline(&mut self, offline: bool) {
        self.offline = offline;
    }

    fn reset(&mut self) {
        self.pre.iter_mut().for_each(DelayLine::clear);
        self.low.iter_mut().chain(self.high.iter_mut()).for_each(Biquad::reset);
        if let Some(c) = self.cur.as_mut().and_then(|b| b.conv.as_mut()) {
            c.reset();
        }
        if let Some(b) = self.old.take() {
            self.retire(b);
        }
        for s in [&mut self.pre_s, &mut self.low_s, &mut self.high_s, &mut self.width, &mut self.mix] {
            s.snap();
        }
    }

    fn process(&mut self, io: &mut [Vec<f32>], frames: usize) {
        let ch = self.ch.min(io.len());
        if ch == 0 || self.inp_old[0].is_empty() {
            return;
        }
        let frames = frames_in(io, frames, ch);
        let mut at = 0;
        while at < frames {
            self.take_ready();
            let n = (frames - at).min(CHUNK);
            self.chunk(io, ch, at, n);
            self.since_build = self.since_build.saturating_add(n);
            at += n;
        }
    }

    fn idle(&mut self) {
        self.offline_trash.clear();
    }

    fn tail_samples(&self) -> usize {
        self.ir_len() + ms_to_samples(MAX_PREDELAY_MS, self.sr) as usize + self.fade_len
    }
}
