use super::used::{Parts, write};
use super::*;
use crate::model::project::Store;
use crate::tempdir::{TempDir, TempFile};
use serde_json::{Value, json};
use std::io::{Cursor, Read, Write};

/// A small project with a few steps of history, as a bundle's files.
fn files() -> Vec<(String, Vec<u8>)> {
    let dir = TempDir::new("tangents-bundle");
    let store = Store::new(dir.to_path_buf());
    let m = crate::app::agent::new_project(&store, "night drive").unwrap();
    let to = dir.join("x.tgp");
    export(&store, &m.id, &to, Options::default(), Vec::new(), &mut |_| true).unwrap();
    let mut z = zip::ZipArchive::new(Cursor::new(std::fs::read(&to).unwrap())).unwrap();
    (0..z.len())
        .map(|i| {
            let mut e = z.by_index(i).unwrap();
            let mut b = Vec::new();
            e.read_to_end(&mut b).unwrap();
            (e.name().unwrap().to_string(), b)
        })
        .collect()
}

fn zipped(files: &[(String, Vec<u8>)]) -> TempFile {
    let to = TempFile::new("tangents-bundle", "x.tgp");
    let mut z = zip::ZipWriter::new(std::fs::File::create(&*to).unwrap());
    for (n, b) in files {
        z.start_file(n.as_str(), zip::write::SimpleFileOptions::default()).unwrap();
        z.write_all(b).unwrap();
    }
    z.finish().unwrap();
    to
}

/// Everything in folder `d`, by path.
fn tree(d: &Path) -> Vec<std::path::PathBuf> {
    let mut out = Vec::new();
    for e in std::fs::read_dir(d).into_iter().flatten().flatten() {
        out.push(e.path());
        if e.path().is_dir() {
            out.extend(tree(&e.path()));
        }
    }
    out
}

/// What importing `files` says, after checking that a refusal leaves nothing behind.
fn taken(files: &[(String, Vec<u8>)]) -> Result<(Store, TempDir, Imported), String> {
    let dir = TempDir::new("tangents-bundle-to");
    let inside = dir.join("data");
    std::fs::create_dir_all(inside.join("projects")).unwrap();
    let store = Store::new(inside.clone());
    match import(&store, &zipped(files), &mut |_| true) {
        Ok(i) => Ok((store, dir, i)),
        Err(e) => {
            assert_eq!(tree(&dir), vec![inside.clone(), inside.join("projects")], "{e}: nothing left behind, nothing beside it");
            Err(e)
        }
    }
}

fn edit(files: &mut [(String, Vec<u8>)], name: &str, f: impl FnOnce(&mut Value)) {
    let (_, b) = files.iter_mut().find(|x| x.0 == name).unwrap_or_else(|| panic!("no {name}"));
    let mut v = serde_json::from_slice(b).unwrap();
    f(&mut v);
    *b = serde_json::to_vec(&v).unwrap();
}

#[test]
fn a_bundle_that_reaches_outside_or_is_not_whole_is_refused() {
    let good = files();
    assert_eq!(taken(&good).unwrap().2.name, "night drive");
    for name in ["../evil", "project/../../evil", "/tmp/evil", "project/Audio Files/../../../evil", "c:/evil", "project\\evil"] {
        let mut f = good.clone();
        f.push((name.into(), b"x".to_vec()));
        assert!(taken(&f).is_err(), "{name}");
    }
    // The same file twice, told apart by its case alone.
    let mut f = good.clone();
    f.push(("project/Audio Files/a.wav".into(), b"x".to_vec()));
    f.push(("project/Audio Files/A.wav".into(), b"y".to_vec()));
    assert!(taken(&f).unwrap_err().contains("twice"));
    // What is no part of a bundle is passed over.
    let mut f = good.clone();
    f.push(("__MACOSX/project/._x".into(), b"x".to_vec()));
    f.push(("project/lock".into(), b"x".to_vec()));
    let (store, _dir, i) = taken(&f).unwrap();
    assert!(!store.dir(&i.id).join("lock").exists());
    for gone in ["bundle.json", "project/tangents.json", "project/session.scraft"] {
        let f: Vec<_> = good.iter().filter(|x| x.0 != gone).cloned().collect();
        assert!(taken(&f).is_err(), "without {gone}");
    }
    let mut f = good.clone();
    edit(&mut f, "bundle.json", |v| v["format"] = json!(FORMAT + 1));
    assert!(taken(&f).unwrap_err().contains("newer"));
    let mut f = good.clone();
    edit(&mut f, "project/tangents.json", |v| v["version"] = json!(crate::model::project::VERSION + 1));
    assert!(taken(&f).unwrap_err().contains("newer"));
    // Cut short.
    let whole = zipped(&good);
    let bytes = std::fs::read(&*whole).unwrap();
    std::fs::write(&*whole, &bytes[..bytes.len() / 2]).unwrap();
    let dir = TempDir::new("tangents-bundle-to");
    assert!(import(&Store::new(dir.to_path_buf()), &whole, &mut |_| true).is_err());
}

#[test]
fn a_link_in_a_bundle_is_refused() {
    let to = TempFile::new("tangents-bundle", "x.tgp");
    let mut z = zip::ZipWriter::new(std::fs::File::create(&*to).unwrap());
    let how = zip::write::SimpleFileOptions::default();
    for (n, b) in files() {
        z.start_file(n, how).unwrap();
        z.write_all(&b).unwrap();
    }
    z.add_symlink("project/Audio Files/a.wav", "/etc/passwd", how).unwrap();
    z.finish().unwrap();
    let dir = TempDir::new("tangents-bundle-to");
    assert!(import(&Store::new(dir.to_path_buf()), &to, &mut |_| true).unwrap_err().contains("outside"));
}

/// Paths in its files lead nowhere but into the project.
#[test]
fn a_path_in_a_bundles_files_stays_in_the_project() {
    let mut f = files();
    let outside = ["/etc/passwd", "../../secret.wav", "C:\\secret.wav", "//host/share/x.wav", ".."];
    edit(&mut f, "project/session.scraft", |v| {
        v["sources"] = outside
            .iter()
            .enumerate()
            .map(|(i, p)| json!({"id": 900 + i, "name": "x", "path": p, "channels": 1, "frames": 10, "sample_rate": 48000, "format": "Wav"}))
            .collect();
        v["videos"] = json!([{"id": 950, "name": "v", "path": "/home/someone/film.mov"}]);
    });
    edit(&mut f, "project/tangents.json", |v| {
        v["chop"] = json!({"1000": {"file": "../../x.wav", "name": "x"}});
        v["todos"] = json!([{"id": 1, "text": "t", "shot": "../../x.png"}]);
        v["lineage"] = json!({"family": "a", "parent": "b", "parent_name": "c", "forked": 1});
    });
    let (store, _dir, i) = taken(&f).unwrap();
    let s = read_session(&store.session_path(&i.id)).unwrap();
    assert_eq!(s.sources.len(), outside.len());
    for x in &s.sources {
        let name = x.path.strip_prefix("Audio Files/").unwrap_or_else(|| panic!("{}", x.path));
        assert!(crate::kits::is_file_name(name), "{}", x.path);
    }
    assert!(s.videos.iter().all(|v| v.path == "film.mov"));
    let m = store.read(&i.id).unwrap();
    assert_eq!(m.chop["1000"].file, "x.wav");
    assert!(m.todos[0].shot.is_none() && m.lineage.is_none());
}

/// An object of a history with its name, as the bundle holds it.
fn object(v: &Value) -> (String, (String, Vec<u8>)) {
    let b = serde_json::to_vec(v).unwrap();
    let h = crate::history::hash_of(&b);
    let mut raw = vec![0];
    raw.extend(b);
    (h.clone(), (format!("project/History/objects/{}/{}", &h[..2], &h[2..]), raw))
}

#[test]
fn a_history_made_to_hurt_is_refused() {
    let good = files();
    // One object is not what its name says.
    let mut f = good.clone();
    let o = f.iter_mut().find(|x| x.0.starts_with("project/History/objects/")).unwrap();
    o.1 = vec![0, b'{', b'}'];
    assert!(taken(&f).is_err());
    // A state that doubles forty times over when followed; and one nested without end.
    for (levels, twice) in [(40, true), (3000, false)] {
        let mut f = good.clone();
        let (mut h, first) = object(&json!(["xxxxxxxxxxxxxxxx"]));
        f.push(first);
        for _ in 0..levels {
            let one = json!({"\u{0}n": h});
            let (next, o) = object(&if twice { json!([one, one]) } else { json!([one]) });
            f.push(o);
            h = next;
        }
        let log = f.iter_mut().find(|x| x.0 == "project/History/log").unwrap();
        let step = json!({"kind": "step", "id": "00", "parent": null, "time": "2027-01-01T00:00:00Z", "session": h, "tangents": h});
        log.1.extend(format!("{step}\n").into_bytes());
        let e = taken(&f).unwrap_err();
        assert!(e.contains("too large") || e.contains("too deep"), "{e}");
    }
    // Steps that are each other's parents: read, the circle cut.
    let mut f = good;
    let log = f.iter_mut().find(|x| x.0 == "project/History/log").unwrap();
    let text = String::from_utf8(log.1.clone()).unwrap();
    let mut step: Value = text.lines().map(|l| serde_json::from_str::<Value>(l).unwrap()).find(|v| v["kind"] == "step").unwrap();
    for (id, parent) in [("aa", "bb"), ("bb", "aa")] {
        (step["id"], step["parent"]) = (json!(id), json!(parent));
        log.1.extend(format!("{step}\n").into_bytes());
    }
    let (store, _dir, i) = taken(&f).unwrap();
    let h = crate::history::History::open(&store.dir(&i.id));
    assert!(h.read(|t| t.step("aa").is_some_and(|s| s.parent.is_none()) && t.parent("bb") == Some("aa")));
}

fn wav(bits: u16, frames: usize) -> Vec<u8> {
    let bytes = usize::from(bits / 8);
    let data: Vec<u8> = (0..frames * bytes).map(|i| 1 + (i % 100) as u8).collect();
    let mut b = b"RIFF\0\0\0\0WAVEfmt ".to_vec();
    b.extend(16u32.to_le_bytes());
    for x in [1u16, 1] {
        b.extend(x.to_le_bytes());
    }
    b.extend(48_000u32.to_le_bytes());
    b.extend((48_000 * bytes as u32).to_le_bytes());
    b.extend((bytes as u16).to_le_bytes());
    b.extend(bits.to_le_bytes());
    b.extend(b"data");
    b.extend((data.len() as u32).to_le_bytes());
    b.extend(data);
    // A chunk after the sound stays as it is.
    b.extend(b"note\x02\0\0\0hi");
    b
}

/// What is used of a file is the same to the bit, the rest silence, its length what it was.
#[test]
fn silence_takes_the_place_of_what_is_not_used() {
    let mut parts = Parts::default();
    parts.add(0.25, 0.5);
    parts.add(0.75, 0.8);
    // (Long enough for several blocks of reading.)
    for (bits, frames, zero) in [(8u16, 400_000usize, 128u8), (16, 300_000, 0), (24, 200_000, 0)] {
        let file = TempFile::new("tangents-bundle", "a.wav");
        let whole = wav(bits, frames);
        std::fs::write(&*file, &whole).unwrap();
        let mut out = Vec::new();
        assert!(!write(&file, &parts, &mut out, &mut |_| Ok(())).unwrap());
        assert_eq!(out.len(), whole.len());
        let bytes = usize::from(bits / 8);
        for (i, (a, b)) in out.iter().zip(&whole).enumerate() {
            let at = (i as f64 - 44.0) / (frames * bytes) as f64;
            let sound = (0.0..1.0).contains(&at);
            let used = (0.25..0.5).contains(&at) || (0.75..0.8).contains(&at);
            assert_eq!(*a, if !sound || used { *b } else { zero }, "{bits} bits, byte {i}");
        }
    }
}

/// A kind of file silence cannot be written into becomes a WAV when that is smaller.
#[test]
fn another_kind_of_file_is_rewritten_when_it_saves_space() {
    let n = 20_000u32;
    let mut b = b"FORM\0\0\0\0AIFFCOMM".to_vec();
    b.extend(18u32.to_be_bytes());
    b.extend(1u16.to_be_bytes());
    b.extend(n.to_be_bytes());
    b.extend(16u16.to_be_bytes());
    b.extend([0x40, 0x0e, 0xbb, 0x80, 0, 0, 0, 0, 0, 0]);
    b.extend(b"SSND");
    b.extend((n * 2 + 8).to_be_bytes());
    b.extend([0; 8]);
    b.extend((0..n).flat_map(|i| (1000 + (i % 500) as i16).to_be_bytes()));
    let size = b.len() as u32 - 8;
    b[4..8].copy_from_slice(&size.to_be_bytes());
    let file = TempFile::new("tangents-bundle", "a.aif");
    std::fs::write(&*file, &b).unwrap();
    for (to, rewritten) in [(0.1, true), (0.9, false)] {
        let mut parts = Parts::default();
        parts.add(0.0, to);
        let mut out = Vec::new();
        assert_eq!(write(&file, &parts, &mut out, &mut |_| Ok(())).unwrap(), rewritten);
        let (_, was) = craft_audio::decode(&b, Some("aif")).unwrap();
        let (_, is) = craft_audio::decode(&out, None).unwrap();
        assert_eq!(was.frames(), is.frames());
        let cut = (to * f64::from(n)) as usize;
        assert!(was.channels[0][..cut] == is.channels[0][..cut]);
        assert!(!rewritten || is.channels[0][cut..].iter().all(|x| *x == 0.0));
    }
}

/// Stopped on its way, neither leaves anything.
#[test]
fn stopping_leaves_nothing() {
    let f = zipped(&files());
    let dir = TempDir::new("tangents-bundle-to");
    let store = Store::new(dir.to_path_buf());
    let mut n = 0;
    let r = import(&store, &f, &mut |_| {
        n += 1;
        n < 4
    });
    assert!(r.is_err());
    assert_eq!(tree(&dir), vec![dir.join("projects")]);
    let m = crate::app::agent::new_project(&store, "x").unwrap();
    let to = dir.join("x.tgp");
    std::fs::write(&to, b"what was there").unwrap();
    assert!(export(&store, &m.id, &to, Options::default(), Vec::new(), &mut |_| false).is_err());
    assert_eq!(std::fs::read(&to).unwrap(), b"what was there");
    assert!(!dir.join("x.tgp.part").exists());
}
