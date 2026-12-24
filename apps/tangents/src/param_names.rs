//! What a hosted instrument's parameter names say about them.

/// A name without a leading one-letter scene/part prefix (`A `, `B `) and, unless
/// `keep_digits`, without its digits.
pub fn family(name: &str, keep_digits: bool) -> String {
    let lower = name.to_lowercase();
    let mut words: Vec<&str> = lower.split_whitespace().collect();
    if words.len() > 1 && words.first().is_some_and(|w| w.len() == 1) {
        words.remove(0);
    }
    words.join(" ").chars().filter(|c| keep_digits || !c.is_ascii_digit()).collect()
}

/// Hosts expose a parameter per MIDI controller (`MIDI CC 74`, `CC 1 [Mod Wheel]`, pitch bend,
/// aftertouch) so plugins can be automated through them; they are not the instrument's own.
pub fn is_midi_proxy(name: &str) -> bool {
    let n = family(name, true);
    n.starts_with("midi cc")
        || n.starts_with("cc ")
        || n.starts_with("ctrl ")
        || n.contains("midi cc")
        || n.starts_with("pitch bend")
        || n.starts_with("pitchbend")
        || n.contains("aftertouch")
        || n.starts_with("program change")
}
