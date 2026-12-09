//! Code patterns: Strudel-style pattern text per instrument or drum track, turned into notes.
//!
//! The pipeline: text → [`code`] (call form, `note("0 2").fast(2)`) or [`mini`] (bare
//! mini-notation, `x(3,8)`) → a tree → [`lower`] (what words mean on this track, what each
//! function does) → an [`engine::Pattern`] (a function from a span of cycles to its events) →
//! [`notes`] (events to the track's notes, one cycle a bar). The parsers know nothing of the
//! engine, so another front end (Tidal's) could produce the same trees later.
//!
//! Values: numbers are scale degrees (from 0, through the track's scale around its reference
//! octave, wrapping into the next octaves past it); named notes (`c3`, `eb4`) are played as
//! written; `x` is the pitch of the track's drawn shape where the event starts (see
//! [`notes`]). On a drum track names are the rows (`bd`, `sd`, `hh`...) and numbers row indices.
//!
//! Everything here is written from the documented behaviour of the notation (Strudel's and
//! Tidal's documentation and examples), not from either project's code.

pub mod code;
pub mod engine;
pub mod highlight;
pub mod lower;
pub mod mini;
pub mod notes;
pub mod time;

use std::ops::Range;

/// What is wrong with a pattern text, and where (bytes of the whole text).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Error {
    pub at: Range<usize>,
    pub msg: String,
}

/// A pattern ready to make notes, and whether it follows the drawn shape (`x`).
#[derive(Clone, Debug)]
pub struct Compiled {
    pub pattern: engine::Pattern,
    pub uses_x: bool,
}

/// Whether `text` holds no pattern (only space or comments).
pub fn is_blank(text: &str) -> bool {
    text.lines().all(|l| {
        let l = l.trim();
        l.is_empty() || l.starts_with("//")
    })
}

/// Parses and checks `text` for an instrument track or (`drums`) a drum track. None when the
/// text is blank.
pub fn compile(text: &str, drums: bool) -> Result<Option<Compiled>, Error> {
    compile_with(text, lower::Lowering::new(drums))
}

/// [`compile`] for a drum track on a custom kit: its instruments' names, and each row's count
/// of variations (`bd:n` wraps round it).
pub fn compile_for_kit(text: &str, names: lower::DrumNames, variations: [usize; crate::model::drums::ROWS.len()]) -> Result<Option<Compiled>, Error> {
    compile_with(text, lower::Lowering::for_kit(names, variations))
}

fn compile_with(text: &str, low: lower::Lowering) -> Result<Option<Compiled>, Error> {
    if is_blank(text) {
        return Ok(None);
    }
    let pattern = if code::is_code(text) {
        low.top_expr(&code::parse(text)?)?
    } else {
        let start = text.len() - text.trim_start().len();
        low.top_mini(&mini::parse(text.trim(), start)?)?
    };
    Ok(Some(Compiled { pattern, uses_x: low.uses_x() }))
}

/// The line and column (both from 1, the column in characters) of byte `at` of `text`.
pub fn line_col(text: &str, at: usize) -> (usize, usize) {
    let before = text.get(..at.min(text.len())).unwrap_or(text);
    let line = before.matches('\n').count() + 1;
    let col = before.rsplit('\n').next().map_or(0, |l| l.chars().count()) + 1;
    (line, col)
}

#[cfg(test)]
mod tests {
    use super::{compile, line_col};
    use crate::pattern::time::Rat;

    /// Onset times (cycles) and numbers in cycles `0..n`.
    fn events(text: &str, drums: bool, n: i64) -> Vec<(f64, f64)> {
        let c = compile(text, drums).unwrap().unwrap();
        c.pattern.onsets(Rat::ZERO, Rat::int(n)).iter().map(|h| (h.whole.0.to_f64(), h.val.num().unwrap_or(f64::NAN))).collect()
    }

    fn times(text: &str, n: i64) -> Vec<f64> {
        events(text, false, n).iter().map(|e| e.0).collect()
    }

    #[test]
    fn bare_and_call_forms_mean_the_same() {
        let bare = events("0 2 [4 5] ~", false, 1);
        assert_eq!(bare, vec![(0.0, 0.0), (0.25, 2.0), (0.5, 4.0), (0.625, 5.0)]);
        assert_eq!(events("n(\"0 2 [4 5] ~\")", false, 1), bare);
        assert_eq!(events("note('0 2 [4 5] ~')", false, 1), bare);
        assert_eq!(events("\"0 2 [4 5] ~\"", false, 1), bare);
        assert!(compile("", false).unwrap().is_none() && compile("  // nothing\n", false).unwrap().is_none());
    }

    #[test]
    fn methods_place_events_as_documented() {
        assert_eq!(times("n(\"0 1\").fast(2)", 1), vec![0.0, 0.25, 0.5, 0.75]);
        assert_eq!(times("n(\"0 1 2 3\").slow(2)", 1), vec![0.0, 0.5]);
        assert_eq!(times("n(\"0 1\").late(0.25)", 1), vec![0.25, 0.75]);
        assert_eq!(times("n(\"0 1\").early(1/4)", 1), vec![0.25, 0.75]);
        assert_eq!(events("n(\"0 1 2\").rev()", false, 1).iter().map(|e| e.1).collect::<Vec<_>>(), vec![2.0, 1.0, 0.0]);
        assert_eq!(times("n(\"0\").euclid(3,8)", 1), vec![0.0, 0.375, 0.75]);
        assert_eq!(times("n(\"0\").euclidRot(3,8,2)", 1), vec![0.125, 0.5, 0.75]);
        assert_eq!(times("n(\"0 1\").ply(2)", 1), vec![0.0, 0.25, 0.5, 0.75]);
        assert_eq!(times("n(\"0\").segment(4)", 1), vec![0.0, 0.25, 0.5, 0.75]);
        assert_eq!(times("n(\"0 1 2 3\").struct(\"t ~ t t\")", 1), vec![0.0, 0.5, 0.75]);
        assert_eq!(times("n(\"0 1 2 3\").mask(\"1 0 1 0\")", 1), vec![0.0, 0.5]);
        assert_eq!(times("n(\"0 1\").off(0.25, x => x.add(2))", 1), vec![0.0, 0.25, 0.5, 0.75]);
        assert_eq!(events("n(\"0 1\").add(\"<0 10>\")", false, 2).iter().map(|e| e.1).collect::<Vec<_>>(), vec![0.0, 1.0, 10.0, 11.0]);
        assert_eq!(events("n(\"5\").sub(2)", false, 1), vec![(0.0, 3.0)]);
        // every 3 cycles (the first of each three) fast(2).
        let per_cycle: Vec<usize> =
            (0..6).map(|c| times("n(\"0 1\").every(3, fast(2))", 6).iter().filter(|t| t.floor() as i64 == c).count()).collect();
        assert_eq!(per_cycle, vec![4, 2, 2, 4, 2, 2]);
        let last: Vec<usize> =
            (0..3).map(|c| times("n(\"0 1\").lastOf(3, x => x.fast(2))", 3).iter().filter(|t| t.floor() as i64 == c).count()).collect();
        assert_eq!(last, vec![2, 2, 4]);
        assert_eq!(times("n(\"0 1\").every(2, rev)", 1), vec![0.0, 0.5]);
        assert_eq!(times("stack(n(\"0\"), n(\"1 2\"))", 1), vec![0.0, 0.0, 0.5]);
        assert_eq!(times("cat(n(\"0\"), n(\"1 2\"))", 2), vec![0.0, 1.0, 1.5]);
        assert_eq!(times("seq(n(\"0\"), n(\"1 2\"))", 1), vec![0.0, 0.5, 0.75]);
        assert_eq!(times("fast(2, n(\"0\"))", 1), vec![0.0, 0.5], "a method as a function, the pattern last");
        assert_eq!(events("run(4)", false, 1).iter().map(|e| e.1).collect::<Vec<_>>(), vec![0.0, 1.0, 2.0, 3.0]);
        let g = compile("n(\"0 1\").gain(\"0.5\").legato(2)", false).unwrap().unwrap();
        let h = g.pattern.onsets(Rat::ZERO, Rat::ONE);
        assert_eq!((h[0].val.gain, h[0].val.legato), (0.5, 2.0));
    }

    #[test]
    fn mini_notation_operators_place_events() {
        assert_eq!(times("0*2 1", 1), vec![0.0, 0.25, 0.5]);
        assert_eq!(times("[0 1]/2", 2), vec![0.0, 1.0]);
        assert_eq!(times("0!3", 1).len(), 3);
        assert_eq!(times("0@3 1", 1), vec![0.0, 0.75]);
        assert_eq!(times("0 _ _ 1", 1), vec![0.0, 0.75]);
        assert_eq!(events("<0 1 2>", false, 4).iter().map(|e| e.1).collect::<Vec<_>>(), vec![0.0, 1.0, 2.0, 0.0]);
        assert_eq!(times("0, 1 2", 1), vec![0.0, 0.0, 0.5]);
        assert_eq!(times("x(3,8)", 1), vec![0.0, 0.375, 0.75]);
        assert_eq!(times("x!8", 1).len(), 8);
        assert_eq!(times("0*<1 2>", 2), vec![0.0, 1.0, 1.5]);
        assert_eq!(times("0(<3 5>,8)", 2).len(), 8);
        assert_eq!(times("0 . 1 2", 1), vec![0.0, 0.5, 0.75]);
        // ? and | are the same every time.
        let a = times("0*16?", 4);
        assert_eq!(a, times("0*16?", 4));
        assert!(a.len() > 16 && a.len() < 48);
        let choice = events("[0|1|2]*8", false, 4);
        assert_eq!(choice, events("[0|1|2]*8", false, 4));
        assert!(choice.iter().any(|e| e.1 != choice[0].1), "a choice varies");
    }

    /// Angle brackets nested and as arguments, in the mini-notation and in calls.
    #[test]
    fn alternation_works_nested_and_as_arguments() {
        let vals = |t: &str, drums: bool, n: i64| events(t, drums, n).iter().map(|e| e.1).collect::<Vec<_>>();
        // x(<3 5>,8): three hits, then five.
        assert_eq!(times("x(<3 5>,8)", 2), vec![0.0, 0.375, 0.75, 1.0, 1.25, 1.375, 1.625, 1.75]);
        assert_eq!(times("x(3,<8 4>)", 2), vec![0.0, 0.375, 0.75, 1.0, 1.5, 1.75], "E(3,4) is x.xx");
        assert_eq!(times("x(3,8,<0 2>)", 2), vec![0.0, 0.375, 0.75, 1.125, 1.5, 1.75]);
        // "0 2 4".add("<0 3>"): the first cycle as written, the second up three degrees.
        assert_eq!(vals("\"0 2 4\".add(\"<0 3>\")", false, 2), vec![0.0, 2.0, 4.0, 3.0, 5.0, 7.0]);
        assert_eq!(vals("n(\"0 2 4\").add(\"<0 3>\")", false, 2), vec![0.0, 2.0, 4.0, 3.0, 5.0, 7.0]);
        assert_eq!(vals("n(\"0 2 4\").add(\"<0 <3 5>>\")", false, 4), vec![0.0, 2.0, 4.0, 3.0, 5.0, 7.0, 0.0, 2.0, 4.0, 5.0, 7.0, 9.0]);
        // <[0 2] [4 5]>*2: both groups in each cycle.
        assert_eq!(events("<[0 2] [4 5]>*2", false, 1), vec![(0.0, 0.0), (0.25, 2.0), (0.5, 4.0), (0.75, 5.0)]);
        // Nested: the inner one advances each time the outer comes back to it.
        assert_eq!(vals("<0 <1 2>>", false, 4), vec![0.0, 1.0, 0.0, 2.0]);
        assert_eq!(vals("<0 [1 <2 3>]>", false, 4), vec![0.0, 1.0, 2.0, 0.0, 1.0, 3.0]);
        assert_eq!(vals("[0 <1 2>]*2", false, 1), vec![0.0, 1.0, 0.0, 2.0]);
        // As arguments of calls: patterned speeds, euclids, ply.
        assert_eq!(times("n(\"0\").fast(\"<1 2>\")", 2), vec![0.0, 1.0, 1.5]);
        assert_eq!(times("n(\"0\").euclid(\"<3 5>\", 8)", 2).len(), 8);
        assert_eq!(times("n(\"0 1\").ply(\"<1 2>\")", 2), vec![0.0, 0.5, 1.0, 1.25, 1.5, 1.75]);
        assert_eq!(vals("n(\"<0 2>(3,8)\")", false, 2), vec![0.0, 0.0, 0.0, 2.0, 2.0, 2.0]);
        // Drums too.
        assert_eq!(vals("s(\"<bd sd>*2\")", true, 1), vec![0.0, 1.0]);
        assert_eq!(vals("<bd [sd <hh oh>]>", true, 4), vec![0.0, 1.0, 7.0, 0.0, 1.0, 8.0]);
    }

    #[test]
    fn drums_read_names_and_numbers_and_explain_unknown_ones() {
        assert_eq!(events("bd*2 [~ sn]", true, 1), vec![(0.0, 0.0), (0.25, 0.0), (0.75, 1.0)]);
        assert_eq!(events("s(\"hh oh\")", true, 1), vec![(0.0, 7.0), (0.5, 8.0)]);
        assert_eq!(events("n(\"0 7\")", true, 1), vec![(0.0, 0.0), (0.5, 7.0)]);
        let e = compile("bd zz", true).err().unwrap();
        assert_eq!((e.msg.as_str(), e.at), ("unknown drum 'zz': bd sd rim cp lt mt ht hh oh rd cr tb sh cb", 3..5));
        assert_eq!(compile("x(3,8)", true).err().map(|e| e.msg), Some("x follows a drawn shape: drum tracks have none".into()));
        assert_eq!(compile("note(\"0\")", true).err().map(|e| e.at), Some(0..4));
        assert_eq!(compile("s(\"bd\")", false).err().map(|e| e.msg), Some("s() is for drum tracks: use note() or n() on an instrument track".into()));
    }

    #[test]
    fn unsupported_functions_are_errors_that_name_them() {
        let e = compile("n(\"0\").jux(rev)", false).err().unwrap();
        assert_eq!((e.msg.as_str(), e.at), ("not supported yet: .jux()", 7..10));
        assert_eq!(compile("chop(4, n(\"0\"))", false).err().map(|e| e.msg), Some("not supported yet: chop()".into()));
        assert_eq!(compile("n(\"0\").fast(\"a\")", false).err().map(|e| e.msg), Some("expected a number, not 'a'".into()));
        assert_eq!(compile("n(\"q\")", false).err().map(|e| e.at), Some(3..4));
        assert_eq!(compile("n(\"0\").every(2, 3)", false).err().map(|e| e.msg), Some("expected a function, like rev or x => x.fast(2)".into()));
        assert_eq!(compile("n(\"0\").fast()", false).err().map(|e| e.msg), Some(".fast() takes one argument".into()));
        assert!(compile("x.add(7)", false).unwrap().unwrap().uses_x);
        assert!(compile("\"x\".add(\"<0 2>\")", false).unwrap().unwrap().uses_x);
        assert!(!compile("n(\"0\").every(2, x => x.fast(2))", false).unwrap().unwrap().uses_x, "a lambda's own x");
        assert!(!compile("0 1", false).unwrap().unwrap().uses_x);
    }

    #[test]
    fn periods_count_the_cycles_before_a_repeat() {
        let period = |t: &str| compile(t, false).unwrap().unwrap().pattern.period();
        assert_eq!(period("0 1"), Some(Rat::ONE));
        assert_eq!(period("<0 1 2>"), Some(Rat::int(3)));
        assert_eq!(period("<0 <1 2>>"), Some(Rat::int(4)));
        assert_eq!(period("[0 1]/4"), Some(Rat::int(4)));
        assert_eq!(period("n(\"<0 1>\").every(3, rev)"), Some(Rat::int(6)));
        assert_eq!(period("0*<2 3>"), Some(Rat::int(2)));
        assert_eq!(period("0?"), None);
    }

    #[test]
    fn positions_read_as_lines_and_columns() {
        assert_eq!(line_col("ab\ncd", 4), (2, 2));
        assert_eq!(line_col("ab", 0), (1, 1));
    }
}
