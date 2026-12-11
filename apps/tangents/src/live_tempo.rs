//! A tempo change while the transport runs: what is heard stays on the beat (tests).
//!
//! The player keeps the playhead, the loop, the free clock and the started tracks' origins on
//! the same musical place when a session with another tempo arrives, and the app hands it the
//! loop of the arrangement with every session while playing (`app::hand_session`). These tests
//! drive a player block by block, as its device would, change the tempo mid-bar and near the
//! loop's end, slower and faster, and check where the material lands on the new grid.

#[cfg(test)]
mod tests {
    use crate::studio::Studio;
    use soundcraft_engine::model::TrackId;
    use soundcraft_mix::FreeRun;
    use soundcraft_playback::{Driver, Player};
    use soundcraft_time::Range;
    use std::sync::Arc;

    /// Frames a device callback asks for.
    const CHUNK: usize = 256;
    /// How far an onset may be from its place: the detector's window and a little.
    const TOL: i64 = 130;
    /// The tempo changes: from, to, and at which beat of the bar (mid-bar, and near the end).
    const CHANGES: [(f64, f64, f64); 6] =
        [(120.0, 90.0, 1.6), (120.0, 150.0, 1.6), (120.0, 90.0, 3.9), (120.0, 150.0, 3.9), (120.0, 61.0, 2.3), (120.0, 177.0, 0.4)];

    /// A transport playing a studio, block by block, and everything it played (left channel).
    struct Live {
        player: Player,
        driver: Driver,
        out: Vec<f32>,
        free: Arc<FreeRun>,
    }

    impl Live {
        fn start(s: &Studio, free: FreeRun) -> Live {
            let (player, driver) = Player::driven(s.engine.session_arc());
            let free = Arc::new(free);
            player.set_free_run(Arc::clone(&free));
            player.set_stretches(s.stretch_table());
            let (a, b) = s.loop_range();
            player.play(a, None, Some(Range::new(a, b)));
            Live { player, driver, out: Vec::new(), free }
        }

        fn run(&mut self, frames: usize) {
            let mut left = frames;
            while left > 0 {
                let n = left.min(CHUNK);
                let x = self.driver.render(n);
                self.out.extend(x.chunks(2).map(|f| f[0]));
                left -= n;
            }
        }

        /// The tempo changes as the app changes it: an edit, the bar-locked anchors, the session.
        fn tempo(&mut self, s: &mut Studio, bpm: f64) {
            s.action("tempo", |s, k| s.set_tempo(k, bpm)).unwrap();
            for (t, anchor) in s.locked_loops() {
                self.free.set_locked(t, Some(anchor));
            }
            crate::app::hand_session(&self.player, s);
            self.player.set_stretches(s.stretch_table());
        }
    }

    /// Where sound starts after a quieter stretch: 64-sample windows whose level jumps (one
    /// onset per attack: the next jump counts only 1000 samples on).
    fn onsets(x: &[f32]) -> Vec<i64> {
        let w = 64;
        let lv: Vec<f32> = x.chunks(w).map(|c| c.iter().fold(0.0f32, |m, v| m.max(v.abs()))).collect();
        let mut out: Vec<i64> = Vec::new();
        for i in 1..lv.len() {
            let before = lv[i.saturating_sub(4)..i].iter().fold(0.0f32, |m, v| m.max(*v));
            let at = (i * w) as i64;
            if lv[i] > 0.05 && lv[i] > 4.0 * before && out.last().is_none_or(|l| at - l > 1000) {
                out.push(at);
            }
        }
        out
    }

    fn beat(s: &Studio) -> i64 {
        s.samples_at(s.ticks_per_beat())
    }

    /// The grid of `step` beats after beat `at` of a bar, `new` samples a beat, from `t` on.
    fn grid(t: i64, at: f64, new: f64, step: f64, until: i64) -> Vec<i64> {
        let first = ((at / step).floor() + 1.0) * step;
        (0..).map(|k| t + ((first - at + f64::from(k) * step) * new).round() as i64).take_while(|x| *x < until).collect()
    }

    /// Checks the onsets of `out` after `t` (beat `at` of a bar, the tempo just changed to
    /// `new` samples a beat): one on every beat, nothing missing (no gap), and none off the
    /// grid of `step` beats (no beat early or late, none doubled). A beat file's off-beat ticks
    /// are found only now and then: `step` 0.5 allows them.
    fn check_grid(out: &[f32], t: i64, at: f64, new: f64, step: f64, what: &str) {
        let until = out.len() as i64 - 2000;
        let beats = grid(t, at, new, 1.0, until);
        let allowed = grid(t, at, new, step, until);
        let got: Vec<i64> = onsets(out).into_iter().filter(|x| *x > t + 64 && *x < until).collect();
        let heard: Vec<i64> = got.iter().map(|g| g - t).collect();
        for g in &got {
            assert!(allowed.iter().any(|w| (g - w).abs() <= TOL), "{what}: an onset off the new grid at +{} (heard {heard:?})", g - t);
        }
        for w in &beats {
            assert!(got.iter().any(|g| (g - w).abs() <= TOL), "{what}: nothing on the beat at +{} (heard {heard:?})", w - t);
        }
    }

    /// Plays `s` for a bar and a bit to beat `at` of the bar, changes the tempo to `to`, plays
    /// three more bars, and checks the onsets after the change against a grid of `step` beats.
    fn on_the_grid(s: &mut Studio, free: FreeRun, (to, at): (f64, f64), step: f64, what: &str) {
        let mut live = Live::start(s, free);
        live.run(((4.0 + at) * beat(s) as f64).round() as usize);
        let t = live.out.len() as i64;
        live.tempo(s, to);
        let new = beat(s) as f64;
        live.run(3 * 4 * new as usize);
        check_grid(&live.out, t, at, new, step, what);
    }

    fn studio_at(bpm: f64) -> Studio {
        let mut s = Studio::new().unwrap();
        s.action("tempo", |s, k| s.set_tempo(k, bpm)).unwrap();
        s
    }

    fn mute_drums(s: &mut Studio) {
        s.action("quiet", |s, k| {
            let d = s.drums;
            s.set_mute(k, d, true)
        })
        .unwrap();
    }

    fn import(s: &mut Studio, name: &str, audio: &[f32]) -> (TrackId, crate::tempdir::TempDir) {
        let rate = s.engine.session().sample_rate.hz();
        let dir = crate::tempdir::TempDir::new("tangents-live-tempo");
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join(name);
        crate::audio_tracks::fixtures::write_wav(&path, audio, rate).unwrap();
        let t = s.action("audio", |s, k| s.import_audio(k, path.to_str().unwrap())).unwrap();
        (t, dir)
    }

    fn wait_for_copies(s: &mut Studio) {
        for _ in 0..800 {
            s.sync_stretches();
            if !s.stretching() {
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        panic!("no copy came");
    }

    #[test]
    fn drum_hits_stay_on_the_beat_and_the_loop_wraps_on_the_new_bar() {
        for (from, to, at) in CHANGES {
            let mut s = studio_at(from);
            assert_eq!(s.drum_hits().len(), 4, "a kick on every beat");
            on_the_grid(&mut s, FreeRun::default(), (to, at), 1.0, &format!("kicks {from} -> {to} at beat {at}"));
        }
    }

    #[test]
    fn an_audio_loop_stays_on_the_beat_by_speed_and_keeping_its_pitch() {
        for keep in [false, true] {
            for (from, to, at) in CHANGES {
                let mut s = studio_at(from);
                mute_drums(&mut s);
                let rate = s.engine.session().sample_rate.hz();
                let (t, dir) = import(&mut s, "beat.wav", &crate::audio_tracks::fixtures::beat(2.0, rate, 120.0));
                if keep {
                    s.set_keep_pitch([t]);
                    wait_for_copies(&mut s);
                }
                let mut live = Live::start(&s, FreeRun::default());
                live.run(((4.0 + at) * beat(&s) as f64).round() as usize);
                let t0 = live.out.len() as i64;
                live.tempo(&mut s, to);
                if keep {
                    // The copy for the new tempo (until it is there, the old one plays by speed).
                    wait_for_copies(&mut s);
                    live.player.set_stretches(s.stretch_table());
                }
                let new = beat(&s) as f64;
                live.run(3 * 4 * new as usize);
                // A kick on every beat and a tick on every off-beat of the file: a half-beat grid.
                check_grid(&live.out, t0, at, new, 0.5, &format!("loop (keep pitch {keep}) {from} -> {to} at beat {at}"));
                let _ = std::fs::remove_dir_all(dir);
            }
        }
    }

    #[test]
    fn a_loop_longer_than_the_arrangement_stays_bar_locked() {
        for (from, to, at) in CHANGES {
            let mut s = studio_at(from);
            mute_drums(&mut s);
            let rate = s.engine.session().sample_rate.hz();
            // Four bars of beat (at 120 bpm) over a one-bar arrangement: bar-locked.
            let (_, dir) = import(&mut s, "long.wav", &crate::audio_tracks::fixtures::beat(8.0, rate, 120.0));
            let locked = s.locked_loops();
            assert_eq!(locked.len(), 1);
            let free = FreeRun::default();
            for (t, anchor) in &locked {
                free.set_locked(*t, Some(*anchor));
            }
            on_the_grid(&mut s, free, (to, at), 0.5, &format!("long loop {from} -> {to} at beat {at}"));
            let _ = std::fs::remove_dir_all(dir);
        }
    }

    #[test]
    fn a_keep_playing_one_shot_plays_on_untouched_by_the_tempo() {
        for (from, to, at) in CHANGES {
            let mut s = studio_at(from);
            mute_drums(&mut s);
            let rate = s.engine.session().sample_rate.hz();
            let (t, dir) = import(&mut s, "field.wav", &crate::audio_tracks::fixtures::field(9.5, rate));
            let free = || {
                let f = FreeRun::default();
                f.set(t, Some(true));
                f
            };
            let frames = ((4.0 + at) * beat(&s) as f64).round() as usize;
            let mut steady = Live::start(&s, free());
            steady.run(frames + 3 * rate as usize);
            let mut live = Live::start(&s, free());
            live.run(frames);
            live.tempo(&mut s, to);
            live.run(3 * rate as usize);
            let worst = live.out.iter().zip(&steady.out).fold(0.0f32, |m, (a, b)| m.max((a - b).abs()));
            assert!(worst < 1e-6, "{from} -> {to} at beat {at}: not what it plays without the change (worst {worst})");
            let _ = std::fs::remove_dir_all(dir);
        }
    }

    #[test]
    fn an_evolving_pattern_keeps_its_passes() {
        use crate::pattern::notes::{Kind, Target, generate};
        for (from, to, at) in CHANGES {
            let mut s = studio_at(from);
            // No hand-placed kicks: the pattern's only, four in one pass, two in the next.
            for (row, start) in s.drum_hits() {
                s.action("off", |s, k| s.set_drum_hit(k, row, start, 240, false).map(drop)).unwrap();
            }
            let c = crate::pattern::compile("<bd*4 bd*2>", true).unwrap().unwrap();
            let map = s.drum_map();
            let target = Target { bar: s.ticks_per_bar(), bars: s.bars(), kind: Kind::Drums { map }, velocity: crate::studio::VELOCITY };
            let (gens, passes) = generate(&c, &target);
            assert_eq!(passes, 2);
            let clip = s.drum_clip;
            s.action("pattern", |s, k| s.replace_generated(k, clip, &gens)).unwrap();
            let free = FreeRun::default();
            free.set_passes(s.drums, Some((passes, s.total_ticks())));
            let mut live = Live::start(&s, free);
            // Into the second bar (pass 2: two hits), to beat `at`.
            live.run(((4.0 + at) * beat(&s) as f64).round() as usize);
            let t = live.out.len() as i64;
            live.tempo(&mut s, to);
            let bar = s.samples_at(s.ticks_per_bar());
            let left = ((4.0 - at) / 4.0 * bar as f64).round() as i64;
            live.run((left + 4 * bar) as usize + 1000);
            let got = onsets(&live.out);
            let count = |a: i64, b: i64| got.iter().filter(|x| **x > t + 64 && **x >= a - TOL && **x < b - TOL).count();
            // The rest of pass 2 at the new tempo, then passes 1, 2, 1 and 2 again.
            let counts: Vec<usize> = (0..4).map(|k| count(t + left + k * bar, t + left + (k + 1) * bar)).collect();
            assert_eq!(
                counts,
                vec![4, 2, 4, 2],
                "{from} -> {to} at beat {at}: hits per bar after the change ({:?})",
                got.iter().filter(|x| **x > t).map(|x| x - t).collect::<Vec<_>>()
            );
            assert_eq!(count(t, t + left), usize::from(at < 2.0), "{from} -> {to} at beat {at}: the rest of the bar it changed in");
        }
    }

    #[test]
    fn a_held_synth_note_sounds_on_through_the_change_and_ends_on_its_beat() {
        use crate::model::notes::NoteKey;
        for (from, to, at) in CHANGES.into_iter().filter(|c| (1.0..3.0).contains(&c.2)) {
            let mut s = studio_at(from);
            mute_drums(&mut s);
            // One note from the bar line to beat 3 (changed once its attack is over).
            let tpb = s.ticks_per_beat();
            let n = NoteKey { pitch: 57, start: 0, length: 3 * tpb };
            s.action("note", |s, k| s.add_note(k, &n)).unwrap();
            let mut live = Live::start(&s, FreeRun::default());
            live.run(((4.0 + at) * beat(&s) as f64).round() as usize);
            let t = live.out.len();
            live.tempo(&mut s, to);
            let new = beat(&s) as f64;
            live.run((3.5 * new) as usize);
            let level = |a: usize, b: usize| live.out[a..b].iter().fold(0.0f32, |m, v| m.max(v.abs()));
            let before = level(t - 2400, t);
            let w = 480;
            let ends = t + ((3.0 - at) * new) as usize;
            // Through the change and on to near the note's new end: no dip, no new attack.
            for a in (t..ends - 2400).step_by(w) {
                let l = level(a, a + w);
                assert!(l > 0.5 * before && l < 1.6 * before, "{from} -> {to} at beat {at}: {l} at +{} (before {before})", a - t);
            }
            // Released on beat 3 of the new tempo: fading by the next beat (the synth's release),
            // before the bar line brings it back.
            let late = ends + (0.8 * new) as usize;
            let l = level(late, late + w);
            assert!(l < 0.3 * before, "{from} -> {to} at beat {at}: still sounding after its end ({l}, before {before})");
        }
    }

    #[test]
    fn doubling_plays_on_and_halving_keeps_the_beat() {
        let mut s = studio_at(120.0);
        let mut live = Live::start(&s, FreeRun::default());
        let b = beat(&s) as f64;
        // One bar of kicks; at beat 3.5 it doubles: the kicks go on into the copied bar.
        live.run((3.5 * b) as usize);
        let t = live.out.len() as i64;
        s.action("double", |s, k| s.double(k).map(drop)).unwrap();
        crate::app::hand_session(&live.player, &s);
        live.run((2.0 * b) as usize);
        let got: Vec<i64> = onsets(&live.out).into_iter().filter(|x| *x > t + 64).map(|x| x - t).collect();
        let want: Vec<i64> = [0.5, 1.5].iter().map(|x| (x * b) as i64).collect();
        assert_eq!(got.len(), want.len(), "doubled: heard {got:?}, want {want:?}");
        assert!(got.iter().zip(&want).all(|(g, w)| (g - w).abs() <= TOL), "doubled: heard {got:?}, want {want:?}");
        // Now at beat 1.5 of the second bar: halved, it plays on from beat 1.5 of the first
        // (not from the start).
        let t = live.out.len() as i64;
        s.action("halve", |s, k| s.set_bars(k, 1)).unwrap();
        crate::app::hand_session(&live.player, &s);
        crate::app::keep_the_beat(&live.player, &s);
        live.run((4.0 * b) as usize);
        let got: Vec<i64> = onsets(&live.out).into_iter().filter(|x| *x > t + 64).map(|x| x - t).collect();
        let want: Vec<i64> = [0.5, 1.5, 2.5, 3.5].iter().map(|x| (x * b) as i64).collect();
        assert_eq!(got.len(), want.len(), "halved: heard {got:?}, want {want:?}");
        assert!(got.iter().zip(&want).all(|(g, w)| (g - w).abs() <= TOL), "halved: heard {got:?}, want {want:?}");
        assert!(live.player.position() < s.loop_range().1);
    }

    #[test]
    fn more_bars_while_playing_loop_at_the_new_length() {
        let mut s = studio_at(120.0);
        let mut live = Live::start(&s, FreeRun::default());
        let b = beat(&s) as f64;
        live.run((5.5 * b) as usize);
        let t = live.out.len() as i64;
        s.action("bars", |s, k| s.set_bars(k, 2)).unwrap();
        crate::app::hand_session(&live.player, &s);
        live.run((12.0 * b) as usize);
        let got: Vec<i64> = onsets(&live.out).into_iter().filter(|x| *x > t + 64).map(|x| x - t).collect();
        // Beats 3 and 4 of bar 1, the new (empty) bar 2, then bar 1 again.
        let want: Vec<i64> = [0.5, 1.5, 6.5, 7.5, 8.5, 9.5].iter().map(|x| (x * b) as i64).collect();
        assert_eq!(got.len(), want.len(), "heard {got:?}, want {want:?}");
        for (g, w) in got.iter().zip(&want) {
            assert!((g - w).abs() <= TOL, "heard {got:?}, want {want:?}");
        }
    }
}
