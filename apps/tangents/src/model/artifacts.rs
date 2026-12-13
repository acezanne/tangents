//! A project's artifacts: the files made from it (a mixdown now; a bundle of stems or of MIDI
//! files later), kept as a list in its tangents file. Each is a record: its kind, where the
//! file went, when it was made, how long it is, the part that played (if one did), and the
//! history step the project was on then (its place on the history's timeline, see
//! `app::history::timeline`).
//!
//! The list is not part of the undo history: an undo does not take a mixdown back, a trim of
//! the history drops none (a marker whose step was trimmed away is placed by its time), and a
//! new version of the project starts with none of its own. The file itself is the user's: the
//! record says "file missing" when it is gone, and stays.

use serde::{Deserialize, Serialize};
use std::path::Path;

/// What an artifact is. A kind a later version writes and this one does not know reads as
/// [`ArtifactKind::Other`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ArtifactKind {
    /// The arrangement rendered to one audio file ("create mixdown").
    Mixdown,
    /// Each track rendered to its own file, in a folder or an archive (not made yet).
    StemBundle,
    /// The tracks' notes as MIDI files (not made yet).
    MidiBundle,
    #[serde(other)]
    Other,
}

impl ArtifactKind {
    /// "mixdown", "mixdowns" …
    pub fn noun(self, n: usize) -> String {
        let one = match self {
            ArtifactKind::Mixdown => "mixdown",
            ArtifactKind::StemBundle => "stem bundle",
            ArtifactKind::MidiBundle => "midi bundle",
            ArtifactKind::Other => "file",
        };
        if n == 1 { one.to_string() } else { format!("{one}s") }
    }
}

/// One artifact (see the module notes).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Artifact {
    /// Unique in the project: 16 hex digits.
    pub id: String,
    pub kind: ArtifactKind,
    /// Where the file was written (absolute).
    pub path: String,
    /// When it was made (unix seconds).
    pub created: i64,
    /// Its length in seconds (0: not known).
    #[serde(default, skip_serializing_if = "is_zero")]
    pub seconds: f64,
    /// The part that played in it, by name, if one did.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub part: Option<String>,
    /// The history step the project was on when it was made.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub step: Option<String>,
}

fn is_zero(v: &f64) -> bool {
    *v == 0.0
}

impl Artifact {
    /// Its file's name ("night drive.wav").
    pub fn file_name(&self) -> String {
        Path::new(&self.path).file_name().map_or_else(|| self.path.clone(), |n| n.to_string_lossy().into_owned())
    }

    /// Whether its file is still there.
    pub fn present(&self) -> bool {
        Path::new(&self.path).is_file()
    }

    /// What the timeline says beside its time: "0:32 · part a", "file missing".
    pub fn detail(&self, present: bool) -> String {
        if !present {
            return "file missing".into();
        }
        let mut out = clock(self.seconds);
        if let Some(p) = &self.part {
            out.push_str(&format!(" · part {}", p.to_lowercase()));
        }
        out
    }
}

/// `m:ss` (`h:mm:ss` from an hour).
pub fn clock(secs: f64) -> String {
    let s = secs.max(0.0).round() as u64;
    if s >= 3600 { format!("{}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60) } else { format!("{}:{:02}", s / 60, s % 60) }
}

/// The kinds in `list` counted, for a tile's tooltip: "2 mixdowns", "1 mixdown, 1 stem bundle"
/// (none: empty).
pub fn summary(list: &[Artifact]) -> String {
    let mut counts: Vec<(ArtifactKind, usize)> = Vec::new();
    for a in list {
        match counts.iter_mut().find(|c| c.0 == a.kind) {
            Some(c) => c.1 += 1,
            None => counts.push((a.kind, 1)),
        }
    }
    counts.iter().map(|(k, n)| format!("{n} {}", k.noun(*n))).collect::<Vec<_>>().join(", ")
}

/// The length of the WAV file at `path` in seconds, from its header (none: not a WAV it can
/// read).
pub fn wav_seconds(path: &Path) -> Option<f64> {
    use std::io::Read;
    let mut f = std::fs::File::open(path).ok()?;
    let mut head = [0u8; 12];
    f.read_exact(&mut head).ok()?;
    if &head[..4] != b"RIFF" || &head[8..12] != b"WAVE" {
        return None;
    }
    let mut byte_rate = None;
    loop {
        let mut ch = [0u8; 8];
        f.read_exact(&mut ch).ok()?;
        let len = u32::from_le_bytes([ch[4], ch[5], ch[6], ch[7]]);
        match &ch[..4] {
            b"fmt " => {
                let mut fmt = vec![0u8; len as usize];
                f.read_exact(&mut fmt).ok()?;
                byte_rate = fmt.get(8..12).map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]));
                if len % 2 == 1 {
                    f.read_exact(&mut [0u8; 1]).ok()?;
                }
            }
            b"data" => return byte_rate.filter(|r| *r > 0).map(|r| f64::from(len) / f64::from(r)),
            _ => {
                let skip = i64::from(len) + i64::from(len % 2);
                std::io::Seek::seek(&mut f, std::io::SeekFrom::Current(skip)).ok()?;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mixdown(path: &str, part: Option<&str>) -> Artifact {
        Artifact { id: "00ff".into(), kind: ArtifactKind::Mixdown, path: path.into(), created: 1_800_000_000, seconds: 64.4, part: part.map(String::from), step: None }
    }

    #[test]
    fn a_list_is_saved_read_back_and_counted_by_kind() {
        let list = vec![mixdown("/a/one.wav", Some("A")), mixdown("/a/two.wav", None)];
        let text = serde_json::to_string(&list).unwrap();
        assert!(text.contains("\"kind\":\"mixdown\"") && !text.contains("\"step\""), "{text}");
        let back: Vec<Artifact> = serde_json::from_str(&text).unwrap();
        assert_eq!(back, list);
        assert_eq!(summary(&list), "2 mixdowns");
        let mut more = list.clone();
        more.push(Artifact { kind: ArtifactKind::StemBundle, ..mixdown("/a/stems", None) });
        assert_eq!(summary(&more), "2 mixdowns, 1 stem bundle");
        assert_eq!(summary(&[]), "");
        // A kind from a later version reads.
        let later: Artifact = serde_json::from_str(r#"{"id":"1","kind":"video","path":"/v.mp4","created":5}"#).unwrap();
        assert_eq!((later.kind, later.seconds, later.part), (ArtifactKind::Other, 0.0, None));
        assert_eq!(list[0].file_name(), "one.wav");
        assert_eq!(list[0].detail(true), "1:04 · part a");
        assert_eq!(list[0].detail(false), "file missing");
        assert_eq!(clock(3725.0), "1:02:05");
    }

    #[test]
    fn a_wavs_length_is_read_from_its_header() {
        let f = crate::tempdir::TempFile::new("tangents-artifact", "x.wav");
        // 48 kHz, stereo, 16-bit: 192 000 bytes a second; a LIST chunk before the data.
        let mut b: Vec<u8> = Vec::new();
        let data = 96_000u32;
        b.extend(b"RIFF");
        b.extend((4 + 24 + 14 + 8 + data).to_le_bytes());
        b.extend(b"WAVE");
        b.extend(b"fmt ");
        b.extend(16u32.to_le_bytes());
        b.extend(1u16.to_le_bytes());
        b.extend(2u16.to_le_bytes());
        b.extend(48_000u32.to_le_bytes());
        b.extend(192_000u32.to_le_bytes());
        b.extend(4u16.to_le_bytes());
        b.extend(16u16.to_le_bytes());
        b.extend(b"LIST");
        b.extend(5u32.to_le_bytes());
        b.extend([1, 2, 3, 4, 5, 0]);
        b.extend(b"data");
        b.extend(data.to_le_bytes());
        b.extend(vec![0u8; data as usize]);
        std::fs::write(&f, &b).unwrap();
        assert_eq!(wav_seconds(&f), Some(0.5));
        std::fs::write(&f, b"not a wav").unwrap();
        assert_eq!(wav_seconds(&f), None);
    }
}
