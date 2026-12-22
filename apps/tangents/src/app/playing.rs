//! What the editors light as it is heard (see `model::playing`): the heard playhead, and the
//! notes and hits sounding at it, as the player plays them — after the drum row mutes, a track's
//! mute, solo and play/stop, the shuffle, the code patterns' pass and the chord field. Also the
//! canvas' quiet layer of every note its shapes render, at the pitch it sounds.

use super::Tangents;
use crate::model::depth::Voiced;
use crate::model::playing::Ear;
use crate::ui::canvas::Sounding;
use soundcraft_engine::model::TrackId;
use soundcraft_time::TICKS_PER_QUARTER;

impl Tangents {
    /// The heard playhead (none while stopped): where the arrangement is as the output plays it
    /// now — the transport's position less what is still on its way out — and the pass.
    pub(super) fn ear(&self) -> Option<Ear> {
        let total = self.studio.total_ticks();
        let bpm = self.studio.bpm();
        if let Some(t) = self.shot_play {
            return Some(Ear::new(t as f64, 0, total, bpm));
        }
        let (heard, at) = self.heard_head()?;
        let (_, end) = self.studio.loop_range();
        // In a region the playhead may still be heard before the wrap the player has made:
        // counted there straight on.
        let on = if self.studio.looped_region().is_some() { self.player.position() - (self.player.free_position() - heard).max(0) } else { at };
        let pass = crate::model::audio::pass_of(self.lap_clock(heard), on, end);
        Some(Ear::new(self.studio.ticks_at(at) as f64, pass, total, bpm))
    }

    /// While playing: the free clock as the output plays it now ([`Self::heard_now`]: the
    /// player's last heard block, moved on to now) and the arrangement position heard with it
    /// (samples). The transport's own position runs ahead of the sound by what is rendered and
    /// not out yet (the device's buffer and latency); everything that shows the playhead reads
    /// it here.
    pub(super) fn heard_head(&self) -> Option<(i64, i64)> {
        if !self.player.is_playing() {
            return None;
        }
        let (free, pos) = (self.player.free_position(), self.player.position());
        let heard = self.heard_now().0.min(free);
        let (_, end) = self.studio.loop_range();
        let at = pos - (free - heard).max(0);
        let at = match self.studio.looped_region() {
            // Round the region (once it has gone round: before, playback comes from before it).
            Some((a, b)) if self.player.region_back() > 0 && pos >= a && at < a => at + (b - a),
            Some(_) => at.max(0),
            None if !self.studio.looping => at.clamp(0, end),
            None if end > 0 => at.rem_euclid(end),
            None => 0,
        };
        Some((heard, at))
    }

    /// Whether track `t` is heard: not muted, not stopped (or armed), and soloed if anything is.
    pub(super) fn heard_track(&self, t: TrackId) -> bool {
        let any_solo = self.studio.engine.session().tracks.iter().any(|x| x.mixer.solo);
        !self.studio.muted(t) && !self.studio.stopped(t) && !self.studio.armed(t) && (!any_solo || self.studio.soloed(t))
    }

    /// Per instrument: heard now (see [`Self::heard_track`]); a silent one's shapes do not light
    /// under the playhead.
    pub(super) fn heard_instruments(&self) -> Vec<bool> {
        self.studio.instruments().iter().map(|i| self.heard_track(i.track)).collect()
    }

    fn swing_of(&self, t: TrackId) -> f64 {
        f64::from(self.studio.swing_arc().amount_for(t))
    }

    /// Track `t`'s pattern notes in the pass `ear` hears.
    pub(super) fn heard_generated(&self, t: TrackId, ear: &Ear) -> Vec<crate::pattern::notes::Gen> {
        let Some((all, n)) = self.pattern.generated.get(&t) else { return Vec::new() };
        super::pattern::of_pass(all, ear.pass.rem_euclid(i64::from((*n).max(1))), self.studio.total_ticks())
    }

    /// Drum track `t`'s hits lit now: (row, start, level), hand-placed and a pattern's.
    pub(super) fn lit_hits(&self, t: TrackId) -> Vec<(usize, i64, f32)> {
        self.ear().map(|ear| self.lit_hits_at(t, &ear)).unwrap_or_default()
    }

    /// Drum track `t`'s hits lit as `ear` hears.
    pub(super) fn lit_hits_at(&self, t: TrackId, ear: &Ear) -> Vec<(usize, i64, f32)> {
        if !self.heard_track(t) {
            return Vec::new();
        }
        let (map, mutes, swing) = (self.studio.drum_map_of(t), self.studio.row_mutes_of(t), self.swing_of(t));
        let sounds = |row: usize| map.sounds(row) && !mutes.get(row).copied().unwrap_or(false);
        // With variance on: the variation, as the grid shows it for the pass heard.
        let hits: Vec<(usize, i64, i64)> = match self.variation_marks(t) {
            Some(marks) => marks.iter().map(|m| (m.0, m.1, m.2)).collect(),
            None => {
                let hand = self.studio.drum_hits_full(t).into_iter().map(|h| (h.0, h.1, h.2));
                let made = self.heard_generated(t, ear).into_iter().filter_map(|g| map.row_of(g.pitch).map(|row| (row, g.start, g.length)));
                hand.chain(made).collect()
            }
        };
        hits.into_iter()
            .filter(|h| sounds(h.0))
            .filter_map(|(row, start, len)| {
                let l = ear.level(start, len, swing);
                (l > 0.0).then_some((row, start, l))
            })
            .collect()
    }

    /// The active instrument's notes lit now, for the piano roll (at their written pitch).
    /// Notes `notes` of track `t` lit as they are heard.
    pub(super) fn lit_in(&self, t: TrackId, notes: &[crate::model::notes::NoteKey]) -> Vec<(crate::model::notes::NoteKey, f32)> {
        let Some(ear) = self.ear() else { return Vec::new() };
        if !self.heard_track(t) {
            return Vec::new();
        }
        let swing = self.swing_of(t);
        notes
            .iter()
            .filter_map(|n| {
                let l = ear.level(n.start, n.length, swing);
                (l > 0.0).then_some((*n, l))
            })
            .collect()
    }

    pub(super) fn lit_notes(&self) -> Vec<(crate::model::notes::NoteKey, f32)> {
        use crate::model::notes::NoteKey;
        let Some(ear) = self.ear() else { return Vec::new() };
        let t = self.studio.synth;
        if !self.heard_track(t) {
            return Vec::new();
        }
        let swing = self.swing_of(t);
        let made = self.heard_generated(t, &ear).into_iter().map(|g| NoteKey { pitch: g.pitch, start: g.start, length: g.length });
        self.notes
            .iter()
            .chain(&self.ghosts)
            .copied()
            .chain(made)
            .filter_map(|n| {
                let l = ear.level(n.start, n.length, swing);
                (l > 0.0).then_some((n, l))
            })
            .collect()
    }

    /// Instrument `i`'s chord map, if the chord field changes what it plays.
    pub(super) fn chord_map(&self, t: TrackId) -> Option<&Voiced> {
        self.studio.chord_maps.iter().find(|m| m.0 == t).map(|m| &m.1)
    }

    /// A note of instrument `i` on the canvas: its time in beats, its degree at the pitch it
    /// sounds (through the chord field, as chosen).
    pub(super) fn mark(&self, i: usize, scale: &crate::model::render::ScaleMap, maps: Option<&Voiced>, pitch: u8, start: i64, length: i64) -> Sounding {
        let q = TICKS_PER_QUARTER as f64;
        let pitch = maps.map_or(pitch, |m| m.heard(pitch, start, length));
        Sounding {
            inst: i,
            from: start as f64 / q,
            to: (start + length) as f64 / q,
            degree: crate::extract::degree_of(scale, pitch),
            pitch,
            level: 0.0,
        }
    }

    /// Every note the canvas shapes render, as it sounds (the canvas' quiet layer).
    pub(super) fn rendered_marks(&self) -> Vec<Sounding> {
        let insts = self.studio.instruments();
        let scales: Vec<_> = (0..insts.len()).map(|i| self.inst_scale(i)).collect();
        let maps: Vec<Option<&Voiced>> = insts.iter().map(|x| self.chord_map(x.track)).collect();
        self.canvas
            .rendered
            .iter()
            .filter_map(|n| {
                let scale = scales.get(n.inst)?;
                Some(self.mark(n.inst, scale, maps.get(n.inst).copied().flatten(), n.key.pitch, n.key.start, n.key.length))
            })
            .collect()
    }

    /// The notes sounding now on the canvas, lit: every heard instrument's rendered, hand-placed
    /// and pattern notes, at the pitch they sound.
    pub(super) fn sounding(&self) -> Vec<Sounding> {
        self.ear().map(|ear| self.sounding_at(&ear)).unwrap_or_default()
    }

    /// The canvas' notes lit as `ear` hears.
    pub(super) fn sounding_at(&self, ear: &Ear) -> Vec<Sounding> {
        let mut out = Vec::new();
        for (i, inst) in self.studio.instruments().iter().enumerate() {
            if !self.heard_track(inst.track) {
                continue;
            }
            let (scale, maps, swing) = (self.inst_scale(i), self.chord_map(inst.track), self.swing_of(inst.track));
            let rendered = self.canvas.rendered.iter().filter(|n| n.inst == i).map(|n| n.key);
            let hand = self.studio.notes_of(inst.clip);
            let made = self.heard_generated(inst.track, ear).into_iter().map(|g| crate::model::notes::NoteKey {
                pitch: g.pitch,
                start: g.start,
                length: g.length,
            });
            for n in rendered.chain(hand).chain(made) {
                let level = ear.level(n.start, n.length, swing);
                if level > 0.0 {
                    out.push(Sounding { level, ..self.mark(i, &scale, maps, n.pitch, n.start, n.length) });
                }
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use crate::app::Message;
    use crate::app::roll::tests_support::app;
    use crate::model::playing::Ear;
    use crate::model::settings;

    #[test]
    fn hits_light_as_heard_after_row_mutes_mute_solo_stops_shuffle_and_passes() {
        let mut a = app();
        let _ = a.update(Message::AddDrumTrack);
        let d = a.studio.drums;
        let (total, bpm) = (a.studio.total_ticks(), a.studio.bpm());
        let ear = |t: f64, pass: i64| Ear::new(t, pass, total, bpm);
        a.studio.action("h", |s, k| s.add_drum_hits(k, d, &[(5, 960, 240, 100, 0), (6, 240, 240, 100, 0)])).unwrap();
        let lit = |a: &crate::app::Tangents, e: Ear| a.lit_hits_at(d, &e).into_iter().map(|h| (h.0, h.1)).collect::<Vec<_>>();
        let level = |a: &crate::app::Tangents, e: Ear| a.lit_hits_at(d, &e).first().map_or(0.0, |h| h.2);
        assert_eq!(lit(&a, ear(960.0, 0)), vec![(5, 960)]);
        assert_eq!(level(&a, ear(960.0, 0)), 1.0, "lit at its onset");
        let fade = crate::model::playing::fade_ticks(bpm);
        assert!((0.0..1.0).contains(&level(&a, ear(960.0 + fade / 2.0, 0))), "fading");
        assert!(lit(&a, ear(960.0 + fade + 1.0, 0)).is_empty(), "out");
        assert!(lit(&a, ear(950.0, 0)).is_empty(), "not before");
        // A muted row, a muted track, another soloed, a stopped one: nothing lights.
        a.studio.toggle_row_mute_of(d, 5);
        assert!(lit(&a, ear(960.0, 0)).is_empty(), "a muted row");
        a.studio.toggle_row_mute_of(d, 5);
        a.studio.action("m", |s, k| s.set_mute(k, d, true)).unwrap();
        assert!(lit(&a, ear(960.0, 0)).is_empty(), "a muted track");
        a.studio.undo().unwrap();
        let base = a.studio.base_drums;
        a.studio.action("s", |s, k| s.set_solo(k, base, true)).unwrap();
        assert!(lit(&a, ear(960.0, 0)).is_empty(), "another soloed");
        a.studio.undo().unwrap();
        a.studio.set_stopped(d, true, true);
        assert!(lit(&a, ear(960.0, 0)).is_empty(), "stopped");
        a.studio.set_stopped(d, false, true);
        assert!(a.studio.armed(d) && lit(&a, ear(960.0, 0)).is_empty(), "armed: not in yet");
        a.studio.set_stopped(d, false, false);
        assert_eq!(lit(&a, ear(960.0, 0)), vec![(5, 960)]);
        // Shuffle: the second sixteenth sounds later, and lights then.
        assert_eq!(lit(&a, ear(240.0, 0)), vec![(6, 240)]);
        let mut all = a.projects.meta.tracks.clone();
        settings::put(&mut all, d.0, settings::TrackSettings { swing: Some(1.0), ..Default::default() });
        a.projects.set_tracks(all);
        crate::app::settings::apply_swings(&mut a.studio, &a.projects.meta.tracks);
        assert_eq!(a.studio.swing_arc().amount_for(d), 1.0);
        assert!(lit(&a, ear(240.0, 0)).is_empty(), "swung: not yet");
        assert_eq!(lit(&a, ear(soundcraft_mix::swung_tick(240.0, 1.0), 0)), vec![(6, 240)]);
        // A pattern over two passes: each pass lights its own hits.
        let bars = a.studio.bars() as usize;
        let text = format!("<{}{}>", "bd ".repeat(bars), "sd ".repeat(bars));
        crate::app::pattern::tests::apply(&mut a, d.0, text.trim_end());
        assert!(lit(&a, ear(0.0, 0)).contains(&(0, 0)) && !lit(&a, ear(0.0, 0)).contains(&(1, 0)), "{:?}", lit(&a, ear(0.0, 0)));
        assert!(lit(&a, ear(0.0, 1)).contains(&(1, 0)) && !lit(&a, ear(0.0, 1)).contains(&(0, 0)), "the second pass");
    }

    #[test]
    fn the_canvas_shows_rendered_notes_as_they_sound_and_lights_what_is_heard() {
        use crate::model::chords::Maps;
        use crate::model::shapes::{Anchor, Pt, Shape};
        let mut a = app();
        let _ = a.update(Message::SetEditor(crate::state::Editor::Canvas));
        let line = Shape {
            nudge_ms: None, block: None, mod_curve: false, group: Vec::new(),
            tangents: Vec::new(),
            wave: None,
            env: None,
            velocity: None,
            tidy: None,
            ink: None,
            inst: 0,
            anchors: vec![Anchor::corner(Pt { t: 0.0, d: 3.0 }), Anchor::corner(Pt { t: 2.0, d: 3.0 })],
            ..Default::default()
        };
        a.edit_shapes("draw", vec![line]);
        let _ = a.update(Message::Dismiss);
        let rendered = a.studio.rendered();
        let marks = a.rendered_marks();
        assert_eq!(marks.len(), rendered.len(), "every rendered note shows, stopped or not");
        assert!(marks.iter().all(|m| (m.degree - 3.0).abs() < 1e-9 && m.level == 0.0));
        // Under a chord that moves it up a step, the note shows where it sounds.
        let scale = a.inst_scale(0);
        let pitch = rendered[0].key.pitch;
        let up = (pitch + 1..pitch + 4).find(|p| scale.degree_of(*p).is_some()).unwrap();
        let mut m = Maps::identity();
        m.weak[usize::from(pitch)] = up;
        m.strong[usize::from(pitch)] = up;
        a.studio.chord_maps = vec![(a.studio.synth, m.into())];
        assert!(a.rendered_marks().iter().all(|m| (m.degree - 4.0).abs() < 1e-9));
        a.studio.chord_maps.clear();
        // Lit while heard: rendered and hand-placed alike; a muted instrument lights nothing.
        a.studio.action("n", |s, k| s.add_note(k, &crate::model::notes::NoteKey { pitch, start: 1920, length: 240 })).unwrap();
        let (total, bpm) = (a.studio.total_ticks(), a.studio.bpm());
        let lit = |a: &crate::app::Tangents, t: f64| a.sounding_at(&Ear::new(t, 0, total, bpm));
        let at = rendered[0].key.start as f64;
        assert!(lit(&a, at).iter().any(|s| s.level == 1.0 && s.inst == 0));
        assert!(lit(&a, 1920.0).iter().any(|s| s.from == 2.0 && s.level == 1.0), "a hand-placed note");
        let t = a.studio.synth;
        a.studio.action("m", |s, k| s.set_mute(k, t, true)).unwrap();
        assert!(lit(&a, at).is_empty(), "muted: none");
    }

    #[test]
    fn only_heard_instruments_light_their_shapes_under_the_playhead() {
        let mut a = app();
        let _ = a.update(Message::AddInstrument);
        let (one, two) = (a.studio.instruments()[0].track, a.studio.instruments()[1].track);
        assert_eq!(a.heard_instruments(), vec![true, true], "audible");
        a.studio.action("m", |s, k| s.set_mute(k, one, true)).unwrap();
        assert_eq!(a.heard_instruments(), vec![false, true], "muted");
        a.studio.action("m", |s, k| s.set_mute(k, one, false)).unwrap();
        a.studio.action("s", |s, k| s.set_solo(k, two, true)).unwrap();
        assert_eq!(a.heard_instruments(), vec![false, true], "soloed away");
        a.studio.action("s", |s, k| s.set_solo(k, two, false)).unwrap();
        // Only the drums soloed: neither instrument is heard.
        let d = a.studio.drums;
        a.studio.action("s", |s, k| s.set_solo(k, d, true)).unwrap();
        assert_eq!(a.heard_instruments(), vec![false, false], "soloed away by the drums");
    }
}
