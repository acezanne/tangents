//! The picture behind the window: its button (bottom-left: spectrum, waveform, drift, off, in
//! turn, kept app-wide in `prefs.json`) and its upkeep. Each upkeep tick reads the player's scope
//! (the main output's latest samples) and moves the style shown on (`ui::spectrum`): the FFT only
//! for the spectrum and drift, nothing at all when off. Frames are asked for only while
//! something shows (see `Tangents::subscription`).

use super::Tangents;
use crate::model::project::Visual;
use crate::ui::spectrum::{Analyzer, Drift, FFT_N, Picture, Wave};
use soundcraft_playback::scope::Scope;
use std::sync::Arc;
use std::time::Instant;

pub struct Spectrum {
    pub style: Visual,
    pub analyzer: Analyzer,
    pub wave: Wave,
    pub drift: Drift,
    scope: Arc<Scope>,
    buf: Vec<f32>,
    /// The scope's sample count last read: unchanged means nothing new sounded.
    seen: u64,
    last: Option<Instant>,
    /// Shows a fixed signal (screenshots): the scope is not read.
    pub frozen: bool,
}

impl Spectrum {
    /// Reads `scope` from now on (the output was reopened).
    pub fn set_scope(&mut self, scope: Arc<Scope>) {
        self.scope = scope;
        self.seen = 0;
    }

    /// The scope read.
    #[cfg(test)]
    pub fn scope(&self) -> Arc<Scope> {
        Arc::clone(&self.scope)
    }

    pub fn new(scope: Arc<Scope>, style: Visual) -> Spectrum {
        Spectrum {
            style,
            analyzer: Analyzer::default(),
            wave: Wave::default(),
            drift: Drift::default(),
            scope,
            buf: vec![0.0; FFT_N],
            seen: 0,
            last: None,
            frozen: false,
        }
    }

    /// Shows `style` from now on, from nothing.
    pub fn set_style(&mut self, style: Visual) {
        self.style = style;
        self.analyzer = Analyzer::default();
        self.wave = Wave::default();
        self.drift = Drift::default();
    }

    /// Whether frames are needed: something shows.
    pub fn live(&self) -> bool {
        match self.style {
            Visual::Spectrum => self.analyzer.showing(),
            Visual::Scope => self.wave.showing(),
            Visual::Drift => self.analyzer.showing() || self.drift.showing(),
            Visual::Off => false,
        }
    }

    /// One upkeep tick at `now`, the session at `rate` Hz.
    pub fn tick(&mut self, now: Instant, rate: f32) {
        let dt = self.last.map_or(0.0, |t| now.duration_since(t).as_secs_f32()).min(0.25);
        self.last = Some(now);
        if self.style == Visual::Off || self.frozen {
            return;
        }
        // Silent and settled: nothing to read or move.
        let written = self.scope.read(&mut self.buf);
        let fresh = written != self.seen;
        self.seen = written;
        self.step(fresh, rate, dt);
    }

    /// Moves the style shown `dt` on, with the samples in `buf` when `fresh`.
    fn step(&mut self, fresh: bool, rate: f32, dt: f32) {
        let samples = fresh.then_some(&self.buf[..]);
        match self.style {
            Visual::Spectrum => self.analyzer.step(samples, rate, dt),
            Visual::Scope => self.wave.step(samples, dt),
            Visual::Drift => {
                self.analyzer.step(samples, rate, dt);
                self.drift.step(self.analyzer.levels(), dt);
            }
            Visual::Off => {}
        }
    }

    /// Settles on `signal` at once (screenshots): drift as after a few seconds of it.
    pub fn show(&mut self, signal: &[f32], rate: f32) {
        self.frozen = true;
        let n = signal.len().min(FFT_N);
        self.buf[FFT_N - n..].copy_from_slice(&signal[signal.len() - n..]);
        match self.style {
            Visual::Drift => {
                // The signal's start moved on a little each step, so the peaks breathe.
                for _ in 0..80 {
                    self.step(true, rate, 0.05);
                    self.buf.rotate_left(97);
                }
            }
            _ => self.step(true, rate, 10.0),
        }
    }

    /// What the layer draws.
    pub fn picture(&self) -> Picture<'_> {
        match self.style {
            Visual::Spectrum => Picture::Spectrum(self.analyzer.levels()),
            Visual::Scope => Picture::Scope(&self.wave.points, self.wave.gain),
            Visual::Drift => Picture::Drift(&self.drift.points),
            Visual::Off => Picture::None,
        }
    }
}

impl Tangents {
    /// The picture's button: the next style (or off), kept for next time.
    pub(super) fn next_visual(&mut self) {
        let next = self.spectrum.style.next();
        self.spectrum.set_style(next);
        if let Some(store) = &self.projects.store {
            let mut prefs = store.prefs();
            prefs.set_visual(next);
            let r = store.write_prefs(&prefs);
            self.report(r);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::Spectrum;
    use crate::model::project::Visual;
    use crate::ui::spectrum::{FFT_N, demo_signal};
    use soundcraft_playback::scope::Scope;
    use std::sync::Arc;

    #[test]
    fn each_style_shows_the_signal_and_off_shows_nothing() {
        let rate = 48_000.0;
        let sig = demo_signal(rate, FFT_N);
        for style in Visual::ALL {
            let mut s = Spectrum::new(Arc::new(Scope::new()), style);
            s.show(&sig, rate);
            assert_eq!(s.live(), style != Visual::Off, "{style:?}");
        }
        let mut s = Spectrum::new(Arc::new(Scope::new()), Visual::Drift);
        s.show(&sig, rate);
        assert!(s.drift.points.len() > 20, "{}", s.drift.points.len());
        let mut s = Spectrum::new(Arc::new(Scope::new()), Visual::Scope);
        s.show(&sig, rate);
        assert!(s.wave.points.iter().any(|v| v.abs() > 0.2));
    }

    #[test]
    fn silence_lets_each_style_fade_to_nothing() {
        let rate = 48_000.0;
        let sig = demo_signal(rate, FFT_N);
        for style in [Visual::Spectrum, Visual::Scope, Visual::Drift] {
            let mut s = Spectrum::new(Arc::new(Scope::new()), style);
            s.show(&sig, rate);
            for _ in 0..200 {
                s.step(false, rate, 0.05);
            }
            assert!(!s.live(), "{style:?} still showing after ten seconds of silence");
        }
    }
}
