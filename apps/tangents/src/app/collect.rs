//! The project's audio files (see `crate::audio_files`): the settings' switch for copying dropped
//! audio into the project (forced on a portable data folder), "collect files into project" for
//! files the tracks still play from outside it, and "locate file…" for a track whose file is
//! missing. Collecting and locating are each one undo step; the files they copy stay on disk.

use super::audio::Arrival;
use super::settings_panel as sp;
use super::{Message, Tangents};
use crate::app::audio::AudioMsg;
use iced::Element;
use soundcraft_engine::model::TrackId;
use std::path::{Path, PathBuf};

/// The settings' note under the switch.
const COPY_NOTE: &str =
    "dropped files are copied into the project's audio files folder (once per file), so moving or deleting the original never breaks the project.";
const PORTABLE_NOTE: &str = "always on in portable mode: the project travels with the portable folder.";
const COLLECT_NOTE: &str = "copies every file this project's tracks play from outside its folder into it.";

impl Tangents {
    /// The settings' switch: copying on or off (kept in the prefs); forced on, it says why.
    pub(super) fn copy_switch(&mut self) {
        if self.copy_forced() {
            self.status = Some((PORTABLE_NOTE.into(), std::time::Instant::now()));
            return;
        }
        let Some(store) = &self.projects.store else { return };
        let mut prefs = store.prefs();
        prefs.copy_audio_off = !prefs.copy_audio_off;
        let r = store.write_prefs(&prefs);
        self.report(r);
    }

    /// Track `t` plays the located file (`original`, ready as `a`), laid out as it was: one
    /// undo step.
    pub(super) fn relink(&mut self, t: TrackId, original: &Path, a: &Arrival) {
        let Some(layout) = self.audio_of(t).map(|x| x.layout).filter(|_| !self.studio.is_group(t)) else {
            a.discard();
            return self.report(Err("locate a multitrack take's files from its channels' own tracks".into()));
        };
        let Some(s) = a.path.to_str() else { return };
        if let Some(d) = a.parcel_take() {
            self.studio.engine.offer_import(d);
        }
        let key = self.studio.gesture("locate");
        let origin = original.display().to_string();
        let r = self.studio.place_take(&key, t, s, layout).and_then(|()| {
            let mark = self.new_mark();
            self.set_audio_settings(&key, mark, t, |s| s.origin = Some(origin))
        });
        self.studio.end_gesture();
        self.studio.engine.drop_offered_imports();
        if r.is_err() {
            a.discard();
        }
        self.report(r);
        self.sync();
    }

    /// The files the tracks play from outside project folder `dir`: (track, file) for each
    /// that is there to copy.
    pub(super) fn outside_files(&self, dir: &Path) -> Vec<(TrackId, PathBuf)> {
        let s = self.studio.engine.session();
        self.studio
            .sounding_audio()
            .into_iter()
            .filter_map(|a| {
                let p = PathBuf::from(&s.source(a.source?)?.path);
                (p.is_absolute() && !p.starts_with(dir) && p.is_file()).then_some((a.track, p))
            })
            .collect()
    }

    /// "collect files into project": every file played from outside the project copied in and
    /// played from there, laid out as it was; one undo step.
    pub(super) fn collect_files(&mut self) {
        let Some(dir) = self.project_dir() else { return self.report(Err("no project folder to collect into".into())) };
        let outside = self.outside_files(&dir);
        if outside.is_empty() {
            self.status = Some(("every file is in the project already".into(), std::time::Instant::now()));
            return;
        }
        let key = self.studio.gesture("collect");
        let mut done = 0;
        let mut r = Ok(());
        for (t, p) in &outside {
            let Some(layout) = self.audio_of(*t).map(|a| a.layout).or_else(|| self.studio.audio_track(*t).map(|a| a.layout)) else { continue };
            r = crate::audio_files::copy_in(p, &dir).and_then(|c| {
                let to = c.path.to_str().ok_or("the copy's name is not text")?.to_string();
                self.studio.place_take(&key, *t, &to, layout)?;
                let mark = self.new_mark();
                let origin = p.display().to_string();
                self.set_audio_settings(&key, mark, *t, |s| {
                    s.origin.get_or_insert(origin);
                })
            });
            if r.is_err() {
                break;
            }
            done += 1;
        }
        self.studio.end_gesture();
        match r {
            Ok(()) => {
                self.status = Some((format!("collected {done} file{} into the project", if done == 1 { "" } else { "s" }), std::time::Instant::now()))
            }
            Err(e) => self.report(Err(format!("collect: {e}"))),
        }
        self.sync();
    }

    /// The settings' "audio files" group: the copy switch (or why it is forced) and "collect".
    pub(super) fn audio_files_group(&self) -> Element<'_, Message> {
        let forced = self.copy_forced();
        let on = forced || self.projects.store.as_ref().is_some_and(|s| !s.prefs().copy_audio_off);
        let mut rows = vec![
            sp::toggle_line("copy dropped audio into the project", on, Message::Audio(AudioMsg::CopySwitch)),
            sp::note(if forced { PORTABLE_NOTE } else { COPY_NOTE }),
        ];
        let press = self.project_dir().is_some().then_some(Message::Audio(AudioMsg::Collect));
        rows.push(sp::setting("collect", crate::ui::controls::action_sm("collect files into project", press, sp::SMALL)));
        rows.push(sp::note(COLLECT_NOTE));
        sp::group("audio files", rows)
    }
}
