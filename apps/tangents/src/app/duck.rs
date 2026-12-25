//! tg-duck in the app (tests): its pads' and switches' undo steps, the "ducked by" chooser (a
//! channel never chooses itself), its source carried over when tracks are brought, the trace's
//! path from the player to the display, and a bounce that ducks as the live transport does.

use crate::model::mix::Channel;
use crate::studio::Studio;
use crate::ui::duck::Trace;

/// The trace a tg-duck (insert `slot` of `ch`, as set) leaves after four seconds of a kick on
/// every beat at the project's tempo: run through the effect itself, a frame at a time (for the
/// look-only screenshots, where nothing plays).
pub(super) fn look_trace(studio: &Studio, ch: Channel, slot: usize) -> Trace {
    let mut trace = Trace::default();
    let Some(mut fx) = soundcraft_dsp::create(soundcraft_dsp::plugins::duck::DUCK_INFO.id) else { return trace };
    for p in soundcraft_dsp::plugins::duck::DUCK_INFO.params {
        if let Some(v) = studio.fx_param(ch, slot, p.id) {
            fx.set_param(p.id, v);
        }
    }
    let sr = 48_000.0;
    fx.prepare(sr, 1600, 2);
    let beat = (sr as f64 * 60.0 / studio.bpm().max(1.0)) as usize;
    let note = studio.fx_param(ch, slot, "note").filter(|n| *n >= 0.0).map_or(36, |n| n as u8);
    let mut io = vec![vec![0.5f32; 1600]; 2];
    for k in 0..crate::ui::duck::TRACE {
        let (from, to) = (k * 1600, (k + 1) * 1600);
        let next = from.div_ceil(beat) * beat;
        if next < to {
            fx.note_on(next - from, note, 120);
        }
        io.iter_mut().for_each(|c| c.fill(0.5));
        fx.process(&mut io, 1600);
        if let Some(r) = fx.duck_reading() {
            trace.feed(slot, r);
        }
        trace.step(1.0 / 30.0);
    }
    trace
}

#[cfg(test)]
mod tests {
    use crate::app::Message;
    use crate::app::mixer::MixMsg;
    use crate::model::mix::Channel;
    use crate::state::Popup;
    use crate::studio::Studio;
    use crate::ui::duck::Which;
    use crate::ui::xy::XyInput;
    use soundcraft_dsp::plugins::duck::DUCK_INFO;
    use soundcraft_playback::Player;
    use soundcraft_time::Range;

    const DUCK: &str = DUCK_INFO.id;
    const BASS: Channel = Channel::Inst(0);

    fn add_duck(a: &mut crate::app::Tangents) -> usize {
        let _ = a.update(Message::Mix(MixMsg::Tab(BASS)));
        let _ = a.update(Message::Mix(MixMsg::AddFx(DUCK.into())));
        a.studio.effects(BASS).iter().find(|f| f.plugin == DUCK).unwrap().slot
    }

    #[test]
    fn a_new_one_listens_to_the_kick_and_each_pad_moves_two_parameters_in_one_step() {
        let mut a = crate::app::roll::tests_support::app();
        let slot = add_duck(&mut a);
        let v = |a: &crate::app::Tangents, id: &str| a.studio.fx_param(BASS, slot, id).unwrap();
        assert_eq!(v(&a, "source"), a.studio.base_drums.0 as f32, "the main drum track");
        assert_eq!(v(&a, "note"), f32::from(a.studio.drum_map().note(0)), "its kick");
        for which in [Which::Duck, Which::Shape] {
            let [x, y] = which.ids();
            let _ = a.update(Message::Mix(MixMsg::Duck(BASS, slot, which, XyInput::Begin(Some((0.8, 0.9))))));
            let _ = a.update(Message::Mix(MixMsg::Duck(BASS, slot, which, XyInput::Drag { dx: -0.1, dy: 0.0, fine: false })));
            let _ = a.update(Message::Mix(MixMsg::Duck(BASS, slot, which, XyInput::End)));
            assert!((v(&a, x) - 0.7).abs() < 1e-6 && (v(&a, y) - 0.9).abs() < 1e-6);
            a.studio.undo().unwrap();
            assert_eq!((v(&a, x), v(&a, y)), which.reset(), "one step");
        }
    }

    #[test]
    fn sync_and_the_source_are_undo_steps_and_the_chooser_closes() {
        let mut a = crate::app::roll::tests_support::app();
        let slot = add_duck(&mut a);
        let _ = a.update(Message::Toggle(Popup::DuckSource(BASS, slot)));
        let drums = a.studio.base_drums;
        let snare = a.studio.drum_map().note(1);
        let _ = a.update(Message::Mix(MixMsg::DuckSource(BASS, slot, Some((drums, Some(snare))))));
        assert_eq!(a.view.popup, None);
        assert_eq!(a.studio.duck_source_text(a.studio.fx_param(BASS, slot, "source").unwrap(), f32::from(snare)), "drums · sd");
        let _ = a.update(Message::Mix(MixMsg::DuckSet(BASS, slot, "sync", 1.0)));
        a.studio.undo().unwrap();
        assert_eq!(a.studio.fx_param(BASS, slot, "sync"), Some(0.0));
        assert_eq!(a.studio.fx_param(BASS, slot, "note"), Some(f32::from(snare)));
        // Itself: refused, nothing changes.
        let own = a.studio.channel_track(BASS).unwrap();
        let _ = a.update(Message::Mix(MixMsg::DuckSource(BASS, slot, Some((own, None)))));
        assert_eq!(a.studio.fx_param(BASS, slot, "source"), Some(drums.0 as f32));
        // None.
        let _ = a.update(Message::Mix(MixMsg::DuckSource(BASS, slot, None)));
        assert_eq!(a.studio.fx_param(BASS, slot, "source"), Some(0.0));
    }

    #[test]
    fn every_parameter_but_the_source_is_a_lane_and_a_matrix_target() {
        let ids: Vec<&str> = crate::app::matrix::plugin_params(DUCK).iter().map(|p| p.id).collect();
        assert_eq!(ids.len(), DUCK_INFO.params.len() - 2);
        assert!(!ids.contains(&"source") && !ids.contains(&"note") && ids.contains(&"depth"));
    }

    #[test]
    fn brought_tracks_keep_their_source_and_a_replaced_source_moves_to_its_replacement() {
        let mut s = Studio::new().unwrap();
        crate::demo::fill(&mut s).unwrap();
        let bass = s.channel_track(BASS).unwrap();
        let drums = s.base_drums;
        let slot = s.action("fx", |s, k| s.add_effect(k, BASS, DUCK)).unwrap();
        let main = s.action("fx", |s, k| s.add_effect(k, Channel::Main, DUCK)).unwrap();
        // As brought: the bass (777 there) listened to 888 there, now the drums here.
        s.action("t", |s, k| s.set_fx_param(k, BASS, slot, "source", 888.0)).unwrap();
        // Mine (main) listened to a track the drums replaced.
        s.action("t", |s, k| s.set_fx_param(k, Channel::Main, main, "source", 4242.0)).unwrap();
        s.action("bring", |s, k| s.fix_duck_sources(k, &[(777, bass), (888, drums)], &[(soundcraft_engine::model::TrackId(4242), drums)])).unwrap();
        assert_eq!(s.fx_param(BASS, slot, "source"), Some(drums.0 as f32));
        assert_eq!(s.fx_param(Channel::Main, main, "source"), Some(drums.0 as f32));
        // A source that did not come: none.
        s.action("t", |s, k| s.set_fx_param(k, BASS, slot, "source", 999.0)).unwrap();
        s.action("bring", |s, k| s.fix_duck_sources(k, &[(777, bass)], &[])).unwrap();
        assert_eq!(s.fx_param(BASS, slot, "source"), Some(0.0));
    }

    fn demo_with_duck() -> (Studio, usize) {
        let mut s = Studio::new().unwrap();
        crate::demo::fill(&mut s).unwrap();
        let slot = s
            .action("fx", |s, k| {
                let slot = s.add_effect(k, BASS, DUCK)?;
                s.store_defaults(k, BASS, slot)?;
                s.set_fx_param(k, BASS, slot, "onset", 0.1)?;
                s.set_fx_param(k, BASS, slot, "curve", 0.8)?;
                Ok(slot)
            })
            .unwrap();
        (s, slot)
    }

    #[test]
    fn the_player_carries_the_trace_to_the_display() {
        let (s, slot) = demo_with_duck();
        let (player, mut driver) = Player::driven(s.engine.session_arc());
        let (a, b) = s.loop_range();
        player.play(a, None, Some(Range::new(a, b)));
        let mut meters = crate::app::mixer::Meters::default();
        let t = s.channel_track(BASS).unwrap();
        let mut now = std::time::Instant::now();
        for _ in 0..100 {
            let _ = driver.render(512);
            now += std::time::Duration::from_millis(11);
            meters.tick(&player, now);
        }
        let d = meters.fx.ducks.get(&t).copied().expect("a display for the synth");
        assert_eq!(d.slot, slot);
        assert!(d.cols.iter().any(|(db, _)| *db > 3.0), "it ducked");
        assert!(d.cols.iter().any(|(_, hit)| *hit), "the hits are marked");
        assert!(meters.live());
    }

    #[test]
    fn a_bounce_ducks_as_the_live_transport_does() {
        let (s, _) = demo_with_duck();
        let (a, b) = s.loop_range();
        let frames = usize::try_from(b - a).unwrap().min(96_000);
        let bounced = soundcraft_mix::render_range(s.engine.session(), Range::new(a, a + frames as i64), 1024);
        let (player, mut driver) = Player::driven(s.engine.session_arc());
        player.play(a, None, Some(Range::new(a, b)));
        let mut heard = Vec::new();
        while heard.len() < frames {
            heard.extend(driver.render(256).chunks(2).map(|f| f[0]));
        }
        let diff = (0..frames).map(|i| (heard[i] - bounced[0][i]).abs()).fold(0.0f32, f32::max);
        let peak = bounced[0].iter().fold(0.0f32, |m, v| m.max(v.abs()));
        assert!(peak > 0.05, "it sounds ({peak})");
        assert!(diff < 1e-4, "bounce = live: {diff}");
    }

    #[test]
    fn added_from_the_panel_it_ducks_the_moment_it_is_there() {
        // The defaults alone: the main kick, 12 dB.
        let mut a = crate::app::roll::tests_support::app();
        let slot = add_duck(&mut a);
        assert_eq!(
            a.studio.duck_source_text(a.studio.fx_param(BASS, slot, "source").unwrap(), a.studio.fx_param(BASS, slot, "note").unwrap()),
            "drums · bd"
        );
        let s = &a.studio;
        let (player, mut driver) = Player::driven(s.engine.session_arc());
        let (from, to) = s.loop_range();
        player.play(from, None, Some(Range::new(from, to)));
        let mut meters = crate::app::mixer::Meters::default();
        let t = s.channel_track(BASS).unwrap();
        let mut now = std::time::Instant::now();
        for _ in 0..100 {
            let _ = driver.render(512);
            now += std::time::Duration::from_millis(11);
            meters.tick(&player, now);
        }
        let d = meters.fx.ducks.get(&t).copied().expect("a display for the synth");
        let deepest = d.cols.iter().map(|c| c.0).fold(0.0f32, f32::max);
        assert!(deepest > 11.0, "audibly, at once: {deepest} db");
    }

    #[test]
    fn a_third_on_a_channel_says_it_does_not_duck_and_a_muted_source_says_it_still_does() {
        let mut s = Studio::new().unwrap();
        crate::demo::fill(&mut s).unwrap();
        let slots: Vec<usize> = (0..3).map(|_| s.action("fx", |s, k| s.add_effect(k, BASS, DUCK)).unwrap()).collect();
        assert_eq!(slots.iter().map(|k| s.duck_fed(BASS, *k)).collect::<Vec<_>>(), [true, true, false]);
        // Bypass the first: the third takes its place.
        s.action("fx", |s, k| s.set_bypass(k, BASS, slots[0], true)).unwrap();
        assert!(s.duck_fed(BASS, slots[2]));
        let slot = slots[1];
        s.action("fx", |s, k| s.set_duck_defaults(k, BASS, slot)).unwrap();
        assert!(!s.duck_source_muted(BASS, slot));
        let drums = s.base_drums;
        s.action("m", |s, k| s.set_mute(k, drums, true)).unwrap();
        assert!(s.duck_source_muted(BASS, slot));
    }

    #[test]
    fn a_kit_change_keeps_the_duck_on_its_row() {
        let mut s = Studio::new().unwrap();
        crate::demo::fill(&mut s).unwrap();
        let slot = s.action("fx", |s, k| s.add_effect(k, BASS, DUCK)).unwrap();
        let lt = s.drum_map().note(4);
        let drums = s.base_drums;
        s.action("fx", |s, k| s.set_duck_source(k, BASS, slot, Some((drums, Some(lt))))).unwrap();
        let text = |s: &Studio| s.duck_source_text(s.fx_param(BASS, slot, "source").unwrap(), s.fx_param(BASS, slot, "note").unwrap());
        assert_eq!(text(&s), "drums · lt");
        let other = if s.instrument(drums).as_deref() == Some(crate::model::drums::DRUM_SYNTH) {
            crate::model::drums::DRUM_SAMPLER
        } else {
            crate::model::drums::DRUM_SYNTH
        };
        s.action("kit", |s, k| s.set_drum_instrument(k, other)).unwrap();
        assert_ne!(s.drum_map().note(4), lt, "the toms moved");
        assert_eq!(s.fx_param(BASS, slot, "note"), Some(f32::from(s.drum_map().note(4))));
        assert_eq!(text(&s), "drums · lt");
        s.undo().unwrap();
        assert_eq!(s.fx_param(BASS, slot, "note"), Some(f32::from(lt)), "one step with the switch");
    }
}
