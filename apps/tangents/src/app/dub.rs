//! tg-dub in the app (tests): the chooser's tg- group, the pad's and switches' undo steps on an
//! insert and on an aux, the tape's path from the player to the display, and a bounce that
//! sounds as the live transport does.

#[cfg(test)]
mod tests {
    use crate::app::Message;
    use crate::app::mixer::{DUB_PAD, DUB_RESET, MixMsg};
    use crate::model::mix::Channel;
    use crate::state::Popup;
    use crate::studio::Studio;
    use crate::ui::xy::XyInput;
    use soundcraft_dsp::plugins::dub::{DUB_INFO, MODES};
    use soundcraft_playback::Player;
    use soundcraft_time::Range;

    const DUB: &str = DUB_INFO.id;

    fn add_dub(a: &mut crate::app::Tangents) -> usize {
        let _ = a.update(Message::Mix(MixMsg::Tab(Channel::Main)));
        let _ = a.update(Message::Mix(MixMsg::AddFx(DUB.into())));
        a.studio.effects(Channel::Main).iter().find(|f| f.plugin == DUB).unwrap().slot
    }

    #[test]
    fn it_is_in_the_tg_group() {
        let fx = crate::mixer::builtin_effects();
        let tg: Vec<&str> = fx.iter().take_while(|p| crate::mixer::is_tg(&p.name)).map(|p| p.name.as_str()).collect();
        assert_eq!(tg, ["tg-basics", "tg-brick", "tg-chop", "tg-dub", "tg-duck", "tg-match", "tg-plate", "tg-space", "tg-sunnnnnnn", "tg-tune", "tg-workshop"]);
    }

    #[test]
    fn the_pad_moves_rate_and_intensity_in_one_step_on_an_aux_too() {
        let mut a = crate::app::roll::tests_support::app();
        let slot = add_dub(&mut a);
        let v = |a: &crate::app::Tangents, ch: Channel, s: usize, id: &str| a.studio.fx_param(ch, s, id).unwrap();
        let _ = a.update(Message::Mix(MixMsg::Dub(Channel::Main, slot, XyInput::Begin(Some((0.8, 0.9))))));
        let _ = a.update(Message::Mix(MixMsg::Dub(Channel::Main, slot, XyInput::Drag { dx: -0.1, dy: 0.0, fine: false })));
        let _ = a.update(Message::Mix(MixMsg::Dub(Channel::Main, slot, XyInput::End)));
        assert!((v(&a, Channel::Main, slot, DUB_PAD[0]) - 0.7).abs() < 1e-6 && (v(&a, Channel::Main, slot, DUB_PAD[1]) - 0.9).abs() < 1e-6);
        a.studio.undo().unwrap();
        assert_eq!((v(&a, Channel::Main, slot, "rate"), v(&a, Channel::Main, slot, "intensity")), DUB_RESET, "one step");
        let _ = a.update(Message::Mix(MixMsg::SetAux(1, DUB.into())));
        assert_eq!(a.studio.fx_param(Channel::Aux(1), 0, "mix"), Some(100.0), "fully wet on a return");
        let _ = a.update(Message::Mix(MixMsg::Dub(Channel::Aux(1), 0, XyInput::Begin(Some((0.2, 0.3))))));
        let _ = a.update(Message::Mix(MixMsg::Dub(Channel::Aux(1), 0, XyInput::End)));
        assert!((v(&a, Channel::Aux(1), 0, "rate") - 0.2).abs() < 1e-6);
        let _ = a.update(Message::Mix(MixMsg::Dub(Channel::Aux(1), 0, XyInput::Reset)));
        assert_eq!((v(&a, Channel::Aux(1), 0, "rate"), v(&a, Channel::Aux(1), 0, "intensity")), DUB_RESET);
    }

    #[test]
    fn the_mode_sync_and_hold_are_undo_steps_and_the_chooser_closes() {
        let mut a = crate::app::roll::tests_support::app();
        let slot = add_dub(&mut a);
        let _ = a.update(Message::Toggle(Popup::DubMode(Channel::Main, slot)));
        let spring = MODES.iter().position(|m| *m == "2+3 + spring").unwrap() as f32;
        let _ = a.update(Message::Mix(MixMsg::DubSet(Channel::Main, slot, "mode", spring)));
        assert_eq!(a.view.popup, None);
        assert_eq!(a.studio.fx_param(Channel::Main, slot, "mode"), Some(spring));
        let _ = a.update(Message::Mix(MixMsg::DubSet(Channel::Main, slot, "sync", 1.0)));
        let _ = a.update(Message::Mix(MixMsg::DubSet(Channel::Main, slot, "hold", 1.0)));
        a.studio.undo().unwrap();
        assert_eq!(a.studio.fx_param(Channel::Main, slot, "hold"), Some(0.0));
        assert_eq!(a.studio.fx_param(Channel::Main, slot, "sync"), Some(1.0));
    }

    #[test]
    fn every_parameter_is_a_lane_and_a_matrix_target() {
        let ids: Vec<&str> = crate::app::matrix::plugin_params(DUB).iter().map(|p| p.id).collect();
        assert_eq!(ids.len(), DUB_INFO.params.len());
    }

    fn demo_with_dub(intensity: f32) -> (Studio, usize) {
        let mut s = Studio::new().unwrap();
        crate::demo::fill(&mut s).unwrap();
        let slot = s.action("fx", |s, k| s.add_effect(k, Channel::Main, DUB)).unwrap();
        s.action("dub", |s, k| {
            s.set_fx_param(k, Channel::Main, slot, "intensity", intensity)?;
            s.set_fx_param(k, Channel::Main, slot, "wow", 0.6)?;
            s.set_fx_param(k, Channel::Main, slot, "noise", 0.4)?;
            s.set_fx_param(k, Channel::Main, slot, "mode", 10.0)
        })
        .unwrap();
        (s, slot)
    }

    #[test]
    fn the_player_carries_the_tape_to_the_display() {
        let (s, slot) = demo_with_dub(0.5);
        let (player, mut driver) = Player::driven(s.engine.session_arc());
        let (a, b) = s.loop_range();
        player.play(a, None, Some(Range::new(a, b)));
        let mut meters = crate::app::mixer::Meters::default();
        let t = s.main_track().unwrap();
        let mut now = std::time::Instant::now();
        for _ in 0..100 {
            let _ = driver.render(512);
            now += std::time::Duration::from_millis(11);
            meters.tick(&player, now);
        }
        let d = meters.fx.dubs.get(&t).copied().expect("a display for main");
        assert_eq!(d.slot, slot);
        assert!(d.reading.tape.iter().any(|v| *v > 0.01), "something on the tape");
        assert_eq!(d.reading.heads, [true, true, true]);
        assert!(d.reading.spring.is_some());
        assert!(meters.live());
    }

    #[test]
    fn a_bounce_sounds_as_the_live_transport_through_tg_dub_on_main() {
        // Short repeats, so what the bounce's pre-roll leaves on the tape has gone by the time
        // the two are compared; wow and hiss on (they follow the timeline).
        let (mut s, slot) = demo_with_dub(0.2);
        s.action("dub", |s, k| s.set_fx_param(k, Channel::Main, slot, "rate", 1.0)).unwrap();
        let (a, b) = s.loop_range();
        let frames = usize::try_from(b - a).unwrap().min(96_000);
        let bounced = soundcraft_mix::render_range(s.engine.session(), Range::new(a, a + frames as i64), 1024);
        let (player, mut driver) = Player::driven(s.engine.session_arc());
        player.play(a, None, Some(Range::new(a, b)));
        let mut heard = Vec::new();
        while heard.len() < frames {
            heard.extend(driver.render(256).chunks(2).map(|f| f[0]));
        }
        let from = 60_000.min(frames / 2);
        let diff = (from..frames).map(|i| (heard[i] - bounced[0][i]).abs()).fold(0.0f32, f32::max);
        let peak = bounced[0].iter().fold(0.0f32, |m, v| m.max(v.abs()));
        assert!(peak > 0.05, "it sounds ({peak})");
        assert!(diff < 1e-4, "bounce = live: {diff}");
    }
}
