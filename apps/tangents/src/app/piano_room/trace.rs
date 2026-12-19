//! A trace of what the room's sound is told to do, for when the ear disagrees with the tests.
//!
//! Off unless the app is started with `TANGENTS_ROOM_TRACE=1` in its environment; then a line
//! goes to stderr for each thing that can start, stop or cut a sound in the room: a player
//! opened or closed (and on which output), the metronome's beats set or ended (and on which
//! player), a scrubbed click, a note by hand, a capture played again or stopped, every note let
//! go, a region of the grid begun; and, looked at every tick, anything a player did on its own
//! account: its instruments silenced (every held note cut), its transport running, its clicks.
//! Each line begins with the output clock in milliseconds (`soundcraft_playback::clock`).

use soundcraft_playback::Player;
use std::sync::OnceLock;

/// Whether the trace is on (read once).
pub fn on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| std::env::var("TANGENTS_ROOM_TRACE").is_ok_and(|v| !v.is_empty() && v != "0"))
}

/// A line of the trace (nothing while it is off).
pub fn say(what: std::fmt::Arguments<'_>) {
    if on() {
        eprintln!("[room {:>11.3} ms] {what}", soundcraft_playback::clock::now_ns() as f64 / 1e6);
    }
}

/// A player, as the trace names it: its output, rate and buffer.
pub fn who(p: &Player) -> String {
    let buffer = p.device_buffer_running.or(p.device_buffer).map_or_else(|| "?".to_string(), |b| b.to_string());
    format!("\"{}\" {} Hz, buffer {buffer}{}", p.device_name, p.device_rate, if p.silent { ", silent" } else { "" })
}

/// What a player was last seen doing: (instruments silenced, clicks begun, transport playing).
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Seen(u64, u64, bool);

/// What `p` (called `name`) did since `seen`, said.
pub fn watch(name: &str, p: &Player, seen: &mut Seen) {
    if !on() {
        return;
    }
    let now = Seen(p.resets(), p.clicks(), p.is_playing());
    if now.0 != seen.0 {
        say(format_args!("{name} player: its instruments were silenced {} time(s) (every held note cut; {} so far)", now.0 - seen.0, now.0));
    }
    if now.1 != seen.1 {
        say(format_args!("{name} player: {} click(s) begun ({} so far)", now.1 - seen.1, now.1));
    }
    if now.2 != seen.2 {
        say(format_args!("{name} player: its transport is {}", if now.2 { "playing" } else { "stopped" }));
    }
    *seen = now;
}
