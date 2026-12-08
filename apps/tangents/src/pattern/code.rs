//! The call-form parser: the JavaScript-like surface of Strudel code (`note("0 2").fast(2)`,
//! `stack(s("bd*4"), s("~ cp"))`, `.every(3, x => x.rev())`) to a tree of calls. Strings are
//! parsed as mini-notation where they stand. Only expressions: no statements, variables or
//! operators but number arithmetic.
//!
//! A text that does not start like code (a quote, a known function's call, `x.`) is a bare
//! mini-notation pattern: `x(3,8)` and `0 2 4` need no quotes.

use super::Error;
use super::mini::{self, Mini};
use std::ops::Range;

/// A parsed expression.
#[derive(Clone, Debug, PartialEq)]
pub enum Expr {
    Num(f64, Range<usize>),
    /// A string's mini-notation, and where the string is.
    Mini(Mini, Range<usize>),
    Ident(String, Range<usize>),
    /// `name(args)` or `recv.name(args)`; `at` is the name's place.
    Call {
        name: String,
        at: Range<usize>,
        recv: Option<Box<Expr>>,
        args: Vec<Expr>,
    },
    /// `p => body`.
    Lambda {
        param: String,
        body: Box<Expr>,
        at: Range<usize>,
    },
}

impl Expr {
    pub fn at(&self) -> Range<usize> {
        match self {
            Expr::Num(_, at) | Expr::Mini(_, at) | Expr::Ident(_, at) | Expr::Call { at, .. } | Expr::Lambda { at, .. } => at.clone(),
        }
    }
}

/// Functions that start a code pattern (when a text begins with one of them and a bracket, it
/// is code, not mini-notation).
pub const STARTERS: &[&str] = &[
    "note",
    "n",
    "s",
    "sound",
    "stack",
    "cat",
    "slowcat",
    "seq",
    "fastcat",
    "sequence",
    "run",
    "silence",
    "fast",
    "slow",
    "rev",
    "early",
    "late",
    "every",
    "firstOf",
    "lastOf",
    "struct",
    "mask",
    "euclid",
    "euclidRot",
    "ply",
    "off",
    "superimpose",
    "degradeBy",
    "segment",
];

/// Whether `text` is code (else bare mini-notation).
pub fn is_code(text: &str) -> bool {
    let t = skip_comments(text);
    let Some(c) = t.chars().next() else { return false };
    if matches!(c, '"' | '\'' | '`' | '$' | '(') {
        return true;
    }
    if !c.is_ascii_alphabetic() {
        return false;
    }
    let end = t.find(|c: char| !(c.is_ascii_alphanumeric() || c == '_')).unwrap_or(t.len());
    let (name, rest) = t.split_at(end);
    if rest.starts_with('.') && rest[1..].starts_with(|c: char| c.is_ascii_alphabetic()) {
        return true;
    }
    // A call: a known function's, or any with a string in it (`x(3,8)` is mini-notation).
    rest.trim_start().starts_with('(') && (STARTERS.contains(&name) || t.contains(['"', '\'', '`']))
}

/// The text after leading space and `//` comments.
fn skip_comments(mut t: &str) -> &str {
    loop {
        t = t.trim_start();
        match t.strip_prefix("//") {
            Some(rest) => t = rest.split_once('\n').map_or("", |x| x.1),
            None => return t,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
enum Tok {
    Ident(String),
    Num(f64),
    /// A string; its body's place (between the quotes).
    Str(Range<usize>),
    Punct(char),
    Arrow,
    End,
}

/// Parses code `text` (see [`is_code`]).
pub fn parse(text: &str) -> Result<Expr, Error> {
    let toks = lex(text)?;
    let mut p = Parser { text, toks, i: 0 };
    // A leading `$:` (Strudel's label for a pattern) is allowed once.
    if p.punct('$') {
        p.i += 1;
        if !p.punct(':') {
            return Err(p.err_here("'$' starts '$:' only"));
        }
        p.i += 1;
    }
    let e = p.expr()?;
    if p.punct(';') {
        p.i += 1;
    }
    match p.tok() {
        Tok::End => Ok(e),
        Tok::Punct('$') => Err(p.err_here("one pattern per track: put several in stack(...)")),
        _ => Err(p.err_here(&format!("unexpected {}", p.describe()))),
    }
}

fn lex(text: &str) -> Result<Vec<(Tok, Range<usize>)>, Error> {
    let s = text.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < s.len() {
        let c = s[i];
        let from = i;
        if c.is_ascii_whitespace() {
            i += 1;
            continue;
        }
        if c == b'/' && s.get(i + 1) == Some(&b'/') {
            while i < s.len() && s[i] != b'\n' {
                i += 1;
            }
            continue;
        }
        if matches!(c, b'"' | b'\'' | b'`') {
            i += 1;
            while i < s.len() && s[i] != c && (c == b'`' || s[i] != b'\n') {
                i += 1;
            }
            if i >= s.len() || s[i] != c {
                return Err(Error { at: from..from + 1, msg: format!("this string has no closing {}", c as char) });
            }
            out.push((Tok::Str(from + 1..i), from..i + 1));
            i += 1;
            continue;
        }
        if c.is_ascii_digit() || (c == b'.' && s.get(i + 1).is_some_and(u8::is_ascii_digit)) {
            while i < s.len() && (s[i].is_ascii_digit() || (s[i] == b'.' && s.get(i + 1).is_some_and(u8::is_ascii_digit))) {
                i += 1;
            }
            let x: f64 = text[from..i].parse().map_err(|_| Error { at: from..i, msg: "not a number".into() })?;
            out.push((Tok::Num(x), from..i));
            continue;
        }
        if c.is_ascii_alphabetic() || c == b'_' {
            while i < s.len() && (s[i].is_ascii_alphanumeric() || s[i] == b'_') {
                i += 1;
            }
            out.push((Tok::Ident(text[from..i].to_string()), from..i));
            continue;
        }
        if c == b'=' && s.get(i + 1) == Some(&b'>') {
            out.push((Tok::Arrow, from..i + 2));
            i += 2;
            continue;
        }
        if matches!(c, b'(' | b')' | b',' | b'.' | b'+' | b'-' | b'*' | b'/' | b'$' | b':' | b';') {
            out.push((Tok::Punct(c as char), from..i + 1));
            i += 1;
            continue;
        }
        let ch = text[from..].chars().next().unwrap_or('?');
        return Err(Error { at: from..from + ch.len_utf8(), msg: format!("unexpected '{ch}'") });
    }
    out.push((Tok::End, text.len()..text.len()));
    Ok(out)
}

struct Parser<'a> {
    text: &'a str,
    toks: Vec<(Tok, Range<usize>)>,
    i: usize,
}

impl Parser<'_> {
    fn tok(&self) -> &Tok {
        self.toks.get(self.i).map_or(&Tok::End, |t| &t.0)
    }

    fn tok_at(&self, k: usize) -> &Tok {
        self.toks.get(self.i + k).map_or(&Tok::End, |t| &t.0)
    }

    fn span(&self) -> Range<usize> {
        self.toks.get(self.i).map_or(self.text.len()..self.text.len(), |t| t.1.clone())
    }

    fn punct(&self, c: char) -> bool {
        *self.tok() == Tok::Punct(c)
    }

    fn describe(&self) -> String {
        match self.tok() {
            Tok::End => "end".into(),
            _ => format!("'{}'", &self.text[self.span()]),
        }
    }

    fn err_here(&self, msg: &str) -> Error {
        let at = self.span();
        let at = if at.is_empty() { at.start.saturating_sub(1)..at.start.max(1) } else { at };
        Error { at, msg: msg.into() }
    }

    fn expect(&mut self, c: char, what: &str) -> Result<(), Error> {
        if self.punct(c) {
            self.i += 1;
            Ok(())
        } else {
            Err(self.err_here(&format!("expected {what}, not {}", self.describe())))
        }
    }

    /// Sums and differences of numbers.
    fn expr(&mut self) -> Result<Expr, Error> {
        let mut a = self.product()?;
        while self.punct('+') || self.punct('-') {
            let (op, at) = (self.punct('+'), self.span());
            self.i += 1;
            let b = self.product()?;
            a = fold(a, b, at, |x, y| if op { x + y } else { x - y })?;
        }
        Ok(a)
    }

    fn product(&mut self) -> Result<Expr, Error> {
        let mut a = self.unary()?;
        while self.punct('*') || self.punct('/') {
            let (op, at) = (self.punct('*'), self.span());
            self.i += 1;
            let b = self.unary()?;
            a = fold(a, b, at, |x, y| if op { x * y } else { x / y })?;
        }
        Ok(a)
    }

    fn unary(&mut self) -> Result<Expr, Error> {
        if self.punct('-') {
            let at = self.span();
            self.i += 1;
            return match self.unary()? {
                Expr::Num(x, r) => Ok(Expr::Num(-x, at.start..r.end)),
                _ => Err(Error { at, msg: "'-' works on numbers only here".into() }),
            };
        }
        self.postfix()
    }

    fn postfix(&mut self) -> Result<Expr, Error> {
        let mut e = self.primary()?;
        while self.punct('.') {
            self.i += 1;
            let at = self.span();
            let Tok::Ident(name) = self.tok().clone() else { return Err(self.err_here("a function name after '.'")) };
            self.i += 1;
            if !self.punct('(') {
                return Err(Error { at, msg: format!("call it: .{name}()") });
            }
            self.i += 1;
            let args = self.args()?;
            e = Expr::Call { name, at, recv: Some(Box::new(e)), args };
        }
        Ok(e)
    }

    /// Arguments after `(`, through `)`.
    fn args(&mut self) -> Result<Vec<Expr>, Error> {
        let mut args = Vec::new();
        loop {
            if self.punct(')') {
                self.i += 1;
                return Ok(args);
            }
            args.push(self.expr()?);
            if self.punct(',') {
                self.i += 1;
            } else if !self.punct(')') {
                return Err(self.err_here(&format!("expected ',' or ')', not {}", self.describe())));
            }
        }
    }

    fn primary(&mut self) -> Result<Expr, Error> {
        let at = self.span();
        match self.tok().clone() {
            Tok::Num(x) => {
                self.i += 1;
                Ok(Expr::Num(x, at))
            }
            Tok::Str(body) => {
                self.i += 1;
                let m = mini::parse(&self.text[body.clone()], body.start)?;
                Ok(Expr::Mini(m, at))
            }
            Tok::Ident(name) if *self.tok_at(1) == Tok::Arrow => {
                self.i += 2;
                let body = self.expr()?;
                Ok(Expr::Lambda { param: name, body: Box::new(body), at })
            }
            Tok::Ident(name) => {
                self.i += 1;
                if self.punct('(') {
                    self.i += 1;
                    let args = self.args()?;
                    return Ok(Expr::Call { name, at, recv: None, args });
                }
                Ok(Expr::Ident(name, at))
            }
            Tok::Punct('(') => {
                // `(p) => body`, `() => body`, or a bracketed expression.
                if let (Tok::Ident(name), Tok::Punct(')'), Tok::Arrow) = (self.tok_at(1).clone(), self.tok_at(2).clone(), self.tok_at(3).clone()) {
                    self.i += 4;
                    let body = self.expr()?;
                    return Ok(Expr::Lambda { param: name, body: Box::new(body), at });
                }
                self.i += 1;
                let e = self.expr()?;
                self.expect(')', "')'")?;
                Ok(e)
            }
            _ => Err(self.err_here(&format!("unexpected {}", self.describe()))),
        }
    }
}

/// `a op b` worked out, both numbers.
fn fold(a: Expr, b: Expr, at: Range<usize>, f: impl Fn(f64, f64) -> f64) -> Result<Expr, Error> {
    match (a, b) {
        (Expr::Num(x, ra), Expr::Num(y, rb)) => {
            let v = f(x, y);
            if v.is_finite() { Ok(Expr::Num(v, ra.start..rb.end)) } else { Err(Error { at, msg: "this gives no number".into() }) }
        }
        _ => Err(Error { at, msg: "arithmetic works on numbers only: use .add() or .sub() on patterns".into() }),
    }
}

#[cfg(test)]
mod tests {
    use super::{Expr, is_code, parse};

    fn name_of(e: &Expr) -> String {
        match e {
            Expr::Call { name, recv, .. } => match recv {
                Some(r) => format!("{}.{name}", name_of(r)),
                None => name.clone(),
            },
            Expr::Mini(..) => "\"\"".into(),
            Expr::Num(x, _) => format!("{x}"),
            Expr::Ident(n, _) => n.clone(),
            Expr::Lambda { param, body, .. } => format!("{param}=>{}", name_of(body)),
        }
    }

    #[test]
    fn code_is_told_from_bare_mini_notation() {
        for code in [
            "chop(4, n(\"0\"))",
            "note(\"0 2\")",
            "\"0 2\".fast(2)",
            "s(\"bd\")",
            "stack(n(\"0\"))",
            "x.add(7)",
            "$: n(\"0\")",
            "// a comment\nn(\"0\")",
        ] {
            assert!(is_code(code), "{code}");
        }
        for mini in ["x(3,8)", "x!8", "0 2 [4 5] ~", "bd*2 [~ sn]", "e(3,8)", "c3 e3"] {
            assert!(!is_code(mini), "{mini}");
        }
    }

    #[test]
    fn calls_chains_lambdas_and_arithmetic_parse() {
        let e = parse("note(\"0 2\").fast(2).every(3, x => x.rev())").unwrap();
        assert_eq!(name_of(&e), "note.fast.every");
        let Expr::Call { args, .. } = &e else { panic!() };
        assert_eq!(name_of(&args[1]), "x=>x.rev");
        let e = parse("n(\"0\").off(1/8, (p) => p.add(4))").unwrap();
        let Expr::Call { args, .. } = &e else { panic!() };
        assert!(matches!(args[0], Expr::Num(x, _) if x == 0.125));
        assert_eq!(name_of(&parse("stack(s('bd*4'), s(`~ cp`))").unwrap()), "stack");
        assert!(matches!(parse("-0.25").unwrap(), Expr::Num(x, _) if x == -0.25));
        assert_eq!(name_of(&parse("$: n(\"0\");").unwrap()), "n");
    }

    #[test]
    fn errors_say_what_and_where() {
        let e = |s: &str| parse(s).err().map(|e| (e.msg, e.at));
        assert_eq!(e("n(\"0 ]\")"), Some(("unexpected ']'".into(), 5..6)));
        assert_eq!(e("n(\"0\""), Some(("expected ',' or ')', not end".into(), 4..5)));
        assert_eq!(e("n(\"0)"), Some(("this string has no closing \"".into(), 2..3)));
        assert_eq!(e("n(\"0\").rev"), Some(("call it: .rev()".into(), 7..10)));
        assert_eq!(e("n(\"0\") + 1"), Some(("arithmetic works on numbers only: use .add() or .sub() on patterns".into(), 7..8)));
        assert_eq!(e("n(\"0\") n(\"1\")"), Some(("unexpected 'n'".into(), 7..8)));
        assert_eq!(e("$: n(\"0\")\n$: n(\"1\")"), Some(("one pattern per track: put several in stack(...)".into(), 10..11)));
        assert_eq!(e("n(\"0\").fast(2 #)"), Some(("unexpected '#'".into(), 14..15)));
    }
}
