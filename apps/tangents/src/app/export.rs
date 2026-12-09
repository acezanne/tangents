//! The toolbar's export and session record.
//!
//! **Export**: the arrangement rendered offline to a 24-bit WAV, `repeats` times as playback
//! loops it (one-shots that keep playing and bar-locked loops go on across the passes, effects
//! ring over the seams), then a tail until silence (at most [`TAIL_SECS`]). Everything live
//! playing applies goes in: shuffle, stretches, the chord field's chord, tracks whose own sound is
//! off. It renders on a thread of its own, with its progress in the popup and a cancel.
//!
//! **Session record**: while on, what the main output plays (after the main fader, without the
//! click) is captured to a WAV in the project's "Sessions" folder, through stops and starts, until
//! it is turned off (see `soundcraft_playback::session_rec`). Then a save dialog moves it where
//! asked; cancelled, it stays in "Sessions". Silence at its start and end is trimmed unless the
//! option says not to. Not an undo step; nothing in the session.

use super::{Message, Tangents};
use crate::state::Popup;
use crate::ui::menu::{self, caption};
use crate::ui::theme;
use iced::widget::{column, container, row, space, text};
use iced::{Alignment, Element, Length, Task};
use soundcraft_playback::session_rec::{Captured, SessionCapture, SessionTap, copy_frames};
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
    /// The session record on or off.
    Session,
    /// Trim silence at a session's start and end.
    Trim,
    /// Where a finished session goes (none: it stays in "Sessions").
    SessionTo(Option<PathBuf>),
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
    /// The tap the player hands the main output to.
    pub tap: Arc<SessionTap>,
    pub capture: Option<SessionCapture>,
    /// A finished session waiting for its save dialog.
    pub(super) kept: Option<Captured>,
}

impl ExportState {
    pub fn new(rate: u32) -> ExportState {
        ExportState { repeats: 1, job: None, tap: Arc::new(SessionTap::new(rate)), capture: None, kept: None }
    }

    /// Whether something runs that the popup or toolbar shows moving.
    pub fn busy(&self) -> bool {
        self.job.is_some() || self.capture.is_some()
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

/// A file name for a session recorded now (UTC: the app reads no time zone).
fn session_name() -> String {
    let at =
        chrono::DateTime::from_timestamp(crate::model::project::now(), 0).map_or_else(String::new, |d| d.format("%Y-%m-%d %H.%M.%S").to_string());
    format!("session {at}.wav")
}

/// `dir/name`, or `dir/name 2`, `… 3` while one is there already.
fn unique(dir: &Path, name: &str) -> PathBuf {
    let stem = name.trim_end_matches(".wav");
    (1..1000)
        .map(|i| dir.join(if i == 1 { name.to_string() } else { format!("{stem} {i}.wav") }))
        .find(|p| !p.exists())
        .unwrap_or_else(|| dir.join(name))
}

/// `src` moved to `dst` (copied and removed when a rename cannot cross volumes).
fn move_file(src: &Path, dst: &Path) -> Result<(), String> {
    if std::fs::rename(src, dst).is_ok() {
        return Ok(());
    }
    std::fs::copy(src, dst).map_err(|e| format!("{}: {e}", dst.display()))?;
    std::fs::remove_file(src).map_err(|e| format!("{}: {e}", src.display()))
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
            ExportMsg::Trim => {
                if let Some(store) = &self.projects.store {
                    let mut prefs = store.prefs();
                    prefs.session_trim = !prefs.session_trim;
                    let r = store.write_prefs(&prefs);
                    self.report(r);
                }
                self.session_trim = !self.session_trim;
            }
            ExportMsg::Session => {
                if self.export.capture.is_some() {
                    return self.stop_session(None);
                }
                let r = self.start_session();
                self.report(r);
            }
            ExportMsg::SessionTo(to) => {
                let r = self.place_session(to);
                self.report(r);
            }
        }
        Task::none()
    }

    /// The folder last exported to, if any.
    fn prefs_dir(&self) -> Option<PathBuf> {
        self.projects.store.as_ref().and_then(|s| s.prefs().export_dir).map(PathBuf::from).filter(|d| d.is_dir())
    }

    fn remember_dir(&mut self, path: &Path) {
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

    /// Where session records wait: the project's "Sessions" folder.
    fn sessions_dir(&self) -> PathBuf {
        match &self.projects.store {
            Some(store) => store.dir(&self.projects.meta.id).join("Sessions"),
            None => std::env::temp_dir().join("tangents-sessions"),
        }
    }

    pub(super) fn start_session(&mut self) -> Result<(), String> {
        let rate = self.studio.engine.session().sample_rate.hz();
        // Another record may take the same name between `unique` and the file's creation (two
        // in the same second): then the next free name.
        let mut tries = 0;
        loop {
            let path = unique(&self.sessions_dir(), &format!("{}.part.wav", session_name().trim_end_matches(".wav")));
            match SessionCapture::start(Arc::clone(&self.export.tap), &path, rate) {
                Ok(cap) => {
                    self.export.capture = Some(cap);
                    return Ok(());
                }
                Err(_) if tries < 4 && path.exists() => tries += 1,
                Err(e) => return Err(e),
            }
        }
    }

    /// Ends the session record (`why`: it ended by itself) and asks where it goes.
    pub(super) fn stop_session(&mut self, why: Option<&str>) -> Task<Message> {
        let Some(cap) = self.export.capture.take() else { return Task::none() };
        let r = self.finish_session(cap);
        match r {
            Ok(done) => {
                let lost = if done.dropped > 0 {
                    format!(" ({} ms lost to a busy disk)", done.dropped * 1000 / u64::from(done.rate.max(1)))
                } else {
                    String::new()
                };
                if let Some(why) = why {
                    self.status = Some((format!("{why}: session record ended{lost}"), std::time::Instant::now()));
                } else if !lost.is_empty() {
                    self.status = Some((format!("session recorded{lost}"), std::time::Instant::now()));
                }
                let name = done.path.file_name().map_or_else(session_name, |n| n.to_string_lossy().into_owned());
                self.export.kept = Some(done);
                if !self.dialogs {
                    return Task::none();
                }
                let mut dialog = rfd::AsyncFileDialog::new().set_title("save the session record").set_file_name(name).add_filter("wav", &["wav"]);
                if let Some(dir) = self.prefs_dir() {
                    dialog = dialog.set_directory(dir);
                }
                Task::perform(dialog.save_file(), |f| Message::Export(ExportMsg::SessionTo(f.map(|f| f.path().to_path_buf()))))
            }
            Err(e) => {
                self.report(Err(e));
                Task::none()
            }
        }
    }

    /// Completes the capture's file, trimmed when asked, under its final name in "Sessions".
    fn finish_session(&mut self, cap: SessionCapture) -> Result<Captured, String> {
        let done = cap.finish()?;
        let dir = done.path.parent().map_or_else(|| self.sessions_dir(), Path::to_path_buf);
        let final_path = unique(&dir, &session_name());
        let range = if self.session_trim { done.sound } else { None };
        let frames = if range.is_none() && !self.session_trim {
            std::fs::rename(&done.path, &final_path).map_err(|e| format!("{}: {e}", final_path.display()))?;
            done.frames
        } else {
            // Nothing above silence: kept whole.
            let n = copy_frames(&done.path, &final_path, done.rate, range)?;
            let _ = std::fs::remove_file(&done.path);
            n
        };
        Ok(Captured { path: final_path, frames, ..done })
    }

    /// The finished session to `to`, or left in "Sessions" (and said so).
    fn place_session(&mut self, to: Option<PathBuf>) -> Result<(), String> {
        let Some(done) = self.export.kept.take() else { return Ok(()) };
        match to {
            Some(dst) => {
                move_file(&done.path, &dst)?;
                self.remember_dir(&dst);
                let name = dst.file_name().map_or_else(String::new, |n| n.to_string_lossy().into_owned());
                self.status = Some((format!("saved {name}"), std::time::Instant::now()));
            }
            None => {
                self.status = Some((
                    format!("session kept in {}", done.path.parent().map_or_else(String::new, |p| p.display().to_string())),
                    std::time::Instant::now(),
                ));
            }
        }
        Ok(())
    }

    /// Upkeep: a finished export says so; a capture the rate change ended is completed.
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
        if self.export.capture.as_ref().is_some_and(SessionCapture::ended) {
            return self.stop_session(Some("the sample rate changed"));
        }
        Task::none()
    }

    /// Quitting: a running session record is completed and left in "Sessions".
    pub(super) fn end_session_on_quit(&mut self) {
        if let Some(cap) = self.export.capture.take() {
            match self.finish_session(cap) {
                Ok(done) => eprintln!("tangents: session record kept at {}", done.path.display()),
                Err(e) => eprintln!("tangents: {e}"),
            }
        }
    }

    // ---- view -------------------------------------------------------------------------------

    /// The arrangement's length as exported: bars and time (one pass times the repeats).
    fn export_length(&self) -> String {
        let (start, end) = self.studio.loop_range();
        let rate = self.studio.engine.session().sample_rate.as_f64().max(1.0);
        let n = f64::from(self.export.repeats);
        format!("{} bars · {} + tail", self.studio.bars() * i64::from(self.export.repeats), clock((end - start) as f64 / rate * n))
    }

    /// The session record toggle's label: its elapsed time while on.
    pub(super) fn session_elapsed(&self) -> Option<String> {
        self.export.capture.as_ref().map(|c| clock(c.seconds()))
    }

    /// The session record button's glow while it captures: 0 to 1, breathing every 1.6 s.
    pub(super) fn session_pulse(&self) -> f32 {
        self.export.capture.as_ref().map_or(0.0, |c| (0.5 + 0.5 * (c.seconds() * std::f64::consts::TAU / 1.6).sin()) as f32)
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
        let length = text(self.export_length()).size(theme::CAPTION).color(theme::TEXT_FAINT);
        let action: Element<'_, Message> = match &self.export.job {
            Some(j) => row![
                text(format!("rendering {}%", j.progress.load(Ordering::Relaxed) / 10)).size(theme::CAPTION).color(theme::TEXT_DIM),
                space().width(Length::Fill),
                crate::ui::controls::action("cancel", Some(msg(ExportMsg::Cancel))),
            ]
            .align_y(Alignment::Center)
            .into(),
            None => row![space().width(Length::Fill), crate::ui::controls::primary("export…", Some(msg(ExportMsg::Export)))].into(),
        };
        let rule = container(space().height(1)).width(Length::Fill).style(theme::hairline(theme::LINE_STRONG)).height(1);
        let trim = crate::ui::controls::toggle("trim silence at start and end", self.session_trim, Some(msg(ExportMsg::Trim)));
        let mut session = column![caption("session record"), trim].spacing(6);
        if let Some(c) = &self.export.capture {
            let lost = c.dropped();
            let line = if lost > 0 {
                format!("recording {} · {} frames lost", clock(c.seconds()), lost)
            } else {
                format!("recording {}", clock(c.seconds()))
            };
            session = session.push(text(line).size(theme::CAPTION).color(theme::REC));
        }
        menu::panel(column![caption("export"), repeats, length, action, rule, session].spacing(10).padding(6).width(240))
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
        let dir = std::env::temp_dir().join(format!("tangents-export-{}", std::process::id()));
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
        let dir = std::env::temp_dir().join(format!("tangents-evolve-{}", std::process::id()));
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

    #[test]
    fn a_session_record_captures_what_plays_until_turned_off() {
        let mut a = app();
        a.dialogs = false;
        let _ = a.update(Message::Export(ExportMsg::Session));
        let cap = a.export.capture.as_ref().unwrap();
        let rate = a.studio.engine.session().sample_rate.hz();
        let dir = cap.path().parent().unwrap().to_path_buf();
        // Blocks as the audio thread hands them over: silence, a tone, silence.
        let tap = Arc::clone(&a.export.tap);
        let mut played = Vec::new();
        for b in 0..30 {
            let v: Vec<f32> = (0..256).map(|i| if (10..20).contains(&b) { ((b * 256 + i) as f32 * 0.05).sin() * 0.3 } else { 0.0 }).collect();
            tap.write(&[v.clone(), v.clone()], 256, None, rate);
            played.extend(v);
        }
        std::thread::sleep(Duration::from_millis(50));
        assert!(a.session_elapsed().is_some());
        let _ = a.update(Message::Export(ExportMsg::Session));
        assert!(a.export.capture.is_none());
        let kept = a.export.kept.clone().unwrap();
        let (w, _) = crate::recording::read_wav(&kept.path).unwrap();
        let first = played.iter().position(|x| x.abs() > 1e-4).unwrap();
        let last = played.iter().rposition(|x| x.abs() > 1e-4).unwrap();
        assert_eq!(w[0].len(), last - first + 1, "trimmed");
        assert!(w[0].iter().zip(&played[first..]).all(|(x, y)| (x - y).abs() < 1e-6));
        // The dialog cancelled: it stays in Sessions.
        let _ = a.update(Message::Export(ExportMsg::SessionTo(None)));
        assert!(kept.path.exists() && a.status.as_ref().is_some_and(|s| s.0.starts_with("session kept in")));
        // Moved where asked.
        let _ = a.update(Message::Export(ExportMsg::Session));
        tap.write(&[vec![0.2; 64]], 64, None, rate);
        let _ = a.update(Message::Export(ExportMsg::Session));
        let dst = dir.join("moved.wav");
        let _ = a.update(Message::Export(ExportMsg::SessionTo(Some(dst.clone()))));
        assert!(dst.exists());
        // A change of rate ends it by itself.
        let _ = a.update(Message::Export(ExportMsg::Session));
        tap.write(&[vec![0.2; 64]], 64, None, rate + 1);
        let _ = a.export_tick();
        assert!(a.export.capture.is_none() && a.status.as_ref().is_some_and(|s| s.0.contains("sample rate changed")));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
