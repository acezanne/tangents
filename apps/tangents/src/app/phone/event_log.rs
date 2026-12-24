//! The phone's event log: what fingers and sensors did, row by row, as a table (CSV) in the log
//! folder, to see what a phone really reports and tune the canvas by it. Only while it is
//! switched on on the phone; numbers only, bounded ([`LIMIT`]).
//!
//! `received_ms` is the app's clock, `phone_ms` the phone's own: for a "play" row (notes as they
//! came in) the two together show how evenly messages arrive. For "down", "move" and "up": x, y,
//! the touch's size (px), the force it reports, the pressure made of them. For "motion": tilt
//! sideways and forward (degrees), shake, knock (0 … 1). For "play": pitch, velocity.

use crate::remote::EventRow;
use std::fmt::Write as _;
use std::io::Write as _;
use std::path::Path;
use std::time::Instant;

/// The longest a log gets (bytes).
const LIMIT: usize = 20 * 1024 * 1024;

pub(super) struct EventLog {
    file: std::fs::File,
    name: String,
    began: Instant,
    size: usize,
}

impl EventLog {
    pub fn start(dir: &Path) -> Result<EventLog, String> {
        std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
        let name = format!("phone-{}.csv", chrono::Local::now().format("%Y%m%d-%H%M%S"));
        let mut file = std::fs::File::create(dir.join(&name)).map_err(|e| e.to_string())?;
        file.write_all(b"received_ms,device,event,phone_ms,finger,a,b,c,d,e\n").map_err(|e| e.to_string())?;
        Ok(EventLog { file, name, began: Instant::now(), size: 0 })
    }

    /// The file's name.
    pub fn name(&self) -> &str {
        &self.name
    }

    pub fn write(&mut self, rows: &[EventRow]) -> Result<(), String> {
        let mut out = String::new();
        for r in rows {
            let ms = r.at.saturating_duration_since(self.began).as_secs_f64() * 1000.0;
            let _ = write!(out, "{ms:.2},{},{}", r.device, r.kind);
            for v in r.v {
                let _ = write!(out, ",{}", (v * 1000.0).round() / 1000.0);
            }
            out.push('\n');
        }
        self.size += out.len();
        if self.size > LIMIT {
            return Err("it is full".into());
        }
        self.file.write_all(out.as_bytes()).map_err(|e| e.to_string())
    }
}
