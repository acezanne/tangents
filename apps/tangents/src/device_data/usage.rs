//! A device parameter's `usage`: what its values mean, as the files write it.
//!
//! Items are separated by `;` (some files use `, ` between items: an item starting with a value
//! after a comma is taken as a new one). An item is
//!
//! - `a~b: label`: a continuous range (a level, a time, "-24 semitones to +24 semitones");
//! - `a-b: label`: a range that means one thing ("0-63: Off");
//! - `n: label`: one value.
//!
//! Anything else (prose, a value missing) is kept as a note and given no value.

/// One item.
#[derive(Clone, Debug, PartialEq)]
pub enum Usage {
    /// `from..=to` all mean `label`; `continuous`: a sweep (`~`), not one setting (`-`).
    Range {
        from: u16,
        to: u16,
        label: String,
        continuous: bool,
    },
    Value {
        at: u16,
        label: String,
    },
    /// Words with no value.
    Note(String),
}

/// The items of `text`.
pub fn parse(text: &str) -> Vec<Usage> {
    let mut out = Vec::new();
    for part in text.split(';') {
        for item in split_commas(part) {
            let item = item.trim();
            if !item.is_empty() {
                out.push(item_of(item));
            }
        }
    }
    out
}

/// `part` split where a comma is followed by a value and a colon ("0: a, 1: b").
fn split_commas(part: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let mut start = 0;
    for (i, _) in part.match_indices(',') {
        if spec(&part[i + 1..]).is_some() {
            out.push(&part[start..i]);
            start = i + 1;
        }
    }
    out.push(&part[start..]);
    out
}

/// The value spec at the start of `s` and the rest after its colon: (from, to, continuous).
fn spec(s: &str) -> Option<((u16, u16, bool), &str)> {
    let s = s.trim_start();
    let (head, rest) = s.split_once(':')?;
    let head = head.trim();
    let num = |x: &str| x.trim().parse::<u16>().ok();
    if let Some(n) = num(head) {
        return Some(((n, n, false), rest));
    }
    for (sep, continuous) in [('~', true), ('-', false)] {
        if let Some((a, b)) = head.split_once(sep)
            && let (Some(a), Some(b)) = (num(a), num(b))
        {
            return Some(((a.min(b), a.max(b), continuous), rest));
        }
    }
    None
}

fn item_of(item: &str) -> Usage {
    match spec(item) {
        Some(((a, b, _), rest)) if a == b => Usage::Value { at: a, label: rest.trim().to_string() },
        Some(((from, to, continuous), rest)) => Usage::Range { from, to, label: rest.trim().to_string(), continuous },
        None => Usage::Note(item.to_string()),
    }
}

/// Whether the items name settings (a switch, a mode list): every item one value or a range
/// that means one thing, at least two of them. Such a parameter moves in steps.
pub fn is_discrete(items: &[Usage]) -> bool {
    let set = items.iter().filter(|u| !matches!(u, Usage::Note(_))).count();
    set >= 2 && items.iter().all(|u| matches!(u, Usage::Value { .. } | Usage::Range { continuous: false, .. } | Usage::Note(_)))
}

/// The words for raw value `v`: the item it falls in (a sweep says where it is in it).
pub fn label(items: &[Usage], v: u16) -> Option<String> {
    items.iter().find_map(|u| match u {
        Usage::Value { at, label } if *at == v => Some(label.clone()),
        Usage::Range { from, to, label, continuous: false } if (*from..=*to).contains(&v) => Some(label.clone()),
        Usage::Range { from, to, label, continuous: true } if (*from..=*to).contains(&v) => Some(sweep(label, *from, *to, v)),
        _ => None,
    })
}

/// Where `v` is in a sweep "low to high": its share of the way, with the words.
fn sweep(label: &str, from: u16, to: u16, v: u16) -> String {
    if to <= from {
        return label.to_string();
    }
    let pct = (f32::from(v - from) / f32::from(to - from) * 100.0).round();
    format!("{label} · {pct:.0}%")
}

/// The stops of a stepped parameter: each setting's first value and its words.
pub fn steps(items: &[Usage]) -> Vec<(u16, String)> {
    let mut out: Vec<(u16, String)> = items
        .iter()
        .filter_map(|u| match u {
            Usage::Value { at, label } => Some((*at, label.clone())),
            Usage::Range { from, label, continuous: false, .. } => Some((*from, label.clone())),
            _ => None,
        })
        .collect();
    out.sort_by_key(|s| s.0);
    out.dedup_by_key(|s| s.0);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_three_forms_commas_and_prose() {
        let u = parse("0~63: -96dB to <0dB; 64: 0dB; 65~127: >0dB to +12dB");
        assert_eq!(u.len(), 3);
        assert_eq!(u[1], Usage::Value { at: 64, label: "0dB".into() });
        assert!(matches!(&u[0], Usage::Range { from: 0, to: 63, continuous: true, .. }));
        assert!(!is_discrete(&u));
        assert_eq!(label(&u, 64).as_deref(), Some("0dB"));
        assert_eq!(label(&u, 96).as_deref(), Some(">0dB to +12dB · 50%"));
        let sw = parse("0-63: Off; 64-127: On");
        assert!(is_discrete(&sw));
        assert_eq!(steps(&sw), vec![(0, "Off".into()), (64, "On".into())]);
        assert_eq!(label(&sw, 100).as_deref(), Some("On"));
        // Commas between items; a comma inside a label stays.
        let c = parse("0: CC values are doubled, 1: unchanged, 2: 128 added, 3: as a matrix (0-15), if possible");
        assert_eq!(c.len(), 4);
        assert_eq!(c[3], Usage::Value { at: 3, label: "as a matrix (0-15), if possible".into() });
        // Prose and broken items: kept, no value.
        let p = parse("see the manual; 5~: half; x-y: z; 12 : twelve");
        assert_eq!(p[0], Usage::Note("see the manual".into()));
        assert!(matches!(p[1], Usage::Note(_)) && matches!(p[2], Usage::Note(_)));
        assert_eq!(p[3], Usage::Value { at: 12, label: "twelve".into() });
        assert!(parse("").is_empty() && !is_discrete(&parse("0: only")));
        // Reversed ends read the right way round.
        assert!(matches!(parse("127-0: all")[0], Usage::Range { from: 0, to: 127, .. }));
    }
}
