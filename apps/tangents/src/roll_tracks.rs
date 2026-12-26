//! Piano roll instruments: instrument tracks whose notes are drawn in a lane of their own, like a
//! drum track's grid but with pitches and lengths (see `app::roll_tracks`). The engine track is
//! an ordinary instrument track with one clip of hand-drawn notes; what makes it a piano roll
//! one is the tangents file (`TrackSettings::roll`), which the app mirrors into
//! [`Studio::rolls`](crate::studio::Studio) so the canvas' list of instruments leaves it out.
//!
//! They are named "keys", "keys 2" … (a name that is never a drum track's).

use crate::studio::{Res, SYNTH, Studio};
use serde_json::json;
use soundcraft_engine::model::TrackId;

/// The name of the first piano roll instrument; the others are numbered.
pub const ROLL_TRACK: &str = "keys";

impl Studio {
    /// Adds a piano roll instrument playing the built-in synth (or `instrument`), an empty clip
    /// as long as the arrangement. The app marks its kind in the same gesture.
    pub fn add_roll_track(&mut self, key: &str, instrument: Option<&str>) -> Res<TrackId> {
        self.add_roll_track_named(key, ROLL_TRACK, instrument)
    }

    /// [`Studio::add_roll_track`], called `name` (or that and the next free number).
    pub fn add_roll_track_named(&mut self, key: &str, name: &str, instrument: Option<&str>) -> Res<TrackId> {
        self.room_for_a_track()?;
        let names: Vec<String> = self.engine.session().tracks.iter().map(|t| t.name.clone()).collect();
        let name = std::iter::once(name.to_string())
            .chain((2..).map(|k| format!("{name} {k}")))
            .find(|n| !names.contains(n))
            .unwrap_or_else(|| name.into());
        let p = json!({"kind": "instrument", "format": "stereo", "name": name, "instrument": instrument.unwrap_or(SYNTH)});
        let t = self.merged(key, "track.new", &p)?;
        let track = TrackId(t["tracks"][0].as_u64().ok_or("track.new returned no track")?);
        let end = self.samples_at(self.total_ticks());
        self.merged(key, "midi.new_clip", &json!({"track": track.0, "start": 0, "length": end}))?;
        self.basics_for_new(key, track)?;
        Ok(track)
    }

    /// Deletes piano roll instrument `t` (with its notes) in gesture `key`.
    pub fn remove_roll_track(&mut self, key: &str, t: TrackId) -> Res<()> {
        if !self.is_roll_track(t) {
            return Err("not a piano roll instrument".into());
        }
        self.merged(key, "track.delete", &json!({"tracks": [t.0]}))?;
        if self.synth == t {
            self.set_active(self.active);
        }
        Ok(())
    }
}
