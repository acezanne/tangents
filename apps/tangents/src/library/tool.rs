//! `tangents --library-index <dir>`: checks a library folder and writes its index (a preparation
//! step, run by hand after files are added; deterministic: the same files give the same bytes).
//!
//! Every file of the manifest must have the size and SHA-256 the manifest says, carry an allowed
//! licence, read with the room's MIDI reader and hold notes; a file that does not read or holds
//! none is dropped (manifest entry and file). Duplicates go too, the cleaner source kept: the same
//! bytes twice; a file of one source piece whose notes another file of the same piece already
//! holds (a part beside its score, the same part in other clefs); and a second source's file of a
//! catalogue number whose opening line and length agree with a file kept (the same movement
//! again; the cleaner source's files, distinct editions and arrangements, all stay). Then the
//! manifest is written again and `index.bin` beside it.

use super::notes::{self, Read};
use super::{Info, Manifest, Piece, encode_index, licence_allowed};
use sha2::{Digest, Sha256};
use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::process::ExitCode;

pub fn run(args: &[String]) -> ExitCode {
    let Some(dir) = args.first() else {
        eprintln!("usage: tangents --library-index <library folder>");
        return ExitCode::from(2);
    };
    match prepare(Path::new(dir)) {
        Ok(report) => {
            println!("{report}");
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("tangents --library-index: {e}");
            ExitCode::FAILURE
        }
    }
}

pub fn sha256_hex(bytes: &[u8]) -> String {
    Sha256::digest(bytes).iter().map(|b| format!("{b:02x}")).collect()
}

/// A file checked and read.
struct Checked {
    piece: Piece,
    read: Read,
}

fn prepare(dir: &Path) -> Result<String, String> {
    let text = std::fs::read_to_string(dir.join(super::MANIFEST)).map_err(|e| e.to_string())?;
    let m: Manifest = serde_json::from_str(&text).map_err(|e| e.to_string())?;
    let mut report = Vec::new();
    let mut ok: Vec<Checked> = Vec::new();
    for p in m.pieces {
        if !licence_allowed(&p.licence) {
            return Err(format!("{}: licence {} is not allowed", p.id, p.licence));
        }
        let bytes = std::fs::read(dir.join(&p.file)).map_err(|e| format!("{}: {e}", p.file))?;
        if bytes.len() as u64 != p.bytes || sha256_hex(&bytes) != p.sha256 {
            return Err(format!("{}: size or hash differs from the manifest", p.file));
        }
        match notes::read(&bytes) {
            Ok(read) => ok.push(Checked { piece: p, read }),
            Err(e) => report.push(format!("dropped (does not read: {e}): {} {}", p.id, p.file)),
        }
    }
    let drop = duplicates(&ok);
    let mut kept = Vec::new();
    for (k, c) in ok.into_iter().enumerate() {
        match drop.get(&k) {
            Some(why) => report.push(format!("dropped ({why}): {} {}", c.piece.id, c.piece.file)),
            None => kept.push(c),
        }
    }
    for line in report.iter().filter(|l| l.starts_with("dropped")) {
        let file = line.rsplit(' ').next().unwrap_or("");
        let _ = std::fs::remove_file(dir.join(file));
    }
    let pieces: Vec<Piece> = kept.iter().map(|c| c.piece.clone()).collect();
    let infos: Vec<Info> = kept.iter().map(|c| c.read.info()).collect();
    let json = serde_json::to_string_pretty(&Manifest { version: m.version, pieces: pieces.clone() }).map_err(|e| e.to_string())?;
    std::fs::write(dir.join(super::MANIFEST), json + "\n").map_err(|e| e.to_string())?;
    let index = encode_index(&pieces, &infos);
    std::fs::write(dir.join(super::INDEX), &index).map_err(|e| e.to_string())?;
    report.push(summary(&pieces, index.len()));
    Ok(report.join("\n"))
}

fn summary(pieces: &[Piece], index: usize) -> String {
    let mut by: Vec<((String, String), (usize, u64))> = Vec::new();
    for p in pieces {
        let key = (p.source.clone(), p.licence.clone());
        match by.iter_mut().find(|b| b.0 == key) {
            Some(b) => (b.1.0, b.1.1) = (b.1.0 + 1, b.1.1 + p.bytes),
            None => by.push((key, (1, p.bytes))),
        }
    }
    by.sort();
    let mut s: Vec<String> = by.iter().map(|((src, lic), (n, b))| format!("{src} · {lic} · {n} files · {b} bytes")).collect();
    s.push(format!("{} files, {} bytes of midi; index {} bytes", pieces.len(), pieces.iter().map(|p| p.bytes).sum::<u64>(), index));
    s.join("\n")
}

/// The files to drop as duplicates (by position), with why.
fn duplicates(files: &[Checked]) -> HashMap<usize, &'static str> {
    let mut drop: HashMap<usize, &'static str> = HashMap::new();
    // Better first: the cleaner source, the more viewed, the manifest's order.
    let mut order: Vec<usize> = (0..files.len()).collect();
    order.sort_by_key(|k| (files[*k].piece.priority, std::cmp::Reverse(files[*k].piece.views.unwrap_or(0)), *k));
    let mut hashes: HashSet<&str> = HashSet::new();
    for &k in &order {
        if !hashes.insert(files[k].piece.sha256.as_str()) {
            drop.insert(k, "the same bytes as another file");
        }
    }
    subsets(files, &mut drop);
    same_opening(files, &order, &mut drop);
    drop
}

/// Notes as (pitch, onset in 1/16 quarter).
fn note_set(r: &Read) -> HashSet<(u8, i64)> {
    let q = notes::ppq() / 16;
    r.notes.iter().map(|n| (n.pitch, n.tick / q.max(1))).collect()
}

/// Within one source piece (one page, several files): a file nine tenths of whose notes a larger
/// file of the same piece holds (a part beside its score, a part in other clefs).
fn subsets(files: &[Checked], drop: &mut HashMap<usize, &'static str>) {
    let mut groups: HashMap<&str, Vec<usize>> = HashMap::new();
    for (k, f) in files.iter().enumerate() {
        groups.entry(f.piece.url.as_str()).or_default().push(k);
    }
    let mut keys: Vec<&&str> = groups.keys().collect();
    keys.sort();
    for key in keys {
        let mut g = groups[*key].clone();
        if g.len() < 2 {
            continue;
        }
        g.sort_by_key(|k| (std::cmp::Reverse(files[*k].read.notes.len()), *k));
        let sets: Vec<HashSet<(u8, i64)>> = g.iter().map(|k| note_set(&files[*k].read)).collect();
        for a in 1..g.len() {
            if drop.contains_key(&g[a]) {
                continue;
            }
            let held = (0..a).filter(|b| !drop.contains_key(&g[*b])).any(|b| {
                let inside = sets[a].iter().filter(|n| sets[b].contains(n)).count();
                inside * 10 >= sets[a].len() * 9
            });
            if held {
                drop.insert(g[a], "its notes are in a larger file of the same piece");
            }
        }
    }
}

/// The top line's first intervals (up to 24).
fn opening(r: &Read) -> Vec<i32> {
    let mut line: Vec<u8> = Vec::new();
    let mut last: Option<i64> = None;
    for n in &r.notes {
        if last == Some(n.tick) {
            continue;
        }
        last = Some(n.tick);
        line.push(n.pitch);
        if line.len() > 24 {
            break;
        }
    }
    line.windows(2).map(|w| i32::from(w[1]) - i32::from(w[0])).collect()
}

/// Files of one catalogue number with the same opening and nearly as many notes: the same
/// movement twice; the better one kept (never one of the cleaner source's).
fn same_opening(files: &[Checked], order: &[usize], drop: &mut HashMap<usize, &'static str>) {
    let mut kept: Vec<(String, Vec<i32>, usize)> = Vec::new();
    for &k in order {
        if drop.contains_key(&k) {
            continue;
        }
        let f = &files[k];
        let cat = super::text::norm(f.piece.catalogue.as_deref().unwrap_or(""));
        let open = opening(&f.read);
        if cat.is_empty() || open.len() < 12 {
            continue;
        }
        // Across sources (and between a second source's own uploads): the cleaner source's
        // files, distinct editions and arrangements among them, all stay.
        if f.piece.priority == 0 {
            kept.push((cat, open, f.read.notes.len()));
            continue;
        }
        let n = f.read.notes.len();
        let same = kept.iter().any(|(c, o, m)| *c == cat && *o == open && n.min(*m) * 5 >= n.max(*m) * 4);
        if same {
            drop.insert(k, "the same movement as a file kept (same catalogue number, opening and length)");
        } else {
            kept.push((cat, open, n));
        }
    }
}
