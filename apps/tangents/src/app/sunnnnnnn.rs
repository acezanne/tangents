//! tg-sunnnnnnn in the app: each insert's serial number (its wear's seed, so two amps on two
//! tracks age differently and the same amp sounds the same every time), and the tests: the
//! chooser's tg- group, the pads' undo steps, every control a lane and a matrix target (the
//! serial is not one: it names the instance), the panel in both modes, a save and reopen.

use crate::model::mix::Channel;
use crate::studio::Studio;

/// A serial number for the amp in `slot` of `ch`'s track (0 … 9999): from the track and slot,
/// stirred so neighbours differ.
pub(super) fn serial_for(s: &Studio, ch: Channel, slot: usize) -> f32 {
    let track = s.channel_track(ch).map_or(0, |t| t.0);
    let mut h = track.wrapping_mul(0x9e37_79b9_7f4a_7c15) ^ (slot as u64).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    h ^= h >> 31;
    h = h.wrapping_mul(0x94d0_49bb_1331_11eb);
    h ^= h >> 29;
    (h % 10_000) as f32
}

#[cfg(test)]
mod tests {
    use crate::app::Message;
    use crate::app::mixer::{MixMsg, Target};
    use crate::model::mix::Channel;
    use crate::ui::knob::KnobInput;
    use crate::ui::sunnnnnnn::Which;
    use crate::ui::theme::{self, Palette};
    use crate::ui::xy::XyInput;
    use soundcraft_dsp::plugins::sunnnnnnn::{CABS, SUNNNNNNN_INFO};

    const AMP: &str = SUNNNNNNN_INFO.id;

    fn add_amp(a: &mut crate::app::Tangents, ch: Channel) -> usize {
        let _ = a.update(Message::Mix(MixMsg::Tab(ch)));
        let _ = a.update(Message::Mix(MixMsg::AddFx(AMP.into())));
        a.studio.effects(ch).iter().rev().find(|f| f.plugin == AMP).unwrap().slot
    }

    #[test]
    fn it_is_in_the_tg_group() {
        let fx = crate::mixer::builtin_effects();
        let tg: Vec<&str> = fx.iter().take_while(|p| crate::mixer::is_tg(&p.name)).map(|p| p.name.as_str()).collect();
        assert_eq!(tg, ["tg-basics", "tg-brick", "tg-chop", "tg-dub", "tg-duck", "tg-match", "tg-plate", "tg-space", "tg-sunnnnnnn", "tg-tune", "tg-workshop"]);
    }

    #[test]
    fn every_control_is_a_lane_and_a_matrix_target_but_the_serial() {
        let ids: Vec<&str> = crate::app::matrix::plugin_params(AMP).iter().map(|p| p.id).collect();
        let want: Vec<&str> = SUNNNNNNN_INFO.params.iter().map(|p| p.id).filter(|id| *id != "serial").collect();
        assert_eq!(ids, want);
    }

    #[test]
    fn each_amp_gets_its_own_serial() {
        let mut a = crate::app::roll::tests_support::app();
        let one = add_amp(&mut a, Channel::Inst(0));
        let two = add_amp(&mut a, Channel::Inst(0));
        let three = add_amp(&mut a, Channel::Main);
        let serial = |a: &crate::app::Tangents, ch, s| a.studio.fx_param(ch, s, "serial").unwrap();
        let s = [serial(&a, Channel::Inst(0), one), serial(&a, Channel::Inst(0), two), serial(&a, Channel::Main, three)];
        assert!(s[0] != s[1] && s[0] != s[2] && s[1] != s[2], "{s:?}");
        assert!(s.iter().all(|v| (0.0..10_000.0).contains(v) && v.fract() == 0.0));
    }

    #[test]
    fn the_pads_move_two_knobs_in_one_step_and_stay_where_left() {
        let mut a = crate::app::roll::tests_support::app();
        let ch = Channel::Inst(0);
        let slot = add_amp(&mut a, ch);
        let v = |a: &crate::app::Tangents, id: &str| a.studio.fx_param(ch, slot, id).unwrap();
        let steps = a.studio.engine.undo_history().len();
        let _ = a.update(Message::Mix(MixMsg::Sunnnnnnn(ch, slot, Which::Tone, XyInput::Begin(Some((0.8, 0.3))))));
        let _ = a.update(Message::Mix(MixMsg::Sunnnnnnn(ch, slot, Which::Tone, XyInput::Drag { dx: -0.1, dy: 0.0, fine: false })));
        let _ = a.update(Message::Mix(MixMsg::Sunnnnnnn(ch, slot, Which::Tone, XyInput::End)));
        assert!((v(&a, "bass") - 0.7).abs() < 1e-5 && (v(&a, "treble") - 0.3).abs() < 1e-5, "{} {}", v(&a, "bass"), v(&a, "treble"));
        assert_eq!(a.studio.engine.undo_history().len(), steps + 1, "one step");
        // A double-click: the defaults.
        let _ = a.update(Message::Mix(MixMsg::Sunnnnnnn(ch, slot, Which::Volume, XyInput::Begin(Some((0.9, 0.9))))));
        let _ = a.update(Message::Mix(MixMsg::Sunnnnnnn(ch, slot, Which::Volume, XyInput::End)));
        let _ = a.update(Message::Mix(MixMsg::Sunnnnnnn(ch, slot, Which::Volume, XyInput::Reset)));
        assert_eq!((v(&a, "normal"), v(&a, "brite")), Which::Volume.reset());
        a.studio.undo().unwrap();
        assert!((v(&a, "normal") - 0.9).abs() < 1e-5);
        // The speaker switch: an undo step.
        let _ = a.update(Message::Mix(MixMsg::SunnnnnnnSet(ch, slot, "cab", 2.0)));
        assert_eq!(v(&a, "cab"), 2.0);
        a.studio.undo().unwrap();
        assert_eq!(v(&a, "cab"), 0.0);
    }

    #[test]
    fn it_is_saved_with_the_project() {
        let mut a = crate::app::roll::tests_support::app();
        let ch = Channel::Inst(0);
        let slot = add_amp(&mut a, ch);
        let set = [("master", 0.35), ("normal", 0.8), ("brite", 0.1), ("bass", 0.9), ("mid", 0.2), ("treble", 0.65), ("presence", 0.7), ("input", 13.5)];
        a.studio
            .action("amp", |s, k| {
                for (id, v) in set {
                    s.set_fx_param(k, ch, slot, id, v)?;
                }
                s.set_fx_param(k, ch, slot, "condition", 0.9)?;
                s.set_fx_param(k, ch, slot, "cab", 1.0)
            })
            .unwrap();
        let serial = a.studio.fx_param(ch, slot, "serial").unwrap();
        let dir = crate::tempdir::TempDir::new("tangents-amp-save");
        let path = dir.join("session.scraft");
        a.studio.save(&path).unwrap();
        let o = crate::studio::Studio::open(&path).unwrap();
        assert!(o.effects(ch).iter().any(|f| f.slot == slot && f.plugin == AMP));
        for (id, v) in set.into_iter().chain([("condition", 0.9), ("cab", 1.0), ("serial", serial)]) {
            assert_eq!(o.fx_param(ch, slot, id), Some(v), "{id}");
        }
    }

    #[test]
    fn input_is_a_db_slider_an_undo_step_and_reads_0_db_where_it_was_never_set() {
        let mut a = crate::app::roll::tests_support::app();
        let ch = Channel::Inst(0);
        let slot = add_amp(&mut a, ch);
        assert_eq!(a.studio.fx_param(ch, slot, "input"), Some(0.0));
        // An amp saved before the input existed: its parameters without it read 0 dB (the amp
        // as it was).
        let dir = crate::tempdir::TempDir::new("tangents-amp-input");
        let path = dir.join("session.scraft");
        a.studio.save(&path).unwrap();
        // Every parameter map holding the amp's ("brite" with "input"), without its input.
        fn strip(v: &mut serde_json::Value) -> usize {
            match v {
                serde_json::Value::Object(m) => {
                    let mut n = usize::from(m.contains_key("brite") && m.remove("input").is_some());
                    if m.contains_key("brite") {
                        m.remove("feedback");
                        m.remove("feedback_amount");
                    }
                    n += m.values_mut().map(strip).sum::<usize>();
                    n
                }
                serde_json::Value::Array(a) => a.iter_mut().map(strip).sum(),
                _ => 0,
            }
        }
        let mut saved: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        assert!(strip(&mut saved) > 0, "the input was saved");
        std::fs::write(&path, serde_json::to_string(&saved).unwrap()).unwrap();
        let o = crate::studio::Studio::open(&path).unwrap();
        assert!(!o.insert(ch, slot).unwrap().params.contains_key("input"));
        assert_eq!(o.fx_param(ch, slot, "input"), Some(0.0));
        assert_eq!((o.fx_param(ch, slot, "feedback"), o.fx_param(ch, slot, "feedback_amount")), (Some(0.0), Some(5.0)));
        // The slider: dragged up, one step; double-click: 0 dB again.
        let target = Target::Fx(ch, slot);
        let steps = a.studio.engine.undo_history().len();
        for i in [KnobInput::Begin, KnobInput::Drag { dy: -60.0, fine: false }, KnobInput::Drag { dy: -60.0, fine: false }, KnobInput::End] {
            let _ = a.update(Message::Mix(MixMsg::Param(target, "input", i)));
        }
        let up = a.studio.fx_param(ch, slot, "input").unwrap();
        assert!(up > 0.0 && up <= 24.0, "{up}");
        assert_eq!(a.studio.engine.undo_history().len(), steps + 1, "one step");
        let _ = a.update(Message::Mix(MixMsg::Param(target, "input", KnobInput::Reset)));
        assert_eq!(a.studio.fx_param(ch, slot, "input"), Some(0.0));
        a.studio.undo().unwrap();
        assert_eq!(a.studio.fx_param(ch, slot, "input"), Some(up));
    }

    #[test]
    fn the_tuner_is_the_views_and_the_room_feedback_an_undo_step() {
        let mut a = crate::app::roll::tests_support::app();
        let ch = Channel::Inst(0);
        let slot = add_amp(&mut a, ch);
        a.view.fx_open = Some(slot);
        let steps = a.studio.engine.undo_history().len();
        let _ = a.update(Message::Mix(MixMsg::Tuner(ch, slot)));
        assert_eq!(a.view.tuners, vec![(ch, slot)]);
        assert_eq!(a.studio.engine.undo_history().len(), steps, "the tuner is no undo step");
        // A reading in: the steadied note shows.
        let t = a.studio.channel_track(ch).unwrap();
        let reading = |count| soundcraft_dsp::AmpReading { hz: 110.0 * 2f32.powf(4.0 / 1200.0), clarity: 0.95, count };
        for k in 1..4 {
            a.meters.fx.amps.entry(t).or_default().feed(slot, reading(k));
        }
        assert_eq!(a.meters.fx.amps[&t].shown.map(|(n, c)| (n, c.round())), Some((45, 4.0)));
        // The room feedback: off where never set (an old project), on as one undo step.
        assert_eq!(a.studio.fx_param(ch, slot, "feedback"), Some(0.0));
        assert_eq!(a.studio.fx_param(ch, slot, "feedback_amount"), Some(5.0));
        let _ = a.update(Message::Mix(MixMsg::SunnnnnnnSet(ch, slot, "feedback", 1.0)));
        assert_eq!(a.studio.engine.undo_history().len(), steps + 1);
        for p in [Palette::DARK, Palette::LIGHT] {
            theme::install(p);
            let _ = a.view();
        }
        theme::install(Palette::DARK);
        let _ = a.update(Message::Mix(MixMsg::Tuner(ch, slot)));
        assert!(a.view.tuners.is_empty());
    }

    #[test]
    fn the_panel_builds_in_both_modes_on_a_track_and_an_aux() {
        let mut a = crate::app::roll::tests_support::app();
        let ch = Channel::Inst(0);
        let slot = add_amp(&mut a, ch);
        a.view.fx_open = Some(slot);
        let target = Target::Fx(ch, slot);
        for i in [KnobInput::Begin, KnobInput::Drag { dy: -100.0, fine: false }, KnobInput::End] {
            let _ = a.update(Message::Mix(MixMsg::Param(target, "condition", i)));
        }
        assert!(a.studio.fx_param(ch, slot, "condition").unwrap() > 0.5, "{:?}", a.studio.fx_param(ch, slot, "condition"));
        let look = |a: &mut crate::app::Tangents| {
            for p in [Palette::DARK, Palette::LIGHT] {
                theme::install(p);
                let _ = a.view();
            }
        };
        a.studio.action("input", |s, k| s.set_fx_param(k, ch, slot, "input", 24.0)).unwrap();
        for (k, _) in CABS.iter().enumerate() {
            let _ = a.update(Message::Mix(MixMsg::SunnnnnnnSet(ch, slot, "cab", k as f32)));
            look(&mut a);
        }
        // On an aux return.
        a.studio.action("aux", |s, k| s.set_aux_effect(k, 1, AMP)).unwrap();
        let _ = a.update(Message::Mix(MixMsg::Tab(Channel::Aux(1))));
        look(&mut a);
        assert_eq!(a.studio.aux_effect(1).as_deref(), Some(AMP));
        theme::install(Palette::DARK);
    }
}
