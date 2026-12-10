use super::*;

#[test]
fn fill_is_the_dropped_midi_files_rule() {
    use crate::midi_file::{FileNote, Fit, place};
    let notes = [(0, 100), (300, 200), (450, 100)];
    let file_notes: Vec<FileNote> = notes.iter().map(|&(start, length)| FileNote { start, pitch: 60, length, velocity: 100 }).collect();
    for (file, arr) in [(480, 1920), (480, 700), (1920, 480), (480, 480)] {
        let ours: Vec<(i64, i64)> = fill(&notes, file, arr).into_iter().map(|(_, s, l)| (s, l)).collect();
        let theirs: Vec<(i64, i64)> = place(&file_notes, file, arr, Fit::Fill, 480).into_iter().map(|n| (n.start, n.length)).collect();
        assert_eq!(ours, theirs, "{file} into {arr}");
    }
}
