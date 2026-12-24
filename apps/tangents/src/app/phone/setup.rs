//! What the phones' settings page changes on this side: how the mobile canvas is played and
//! calibrated (kept in the app's settings, one set for all phones, see `remote::scheme`), the
//! secure link the motion sensors need (`remote::cert`), and the event log's switch.
//!
//! The secure link is off until it is switched on beside the link; then its code is the one
//! shown, now and at later starts. The plain link goes on either way: a phone gets the
//! certificate there. The certificate's authority is in `phone` in the data folder.

use super::super::Tangents;
use super::event_log::EventLog;
use crate::remote::qr::QrCode;
use crate::remote::{Topic, cert, scheme};
use serde_json::json;
use std::collections::BTreeMap;
use std::time::Instant;

#[derive(Default)]
pub(super) struct Setup {
    /// The settings kept; none: not read yet.
    kept: Option<BTreeMap<String, f64>>,
    /// The secure link is the one shown.
    pub secure: bool,
    log: Option<EventLog>,
}

impl Tangents {
    /// The settings that changed on a phone, kept; the event log goes on or off.
    pub(super) fn phone_prefs(&mut self, changes: &[(&'static str, f64)]) {
        if let Some((_, on)) = changes.iter().rev().find(|c| c.0 == scheme::LOG) {
            self.phone_log(*on > 0.5);
        }
        let mut kept = self.phone_kept();
        scheme::keep(&mut kept, changes);
        if self.phone.setup.kept.as_ref() != Some(&kept) {
            self.phone.setup.kept = Some(kept.clone());
            self.phone_store(|p| p.phone = kept);
        }
    }

    fn phone_kept(&mut self) -> BTreeMap<String, f64> {
        let store = self.projects.store.as_ref();
        self.phone.setup.kept.get_or_insert_with(|| store.map(|s| s.prefs().phone).unwrap_or_default()).clone()
    }

    fn phone_store(&mut self, change: impl FnOnce(&mut crate::model::project::Prefs)) {
        if let Some(store) = &self.projects.store {
            let mut prefs = store.prefs();
            change(&mut prefs);
            let r = store.write_prefs(&prefs);
            self.report(r);
        }
    }

    fn phone_log(&mut self, on: bool) {
        if on == self.phone.setup.log.is_some() {
            return;
        }
        self.phone.setup.log = None;
        if on {
            let dir = self.projects.store.as_ref().map(|s| crate::applog::folder(s.data()));
            match dir.ok_or_else(|| "there is no data folder".to_string()).and_then(|d| EventLog::start(&d)) {
                Ok(l) => self.phone.setup.log = Some(l),
                Err(e) => self.status = Some((format!("the phone's event log could not start: {e}"), Instant::now())),
            }
        }
    }

    /// The link starts: the secure one with it if it was on.
    pub(super) fn phone_setup_start(&mut self) {
        self.phone.setup.log = None;
        self.phone.setup.secure = false;
        if self.projects.store.as_ref().is_some_and(|s| s.prefs().phone_secure) {
            self.phone_secure(true);
        }
    }

    /// The secure link switched on (made if need be) or its code put away.
    pub(super) fn phone_secure(&mut self, on: bool) {
        let made = if on { self.phone_secured() } else { Ok(()) };
        self.phone.setup.secure = on && made.is_ok();
        if let Err(e) = made {
            self.status = Some((format!("the secure link could not start: {e}"), Instant::now()));
        }
        if let Some(s) = &self.phone.server {
            self.phone.link = s.secure_url().filter(|_| self.phone.setup.secure).unwrap_or_else(|| s.url());
            self.phone.qr = QrCode::encode(self.phone.link.as_bytes());
        }
    }

    fn phone_secured(&mut self) -> Result<(), String> {
        let store = self.projects.store.as_ref().ok_or("there is no data folder")?;
        let s = self.phone.server.as_mut().ok_or("the link is off")?;
        if s.secure_url().is_some() {
            return Ok(());
        }
        let ip = s.ip().ok_or("the link has no address")?;
        s.secure(cert::secure(&store.data().join("phone"), ip)?).map_err(|e| e.to_string())
    }

    /// The switch beside the link.
    pub(super) fn phone_secure_toggle(&mut self) {
        let on = !self.phone.setup.secure;
        self.phone_secure(on);
        if self.phone.setup.secure == on {
            self.phone_store(|p| p.phone_secure = on);
        }
    }

    /// The log's rows are written; the phones hear of the settings.
    pub(super) fn phone_setup_tick(&mut self) {
        let mut v = scheme::whole(&self.phone_kept());
        let Some(s) = &self.phone.server else { return };
        let rows = s.log_events(self.phone.setup.log.is_some());
        let written = self.phone.setup.log.as_mut().map(|l| l.write(&rows));
        if let Some(Err(e)) = written {
            self.phone.setup.log = None;
            self.status = Some((format!("the phone's event log stopped: {e}"), Instant::now()));
        }
        let log = self.phone.setup.log.as_ref().map(EventLog::name);
        v.insert(scheme::LOG, f64::from(u8::from(log.is_some())));
        s.tell(
            Topic::Prefs,
            json!({"t": "prefs", "v": v, "start": scheme::whole(&BTreeMap::new()), "secure": s.secure_url(), "log": log}).to_string(),
        );
    }
}
