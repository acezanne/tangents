//! The mini-notation parser: the text of a pattern string (`"0 2 [4 5] ~"`, `"bd*2 [~ sn]"`,
//! `"x(3,8)"`) to a tree. It only parses: what a word means (a degree, a note, a drum) is
//! decided when the tree is turned into a pattern (`lower`).
//!
//! Supported: sequences and `[ ]` groups, `.` to split a sequence into groups, `~` and `-`
//! rests, `,` stacks, `|` random choice, `< >` one step a cycle, `*` and `/` speed (by a number
//! or a group), `!` replicate (`a!3`, or a lone `!` repeating the step before), `@` and `_`
//! elongation, `?` random drop (`?0.3` for a chance), `(k,n,rotation)` Euclid rhythms, and
//! `:` sample numbers (read past). Written from the notation's documentation only.

use super::Error;
use super::time::Rat;
use std::ops::Range;

/// A parsed pattern string.
#[derive(Clone, Debug, PartialEq)]
pub enum Mini {
    /// A word or number, and where it is in the whole text.
    Atom {
        text: String,
        at: Range<usize>,
    },
    Rest,
    /// Steps one after another in a cycle, each with its weight.
    Seq(Vec<(Mini, Rat)>),
    Stack(Vec<Mini>),
    /// One step a cycle, in turn.
    Alt(Vec<(Mini, Rat)>),
    /// One of these each cycle, at random; the seed.
    Choice(Vec<Mini>, u64),
    Fast(Box<Mini>, Box<Mini>),
    Slow(Box<Mini>, Box<Mini>),
    /// Dropped with this chance; the seed.
    Degrade(Box<Mini>, f64, u64),
    Euclid {
        pat: Box<Mini>,
        k: Box<Mini>,
        n: Box<Mini>,
        r: Option<Box<Mini>>,
    },
}

/// Parses `src`, which starts at byte `base` of the whole text (positions in errors and atoms
/// are in the whole text).
pub fn parse(src: &str, base: usize) -> Result<Mini, Error> {
    let mut p = Parser { s: src.as_bytes(), src, i: 0, base };
    let m = p.layers(None)?;
    p.space();
    if p.i < p.s.len() {
        return Err(p.unexpected());
    }
    Ok(m)
}

struct Parser<'a> {
    s: &'a [u8],
    src: &'a str,
    i: usize,
    base: usize,
}

/// How a group's layers combine.
#[derive(Clone, Copy, PartialEq)]
enum Sep {
    None,
    Stack,
    Choice,
}

fn closer(open: u8) -> u8 {
    match open {
        b'[' => b']',
        b'<' => b'>',
        _ => b')',
    }
}

impl Parser<'_> {
    fn peek(&self) -> Option<u8> {
        self.s.get(self.i).copied()
    }

    fn peek_at(&self, k: usize) -> Option<u8> {
        self.s.get(self.i + k).copied()
    }

    fn space(&mut self) {
        while self.peek().is_some_and(|c| c.is_ascii_whitespace()) {
            self.i += 1;
        }
    }

    fn err(&self, from: usize, to: usize, msg: impl Into<String>) -> Error {
        Error { at: self.base + from..self.base + to.max(from + 1), msg: msg.into() }
    }

    /// The character here, for messages.
    fn here(&self) -> String {
        self.src.get(self.i..).and_then(|r| r.chars().next()).map_or_else(|| "the end".into(), |c| format!("'{c}'"))
    }

    fn unexpected(&self) -> Error {
        let len = self.src.get(self.i..).and_then(|r| r.chars().next()).map_or(1, char::len_utf8);
        match self.peek() {
            Some(b'{' | b'}') => self.err(self.i, self.i + 1, "{ } polymeter is not supported yet"),
            Some(b'"' | b'\'' | b'`') => self.err(self.i, self.i + 1, "a quote inside a pattern string"),
            _ => self.err(self.i, self.i + len, format!("unexpected {}", self.here())),
        }
    }

    /// Layers separated by `,` (a stack) or `|` (a random choice), up to `end`.
    fn layers(&mut self, end: Option<(u8, usize)>) -> Result<Mini, Error> {
        let (layers, sep, seed) = self.layer_list(end)?;
        let mut seqs: Vec<Mini> = layers.into_iter().map(seq_of).collect();
        Ok(match sep {
            Sep::None => seqs.pop().unwrap_or(Mini::Rest),
            Sep::Stack => Mini::Stack(seqs),
            Sep::Choice => Mini::Choice(seqs, seed),
        })
    }

    fn layer_list(&mut self, end: Option<(u8, usize)>) -> Result<(Vec<Vec<(Mini, Rat)>>, Sep, u64), Error> {
        let mut layers = vec![self.steps()?];
        let mut sep = Sep::None;
        let mut seed = 0;
        loop {
            self.space();
            match (self.peek(), end) {
                (None, None) => break,
                (None, Some((open, at))) => {
                    return Err(self.err(at, at + 1, format!("missing '{}' for this '{}'", closer(open) as char, open as char)));
                }
                (Some(c), Some((open, _))) if c == closer(open) => {
                    self.i += 1;
                    break;
                }
                (Some(c @ (b',' | b'|')), _) => {
                    let this = if c == b',' { Sep::Stack } else { Sep::Choice };
                    if sep != Sep::None && sep != this {
                        return Err(self.err(self.i, self.i + 1, "use [ ] to mix ',' and '|'"));
                    }
                    sep = this;
                    seed = (self.base + self.i) as u64;
                    self.i += 1;
                    layers.push(self.steps()?);
                }
                _ => return Err(self.unexpected()),
            }
        }
        Ok((layers, sep, seed))
    }

    /// One sequence's steps (split into groups by `.`), up to a separator or closer.
    fn steps(&mut self) -> Result<Vec<(Mini, Rat)>, Error> {
        let mut feet: Vec<Vec<(Mini, Rat)>> = Vec::new();
        let mut steps: Vec<(Mini, Rat)> = Vec::new();
        loop {
            self.space();
            let at = self.i;
            match self.peek() {
                None | Some(b',' | b'|' | b']' | b'>' | b')' | b'}') => break,
                Some(b'_') => {
                    self.i += 1;
                    let last = steps.last_mut().ok_or_else(|| self.err(at, at + 1, "nothing to stretch before '_'"))?;
                    last.1 = last.1 + Rat::ONE;
                }
                Some(b'!') => {
                    self.i += 1;
                    let last = steps.last().cloned().ok_or_else(|| self.err(at, at + 1, "nothing to repeat before '!'"))?;
                    let n = self.count()?.unwrap_or(2);
                    for _ in 1..n {
                        steps.push(last.clone());
                    }
                }
                Some(b'.') if !self.peek_at(1).is_some_and(|c| c.is_ascii_digit()) => {
                    self.i += 1;
                    feet.push(std::mem::take(&mut steps));
                }
                Some(_) => {
                    let (m, weight, reps) = self.term()?;
                    for _ in 0..reps {
                        steps.push((m.clone(), weight));
                    }
                }
            }
        }
        if feet.is_empty() {
            return Ok(steps);
        }
        feet.push(steps);
        Ok(feet.into_iter().filter(|f| !f.is_empty()).map(|f| (seq_of(f), Rat::ONE)).collect())
    }

    /// A step and its modifiers: (the step, its weight, how many times it is there).
    fn term(&mut self) -> Result<(Mini, Rat, usize), Error> {
        let mut m = self.operand()?;
        let mut weight = Rat::ONE;
        let mut reps = 1;
        loop {
            let at = self.i;
            match self.peek() {
                Some(b'*') => {
                    self.i += 1;
                    m = Mini::Fast(Box::new(m), Box::new(self.factor(at)?));
                }
                Some(b'/') => {
                    self.i += 1;
                    m = Mini::Slow(Box::new(m), Box::new(self.factor(at)?));
                }
                Some(b'!') if self.peek_at(1).is_some_and(|c| c.is_ascii_digit()) => {
                    self.i += 1;
                    reps = self.count()?.unwrap_or(2);
                }
                Some(b'!') => {
                    self.i += 1;
                    reps += 1;
                }
                Some(b'@') => {
                    self.i += 1;
                    let w = self.number().ok_or_else(|| self.err(at, at + 1, "a number after '@'"))?;
                    if w <= 0.0 {
                        return Err(self.err(at, self.i, "a weight must be above 0"));
                    }
                    weight = Rat::from_f64(w);
                }
                Some(b'?') => {
                    self.i += 1;
                    let amount = self.number().unwrap_or(0.5);
                    m = Mini::Degrade(Box::new(m), amount.clamp(0.0, 1.0), (self.base + at) as u64);
                }
                Some(b':') => {
                    // A sample number (bd:3): the word keeps it (a drum's variation; see `lower`).
                    self.i += 1;
                    let from = self.i;
                    while self.peek().is_some_and(|c| c.is_ascii_alphanumeric()) {
                        self.i += 1;
                    }
                    if self.i == from {
                        return Err(self.err(at, at + 1, "a number after ':'"));
                    }
                    if let Mini::Atom { text, at: span } = &mut m {
                        text.push(':');
                        text.push_str(&self.src[from..self.i]);
                        span.end = self.base + self.i;
                    }
                }
                Some(b'(') => {
                    self.i += 1;
                    m = self.euclid(m, at)?;
                }
                _ => break,
            }
        }
        Ok((m, weight, reps))
    }

    /// `(k, n)` or `(k, n, rotation)` after a step, each part a sequence of its own.
    fn euclid(&mut self, pat: Mini, open: usize) -> Result<Mini, Error> {
        let mut args = Vec::new();
        loop {
            let steps = self.steps()?;
            self.space();
            if steps.is_empty() {
                return Err(self.err(open, self.i, "euclid needs (beats, steps) or (beats, steps, rotation)"));
            }
            args.push(seq_of(steps));
            match self.peek() {
                Some(b',') => self.i += 1,
                Some(b')') => {
                    self.i += 1;
                    break;
                }
                None => return Err(self.err(open, open + 1, "missing ')' for this '('")),
                _ => return Err(self.unexpected()),
            }
        }
        if !(2..=3).contains(&args.len()) {
            return Err(self.err(open, self.i, "euclid needs (beats, steps) or (beats, steps, rotation)"));
        }
        let mut it = args.into_iter();
        let (k, n, r) = (it.next(), it.next(), it.next());
        match (k, n) {
            (Some(k), Some(n)) => Ok(Mini::Euclid { pat: Box::new(pat), k: Box::new(k), n: Box::new(n), r: r.map(Box::new) }),
            _ => Err(self.err(open, self.i, "euclid needs (beats, steps)")),
        }
    }

    /// What `*` or `/` takes: a number or a group.
    fn factor(&mut self, op: usize) -> Result<Mini, Error> {
        match self.peek() {
            Some(b'[' | b'<') => self.operand(),
            Some(c) if c.is_ascii_digit() || c == b'.' => {
                let from = self.i;
                self.number().ok_or_else(|| self.err(op, op + 1, "a number after this"))?;
                Ok(Mini::Atom { text: self.src[from..self.i].to_string(), at: self.base + from..self.base + self.i })
            }
            _ => Err(self.err(op, op + 1, format!("a number or a group after '{}'", self.s[op] as char))),
        }
    }

    /// A word, number, rest or group.
    fn operand(&mut self) -> Result<Mini, Error> {
        let at = self.i;
        match self.peek() {
            Some(open @ (b'[' | b'<')) => {
                self.i += 1;
                let (layers, sep, seed) = self.layer_list(Some((open, at)))?;
                if open == b'[' {
                    let mut seqs: Vec<Mini> = layers.into_iter().map(seq_of).collect();
                    return Ok(match sep {
                        Sep::None => seqs.pop().unwrap_or(Mini::Rest),
                        Sep::Stack => Mini::Stack(seqs),
                        Sep::Choice => Mini::Choice(seqs, seed),
                    });
                }
                let mut alts: Vec<Mini> = layers.into_iter().map(Mini::Alt).collect();
                Ok(match sep {
                    Sep::None => alts.pop().unwrap_or(Mini::Rest),
                    Sep::Stack => Mini::Stack(alts),
                    Sep::Choice => Mini::Choice(alts, seed),
                })
            }
            Some(b'~') => {
                self.i += 1;
                Ok(Mini::Rest)
            }
            Some(b'-') if !self.peek_at(1).is_some_and(|c| c.is_ascii_digit() || c == b'.') => {
                self.i += 1;
                Ok(Mini::Rest)
            }
            Some(c) if c.is_ascii_digit() || c == b'-' || c == b'.' => {
                self.number().ok_or_else(|| self.err(at, at + 1, "a number"))?;
                Ok(Mini::Atom { text: self.src[at..self.i].to_string(), at: self.base + at..self.base + self.i })
            }
            Some(c) if c.is_ascii_alphabetic() => {
                while self.peek().is_some_and(|c| c.is_ascii_alphanumeric() || c == b'#') {
                    self.i += 1;
                }
                Ok(Mini::Atom { text: self.src[at..self.i].to_string(), at: self.base + at..self.base + self.i })
            }
            _ => Err(self.unexpected()),
        }
    }

    /// A number here (`-1`, `2.5`, `.5`), if there is one.
    fn number(&mut self) -> Option<f64> {
        let from = self.i;
        if self.peek() == Some(b'-') {
            self.i += 1;
        }
        while self.peek().is_some_and(|c| c.is_ascii_digit()) {
            self.i += 1;
        }
        if self.peek() == Some(b'.') && self.peek_at(1).is_some_and(|c| c.is_ascii_digit()) {
            self.i += 1;
            while self.peek().is_some_and(|c| c.is_ascii_digit()) {
                self.i += 1;
            }
        }
        let text = &self.src[from..self.i];
        match text.parse::<f64>() {
            Ok(x) if x.is_finite() => Some(x),
            _ => {
                self.i = from;
                None
            }
        }
    }

    /// A whole count right here (after `!`), if there is one.
    fn count(&mut self) -> Result<Option<usize>, Error> {
        let from = self.i;
        while self.peek().is_some_and(|c| c.is_ascii_digit()) {
            self.i += 1;
        }
        if self.i == from {
            return Ok(None);
        }
        match self.src[from..self.i].parse::<usize>() {
            Ok(n) if (1..=256).contains(&n) => Ok(Some(n)),
            _ => Err(self.err(from, self.i, "repeat 1 to 256 times")),
        }
    }
}

/// Steps as one pattern: a lone plain step is itself.
fn seq_of(steps: Vec<(Mini, Rat)>) -> Mini {
    match steps.as_slice() {
        [] => Mini::Rest,
        [(m, w)] if *w == Rat::ONE => m.clone(),
        _ => Mini::Seq(steps),
    }
}

#[cfg(test)]
mod tests {
    use super::{Mini, parse};
    use crate::pattern::time::Rat;

    fn atom(text: &str, at: usize) -> Mini {
        Mini::Atom { text: text.into(), at: at..at + text.len() }
    }

    fn one(m: Mini) -> (Mini, Rat) {
        (m, Rat::ONE)
    }

    #[test]
    fn each_construct_parses() {
        assert_eq!(parse("0 2", 0), Ok(Mini::Seq(vec![one(atom("0", 0)), one(atom("2", 2))])));
        assert_eq!(
            parse("[a b] ~ -", 0).map(|m| matches!(m, Mini::Seq(ref v) if v.len() == 3 && v[1].0 == Mini::Rest && v[2].0 == Mini::Rest)),
            Ok(true)
        );
        assert_eq!(parse("-1", 0), Ok(atom("-1", 0)), "a negative number, not a rest");
        assert_eq!(parse("a!3", 0), Ok(Mini::Seq(vec![one(atom("a", 0)), one(atom("a", 0)), one(atom("a", 0))])));
        assert_eq!(parse("a ! b", 0), Ok(Mini::Seq(vec![one(atom("a", 0)), one(atom("a", 0)), one(atom("b", 4))])));
        assert_eq!(parse("a@3 b", 0), Ok(Mini::Seq(vec![(atom("a", 0), Rat::int(3)), one(atom("b", 4))])));
        assert_eq!(parse("a _ _ b", 0), Ok(Mini::Seq(vec![(atom("a", 0), Rat::int(3)), one(atom("b", 6))])));
    }

    #[test]
    fn operators_and_groups_parse() {
        assert_eq!(parse("a*2", 0), Ok(Mini::Fast(Box::new(atom("a", 0)), Box::new(atom("2", 2)))));
        assert!(matches!(parse("a/<2 3>", 0), Ok(Mini::Slow(_, f)) if matches!(*f, Mini::Alt(ref v) if v.len() == 2)));
        assert!(matches!(parse("<a b>", 0), Ok(Mini::Alt(v)) if v.len() == 2));
        assert!(matches!(parse("a, b c", 0), Ok(Mini::Stack(v)) if v.len() == 2));
        assert!(matches!(parse("[a | b | c]", 0), Ok(Mini::Choice(v, _)) if v.len() == 3));
        assert!(matches!(parse("a?", 0), Ok(Mini::Degrade(_, x, _)) if x == 0.5));
        assert!(matches!(parse("a?0.2", 0), Ok(Mini::Degrade(_, x, _)) if x == 0.2));
    }

    #[test]
    fn euclid_samples_and_feet_parse() {
        assert!(matches!(parse("x(3,8)", 0), Ok(Mini::Euclid { r: None, .. })));
        assert!(matches!(parse("x(<3 5>,8,2)", 0), Ok(Mini::Euclid { r: Some(_), .. })));
        assert_eq!(parse("bd:3 sd", 0), Ok(Mini::Seq(vec![one(atom("bd:3", 0)), one(atom("sd", 5))])), "sample numbers stay with their word (see `lower`)");
        assert!(matches!(parse("a b . c d e", 0), Ok(Mini::Seq(v)) if v.len() == 2), "feet");
        assert_eq!(parse("f#3 eb4", 10), Ok(Mini::Seq(vec![one(atom("f#3", 10)), one(atom("eb4", 14))])), "positions in the whole text");
    }

    #[test]
    fn errors_say_what_and_where() {
        let e = |s: &str| parse(s, 0).err().map(|e| (e.msg, e.at));
        assert_eq!(e("a ]"), Some(("unexpected ']'".into(), 2..3)));
        assert_eq!(e("[a b"), Some(("missing ']' for this '['".into(), 0..1)));
        assert_eq!(e("<a [b>"), Some(("unexpected '>'".into(), 5..6)));
        assert_eq!(e("_ a"), Some(("nothing to stretch before '_'".into(), 0..1)));
        assert_eq!(e("a*"), Some(("a number or a group after '*'".into(), 1..2)));
        assert_eq!(e("x(3)"), Some(("euclid needs (beats, steps) or (beats, steps, rotation)".into(), 1..4)));
        assert_eq!(e("{a b}"), Some(("{ } polymeter is not supported yet".into(), 0..1)));
        assert_eq!(e("a, b | c"), Some(("use [ ] to mix ',' and '|'".into(), 5..6)));
        assert_eq!(e("a é"), Some(("unexpected 'é'".into(), 2..4)));
        assert_eq!(parse("a b", 7).err(), None);
        assert_eq!(parse("a ]", 7).err().map(|e| e.at), Some(9..10), "offset into the whole text");
    }
}
