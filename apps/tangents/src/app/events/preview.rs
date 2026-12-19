//! The events lane's loop heard before it is applied: once picked (or moved, or resized, when
//! the pointer lets go) it sounds at once, looping, as ✓ would make it sound, with no step in
//! the history and no change to the document; ✓ applies it as before, ✕ (or esc, or the lane
//! hidden) lets it go and the sound is as it was.
//!
//! What is heard: the loop's chords, looping as a part would play them (the sections' preview,
//! as a chord take's pick is heard; never over a chord take or a part playing), and its curves
//! (bound controls, controllers a matrix row reads) on their targets through live connections
//! of the matrix, as auto-automate's pick is heard: playing, in phase with the song as the kept
//! row would be; stopped, from the pick on at the tempo. Notes and audio in the loop would only
//! sound applied on a new track (or in place of a track's own): they are heard once ✓ applies
//! them.

use super::super::Tangents;
use super::Cat;
use crate::model::autoauto::Region;
use crate::model::matrix::Cycle;
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};

/// A curve heard: its piece (x 0 … 1 across a cycle, travel), its cycle, its live cell.
struct Voice {
    curve: Vec<(f64, f32)>,
    cycle: Cycle,
    cell: Arc<AtomicU32>,
}

/// The loop picked, heard.
pub struct Heard {
    /// The loop it is.
    of: Region,
    voices: Vec<Voice>,
    /// Its chords play (the sections' preview).
    chords: bool,
    /// The wall second it began (stopped, the curves loop from it).
    began: f64,
}

/// A curve's travel at `x` (0 … 1 across its cycle): linear between its points.
fn travel(pts: &[(f64, f32)], x: f64) -> f32 {
    let i = pts.partition_point(|p| p.0 <= x);
    match (i.checked_sub(1).and_then(|j| pts.get(j)), pts.get(i)) {
        (Some(a), Some(b)) if b.0 - a.0 > 1e-12 => a.1 + (b.1 - a.1) * ((x - a.0) / (b.0 - a.0)) as f32,
        (Some(a), _) => a.1,
        (None, Some(b)) => b.1,
        (None, None) => 0.0,
    }
}

impl Tangents {
    /// The loop heard, if one is.
    pub(in crate::app) fn events_heard(&self) -> Option<Region> {
        self.events.preview.as_ref().map(|h| h.of)
    }

    /// The loop picked now heard (what was heard before let go first).
    pub(in crate::app) fn events_preview(&mut self) {
        self.events_unpreview();
        let Some(r) = self.events.region else { return };
        let mut voices = Vec::new();
        for cat in [Cat::Controls, Cat::Controllers] {
            for take in self.events_loop_takes(r, cat).0 {
                let Some(curve) = take.curve else { continue };
                let cell = super::super::movement::mod_cell(travel(&curve, 0.0));
                for t in take.links {
                    self.matrix.preview.push((t, Arc::clone(&cell)));
                }
                voices.push(Voice { curve, cycle: take.cycle, cell });
            }
        }
        let steps = self.events_loop_steps(r);
        let chords = !steps.is_empty() && {
            let at = self.events_song_at(r);
            self.events_chords_heard(Some((steps, r.beats(), at)))
        };
        let curves = !voices.is_empty();
        self.events.preview = Some(Heard { of: r, voices, chords, began: self.events_secs() });
        if curves {
            self.events_preview_tick();
            self.apply_matrix();
        }
    }

    /// The loop no longer heard: its connections gone, the chords as chosen by hand again.
    pub(in crate::app) fn events_unpreview(&mut self) {
        let Some(h) = self.events.preview.take() else { return };
        if !h.voices.is_empty() {
            self.matrix.preview.retain(|(_, c)| !h.voices.iter().any(|v| Arc::ptr_eq(&v.cell, c)));
            self.apply_matrix();
        }
        if h.chords {
            self.events_chords_heard(None);
        }
    }

    /// Each tick: the curves heard where the loop is now.
    pub(in crate::app) fn events_preview_tick(&mut self) {
        let Some(h) = self.events.preview.as_ref().filter(|h| !h.voices.is_empty()) else { return };
        let playing = self.sec_playing();
        let song = self.sec_beat();
        let since = (self.events_secs() - h.began).max(0.0) * self.studio.bpm() / 60.0;
        for v in &h.voices {
            let into = if playing { song - v.cycle.at } else { since };
            let x = (into / v.cycle.beats.max(1e-9)).rem_euclid(1.0);
            v.cell.store(travel(&v.curve, x).to_bits(), Ordering::Relaxed);
        }
    }

    /// Whether the loop's curves are heard (the upkeep tick moves them while stopped).
    pub(in crate::app) fn events_preview_live(&self) -> bool {
        self.events.preview.as_ref().is_some_and(|h| !h.voices.is_empty())
    }
}
