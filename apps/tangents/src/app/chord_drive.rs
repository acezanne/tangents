//! The chord field's chord and the part playing as targets of the matrix: selectors (see
//! `model::matrix::zone`), so a controller, a gamepad, the performance panel (and the phone,
//! through the panel), a curve or a canvas shape can choose them.
//!
//! **Options.** The chord: off, then the basic chord of each degree the scale has (the active
//! instrument's, or the mode the field borrows: I … VII in a seven-note scale), as shift and a
//! digit choose them; while the chord lane shows the scratchpad (see `chord_panel`), off then the
//! scratchpad's chords in order (a choice then stores the chord itself, so a part recorded from
//! it plays the same chord whatever the lane shows later). The part: off (none playing), then A, B, C … in their order. A row's value,
//! through its transformer and its range, picks an option in equal zones of the travel; it stays
//! on an option a little past the zone's edges, so a value resting on an edge does not chatter.
//! The first enabled row on a selector decides it.
//!
//! **When.** Only when the option changes: a controller is read at every tick, and the option it
//! rests on when its row comes (or the project opens) is taken as where it is, not chosen; a
//! curve or a shape chooses while the song plays (its value at the playhead), from the first
//! tick it plays. A choice obeys the chord field's timing (now, next beat, next bar) as a click
//! does; a part comes in as a click on its block does, except that a controller never starts
//! the transport.
//!
//! **The hand.** A chord chosen this way is the field's choice, as by hand: a part playing
//! stops, a picked take waiting is thrown away. It never opens the progression's lane (only a
//! click, shift and a digit, or a matrix cell do), but a take already recording records it,
//! on the beat or bar it comes in.

use super::Tangents;
use crate::model::chords;
use crate::model::matrix::{self as mx, Source, Standard, What};
use std::sync::Arc;

/// The selectors, in the order [`DriveState::held`] keeps them.
const SELECTORS: [What; 2] = [What::Chord, What::Part];

/// A row driving a selector, as last built from the matrix.
#[derive(Clone, Debug)]
pub struct Drive {
    which: usize,
    row: u64,
    /// The source over its cycle (none: a controller, read live).
    signal: Option<Arc<[f32]>>,
    ratio: f64,
    st: Standard,
    min: f32,
    max: f32,
}

#[derive(Default)]
pub struct DriveState {
    /// Per selector, the option it is on as last read (none: not read yet).
    pub held: [Option<usize>; 2],
    rows: Vec<Drive>,
}

impl Tangents {
    /// The rows driving the selectors, after every change of the matrix or the document (see
    /// `apply_matrix`): the first enabled row on each with its source there.
    pub(super) fn drive_build(&mut self) {
        let mut rows: Vec<Drive> = Vec::new();
        for r in self.projects.meta.matrix.rows.iter().filter(|r| r.enabled && self.source_status(&r.source).is_none()) {
            for l in &r.targets {
                let Some(which) = SELECTORS.iter().position(|w| *w == l.target.what) else { continue };
                if rows.iter().any(|d| d.which == which) {
                    continue;
                }
                let signal = match r.source {
                    Source::Control { .. } => None,
                    _ => match self.row_signal(r) {
                        Some(s) => Some(s.into()),
                        None => continue,
                    },
                };
                rows.push(Drive { which, row: r.id, signal, ratio: self.row_ratio(r), st: r.standard(), min: l.min, max: l.max });
            }
        }
        // A selector left without a row (or with another one) starts over.
        for (which, held) in self.matrix.drive.held.iter_mut().enumerate() {
            let was = self.matrix.drive.rows.iter().find(|d| d.which == which).map(|d| d.row);
            if was != rows.iter().find(|d| d.which == which).map(|d| d.row) {
                *held = None;
            }
        }
        self.matrix.drive.rows = rows;
    }

    /// How many options selector `which` has now: off, and the chords of the scale or the parts.
    pub(super) fn selector_options(&self, which: &What) -> usize {
        match which {
            What::Chord if self.projects.meta.lane_scratch => 1 + self.projects.meta.scratchpad.len(),
            What::Chord => {
                let (root, mode) = self.key_of_active();
                let borrow = self.projects.meta.chords.borrow.clone();
                1 + chords::Scale::of(root, borrow.as_deref().unwrap_or(&mode)).map_or(0, |s| s.len())
            }
            What::Part => 1 + self.projects.meta.sections.len(),
            _ => 1,
        }
    }

    /// Option `i` of selector `which` as words: "off", "V", "part B" (numerals and part names as
    /// the chord row shows them).
    pub(super) fn selector_word(&self, which: &What, i: usize) -> String {
        let Some(k) = i.checked_sub(1) else { return "off".into() };
        match which {
            What::Chord if self.projects.meta.lane_scratch => {
                let a = self.projects.meta.scratchpad.get(k);
                a.map_or_else(|| "gone".into(), |a| self.chord_scale().and_then(|s| a.numeral(&s)).unwrap_or_else(|| a.symbol()))
            }
            What::Chord => {
                let (root, mode) = self.key_of_active();
                let borrow = self.projects.meta.chords.borrow.clone();
                chords::Scale::of(root, borrow.as_deref().unwrap_or(&mode)).map_or_else(|| format!("{}", k + 1), |s| s.numeral(k))
            }
            What::Part => self.projects.meta.sections.get(k).map_or_else(|| "gone".into(), |s| format!("part {}", s.name)),
            _ => String::new(),
        }
    }

    /// The value (0 … 1, after its transformer and range) of the row driving `d` now, if it
    /// is read now (a curve's only while the song plays).
    fn drive_value(&self, d: &Drive) -> Option<f32> {
        let raw = match &d.signal {
            None => self.live_value(d.row)?,
            Some(sig) => {
                if !self.playing() {
                    return None;
                }
                let table = self.matrix.table.as_ref()?;
                let (clock, _) = self.heard_now();
                let pos = self.shot_play.map_or_else(|| self.player.position(), |t| self.studio.samples_at(t));
                let passes = table.passes_at(self.studio.engine.session(), pos, Some(self.lap_clock(clock)));
                soundcraft_mix::sample_signal(sig, passes * d.ratio)
            }
        };
        Some(mx::Link { target: mx::Target { track: 0, what: What::Chord }, min: d.min, max: d.max }.map(d.st.apply(raw)))
    }

    /// Each tick: a selector whose row moved it to another option chooses that option.
    pub(super) fn drive_tick(&mut self) {
        if self.matrix.drive.rows.is_empty() {
            return;
        }
        for d in self.matrix.drive.rows.clone() {
            let what = &SELECTORS[d.which];
            let Some(v) = self.drive_value(&d) else {
                // A curve between plays chooses again from the first tick it plays.
                if d.signal.is_some() {
                    self.matrix.drive.held[d.which] = None;
                }
                continue;
            };
            let held = self.matrix.drive.held[d.which];
            let z = mx::zone(v, self.selector_options(what), held);
            self.matrix.drive.held[d.which] = Some(z);
            // A controller's first reading is where it rests, not a choice.
            if held == Some(z) || (held.is_none() && d.signal.is_none()) {
                continue;
            }
            match what {
                What::Chord => self.chord_by_control(z.checked_sub(1)),
                _ => {
                    let id = z.checked_sub(1).and_then(|i| self.projects.meta.sections.get(i)).map(|s| s.id);
                    self.part_by_control(id);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests;
