use super::*;
use crate::model::render::render;
use std::collections::HashMap;

const Q: i64 = 960;
const BAR: i64 = 4 * Q;

fn n(pitch: u8, start: i64, length: i64, velocity: u8) -> FileNote {
    FileNote { start, pitch, length, velocity }
}

fn cx(total: i64) -> Context<'static> {
    Context { bar: BAR, total, grid: Grid::default(), root: 0, mode: "minor", free: true }
}

/// What the shapes render on their grid, each through its detail (as `render_for` plays them),
/// against the file's notes; the grid notes against the details.
fn round_trip(notes: &[FileNote], c: &Context) -> Shaped {
    let s = shape_channel(notes, 0, c);
    let grid_notes: Vec<NoteKey> =
        render(&s.shapes, &ScaleMap::new(s.scale.0, &s.scale.1), s.grid.steps_in(c.bar), c.total).into_iter().map(|r| r.key).collect();
    let mut at: Vec<NoteKey> = s.notes.iter().map(Detail::at).collect();
    at.sort();
    assert_eq!(grid_notes, at, "the shapes render the grid notes the details name");
    let to: HashMap<NoteKey, (NoteKey, u8)> = s.notes.iter().map(|d| (d.at(), (d.key(), d.velocity()))).collect();
    let mut played: Vec<(NoteKey, u8)> = grid_notes.iter().map(|g| to[g]).collect();
    played.sort();
    let mut file: Vec<(NoteKey, u8)> = notes.iter().map(|n| (n.key(), n.velocity)).collect();
    file.sort_by_key(|(k, v)| (*k, std::cmp::Reverse(*v)));
    file.dedup_by_key(|x| x.0);
    file.sort();
    if s.lost == 0 {
        assert_eq!(played, file, "the file, note for note, velocities too");
    }
    s
}

/// Notes drawn other than they sound (off the grid, or off the track's scale).
fn drawn_otherwise(s: &Shaped) -> usize {
    s.notes.iter().filter(|d| d.at() != d.key()).count()
}

fn voice_pitches(s: &Shaped) -> Vec<Vec<u8>> {
    voices(&s.notes.iter().map(Detail::at).collect::<Vec<_>>()).iter().map(|v| v.iter().map(|k| k.pitch).collect()).collect()
}

#[test]
fn a_bass_line_on_the_grid_is_drawn_as_it_plays() {
    // C minor eighths and a held note, a repeated pitch, a rest.
    let notes = [n(36, 0, Q / 2, 100), n(36, Q / 2, Q / 2, 90), n(39, Q, Q, 80), n(43, 3 * Q, Q, 110)];
    let s = round_trip(&notes, &cx(BAR));
    assert_eq!((s.grid, s.scale.clone(), drawn_otherwise(&s), s.voices), (Grid::default(), (0, "minor".into()), 0, 1));
    assert_eq!(s.shapes.len(), 3, "the repeated pitch and the rest begin shapes");
}

#[test]
fn humanised_starts_and_staccato_lengths_play_as_the_file_has_them() {
    // Sleng-teng-like: sixteenths a few ticks early or late, each shorter than a sixteenth.
    let notes = [n(37, 0, 200, 118), n(38, 240, 206, 127), n(38, 480, 218, 121), n(38, 728, 200, 124), n(37, 960, 190, 121), n(43, 2888, 134, 112)];
    let s = round_trip(&notes, &Context { root: 2, mode: "major", ..cx(BAR) });
    assert_eq!(s.grid, Grid::default(), "the pushes are within a sixty-fourth of a sixteenth's line");
    assert_eq!(s.scale, (2, "major".into()), "C#, D and G are in D major");
    let s = round_trip(&notes, &cx(BAR));
    assert_eq!(s.scale, (0, "chromatic".into()), "no common mode on C holds C# and D");
    assert_eq!(drawn_otherwise(&s), 6, "drawn a sixteenth long on the lines, played as the file");
    assert_eq!(s.lost, 0);
}

#[test]
fn triplets_and_far_off_notes_choose_a_grid_that_holds_them() {
    let triplets = [n(60, 0, Q / 3, 1), n(62, Q / 3, Q / 3, 1), n(63, 2 * Q / 3, Q / 3, 1)];
    assert_eq!(round_trip(&triplets, &cx(BAR)).grid, grid_of(12));
    // Two notes 30 ticks apart fall on one sixteenth: a finer grid keeps them apart.
    let close = [n(60, 0, 30, 1), n(60, 30, 30, 1)];
    let s = round_trip(&close, &cx(BAR));
    assert_eq!((s.grid, s.lost), (grid_of(64), 0));
    let chromatic = [n(60, 0, Q, 1), n(61, Q, Q, 1), n(64, 2 * Q, Q, 1), n(65, 3 * Q, Q / 2, 1), n(66, 3 * Q + Q / 2, Q / 2, 1)];
    assert_eq!(round_trip(&chromatic, &cx(BAR)).scale, (0, "chromatic".into()));
}

#[test]
fn chords_split_into_voices_top_to_bottom_and_none_is_dropped() {
    // Off-beat skank chords, then a two-note chord, over a held bass note in the same channel.
    let mut notes = vec![n(36, 0, 2 * Q, 100)];
    for b in [1, 3] {
        for p in [60, 63, 67] {
            notes.push(n(p, b * Q, 168, 80 + p));
        }
    }
    notes.extend([n(65, 2 * Q + Q / 2, 168, 70), n(62, 2 * Q + Q / 2, 168, 70)]);
    let s = round_trip(&notes, &cx(BAR));
    assert_eq!((s.notes.len(), s.lost, s.doubled), (notes.len(), 0, 0), "no chord note dropped");
    assert_eq!(s.voices, 4, "the bass and three chord lines");
    assert_eq!(voice_pitches(&s), vec![vec![36], vec![67, 65, 67], vec![63, 62, 63], vec![60, 60]], "the bass sounded first, then top to bottom");
    let doubled = [n(60, 0, Q, 90), n(60, 0, Q, 100)];
    let s = round_trip(&doubled, &cx(BAR));
    assert_eq!((s.notes.len(), s.doubled, s.notes[0].velocity()), (1, 1, 100), "a note the file has twice plays once, the louder");
}

#[test]
fn a_long_line_is_many_shapes_one_section_at_most_each() {
    // Twenty bars of legato sixteenths on one voice.
    let notes: Vec<FileNote> = (0..20 * 16).map(|k| n(48 + [0u8, 2, 3, 5][(k % 4) as usize], k * Q / 4, Q / 4, 90)).collect();
    let s = round_trip(&notes, &cx(20 * BAR));
    for sh in &s.shapes {
        let (t0, t1, ..) = sh.bounds().unwrap_or_default();
        assert_eq!((t0 / 16.0).floor(), ((t1 - 1e-9) / 16.0).floor(), "a shape {t0}..{t1} across a section line");
    }
    assert_eq!(s.shapes.len(), 5);
}

#[test]
fn a_track_that_keeps_its_scale_and_grid_draws_on_them_and_plays_the_file() {
    let c = Context { free: false, grid: grid_of(8), ..cx(BAR) };
    let notes = [n(37, 10, Q - 10, 100), n(36, Q, Q, 100)];
    let s = round_trip(&notes, &c);
    assert_eq!((s.grid, s.scale.clone()), (grid_of(8), (0, "minor".into())));
    let d = s.notes.iter().find(|d| d.key() == notes[0].key()).expect("the C# is played as the file has it");
    assert_eq!(d.at(), NoteKey { pitch: 36, start: 0, length: Q }, "drawn on the C below, the push on the line");
}

#[test]
fn the_key_is_the_one_holding_most() {
    let g_minor = [n(43, 0, 4 * Q, 1), n(46, 0, Q, 1), n(50, 0, Q, 1), n(45, 0, Q, 1), n(48, 0, Q, 1)];
    assert_eq!(key_of(g_minor.iter()), (7, "minor"));
    let d_major = [n(50, 0, 4 * Q, 1), n(54, 0, Q, 1), n(57, 0, Q, 1), n(61, 0, Q, 1)];
    assert_eq!(key_of(d_major.iter()), (2, "major"));
}

#[test]
fn many_notes_shape_quickly() {
    // About the Bach index's size: 23 000 notes over 450 bars, three to a chord.
    let notes: Vec<FileNote> = (0..7700).flat_map(|k| [60u8, 64, 67].map(|p| n(p + (k % 5) as u8, k * 225, 200, 80))).collect();
    let t = std::time::Instant::now();
    let s = shape_channel(&notes, 0, &cx(460 * BAR));
    assert!(t.elapsed().as_secs_f64() < 2.0, "{:?}", t.elapsed());
    assert_eq!(s.notes.len() + s.lost, notes.len());
}
