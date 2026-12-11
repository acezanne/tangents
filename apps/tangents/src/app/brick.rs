//! tg-brick in the app (tests): the chooser's tg- group, the pad's undo steps and automation,
//! the meters' path from the player, and a bounce that sounds as the live transport does.

#[cfg(test)]
mod tests {
    use crate::app::Message;
    use crate::app::mixer::MixMsg;
    use crate::model::mix::Channel;
    use crate::studio::Studio;
    use crate::ui::xy::XyInput;
    use soundcraft_dsp::plugins::brick::BRICK_INFO;
    use soundcraft_playback::Player;
    use soundcraft_time::Range;

    const BRICK: &str = BRICK_INFO.id;

    #[test]
    fn the_chooser_lists_the_tg_family_first() {
        let fx = crate::mixer::builtin_effects();
        assert_eq!(fx.first().map(|p| p.name.as_str()), Some("tg-basics"));
        let tg = fx.iter().take_while(|p| crate::mixer::is_tg(&p.name)).count();
        assert!(fx.iter().skip(tg).all(|p| !crate::mixer::is_tg(&p.name)), "one group");
        assert!(fx.iter().skip(tg).zip(fx.iter().skip(tg + 1)).all(|(a, b)| a.name <= b.name), "the rest by name");
    }

    fn add_brick(a: &mut crate::app::Tangents) -> usize {
        let _ = a.update(Message::Mix(MixMsg::Tab(Channel::Main)));
        let _ = a.update(Message::Mix(MixMsg::AddFx(BRICK.into())));
        let slot = a.studio.effects(Channel::Main).iter().position(|f| f.plugin == BRICK).unwrap();
        a.studio.effects(Channel::Main)[slot].slot
    }

    #[test]
    fn the_pad_moves_amount_and_character_in_one_undo_step_and_resets_to_off() {
        let mut a = crate::app::roll::tests_support::app();
        let slot = add_brick(&mut a);
        // Added with its parameters stored (so lanes on them play), off and centred.
        assert_eq!(a.studio.fx_param(Channel::Main, slot, "amount"), Some(0.0));
        assert_eq!(a.studio.fx_param(Channel::Main, slot, "character"), Some(0.5));
        assert_eq!(a.view.fx_open, Some(slot), "it opens");
        let _ = a.update(Message::Mix(MixMsg::Brick(slot, XyInput::Begin(Some((0.25, 0.5))))));
        let _ = a.update(Message::Mix(MixMsg::Brick(slot, XyInput::Drag { dx: 0.25, dy: -0.25, fine: false })));
        let _ = a.update(Message::Mix(MixMsg::Brick(slot, XyInput::End)));
        let (c, amt) = a.brick_at(Channel::Main, slot);
        assert!((c - 0.5).abs() < 1e-6 && (amt - 0.75).abs() < 1e-6, "{c} {amt}");
        a.studio.undo().unwrap();
        assert_eq!(a.brick_at(Channel::Main, slot), (0.5, 0.0), "one step");
        a.studio.redo().unwrap();
        let _ = a.update(Message::Mix(MixMsg::Brick(slot, XyInput::Reset)));
        assert_eq!(a.brick_at(Channel::Main, slot), (0.5, 0.0), "double-click: off, centred");
        a.studio.undo().unwrap();
        assert!((a.brick_at(Channel::Main, slot).1 - 0.75).abs() < 1e-6, "the reset is its own step");
    }

    #[test]
    fn the_pad_follows_and_writes_automation() {
        let mut a = crate::app::roll::tests_support::app();
        let slot = add_brick(&mut a);
        let bar = a.studio.samples_at(a.studio.ticks_per_bar());
        a.studio.action("lane", |s, k| s.write_fx_point(k, (Channel::Main, slot), "amount", 0, 0.2, None)).unwrap();
        a.studio.action("lane", |s, k| s.write_fx_point(k, (Channel::Main, slot), "amount", bar, 0.8, None)).unwrap();
        assert!(a.studio.fx_automated(Channel::Main, slot, "amount"));
        assert!(!a.studio.fx_automated(Channel::Main, slot, "character"));
        // The puck shows the lane's value at the playhead.
        assert!((a.studio.fx_sounding(Channel::Main, slot, "amount", bar / 2).unwrap() - 0.5).abs() < 1e-3);
        assert!((a.brick_at(Channel::Main, slot).1 - 0.2).abs() < 1e-6, "at the start");
        // Moving it writes a point at the playhead (snapped while stopped) and sets the
        // character, which has no lane, as a value.
        let _ = a.update(Message::Mix(MixMsg::Brick(slot, XyInput::Begin(Some((0.9, 0.6))))));
        let _ = a.update(Message::Mix(MixMsg::Brick(slot, XyInput::End)));
        assert!((a.studio.fx_sounding(Channel::Main, slot, "amount", 0).unwrap() - 0.6).abs() < 1e-6);
        assert_eq!(a.studio.fx_param(Channel::Main, slot, "amount"), Some(0.0), "the stored value stays");
        assert!((a.studio.fx_param(Channel::Main, slot, "character").unwrap() - 0.9).abs() < 1e-6);
        // The engine plays the lane, not the stored value (0): full amount on a lane is louder.
        let rms = |s: &Studio| {
            let x = soundcraft_mix::render_range(s.engine.session(), Range::new(0, bar), 1024);
            (x[0].iter().map(|v| f64::from(*v).powi(2)).sum::<f64>() / bar as f64).sqrt()
        };
        let mut plain = Studio::new().unwrap();
        crate::demo::fill(&mut plain).unwrap();
        let mut laned = Studio::new().unwrap();
        crate::demo::fill(&mut laned).unwrap();
        let slot = laned.action("fx", |s, k| s.add_effect(k, Channel::Main, BRICK)).unwrap();
        laned
            .action("lane", |s, k| {
                s.store_defaults(k, Channel::Main, slot)?;
                s.write_fx_point(k, (Channel::Main, slot), "amount", 0, 1.0, None)
            })
            .unwrap();
        let (quiet, loud) = (rms(&plain), rms(&laned));
        assert!(loud > quiet * 2.0, "{quiet} -> {loud}");
    }

    /// The left channel of the live transport for `frames`, in device-sized blocks.
    fn live(s: &Studio, frames: usize) -> Vec<f32> {
        let (player, mut driver) = Player::driven(s.engine.session_arc());
        let (a, b) = s.loop_range();
        player.play(a, None, Some(Range::new(a, b)));
        let mut out = Vec::new();
        while out.len() < frames {
            let x = driver.render(256);
            out.extend(x.chunks(2).map(|f| f[0]));
        }
        out.truncate(frames);
        out
    }

    #[test]
    fn a_bounce_sounds_as_the_live_transport_through_tg_brick_on_main() {
        let mut s = Studio::new().unwrap();
        crate::demo::fill(&mut s).unwrap();
        let slot = s.action("fx", |s, k| s.add_effect(k, Channel::Main, BRICK)).unwrap();
        s.action("brick", |s, k| {
            s.set_fx_param(k, Channel::Main, slot, "amount", 0.8)?;
            s.set_fx_param(k, Channel::Main, slot, "character", 0.7)
        })
        .unwrap();
        let (a, b) = s.loop_range();
        let frames = usize::try_from(b - a).unwrap().min(96_000);
        let bounced = soundcraft_mix::render_range(s.engine.session(), Range::new(a, a + frames as i64), 1024);
        let bounced = &bounced[0];
        let heard = live(&s, frames);
        // Aligned: the bounce makes up main's insert latency, the live output is that late.
        let lag = -i64::try_from(soundcraft_dsp::create(BRICK).map_or(0, |mut p| {
            p.prepare(s.engine.session().sample_rate.as_f64() as f32, 512, 2);
            p.latency()
        }))
        .unwrap();
        let diff = |from: usize, to: usize| {
            (from..to).map(|i| (heard[i] - bounced[usize::try_from(i as i64 + lag).unwrap_or(0).min(frames - 1)]).abs()).fold(0.0f32, f32::max)
        };
        // The first half second differs a little (the live transport starts its limiter from rest
        // a latency later than the bounce's pre-roll), then the two are the same samples.
        let start = diff(2_000, 24_000);
        let settled = diff(48_000, frames - 4_096);
        let peak = bounced.iter().fold(0.0f32, |m, v| m.max(v.abs()));
        assert!(peak > 0.3 && peak <= soundcraft_dsp::db_to_gain(-1.0) + 1e-6, "it sounds, under the ceiling ({peak})");
        assert!(start < 0.01, "the start: {start}");
        assert_eq!(settled, 0.0, "bounce = live once settled");
    }

    #[test]
    fn the_player_carries_the_meters_to_the_display() {
        let mut s = Studio::new().unwrap();
        crate::demo::fill(&mut s).unwrap();
        let slot = s.action("fx", |s, k| s.add_effect(k, Channel::Main, BRICK)).unwrap();
        s.action("brick", |s, k| s.set_fx_param(k, Channel::Main, slot, "amount", 1.0)).unwrap();
        let (player, mut driver) = Player::driven(s.engine.session_arc());
        let (a, b) = s.loop_range();
        player.play(a, None, Some(Range::new(a, b)));
        let mut meters = crate::app::mixer::Meters::default();
        let t = s.main_track().unwrap();
        let mut now = std::time::Instant::now();
        for _ in 0..200 {
            let _ = driver.render(512);
            now += std::time::Duration::from_millis(11);
            meters.tick(&player, now);
        }
        let d = meters.bricks.get(&t).copied().expect("a display for main");
        assert_eq!(d.slot, slot);
        assert!(d.reading.gain_reduction_db > 3.0, "{}", d.reading.gain_reduction_db);
        assert!(d.reading.momentary_lufs > -30.0, "{}", d.reading.momentary_lufs);
        assert!(d.input.iter().zip(&d.output).any(|(i, o)| i > o), "red somewhere");
        assert!(meters.live());
    }
}
