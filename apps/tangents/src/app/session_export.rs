//! "Export audio" on a session's page: the master written as a WAV, AIFF, MP3 or AAC file (see
//! `encode`), one with a mastering chain rendered through it first (`model::sessions::heard`), on
//! a thread of its own, its progress on the page with a cancel. A finished one is
//! recorded with the project's mixdowns; what went wrong is said on the page.

use super::sessions::SessMsg;
use super::{Message, Tangents};
use crate::encode::{self, Format};
use crate::model::sessions as ss;
use crate::ui::controls;
use crate::ui::theme::{self, Typeset as _};
use iced::widget::{column, row, text};
use iced::{Alignment, Element, Task};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Instant;

/// An export under way.
pub struct Job {
    /// The session's id, the file's format and where it goes.
    session: String,
    format: Format,
    path: PathBuf,
    /// Progress, in thousandths.
    progress: Arc<AtomicU32>,
    cancel: Arc<AtomicBool>,
    /// Its length in seconds, and how many mastering effects are not available here.
    done: Arc<Mutex<Option<Result<(f64, usize), String>>>>,
}

/// The share of the progress the rendering through the mastering has.
const RENDER: f32 = 0.5;

/// The recording in `dir` written to `to` as `format`, through its mastering if it has one: its
/// seconds, and how many mastering effects are not available here.
fn export(format: Format, dir: &std::path::Path, meta: &ss::SessionMeta, to: &std::path::Path, tell: &mut dyn FnMut(f32) -> bool) -> Result<(f64, usize), String> {
    if meta.mastering.is_none() {
        return Ok((encode::export(format, &dir.join(ss::MASTER), &meta.name, to, tell)?, 0));
    }
    let tmp = crate::tempdir::TempDir::new("tangents-mixdown");
    let mut go = true;
    let rendered = ss::heard(dir, meta, &tmp.join(ss::MASTER), |x| {
        go = tell(x * RENDER);
        go
    });
    if !go {
        return Err(encode::CANCELLED.into());
    }
    let (from, missing) = rendered?;
    let secs = encode::export(format, &from, &meta.name, to, &mut |x| tell(RENDER + x * (1.0 - RENDER)))?;
    Ok((secs, missing))
}

impl Tangents {
    pub(super) fn session_export_dialog(&mut self) -> Task<Message> {
        let Some(p) = &mut self.sess.page else { return Task::none() };
        p.export_error = None;
        let format = p.prefs.format;
        if !self.dialogs || self.sess.export.is_some() || format.unavailable().is_some() {
            return Task::none();
        }
        let ext = format.extension();
        let name = format!("{} {}.{ext}", self.projects.meta.name.trim(), p.meta.name.trim()).replace(['/', '\\', ':'], " ");
        let mut dialog = rfd::AsyncFileDialog::new().set_title("export audio").set_file_name(name).add_filter(ext, &[ext]);
        if let Some(dir) = self.prefs_dir() {
            dialog = dialog.set_directory(dir);
        }
        Task::perform(dialog.save_file(), |f| Message::Sess(SessMsg::ExportTo(f.map(|f| f.path().to_path_buf()))))
    }

    pub(super) fn session_export_start(&mut self, to: Option<PathBuf>) -> Result<(), String> {
        self.master_save();
        let (Some(p), Some(path)) = (&self.sess.page, to) else { return Ok(()) };
        if self.sess.export.is_some() {
            return Err("an export is already under way".into());
        }
        let (format, dir, meta) = (p.prefs.format, p.dir.clone(), p.meta.clone());
        let session = p.meta.id.clone();
        self.remember_dir(&path);
        let (progress, cancel, done) = (Arc::new(AtomicU32::new(0)), Arc::new(AtomicBool::new(false)), Arc::new(Mutex::new(None)));
        let (at, stop, end, to) = (Arc::clone(&progress), Arc::clone(&cancel), Arc::clone(&done), path.clone());
        std::thread::Builder::new()
            .name("session export".into())
            .spawn(move || {
                let mut tell = |x: f32| {
                    at.store((x * 1000.0) as u32, Ordering::Relaxed);
                    !stop.load(Ordering::Relaxed)
                };
                let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| export(format, &dir, &meta, &to, &mut tell)))
                    .unwrap_or_else(|_| Err("the export failed unexpectedly".into()));
                *end.lock().unwrap_or_else(PoisonError::into_inner) = Some(r);
            })
            .map_err(|e| e.to_string())?;
        self.sess.export = Some(Job { session, format, path, progress, cancel, done });
        Ok(())
    }

    pub(super) fn session_export_cancel(&mut self) {
        if let Some(j) = &self.sess.export {
            j.cancel.store(true, Ordering::Relaxed);
        }
    }

    /// Upkeep: an export that ended says so.
    pub(super) fn session_export_tick(&mut self) {
        let done = self.sess.export.as_ref().and_then(|j| j.done.lock().unwrap_or_else(PoisonError::into_inner).take());
        let Some(r) = done else { return };
        let Some(job) = self.sess.export.take() else { return };
        match r {
            Ok((secs, missing)) => {
                self.record_mixdown(&job.path, None, Some(secs));
                let name = job.path.file_name().map_or_else(String::new, |n| n.to_string_lossy().into_owned());
                let without = match missing {
                    0 => String::new(),
                    1 => " · without a mastering effect that is not available here".into(),
                    n => format!(" · without {n} mastering effects that are not available here"),
                };
                self.status = Some((format!("audio exported: {name}{without}"), Instant::now()));
            }
            Err(e) if e == encode::CANCELLED => self.status = Some((e, Instant::now())),
            Err(e) => {
                if let Some(p) = self.sess.page.as_mut().filter(|p| p.meta.id == job.session) {
                    p.export_error = Some(e.clone());
                }
                self.report(Err(e));
            }
        }
    }

    /// The formats, what the chosen one is, and "save as…"; or how far an export is.
    pub(super) fn session_export_panel<'a>(&'a self, p: &'a super::session_page::Page) -> Element<'a, Message> {
        let s = |m: SessMsg| Some(Message::Sess(m));
        let small = |t: String, c: iced::Color| text(t).type_size(super::session_page::SMALL).color(c);
        let mut col = column![].spacing(10);
        if let Some(j) = &self.sess.export {
            let done = f64::from(j.progress.load(Ordering::Relaxed)) / 10.0;
            let words = format!("exporting {}… {done:.0}%", j.format.label());
            col = col.push(row![small(words, theme::text_dim()), controls::action_lg("cancel", s(SessMsg::ExportCancel), false)].spacing(14).align_y(Alignment::Center));
        } else {
            let now = p.prefs.format;
            let options =
                Format::ALL.iter().map(|f| (f.label().to_string(), *f == now, s(SessMsg::ExportFormat(*f)).filter(|_| f.unavailable().is_none()))).collect();
            let mut about = if now == Format::Wav && p.meta.mastering.is_some() { "32-bit float".to_string() } else { now.about().to_string() };
            if let Some(why) = Format::ALL.iter().find_map(|f| f.unavailable()) {
                about = format!("{about} · {why}");
            }
            col = col.push(controls::group_sm(options, super::session_page::SMALL));
            col = col.push(
                row![controls::action_lg("save as…", s(SessMsg::Export).filter(|_| now.unavailable().is_none()), true), small(about, theme::text_dim())]
                    .spacing(14)
                    .align_y(Alignment::Center),
            );
        }
        if let Some(e) = &p.export_error {
            col = col.push(small(e.clone(), theme::error()));
        }
        col.into()
    }
}
