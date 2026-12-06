//! The engine side of tangents: builds the one-track, one-bar session and turns every edit into
//! an engine command. Nothing here knows about the window; the engine's session is the only copy
//! of the document, and everything shown is read back from it.

use serde_json::{Value, json};
use soundcraft_engine::Engine;
use soundcraft_engine::model::{ClipContent, ClipId, TrackId, b64};
use soundcraft_time::TICKS_PER_QUARTER;

/// The built-in instrument the session starts with.
pub const SYNTH: &str = "subtractive_synth";
/// One grid step: a sixteenth note.
pub const STEP_TICKS: i64 = TICKS_PER_QUARTER / 4;
/// Lowest and highest pitch in the note grid: C2..C5, with C4 = MIDI 60.
pub const LOW_PITCH: u8 = 36;
pub const HIGH_PITCH: u8 = 72;

/// The notes the session is seeded with: (pitch, step, steps long). A C minor figure.
const SEED: [(u8, i64, i64); 10] =
    [(48, 0, 2), (60, 0, 1), (63, 2, 1), (67, 4, 2), (55, 6, 1), (70, 8, 2), (67, 10, 1), (63, 12, 2), (60, 14, 1), (51, 14, 2)];

pub type Res<T> = Result<T, String>;

/// One note of the clip as the session holds it; `index` is its position in the clip's sequence,
/// which `midi.note_delete` takes.
#[derive(Clone, Copy, Debug)]
pub struct Note {
    pub index: usize,
    pub pitch: u8,
    pub start: i64,
    pub length: i64,
}

pub struct Studio {
    pub engine: Engine,
    pub track: TrackId,
    pub clip: ClipId,
}

fn run(e: &mut Engine, id: &str, params: &Value) -> Res<Value> {
    e.execute(id, params).map_err(|err| format!("{id}: {err}"))
}

impl Studio {
    /// One stereo instrument track with the built-in synth, 120 bpm in 4/4, and one MIDI clip a bar
    /// long seeded with a few notes. The session is then handed to a fresh engine so its undo
    /// history starts empty: undo can never take the track or the clip away.
    pub fn new() -> Res<Studio> {
        let mut e = Engine::default();
        run(&mut e, "event.tempo", &json!({"bpm": 120}))?;
        run(&mut e, "event.meter", &json!({"numerator": 4, "denominator": 4}))?;
        let t = run(&mut e, "track.new", &json!({"kind": "instrument", "format": "stereo", "name": "tangents", "instrument": SYNTH}))?;
        let track = t["tracks"][0].as_u64().ok_or("track.new returned no track")?;
        let bar = {
            let s = e.session();
            s.tempo.tick_to_samples(s.tempo.meter_at_tick(0).ticks_per_bar(), s.sample_rate)
        };
        let c = run(&mut e, "midi.new_clip", &json!({"track": track, "start": 0, "length": bar}))?;
        let clip = c["clip"].as_u64().ok_or("midi.new_clip returned no clip")?;
        for (pitch, step, steps) in SEED {
            let p = json!({"clip": clip, "pitch": pitch, "start_ticks": step * STEP_TICKS, "length_ticks": steps * STEP_TICKS, "velocity": 100});
            run(&mut e, "midi.note_add", &p)?;
        }
        let engine = Engine::new(e.session().clone());
        Ok(Studio { engine, track: TrackId(track), clip: ClipId(clip) })
    }

    /// An empty session (no track, no clip), on which every edit reports an error. Only a stand-in
    /// for when the real one is not at hand: iced's boot function is `Fn`, so the studio built in
    /// `main` is handed over through an `Option` that could, in principle, already be empty.
    pub fn empty() -> Studio {
        Studio { engine: Engine::default(), track: TrackId(0), clip: ClipId(0) }
    }

    /// The clip's notes, read from the session.
    pub fn notes(&self) -> Vec<Note> {
        match self.engine.session().find_clip(self.clip).map(|(_, c)| &c.content) {
            Some(ClipContent::Midi { sequence }) => {
                sequence.notes.iter().enumerate().map(|(index, n)| Note { index, pitch: n.pitch, start: n.start, length: n.length }).collect()
            }
            _ => Vec::new(),
        }
    }

    /// The clip's span on the timeline in samples (the loop range).
    pub fn clip_range(&self) -> Option<(i64, i64)> {
        self.engine.session().find_clip(self.clip).map(|(_, c)| (c.start, c.start.saturating_add(c.length)))
    }

    pub fn bpm(&self) -> f64 {
        self.engine.session().tempo.tempo_at_tick(0)
    }

    pub fn ticks_per_bar(&self) -> i64 {
        self.engine.session().tempo.meter_at_tick(0).ticks_per_bar()
    }

    /// The plugin id of the track's instrument.
    pub fn instrument(&self) -> Option<String> {
        self.engine.session().track(self.track)?.instrument.as_ref().map(|i| i.plugin.clone())
    }

    /// Adds a one-step note. `gesture` keys the undo step: every edit of one drag is one undo.
    pub fn add_note(&mut self, pitch: u8, step: i64, gesture: &str) -> Res<()> {
        let p = json!({"clip": self.clip.0, "pitch": pitch, "start_ticks": step * STEP_TICKS, "length_ticks": STEP_TICKS, "velocity": 100});
        self.engine.execute_merged("midi.note_add", &p, gesture).map(drop).map_err(|e| format!("midi.note_add: {e}"))
    }

    pub fn delete_note(&mut self, index: usize, gesture: &str) -> Res<()> {
        let p = json!({"clip": self.clip.0, "indices": [index]});
        self.engine.execute_merged("midi.note_delete", &p, gesture).map(drop).map_err(|e| format!("midi.note_delete: {e}"))
    }

    pub fn end_gesture(&mut self) {
        self.engine.end_merge();
    }

    pub fn set_instrument(&mut self, plugin: &str) -> Res<()> {
        run(&mut self.engine, "mix.instrument", &json!({"track": self.track.0, "plugin": plugin})).map(drop)
    }

    pub fn undo(&mut self) -> Res<()> {
        run(&mut self.engine, "edit.undo", &json!({})).map(drop)
    }

    pub fn redo(&mut self) -> Res<()> {
        run(&mut self.engine, "edit.redo", &json!({})).map(drop)
    }

    /// The id of an installed Surge XT VST3 instrument, from the engine's VST3 scan.
    pub fn find_surge_vst3(&mut self) -> Option<String> {
        let list = run(&mut self.engine, "engine.vst3_plugins", &json!({})).ok()?;
        list.as_array()?
            .iter()
            .find(|p| p["name"].as_str() == Some("Surge XT") && p["is_instrument"].as_bool() == Some(true))
            .and_then(|p| p["id"].as_str().map(str::to_string))
    }

    /// Stores plugin states read from the player on the track (`mix.insert_state`), so the
    /// session, a save or a bounce keeps what was changed in the plugin's own window.
    pub fn store_plugin_states(&mut self, states: soundcraft_playback::PluginStates) -> Res<()> {
        for (t, slot, data) in states {
            let slot = if slot == soundcraft_mix::INSTRUMENT_SLOT { json!("instrument") } else { json!(slot) };
            run(&mut self.engine, "mix.insert_state", &json!({"track": t.0, "slot": slot, "state": b64::encode(&data)}))?;
        }
        Ok(())
    }

    /// Renders the clip's bar offline through the engine to `path`; returns the peak in dBFS.
    pub fn bounce(&mut self, path: &std::path::Path) -> Res<f64> {
        let (start, end) = self.clip_range().ok_or("the clip is gone")?;
        let path = path.to_str().ok_or("the bounce path is not Unicode")?;
        let v = run(&mut self.engine, "file.bounce_mix", &json!({"path": path, "start": start, "end": end}))?;
        Ok(v["peak_db"].as_f64().unwrap_or(f64::NEG_INFINITY))
    }
}

/// The note under a grid cell, if any: one of that pitch overlapping the step.
pub fn note_at(notes: &[Note], pitch: u8, step: i64) -> Option<Note> {
    let (a, b) = (step * STEP_TICKS, (step + 1) * STEP_TICKS);
    notes.iter().copied().find(|n| n.pitch == pitch && n.start < b && n.start.saturating_add(n.length) > a)
}
