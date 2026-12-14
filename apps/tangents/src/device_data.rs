//! Named parameters of MIDI devices, for "midi out" tracks.
//!
//! The parameters come from device files: the MIDI Guide dataset (midi.guide, by Pencil
//! Research and contributors, CC BY-SA 4.0), shipped beside the app as its own unmodified files
//! (`devices/midi-guide/<Manufacturer>/<Device>.csv`, its `LICENSE` beside them), and the user's
//! own in `<data>/devices/user/`, in the same format. The two are listed apart and never mixed,
//! and nothing here ever writes into the dataset's folder. Without the dataset the user's files
//! and a generic list of the MIDI 1.0 controllers ([`generic`]) remain.
//!
//! The files are read at run time and tolerantly: the folders are listed (names only) when the
//! device chooser first opens, and a device's file is read when it is chosen, both off the UI
//! thread, and kept. A row whose address is incomplete is skipped and counted ("3 parameters
//! skipped"); a row with a placeholder name ("Parameter 12") is kept; several rows on one
//! controller (a parameter per mode) are all kept, as written.
//!
//! The format: one row per parameter, `manufacturer, device, section, parameter_name,
//! parameter_description, cc_msb, cc_lsb, cc_min_value, cc_max_value, cc_default_value,
//! nrpn_msb, nrpn_lsb, nrpn_min_value, nrpn_max_value, nrpn_default_value, orientation, notes,
//! usage` (see [`usage`] for the last). A drum machine's `<Device>.triggers.csv` maps its
//! sounds to notes: `manufacturer, device, section, sound_name, sound_description,
//! midi_channel, note_number_min_value, note_number_max_value, note_number_default_value,
//! comments, velocity_usage`.

pub mod csv;
pub mod generic;
pub mod usage;

use soundcraft_mix::device_out::DeviceAddr;
use std::path::{Path, PathBuf};
use usage::Usage;

/// The credit the dataset asks for, where devices are chosen (the credits list it too).
pub const CREDIT: &str = "device data from midi guide (midi.guide) by pencil research and contributors · cc by-sa 4.0";
pub const CREDIT_URL: &str = "https://midi.guide";

/// The dataset's folder name, and the user's.
pub const DATASET_DIR: &str = "midi-guide";
pub const USER_DIR: &str = "user";

/// Where a parameter's value rests: at zero (most), or in the middle (pan, detune).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Orientation {
    ZeroBased,
    Centered,
}

/// A value range as a row gives it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Span {
    pub min: u16,
    pub max: u16,
    pub default: Option<u16>,
}

/// One parameter (one row).
#[derive(Clone, Debug, PartialEq)]
pub struct Param {
    pub section: String,
    pub name: String,
    pub description: String,
    pub notes: String,
    pub cc: Option<(DeviceAddr, Span)>,
    pub nrpn: Option<(DeviceAddr, Span)>,
    pub orientation: Orientation,
    pub usage: Vec<Usage>,
}

/// Which address a parameter with both is sent on.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Via {
    Cc,
    Nrpn,
}

impl Param {
    /// What the parameter is known by in a project: its name and its addresses, so two rows on
    /// one controller (two modes) are two parameters, and a renamed file keeps the values of
    /// what did not change.
    pub fn key(&self) -> String {
        let a = |x: &Option<(DeviceAddr, Span)>| x.map(|(a, _)| a.id()).unwrap_or_default();
        format!("{}|{}|{}", self.name, a(&self.cc), a(&self.nrpn))
    }

    /// The address it is sent on and its range: the finer of the two when it has both, or as
    /// `via` says.
    pub fn chosen(&self, via: Option<Via>) -> Option<(DeviceAddr, Span)> {
        match (self.cc, self.nrpn, via) {
            (Some(c), Some(_), Some(Via::Cc)) => Some(c),
            (Some(_), Some(n), Some(Via::Nrpn)) => Some(n),
            (Some(c), Some(n), None) => Some(if n.1.max.saturating_sub(n.1.min) > c.1.max.saturating_sub(c.1.min) { n } else { c }),
            (c, n, _) => c.or(n),
        }
    }

    /// A placeholder row ("Parameter 12"): kept, shown as it is.
    pub fn placeholder(&self) -> bool {
        self.name.strip_prefix("Parameter ").is_some_and(|n| n.trim().parse::<u32>().is_ok())
    }

    /// Whether it moves in named steps (a switch, a mode).
    pub fn discrete(&self) -> bool {
        usage::is_discrete(&self.usage)
    }
}

/// A drum machine's sound and the note it plays on.
#[derive(Clone, Debug, PartialEq)]
pub struct Trigger {
    pub section: String,
    pub name: String,
    pub channel: Option<u8>,
    pub note: u8,
}

/// One device file, read.
#[derive(Clone, Debug, PartialEq)]
pub struct Device {
    pub manufacturer: String,
    pub name: String,
    pub params: Vec<Param>,
    /// Rows left out: no address, or an address with a part missing.
    pub skipped: usize,
    pub triggers: Vec<Trigger>,
}

impl Device {
    /// The sections in file order, each with its parameters (indexes into `params`).
    pub fn sections(&self) -> Vec<(String, Vec<usize>)> {
        let mut out: Vec<(String, Vec<usize>)> = Vec::new();
        for (i, p) in self.params.iter().enumerate() {
            let name = if p.section.trim().is_empty() { "general".to_string() } else { p.section.clone() };
            match out.iter_mut().find(|s| s.0 == name) {
                Some(s) => s.1.push(i),
                None => out.push((name, vec![i])),
            }
        }
        out
    }

    pub fn param(&self, key: &str) -> Option<&Param> {
        self.params.iter().find(|p| p.key() == key)
    }
}

/// Header names to column numbers (tolerant of order, case and spaces).
struct Columns(Vec<String>);

impl Columns {
    fn of(header: &[String]) -> Columns {
        Columns(header.iter().map(|h| h.trim().to_lowercase().replace(' ', "_")).collect())
    }

    fn get<'a>(&self, row: &'a [String], name: &str) -> &'a str {
        self.0.iter().position(|h| h == name).and_then(|i| row.get(i)).map_or("", |s| s.trim())
    }
}

fn num(s: &str) -> Option<u16> {
    s.trim().parse::<f64>().ok().filter(|v| v.is_finite() && *v >= 0.0 && *v <= 65535.0).map(|v| v.round() as u16)
}

fn seven(s: &str) -> Option<u8> {
    num(s).filter(|v| *v < 128).map(|v| v as u8)
}

/// A device read from its file's text (and its triggers file's, if it has one).
pub fn parse(text: &str, triggers: Option<&str>) -> Device {
    let rows = csv::rows(text);
    let mut dev = Device { manufacturer: String::new(), name: String::new(), params: Vec::new(), skipped: 0, triggers: Vec::new() };
    let Some((header, body)) = rows.split_first() else { return dev };
    let c = Columns::of(header);
    for row in body {
        if dev.manufacturer.is_empty() {
            dev.manufacturer = c.get(row, "manufacturer").to_string();
            dev.name = c.get(row, "device").to_string();
        }
        let name = c.get(row, "parameter_name");
        let cc = seven(c.get(row, "cc_msb")).map(|m| {
            let addr = match seven(c.get(row, "cc_lsb")) {
                Some(l) => DeviceAddr::Cc14(m, l),
                None => DeviceAddr::Cc7(m),
            };
            (addr, span(&c, row, "cc", addr.top()))
        });
        let (nm, nl) = (seven(c.get(row, "nrpn_msb")), seven(c.get(row, "nrpn_lsb")));
        let nrpn = match (nm, nl) {
            (Some(m), Some(l)) => {
                let wide = num(c.get(row, "nrpn_max_value")).is_none_or(|v| v > 127);
                let addr = if wide { DeviceAddr::Nrpn14(m, l) } else { DeviceAddr::Nrpn7(m, l) };
                Some((addr, span(&c, row, "nrpn", addr.top())))
            }
            _ => None,
        };
        // Half an NRPN address, or none at all: nothing to send to.
        let half = nm.is_some() != nl.is_some();
        if (cc.is_none() && nrpn.is_none()) || (cc.is_none() && half) || name.is_empty() {
            dev.skipped += 1;
            continue;
        }
        dev.params.push(Param {
            section: c.get(row, "section").to_string(),
            name: name.to_string(),
            description: c.get(row, "parameter_description").to_string(),
            notes: c.get(row, "notes").to_string(),
            cc,
            nrpn,
            orientation: if c.get(row, "orientation").eq_ignore_ascii_case("centered") { Orientation::Centered } else { Orientation::ZeroBased },
            usage: usage::parse(c.get(row, "usage")),
        });
    }
    if let Some(t) = triggers {
        dev.triggers = parse_triggers(t);
    }
    dev
}

/// A row's range for `kind` ("cc", "nrpn"), within what the address carries.
fn span(c: &Columns, row: &[String], kind: &str, top: u16) -> Span {
    let min = num(c.get(row, &format!("{kind}_min_value"))).unwrap_or(0).min(top);
    let max = num(c.get(row, &format!("{kind}_max_value"))).unwrap_or(top).min(top).max(min);
    let default = num(c.get(row, &format!("{kind}_default_value"))).map(|d| d.clamp(min, max));
    Span { min, max, default }
}

/// A triggers file's sounds (rows without a note left out).
pub fn parse_triggers(text: &str) -> Vec<Trigger> {
    let rows = csv::rows(text);
    let Some((header, body)) = rows.split_first() else { return Vec::new() };
    let c = Columns::of(header);
    body.iter()
        .filter_map(|row| {
            let note = seven(c.get(row, "note_number_default_value")).or_else(|| seven(c.get(row, "note_number_min_value")))?;
            let name = c.get(row, "sound_name");
            (!name.is_empty()).then(|| Trigger {
                section: c.get(row, "section").to_string(),
                name: name.to_string(),
                channel: seven(c.get(row, "midi_channel")).filter(|ch| (1..=16).contains(ch)),
                note,
            })
        })
        .collect()
}

/// A device as a project names it.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, serde::Serialize, serde::Deserialize)]
pub struct DeviceRef {
    pub manufacturer: String,
    pub device: String,
    /// One of the user's own files.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub user: bool,
}

impl DeviceRef {
    pub fn label(&self) -> String {
        format!("{} · {}", self.manufacturer, self.device).to_lowercase()
    }
}

/// One device file found.
#[derive(Clone, Debug, PartialEq)]
pub struct Entry {
    pub id: DeviceRef,
    pub path: PathBuf,
    pub triggers: Option<PathBuf>,
}

/// The device files found: the dataset's (by manufacturer folder) and the user's.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Index {
    pub entries: Vec<Entry>,
    /// The dataset folder found, if any.
    pub dataset: Option<PathBuf>,
    /// The user's folder (it may not exist yet).
    pub user: Option<PathBuf>,
}

impl Index {
    /// Lists `dataset` (manufacturer folders of `.csv` files) and `user` (the same, or files
    /// straight in it). Names only: no file is read but a loose user file's first row.
    pub fn scan(dataset: Option<&Path>, user: Option<&Path>) -> Index {
        let mut entries = Vec::new();
        if let Some(d) = dataset {
            list(d, false, &mut entries);
        }
        if let Some(u) = user {
            list(u, true, &mut entries);
        }
        entries.sort_by(|a, b| {
            (a.id.user, a.id.manufacturer.to_lowercase(), a.id.device.to_lowercase()).cmp(&(
                b.id.user,
                b.id.manufacturer.to_lowercase(),
                b.id.device.to_lowercase(),
            ))
        });
        Index { entries, dataset: dataset.map(Path::to_path_buf), user: user.map(Path::to_path_buf) }
    }

    pub fn find(&self, id: &DeviceRef) -> Option<&Entry> {
        self.entries.iter().find(|e| e.id == *id)
    }

    /// The entries whose manufacturer or name hold every word of `filter`.
    pub fn filtered(&self, filter: &str) -> Vec<&Entry> {
        let words: Vec<String> = filter.split_whitespace().map(str::to_lowercase).collect();
        self.entries
            .iter()
            .filter(|e| {
                let hay = format!("{} {}", e.id.manufacturer, e.id.device).to_lowercase();
                words.iter().all(|w| hay.contains(w.as_str()))
            })
            .collect()
    }
}

fn is_device_file(p: &Path) -> bool {
    p.extension().is_some_and(|e| e.eq_ignore_ascii_case("csv"))
        && !p.file_name().and_then(|n| n.to_str()).is_some_and(|n| n.to_lowercase().ends_with(".triggers.csv"))
}

fn triggers_of(p: &Path) -> Option<PathBuf> {
    let stem = p.file_stem()?.to_str()?;
    let t = p.with_file_name(format!("{stem}.triggers.csv"));
    t.is_file().then_some(t)
}

fn list(dir: &Path, user: bool, out: &mut Vec<Entry>) {
    let Ok(rd) = std::fs::read_dir(dir) else { return };
    let mut dirs: Vec<PathBuf> = rd.flatten().map(|e| e.path()).collect();
    dirs.sort();
    for p in dirs {
        if p.is_dir() {
            let Some(maker) = p.file_name().and_then(|n| n.to_str()).map(str::to_string) else { continue };
            if maker.starts_with('.') {
                continue;
            }
            let Ok(files) = std::fs::read_dir(&p) else { continue };
            for f in files.flatten().map(|e| e.path()).filter(|f| is_device_file(f)) {
                let Some(device) = f.file_stem().and_then(|n| n.to_str()).map(str::to_string) else { continue };
                out.push(Entry { id: DeviceRef { manufacturer: maker.clone(), device, user }, triggers: triggers_of(&f), path: f });
            }
        } else if user && is_device_file(&p) {
            // A loose file of the user's: its maker from its first row.
            let Some(device) = p.file_stem().and_then(|n| n.to_str()).map(str::to_string) else { continue };
            let text = std::fs::read_to_string(&p).unwrap_or_default();
            let head = parse(text.lines().take(2).collect::<Vec<_>>().join("\n").as_str(), None);
            let maker = if head.manufacturer.is_empty() { "my devices".to_string() } else { head.manufacturer };
            out.push(Entry { id: DeviceRef { manufacturer: maker, device, user: true }, triggers: triggers_of(&p), path: p });
        }
    }
}

/// Reads entry `e`'s files (a missing or unreadable file: an empty device).
pub fn load(e: &Entry) -> Device {
    let text = std::fs::read_to_string(&e.path).unwrap_or_default();
    let triggers = e.triggers.as_ref().and_then(|t| std::fs::read_to_string(t).ok());
    let mut d = parse(&text, triggers.as_deref());
    if d.manufacturer.is_empty() {
        d.manufacturer.clone_from(&e.id.manufacturer);
    }
    if d.name.is_empty() {
        d.name.clone_from(&e.id.device);
    }
    d
}

/// The dataset's folder: beside the app in its bundle (`Resources/devices/midi-guide`), else
/// in the data folder (`<data>/devices/midi-guide`), else, running from a checkout, the
/// repository's copy. None when there is none.
pub fn dataset_dir(data: Option<&Path>) -> Option<PathBuf> {
    let exe = std::env::current_exe().ok();
    let bundled = exe.as_ref().and_then(|e| Some(e.parent()?.parent()?.join("Resources").join("devices").join(DATASET_DIR)));
    let in_data = data.map(|d| d.join("devices").join(DATASET_DIR));
    let checkout = Some(Path::new(env!("CARGO_MANIFEST_DIR")).join("assets").join("devices").join(DATASET_DIR));
    [bundled, in_data, checkout].into_iter().flatten().find(|d| d.join("LICENSE").is_file())
}

/// The user's device folder: `<data>/devices/user`.
pub fn user_dir(data: &Path) -> PathBuf {
    data.join("devices").join(USER_DIR)
}

/// The template a new device file of the user's starts from (written by tangents; the format
/// is the dataset's).
pub const TEMPLATE: &str = "manufacturer,device,section,parameter_name,parameter_description,cc_msb,cc_lsb,cc_min_value,cc_max_value,cc_default_value,nrpn_msb,nrpn_lsb,nrpn_min_value,nrpn_max_value,nrpn_default_value,orientation,notes,usage
My Maker,My Synth,Filter,Cutoff,The filter's cutoff,74,,0,127,64,,,,,,0-based,,0~127: closed to open
My Maker,My Synth,Filter,Resonance,,71,,0,127,0,,,,,,0-based,,
My Maker,My Synth,Oscillator,Wave,,70,,0,127,,,,,,,0-based,,0-31: saw; 32-63: square; 64-95: triangle; 96-127: sine
My Maker,My Synth,Amp,Pan,,10,,0,127,64,,,,,,centered,,0~127: left to right
My Maker,My Synth,Amp,Fine tune,14-bit through NRPN,,,,,,1,7,0,16383,8192,centered,,
";

/// Writes a new device file of the user's from [`TEMPLATE`] in `dir` (made if missing), named
/// so it replaces nothing; its path.
pub fn new_from_template(dir: &Path) -> Result<PathBuf, String> {
    std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let path = (1..1000)
        .map(|n| if n == 1 { dir.join("my synth.csv") } else { dir.join(format!("my synth {n}.csv")) })
        .find(|p| !p.exists())
        .ok_or("too many new devices")?;
    std::fs::write(&path, TEMPLATE).map_err(|e| format!("{}: {e}", path.display()))?;
    Ok(path)
}

#[cfg(test)]
pub(crate) mod tests;
