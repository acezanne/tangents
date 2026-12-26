//! The user's own contraptions (tg-workshop's presets) on disk: one small JSON file each in the
//! data folder's `contraptions/`, its name and every parameter by its id. A file can be copied to
//! another machine as it is. Read leniently: an id this version does not know is passed over, one
//! the file lacks stays at its default, a value out of range is brought in; a file that does not
//! read is left out of the list and left alone on disk.

use serde::{Deserialize, Serialize};
use soundcraft_dsp::plugins::workshop::WORKSHOP_INFO;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// The folder in the data folder.
const DIR: &str = "contraptions";
/// The file's format.
const FORMAT: u32 = 1;
/// A larger file is not one of these.
const MOST_BYTES: u64 = 256 * 1024;
/// A name's longest, in characters.
pub const NAME_MAX: usize = 32;

/// Parameters by their ids.
pub type Values = Vec<(&'static str, f32)>;

#[derive(Serialize, Deserialize)]
struct File {
    format: u32,
    name: String,
    values: BTreeMap<String, f32>,
}

/// One of the user's.
#[derive(Clone, Debug, PartialEq)]
pub struct Saved {
    pub name: String,
    pub values: Values,
    path: PathBuf,
}

/// Whether `id` belongs to a contraption and is kept with it (not how loud the device is here, how
/// much of it is mixed in and whose notes it takes).
pub fn kept(id: &str) -> bool {
    !["level", "mix"].contains(&id) && !soundcraft_dsp::plugins::contraption::is_link(id)
}

/// A name as it is kept: its spaces tidied, no longer than [`NAME_MAX`]; none when nothing is left.
pub fn tidy(name: &str) -> Option<String> {
    let words: String = name.split_whitespace().collect::<Vec<_>>().join(" ").chars().filter(|c| !c.is_control()).take(NAME_MAX).collect();
    let words = words.trim().to_string();
    (!words.is_empty()).then_some(words)
}

fn read(path: PathBuf) -> Option<Saved> {
    let small = std::fs::metadata(&path).is_ok_and(|m| m.is_file() && m.len() <= MOST_BYTES);
    if !small || path.extension().is_none_or(|e| e != "json") {
        return None;
    }
    let file: File = serde_json::from_slice(&std::fs::read(&path).ok()?).ok()?;
    let values = WORKSHOP_INFO
        .params
        .iter()
        .filter(|p| kept(p.id))
        .map(|p| (p.id, file.values.get(p.id).copied().filter(|v| v.is_finite()).map_or(p.default, |v| p.clamp(v))))
        .collect();
    Some(Saved { name: tidy(&file.name)?, values, path })
}

/// The user's contraptions in the data folder `data`, by name.
pub fn list(data: &Path) -> Vec<Saved> {
    let Ok(dir) = std::fs::read_dir(data.join(DIR)) else { return Vec::new() };
    let mut out: Vec<Saved> = dir.flatten().filter_map(|e| read(e.path())).collect();
    out.sort_by(|a, b| (a.name.to_lowercase(), &a.path).cmp(&(b.name.to_lowercase(), &b.path)));
    out
}

/// Where a new contraption `name` goes in `dir`: named after it, and no other's file.
fn free(dir: &Path, name: &str) -> PathBuf {
    let plain: String = name.to_lowercase().chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '-' }).collect();
    let stem = plain.trim_matches('-');
    let stem = if stem.is_empty() { "contraption" } else { stem };
    let mut path = dir.join(format!("{stem}.json"));
    let mut n = 2;
    while path.exists() {
        path = dir.join(format!("{stem}-{n}.json"));
        n += 1;
    }
    path
}

/// Keeps `values` under `name` (already [`tidy`]) in `data`: over the user's contraption of that
/// name when there is one, else in a file of its own.
pub fn save(data: &Path, name: &str, values: &[(&'static str, f32)]) -> Result<(), String> {
    let dir = data.join(DIR);
    std::fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let path = list(data).into_iter().find(|s| s.name == name).map_or_else(|| free(&dir, name), |s| s.path);
    let values = values.iter().filter(|(id, _)| kept(id)).map(|(id, v)| ((*id).to_string(), *v)).collect();
    let bytes = serde_json::to_vec_pretty(&File { format: FORMAT, name: name.to_string(), values }).map_err(|e| e.to_string())?;
    // Whole or not at all: written beside, then put in its place.
    let part = path.with_extension("part");
    std::fs::write(&part, bytes).map_err(|e| format!("{}: {e}", part.display()))?;
    std::fs::rename(&part, &path).map_err(|e| format!("{}: {e}", path.display()))
}

/// Deletes one of the user's.
pub fn delete(saved: &Saved) -> Result<(), String> {
    std::fs::remove_file(&saved.path).map_err(|e| format!("{}: {e}", saved.path.display()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tempdir::TempDir;
    use soundcraft_dsp::plugins::contraption::presets::PRESETS;
    use soundcraft_dsp::plugins::workshop;

    #[test]
    fn a_contraption_kept_comes_back_as_it_was_and_a_second_save_replaces_it() {
        let dir = TempDir::new("tangents-contraptions");
        assert!(list(&dir).is_empty(), "no folder yet");
        for p in &PRESETS {
            save(&dir, p.name, &workshop::write(&p.contraption)).unwrap();
        }
        let back = list(&dir);
        assert_eq!(back.len(), PRESETS.len());
        for p in &PRESETS {
            let s = back.iter().find(|s| s.name == p.name).unwrap();
            assert_eq!(workshop::of(|id| s.values.iter().find(|v| v.0 == id).map(|v| v.1)), p.contraption, "{}", p.name);
        }
        // Names that make the same file name are still two; the same name is one.
        save(&dir, "tg pop", &workshop::write(&PRESETS[1].contraption)).unwrap();
        save(&dir, "tg-pop", &workshop::write(&PRESETS[1].contraption)).unwrap();
        let back = list(&dir);
        assert_eq!(back.len(), PRESETS.len() + 1);
        let pop = back.iter().find(|s| s.name == "tg-pop").unwrap();
        assert!(pop.values.iter().any(|v| *v == ("body1_size", PRESETS[1].contraption.bodies[0].size)), "written over");
        delete(pop).unwrap();
        assert!(list(&dir).iter().all(|s| s.name != "tg-pop"));
    }

    #[test]
    fn what_does_not_read_is_passed_over_and_a_strange_value_brought_in() {
        let dir = TempDir::new("tangents-contraptions-bad");
        let at = dir.join(DIR);
        std::fs::create_dir_all(&at).unwrap();
        std::fs::write(at.join("broken.json"), b"{\"format\": 1, \"name\": ").unwrap();
        std::fs::write(at.join("notes.txt"), b"mine").unwrap();
        std::fs::write(at.join("odd.json"), br#"{"format": 9, "name": "  odd   one ", "values": {"body1_size": 1e30, "of the future": 3.0}}"#)
            .unwrap();
        let back = list(&dir);
        assert_eq!(back.len(), 1);
        assert_eq!(back[0].name, "odd one");
        let max = WORKSHOP_INFO.param("body1_size").unwrap().max;
        assert!(back[0].values.contains(&("body1_size", max)) && back[0].values.iter().all(|v| kept(v.0)));
        assert_eq!(tidy(" \n "), None);
        assert_eq!(tidy(&"x".repeat(99)).unwrap().len(), NAME_MAX);
    }
}
