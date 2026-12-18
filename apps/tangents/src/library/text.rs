//! Search by words: each piece's composer, title, catalogue number, movement, collection, key and
//! instrumentation, as lowercase words without accents or punctuation. Every word of a query must
//! begin a word of the piece (a number must equal one); a catalogue number typed whole comes
//! first ("bwv 846", "846", "op 27 no 2"), then a title begun, then the rest by how well their
//! words match; equals go cleaner source first, then in the manifest's order.

use super::Piece;

/// `s` lowercase, accents and punctuation gone, letters and digits apart ("BWV846" → "bwv 846",
/// "Op. 27, No. 2" → "op 27 no 2", "C♯" → "c sharp").
pub fn norm(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut last: Option<char> = None;
    let push = |out: &mut String, c: char, last: &mut Option<char>| {
        let space = c == ' ';
        if space && (out.is_empty() || out.ends_with(' ')) {
            return;
        }
        // Letters and digits apart.
        if let Some(l) = *last
            && !space
            && l != ' '
            && (l.is_ascii_digit() != c.is_ascii_digit())
            && !out.ends_with(' ')
        {
            out.push(' ');
        }
        out.push(c);
        *last = Some(c);
    };
    for ch in s.chars().flat_map(char::to_lowercase) {
        match ch {
            '#' | '♯' => {
                push(&mut out, ' ', &mut last);
                for c in "sharp".chars() {
                    push(&mut out, c, &mut last);
                }
            }
            '♭' => {
                push(&mut out, ' ', &mut last);
                for c in "flat".chars() {
                    push(&mut out, c, &mut last);
                }
            }
            'ß' => {
                push(&mut out, 's', &mut last);
                push(&mut out, 's', &mut last);
            }
            c if c.is_ascii_alphanumeric() => push(&mut out, c, &mut last),
            c => match plain(c) {
                Some(p) => push(&mut out, p, &mut last),
                None => push(&mut out, ' ', &mut last),
            },
        }
    }
    out.trim_end().to_string()
}

/// A letter's plain form (accents dropped); None for anything else.
fn plain(c: char) -> Option<char> {
    const MAP: [(&str, char); 7] = [("áàâäãåā", 'a'), ("éèêëē", 'e'), ("íìîïī", 'i'), ("óòôöõøō", 'o'), ("úùûüū", 'u'), ("ç", 'c'), ("ñ", 'n')];
    MAP.iter().find(|(from, _)| from.contains(c)).map(|m| m.1)
}

/// A piece's words.
#[derive(Debug, Clone, Default)]
struct Record {
    words: Vec<String>,
    title: String,
    /// The catalogue number whole, without its prefix ("846", "27 no 2"), and its numbers alone
    /// ("27 2").
    cat: String,
    cat_bare: String,
    cat_nums: String,
}

#[derive(Debug, Clone, Default)]
pub struct Index {
    records: Vec<Record>,
    priority: Vec<u8>,
}

impl Index {
    pub fn new(pieces: &[Piece]) -> Index {
        Index { records: pieces.iter().map(record).collect(), priority: pieces.iter().map(|p| p.priority).collect() }
    }

    /// The pieces matching `query`, best first, at most `limit` (none for an empty query).
    pub fn search(&self, query: &str, limit: usize) -> Vec<usize> {
        let q = norm(query);
        if q.is_empty() {
            return Vec::new();
        }
        let toks: Vec<&str> = q.split(' ').collect();
        let mut hits: Vec<(u32, u8, usize)> =
            self.records.iter().enumerate().filter_map(|(k, r)| r.score(&q, &toks).map(|s| (s, self.priority[k], k))).collect();
        hits.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)).then(a.2.cmp(&b.2)));
        hits.into_iter().take(limit).map(|h| h.2).collect()
    }
}

fn record(p: &Piece) -> Record {
    let mut text = vec![p.composer.clone(), p.title.clone()];
    text.extend([&p.catalogue, &p.movement, &p.collection, &p.key, &p.kind].into_iter().flatten().cloned());
    // A few well-known names the metadata spells out otherwise.
    if p.collection.as_deref().is_some_and(|c| c.contains("Well-Tempered")) {
        text.push("wtc".into());
    }
    let mut words: Vec<String> = Vec::new();
    for t in &text {
        for w in norm(t).split(' ').filter(|w| !w.is_empty()) {
            if !words.iter().any(|x| x == w) {
                words.push(w.to_string());
            }
        }
    }
    let cat = norm(p.catalogue.as_deref().unwrap_or(""));
    let bare = cat.split(' ').skip_while(|w| !w.starts_with(|c: char| c.is_ascii_digit())).collect::<Vec<_>>().join(" ");
    let nums = cat.split(' ').filter(|w| w.starts_with(|c: char| c.is_ascii_digit())).collect::<Vec<_>>().join(" ");
    Record { words, title: norm(&p.title), cat, cat_bare: bare, cat_nums: nums }
}

impl Record {
    /// How well the piece answers (None: it does not).
    fn score(&self, q: &str, toks: &[&str]) -> Option<u32> {
        if !self.cat.is_empty() && (q == self.cat || q == self.cat_bare || q == self.cat_nums) {
            return Some(1000);
        }
        if !self.cat.is_empty() && self.cat.starts_with(q) && self.cat[q.len()..].starts_with(' ') {
            return Some(600);
        }
        if self.title.starts_with(q) {
            return Some(400 + if self.title.len() == q.len() { 20 } else { 0 });
        }
        let mut s = 100;
        for t in toks {
            let numeric = t.starts_with(|c: char| c.is_ascii_digit());
            let exact = self.words.iter().any(|w| w == t);
            let prefix = !numeric && self.words.iter().any(|w| w.starts_with(t));
            if !exact && !prefix {
                return None;
            }
            s += if exact { 10 } else { 6 };
            if self.title.split(' ').any(|w| w.starts_with(t)) {
                s += 3;
            }
        }
        // The catalogue number among the words ("bach 846").
        if toks.iter().any(|t| *t == self.cat_bare || *t == self.cat_nums) && !self.cat_bare.is_empty() {
            s += 200;
        }
        Some(s)
    }
}

/// `n` pieces of `count` at random from `seed` (distinct, fewer when there are fewer).
pub fn random(count: usize, n: usize, seed: u64) -> Vec<usize> {
    let mut x = seed | 1;
    let mut out = Vec::new();
    let mut tries = 0;
    while out.len() < n.min(count) && tries < 10_000 {
        // xorshift64*
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        let r = x.wrapping_mul(0x2545_F491_4F6C_DD1D);
        let k = (r % count as u64) as usize;
        if !out.contains(&k) {
            out.push(k);
        }
        tries += 1;
    }
    out
}
