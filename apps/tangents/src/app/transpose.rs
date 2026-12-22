//! Keep-pitch audio loops that transpose (experimental): with the project key, with the chord
//! field, and by a pitch of their own.
//!
//! A loop remembers the key root it was made or imported in (older loops: the key when following
//! is first switched on); in that key it plays as recorded. Per loop, in its inspector, and only
//! while it keeps its pitch:
//!
//! - **follow key**: moved by the interval from that root to the project key's root, the nearer
//!   way round the octave (−6…+5: a tritone goes down). A change of mode alone moves nothing: it
//!   is a parallel shift, and cannot turn a major loop into a minor one;
//! - **follow chords**: with the chord field on, moved again by the chord's root movement, the
//!   same one the field's "root" role gives notes (the bass of the chord in force, inversion and
//!   all, against the key root), the nearer way. It lands with the chord: on the beat or bar
//!   sample the chord waits for, crossfading (`soundcraft_mix::Stretches`);
//! - **pitch**: −12…+12 semitones of its own (also a fix for a wrong reference).
//!
//! Both follows start off: drum loops and noises must not move. A transposition plays from a
//! copy rendered off the audio thread (resampled band-limited, then stretched back to the bar:
//! see `stretching`). The copies a chord can need (every chord the field offers now) are made
//! ahead, within a memory cap; until a copy exists the nearest one there plays. A bounce plays
//! the transposition in force when it starts.

use super::Tangents;
use crate::model::audio::Mode;
use crate::model::chords::{self, Kind};
use crate::model::settings::Transpose;
use crate::stretching::LoopShift;
use soundcraft_engine::model::TrackId;
use std::collections::HashMap;

/// A loop's own pitch, semitones either way.
pub const PITCH_RANGE: i8 = 12;
/// The schedule entries kept (the last changes, for a crossfade still running and one waiting).
const KEEP: usize = 3;

/// `d` semitones taken the nearer way round the octave: −6…+5 (a tritone goes down, as the
/// chord field's snapping breaks its ties down).
pub fn nearer(d: i32) -> i8 {
    let d = d.rem_euclid(12);
    (if d >= 6 { d - 12 } else { d }) as i8
}

/// The pitch class names, for the inspector.
pub const NAMES: [&str; 12] = ["c", "c#", "d", "d#", "e", "f", "f#", "g", "g#", "a", "a#", "b"];

impl Tangents {
    /// The chord field's root movement for a loop in key `root` `mode`: the bass of the chord in
    /// force against the root, the nearer way (none: the field is off).
    fn chord_shift(&self, root: u8, mode: &str) -> Option<i8> {
        // The chord sounding: a part's, else the field's choice.
        let pick = self.sounding_pick()?;
        let set = self.chord_set();
        let (_, chord) = chords::realise(pick, root, mode, set.voicing)?;
        Some(nearer(i32::from(chord.bass(set.inversion)) - i32::from(root)))
    }

    /// Every root movement the field can choose now (its matrix at the inversion in force), the
    /// smallest first.
    fn chord_shifts(&self, root: u8, mode: &str) -> Vec<i8> {
        let (field, set) = (&self.projects.meta.chords, self.chord_set());
        let Some(scale) = chords::Scale::of(root, field.borrow.as_deref().unwrap_or(mode)) else { return Vec::new() };
        let mut out: Vec<i8> = vec![0];
        for kind in Kind::ALL {
            for d in 0..scale.len() {
                if let Some(c) = scale.chord(d, kind, set.voicing) {
                    let s = nearer(i32::from(c.bass(set.inversion)) - i32::from(root));
                    if !out.contains(&s) {
                        out.push(s);
                    }
                }
            }
        }
        out.sort_by_key(|s| (s.abs(), *s));
        out
    }

    /// The transposition loop `t` asks for now, and the others it may need (a chord to come),
    /// most likely first; none: it plays as recorded.
    pub(super) fn transposition(&self, t: TrackId) -> Option<(i8, Vec<i8>)> {
        if !self.studio.keeps_pitch(t) || self.studio.audio_track(t).is_none_or(|a| a.layout.mode != Mode::Loop) {
            return None;
        }
        let tr = self.settings_of(t).transpose.filter(Transpose::moves)?;
        let e = self.effective(t);
        let reference = tr.key.unwrap_or(e.root);
        // A part playing in another key moves a loop following the key with it.
        let (root, mode, _) = self.heard_key(t);
        let base = tr.pitch + if tr.follow_key { nearer(i32::from(root) - i32::from(reference)) } else { 0 };
        if !tr.follow_chords {
            return Some((base, Vec::new()));
        }
        let now = base + self.chord_shift(root, &mode).unwrap_or(0);
        let mut others: Vec<i8> = self.chord_shifts(root, &mode).into_iter().map(|c| base + c).collect();
        others.sort_by_key(|s| ((s - now).abs(), *s));
        Some((now, others))
    }

    /// Tells the studio each loop's transposition: a change lands at free-clock sample `at` (a
    /// chord waiting for its beat or bar), else now (playing) or at once (stopped). The copies
    /// follow (`stretching`), and the player gets the table.
    pub(super) fn apply_transpose(&mut self, at: Option<i64>) {
        let now = self.player.is_playing().then(|| self.player.free_position());
        let mut shifts = HashMap::new();
        for a in self.studio.audio_tracks() {
            let t = a.track;
            let Some((want, others)) = self.transposition(t) else { continue };
            let mut sh: LoopShift = self.studio.loop_shift(t).cloned().unwrap_or_default();
            match now {
                _ if sh.schedule.is_empty() => sh.schedule = vec![(i64::MIN, want)],
                None => sh.schedule = vec![(i64::MIN, want)],
                Some(now) => {
                    let from = at.unwrap_or(now).max(now);
                    // What waited for a later moment gives way to this.
                    while sh.schedule.len() > 1 && sh.schedule.last().is_some_and(|s| s.0 >= from) {
                        sh.schedule.pop();
                    }
                    if sh.latest() != want {
                        sh.schedule.push((from, want));
                    }
                    if sh.schedule.len() > KEEP {
                        sh.schedule.drain(..sh.schedule.len() - KEEP);
                    }
                }
            }
            sh.want = others;
            shifts.insert(t, sh);
        }
        let changed = self.studio.loop_shifts() != &shifts;
        if changed {
            self.studio.set_loop_shifts(shifts);
            self.stretch_tick();
        }
    }

    /// The inspector's line on what loop `t` plays.
    pub(super) fn transpose_note(&self, t: TrackId) -> String {
        let s = self.settings_of(t);
        let tr = s.transpose.unwrap_or_default();
        let reference = tr.key.map_or("its key", |k| NAMES[usize::from(k % 12)]);
        let now = self.studio.loop_shift(t).map_or(0, LoopShift::latest);
        let heard = self.studio.stretch_table().get(t).map_or(0, |c| c.semis);
        let mut out = match now {
            0 => format!("as recorded in {reference}."),
            n => format!("{n:+} semitones from {reference}."),
        };
        if heard != now {
            out.push_str(&format!(" rendering: {heard:+} plays meanwhile."));
        }
        out.push_str(" follows go the nearer way (a tritone goes down); a change of mode alone moves nothing. formants move with the pitch.");
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::Message;
    use crate::app::audio::AudioMsg;
    use crate::app::chords::ChordMsg;
    use crate::tempdir::TempFile;

    /// An app with a keep-pitch sine loop (as imported: it remembers the key, c), stopped.
    fn with_loop() -> (Tangents, TrackId, TempFile) {
        let mut a = crate::app::roll::tests_support::app();
        let _ = a.update(Message::SetRoot(0));
        let rate = a.studio.engine.session().sample_rate.hz();
        let f = TempFile::new("tangents-transpose", "sine.wav");
        let sine: Vec<f32> = (0..2 * rate as usize).map(|i| (0.5 * (std::f64::consts::TAU * 440.0 * i as f64 / f64::from(rate)).sin()) as f32).collect();
        crate::audio_tracks::fixtures::write_wav(&f, &sine, rate).unwrap();
        a.place_path(&f, None);
        let t = a.studio.audio_tracks().first().unwrap().track;
        assert!(a.studio.keeps_pitch(t));
        assert_eq!(a.settings_of(t).transpose.and_then(|tr| tr.key), Some(0), "imported in c");
        (a, t, f)
    }

    fn latest(a: &Tangents, t: TrackId) -> Option<i8> {
        a.studio.loop_shift(t).map(LoopShift::latest)
    }

    #[test]
    fn follow_key_moves_by_the_key_the_nearer_way_and_not_by_mode() {
        let (mut a, t, _f) = with_loop();
        let _ = a.update(Message::SetRoot(7));
        assert_eq!(latest(&a, t), None, "off: it does not move");
        let _ = a.update(Message::Audio(AudioMsg::FollowKey(t.0)));
        assert_eq!(latest(&a, t), Some(-5), "c to g: down a fourth, the nearer way");
        let _ = a.update(Message::SetRoot(4));
        assert_eq!(latest(&a, t), Some(4));
        let _ = a.update(Message::SetRoot(6));
        assert_eq!(latest(&a, t), Some(-6), "the tritone goes down");
        let _ = a.update(Message::SetMode("major".into()));
        assert_eq!(latest(&a, t), Some(-6), "a mode alone moves nothing");
        // Its own pitch adds.
        let _ = a.update(Message::Audio(AudioMsg::LoopPitch(t.0, 1)));
        assert_eq!(latest(&a, t), Some(-5));
        // Undo: one step each.
        let _ = a.update(Message::Undo);
        assert_eq!(latest(&a, t), Some(-6));
        assert_eq!(a.settings_of(t).transpose.map(|tr| tr.pitch), Some(0));
        // Kept with the project.
        let json = serde_json::to_string(&a.projects.meta.tracks).unwrap();
        let back: crate::model::settings::Tracks = serde_json::from_str(&json).unwrap();
        assert_eq!(crate::model::settings::of(&back, t.0).transpose, a.settings_of(t).transpose);
        // Without keep pitch it cannot.
        let _ = a.update(Message::Audio(AudioMsg::KeepPitch(t.0)));
        assert_eq!(latest(&a, t), None);
    }

    #[test]
    fn follow_chords_moves_by_the_chords_root_and_readies_the_others() {
        let (mut a, t, _f) = with_loop();
        let _ = a.update(Message::Audio(AudioMsg::FollowChords(t.0)));
        assert_eq!(latest(&a, t), Some(0), "the field is off");
        // c minor (the default mode): v is g, iv is f.
        let _ = a.update(Message::Chords(ChordMsg::Pick(Some((4, Kind::Triad)))));
        assert_eq!(latest(&a, t), Some(-5));
        let _ = a.update(Message::Chords(ChordMsg::Pick(Some((3, Kind::Triad)))));
        assert_eq!(latest(&a, t), Some(5));
        let want = &a.studio.loop_shift(t).unwrap().want;
        assert!(want.len() <= 12 && want.contains(&0) && want.contains(&-5) && want[0] == 5, "{want:?}");
        // First inversion of iv: the bass is a-flat.
        let _ = a.update(Message::Chords(ChordMsg::Inversion(1)));
        assert_eq!(latest(&a, t), Some(-4));
        let _ = a.update(Message::Chords(ChordMsg::Pick(None)));
        assert_eq!(latest(&a, t), Some(0), "off again: as recorded");
        // A copy follows (stopped: at once), and plays: v in first inversion, b-flat in the bass.
        let _ = a.update(Message::Chords(ChordMsg::Pick(Some((4, Kind::Triad)))));
        assert_eq!(latest(&a, t), Some(-2));
        a.studio.settle_stretches();
        assert_eq!(a.studio.stretch_table().get(t).map(|c| c.semis), Some(-2));
    }

    #[test]
    fn untransposed_it_plays_bit_for_bit_as_before() {
        let (mut a, t, f) = with_loop();
        let bounce = |a: &mut Tangents| {
            let out = f.with_file_name("b.wav");
            a.studio.bounce(&out).unwrap();
            crate::recording::read_wav(&out).unwrap().0
        };
        let before = bounce(&mut a);
        let _ = a.update(Message::Audio(AudioMsg::FollowKey(t.0)));
        let _ = a.update(Message::Audio(AudioMsg::FollowChords(t.0)));
        assert_eq!(latest(&a, t), Some(0));
        assert_eq!(bounce(&mut a), before, "following, in its own key, chords off");
    }

    #[test]
    fn a_duplicate_follows_as_its_original() {
        let (mut a, t, _f) = with_loop();
        let _ = a.update(Message::Audio(AudioMsg::FollowKey(t.0)));
        let _ = a.update(Message::Audio(AudioMsg::LoopPitch(t.0, 2)));
        let copy = a.duplicate_track(t).unwrap();
        assert_eq!(a.settings_of(copy).transpose, a.settings_of(t).transpose);
        let _ = a.update(Message::SetRoot(2));
        assert_eq!((latest(&a, t), latest(&a, copy)), (Some(4), Some(4)));
    }

    #[test]
    fn the_nearer_way_round() {
        assert_eq!([0, 1, 5, 6, 7, 11, 12, -1, -7].map(nearer), [0, 1, 5, -6, -5, -1, 0, -1, 5]);
    }
}
