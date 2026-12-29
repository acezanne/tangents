use super::instances::PluginFailures;

/// What the first insert of each of tangents' own effects in a chain read in a block, with its
/// slot (tangents fork).
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Readings {
    pub brick: Option<(usize, soundcraft_dsp::BrickReading)>,
    pub tune: Option<(usize, soundcraft_dsp::TuneReading)>,
    pub dub: Option<(usize, soundcraft_dsp::DubReading)>,
    pub duck: Option<(usize, soundcraft_dsp::DuckReading)>,
    pub chop: Option<(usize, soundcraft_dsp::ChopReading)>,
    pub basics: Option<(usize, soundcraft_dsp::BasicsReading)>,
    pub amp: Option<(usize, soundcraft_dsp::AmpReading)>,
    pub contraptions: Contraptions,
}

/// What the first contraptions of a strip read (tangents fork), each with its slot (the instrument's:
/// [`crate::INSTRUMENT_SLOT`]).
pub type Contraptions = [Option<(usize, soundcraft_dsp::ContraptionReading)>; 3];

/// Takes the reading of the contraption `plugin` in slot `i`, where there is room for it.
pub(crate) fn take_contraption(held: &mut Contraptions, i: usize, plugin: &dyn soundcraft_dsp::Plugin) {
    if let (Some(free), Some(r)) = (held.iter_mut().find(|h| h.is_none()), plugin.contraption_reading()) {
        *free = Some((i, r));
    }
}

impl Readings {
    /// Takes the readings of `plugin`, just processed in slot `i`, where none is held yet.
    pub(crate) fn take(&mut self, i: usize, plugin: &dyn soundcraft_dsp::Plugin) {
        fn first<T>(held: &mut Option<(usize, T)>, i: usize, read: impl FnOnce() -> Option<T>) {
            if held.is_none() {
                *held = read().map(|r| (i, r));
            }
        }
        first(&mut self.brick, i, || plugin.brick_reading());
        first(&mut self.tune, i, || plugin.tune_reading());
        first(&mut self.dub, i, || plugin.dub_reading());
        first(&mut self.duck, i, || plugin.duck_reading());
        first(&mut self.chop, i, || plugin.chop_reading());
        first(&mut self.basics, i, || plugin.basics_reading());
        first(&mut self.amp, i, || plugin.amp_reading());
        take_contraption(&mut self.contraptions, i, plugin);
    }
}

/// Peak levels along a strip's effects (linear, the louder channel; before its fader; tangents
/// fork): what goes into its chain, and what each insert lets out. A bypassed insert, or one that
/// rests, lets out what came to it.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Stages {
    /// Into the chain (a drum track's chain a, then its b).
    pub input: [f32; 2],
    /// Out of each insert slot (a drum track's chains share the slots).
    pub out: [f32; soundcraft_model::INSERT_SLOTS],
}

impl Stages {
    fn all(&mut self) -> impl Iterator<Item = &mut f32> {
        self.input.iter_mut().chain(&mut self.out)
    }

    fn accumulate(&mut self, mut o: Stages) {
        for (p, q) in self.all().zip(o.all()) {
            *p = max_level(*p, *q);
        }
    }

    /// Insert `i` lets out `level`.
    pub(crate) fn set_out(&mut self, i: usize, level: f32) {
        if let Some(o) = self.out.get_mut(i) {
            *o = level;
        }
    }
}

/// The loudest sample of the first `frames` of `bufs`' channels.
pub(crate) fn loudest(bufs: &[Vec<f32>], frames: usize) -> f32 {
    bufs.iter().fold(0.0, |m, b| max_level(m, peak(b.get(..frames).unwrap_or(&[]))))
}

/// Peak meter values for one strip (linear, per channel). [`MixEngine`] measures one block; a
/// realtime host folds blocks together with [`StripMeter::accumulate`] so a reader polling less
/// often than blocks arrive sees the highest peak since it last looked, not just the latest block.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct StripMeter {
    /// First two channels (mono strips repeat channel 0), for stereo meters.
    pub peak: [f32; 2],
    /// Every channel of the strip (or of the main mix).
    pub peaks: Vec<f32>,
    /// Gain reduction of the first dynamics insert, dB.
    pub gain_reduction_db: f32,
    pub plugin_failures: PluginFailures,
    /// The first tg-brick insert's meters, with its slot (tangents fork). Latest wins.
    pub brick: Option<(usize, soundcraft_dsp::BrickReading)>,
    /// The first tg-tune insert's pitches, with its slot (tangents fork). Latest wins.
    pub tune: Option<(usize, soundcraft_dsp::TuneReading)>,
    /// The first tg-dub insert's tape, with its slot (tangents fork). Latest wins.
    pub dub: Option<(usize, soundcraft_dsp::DubReading)>,
    /// The first tg-duck insert's envelope, with its slot (tangents fork). Latest wins.
    pub duck: Option<(usize, soundcraft_dsp::DuckReading)>,
    /// The first tg-chop insert's state, with its slot (tangents fork). Latest wins.
    pub chop: Option<(usize, soundcraft_dsp::ChopReading)>,
    /// The first tg-basics insert's compressor, with its slot (tangents fork). Latest wins.
    pub basics: Option<(usize, soundcraft_dsp::BasicsReading)>,
    /// That tg-basics' send instance's compressor, while it runs (tangents fork, see `send_fx`).
    pub basics_send: Option<soundcraft_dsp::BasicsReading>,
    /// The first tracking tg-stack insert's tuner, with its slot (tangents fork). Latest wins.
    pub amp: Option<(usize, soundcraft_dsp::AmpReading)>,
    /// The first contraptions, the instrument among them (tangents fork). Latest wins.
    pub contraptions: Contraptions,
    /// The same of a drum track's chain b, while it sounds (tangents fork, see `drum_chains`).
    pub chain_b: Readings,
    /// The levels along its effects (tangents fork).
    pub stages: Stages,
}

impl StripMeter {
    /// What the strip's effects read, without a drum track's chain b.
    pub fn readings(&self) -> Readings {
        Readings {
            brick: self.brick,
            tune: self.tune,
            dub: self.dub,
            duck: self.duck,
            chop: self.chop,
            basics: self.basics,
            amp: self.amp,
            contraptions: self.contraptions,
        }
    }

    /// Copy another meter without reallocating once the channel count is stable.
    pub fn copy_from(&mut self, o: &StripMeter) {
        self.peak = o.peak;
        self.peaks.clone_from(&o.peaks);
        self.gain_reduction_db = o.gain_reduction_db;
        self.plugin_failures = o.plugin_failures;
        self.brick = o.brick;
        self.tune = o.tune;
        self.dub = o.dub;
        self.duck = o.duck;
        self.chop = o.chop;
        self.basics = o.basics;
        self.basics_send = o.basics_send;
        self.amp = o.amp;
        self.contraptions = o.contraptions;
        self.chain_b = o.chain_b;
        self.stages = o.stages;
    }

    /// Fold another (later) measurement in: per-channel peaks and the gain reduction keep their
    /// maximum, plugin failures take the later value (the count only grows). Allocation-free once
    /// the channel count is stable, so it can run on the audio thread every block.
    pub fn accumulate(&mut self, o: &StripMeter) {
        if self.peaks.len() != o.peaks.len() {
            // The strip's format changed (a document edit): earlier channels no longer line up.
            self.peaks.clone_from(&o.peaks);
            self.peak = o.peak;
        } else {
            for (p, q) in self.peaks.iter_mut().zip(&o.peaks) {
                *p = max_level(*p, *q);
            }
            for (p, q) in self.peak.iter_mut().zip(o.peak) {
                *p = max_level(*p, q);
            }
        }
        self.gain_reduction_db = max_level(self.gain_reduction_db, o.gain_reduction_db);
        self.plugin_failures = o.plugin_failures;
        self.brick = o.brick;
        self.tune = o.tune;
        self.dub = o.dub;
        self.duck = o.duck;
        self.chop = o.chop;
        self.basics = o.basics;
        self.basics_send = o.basics_send;
        self.amp = o.amp;
        self.contraptions = o.contraptions;
        self.chain_b = o.chain_b;
        self.stages.accumulate(o.stages);
    }

    /// Zero the levels (peaks and gain reduction) after a reader took them, keeping the channel
    /// count and the plugin failure record. Never allocates.
    pub fn reset_levels(&mut self) {
        self.peak = [0.0; 2];
        self.peaks.iter_mut().for_each(|p| *p = 0.0);
        self.gain_reduction_db = 0.0;
        self.stages = Stages::default();
    }

    pub(crate) fn measure(&mut self, bufs: &[Vec<f32>], frames: usize, gr: f32) {
        if self.peaks.len() != bufs.len() {
            self.peaks.resize(bufs.len(), 0.0);
        }
        for (p, b) in self.peaks.iter_mut().zip(bufs.iter()) {
            *p = peak(b.get(..frames).unwrap_or(&[]));
        }
        let last = self.peaks.len().saturating_sub(1);
        self.peak = [self.peaks.first().copied().unwrap_or(0.0), self.peaks.get(1.min(last)).copied().unwrap_or(0.0)];
        self.gain_reduction_db = gr;
    }
}

/// The larger of two meter levels; a NaN (from a misbehaving plugin) never wins or sticks.
fn max_level(a: f32, b: f32) -> f32 {
    match (a.is_finite(), b.is_finite()) {
        (true, true) => a.max(b),
        (true, false) => a,
        (false, true) => b,
        (false, false) => 0.0,
    }
}

fn peak(x: &[f32]) -> f32 {
    soundcraft_dsp::offline::channel_peak(x)
}
