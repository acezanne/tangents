//! The spectrum behind the window: its switch (bottom-left button, kept app-wide in `prefs.json`)
//! and its upkeep. Each upkeep tick reads the player's scope (the main output's latest samples)
//! and moves the analyser on (`ui::spectrum`). Frames are asked for only while it is on and
//! something sounds or still fades (see `Tangents::subscription`).

use super::Tangents;
use crate::ui::spectrum::{Analyzer, FFT_N};
use soundcraft_playback::scope::Scope;
use std::sync::Arc;
use std::time::Instant;

pub struct Spectrum {
    pub on: bool,
    pub analyzer: Analyzer,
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

    pub fn new(scope: Arc<Scope>, on: bool) -> Spectrum {
        Spectrum { on, analyzer: Analyzer::default(), scope, buf: vec![0.0; FFT_N], seen: 0, last: None, frozen: false }
    }

    /// Whether frames are needed: on, and showing something.
    pub fn live(&self) -> bool {
        self.on && self.analyzer.showing()
    }

    /// One upkeep tick at `now`, the session at `rate` Hz.
    pub fn tick(&mut self, now: Instant, rate: f32) {
        let dt = self.last.map_or(0.0, |t| now.duration_since(t).as_secs_f32()).min(0.25);
        self.last = Some(now);
        if !self.on || self.frozen {
            return;
        }
        let written = self.scope.read(&mut self.buf);
        let fresh = written != self.seen;
        self.seen = written;
        self.analyzer.step(fresh.then_some(&self.buf[..]), rate, dt);
    }

    /// Settles on `signal` at once (screenshots).
    pub fn show(&mut self, signal: &[f32], rate: f32) {
        self.frozen = true;
        self.analyzer.step(Some(signal), rate, 10.0);
    }
}

impl Tangents {
    /// The spectrum's button: on or off, kept for next time.
    pub(super) fn toggle_spectrum(&mut self) {
        self.spectrum.on = !self.spectrum.on;
        if !self.spectrum.on {
            self.spectrum.analyzer = Analyzer::default();
        }
        if let Some(store) = &self.projects.store {
            let mut prefs = store.prefs();
            prefs.spectrum = self.spectrum.on;
            let r = store.write_prefs(&prefs);
            self.report(r);
        }
    }
}
