//! A minimal SFZ reader: what a sample bank's `.sfz` says about its regions, enough for
//! tg-piano's high-resolution bank (`piano_hd`). Pure and tolerant: what it does not know it
//! skips, and nothing in a file makes it fail but having no region at all.
//!
//! Read: the headers `<control>`, `<global>`, `<group>`, `<region>` (a region takes its global's
//! and its group's opcodes, its own over theirs; a `<control>`'s `default_path` goes before
//! every sample); the opcodes `sample` (its value runs to the end of the line or the next
//! opcode, so names may hold spaces; `#` is part of a name, as in `D#1vL.flac`), `lokey`,
//! `hikey`, `key` (all three at once), `pitch_keycenter`, `lovel`, `hivel`, `loop_mode`,
//! `loop_start`, `loop_end`; keys as numbers or names (`c4` is 60, `c#4`/`db4` 61). Comments:
//! `//` to the end of the line, and `/* … */`. Every other header and opcode is skipped.

/// One region as read.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Region {
    /// The sample's path as written (relative to the `.sfz`), `\` turned into `/`.
    pub sample: String,
    pub lokey: u8,
    pub hikey: u8,
    pub key: u8,
    pub lovel: u8,
    pub hivel: u8,
    /// A loop that plays while the note sounds (`loop_continuous` or `loop_sustain` with its
    /// start and end).
    pub sustain_loop: Option<(u64, u64)>,
}

/// Opcodes in force: (name, value), later ones over earlier.
type Opcodes = Vec<(String, String)>;

fn get<'a>(layers: &[&'a Opcodes], name: &str) -> Option<&'a str> {
    layers.iter().rev().find_map(|l| l.iter().rev().find(|(n, _)| n == name).map(|(_, v)| v.as_str()))
}

/// A key: a number 0 … 127 or a name (`c4` 60, `a0` 21, `f#3`, `eb2`).
pub fn key(v: &str) -> Option<u8> {
    let v = v.trim();
    if let Ok(n) = v.parse::<i32>() {
        return u8::try_from(n).ok().filter(|n| *n <= 127);
    }
    let lower = v.to_ascii_lowercase();
    let mut chars = lower.chars();
    let base = match chars.next()? {
        'c' => 0,
        'd' => 2,
        'e' => 4,
        'f' => 5,
        'g' => 7,
        'a' => 9,
        'b' => 11,
        _ => return None,
    };
    let rest: String = chars.collect();
    let (shift, octave) = match rest.strip_prefix('#') {
        Some(o) => (1, o),
        None => match rest.strip_prefix('b').filter(|o| !o.is_empty()) {
            Some(o) => (-1, o),
            None => (0, rest.as_str()),
        },
    };
    let octave: i32 = octave.parse().ok()?;
    u8::try_from((octave + 1) * 12 + base + shift).ok().filter(|n| *n <= 127)
}

/// The text without its comments.
fn strip_comments(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    loop {
        let line = rest.find("//");
        let block = rest.find("/*");
        match (line, block) {
            (Some(l), b) if b.is_none_or(|b| l < b) => {
                out.push_str(&rest[..l]);
                rest = rest[l..].find('\n').map_or("", |n| &rest[l + n..]);
            }
            (_, Some(b)) => {
                out.push_str(&rest[..b]);
                rest = rest[b + 2..].find("*/").map_or("", |e| &rest[b + 2 + e + 2..]);
                out.push(' ');
            }
            _ => {
                out.push_str(rest);
                return out;
            }
        }
    }
}

/// Where in `s` (from `from`) the next opcode `name=` starts (a word of letters, digits and `_`
/// right before an `=`, after a blank), if any.
fn next_opcode(s: &str, from: usize) -> Option<usize> {
    let b = s.as_bytes();
    let mut i = from;
    while i < b.len() {
        if b[i].is_ascii_whitespace() {
            let start = i + 1;
            let mut j = start;
            while j < b.len() && (b[j].is_ascii_alphanumeric() || b[j] == b'_') {
                j += 1;
            }
            if j > start && b.get(j) == Some(&b'=') {
                return Some(start);
            }
        }
        i += 1;
    }
    None
}

/// The opcodes of one line (after its headers are taken out).
fn opcodes_of(line: &str, into: &mut Opcodes) {
    let mut rest = line.trim();
    while let Some(eq) = rest.find('=') {
        let name = rest[..eq].trim();
        let name = name.rsplit(char::is_whitespace).next().unwrap_or(name).to_string();
        let after = &rest[eq + 1..];
        let end = if name == "sample" {
            // To the line's end or the next opcode (names may hold spaces).
            next_opcode(after, 0).unwrap_or(after.len())
        } else {
            after.find(char::is_whitespace).unwrap_or(after.len())
        };
        let value = after[..end].trim().to_string();
        if !name.is_empty() {
            into.push((name, value));
        }
        rest = after[end..].trim_start();
    }
}

/// The regions of an SFZ text (none: the file says nothing usable).
pub fn read(text: &str) -> Vec<Region> {
    let text = strip_comments(text);
    let (mut control, mut global, mut group, mut region): (Opcodes, Opcodes, Opcodes, Option<Opcodes>) = Default::default();
    let mut header = String::new();
    let mut out = Vec::new();
    let finish = |r: &Opcodes, control: &Opcodes, global: &Opcodes, group: &Opcodes, out: &mut Vec<Region>| {
        if let Some(reg) = region_of(&[control, global, group, r]) {
            out.push(reg);
        }
    };
    for line in text.lines() {
        // A line may hold headers and opcodes: split it at each `<`.
        let mut first = true;
        for piece in line.split('<') {
            let (head, body) = if first {
                first = false;
                (None, piece)
            } else {
                match piece.find('>') {
                    Some(e) => (Some(piece[..e].trim().to_ascii_lowercase()), &piece[e + 1..]),
                    None => (None, piece),
                }
            };
            if let Some(h) = head {
                if let Some(r) = region.take() {
                    finish(&r, &control, &global, &group, &mut out);
                }
                match h.as_str() {
                    "region" => region = Some(Opcodes::new()),
                    "group" => group.clear(),
                    "global" => {
                        global.clear();
                        group.clear();
                    }
                    "control" => control.clear(),
                    _ => {}
                }
                header = h;
            }
            let into = match header.as_str() {
                "region" => region.as_mut(),
                "group" => Some(&mut group),
                "global" => Some(&mut global),
                "control" => Some(&mut control),
                _ => None,
            };
            if let Some(into) = into {
                opcodes_of(body, into);
            }
        }
    }
    if let Some(r) = region.take() {
        finish(&r, &control, &global, &group, &mut out);
    }
    out
}

fn region_of(layers: &[&Opcodes]) -> Option<Region> {
    let sample = get(layers, "sample")?.replace('\\', "/");
    let path = get(layers, "default_path").map(|p| p.replace('\\', "/")).unwrap_or_default();
    let num = |n: &str| get(layers, n).and_then(|v| v.trim().parse::<u64>().ok());
    let byte = |n: &str, or: u8| get(layers, n).and_then(|v| v.trim().parse::<u8>().ok()).map_or(or, |v| v.min(127));
    let k = |n: &str| get(layers, n).and_then(key);
    let both = k("key");
    let lokey = k("lokey").or(both).unwrap_or(0);
    let hikey = k("hikey").or(both).unwrap_or(127);
    let centre = k("pitch_keycenter").or(both).unwrap_or(60);
    let looping = matches!(get(layers, "loop_mode"), Some("loop_continuous" | "loop_sustain"));
    let sustain_loop = match (looping, num("loop_start"), num("loop_end")) {
        (true, Some(a), Some(b)) if b > a => Some((a, b)),
        _ => None,
    };
    Some(Region {
        sample: format!("{path}{sample}"),
        lokey: lokey.min(hikey),
        hikey: hikey.max(lokey),
        key: centre,
        lovel: byte("lovel", 0),
        hivel: byte("hivel", 127),
        sustain_loop,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const SYNTHETIC: &str = "//+ Name: test bank\n\
        <control> default_path=samples/ /* a block\n comment */\n\
        <global>\n ampeg_release=0.6\n width=100\n\
        <group>\n hivel=80\n loop_mode=loop_continuous\n\
        <region>\n lokey=21 hikey=22\n pitch_keycenter=21\n loop_start=100\n loop_end=900\n sample=A0vL.flac\n\
        <region> key=c#4 sample=D#1 soft take.flac fil_type=lpf_2p\n\
        <group> lovel=81 loop_mode=no_loop\n\
        <region> lokey=a0 hikey=b0 pitch_keycenter=22 loop_start=5 loop_end=50 sample=sub\\A0vH.flac // its comment\n\
        <curve> v000=0\n\
        <region> lokey=60 hikey=59\n";

    #[test]
    fn a_synthetic_sfz_reads_its_regions_with_what_they_inherit() {
        let r = read(SYNTHETIC);
        assert_eq!(r.len(), 3, "the region without a sample is left out: {r:?}");
        assert_eq!(
            r[0],
            Region { sample: "samples/A0vL.flac".into(), lokey: 21, hikey: 22, key: 21, lovel: 0, hivel: 80, sustain_loop: Some((100, 900)) }
        );
        assert_eq!(r[1].sample, "samples/D#1 soft take.flac", "a name with a # and spaces, to the next opcode");
        assert_eq!((r[1].lokey, r[1].hikey, r[1].key), (61, 61, 61), "key= sets all three");
        assert_eq!(r[1].sustain_loop, None, "looped group but no loop points");
        assert_eq!(r[2].sample, "samples/sub/A0vH.flac");
        assert_eq!((r[2].lokey, r[2].hikey, r[2].key, r[2].lovel, r[2].hivel), (21, 23, 22, 81, 127), "a new group forgets the old one's opcodes");
        assert_eq!(r[2].sustain_loop, None, "no_loop");
    }

    #[test]
    fn keys_read_as_numbers_and_names() {
        assert_eq!(key("60"), Some(60));
        assert_eq!(key("c4"), Some(60));
        assert_eq!(key("A0"), Some(21));
        assert_eq!(key("eb2"), Some(39));
        assert_eq!(key("f#3"), Some(54));
        assert_eq!(key("b"), None);
        assert_eq!(key("200"), None);
    }

    #[test]
    fn nonsense_reads_as_nothing_without_failing() {
        for t in ["", "<region>", "<<<>>>==", "sample=", "<region> sample", "/* open", "<region> lokey==3 sample=a.wav"] {
            let _ = read(t);
        }
        assert!(read("garbage text").is_empty());
    }
}
