//! What each piece of a pattern's text is, line by line, for the editor's colours. It reads the
//! surface only (it never fails): code outside strings, mini-notation inside them, or the whole
//! text when it is bare mini-notation.

use super::code::is_code;
use std::ops::Range;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// Numbers, note and drum names.
    Value,
    /// `x`: the drawn shape.
    X,
    Rest,
    /// `* / ! @ ? : _ . |` in mini-notation; `. => + - * /` in code.
    Op,
    /// `[ ] < > ( ) ,`.
    Bracket,
    /// A string's quotes.
    Quote,
    /// A function's name.
    Func,
    /// Other names (a lambda's parameter).
    Name,
    Comment,
}

/// Where a line starts: whether the text is code (unknown before its first word), and the
/// quote of a string still open (a backtick string can span lines).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct State {
    pub code: Option<bool>,
    pub quote: Option<u8>,
}

/// The pieces of `line` (byte ranges within it) starting in `state`, and the state after it.
/// `rest` is the text from this line on (to tell code from mini-notation on the first word).
pub fn line(line: &str, rest: &str, state: State) -> (Vec<(Range<usize>, Kind)>, State) {
    let s = line.as_bytes();
    let mut out = Vec::new();
    let mut st = state;
    let mut i = 0;
    while i < s.len() {
        let c = s[i];
        if c.is_ascii_whitespace() {
            i += 1;
            continue;
        }
        if st.code.is_none() {
            if line[i..].starts_with("//") {
                out.push((i..s.len(), Kind::Comment));
                break;
            }
            st.code = Some(is_code(rest.get(i..).unwrap_or("")));
        }
        let code = st.code == Some(true);
        let in_mini = !code || st.quote.is_some();
        // Strings open and close in code.
        if code && matches!(c, b'"' | b'\'' | b'`') && st.quote.is_none_or(|q| q == c) {
            st.quote = if st.quote.is_some() { None } else { Some(c) };
            out.push((i..i + 1, Kind::Quote));
            i += 1;
            continue;
        }
        if code && !in_mini && line[i..].starts_with("//") {
            out.push((i..s.len(), Kind::Comment));
            break;
        }
        let from = i;
        if c.is_ascii_digit()
            || (c == b'.' && s.get(i + 1).is_some_and(u8::is_ascii_digit))
            || (in_mini && c == b'-' && s.get(i + 1).is_some_and(|d| d.is_ascii_digit()))
        {
            i += 1;
            while i < s.len() && (s[i].is_ascii_digit() || (s[i] == b'.' && s.get(i + 1).is_some_and(u8::is_ascii_digit))) {
                i += 1;
            }
            out.push((from..i, Kind::Value));
            continue;
        }
        if c.is_ascii_alphabetic() || (code && c == b'_' && !in_mini) {
            while i < s.len() && (s[i].is_ascii_alphanumeric() || s[i] == b'#' || (!in_mini && s[i] == b'_')) {
                i += 1;
            }
            let word = &line[from..i];
            let kind = if word == "x" && (in_mini || !next_is(line, i, b'=')) {
                Kind::X
            } else if in_mini {
                Kind::Value
            } else if next_is(line, i, b'(') || prev_is(line, from, b'.') {
                Kind::Func
            } else {
                Kind::Name
            };
            out.push((from..i, kind));
            continue;
        }
        let kind = match c {
            b'~' => Kind::Rest,
            b'-' if in_mini => Kind::Rest,
            b'[' | b']' | b'<' | b'>' | b'(' | b')' | b',' | b'{' | b'}' => Kind::Bracket,
            b'=' if s.get(i + 1) == Some(&b'>') => {
                out.push((i..i + 2, Kind::Op));
                i += 2;
                continue;
            }
            _ => Kind::Op,
        };
        let len = line[i..].chars().next().map_or(1, char::len_utf8);
        out.push((i..i + len, kind));
        i += len;
    }
    (out, st)
}

fn next_is(line: &str, i: usize, c: u8) -> bool {
    line[i..].trim_start().as_bytes().first() == Some(&c)
}

fn prev_is(line: &str, i: usize, c: u8) -> bool {
    line[..i].trim_end().as_bytes().last() == Some(&c)
}

#[cfg(test)]
mod tests {
    use super::{Kind, State, line};

    fn kinds(text: &str) -> Vec<(String, Kind)> {
        let (spans, _) = line(text, text, State::default());
        spans.into_iter().map(|(r, k)| (text[r].to_string(), k)).collect()
    }

    #[test]
    fn code_and_mini_notation_are_told_apart() {
        let k = kinds("note(\"0 ~ x\").fast(2)");
        let want = [
            ("note", Kind::Func),
            ("(", Kind::Bracket),
            ("\"", Kind::Quote),
            ("0", Kind::Value),
            ("~", Kind::Rest),
            ("x", Kind::X),
            ("\"", Kind::Quote),
            (")", Kind::Bracket),
            (".", Kind::Op),
            ("fast", Kind::Func),
            ("(", Kind::Bracket),
            ("2", Kind::Value),
            (")", Kind::Bracket),
        ];
        assert_eq!(k, want.iter().map(|(s, k)| (s.to_string(), *k)).collect::<Vec<_>>());
        let k = kinds("x(3,8) bd*2 -1 -");
        assert_eq!(k[0], ("x".into(), Kind::X));
        assert!(k.contains(&("*".into(), Kind::Op)) && k.contains(&("-1".into(), Kind::Value)) && k.contains(&("-".into(), Kind::Rest)));
        let k = kinds("n(\"0\").every(2, p => p.rev()) // later");
        assert!(k.contains(&("p".into(), Kind::Name)) && k.contains(&("=>".into(), Kind::Op)) && k.contains(&("// later".into(), Kind::Comment)));
        // A string left open goes on to the next line.
        let (_, st) = line("n(`0 1", "n(`0 1\n2`)", State::default());
        assert_eq!(st.quote, Some(b'`'));
        let (spans, st) = line("2`)", "2`)", st);
        assert_eq!((spans[0].1, spans[1].1, st.quote), (Kind::Value, Kind::Quote, None));
    }
}
