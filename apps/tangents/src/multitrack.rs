//! Multitrack recording, stage 2: an audio track's recording helper can record several input
//! channels at once (the same bars, the same trim as a single take: one take of several
//! channels), and the track becomes a **group**.
//!
//! **What a group is in the session.** The track the owner sees is the engine's folder track
//! (`TrackKind::Folder`, the same track id the audio track had: its strip, its effects, sends,
//! colour and settings stay): its input reads a bus of its own, the group's sum. Each recorded
//! channel is an ordinary engine audio track (mono, hidden), a member of the folder
//! (`Track::folder`), its output on that bus, playing its take as any audio track plays a take.
//! So the folder's strip (volume, pan, mute, solo, sends, effects, tg-chop) works on the summed
//! channels live, and each channel's own strip is the group's submixer: its level and pan move
//! live, are undo steps as any fader's, and are automatable and mappable as any track's (they
//! are real tracks). The grouping is the session's own (its folder and parent fields), so it
//! saves and undoes with the rest; tangents keeps only each channel's input number and its mute
//! and solo within the group in its own file ([`crate::model::settings::Group`]).
//!
//! **Mute and solo within the group.** The engine's solo is the whole project's: a soloed
//! channel would silence every other track. A channel's solo is the group's own instead: it
//! silences the group's other channels, nothing else. Tangents keeps each channel's mute and
//! solo and sets the engine track's mute to what is heard ([`heard`]), in the same undo step.
//! The group's own solo (its strip's) solos the group: the engine counts a folder's members as
//! soloed with it (see `soundcraft_mix::routing`).
//!
//! **Hidden.** Members are never shown as tracks of their own: [`is_member`] is the one test
//! every listing of tracks uses (mixer strips, tabs, navigation, stems, unrolling, the command
//! line, the phone, history...). They show only as the group's stacked lanes and submixer.
//!
//! **Alike.** Everything about how an audio track plays (loop or one-shot, length, start, window
//! and phase, stretch, keep pitch and transposition, keep playing, stopping) is the group's and
//! is applied to every member alike ([`Studio::playing_tracks`]), so the channels stay sample-aligned.
//!
//! **Room.** A group is one of the sixteen tracks; its channels live apart, at most
//! [`MAX_CHANNELS`] in all the groups together (the player's per-track tables have room for them).

use crate::model::settings::{Chan, Rec};
use crate::studio::{MAX_TRACKS, Res, Studio};
use serde_json::json;
use soundcraft_engine::model::{ChannelFormat, Route, Session, Track, TrackId, TrackKind};

/// The most input channels a take records at once (the recorder's meters' count).
pub const MAX_PICKS: usize = soundcraft_playback::record::PEAK_CHANNELS;
/// The most channels in all the groups together.
pub const MAX_CHANNELS: usize = 48;
// Every per-track table an audio track can use has a slot for each track and each channel.
const _: () = assert!(
    soundcraft_mix::GRAIN_TRACKS >= MAX_TRACKS + MAX_CHANNELS
        && soundcraft_mix::FREE_RUN_TRACKS >= MAX_TRACKS + MAX_CHANNELS
        && soundcraft_mix::STOP_TRACKS >= MAX_TRACKS + MAX_CHANNELS
);

/// The input channels picked in `rec`, from 0, within a device of `n` channels.
pub fn picks(rec: &Rec, n: usize) -> Vec<usize> {
    (0..n.min(MAX_PICKS)).filter(|i| rec.picks & (1 << i) != 0).collect()
}

/// `rec` with input channel `i` picked or not.
pub fn toggle_pick(rec: &mut Rec, i: usize) {
    if i < MAX_PICKS {
        rec.picks ^= 1 << i;
    }
}

/// A group's channel: a track inside a folder (tangents makes folders only for groups).
pub fn is_member(t: &Track) -> bool {
    t.folder.is_some()
}

/// A group: a folder track.
pub fn is_group(t: &Track) -> bool {
    t.kind == TrackKind::Folder
}

/// The channels of group `g` in `s`, in the session's order.
pub fn members_in(s: &Session, g: TrackId) -> Vec<TrackId> {
    s.tracks.iter().filter(|t| t.folder == Some(g)).map(|t| t.id).collect()
}

/// The track `t` is shown as: its group, if it is a channel of one, else itself.
pub fn shown_as(s: &Session, t: TrackId) -> TrackId {
    s.track(t).and_then(|x| x.folder).unwrap_or(t)
}

/// Each channel heard muted: its own mute, or another channel of the group soloed and not it.
pub fn heard(chans: &[Chan]) -> Vec<bool> {
    let any = chans.iter().any(|c| c.solo);
    chans.iter().map(|c| c.mute || (any && !c.solo)).collect()
}

/// The channel's label in the lane, the submixer and the menus: its input's number.
pub fn label(c: &Chan) -> String {
    format!("{}", c.input + 1)
}

/// Where free-clock sample `p` sounds in the arrangement (samples): the arrangement runs from
/// `loop_start` for `loop_len` samples, its first bar at free-clock `origin`.
pub fn arranged(p: i64, origin: i64, (loop_start, loop_len): (i64, i64)) -> i64 {
    loop_start + (p - origin).rem_euclid(loop_len.max(1))
}

/// A free bus name from `base` ("… group", "… group 2"...).
fn free_bus(s: &Session, base: &str) -> String {
    (1..100).map(|n| if n == 1 { base.to_string() } else { format!("{base} {n}") }).find(|n| !s.busses.iter().any(|b| &b.name == n)).unwrap_or_else(|| base.into())
}

impl Studio {
    /// Whether `t` is a group (see the module text).
    pub fn is_group(&self, t: TrackId) -> bool {
        self.engine.session().track(t).is_some_and(is_group)
    }

    /// Whether `t` is a group's channel.
    pub fn is_member(&self, t: TrackId) -> bool {
        self.engine.session().track(t).is_some_and(is_member)
    }

    /// Group `g`'s channels (none: not a group).
    pub fn members(&self, g: TrackId) -> Vec<TrackId> {
        members_in(self.engine.session(), g)
    }

    /// The track `t` is shown as (its group for a channel).
    pub fn shown_as(&self, t: TrackId) -> TrackId {
        shown_as(self.engine.session(), t)
    }

    /// The tracks that play what `t` plays: a group's channels, else `t` itself.
    pub fn playing_tracks(&self, t: TrackId) -> Vec<TrackId> {
        if self.is_group(t) { self.members(t) } else { vec![t] }
    }

    /// Every group's channels together.
    pub fn channel_count(&self) -> usize {
        self.engine.session().tracks.iter().filter(|t| is_member(t)).count()
    }

    /// An error when `more` channels would not fit ([`MAX_CHANNELS`] in all the groups).
    pub fn room_for_channels(&self, more: usize) -> Res<()> {
        let left = MAX_CHANNELS.saturating_sub(self.channel_count());
        if more <= left {
            return Ok(());
        }
        Err(match left {
            0 => format!("no room for more channels: {MAX_CHANNELS} in all the groups at most"),
            n => format!("room for {n} more {} ({MAX_CHANNELS} in all the groups at most)", if n == 1 { "channel" } else { "channels" }),
        })
    }

    /// Within gesture `key`: audio track `t` becomes a group of one channel per input of `ins`
    /// (or, a group already, gets them): a channel recorded from an input it had before
    /// (`before`) is kept (its strip as it was), one from an input no longer picked goes, a new
    /// one is made. Each is a hidden mono audio track in the folder, its output on the folder's
    /// bus. Returns the channels in the order of `ins`.
    pub fn regroup(&mut self, key: &str, t: TrackId, ins: &[usize], before: &[Chan]) -> Res<Vec<TrackId>> {
        let was_group = self.is_group(t);
        let members = self.members(t);
        let kept: Vec<(usize, TrackId)> =
            before.iter().filter(|c| ins.contains(&c.input) && members.contains(&TrackId(c.track))).map(|c| (c.input, TrackId(c.track))).collect();
        let gone: Vec<u64> = members.iter().filter(|m| !kept.iter().any(|k| k.1 == **m)).map(|m| m.0).collect();
        let new = ins.iter().filter(|i| !kept.iter().any(|k| k.0 == **i)).count();
        self.room_for_channels(new.saturating_sub(gone.len()))?;
        let name = self.engine.session().track(t).map_or_else(|| "audio".into(), |x| x.name.clone());
        let mut made = Vec::new();
        for i in ins.iter().filter(|i| !kept.iter().any(|k| k.0 == **i)) {
            let v = self.merged(key, "track.new", &json!({"kind": "audio", "format": "mono", "name": format!("{name} {}", i + 1)}))?;
            let m = TrackId(v["tracks"][0].as_u64().ok_or("track.new returned no track")?);
            self.merged(key, "mix.input_monitor", &json!({"tracks": [m.0], "value": false}))?;
            made.push((*i, m));
        }
        if !gone.is_empty() {
            self.merged(key, "track.delete", &json!({"tracks": gone}))?;
        }
        if !was_group {
            self.make_folder(t)?;
        }
        if !made.is_empty() {
            let ids: Vec<u64> = made.iter().map(|m| m.1.0).collect();
            self.merged(key, "track.move_to_folder", &json!({"folder": t.0, "tracks": ids}))?;
            self.merged(key, "track.hide", &json!({"tracks": ids, "hidden": true}))?;
        }
        // In the order of `ins`, under the folder.
        let order: Vec<TrackId> = ins.iter().filter_map(|i| kept.iter().chain(&made).find(|k| k.0 == *i).map(|k| k.1)).collect();
        let s = self.engine.session_mut();
        let block: Vec<Track> = order.iter().filter_map(|m| s.track(*m).cloned()).collect();
        s.tracks.retain(|x| !order.contains(&x.id));
        if let Some(at) = s.track_index(t) {
            for (k, x) in block.into_iter().enumerate() {
                s.tracks.insert((at + 1 + k).min(s.tracks.len()), x);
            }
        }
        Ok(order)
    }

    /// Audio track `t` turned into a folder in place (the same track: its strip stays): no
    /// clips, its input a bus of its own (in the gesture already open: the change is in its undo
    /// step).
    fn make_folder(&mut self, t: TrackId) -> Res<()> {
        let s = self.engine.session_mut();
        let name = s.track(t).map_or_else(|| "audio".into(), |x| x.name.clone());
        let bus_name = free_bus(s, &format!("{name} group"));
        let bus = s.add_bus(&bus_name, ChannelFormat::Stereo);
        let tr = s.track_mut(t).ok_or("no such track")?;
        tr.kind = TrackKind::Folder;
        tr.folder_open = true;
        for p in &mut tr.playlists {
            p.clips.clear();
        }
        tr.mixer.input = Route::Bus(bus);
        (tr.mixer.input_monitor, tr.mixer.record_arm) = (false, false);
        Ok(())
    }

    /// Within gesture `key`: group `t` becomes a plain audio track again (a take of one input
    /// recorded over it): its channels go, its bus with them.
    pub fn ungroup(&mut self, key: &str, t: TrackId) -> Res<()> {
        let members: Vec<u64> = self.members(t).iter().map(|m| m.0).collect();
        if !members.is_empty() {
            self.merged(key, "track.delete", &json!({"tracks": members}))?;
        }
        let s = self.engine.session_mut();
        let bus = s.track(t).and_then(|x| if let Route::Bus(b) = x.mixer.input { Some(b) } else { None });
        let tr = s.track_mut(t).ok_or("no such track")?;
        tr.kind = TrackKind::Audio;
        tr.mixer.input = Route::None;
        if let Some(b) = bus
            && !s.tracks.iter().any(|x| x.mixer.input == Route::Bus(b) || x.mixer.output == Route::Bus(b))
        {
            s.busses.retain(|x| x.id != b);
        }
        Ok(())
    }

    /// Within gesture `key`: each channel's engine mute set to what is heard by `chans` (its own
    /// mute, or another's solo).
    pub fn apply_chan_mutes(&mut self, key: &str, chans: &[Chan]) -> Res<()> {
        for (c, off) in chans.iter().zip(heard(chans)) {
            let t = TrackId(c.track);
            if self.engine.session().track(t).is_some_and(|x| x.mixer.mute != off) {
                self.set_mute(key, t, off)?;
            }
        }
        Ok(())
    }

    /// Within gesture `key`, after `copy` was made as a copy of group `g`'s folder: copies of
    /// `g`'s channels (their strips and takes) in it, summing through a bus of its own. Returns
    /// them in the order of `g`'s.
    pub fn duplicate_channels(&mut self, key: &str, g: TrackId, copy: TrackId) -> Res<Vec<TrackId>> {
        let members = self.members(g);
        if members.is_empty() {
            return Ok(Vec::new());
        }
        self.room_for_channels(members.len())?;
        let r = self.merged(key, "track.duplicate", &json!({"tracks": members.iter().map(|m| m.0).collect::<Vec<_>>()}))?;
        let chans: Vec<TrackId> = r["tracks"].as_array().map(|a| a.iter().filter_map(|v| v.as_u64().map(TrackId)).collect()).unwrap_or_default();
        let s = self.engine.session_mut();
        let bus_name = free_bus(s, &format!("{} group", s.track(copy).map_or("audio", |x| &x.name)));
        let bus = s.add_bus(&bus_name, ChannelFormat::Stereo);
        if let Some(f) = s.track_mut(copy) {
            f.mixer.input = Route::Bus(bus);
        }
        for (m, c) in members.iter().zip(&chans) {
            let name = s.track(*m).map(|x| x.name.clone());
            if let Some(tr) = s.track_mut(*c) {
                (tr.folder, tr.mixer.output) = (Some(copy), Route::Bus(bus));
                if let Some(n) = name {
                    tr.name = n;
                }
            }
        }
        // Under the copy, in order.
        let block: Vec<Track> = chans.iter().filter_map(|c| s.track(*c).cloned()).collect();
        s.tracks.retain(|t| !chans.contains(&t.id));
        if let Some(at) = s.track_index(copy) {
            for (k, t) in block.into_iter().enumerate() {
                s.tracks.insert((at + 1 + k).min(s.tracks.len()), t);
            }
        }
        Ok(chans)
    }

    /// Group `g`'s sum through its channels' strips (their levels and mutes, so their solos;
    /// pan aside), mono, at its first channel's file's rate: what extraction hears of the whole
    /// group. None: no channel with audio.
    pub fn group_sum(&self, g: TrackId) -> Option<(Vec<f32>, u32)> {
        let s = self.engine.session();
        let mut out: Vec<f32> = Vec::new();
        let mut rate = 0;
        for m in self.members(g) {
            let Some(tr) = s.track(m) else { continue };
            let Some(src) = self.audio_track(m).and_then(|a| a.source).and_then(|id| s.pool.get(id)) else { continue };
            if rate == 0 {
                rate = src.buffer.sample_rate;
                out = vec![0.0; src.frames()];
            }
            if tr.mixer.mute || tr.mixer.volume_db <= crate::model::mix::DB_LOW {
                continue;
            }
            let gain = 10f32.powf(tr.mixer.volume_db / 20.0) / src.buffer.channels.len().max(1) as f32;
            for c in &src.buffer.channels {
                for (o, x) in out.iter_mut().zip(c) {
                    *o += x * gain;
                }
            }
        }
        (rate > 0).then_some((out, rate))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn chan(input: usize) -> Chan {
        Chan { track: input as u64 + 10, input, ..Chan::default() }
    }

    #[test]
    fn picks_are_bits_within_the_device() {
        let mut r = Rec::default();
        assert!(picks(&r, 4).is_empty());
        for i in [0, 1, 3] {
            toggle_pick(&mut r, i);
        }
        assert_eq!(picks(&r, 4), vec![0, 1, 3]);
        assert_eq!(picks(&r, 2), vec![0, 1], "a smaller device: only its own");
        toggle_pick(&mut r, 1);
        assert_eq!(picks(&r, 4), vec![0, 3]);
        toggle_pick(&mut r, 99);
        assert_eq!(picks(&r, 4), vec![0, 3], "out of range: nothing");
    }

    #[test]
    fn a_channels_solo_silences_the_groups_others_and_mute_is_its_own() {
        let mut c = vec![chan(0), chan(1), chan(3)];
        assert_eq!(heard(&c), [false, false, false]);
        c[1].mute = true;
        assert_eq!(heard(&c), [false, true, false]);
        c[2].solo = true;
        assert_eq!(heard(&c), [true, true, false], "the soloed one alone");
        c[1].solo = true;
        assert_eq!(heard(&c), [true, true, false], "soloed and muted: muted");
        assert_eq!(label(&c[2]), "4");
    }

    #[test]
    fn free_clock_samples_land_in_the_arrangement() {
        assert_eq!(arranged(1000, 1000, (0, 400)), 0);
        assert_eq!(arranged(1450, 1000, (0, 400)), 50);
        assert_eq!(arranged(950, 1000, (100, 400)), 450);
    }
}
