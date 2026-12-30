//! tg-brick in the app: its premium mode's band pad (see `ui::brick_bands`), and its tests (the
//! chooser's tg- group, the pad's undo steps and automation, the meters' path from the player,
//! and a bounce that sounds as the live transport does).
//!
//! **Premium** (the `premium` switch, see `soundcraft_dsp::plugins::brick::premium`) puts a
//! mastering chain in front of the limiter: tg-basics' equalizer (the same graph and input, on
//! tg-brick's own parameters of the same ids), three band compressors, tape and stereo width.
//! Its panel shows them under the brick pad while the switch is on.

use super::Tangents;
use crate::model::mix::Channel;
use crate::ui::brick_bands::{BandsInput, SplitInput};
use soundcraft_dsp::plugins::brick::BRICK_INFO;
use soundcraft_dsp::plugins::brick::premium::bands::split_range;
use soundcraft_dsp::plugins::brick::premium::{BAND_PADS, SPLIT_IDS};

/// A band's pad at rest: its character in the middle, its compressor off.
pub(super) const BAND_RESET: (f32, f32) = (0.5, 0.0);

impl Tangents {
    /// The band pad's input: a band's puck as any tg- pad's (one undo step a drag, lanes
    /// written while automated), a crossover as a fader's drag, kept in its range and off the
    /// other one.
    pub(super) fn brick_bands(&mut self, ch: Channel, slot: usize, input: BandsInput) {
        match input {
            BandsInput::Band(n, i) => {
                if let Some(ids) = BAND_PADS.get(n) {
                    self.pad_input_on(ch, slot, *ids, BAND_RESET, i);
                }
            }
            BandsInput::Split(k, i) => self.brick_split(ch, slot, k.min(1), i),
        }
    }

    /// A crossover of `ch`'s tg-brick in `slot` as stored (travel over 20 Hz … 20 kHz).
    pub(super) fn brick_split_at(&self, ch: Channel, slot: usize, k: usize) -> f32 {
        let id = SPLIT_IDS[k.min(1)];
        self.studio.fx_param(ch, slot, id).unwrap_or_else(|| BRICK_INFO.param(id).map_or(0.5, |p| p.default))
    }

    fn brick_split(&mut self, ch: Channel, slot: usize, k: usize, input: SplitInput) {
        let id = SPLIT_IDS[k];
        // Where it may be while the other one is where it is.
        let kept = |app: &Tangents, t: f32| {
            let (lo, hi) = split_range(k, app.brick_split_at(ch, slot, 1 - k));
            t.clamp(lo, hi.max(lo))
        };
        match input {
            SplitInput::Begin => {
                self.end_pad();
                self.end_fader();
                let key = self.studio.gesture("crossover");
                self.fader = Some((key, self.brick_split_at(ch, slot, k)));
            }
            SplitInput::To(t) => {
                let Some((key, _)) = &self.fader else { return };
                let key = key.clone();
                let to = kept(self, t);
                let r = self.studio.set_fx_param(&key, ch, slot, id, to);
                self.report(r);
            }
            SplitInput::End => self.end_fader(),
            SplitInput::Reset => {
                self.end_fader();
                let to = kept(self, BRICK_INFO.param(id).map_or(0.5, |p| p.default));
                let r = self.studio.action("crossover", |s, key| s.set_fx_param(key, ch, slot, id, to));
                self.report(r);
            }
        }
    }

    /// The screenshot state `brick-premium`: main's tg-brick with premium on, each section
    /// doing something, and a reading as if a mix played.
    pub(crate) fn look_brick_premium(&mut self, slot: usize) {
        use soundcraft_dsp::plugins::brick::premium::bands::BandsReading;
        use soundcraft_dsp::plugins::brick::{BANDS, PremiumReading};
        let ch = Channel::Main;
        let r = self.studio.action("look", |s, k| {
            for (id, v) in [
                ("premium", 1.0),
                ("amount", 0.45),
                ("character", 0.4),
                ("highpass", 0.08),
                ("b1_gain", 2.0),
                ("b3_gain", -1.5),
                ("b5_gain", 2.5),
                ("split_lo", 0.33),
                ("split_hi", 0.72),
                ("low_character", 0.7),
                ("low_amount", 0.55),
                ("mid_character", 0.35),
                ("mid_amount", 0.4),
                ("high_character", 0.5),
                ("high_amount", 0.3),
                ("tape", 0.35),
                ("width", 0.62),
                ("mono_below", 0.45),
            ] {
                s.set_fx_param(k, ch, slot, id, v)?;
            }
            Ok(())
        });
        self.report(r);
        let Some(t) = self.studio.channel_track(ch) else { return };
        let level = |b: usize| -8.0 - 28.0 * (b as f32 / BANDS as f32 - 0.3).abs();
        let reading = soundcraft_dsp::BrickReading {
            input_db: std::array::from_fn(|b| level(b) + 3.0),
            output_db: std::array::from_fn(level),
            gain_reduction_db: 3.2,
            momentary_lufs: -9.4,
            short_term_lufs: -10.1,
            integrated_lufs: -10.8,
            premium: Some(PremiumReading {
                bands: BandsReading { gr_db: [6.5, 3.0, 1.2], level_db: [-11.0, -16.0, -24.0], makeup_db: [4.0, 2.0, 0.8] },
                correlation: Some(0.62),
            }),
            ..soundcraft_dsp::BrickReading::default()
        };
        let d = self.meters.fx.bricks.entry(t).or_default();
        d.feed(slot, reading);
        d.step(1.0);
        self.meters.frozen = true;
    }
}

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
        assert_eq!(a.view.fx_open, [slot].into(), "it opens");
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
        let d = meters.fx.bricks.get(&t).copied().expect("a display for main");
        assert_eq!(d.slot, slot);
        assert!(d.reading.gain_reduction_db > 3.0, "{}", d.reading.gain_reduction_db);
        assert!(d.reading.momentary_lufs > -30.0, "{}", d.reading.momentary_lufs);
        assert!(d.input.iter().zip(&d.output).any(|(i, o)| i > o), "red somewhere");
        assert!(meters.live());
    }

    /// Main's tg-brick with premium on.
    fn premium(a: &mut crate::app::Tangents) -> usize {
        let slot = add_brick(a);
        let _ = a.update(Message::Mix(MixMsg::BrickSet(Channel::Main, slot, "premium", 1.0)));
        slot
    }

    #[test]
    fn premium_is_one_undo_step_and_each_band_a_pad_of_its_own() {
        use crate::ui::brick_bands::BandsInput;
        let mut a = crate::app::roll::tests_support::app();
        let slot = add_brick(&mut a);
        let v = |a: &crate::app::Tangents, id: &str| a.studio.fx_param(Channel::Main, slot, id).unwrap();
        assert_eq!(v(&a, "premium"), 0.0, "added without it");
        let _ = a.update(Message::Mix(MixMsg::BrickSet(Channel::Main, slot, "premium", 1.0)));
        assert_eq!(v(&a, "premium"), 1.0);
        a.studio.undo().unwrap();
        assert_eq!(v(&a, "premium"), 0.0, "one step");
        a.studio.redo().unwrap();
        // The mid band's puck: put down, dragged, let go; the other bands' stay.
        let band = |i| Message::Mix(MixMsg::BrickBands(Channel::Main, slot, BandsInput::Band(1, i)));
        let _ = a.update(band(XyInput::Begin(Some((0.25, 0.5)))));
        let _ = a.update(band(XyInput::Drag { dx: 0.5, dy: -0.25, fine: false }));
        let _ = a.update(band(XyInput::End));
        assert!((v(&a, "mid_character") - 0.75).abs() < 1e-6 && (v(&a, "mid_amount") - 0.75).abs() < 1e-6);
        assert_eq!((v(&a, "low_amount"), v(&a, "high_amount")), (0.0, 0.0));
        a.studio.undo().unwrap();
        assert_eq!((v(&a, "mid_character"), v(&a, "mid_amount")), (0.5, 0.0), "the drag is one step");
        a.studio.redo().unwrap();
        let _ = a.update(band(XyInput::Reset));
        assert_eq!((v(&a, "mid_character"), v(&a, "mid_amount")), (0.5, 0.0), "double-click: off");
    }

    #[test]
    fn a_crossover_dragged_stays_in_its_range_and_off_the_other_one() {
        use crate::ui::brick_bands::{BandsInput, SplitInput};
        use soundcraft_dsp::plugins::basics::band_hz;
        use soundcraft_dsp::plugins::brick::premium::bands::{MIN_OCTAVES, SPLIT_HI, SPLIT_LO};
        let mut a = crate::app::roll::tests_support::app();
        let slot = premium(&mut a);
        let hz = |a: &crate::app::Tangents, k: usize| band_hz(a.brick_split_at(Channel::Main, slot, k));
        let split = |k, i| Message::Mix(MixMsg::BrickBands(Channel::Main, slot, BandsInput::Split(k, i)));
        let (lo0, hi0) = (hz(&a, 0), hz(&a, 1));
        let octaves = |a: &crate::app::Tangents| (hz(a, 1) / hz(a, 0)).log2();
        // The lower one dragged all the way up: it stops under the upper one, which stays.
        let _ = a.update(split(0, SplitInput::Begin));
        for t in [0.4, 0.7, 1.0] {
            let _ = a.update(split(0, SplitInput::To(t)));
        }
        let _ = a.update(split(0, SplitInput::End));
        assert!(hz(&a, 0) > lo0 && hz(&a, 0) <= SPLIT_LO.1 * 1.001 && octaves(&a) >= MIN_OCTAVES - 1e-3, "{} hz, {} octaves", hz(&a, 0), octaves(&a));
        assert!((hz(&a, 1) - hi0).abs() < 0.5);
        // The upper one all the way down: it stops over the lower one. And up: at its range's end.
        let lo = hz(&a, 0);
        let _ = a.update(split(1, SplitInput::Begin));
        let _ = a.update(split(1, SplitInput::To(0.0)));
        assert!(octaves(&a) >= MIN_OCTAVES - 1e-3 && (hz(&a, 0) - lo).abs() < 0.5, "{}", octaves(&a));
        let _ = a.update(split(1, SplitInput::To(1.0)));
        let _ = a.update(split(1, SplitInput::End));
        assert!((hz(&a, 1) / SPLIT_HI.1 - 1.0).abs() < 1e-3, "{}", hz(&a, 1));
        // Each drag is one step; a double-click puts one back where it started.
        a.studio.undo().unwrap();
        assert!((hz(&a, 1) - hi0).abs() < 0.5, "one step: {}", hz(&a, 1));
        a.studio.undo().unwrap();
        assert!((hz(&a, 0) - lo0).abs() < 0.5, "one step: {}", hz(&a, 0));
        a.studio.redo().unwrap();
        let _ = a.update(split(0, SplitInput::Reset));
        assert!((hz(&a, 0) - lo0).abs() < 0.5, "{}", hz(&a, 0));
    }

    #[test]
    fn the_equalizer_is_tg_basics_graph_on_tg_bricks_own_bands() {
        use crate::app::basics::Path;
        use crate::ui::basics::EqInput;
        let mut a = crate::app::roll::tests_support::app();
        let slot = premium(&mut a);
        let v = |a: &crate::app::Tangents, id: &str| a.studio.fx_param(Channel::Main, slot, id).unwrap();
        let (freq, gain) = (v(&a, "b2_freq"), v(&a, "b2_gain"));
        let eq = |i| Message::Mix(MixMsg::BasicsEq(Channel::Main, slot, Path::Channel, i));
        let _ = a.update(eq(EqInput::Band(1, XyInput::Begin(None))));
        let _ = a.update(eq(EqInput::Band(1, XyInput::Drag { dx: 0.1, dy: -0.2, fine: false })));
        let _ = a.update(eq(EqInput::Band(1, XyInput::End)));
        assert!(v(&a, "b2_freq") > freq && v(&a, "b2_gain") > gain + 3.0, "{} {}", v(&a, "b2_freq"), v(&a, "b2_gain"));
        a.studio.undo().unwrap();
        assert_eq!((v(&a, "b2_freq"), v(&a, "b2_gain")), (freq, gain), "one step");
        let _ = a.update(eq(EqInput::Q(1, 2.0)));
        assert!(v(&a, "b2_q") > 1.0);
    }

    #[test]
    fn a_bounce_through_premium_is_in_time_and_sounds_as_the_live_transport() {
        let chain = [("premium", 1.0), ("amount", 0.6), ("b2_gain", 3.0), ("low_amount", 0.5), ("mid_amount", 0.4), ("tape", 0.4), ("width", 0.6)];
        let mut s = Studio::new().unwrap();
        crate::demo::fill(&mut s).unwrap();
        let (a, b) = s.loop_range();
        let frames = usize::try_from(b - a).unwrap().min(96_000);
        let range = Range::new(a, a + frames as i64);
        let dry = soundcraft_mix::render_range(s.engine.session(), range, 1024);
        let slot = s.action("fx", |s, k| s.add_effect(k, Channel::Main, BRICK)).unwrap();
        // Premium with nothing set passes the mix: the bounce makes up all of its latency (the
        // limiter's and the chain's), so it is the bounce without tg-brick, sample for sample.
        s.action("brick", |s, k| s.set_fx_param(k, Channel::Main, slot, "premium", 1.0)).unwrap();
        let through = soundcraft_mix::render_range(s.engine.session(), range, 1024);
        let apart = dry[0].iter().zip(&through[0]).map(|(x, y)| (x - y).abs()).fold(0.0f32, f32::max);
        assert!(dry[0].iter().any(|v| v.abs() > 0.05) && apart < 1e-6, "in time: {apart}");
        // The chain working: the live output is its whole latency late, and then the same.
        s.action("brick", |s, k| chain.iter().try_for_each(|(id, v)| s.set_fx_param(k, Channel::Main, slot, id, *v))).unwrap();
        let bounced = soundcraft_mix::render_range(s.engine.session(), range, 1024);
        let heard = live(&s, frames);
        let lag = soundcraft_dsp::create(BRICK).map_or(0, |mut p| {
            p.prepare(s.engine.session().sample_rate.as_f64() as f32, 512, 2);
            let plain = p.latency();
            p.set_param("premium", 1.0);
            assert!(p.latency() > plain, "the chain has latency of its own");
            p.latency()
        });
        let diff = |shift: usize| (48_000..frames - 4_096).map(|i| (heard[i] - bounced[0][i - shift]).abs()).fold(0.0f32, f32::max);
        let peak = bounced[0].iter().fold(0.0f32, |m, v| m.max(v.abs()));
        assert!(peak > 0.3, "it sounds ({peak})");
        // Its followers (a band's level, tape's loudness) started a latency apart: nearly, not
        // exactly, the same samples; a sample off either way is far from it.
        let settled = diff(lag);
        assert!(settled < peak * 0.01, "bounce = live once settled: {settled}");
        assert!(diff(lag + 1) > settled * 4.0 && diff(lag - 1) > settled * 4.0, "{settled}");
    }
}
