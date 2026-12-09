//! `--gamepads --raw`: one run that tells why a gamepad sends no values. Read only; never asks
//! for or changes a permission. It prints:
//! - whether this process may listen to input devices (`IOHIDCheckAccess`, macOS: a query only);
//! - the game controllers the system's HID registry lists (`ioreg`): product, transport (USB or
//!   Bluetooth), ids and the largest input report (a DualSense on Bluetooth lists 78-byte
//!   reports: report id 0x31, its full mode, whose contents its HID descriptor leaves vendor
//!   defined: nothing gilrs can read);
//! - everything gilrs says to its log (its warnings about devices it cannot open or values it
//!   cannot place), with times;
//! - every event gilrs passes on in [`SECONDS`], counted by kind, the first few in full.

use std::collections::BTreeMap;
use std::io::Write;
use std::process::ExitCode;
use std::sync::{Mutex, OnceLock, PoisonError};
use std::time::{Duration, Instant};

const SECONDS: u64 = 10;
/// Events and log lines printed in full (the rest are counted).
const FIRST: usize = 25;

struct Logger {
    start: OnceLock<Instant>,
    lines: Mutex<(Vec<String>, usize)>,
}

impl log::Log for Logger {
    fn enabled(&self, _: &log::Metadata<'_>) -> bool {
        true
    }

    fn log(&self, r: &log::Record<'_>) {
        let ms = self.start.get().map_or(0, |s| s.elapsed().as_millis());
        let mut l = self.lines.lock().unwrap_or_else(PoisonError::into_inner);
        l.1 += 1;
        if l.0.len() < FIRST * 4 {
            l.0.push(format!("  {ms:>6} ms  {} {}: {}", r.level(), r.target(), r.args()));
        }
    }

    fn flush(&self) {}
}

static LOGGER: Logger = Logger { start: OnceLock::new(), lines: Mutex::new((Vec::new(), 0)) };

/// The keys `ioreg` shows that matter here.
const KEYS: [&str; 8] = ["Product", "Transport", "VendorID", "ProductID", "PrimaryUsagePage", "PrimaryUsage", "MaxInputReportSize", "LocationID"];

/// The HID devices `ioreg` lists that are game controllers (generic desktop joystick, gamepad or
/// multi-axis, or Sony's), each as its keys.
fn hid_controllers() -> Result<Vec<BTreeMap<&'static str, String>>, String> {
    let out = std::process::Command::new("/usr/sbin/ioreg").args(["-r", "-c", "IOHIDDevice", "-l", "-w0"]).output().map_err(|e| e.to_string())?;
    let text = String::from_utf8_lossy(&out.stdout);
    let mut all: Vec<BTreeMap<&'static str, String>> = Vec::new();
    for line in text.lines() {
        if line.contains("+-o ") {
            all.push(BTreeMap::new());
            continue;
        }
        let Some(rec) = all.last_mut() else { continue };
        for k in KEYS {
            let pat = format!("\"{k}\" = ");
            if let Some(i) = line.find(&pat) {
                rec.entry(k).or_insert_with(|| line[i + pat.len()..].trim().trim_matches('"').to_string());
            }
        }
    }
    let is_pad = |r: &BTreeMap<&str, String>| {
        let get = |k| r.get(k).map(String::as_str);
        (get("PrimaryUsagePage") == Some("1") && matches!(get("PrimaryUsage"), Some("4" | "5" | "8"))) || get("VendorID") == Some("1356")
    };
    let mut pads: Vec<BTreeMap<&'static str, String>> = Vec::new();
    for r in all.into_iter().filter(is_pad) {
        if !pads.contains(&r) {
            pads.push(r);
        }
    }
    Ok(pads)
}

#[cfg(target_os = "macos")]
fn access() -> String {
    use objc2_io_kit::{IOHIDAccessType, IOHIDCheckAccess, IOHIDRequestType};
    match IOHIDCheckAccess(IOHIDRequestType::ListenEvent) {
        IOHIDAccessType::Granted => "granted".into(),
        IOHIDAccessType::Denied => "denied".into(),
        IOHIDAccessType::Unknown => "unknown (never asked)".into(),
        other => format!("{}", other.0),
    }
}

#[cfg(not(target_os = "macos"))]
fn access() -> String {
    "not a macOS question".into()
}

pub fn run() -> ExitCode {
    let _ = LOGGER.start.set(Instant::now());
    if log::set_logger(&LOGGER).is_ok() {
        log::set_max_level(log::LevelFilter::Trace);
    }
    println!("input monitoring (IOHIDCheckAccess, listen-event; asked, not requested): {}", access());
    println!("  (macOS gates keyboards behind it; a gamepad's values are not documented to need it)");
    match hid_controllers() {
        Ok(pads) if pads.is_empty() => println!("hid registry: no game controller listed"),
        Ok(pads) => {
            for p in &pads {
                let line: Vec<String> = KEYS.iter().filter_map(|k| p.get(k).map(|v| format!("{k} {v}"))).collect();
                println!("hid registry: {}", line.join(" · "));
                let bt = p.get("Transport").is_some_and(|t| t.eq_ignore_ascii_case("bluetooth"));
                let size: u32 = p.get("MaxInputReportSize").and_then(|s| s.parse().ok()).unwrap_or(0);
                if p.get("VendorID").map(String::as_str) == Some("1356") && bt && size >= 64 {
                    println!(
                        "  a Sony pad on Bluetooth ({size}-byte reports listed): once in its full mode (report 0x31) its values are in vendor-defined bytes gilrs does not read; a USB cable sends them in report 0x01, which it does"
                    );
                }
            }
        }
        Err(e) => println!("hid registry: ioreg failed: {e}"),
    }
    let mut g = match gilrs::GilrsBuilder::new().with_default_filters(false).build() {
        Ok(g) => g,
        Err(e) => {
            println!("gilrs could not start: {e}");
            return ExitCode::FAILURE;
        }
    };
    println!("move the sticks, squeeze the triggers and press buttons now: listening for {SECONDS} s …");
    let _ = std::io::stdout().flush();
    let start = Instant::now();
    let mut kinds: BTreeMap<String, u32> = BTreeMap::new();
    let mut first: Vec<String> = Vec::new();
    while start.elapsed() < Duration::from_secs(SECONDS) {
        while let Some(ev) = g.next_event() {
            let kind = format!("{:?}", ev.event);
            let name = kind.split('(').next().unwrap_or("").to_string();
            *kinds.entry(name).or_default() += 1;
            if first.len() < FIRST {
                first.push(format!("  {:>6} ms  pad {}  {kind}", start.elapsed().as_millis(), ev.id));
            }
        }
        std::thread::sleep(Duration::from_millis(2));
    }
    let pads: Vec<String> = g.gamepads().map(|(id, p)| format!("{id}: {}", p.name())).collect();
    println!("gilrs's gamepads: {}", if pads.is_empty() { "none".into() } else { pads.join(", ") });
    println!("events by kind:");
    if kinds.is_empty() {
        println!("  none at all");
    }
    for (k, n) in &kinds {
        println!("  {k} ×{n}");
    }
    if !first.is_empty() {
        println!("the first events:");
        for l in &first {
            println!("{l}");
        }
    }
    let (lines, total) = {
        let l = LOGGER.lines.lock().unwrap_or_else(PoisonError::into_inner);
        (l.0.clone(), l.1)
    };
    println!("gilrs's log ({total} lines):");
    for l in &lines {
        println!("{l}");
    }
    if total > lines.len() {
        println!("  … {} more", total - lines.len());
    }
    ExitCode::SUCCESS
}
