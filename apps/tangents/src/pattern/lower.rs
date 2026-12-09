//! From parsed text to a pattern: what each word means on the track (a scale degree, a named
//! note, the shape's `x`, a drum), and what each function does. Anything not supported is an
//! error naming it, never skipped.

use super::Error;
use super::code::Expr;
use super::engine::{self, Pattern, Tone, Val};
use super::mini::Mini;
use super::time::Rat;
use crate::model::drums::ROWS;
use std::cell::Cell;
use std::ops::Range;
use std::rc::Rc;

/// What a pattern's values are taken as.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Role {
    /// Notes or drums, as the track plays them.
    Value,
    /// Plain numbers (speeds, counts, amounts).
    Number,
    /// True or false (`struct`, `mask`).
    Bool,
}

/// Other names for the drum rows.
const DRUM_ALIASES: &[(&str, &str)] = &[
    ("kick", "bd"),
    ("sn", "sd"),
    ("snare", "sd"),
    ("rs", "rim"),
    ("rimshot", "rim"),
    ("clap", "cp"),
    ("ch", "hh"),
    ("hat", "hh"),
    ("ride", "rd"),
    ("crash", "cr"),
    ("tamb", "tb"),
    ("shaker", "sh"),
    ("cowbell", "cb"),
];

/// The drum row a name plays, if it is one.
pub fn drum_row(name: &str) -> Option<usize> {
    let n = name.to_ascii_lowercase();
    let n = DRUM_ALIASES.iter().find(|(a, _)| *a == n).map_or(n.as_str(), |(_, r)| r);
    ROWS.iter().position(|r| *r == n)
}

/// The names a drum track's pattern may use: a custom kit's instruments (name to row), beside
/// the rows' own and their aliases (see [`drum_row`]).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DrumNames {
    pub custom: Vec<(String, usize)>,
}

impl DrumNames {
    /// The row `name` plays: a custom name first, then the stock ones.
    pub fn row(&self, name: &str) -> Option<usize> {
        let n = name.to_lowercase();
        self.custom.iter().find(|(c, _)| *c == n).map(|(_, r)| *r).or_else(|| drum_row(&n))
    }

    /// The names, for an error: the kit's when it has its own, else the rows'.
    pub fn list(&self) -> String {
        if self.custom.is_empty() { ROWS.join(" ") } else { self.custom.iter().map(|(n, _)| n.as_str()).collect::<Vec<_>>().join(" ") }
    }
}

/// The highest variation number `bd:n` may name (more wraps round, as in Strudel).
const MAX_VARIATION_NUMBER: u64 = 1 << 20;

/// The MIDI pitch of a note name (`c3`, `eb4`, `f#2`, `as`; `#`/`s` sharp, `b`/`f` flat; no
/// octave: the third, so `c` is 48), if it is one.
pub fn note_pitch(name: &str) -> Option<f64> {
    let lower = name.to_ascii_lowercase();
    let mut chars = lower.chars().peekable();
    let pc = match chars.next()? {
        'c' => 0,
        'd' => 2,
        'e' => 4,
        'f' => 5,
        'g' => 7,
        'a' => 9,
        'b' => 11,
        _ => return None,
    };
    let mut acc = 0;
    while let Some(c) = chars.peek().copied() {
        match c {
            '#' | 's' => acc += 1,
            'b' | 'f' => acc -= 1,
            _ => break,
        }
        chars.next();
    }
    let rest: String = chars.collect();
    let octave = if rest.is_empty() { 3 } else { rest.parse::<i64>().ok().filter(|o| (-1..=9).contains(o))? };
    Some((12 * (octave + 1) + pc + acc) as f64)
}

/// A number or a pattern of them, as an argument.
enum NumArg {
    Const(f64),
    Pat(Pattern),
}

/// `f` applied to `src` with the argument: at once for a number, else per event of the
/// argument's pattern.
fn with_num(arg: NumArg, src: &Pattern, f: impl Fn(&Pattern, f64) -> Pattern + 'static) -> Pattern {
    match arg {
        NumArg::Const(x) => f(src, x),
        NumArg::Pat(a) => {
            let src = src.clone();
            engine::patterned(&a, move |x| f(&src, x))
        }
    }
}

type Func<'a> = Rc<dyn Fn(Pattern) -> Result<Pattern, Error> + 'a>;

/// Lambda parameters in scope.
#[derive(Clone, Default)]
struct Env {
    binds: Vec<(String, Pattern)>,
}

impl Env {
    fn get(&self, name: &str) -> Option<&Pattern> {
        self.binds.iter().rev().find(|(n, _)| n == name).map(|(_, p)| p)
    }
}

/// The functions that work on a pattern (as `.name(...)`, or `name(..., pattern)`).
pub const METHODS: &[&str] = &[
    "fast",
    "slow",
    "early",
    "late",
    "rev",
    "ply",
    "segment",
    "euclid",
    "euclidRot",
    "every",
    "firstOf",
    "lastOf",
    "add",
    "sub",
    "struct",
    "mask",
    "degradeBy",
    "degrade",
    "sometimesBy",
    "sometimes",
    "often",
    "rarely",
    "almostNever",
    "almostAlways",
    "off",
    "superimpose",
    "gain",
    "velocity",
    "legato",
    "clip",
];

pub struct Lowering {
    drums: bool,
    names: DrumNames,
    /// How many variations each row has (a custom kit's; none: one each, so `bd:n` plays `bd`).
    variations: [usize; ROWS.len()],
    uses_x: Cell<bool>,
}

impl Lowering {
    pub fn new(drums: bool) -> Lowering {
        Lowering { drums, names: DrumNames::default(), variations: [1; ROWS.len()], uses_x: Cell::new(false) }
    }

    /// For a drum track on a kit with its own names and variations per row.
    pub fn for_kit(names: DrumNames, variations: [usize; ROWS.len()]) -> Lowering {
        Lowering { drums: true, names, variations, uses_x: Cell::new(false) }
    }

    /// Whether anything lowered so far follows the drawn shape (`x`).
    pub fn uses_x(&self) -> bool {
        self.uses_x.get()
    }

    pub fn top_mini(&self, m: &Mini) -> Result<Pattern, Error> {
        self.mini(m, Role::Value)
    }

    pub fn top_expr(&self, e: &Expr) -> Result<Pattern, Error> {
        self.pat(e, &Env::default(), Role::Value)
    }

    fn atom(&self, text: &str, at: &Range<usize>, role: Role) -> Result<Pattern, Error> {
        let err = |msg: String| Error { at: at.clone(), msg };
        let num = text.parse::<f64>().ok().filter(|x| x.is_finite());
        let tone = match role {
            Role::Number => Tone::Degree(num.ok_or_else(|| err(format!("expected a number, not '{text}'")))?),
            Role::Bool => match (num, text) {
                (Some(x), _) => Tone::Bool(x != 0.0),
                (None, "f" | "false") => Tone::Bool(false),
                _ => Tone::Bool(true),
            },
            Role::Value if self.drums => {
                if text == "x" {
                    return Err(err("x follows a drawn shape: drum tracks have none".into()));
                }
                // `bd:2`: variation 2 of the row's sounds, wrapping round its count (Strudel's `n`).
                let (word, var) = match text.split_once(':') {
                    Some((w, n)) => (w, Some(n.parse::<u64>().map_err(|_| err(format!("'{n}' after ':' is not a sound number")))?.min(MAX_VARIATION_NUMBER))),
                    None => (text, None),
                };
                let row = match word.parse::<f64>().ok().filter(|x| x.is_finite()) {
                    Some(x) if x.fract() == 0.0 && (0.0..ROWS.len() as f64).contains(&x) => x as usize,
                    Some(_) => return Err(err(format!("drum rows are 0 to {}", ROWS.len() - 1))),
                    None => self.names.row(word).ok_or_else(|| err(format!("unknown drum '{word}': {}", self.names.list())))?,
                };
                let count = self.variations.get(row).copied().unwrap_or(1).max(1) as u64;
                let var = u8::try_from(var.unwrap_or(0) % count).unwrap_or(0);
                return Ok(Pattern::pure(Val { var, ..Val::of(Tone::Row(row as f64)) }));
            }
            Role::Value => match num {
                Some(x) => Tone::Degree(x),
                None if text == "x" => {
                    self.uses_x.set(true);
                    Tone::Curve(0.0)
                }
                None => Tone::Pitch(
                    note_pitch(text)
                        .ok_or_else(|| err(format!("unknown note '{text}': numbers are scale degrees, names like c3, eb4 or f#2 are notes")))?,
                ),
            },
        };
        Ok(Pattern::pure(Val::of(tone)))
    }

    fn mini(&self, m: &Mini, role: Role) -> Result<Pattern, Error> {
        Ok(match m {
            Mini::Atom { text, at } => self.atom(text, at, role)?,
            Mini::Rest => Pattern::silence(),
            Mini::Seq(steps) => engine::timecat(self.steps(steps, role)?),
            Mini::Alt(steps) => engine::slowcat(self.steps(steps, role)?),
            Mini::Stack(v) => engine::stack(v.iter().map(|m| self.mini(m, role)).collect::<Result<_, _>>()?),
            Mini::Choice(v, seed) => {
                let pats: Vec<Pattern> = v.iter().map(|m| self.mini(m, role)).collect::<Result<_, _>>()?;
                let (n, seed) = (pats.len(), *seed);
                engine::switch(pats, None, move |c| (engine::rand(Rat::int(c), seed) * n as f64) as usize)
            }
            Mini::Fast(a, f) => with_num(self.mini_num(f)?, &self.mini(a, role)?, |p, x| p.fast(Rat::from_f64(x))),
            Mini::Slow(a, f) => with_num(self.mini_num(f)?, &self.mini(a, role)?, |p, x| p.slow(Rat::from_f64(x))),
            Mini::Degrade(a, amount, seed) => engine::degrade(&self.mini(a, role)?, *amount, *seed),
            Mini::Euclid { pat, k, n, r } => {
                let src = self.mini(pat, role)?;
                let r = match r {
                    Some(r) => self.mini_num(r)?,
                    None => NumArg::Const(0.0),
                };
                euclid_of(&src, self.mini_num(k)?, self.mini_num(n)?, r)
            }
        })
    }

    fn steps(&self, steps: &[(Mini, Rat)], role: Role) -> Result<Vec<(Rat, Pattern)>, Error> {
        steps.iter().map(|(m, w)| Ok((*w, self.mini(m, role)?))).collect()
    }

    /// A mini-notation argument as numbers: a lone number as itself.
    fn mini_num(&self, m: &Mini) -> Result<NumArg, Error> {
        if let Mini::Atom { text, at } = m {
            return match text.parse::<f64>().ok().filter(|x| x.is_finite()) {
                Some(x) => Ok(NumArg::Const(x)),
                None => Err(Error { at: at.clone(), msg: format!("expected a number, not '{text}'") }),
            };
        }
        Ok(NumArg::Pat(self.mini(m, Role::Number)?))
    }

    /// An argument as numbers.
    fn num(&self, e: &Expr, env: &Env) -> Result<NumArg, Error> {
        match e {
            Expr::Num(x, _) => Ok(NumArg::Const(*x)),
            Expr::Mini(m, _) => self.mini_num(m),
            _ => Ok(NumArg::Pat(self.pat(e, env, Role::Number)?)),
        }
    }

    /// An argument that must be a plain number.
    fn constant(&self, e: &Expr, what: &str) -> Result<f64, Error> {
        match e {
            Expr::Num(x, _) => Ok(*x),
            Expr::Mini(Mini::Atom { text, .. }, _) if text.parse::<f64>().is_ok() => Ok(text.parse::<f64>().unwrap_or(0.0)),
            _ => Err(Error { at: e.at(), msg: format!("{what} must be a plain number") }),
        }
    }

    fn pat(&self, e: &Expr, env: &Env, role: Role) -> Result<Pattern, Error> {
        match e {
            Expr::Num(x, at) => self.atom(&format!("{x}"), at, role),
            Expr::Mini(m, _) => self.mini(m, role),
            Expr::Ident(name, at) => {
                if let Some(p) = env.get(name) {
                    return Ok(p.clone());
                }
                match name.as_str() {
                    "x" => self.atom("x", at, role),
                    "silence" => Ok(Pattern::silence()),
                    n if METHODS.contains(&n) => Err(Error { at: at.clone(), msg: format!("{n} works on a pattern: \"...\".{n}(...)") }),
                    n => Err(Error { at: at.clone(), msg: format!("unknown name '{n}'") }),
                }
            }
            Expr::Call { name, at, recv: Some(r), args } => {
                let p = self.pat(r, env, role)?;
                self.method(name, at, p, args, env)
            }
            Expr::Call { name, at, recv: None, args } => self.function(name, at, args, env, role),
            Expr::Lambda { at, .. } => Err(Error { at: at.clone(), msg: "a function, where a pattern goes".into() }),
        }
    }

    fn function(&self, name: &str, at: &Range<usize>, args: &[Expr], env: &Env, role: Role) -> Result<Pattern, Error> {
        let err = |msg: String| Error { at: at.clone(), msg };
        match name {
            "note" | "n" | "s" | "sound" => {
                if self.drums && name == "note" {
                    return Err(err("note() is for instrument tracks: use s() or n() on a drum track".into()));
                }
                if !self.drums && matches!(name, "s" | "sound") {
                    return Err(err(format!("{name}() is for drum tracks: use note() or n() on an instrument track")));
                }
                match args {
                    [a] => self.pat(a, env, role),
                    _ => Err(err(format!("{name}() takes one pattern"))),
                }
            }
            "stack" | "cat" | "slowcat" | "seq" | "fastcat" | "sequence" => {
                if args.is_empty() {
                    return Err(err(format!("{name}() needs patterns")));
                }
                let pats: Vec<Pattern> = args.iter().map(|a| self.pat(a, env, role)).collect::<Result<_, _>>()?;
                Ok(match name {
                    "stack" => engine::stack(pats),
                    "cat" | "slowcat" => engine::slowcat(pats.into_iter().map(|p| (Rat::ONE, p)).collect()),
                    _ => engine::timecat(pats.into_iter().map(|p| (Rat::ONE, p)).collect()),
                })
            }
            "run" => match args {
                [a] => {
                    let n = self.constant(a, "run's count")?.round().clamp(0.0, 256.0) as i64;
                    let tone = |i: i64| if self.drums { Tone::Row(i as f64) } else { Tone::Degree(i as f64) };
                    Ok(engine::timecat((0..n).map(|i| (Rat::ONE, Pattern::pure(Val::of(tone(i))))).collect()))
                }
                _ => Err(err("run() takes a count".into())),
            },
            "silence" => Ok(Pattern::silence()),
            m if METHODS.contains(&m) => match args.split_last() {
                Some((last, rest)) => {
                    let p = self.pat(last, env, role)?;
                    self.method(m, at, p, rest, env)
                }
                None => Err(err(format!("{m}() needs a pattern last"))),
            },
            _ => Err(err(format!("not supported yet: {name}()"))),
        }
    }

    /// `recv.name(args)`.
    fn method(&self, name: &str, at: &Range<usize>, p: Pattern, args: &[Expr], env: &Env) -> Result<Pattern, Error> {
        let err = |msg: String| Error { at: at.clone(), msg };
        let arity = |n: &[usize]| -> Result<(), Error> {
            if n.contains(&args.len()) {
                return Ok(());
            }
            let want = match n {
                [0] => "no arguments".to_string(),
                [1] => "one argument".to_string(),
                [2] => "two arguments".to_string(),
                _ => format!("{} to {} arguments", n[0], n[n.len() - 1]),
            };
            Err(err(format!(".{name}() takes {want}")))
        };
        let seed = (at.start as u64) << 20 | 0xA5;
        match name {
            "fast" | "slow" | "early" | "late" | "ply" | "segment" | "degradeBy" => {
                arity(&[1])?;
                let a = self.num(&args[0], env)?;
                Ok(match name {
                    "fast" => with_num(a, &p, |p, x| p.fast(Rat::from_f64(x))),
                    "slow" => with_num(a, &p, |p, x| p.slow(Rat::from_f64(x))),
                    "early" => with_num(a, &p, |p, x| p.late(-Rat::from_f64(x))),
                    "late" => with_num(a, &p, |p, x| p.late(Rat::from_f64(x))),
                    "ply" => with_num(a, &p, |p, x| p.ply(x.round().clamp(1.0, 64.0) as u32)),
                    "segment" => {
                        with_num(a, &p, |p, x| engine::structure(&Pattern::pure(Val::of(Tone::Bool(true))).fast(Rat::from_f64(x.round())), p))
                    }
                    _ => with_num(a, &p, move |p, x| engine::degrade(p, x, seed)),
                })
            }
            "rev" => {
                arity(&[0])?;
                Ok(p.rev())
            }
            "degrade" => {
                arity(&[0])?;
                Ok(engine::degrade(&p, 0.5, seed))
            }
            "euclid" | "euclidRot" => {
                arity(if name == "euclid" { &[2, 3] } else { &[3] })?;
                let r = match args.get(2) {
                    Some(r) => self.num(r, env)?,
                    None => NumArg::Const(0.0),
                };
                Ok(euclid_of(&p, self.num(&args[0], env)?, self.num(&args[1], env)?, r))
            }
            "every" | "firstOf" | "lastOf" => {
                arity(&[2])?;
                let n = self.constant(&args[0], "the cycle count")?.round();
                if !(1.0..=1024.0).contains(&n) {
                    return Err(Error { at: args[0].at(), msg: "every 1 to 1024 cycles".into() });
                }
                let n = n as i64;
                let f = self.func(&args[1], env)?;
                let changed = f(p.clone())?;
                let period = engine::lcm_of([Some(Rat::int(n)), p.period(), changed.period()]);
                let last = name == "lastOf";
                Ok(engine::switch(vec![p, changed], period, move |c| usize::from(c.rem_euclid(n) == if last { n - 1 } else { 0 })))
            }
            "add" | "sub" => {
                arity(&[1])?;
                let q = self.pat(&args[0], env, Role::Value)?;
                let sign = if name == "add" { 1.0 } else { -1.0 };
                Ok(p.app_left(&q, move |a, b| engine::add(a, b, sign)))
            }
            "struct" | "mask" => {
                arity(&[1])?;
                let b = self.pat(&args[0], env, Role::Bool)?;
                Ok(if name == "struct" { engine::structure(&b, &p) } else { engine::mask(&p, &b) })
            }
            "sometimesBy" | "sometimes" | "often" | "rarely" | "almostNever" | "almostAlways" => {
                let (amount, f) = if name == "sometimesBy" {
                    arity(&[2])?;
                    (self.constant(&args[0], "the chance")?, &args[1])
                } else {
                    arity(&[1])?;
                    let x = match name {
                        "sometimes" => 0.5,
                        "often" => 0.75,
                        "rarely" => 0.25,
                        "almostNever" => 0.1,
                        _ => 0.9,
                    };
                    (x, &args[0])
                };
                let f = self.func(f, env)?;
                Ok(engine::stack(vec![engine::degrade(&p, amount, seed), f(engine::undegrade(&p, amount, seed))?]))
            }
            "off" => {
                arity(&[2])?;
                let late = with_num(self.num(&args[0], env)?, &p, |p, x| p.late(Rat::from_f64(x)));
                let f = self.func(&args[1], env)?;
                Ok(engine::stack(vec![p, f(late)?]))
            }
            "superimpose" => {
                arity(&[1])?;
                let f = self.func(&args[0], env)?;
                Ok(engine::stack(vec![p.clone(), f(p)?]))
            }
            "gain" | "velocity" | "legato" | "clip" => {
                arity(&[1])?;
                let q = self.pat(&args[0], env, Role::Number)?;
                let gain = matches!(name, "gain" | "velocity");
                Ok(p.app_left(&q, move |a, b| {
                    let x = b.num()?.max(0.0);
                    Some(if gain { Val { gain: a.gain * x, ..*a } } else { Val { legato: x, ..*a } })
                }))
            }
            _ => Err(err(format!("not supported yet: .{name}()"))),
        }
    }

    /// A function argument: a name (`rev`), a call missing its pattern (`fast(2)`), or a lambda.
    fn func<'a>(&'a self, e: &'a Expr, env: &Env) -> Result<Func<'a>, Error> {
        let env = env.clone();
        match e {
            Expr::Lambda { param, body, .. } => Ok(Rc::new(move |p: Pattern| {
                let mut inner = env.clone();
                inner.binds.push((param.clone(), p));
                self.pat(body, &inner, Role::Value)
            })),
            Expr::Ident(name, at) if METHODS.contains(&name.as_str()) => Ok(Rc::new(move |p: Pattern| self.method(name, at, p, &[], &env))),
            Expr::Call { name, at, recv: None, args } if METHODS.contains(&name.as_str()) => {
                Ok(Rc::new(move |p: Pattern| self.method(name, at, p, args, &env)))
            }
            _ => Err(Error { at: e.at(), msg: "expected a function, like rev or x => x.fast(2)".into() }),
        }
    }
}

/// `src` on the Euclid rhythm `(k, n, r)` (each a number or a pattern of them).
fn euclid_of(src: &Pattern, k: NumArg, n: NumArg, r: NumArg) -> Pattern {
    let bools = match (k, n, r) {
        (NumArg::Const(k), NumArg::Const(n), NumArg::Const(r)) => engine::euclid(k.round() as i64, n.round() as i64, r.round() as i64),
        (k, n, r) => {
            let pat = |a: NumArg| match a {
                NumArg::Const(x) => Pattern::pure(Val::of(Tone::Degree(x))),
                NumArg::Pat(p) => p,
            };
            let (n, r) = (pat(n), pat(r));
            engine::patterned(&pat(k), move |k| {
                let r = r.clone();
                engine::patterned(&n, move |n| engine::patterned(&r, move |r| engine::euclid(k.round() as i64, n.round() as i64, r.round() as i64)))
            })
        }
    };
    engine::structure(&bools, src)
}

#[cfg(test)]
mod tests {
    use super::{drum_row, note_pitch};

    #[test]
    fn note_names_and_drum_names_read() {
        assert_eq!(note_pitch("c4"), Some(60.0));
        assert_eq!(note_pitch("c"), Some(48.0), "no octave: the third");
        assert_eq!(note_pitch("eb4"), Some(63.0));
        assert_eq!(note_pitch("f#2"), Some(42.0));
        assert_eq!(note_pitch("As3"), Some(58.0));
        assert_eq!(note_pitch("bb"), Some(58.0));
        assert_eq!(note_pitch("bd"), None);
        assert_eq!(note_pitch("h3"), None);
        assert_eq!(
            (drum_row("bd"), drum_row("kick"), drum_row("sn"), drum_row("HH"), drum_row("cb")),
            (Some(0), Some(0), Some(1), Some(7), Some(13))
        );
        assert_eq!(drum_row("xyz"), None);
    }
}
