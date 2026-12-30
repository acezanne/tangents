//! A new project's mix (tests): tg-space and tg-dub on the aux returns, tg-brick on main (see
//! `Studio::new_project`), silent until a send is pushed, and main's tg-brick shown open until
//! the user folds it.

#[cfg(test)]
mod tests {
    use crate::app::mixer::MixMsg;
    use crate::app::projects::Projects;
    use crate::app::{Message, Tangents};
    use crate::model::mix::{Channel, DB_OFF};
    use crate::model::project::{ProjectFile, Store};
    use crate::studio::{NEW_DUB_RATE, NEW_SPACE, NEW_SYNTH_SOUND, Studio};
    use soundcraft_dsp::plugins::{brick::BRICK_INFO, dub::DUB_INFO, space::SPACE_INFO};

    fn plugins(s: &Studio, ch: Channel) -> Vec<String> {
        s.effects(ch).into_iter().map(|f| f.plugin).collect()
    }

    fn muted(s: &Studio, t: Option<soundcraft_engine::model::TrackId>) -> bool {
        t.and_then(|t| s.engine.session().track(t)).is_none_or(|t| t.mixer.mute)
    }

    fn has_no_mix(s: &Studio) -> bool {
        s.main_track().is_none() && s.aux_track(0).is_none() && s.aux_track(1).is_none()
    }

    #[test]
    fn a_new_project_has_space_and_dub_on_the_returns_and_brick_on_main_with_no_sends() {
        let s = Studio::new_project().unwrap();
        assert_eq!(plugins(&s, Channel::Aux(0)), [SPACE_INFO.id]);
        assert_eq!(plugins(&s, Channel::Aux(1)), [DUB_INFO.id]);
        assert_eq!(plugins(&s, Channel::Main), [BRICK_INFO.id]);
        let p = |ch, id| s.fx_param(ch, 0, id).unwrap();
        assert_eq!(p(Channel::Aux(0), "space"), NEW_SPACE as f32, "the generated plate: no files needed");
        assert!(soundcraft_dsp::plugins::space::ir::generated(NEW_SPACE).is_some());
        assert_eq!((p(Channel::Aux(0), "mix"), p(Channel::Aux(1), "mix")), (100.0, 100.0), "fully wet");
        assert_eq!((p(Channel::Aux(1), "sync"), p(Channel::Aux(1), "rate")), (1.0, NEW_DUB_RATE));
        assert_eq!(soundcraft_dsp::plugins::dub::DIVISIONS[soundcraft_dsp::plugins::dub::division(NEW_DUB_RATE)].1, "1/8.");
        assert_eq!((p(Channel::Main, "amount"), p(Channel::Main, "character")), (0.25, 0.5), "stored at the pad spot: centre across, a quarter up");
        assert!(!muted(&s, s.aux_track(0)) && !muted(&s, s.aux_track(1)), "the returns play");
        assert_eq!((s.volume(Channel::Aux(0)), s.volume(Channel::Aux(1)), s.volume(Channel::Main)), (0.0, 0.0, 0.0));
        for ch in [Channel::Inst(0), Channel::Drums] {
            assert_eq!((s.send(ch, 0), s.send(ch, 1)), (DB_OFF, DB_OFF), "{ch:?} sends nothing");
        }
        assert!(!s.engine.can_undo() && !s.engine.can_redo(), "the defaults are the first state, not steps");
        assert_eq!((s.key(), s.swing()), ((9, "minor".to_string()), 0.07), "a minor, 7 % shuffle");
        let bare = Studio::new().unwrap();
        assert_eq!((bare.key(), bare.swing()), ((0, "minor".to_string()), 0.0), "the tests' bare studio as it was");
    }

    #[test]
    fn a_new_project_from_the_menu_keeps_its_shuffle_in_the_tangents_file() {
        let dir = crate::tempdir::TempDir::new("tangents-new-mix");
        let store = Store::new(dir.to_path_buf());
        let mut a = app(Studio::new().unwrap());
        crate::app::scoped::Scoped::set_main(&mut a.projects, Projects::new(Some(store.clone()), ProjectFile::new("old".into(), 1), a.studio.engine.revision));
        let _ = a.update(Message::NewProject);
        assert_eq!(a.studio.key().0, 9);
        assert_eq!((a.projects.meta.swing, a.studio.swing()), (f64::from(0.07f32), 0.07));
        assert!(!a.studio.engine.can_undo(), "its history starts clean");
        a.projects.save(&mut a.studio).unwrap();
        let id = a.projects.meta.id.clone();
        let (again, meta) = Projects::load(&store, &id).unwrap();
        assert_eq!((again.key().0, meta.swing, again.swing()), (9, f64::from(0.07f32), 0.07), "saved and read again");
    }

    fn bounce(s: &mut Studio) -> Vec<Vec<f32>> {
        let path = crate::tempdir::TempFile::new("tangents-new-mix", "b.wav");
        s.bounce(&path).unwrap();
        crate::recording::read_wav(&path).unwrap().0
    }

    /// The largest difference between two bounces.
    fn diff(a: &[Vec<f32>], b: &[Vec<f32>]) -> f32 {
        assert_eq!(a.iter().map(Vec::len).collect::<Vec<_>>(), b.iter().map(Vec::len).collect::<Vec<_>>());
        a.iter().zip(b).flat_map(|(a, b)| a.iter().zip(b).map(|(x, y)| (x - y).abs())).fold(0.0, f32::max)
    }

    #[test]
    fn a_new_project_sounds_as_one_with_no_effects() {
        let (mut plain, mut mixed) = (Studio::new().unwrap(), Studio::new_project().unwrap());
        // The effects alone: the plain one has the owner's sound too, and brick is let go to 0
        // (its pad spot, a quarter up, drives the mix a little on purpose).
        plain
            .action("sound", |s, k| NEW_SYNTH_SOUND.iter().try_for_each(|(id, v)| s.set_param(k, id, *v)))
            .unwrap();
        mixed.action("open", |s, k| s.set_fx_param(k, Channel::Main, 0, "amount", 0.0)).unwrap();
        // Its default pattern (a bar of kicks) and a chord on the synth, in both.
        for s in [&mut plain, &mut mixed] {
            let clip = s.synth_clip.0;
            s.action("notes", |s, k| {
                for pitch in [57, 60, 64] {
                    s.merged(
                        k,
                        "midi.note_add",
                        &serde_json::json!({"clip": clip, "pitch": pitch, "start_ticks": 0, "length_ticks": 1920, "velocity": 100}),
                    )?;
                }
                Ok(())
            })
            .unwrap();
        }
        let (a, b) = (bounce(&mut plain), bounce(&mut mixed));
        let peak = a.iter().flatten().fold(0.0f32, |m, x| m.max(x.abs()));
        assert!(peak > 0.05, "it plays: {peak}");
        // tg-brick at its default passes the mix through (the engine makes up its lookahead),
        // and with no sends the returns are silent.
        let d = diff(&a, &b);
        assert!(d < 1e-5, "the same within {d} (peak {peak})");
        // Not by chance: brick pushed, or a send up, is heard.
        mixed.action("brick", |s, k| s.set_fx_param(k, Channel::Main, 0, "amount", 0.6)).unwrap();
        assert!(diff(&a, &bounce(&mut mixed)) > 1e-2, "brick");
        mixed.undo().unwrap();
        mixed.action("send", |s, k| s.set_send(k, Channel::Drums, 1, -6.0)).unwrap();
        assert!(diff(&a, &bounce(&mut mixed)) > 1e-2, "an echo");
    }

    fn app(studio: Studio) -> Tangents {
        let rev = studio.engine.revision;
        let mut a = Tangents::with(studio, Projects::new(None, ProjectFile::new("n".into(), 1), rev));
        a.dialogs = false;
        a
    }

    #[test]
    fn mains_brick_shows_open_until_the_user_folds_it_and_that_is_kept() {
        let dir = crate::tempdir::TempDir::new("tangents-new-mix");
        let store = Store::new(dir.to_path_buf());
        let mut a = app(Studio::new_project().unwrap());
        crate::app::scoped::Scoped::set_main(&mut a.projects, Projects::new(Some(store.clone()), ProjectFile::new("n".into(), 1), a.studio.engine.revision));
        let _ = a.update(Message::Mix(MixMsg::Tab(Channel::Main)));
        assert_eq!((a.default_open(Channel::Main, 0), a.view.fx_open.is_empty()), (Some(true), true), "open, though not chosen");
        // Another effect opened beside it (an insert, before it) leaves it open.
        let _ = a.update(Message::Mix(MixMsg::AddFx(DUB_INFO.id.into())));
        assert_eq!((a.default_open(Channel::Main, 1), &a.view.fx_open), (Some(true), &[0].into()));
        let _ = a.update(Message::Mix(MixMsg::Expand(1)));
        let main = crate::app::mixer::fold_key(a.studio.main_track().unwrap(), 1);
        assert_eq!((a.default_open(Channel::Main, 1), a.projects.meta.folded.contains(&main)), (Some(false), true), "folded by the user");
        // Leaving main and coming back, it stays folded; undo does not open it.
        let _ = a.update(Message::Mix(MixMsg::Tab(Channel::Drums)));
        let _ = a.update(Message::Mix(MixMsg::Tab(Channel::Main)));
        let _ = a.update(Message::Undo);
        let main = crate::app::mixer::fold_key(a.studio.main_track().unwrap(), 0);
        assert_eq!(a.default_open(Channel::Main, 0), Some(false));
        // Kept with the project: saved and read again.
        a.projects.save(&mut a.studio).unwrap();
        assert!(Projects::load(&store, "n").unwrap().1.folded.contains(&main));
        let _ = a.update(Message::Mix(MixMsg::Expand(0)));
        assert_eq!((a.default_open(Channel::Main, 0), a.projects.meta.folded.is_empty()), (Some(true), true), "opened again");
        let text = serde_json::to_string(&a.projects.meta).unwrap();
        assert!(!text.contains("brick_folded") && !text.contains("folded"), "a file without it: open");
        // A file from before the set: its switch still folds main's tg-brick.
        a.projects.meta.brick_folded = true;
        assert_eq!(a.default_open(Channel::Main, 0), Some(false));
        // Only main's tg-brick: one on an instrument opens as any effect does.
        let _ = a.update(Message::Mix(MixMsg::Tab(Channel::Inst(0))));
        let _ = a.update(Message::Mix(MixMsg::AddFx(BRICK_INFO.id.into())));
        let slot = a.studio.effects(Channel::Inst(0)).iter().find(|f| f.plugin == BRICK_INFO.id).unwrap().slot;
        assert_eq!(a.default_open(Channel::Inst(0), slot), None);
    }

    #[test]
    fn new_projects_get_the_mix_and_opened_projects_and_versions_stay_as_saved() {
        let dir = crate::tempdir::TempDir::new("tangents-new-mix");
        let store = Store::new(dir.to_path_buf());
        // The first run: no project yet.
        let (first, p, _) = Projects::boot(Some(store.clone()));
        assert_eq!(plugins(&first, Channel::Main), [BRICK_INFO.id]);
        assert!(!first.engine.can_undo() && !p.placeholder);
        // An older project, saved without these effects.
        let mut a = app(Studio::new().unwrap());
        crate::app::scoped::Scoped::set_main(&mut a.projects, Projects::new(Some(store.clone()), ProjectFile::new("old".into(), 1), a.studio.engine.revision));
        a.projects.save(&mut a.studio).unwrap();
        // A new project (as the welcome screen's and the toolbar's do).
        let _ = a.update(Message::NewProject);
        assert_ne!(a.projects.meta.id, "old");
        assert_eq!(plugins(&a.studio, Channel::Aux(0)), [SPACE_INFO.id]);
        assert_eq!(plugins(&a.studio, Channel::Aux(1)), [DUB_INFO.id]);
        assert_eq!(plugins(&a.studio, Channel::Main), [BRICK_INFO.id]);
        assert!(!a.studio.engine.can_undo(), "its history starts clean");
        // The old one opens as it was saved.
        a.open_project("old");
        assert_eq!(a.projects.meta.id, "old");
        assert!(has_no_mix(&a.studio), "opened: untouched");
        // And so does a version of it.
        let v = store.new_version("old", "old-v2", "old v2").unwrap();
        let (again, _) = Projects::load(&store, &v.id).unwrap();
        assert!(has_no_mix(&again), "a version: untouched");
    }

    #[test]
    fn a_midi_file_dropped_on_a_new_project_keeps_the_mix() {
        let mut a = app(Studio::new_project().unwrap());
        assert!(a.untouched(), "the mix is not a touch: the file is taken whole");
        let dir = crate::tempdir::TempDir::new("tangents-new-mix");
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("Sleng.MID");
        std::fs::write(&path, crate::midi_file::tests::riddim()).unwrap();
        let _ = a.update(Message::Audio(crate::app::audio::AudioMsg::Dropped(path)));
        assert!(a.midi_drop.dialog.is_none() && a.studio.bpm() == 90.0, "{:?}", a.status);
        assert_eq!(plugins(&a.studio, Channel::Aux(0)), [SPACE_INFO.id]);
        assert_eq!(plugins(&a.studio, Channel::Aux(1)), [DUB_INFO.id]);
        assert_eq!(plugins(&a.studio, Channel::Main), [BRICK_INFO.id]);
    }
}
