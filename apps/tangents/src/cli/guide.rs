//! `tangents guide`: one page for an agent. The notation part is taken from the pattern
//! module's grammar and its tests (`pattern::mini`, `pattern::lower`, `pattern::tests`); a test
//! below checks that every example in it reads.

/// The examples the guide shows, with the kind of track each is for (checked by a test).
#[cfg(test)]
pub const EXAMPLES: &[(&str, bool)] = &[
    ("bd*4", true),
    ("bd*2 [~ sn]", true),
    ("bd*4, ~ sd ~ sd, hh*8", true),
    ("<bd [sd <hh oh>]>", true),
    ("s(\"hh*8\").degradeBy(0.3)", true),
    ("bd(3,8), ~ cp", true),
    ("0 2 [4 5] ~", false),
    ("<0 3 4 2>", false),
    ("c2 c2 eb2 g1", false),
    ("n(\"0 2 4 7\").fast(2)", false),
    ("n(\"0 ~ 0 3\").add(\"<0 -2>\").legato(0.5)", false),
    ("x(3,8)", false),
];

pub const GUIDE: &str = r#"tangents for agents
===================

THE MODEL
tangents is a small loop-based sketchpad. A project is one arrangement of N bars (a loop) at
one tempo, key and metre. It holds tracks: synth tracks (instruments whose notes come from
shapes drawn on a canvas and/or a code pattern), roll tracks (piano roll instruments), drum
tracks (a grid of rows: bd sd rim cp lt mt ht hh oh rd cr tb sh cb) and audio tracks. The
easiest way for you to make music is a code pattern on a synth or drum track: one line of
Strudel-style mini-notation, where ONE CYCLE = ONE BAR, repeating over the arrangement.

ADDRESSING
Projects: by id or by name (`tangents project list`). A project listed as damaged because its
tangents file is missing or cut short is made again from its history with
`tangents project recover <id>`. One file to take elsewhere: `tangents project export <project>
--out x.tgp`, and `tangents project import x.tgp` (always a new project). Tracks: by id or by name
(`tangents track list <project>`; ids are stable, names are what the app shows). Positions are
bar.beat.sixteenth from 1 (`2.3.1` = bar 2, beat 3). Numbers in a synth pattern are scale
degrees of the project's key (0 = the root at octave 3, 7 = an octave up in a 7-note scale,
-1 = below); named notes (c2, eb3, f#1) play as written (c3 = MIDI 48).

PATTERN NOTATION (mini-notation)
  a b c d        steps spread evenly over the bar          ~ or -    a rest
  [a b]          a group in one step                       a*2       twice as fast (a group too)
  a, b c         stack: play both layers at once           [a b]/2   half speed (over 2 bars)
  <a b c>        one per bar, in turn                       a!3       repeat; a@3  three steps long
  a(3,8)         Euclid: 3 hits over 8 steps (,rotation)   a _ _ b   _ holds the step before
  a?             dropped at random (a?0.3: 30%)            [a|b|c]   a random choice each time
  a . b c        `.` splits a bar into groups
Calls (Strudel style): n("0 2"), note("c3 e3"), s("bd hh") for drums, then .fast(2) .slow(2)
.rev() .add("<0 3>") .sub(2) .ply(2) .euclid(3,8) .every(4, fast(2)) .off(0.25, x => x.add(7))
.struct("t ~ t t") .mask("1 0 1 1") .degradeBy(0.3) .sometimes(x => x.fast(2)) .gain(0.7)
.legato(0.5) .late(0.125); stack(...), cat(...), seq(...), run(4). Unknown functions are
errors that name them (nothing is skipped). On a synth track `x` is the pitch of the shapes
drawn on its canvas where the step starts, e.g. x(3,8) (no shapes: silent; drums have none).
Drums (names or row numbers; aliases kick sn snare hat ch clap crash ride):
  bd*4                       four on the floor
  bd*2 [~ sn]                kick kick, snare on the off half
  bd*4, ~ sd ~ sd, hh*8      kick, backbeat snare, eighth hats (one line, three layers)
  <bd [sd <hh oh>]>          a different step each bar
  bd(3,8), ~ cp              tresillo kick, clap on 2 and 4
  s("hh*8").degradeBy(0.3)   hats with some dropped
Notes (synth tracks):
  0 2 [4 5] ~                degrees: root, third, a quick fifth-sixth, rest
  <0 3 4 2>                  one chord root a bar
  c2 c2 eb2 g1               named notes, as written
  n("0 2 4 7").fast(2)       an arpeggio twice a bar
  n("0 ~ 0 3").add("<0 -2>").legato(0.5)   a bassline moving down every other bar
Check before applying: `tangents pattern check "<text>" --kind drums|notes` (no project
needed; an error says what and where, with a caret).

SAFE WORKFLOW
  export D=/some/scratch/dir                       # always a data folder of your own
  tangents --data-dir $D project new "night drive"
  tangents --data-dir $D state "night drive"        # orient: tracks, ids, patterns, history
  tangents --data-dir $D pattern set "night drive" drums "bd*4, ~ sd ~ sd, hh*8"
  tangents --data-dir $D pattern set "night drive" synth "c2*4 . eb2 g1"
  tangents --data-dir $D render "night drive"       # what plays, bar by bar, as text
  tangents --data-dir $D bounce "night drive" --out mix.wav   # levels: silent? too loud?
  tangents --data-dir $D undo "night drive"         # one step back (history: the steps)
Editing a project you did not make writes a NEW VERSION of it ("<name> v2", printed; keep
using that name) and leaves the original alone; --in-place edits the original. Each edit is
one undo step labelled "agent: …" and is saved at once (the app sees it when it opens the
project). A project the running app has open is refused (close it there, or work on a
version). --dry-run runs an edit without writing anything. --json gives JSON (--compact: one
line). Every command: `tangents <command> --help`; all of them: `tangents commands`.

MCP
`tangents mcp --data-dir <DIR>` serves the same commands as MCP tools over stdio, for an agent
host to start: `pattern set` is the tool pattern_set, its arguments by name, its result the
--json output. The data folder and --in-place are given when the server starts, not by a tool.
Give file arguments (bounce, screenshot, session_export) as absolute paths.

EXIT CODES
  0 ok · 1 the command failed (message on stderr as `error: …`) · 2 usage error
"#;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_example_in_the_guide_reads() {
        for (text, drums) in EXAMPLES {
            assert!(GUIDE.contains(text), "the guide shows {text}");
            let c = crate::pattern::compile(text, *drums);
            assert!(matches!(c, Ok(Some(_))), "{text}: {c:?}");
        }
        // The calls it names are supported.
        for f in ["fast(2)", "slow(2)", "rev()", "ply(2)", "euclid(3,8)", "degradeBy(0.3)", "gain(0.7)", "legato(0.5)", "late(0.125)"] {
            let t = format!("n(\"0 1\").{f}");
            assert!(crate::pattern::compile(&t, false).is_ok(), "{t}");
        }
        for t in [
            "n(\"0 1\").add(\"<0 3>\")",
            "n(\"0 1\").every(4, fast(2))",
            "n(\"0 1\").off(0.25, x => x.add(7))",
            "n(\"0 1\").struct(\"t ~ t t\")",
            "n(\"0 1\").mask(\"1 0 1 1\")",
            "n(\"0 1\").sometimes(x => x.fast(2))",
            "stack(n(\"0\"), n(\"1\"))",
            "cat(n(\"0\"), n(\"1\"))",
            "seq(n(\"0\"), n(\"1\"))",
            "run(4)",
            "0 ~ 1 - 2",
            "[0 1]/2",
            "0!3",
            "0@3 1",
            "0 _ _ 1",
            "0?0.3 1",
            "[0|1|2]*2",
            "0(3,8,2)",
            "note(\"c3 e3\")",
        ] {
            assert!(crate::pattern::compile(t, false).is_ok(), "{t}");
        }
        for t in ["kick sn snare hat ch clap crash ride", "0 7", "s(\"bd hh\")"] {
            assert!(crate::pattern::compile(t, true).is_ok(), "{t}");
        }
    }
}
