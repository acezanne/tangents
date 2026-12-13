//! A drum sound's variations in the inspector: when the chosen sound of the edited drum track
//! has more than one in its kit (only custom kits have them: a stock kit has one sample a
//! sound), a row of them sits at the top of the sound's panel.
//!
//! **Choosing one** (an undo step): the sound's hits that played the variation it had move to
//! the new one (hits given another one of their own, by the grid's menu or a pattern, keep it);
//! new hits drawn on its row play it; it plays once through the track. Its tune, decay, pan and
//! level are its own: the ones left are kept for the variation left, and the chosen one's come
//! back (a variation never chosen: the defaults). The sampler has one set of parameters a pad,
//! so the playing variation's values are the pad's (in the session: what plays, bounces,
//! exports, automation and the matrix act on), the others wait in the track's settings in the
//! tangents file (`TrackSettings::variations`, by sound and variation number).
//!
//! A project from before has no choice saved: its sound plays the variation most of its hits
//! do, with the values it has, so it sounds as it did.

use super::{Message, Tangents};
use crate::model::drums::{GM_MAP, ROWS};
use soundcraft_dsp::plugins::drum_sampler::VARIATION_CC;
use soundcraft_engine::model::TrackId;

/// The pad parameters a variation keeps, in [`crate::model::settings::PadVariations::values`]' order.
pub const KEPT: [&str; 4] = ["level", "tune", "decay", "pan"];

impl Tangents {
    /// How many variations drum track `t`'s sound `row` has (0 or 1: none to choose).
    pub(super) fn variation_count(&self, t: TrackId, row: usize) -> usize {
        self.custom_kit_of(t).map_or(0, |k| k.variations(row))
    }

    /// The variation drum track `t`'s sound `row` plays: the one chosen, else the one most of
    /// its hits play (the lowest of a tie), within its kit's count.
    pub(super) fn active_variation(&self, t: TrackId, row: usize) -> u8 {
        let n = self.variation_count(t, row);
        if n < 2 {
            return 0;
        }
        let name = ROWS.get(row).copied().unwrap_or("bd");
        let chosen = self.settings_of(t).variations.get(name).and_then(|p| p.active);
        let v = chosen.unwrap_or_else(|| {
            let mut count = [0usize; soundcraft_mix::MAX_VARIATIONS as usize];
            for h in self.studio.drum_hits_full(t).iter().filter(|h| h.0 == row) {
                count[usize::from(h.4)] += 1;
            }
            // The most, the lowest of a tie.
            (0..count.len()).rev().max_by_key(|v| count[*v]).map_or(0, |v| u8::try_from(v).unwrap_or(0))
        });
        u8::try_from(usize::from(v) % n).unwrap_or(0)
    }

    /// The variations' labels for sound `row` of drum track `t`: their names when short ones,
    /// else their numbers from 1.
    pub(super) fn variation_labels(&self, t: TrackId, row: usize) -> Vec<String> {
        let Some(kit) = self.custom_kit_of(t) else { return Vec::new() };
        let names: Vec<String> = kit.variation_names(row).iter().map(|n| n.to_lowercase()).collect();
        let mut distinct = names.clone();
        distinct.sort();
        distinct.dedup();
        if names.iter().all(|n| !n.is_empty() && n.chars().count() <= 8) && distinct.len() == names.len() {
            names
        } else {
            (1..=names.len()).map(|i| i.to_string()).collect()
        }
    }

    /// The edited drum track's sound `row` plays variation `v` (see the module): an undo step,
    /// then it plays once.
    pub(super) fn choose_variation(&mut self, row: usize, v: u8) {
        let t = self.studio.drums;
        let n = self.variation_count(t, row);
        if usize::from(v) >= n || n < 2 {
            return;
        }
        let from = self.active_variation(t, row);
        if from != v || self.settings_of(t).variations.get(ROWS[row]).and_then(|p| p.active).is_none() {
            let key = self.studio.gesture("variation");
            let mark = self.new_mark();
            let r = self.switch_variation(&key, mark, t, row, from, v);
            self.studio.end_gesture();
            self.report(r);
        }
        // Heard once, as a hit drawn is.
        let ch = self.studio.audition_channel(t);
        self.audition.control(ch, VARIATION_CC, v);
        self.audition.play(ch, GM_MAP.note(row), crate::studio::VELOCITY, super::audition::LENGTH);
    }

    fn switch_variation(&mut self, key: &str, mark: u64, t: TrackId, row: usize, from: u8, to: u8) -> crate::studio::Res<()> {
        let name = ROWS[row];
        let info = soundcraft_dsp::plugin_info(crate::model::drums::DRUM_SAMPLER).ok_or("no drum sampler")?;
        let ids: Vec<(&'static str, f32)> =
            KEPT.iter().filter_map(|k| info.params.iter().find(|p| p.id == format!("{name}_{k}"))).map(|p| (p.id, p.default)).collect();
        let now: Vec<f32> = ids.iter().map(|(id, d)| self.studio.drum_param(id).unwrap_or(*d)).collect();
        let mut s = self.settings_of(t);
        let pad = s.variations.entry(name.to_string()).or_default();
        pad.values.insert(from, [now[0], now[1], now[2], now[3]]);
        pad.active = Some(to);
        let next = pad.values.get(&to).copied().unwrap_or([ids[0].1, ids[1].1, ids[2].1, ids[3].1]);
        for ((id, _), v) in ids.iter().zip(next) {
            self.studio.set_drum_param(key, id, v)?;
        }
        // The hits that played the variation left play the chosen one.
        let hits: Vec<(usize, i64)> = self.studio.drum_hits_full(t).iter().filter(|h| h.0 == row && h.4 == from).map(|h| (h.0, h.1)).collect();
        self.studio.set_drum_variation(key, t, &hits, to)?;
        let mut all = self.projects.meta.tracks.clone();
        crate::model::settings::put(&mut all, t.0, s);
        self.projects.set_tracks(all);
        self.mark_settings(key, mark)
    }
}

impl Tangents {
    /// The look tool's `msg=variations`: a kit of the look's own (in its throwaway data folder)
    /// whose kick has three variations (three tones), on the drums, the kick chosen, its
    /// second variation playing.
    pub(super) fn look_variations(&mut self) -> bool {
        use crate::kits::{Kit, Source, Store};
        let Some(data) = self.projects.store.as_ref().map(|s| s.data().to_path_buf()) else { return false };
        let store = Store::new(&data);
        let mut kit = Kit::new(Store::new_id(), store.free_number(), "look kit");
        let names = ["soft", "round", "punch"];
        let mut kick = Vec::new();
        for (i, hz) in [55.0f32, 70.0, 95.0].iter().enumerate() {
            let path = data.join(format!("look-{}.wav", names[i]));
            let tone: Vec<f32> =
                (0..9600).map(|n| (n as f32 / 48_000.0 * hz * std::f32::consts::TAU).sin() * (1.0 - n as f32 / 9600.0) * 0.6).collect();
            if crate::recording::write_wav(&path, &[tone], 48_000).is_err() {
                return false;
            }
            kick.push(Source::File(path));
        }
        kit.instruments[0].samples = names.iter().map(|n| format!("{n}.wav")).collect();
        if store.save(&kit, &[kick]).is_err() {
            return false;
        }
        self.kits = super::kits::KitsState::new(Some(&data));
        let _ = self.update(Message::Kits(super::kits::KitMsg::Use(kit.id.clone())));
        let _ = self.update(Message::Mix(super::mixer::MixMsg::Tab(crate::model::mix::Channel::Drums)));
        self.view.pad = 0;
        self.choose_variation(0, 1);
        true
    }
}

/// The switch's press: sound `row`, variation `v`.
pub fn choose(row: usize, v: u8) -> Message {
    Message::Mix(super::mixer::MixMsg::Variation(row, v))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::kits::KitMsg;
    use crate::app::kits::tests::{app_with_kit, render_drums};
    use crate::model::drums::DRUM_SAMPLER;

    fn param(a: &Tangents, id: &str) -> f32 {
        let d = soundcraft_dsp::plugin_info(DRUM_SAMPLER).and_then(|i| i.param(id)).map_or(0.0, |p| p.default);
        a.studio.drum_param(id).unwrap_or(d)
    }

    /// An app on the sample kit (a kick of three variations, a snare of one), its kick's hits
    /// on the first variation.
    fn app() -> (Tangents, crate::tempdir::TempDir) {
        let (mut a, dir, kit) = app_with_kit();
        let _ = a.update(Message::Kits(KitMsg::Use(kit.id.clone())));
        a.use_kits(true);
        (a, dir)
    }

    #[test]
    fn only_a_sound_with_variations_has_a_choice() {
        let (a, _dir) = app();
        let t = a.studio.drums;
        assert_eq!((a.variation_count(t, 0), a.variation_count(t, 1)), (3, 1));
        assert_eq!(a.variation_labels(t, 0), ["k1", "k2", "k3"]);
        assert_eq!(a.active_variation(t, 0), 0, "as its hits play");
        // The panel's switch: on the kick, not on the snare.
        assert!(a.variation_switch_of(a.studio.drums, 0).is_some() && a.variation_switch_of(a.studio.drums, 1).is_none());
        // A stock kit: one sample a sound.
        let b = crate::app::roll::tests_support::app();
        assert_eq!(b.variation_count(b.studio.drums, 0), 0);
    }

    #[test]
    fn each_variation_keeps_its_own_values_and_the_hits_follow_in_one_step() {
        let (mut a, _dir) = app();
        let t = a.studio.drums;
        let before = render_drums(&mut a);
        // The first variation's own tune and level.
        a.studio.action("p", |s, k| s.set_drum_param(k, "bd_tune", 5.0).and_then(|()| s.set_drum_param(k, "bd_level", -6.0))).unwrap();
        let tuned = render_drums(&mut a);
        let _ = a.update(choose(0, 2));
        assert_eq!(a.active_variation(t, 0), 2);
        assert!(a.studio.drum_hits_full(t).iter().filter(|h| h.0 == 0).all(|h| h.4 == 2), "the kicks play it");
        assert_eq!((param(&a, "bd_tune"), param(&a, "bd_level")), (0.0, 0.0), "never chosen: the defaults");
        let other = render_drums(&mut a);
        assert!(other.iter().zip(&tuned).any(|(x, y)| (x - y).abs() > 1e-3), "another sample is heard");
        // Its own values, then back: the first's come back.
        a.studio.action("p", |s, k| s.set_drum_param(k, "bd_decay", 40.0)).unwrap();
        let _ = a.update(choose(0, 0));
        assert_eq!((param(&a, "bd_tune"), param(&a, "bd_level")), (5.0, -6.0));
        assert!(a.studio.drum_hits_full(t).iter().filter(|h| h.0 == 0).all(|h| h.4 == 0));
        assert_eq!(render_drums(&mut a), tuned, "as it was");
        let _ = a.update(choose(0, 2));
        assert_eq!(param(&a, "bd_decay"), 40.0, "the third's own decay");
        // One undo step takes the switch back, values, hits and choice.
        a.studio.undo().unwrap();
        a.sync();
        assert_eq!(a.active_variation(t, 0), 0);
        assert_eq!((param(&a, "bd_tune"), param(&a, "bd_level")), (5.0, -6.0));
        assert!(a.studio.drum_hits_full(t).iter().filter(|h| h.0 == 0).all(|h| h.4 == 0));
        assert_ne!(before, tuned);
    }

    #[test]
    fn the_choice_is_saved_with_the_project_and_old_projects_sound_the_same() {
        let (mut a, _dir) = app();
        let t = a.studio.drums;
        // An old project: hits on the second variation, values of its own, no choice saved.
        let hits: Vec<(usize, i64)> = a.studio.drum_hits_full(t).iter().filter(|h| h.0 == 0).map(|h| (h.0, h.1)).collect();
        a.studio.action("v", |s, k| s.set_drum_variation(k, t, &hits, 1).and_then(|()| s.set_drum_param(k, "bd_tune", -3.0))).unwrap();
        let old = render_drums(&mut a);
        assert_eq!(a.active_variation(t, 0), 1, "the one its hits play");
        assert!(a.settings_of(t).variations.is_empty(), "nothing written by looking");
        assert_eq!(render_drums(&mut a), old);
        // Chosen, then saved and read back.
        let _ = a.update(choose(0, 2));
        let text = serde_json::to_string(&a.projects.meta).unwrap();
        let back: crate::model::project::ProjectFile = serde_json::from_str(&text).unwrap();
        let v = back.tracks.get(&t.0.to_string()).and_then(|s| s.variations.get("bd")).cloned().unwrap();
        assert_eq!(v.active, Some(2));
        assert_eq!(v.values.get(&1).map(|x| x[1]), Some(-3.0), "the second's tune kept");
        // Choosing the one playing writes the choice, sounds the same.
        let _ = a.update(choose(0, 2));
        assert_eq!(a.active_variation(t, 0), 2);
    }
}
