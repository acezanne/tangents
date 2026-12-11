//! The toolbar's export. (The session record that was here is now session recording, see
//! `sessions`.)
//!
//! **Export**: the arrangement rendered offline to a 24-bit WAV, `repeats` times as playback
//! loops it (one-shots that keep playing and bar-locked loops go on across the passes, effects
//! ring over the seams), then a tail until silence (at most [`TAIL_SECS`]). Everything live
//! playing applies goes in: shuffle, stretches, the chord field's chord, tracks whose own sound is
//! off. It renders on a thread of its own, with its progress in the popup and a cancel.

use super::{Message, Tangents};
use crate::state::Popup;
use crate::ui::menu::{self, caption};
use crate::ui::theme;
use iced::widget::{column, row, space, text};
use iced::{Alignment, Element, Length, Task};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

/// The longest tail after an export's last pass, in seconds.
pub const TAIL_SECS: f64 = 10.0;
/// The most repeats an export takes.
pub const MAX_REPEATS: u32 = 64;

#[derive(Clone, Debug)]
pub enum ExportMsg {
    /// The repeats stepper: one more or one less.
    Repeats(i32),
    /// "export": the save dialog.
    Export,
    /// Where to (none: the dialog was cancelled).
    To(Option<PathBuf>),
    Cancel,
}

/// An export rendering on its thread.
pub struct Job {
    name: String,
    /// Progress, in thousandths.
    progress: Arc<AtomicU32>,
    cancel: Arc<AtomicBool>,
    done: Arc<Mutex<Option<Result<(), String>>>>,
}

pub struct ExportState {
    pub repeats: u32,
    pub job: Option<Job>,
}

impl Default for ExportState {
    fn default() -> ExportState {
        ExportState { repeats: 1, job: None }
    }
}

impl ExportState {
    /// Whether something runs that the popup shows moving.
    pub fn busy(&self) -> bool {
        self.job.is_some()
    }
}

/// Runs `job` to its end on this thread, unless `cancel` says stop (the part file goes then).
pub fn run_job(mut job: soundcraft_engine::io::Bounce, progress: &AtomicU32, cancel: &AtomicBool) -> Result<(), String> {
    loop {
        if cancel.load(Ordering::Relaxed) {
            return Err("export cancelled".into());
        }
        match job.step(|| false) {
            Ok(Some(_)) => return Ok(()),
            Ok(None) => progress.store((job.progress() * 1000.0) as u32, Ordering::Relaxed),
            Err(e) => return Err(e.to_string()),
        }
    }
}

/// `m:ss`.
fn clock(secs: f64) -> String {
    let s = secs.max(0.0).round() as u64;
    format!("{}:{:02}", s / 60, s % 60)
}

impl Tangents {
    pub(super) fn export_msg(&mut self, m: ExportMsg) -> Task<Message> {
        match m {
            ExportMsg::Repeats(d) => {
                self.export.repeats = (i64::from(self.export.repeats) + i64::from(d)).clamp(1, i64::from(MAX_REPEATS)) as u32;
            }
            ExportMsg::Export => {
                if self.export.job.is_some() {
                    return Task::none();
                }
                let name = format!("{}.wav", self.projects.meta.name.trim().trim_matches(['/', '\\', ':']));
                let mut dialog = rfd::AsyncFileDialog::new().set_title("export").set_file_name(name).add_filter("wav", &["wav"]);
                if let Some(dir) = self.prefs_dir() {
                    dialog = dialog.set_directory(dir);
                }
                return Task::perform(dialog.save_file(), |f| Message::Export(ExportMsg::To(f.map(|f| f.path().to_path_buf()))));
            }
            ExportMsg::To(None) => {}
            ExportMsg::To(Some(path)) => {
                let r = self.start_export(&path);
                self.report(r);
            }
            ExportMsg::Cancel => {
                if let Some(j) = &self.export.job {
                    j.cancel.store(true, Ordering::Relaxed);
                }
            }
        }
        Task::none()
    }

    /// The folder last exported to, if any.
    pub(super) fn prefs_dir(&self) -> Option<PathBuf> {
        self.projects.store.as_ref().and_then(|s| s.prefs().export_dir).map(PathBuf::from).filter(|d| d.is_dir())
    }

    pub(super) fn remember_dir(&mut self, path: &Path) {
        let Some(dir) = path.parent() else { return };
        if let Some(store) = &self.projects.store {
            let mut prefs = store.prefs();
            prefs.export_dir = Some(dir.to_string_lossy().into_owned());
            let r = store.write_prefs(&prefs);
            self.report(r);
        }
    }

    /// Starts the export to `path` on a thread of its own.
    pub(super) fn start_export(&mut self, path: &Path) -> Result<(), String> {
        if self.export.job.is_some() {
            return Err("an export is already running".into());
        }
        self.remember_dir(path);
        let free = super::audio::free_tracks(&self.studio, &self.projects.meta.tracks);
        let job = self.studio.export_job(path, self.export.repeats, TAIL_SECS, &free)?;
        let (progress, cancel, done) = (Arc::new(AtomicU32::new(0)), Arc::new(AtomicBool::new(false)), Arc::new(Mutex::new(None)));
        let (p, c, d) = (Arc::clone(&progress), Arc::clone(&cancel), Arc::clone(&done));
        std::thread::Builder::new()
            .name("export".into())
            .spawn(move || {
                let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| run_job(job, &p, &c)))
                    .unwrap_or_else(|_| Err("the export failed unexpectedly".into()));
                *d.lock().unwrap_or_else(PoisonError::into_inner) = Some(r);
            })
            .map_err(|e| e.to_string())?;
        let name = path.file_name().map_or_else(|| path.display().to_string(), |n| n.to_string_lossy().into_owned());
        self.export.job = Some(Job { name, progress, cancel, done });
        Ok(())
    }

    /// Upkeep: a finished export says so.
    pub(super) fn export_tick(&mut self) -> Task<Message> {
        if let Some(j) = &self.export.job {
            let done = j.done.lock().unwrap_or_else(PoisonError::into_inner).take();
            if let Some(r) = done {
                let name = j.name.clone();
                self.export.job = None;
                match r {
                    Ok(()) => self.status = Some((format!("exported {name}"), std::time::Instant::now())),
                    Err(e) => self.report(Err(e)),
                }
            }
        }
        Task::none()
    }

    // ---- view -------------------------------------------------------------------------------

    /// The arrangement's length as exported: bars and time (one pass times the repeats).
    fn export_length(&self) -> String {
        let (start, end) = self.studio.loop_range();
        let rate = self.studio.engine.session().sample_rate.as_f64().max(1.0);
        let n = f64::from(self.export.repeats);
        format!("{} bars · {} + tail", self.studio.bars() * i64::from(self.export.repeats), clock((end - start) as f64 / rate * n))
    }

    /// The export popup.
    pub(super) fn export_panel(&self) -> Element<'_, Message> {
        let msg = Message::Export;
        let repeats = row![
            caption("repeats"),
            space().width(Length::Fill),
            crate::ui::controls::stepper(self.export.repeats.to_string(), 28.0, Some(msg(ExportMsg::Repeats(-1))), Some(msg(ExportMsg::Repeats(1))))
        ]
        .spacing(6)
        .align_y(Alignment::Center);
        let length = text(self.export_length()).size(theme::CAPTION).color(theme::text_faint());
        let action: Element<'_, Message> = match &self.export.job {
            Some(j) => row![
                text(format!("rendering {}%", j.progress.load(Ordering::Relaxed) / 10)).size(theme::CAPTION).color(theme::text_dim()),
                space().width(Length::Fill),
                crate::ui::controls::action("cancel", Some(msg(ExportMsg::Cancel))),
            ]
            .align_y(Alignment::Center)
            .into(),
            None => row![space().width(Length::Fill), crate::ui::controls::primary("export…", Some(msg(ExportMsg::Export)))].into(),
        };
        menu::panel(column![caption("export"), repeats, length, action].spacing(10).padding(6).width(240))
    }

    /// Whether the export popup is open.
    pub(super) fn export_open(&self) -> bool {
        self.view.popup == Some(Popup::Export)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::roll::tests_support::app;
    use crate::model::notes::NoteKey;
    use std::time::{Duration, Instant};

    fn wait_export(a: &mut Tangents) {
        let until = Instant::now() + Duration::from_secs(60);
        while a.export.job.is_some() && Instant::now() < until {
            std::thread::sleep(Duration::from_millis(10));
            let _ = a.export_tick();
        }
        assert!(a.export.job.is_none(), "the export finished");
    }

    #[test]
    fn exports_render_the_repeats_and_a_tail_off_the_ui_thread() {
        let mut a = app();
        a.studio.action("note", |s, k| s.add_note(k, &NoteKey { pitch: 60, start: 0, length: 480 })).unwrap();
        let _ = a.update(Message::Tick(Instant::now()));
        let dir = crate::tempdir::TempDir::new("tangents-export");
        std::fs::create_dir_all(&dir).unwrap();
        let (start, end) = a.studio.loop_range();
        let pass = (end - start) as usize;
        let mut lens = Vec::new();
        for repeats in [1, 3] {
            a.export.repeats = 1;
            let _ = a.update(Message::Export(ExportMsg::Repeats(repeats - 1)));
            let path = dir.join(format!("r{repeats}.wav"));
            let _ = a.update(Message::Export(ExportMsg::To(Some(path.clone()))));
            wait_export(&mut a);
            let (w, _) = crate::recording::read_wav(&path).unwrap();
            lens.push(w[0].len());
            assert!(a.status.as_ref().is_some_and(|s| s.0 == format!("exported r{repeats}.wav")));
        }
        let quiet = 24_000;
        assert!(lens[0] >= pass + quiet && lens[0] <= pass + 480_000 + 2048, "{lens:?}");
        assert!(lens[1] >= 3 * pass + quiet && lens[1] <= 3 * pass + 480_000 + 2048, "{lens:?}");
        assert_eq!(lens[1] - lens[0], 2 * pass, "two more passes, the same tail");
        // Clamped.
        let _ = a.update(Message::Export(ExportMsg::Repeats(-100)));
        assert_eq!(a.export.repeats, 1);
        let _ = a.update(Message::Export(ExportMsg::Repeats(100)));
        assert_eq!(a.export.repeats, MAX_REPEATS);
        // Cancelled: no file, said so.
        let path = dir.join("cancel.wav");
        let _ = a.update(Message::Export(ExportMsg::To(Some(path.clone()))));
        let _ = a.update(Message::Export(ExportMsg::Cancel));
        wait_export(&mut a);
        assert!(!path.exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A code pattern twice as long as the arrangement: an export of two repeats plays its
    /// first pass, then its second (degree 7, an octave up: twice the zero crossings), then
    /// the first again.
    #[test]
    fn exports_play_a_long_patterns_passes_in_turn() {
        use crate::app::pattern::PatternMsg;
        use iced::widget::text_editor::{Action, Edit};
        let mut a = app();
        let t = a.studio.synth;
        let bars = a.studio.bars() as usize;
        let text = format!("<{}{}>", "0 ".repeat(bars), "7 ".repeat(bars).trim_end());
        let _ = a.update(Message::Pattern(PatternMsg::Edit(t.0, Action::Edit(Edit::Paste(std::sync::Arc::new(text))))));
        let _ = a.update(Message::Pattern(PatternMsg::Apply(t.0)));
        assert_eq!(a.studio.pattern_passes, vec![(t, 2)]);
        let _ = a.update(Message::Tick(Instant::now()));
        let dir = crate::tempdir::TempDir::new("tangents-evolve");
        std::fs::create_dir_all(&dir).unwrap();
        a.export.repeats = 1;
        let _ = a.update(Message::Export(ExportMsg::Repeats(2)));
        assert_eq!(a.export.repeats, 3);
        let path = dir.join("evolve.wav");
        let _ = a.update(Message::Export(ExportMsg::To(Some(path.clone()))));
        wait_export(&mut a);
        let (w, _) = crate::recording::read_wav(&path).unwrap();
        let (start, end) = a.studio.loop_range();
        let pass = (end - start) as usize;
        // The middle of each pass's first bar.
        let bar = a.studio.samples_at(a.studio.ticks_per_bar()) as usize;
        let crossings = |k: usize| {
            let from = k * pass + bar / 4;
            let x = &w[0][from..from + bar / 2];
            x.windows(2).filter(|p| (p[0] < 0.0) != (p[1] < 0.0)).count() as f64
        };
        let (c0, c1, c2) = (crossings(0), crossings(1), crossings(2));
        assert!(c0 > 10.0, "the first pass sounds: {c0}");
        assert!((c1 / c0 - 2.0).abs() < 0.3, "the second pass an octave up: {c0} {c1}");
        assert!((c2 / c0 - 1.0).abs() < 0.15, "the third is the first again: {c0} {c2}");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
