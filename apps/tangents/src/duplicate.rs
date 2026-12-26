//! A track's copy, made by the engine's `track.duplicate`: the whole track as the session holds
//! it — instrument and its parameters, clips (hits, notes, generated notes, audio clips on the
//! same file), the insert chain with every parameter, bypass and plugin state, sends, fader,
//! pan, mute, solo, automation — inserted right after it in the session. Every list tangents
//! shows reads the session's order and the newest on top (drum and audio tracks) or in order
//! (instruments), so the copy shows directly above its source, or right after it among the
//! instruments. The app copies what tangents keeps outside the session (see `app::duplicate`).
//!
//! The copy's name keeps it the same kind: a drum track's is the next free "drums N" (the name
//! is what makes an added drum track one), anything else's is "<name> copy".

use crate::drum_tracks::{is_extra, is_extra_name};
use crate::studio::{DRUM_TRACK, Res, Studio};
use serde_json::json;
use soundcraft_engine::model::TrackId;

/// The name of a copy of a track named `name` (`drums`: a drum track), free among `taken`.
pub fn copy_name(name: &str, drums: bool, taken: &[String]) -> String {
    let free = |n: &String| !taken.contains(n);
    if drums {
        return (2..).map(|n| format!("{DRUM_TRACK} {n}")).find(free).unwrap_or_else(|| format!("{DRUM_TRACK} 99"));
    }
    let base = format!("{name} copy");
    std::iter::once(base.clone()).chain((2..).map(|n| format!("{base} {n}"))).find(|n| free(n) && !is_extra_name(n)).unwrap_or(base)
}

impl Studio {
    /// Copies track `t` in gesture `key` (see the module notes) and returns the copy. `states`:
    /// the source's hosted plugins as they are now (read from the player), stored on the copy,
    /// so what was changed only in a plugin's own window comes along too.
    pub fn duplicate_track(&mut self, key: &str, t: TrackId, states: soundcraft_playback::PluginStates) -> Res<TrackId> {
        self.room_for_a_track()?;
        let s = self.engine.session();
        let src = s.track(t).ok_or("no such track")?;
        let drums = t == self.base_drums || (src.instrument.is_some() && is_extra(src));
        let taken: Vec<String> = s.tracks.iter().map(|x| x.name.clone()).collect();
        let name = copy_name(&src.name, drums, &taken);
        let marked = !src.comments.is_empty();
        let r = self.merged(key, "track.duplicate", &json!({"tracks": [t.0]}))?;
        let copy = r["tracks"][0].as_u64().ok_or("track.duplicate returned no track")?;
        self.merged(key, "track.rename", &json!({"track": copy, "name": name}))?;
        if marked {
            // The canvas mark lives on the first instrument's comments: the copy has none.
            self.merged(key, "track.comments", &json!({"track": copy, "comments": ""}))?;
        }
        for (_, slot, data) in states.into_iter().filter(|s| s.0 == t) {
            let slot = if slot == soundcraft_mix::INSTRUMENT_SLOT { json!("instrument") } else { json!(slot) };
            let p = json!({"track": copy, "slot": slot, "state": soundcraft_engine::model::b64::encode(&data)});
            self.merged(key, "mix.insert_state", &p)?;
        }
        // (Its gain is kept by the track's number.)
        self.set_gain(key, TrackId(copy), self.gain(t))?;
        if drums {
            // (So are its rows on chain b, see `drum_fx`.)
            self.set_rows_b(key, TrackId(copy), self.rows_b(t))?;
        }
        self.copy_knocks(key, t, TrackId(copy))?;
        Ok(TrackId(copy))
    }
}

#[cfg(test)]
mod tests {
    use super::copy_name;

    #[test]
    fn a_copy_keeps_its_kind_by_name() {
        let taken: Vec<String> = ["drums", "drums 2", "synth", "synth copy", "bass"].map(String::from).to_vec();
        assert_eq!(copy_name("drums", true, &taken), "drums 3");
        assert_eq!(copy_name("drums 2", true, &taken), "drums 3");
        assert_eq!(copy_name("bass", false, &taken), "bass copy");
        assert_eq!(copy_name("synth", false, &taken), "synth copy 2");
        assert!(!crate::drum_tracks::is_extra_name(&copy_name("drums 2 melody", false, &taken)));
    }
}
