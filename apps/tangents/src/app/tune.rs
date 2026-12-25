//! tg-tune in the app (tests): second in the chooser's tg- group, its two pads' undo steps and
//! automation, the key it follows (the project's, or its own), the pitch trace's path from the
//! player, and a bounce that sounds as the live transport does.

#[cfg(test)]
mod tests {
    use crate::app::Message;
    use crate::app::mixer::{MixMsg, TuneKey};
    use crate::model::mix::Channel;
    use crate::studio::Studio;
    use crate::ui::tune::Which;
    use crate::ui::xy::XyInput;
    use soundcraft_dsp::plugins::tune::TUNE_INFO;
    use soundcraft_playback::Player;
    use soundcraft_time::Range;

    const TUNE: &str = TUNE_INFO.id;

    #[test]
    fn the_chooser_lists_it_in_the_tg_group() {
        let fx = crate::mixer::builtin_effects();
        let names: Vec<&str> = fx.iter().take(10).map(|p| p.name.as_str()).collect();
        assert_eq!(
            names,
            ["tg-basics", "tg-brick", "tg-chop", "tg-dub", "tg-duck", "tg-plate", "tg-space", "tg-sunnnnnnn", "tg-tune", "tg-workshop"]
        );
    }

    fn add_tune(a: &mut crate::app::Tangents) -> usize {
        let _ = a.update(Message::Mix(MixMsg::Tab(Channel::Main)));
        let _ = a.update(Message::Mix(MixMsg::AddFx(TUNE.into())));
        let i = a.studio.effects(Channel::Main).iter().position(|f| f.plugin == TUNE).unwrap();
        a.studio.effects(Channel::Main)[i].slot
    }

    #[test]
    fn each_pad_moves_its_two_parameters_in_one_undo_step_and_resets_to_the_centre() {
        let mut a = crate::app::roll::tests_support::app();
        let slot = add_tune(&mut a);
        for id in ["speed", "strength", "throat", "glitch"] {
            assert_eq!(a.studio.fx_param(Channel::Main, slot, id), Some(0.5), "{id} stored, centred");
        }
        let _ = a.update(Message::Mix(MixMsg::Tune(slot, Which::Pitch, XyInput::Begin(Some((0.8, 0.9))))));
        let _ = a.update(Message::Mix(MixMsg::Tune(slot, Which::Pitch, XyInput::Drag { dx: 0.1, dy: 0.0, fine: false })));
        let _ = a.update(Message::Mix(MixMsg::Tune(slot, Which::Pitch, XyInput::End)));
        let _ = a.update(Message::Mix(MixMsg::Tune(slot, Which::Voice, XyInput::Begin(Some((0.2, 0.1))))));
        let _ = a.update(Message::Mix(MixMsg::Tune(slot, Which::Voice, XyInput::End)));
        let (sp, st) = a.tune_at(Channel::Main, slot, Which::Pitch);
        assert!((sp - 0.9).abs() < 1e-6 && (st - 0.9).abs() < 1e-6, "{sp} {st}");
        assert_eq!(a.tune_at(Channel::Main, slot, Which::Voice), (0.2, 0.1));
        a.studio.undo().unwrap();
        assert_eq!(a.tune_at(Channel::Main, slot, Which::Voice), (0.5, 0.5), "the voice pad's step");
        assert!((a.tune_at(Channel::Main, slot, Which::Pitch).0 - 0.9).abs() < 1e-6, "the pitch pad untouched");
        a.studio.undo().unwrap();
        assert_eq!(a.tune_at(Channel::Main, slot, Which::Pitch), (0.5, 0.5), "one step for both of its parameters");
        a.studio.redo().unwrap();
        let _ = a.update(Message::Mix(MixMsg::Tune(slot, Which::Pitch, XyInput::Reset)));
        assert_eq!(a.tune_at(Channel::Main, slot, Which::Pitch), (0.5, 0.5), "double-click: the centre");
    }

    #[test]
    fn the_pads_follow_and_write_automation() {
        let mut a = crate::app::roll::tests_support::app();
        let slot = add_tune(&mut a);
        let bar = a.studio.samples_at(a.studio.ticks_per_bar());
        a.studio.action("lane", |s, k| s.write_fx_point(k, (Channel::Main, slot), "glitch", 0, 0.0, None)).unwrap();
        a.studio.action("lane", |s, k| s.write_fx_point(k, (Channel::Main, slot), "glitch", bar, 1.0, None)).unwrap();
        assert!(a.studio.fx_automated(Channel::Main, slot, "glitch"));
        assert!((a.studio.fx_sounding(Channel::Main, slot, "glitch", bar / 2).unwrap() - 0.5).abs() < 1e-3);
        assert_eq!(a.tune_at(Channel::Main, slot, Which::Voice).1, 0.0, "the puck at the lane's start");
        let _ = a.update(Message::Mix(MixMsg::Tune(slot, Which::Voice, XyInput::Begin(Some((0.7, 0.3))))));
        let _ = a.update(Message::Mix(MixMsg::Tune(slot, Which::Voice, XyInput::End)));
        assert!((a.studio.fx_sounding(Channel::Main, slot, "glitch", 0).unwrap() - 0.3).abs() < 1e-6, "a point written");
        assert_eq!(a.studio.fx_param(Channel::Main, slot, "glitch"), Some(0.5), "the stored value stays");
        assert!((a.studio.fx_param(Channel::Main, slot, "throat").unwrap() - 0.7).abs() < 1e-6, "no lane: a value");
    }

    #[test]
    fn the_override_starts_from_the_project_key_and_takes_its_own() {
        let mut a = crate::app::roll::tests_support::app();
        let slot = add_tune(&mut a);
        a.studio.action("key", |s, k| s.set_key(k, 2, "dorian")).unwrap();
        let _ = a.update(Message::Mix(MixMsg::TuneKey(slot, TuneKey::Override)));
        let p = |a: &crate::app::Tangents, id| a.studio.fx_param(Channel::Main, slot, id).unwrap();
        assert_eq!((p(&a, "override"), p(&a, "key")), (1.0, 2.0));
        assert_eq!(crate::model::scales::mode_of(p(&a, "scale") as u16), Some("dorian"));
        let _ = a.update(Message::Mix(MixMsg::TuneKey(slot, TuneKey::Root(9))));
        let _ = a.update(Message::Mix(MixMsg::TuneKey(slot, TuneKey::Mode("pelog".into()))));
        assert_eq!(p(&a, "key"), 9.0);
        assert_eq!(crate::model::scales::mode_of(p(&a, "scale") as u16), Some("pelog"));
        let _ = a.update(Message::Mix(MixMsg::TuneKey(slot, TuneKey::Override)));
        assert_eq!(p(&a, "override"), 0.0, "off again: the project's key");
        a.studio.undo().unwrap();
        assert_eq!(p(&a, "override"), 1.0);
    }

    /// The pitch trace's readings over `blocks` blocks of the live transport.
    fn trace(s: &Studio, blocks: usize) -> crate::ui::tune::Trace {
        let (player, mut driver) = Player::driven(s.engine.session_arc());
        let (a, b) = s.loop_range();
        player.play(a, None, Some(Range::new(a, b)));
        let mut meters = crate::app::mixer::Meters::default();
        let mut now = std::time::Instant::now();
        for _ in 0..blocks {
            let _ = driver.render(512);
            now += std::time::Duration::from_millis(11);
            meters.tick(&player, now);
        }
        meters.tunes.get(&s.main_track().unwrap()).copied().expect("a trace for main")
    }

    #[test]
    fn the_trace_comes_from_the_player_and_follows_the_project_key() {
        let mut s = Studio::new().unwrap();
        crate::demo::fill(&mut s).unwrap();
        let slot = s.action("fx", |s, k| s.add_effect(k, Channel::Main, TUNE)).unwrap();
        s.action("key", |s, k| s.set_key(k, 7, "major")).unwrap();
        let t = trace(&s, 200);
        assert_eq!(t.slot, slot);
        assert_eq!((t.reading.root, t.reading.mask), (7, soundcraft_dsp::scales::mask_of("major").unwrap()));
        assert!(t.points().any(|p| p.input.is_finite()), "something heard");
        s.action("key", |s, k| s.set_key(k, 1, "minor pentatonic")).unwrap();
        let t = trace(&s, 20);
        assert_eq!((t.reading.root, t.reading.mask), (1, soundcraft_dsp::scales::mask_of("minor pentatonic").unwrap()));
        // Its own key wins.
        s.action("own", |s, k| {
            s.set_fx_param(k, Channel::Main, slot, "override", 1.0)?;
            s.set_fx_param(k, Channel::Main, slot, "key", 4.0)?;
            s.set_fx_param(k, Channel::Main, slot, "scale", 0b101010110101 as f32)
        })
        .unwrap();
        let t = trace(&s, 20);
        assert_eq!((t.reading.root, t.reading.mask), (4, 0b101010110101));
    }

    #[test]
    fn a_bounce_sounds_as_the_live_transport_through_tg_tune_on_main() {
        for (glitch, throat) in [(0.5, 0.5), (1.0, 1.0)] {
            let mut s = Studio::new().unwrap();
            crate::demo::fill(&mut s).unwrap();
            let slot = s.action("fx", |s, k| s.add_effect(k, Channel::Main, TUNE)).unwrap();
            s.action("tune", |s, k| {
                s.store_defaults(k, Channel::Main, slot)?;
                s.set_fx_param(k, Channel::Main, slot, "glitch", glitch)?;
                s.set_fx_param(k, Channel::Main, slot, "throat", throat)
            })
            .unwrap();
            let (a, b) = s.loop_range();
            let frames = usize::try_from(b - a).unwrap().min(96_000);
            let bounced = soundcraft_mix::render_range(s.engine.session(), Range::new(a, a + frames as i64), 1024);
            let bounced = &bounced[0];
            let (player, mut driver) = Player::driven(s.engine.session_arc());
            player.play(a, None, Some(Range::new(a, b)));
            let mut heard = Vec::new();
            while heard.len() < frames {
                heard.extend(driver.render(256).chunks(2).map(|f| f[0]));
            }
            let lag = soundcraft_dsp::create(TUNE).map_or(0, |mut p| {
                p.prepare(s.engine.session().sample_rate.as_f64() as f32, 512, 2);
                p.latency()
            });
            let diff = |from: usize, to: usize| (from..to).map(|i| (heard[i] - bounced[(i - lag).min(frames - 1)]).abs()).fold(0.0f32, f32::max);
            let peak = bounced.iter().fold(0.0f32, |m, v| m.max(v.abs()));
            let settled = diff(48_000, frames - 4_096);
            eprintln!("glitch {glitch}: start {:.4}, settled {settled}, peak {peak:.2}", diff(lag + 2_000, 24_000));
            assert!(peak > 0.1 && bounced.iter().all(|v| v.is_finite()));
            assert_eq!(settled, 0.0, "bounce = live once settled (glitch {glitch})");
        }
    }
}
