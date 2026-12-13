//! The drum pads' hit marks: each pad's level fader in the drum sampler's levels (the inspector
//! and the hotspots panel) lights up its track in the drum track's colour when that pad sounds,
//! at once on the hit and fading out over [`GLOW_MS`], as bright as the hit is loud (its
//! velocity), as a meter would.
//!
//! What sounds, not only what is written: the hits as the output plays them (see `playing`: the
//! heard playhead, the shuffle, the code pattern's pass, the variance's variation), and the pads
//! played live (the computer keyboard, the gamepad, pad clicks and auditions on the track's
//! channel, and a device when the track takes its input), from the notes struck on the inputs
//! (see `audition::Held`). A muted pad, or a track not heard, does not light.
//!
//! Nothing runs for it while nothing plays: during playback the playhead's frames redraw it; a
//! live hit asks for frames only until its mark has faded ([`Tangents::pad_glow_live`]).

use super::Tangents;
use crate::model::playing::{Ear, FADE_MS, level};
use soundcraft_engine::model::TrackId;
use std::time::{Duration, Instant};

/// How long a hit's mark takes to fade (milliseconds).
pub const GLOW_MS: f64 = 200.0;

/// A hit's brightness at velocity `v`: soft hits still show, loud ones are full.
fn by_velocity(v: u8) -> f32 {
    0.35 + 0.65 * f32::from(v.min(127)) / 127.0
}

/// How bright a mark is `age` after its hit: 1 at once, easing out to 0 at [`GLOW_MS`].
fn fading(age: Duration) -> f32 {
    let x = age.as_secs_f64() * 1000.0 / GLOW_MS;
    if x >= 1.0 { 0.0 } else { (1.0 - x * x) as f32 }
}

impl Tangents {
    /// Drum track `t`'s hits as `ear` hears them: (row, start, velocity), hand-placed, a code
    /// pattern's for the pass heard, or the variance's variation (see `playing`).
    pub(super) fn heard_hits(&self, t: TrackId, ear: &Ear) -> Vec<(usize, i64, i64, u8)> {
        let map = self.studio.drum_map_of(t);
        let hand = self.studio.drum_hits_full(t);
        match self.variation_marks(t) {
            Some(marks) => marks
                .iter()
                .map(|m| {
                    let v = hand.iter().find(|h| (h.0, h.1) == (m.0, m.1)).map_or(crate::studio::VELOCITY, |h| h.3);
                    (m.0, m.1, m.2, v)
                })
                .collect(),
            None => {
                let made =
                    self.heard_generated(t, ear).into_iter().filter_map(|g| map.row_of(g.pitch).map(|row| (row, g.start, g.length, g.velocity)));
                hand.iter().map(|h| (h.0, h.1, h.2, h.3)).chain(made).collect()
            }
        }
    }

    /// Per row of drum track `t`: how bright its pad's mark is now, 0 to 1.
    pub(super) fn pad_glow(&self, t: TrackId, rows: usize) -> Vec<f32> {
        let mut glow = vec![0.0_f32; rows];
        let mutes = self.studio.row_mutes_of(t);
        let map = self.studio.drum_map_of(t);
        let mut lift = |row: usize, g: f32| {
            if !mutes.get(row).copied().unwrap_or(false)
                && let Some(x) = glow.get_mut(row)
            {
                *x = x.max(g);
            }
        };
        // Played: as the output plays them.
        if let Some(ear) = self.ear()
            && self.heard_track(t)
        {
            let swing = f64::from(self.studio.swing_arc().amount_for(t));
            let fade = ear.fade * GLOW_MS / FADE_MS;
            for (row, start, _, v) in self.heard_hits(t, &ear) {
                if !map.sounds(row) {
                    continue;
                }
                let onset = soundcraft_mix::swung_tick(start as f64, swing);
                let l = level(onset, 0.0, ear.ticks, fade, ear.total as f64);
                if l > 0.0 {
                    lift(row, l * by_velocity(v));
                }
            }
        }
        // Played live: the notes struck on the inputs that reach the track.
        if !self.studio.muted(t) {
            let app = self.audition.port();
            let channel = self.studio.audition_channel(t).saturating_sub(1);
            let (target, device) = self.live_track();
            let devices = self.audition.devices();
            let ports = self.audition.feed().ports();
            let from = |port: u8, ch: u8| {
                if port == app {
                    return ch == channel;
                }
                target == Some(t) && ports.name(port).is_some_and(|n| devices.iter().any(|d| d == n) && device.as_deref().is_none_or(|d| d == n))
            };
            let within = Duration::from_secs_f64(GLOW_MS / 1000.0);
            for (pitch, v, age) in self.audition.held().struck(Instant::now(), within, from) {
                if let Some(row) = map.row_of(pitch) {
                    lift(row, fading(age) * by_velocity(v));
                }
            }
        }
        glow
    }

    /// A live hit's mark is still fading: the app draws frames until it has.
    pub(super) fn pad_glow_live(&self) -> bool {
        self.audition.held().last_strike().is_some_and(|t| t.elapsed().as_secs_f64() * 1000.0 < GLOW_MS + 50.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::roll::tests_support::app;

    #[test]
    fn a_mark_is_full_at_the_hit_and_gone_after_the_moment() {
        assert_eq!(fading(Duration::ZERO), 1.0);
        assert!(fading(Duration::from_millis(100)) > 0.5);
        assert_eq!(fading(Duration::from_millis(200)), 0.0);
        assert!(by_velocity(127) > by_velocity(40) && by_velocity(1) > 0.3);
    }

    #[test]
    fn a_pad_lights_as_it_is_heard_and_not_when_muted() {
        let mut a = app();
        let _ = a.update(crate::app::Message::AddDrumTrack);
        let d = a.studio.drums;
        let rows = crate::model::drums::ROWS.len();
        a.studio.action("h", |s, k| s.add_drum_hits(k, d, &[(5, 960, 1920, 127, 0), (6, 240, 240, 40, 0)])).unwrap();
        // Stopped, nothing struck: dark.
        assert!(a.pad_glow(d, rows).iter().all(|g| *g == 0.0));
        // The heard playhead on the hit: lit; a moment later, dimmer; after it, dark, though the
        // hit is longer than the moment.
        a.shot_play = Some(960);
        let at = a.pad_glow(d, rows)[5];
        assert!(at > 0.9, "{at}");
        a.shot_play = Some(960 + 60);
        let later = a.pad_glow(d, rows)[5];
        assert!(later > 0.0 && later < at, "{later}");
        let gone = crate::model::playing::fade_ticks(a.studio.bpm()) * GLOW_MS / FADE_MS;
        a.shot_play = Some(960 + gone.ceil() as i64 + 1);
        assert_eq!(a.pad_glow(d, rows)[5], 0.0);
        // A soft hit: dimmer.
        a.shot_play = Some(240);
        assert!(a.pad_glow(d, rows)[6] < at * 0.7);
        // Muted: no mark.
        a.shot_play = Some(960);
        a.studio.toggle_row_mute_of(d, 5);
        assert_eq!(a.pad_glow(d, rows)[5], 0.0);
    }

    #[test]
    fn a_pad_played_live_lights_by_its_velocity_and_asks_for_frames_until_it_fades() {
        let mut a = app();
        let _ = a.update(crate::app::Message::AddDrumTrack);
        let d = a.studio.drums;
        let rows = crate::model::drums::ROWS.len();
        let (ch, snare) = (a.studio.audition_channel(d), a.studio.drum_map_of(d).note(1));
        a.audition.play(ch, snare, 127, crate::app::audition::LENGTH);
        let loud = a.pad_glow(d, rows)[1];
        assert!(loud > 0.9, "{loud}");
        assert!(a.pad_glow_live());
        a.audition.play(ch, snare, 30, crate::app::audition::LENGTH);
        assert!(a.pad_glow(d, rows)[1] >= loud * 0.9, "the brightest recent hit");
        // Another channel (the synth's): not the drums'.
        let other = a.pad_glow(a.studio.synth, rows);
        assert!(other.iter().all(|g| *g == 0.0));
    }
}
