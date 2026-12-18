use super::melody::{self, QueryNote};
use super::*;

/// The checkout's library, loaded once for every test (None when the checkout has none).
fn lib() -> Option<Arc<Library>> {
    static LIB: OnceLock<Option<Arc<Library>>> = OnceLock::new();
    LIB.get_or_init(|| {
        let d = Path::new(env!("CARGO_MANIFEST_DIR")).join("assets").join("library");
        d.join(MANIFEST).is_file().then(|| Arc::new(Library::load(&d).expect("the library loads")))
    })
    .clone()
}

macro_rules! need_lib {
    () => {
        match lib() {
            Some(l) => l,
            None => {
                eprintln!("no library in this checkout: skipped");
                return;
            }
        }
    };
}

#[test]
fn every_file_has_an_allowed_licence_its_hash_and_notes_and_the_index_is_current() {
    let l = need_lib!();
    let mut infos = Vec::new();
    for p in &l.pieces {
        assert!(licence_allowed(&p.licence), "{}: {}", p.id, p.licence);
        let bytes = std::fs::read(l.dir.join(&p.file)).unwrap();
        assert_eq!(bytes.len() as u64, p.bytes, "{}", p.id);
        assert_eq!(tool::sha256_hex(&bytes), p.sha256, "{}", p.id);
        let read = notes::read(&bytes).unwrap_or_else(|e| panic!("{}: {e}", p.id));
        assert!(!read.notes.is_empty());
        // The room's file drop reads it too.
        assert!(crate::app::piano_room::midi_play::Schedule::read(&bytes).is_ok(), "{}", p.id);
        infos.push(read.info());
    }
    let index = std::fs::read(l.dir.join(INDEX)).unwrap();
    assert!(encode_index(&l.pieces, &infos) == index, "index.bin is not what the files give: run `tangents --library-index`");
    let ids: HashSet<&str> = l.pieces.iter().map(|p| p.id.as_str()).collect();
    assert_eq!(ids.len(), l.pieces.len(), "ids are unique");
}

use std::collections::HashSet;

#[test]
fn only_the_allowed_sources_are_there_and_every_attribution_is_listed() {
    let l = need_lib!();
    let excluded = [
        "dcml",
        "bach_solo",
        "bach_en_fr_suites",
        "370",
        "humdrum",
        "craigsapp",
        "musedata",
        "jsbach.net",
        "michmer",
        "bachworks",
        "kern",
        "academic",
    ];
    for p in &l.pieces {
        assert!(["Mutopia", "PDMX"].contains(&p.source.as_str()), "{}: {}", p.id, p.source);
        let all = format!("{} {} {} {}", p.source, p.url, p.licence_name, p.file).to_lowercase();
        for x in excluded {
            assert!(!all.contains(x), "{}: names {x}", p.id);
        }
        assert!(p.file.starts_with(if p.source == "PDMX" { "pdmx/" } else { "mutopia/" }), "{}", p.file);
        assert!(!p.credit.is_empty());
    }
    let licences = std::fs::read_to_string(l.dir.join(LICENSES)).unwrap();
    for p in l.pieces.iter().filter(|p| p.licence.starts_with("cc-by")) {
        assert!(licences.contains(&p.file), "LICENSES.md lists {}", p.file);
    }
}

#[test]
fn words_find_catalogue_numbers_titles_and_composers_in_that_order() {
    let l = need_lib!();
    let first = |q: &str| l.text.search(q, 24).first().map(|k| &l.pieces[*k]).cloned().unwrap_or_else(|| panic!("nothing for {q}"));
    assert_eq!(norm_cat(&first("bwv 846")), "bwv 846");
    assert_eq!(norm_cat(&first("BWV846")), "bwv 846");
    assert_eq!(norm_cat(&first("846")), "bwv 846");
    assert_eq!(norm_cat(&first("op 27 no 2")), "op 27 no 2");
    assert_eq!(norm_cat(&first("op. 13")), "op 13");
    assert!(first("moonlight").title.contains("Moonlight"));
    assert!(first("pathetique").title.contains("Pathétique"));
    assert_eq!(first("beethoven").composer, "Ludwig van Beethoven");
    assert!(first("goldberg").collection.as_deref().unwrap_or("").contains("Goldberg"));
    // Every word must match: a composer with a number narrows to that number.
    let r = l.text.search("beethoven 13", 24);
    assert!(!r.is_empty() && r.iter().all(|k| l.pieces[*k].composer.contains("Beethoven")));
    // The cleaner source first among equals.
    let r = l.text.search("bwv 772", 24);
    assert_eq!(l.pieces[r[0]].source, "Mutopia");
    assert!(l.text.search("", 24).is_empty());
    assert!(l.text.search("zzzz qqqq", 24).is_empty());
}

fn norm_cat(p: &Piece) -> String {
    text::norm(p.catalogue.as_deref().unwrap_or(""))
}

#[test]
fn a_random_selection_is_never_empty_and_changes() {
    let a = text::random(1900, 8, 1);
    let b = text::random(1900, 8, 2);
    assert_eq!(a.len(), 8);
    assert_ne!(a, b);
    assert_eq!(a.iter().collect::<HashSet<_>>().len(), 8);
    assert_eq!(text::random(3, 8, 5).len(), 3);
    assert!(text::random(0, 8, 5).is_empty());
}

#[test]
fn words_are_normalised() {
    assert_eq!(text::norm("BWV846"), "bwv 846");
    assert_eq!(text::norm("Op. 27, No. 2"), "op 27 no 2");
    assert_eq!(text::norm("Sonata No. 8 “Pathétique”"), "sonata no 8 pathetique");
    assert_eq!(text::norm("C♯ minor"), "c sharp minor");
    assert_eq!(text::norm("Für Elise"), "fur elise");
}

#[test]
fn licences_are_allowed_only_from_the_open_set() {
    for ok in ["pd", "pdm", "cc0", "cc-by-3.0", "cc-by-sa-2.5", "cc-by-sa-4.0"] {
        assert!(licence_allowed(ok), "{ok}");
    }
    for no in ["cc-by-nc-sa-4.0", "cc-by-nc-4.0", "academic", "unclear", "sequencer", "cc-by-nd-4.0", ""] {
        assert!(!licence_allowed(no), "{no}");
    }
    assert_eq!(licence_mark("cc-by-sa-3.0"), "cc by-sa");
    assert_eq!(licence_mark("cc-by-3.0"), "cc by");
    assert_eq!(licence_mark("pdm"), "pd");
}

/// The notes of piece `k` from its `from`th melodic note on (its top line), `n` of them, onsets
/// in quarters.
fn incipit(l: &Library, k: usize, from: usize, n: usize) -> Vec<QueryNote> {
    let read = notes::read(&std::fs::read(l.path(k).unwrap()).unwrap()).unwrap();
    let mut line: Vec<QueryNote> = Vec::new();
    for x in &read.notes {
        if line.last().is_some_and(|l| (x.tick as f64 / notes::ppq() as f64 - l.t).abs() < 1e-6) {
            continue;
        }
        line.push(QueryNote { p: x.pitch, t: x.tick as f64 / notes::ppq() as f64 });
    }
    line.into_iter().skip(from).take(n).collect()
}

#[test]
fn a_known_incipit_finds_its_piece_first_transposed_too_and_where() {
    let l = need_lib!();
    let c = l.build_melodic();
    // Invention no. 1 in C (BWV 772), Mutopia: its first notes.
    let k = l.pieces.iter().position(|p| p.source == "Mutopia" && p.catalogue.as_deref() == Some("BWV 772")).expect("bwv 772 is there");
    let q = incipit(&l, k, 0, 8);
    let t0 = std::time::Instant::now();
    let hits = melody::search(&c, &q, &melody::Options::default());
    let took = t0.elapsed();
    assert!(!hits.is_empty());
    let top = &l.pieces[hits[0].work];
    assert_eq!(top.catalogue.as_deref(), Some("BWV 772"), "found {} {:?}", top.title, top.catalogue);
    assert!(hits[0].pitch > 0.99 && hits[0].t == 0);
    // At the start of the piece.
    assert!(l.infos[hits[0].work].place(c.tick_of(hits[0].first)) < 0.02);
    // A fifth up: the same piece, transposed.
    let up: Vec<QueryNote> = q.iter().map(|n| QueryNote { p: n.p + 7, ..*n }).collect();
    let hits = melody::search(&c, &up, &melody::Options::default());
    assert_eq!(l.pieces[hits[0].work].catalogue.as_deref(), Some("BWV 772"));
    assert_eq!(hits[0].t, -7);
    eprintln!("note search took {took:?} over {} notes", c.len());
}

#[test]
fn a_phrase_from_the_middle_is_found_where_it_is() {
    let l = need_lib!();
    let c = l.build_melodic();
    // The Pathétique's slow movement, its top voice some way in (as the matcher reads it).
    let k = l.find("mutopia-295").expect("op. 13's second movement");
    let s = (0..c.starts.len()).find(|s| c.streams[*s].work as usize == k && c.streams[*s].kind == melody::VOICE).unwrap();
    let from = c.starts[s] as usize + 40;
    let q: Vec<QueryNote> = (from..from + 10).map(|j| QueryNote { p: c.p[j], t: f64::from(c.t[j]) / melody::TICK as f64 }).collect();
    assert!(q.iter().all(|n| n.p > 0), "inside the stream");
    let hits = melody::search(&c, &q, &melody::Options::default());
    let found: Vec<String> = hits.iter().take(3).map(|h| format!("{} {:.3}", l.pieces[h.work].id, h.score)).collect();
    assert_eq!(hits[0].work, k, "{found:?}");
    let at = l.infos[k].place(c.tick_of(hits[0].first));
    assert!(at > 0.01 && at < 0.99, "{at}");
    assert!(hits[0].first >= from - 1 && hits[0].first <= from + 1 || hits[0].occurrences > 1, "where it is");
}
