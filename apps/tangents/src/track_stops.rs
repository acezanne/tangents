//! Tracks stopped and started on the bar: the mixer's play/stop under each fader.
//!
//! A stopped track plays nothing new: its synth notes get their note-offs and ring out, its
//! audio fades out in a few milliseconds, MIDI out ends its notes too. Started while the
//! transport runs, it comes in at the next bar line, its keep-playing one-shots, long loops and
//! code patterns from their beginning; started while stopped, it plays with the rest at the next
//! start. Mute stays an instant level cut, apart from this: a stopped track that is soloed is
//! still silent.
//!
//! A performance switch like the drum row mutes: saved in the tangents file, not an undo step,
//! and played by the player from one shared table (`soundcraft_mix::Stops`). A bounce or an
//! export leaves stopped tracks out (they are muted in the copy of the session it renders), as
//! they are heard.

use crate::studio::Studio;
use soundcraft_engine::model::TrackId;
use soundcraft_mix::{Phase, Stops};
use std::sync::Arc;

impl Studio {
    /// Whether `t` is stopped (armed to start counts as stopped until it comes in).
    pub fn stopped(&self, t: TrackId) -> bool {
        self.stopped.contains(&t)
    }

    /// Whether `t` waits for the next bar line to come in.
    pub fn armed(&self, t: TrackId) -> bool {
        self.stops.phase(t) == Phase::Armed
    }

    /// Stops `t`, or starts it: on the next bar line while the transport `running`, else at the
    /// next start.
    pub fn set_stopped(&mut self, t: TrackId, on: bool, running: bool) {
        if on {
            if !self.stopped.contains(&t) {
                self.stopped.push(t);
            }
            // A group stops its channels (see `crate::multitrack`).
            for x in self.with_channels(t) {
                if !self.stops.stop(x) {
                    crate::applog::line("too many stopped tracks: this one plays on");
                }
            }
        } else {
            self.stopped.retain(|x| *x != t);
            for x in self.with_channels(t) {
                self.stops.start(x, running);
            }
        }
    }

    /// `t` and, a group, its channels.
    fn with_channels(&self, t: TrackId) -> Vec<TrackId> {
        let mut all = vec![t];
        all.extend(self.members(t));
        all
    }

    /// The stopped tracks as they play: a stopped group's channels too.
    pub fn stopped_sounding(&self) -> Vec<TrackId> {
        self.stopped.iter().flat_map(|t| self.with_channels(*t)).collect()
    }

    /// `t` plays now, whatever it was doing (a take landed on it: it is to be heard).
    pub fn play_now(&mut self, t: TrackId) {
        self.stopped.retain(|x| *x != t);
        for x in self.with_channels(t) {
            self.stops.play_now(x);
        }
    }

    /// Tracks stopped as `ids` say (a project opening): the others play.
    pub fn set_stopped_tracks(&mut self, ids: &[u64]) {
        self.stopped = ids.iter().map(|i| TrackId(*i)).filter(|t| self.engine.session().track(*t).is_some()).collect();
        self.apply_stops();
    }

    /// The stopped tracks' ids, for the tangents file.
    pub fn stopped_ids(&self) -> Vec<u64> {
        self.stopped.iter().map(|t| t.0).collect()
    }

    /// The table in line with the stopped tracks (one that went is forgotten). An armed track
    /// stays armed; a playing one is not armed again.
    pub fn apply_stops(&mut self) {
        let session = self.engine.session_arc();
        self.stopped.retain(|t| session.track(*t).is_some());
        self.stops.retain(|t| session.track(t).is_some());
        for t in session.tracks.iter().map(|t| t.id) {
            // A group's channel is stopped with its group.
            let stopped = self.stopped.contains(&t) || self.stopped.contains(&crate::multitrack::shown_as(&session, t));
            match (stopped, self.stops.phase(t)) {
                (true, p) if p != Phase::Stopped => {
                    let _ = self.stops.stop(t);
                }
                (false, Phase::Stopped) => self.stops.start(t, false),
                _ => {}
            }
        }
    }

    /// The shared table, for the player.
    pub fn stops_arc(&self) -> Arc<Stops> {
        Arc::clone(&self.stops)
    }

    /// Uses `stops` as the table (one for the app's life, whichever project is open).
    pub fn share_stops(&mut self, stops: Arc<Stops>) {
        stops.retain(|_| false);
        self.stops = stops;
        self.apply_stops();
    }
}

#[cfg(test)]
mod tests {
    use crate::studio::Studio;
    use soundcraft_mix::Phase;

    #[test]
    fn stopping_and_starting_follow_the_transport_and_tracks_that_go_are_forgotten() {
        let mut s = Studio::new().unwrap();
        let t = s.drums;
        s.set_stopped(t, true, false);
        assert!(s.stopped(t) && s.stops_arc().phase(t) == Phase::Stopped);
        s.set_stopped(t, false, true);
        assert!(!s.stopped(t) && s.armed(t), "running: armed for the bar");
        s.set_stopped(t, true, true);
        s.set_stopped(t, false, false);
        assert_eq!(s.stops_arc().phase(t), Phase::Playing, "stopped transport: plays at the next start");
        s.set_stopped(t, true, true);
        s.play_now(t);
        assert!(!s.stopped(t) && s.stops_arc().phase(t) == Phase::Playing);
        s.set_stopped_tracks(&[t.0, 999]);
        assert_eq!(s.stopped_ids(), vec![t.0], "a track that is not there is left out");
        assert!(!s.engine.can_undo(), "not an undo step");
    }
}
