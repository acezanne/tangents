//! A project's own words about itself (the project panel, see `app::project_panel`): its tags,
//! its notes and a short to-do list. Kept in its tangents file, never in the session and never
//! part of the music's undo history (the history keeps them cleared, see `history`); a new
//! version takes the tags, the notes and the open to-dos along.
//!
//! A to-do has a stable id and may carry a picture of what it is about (see `app::todo_pick`):
//! the region of the window it points at and a capture of it, a PNG in the project's `todos`
//! folder named after the to-do's id. A deleted to-do's file goes with it; a new version takes
//! the files of the open to-dos it takes.

use serde::{Deserialize, Serialize};

/// One to-do: a line of text, done or not.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Todo {
    /// Unique in the project.
    pub id: u64,
    pub text: String,
    #[serde(default)]
    pub done: bool,
    /// When it was made (unix seconds).
    #[serde(default)]
    pub created: i64,
    /// What it points at in the window, when it was made from a capture.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub region: Option<Region>,
    /// The capture's image, a path in the project's folder (`todos/<id>.png`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shot: Option<String>,
    /// Where in the app it was made ("canvas · project panel"), when made from a capture.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub context: Option<String>,
    /// The recorded session it is about, by id, when made on that one's page.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mixdown: Option<String>,
    /// Where in it, seconds from its start, when it says.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub at: Option<f64>,
}

/// A rectangle of the window as fractions of its size (0 … 1 each way, so it can be shown again
/// in a window of another size), and the window's size then (logical points).
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Region {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
    #[serde(default)]
    pub win_w: f32,
    #[serde(default)]
    pub win_h: f32,
}

impl Region {
    /// `(x, y, w, h)` in points of a window `win_w` × `win_h`, as fractions of it (clamped into
    /// it).
    pub fn of(r: (f32, f32, f32, f32), win_w: f32, win_h: f32) -> Region {
        let (ww, wh) = (win_w.max(1.0), win_h.max(1.0));
        let x = (r.0 / ww).clamp(0.0, 1.0);
        let y = (r.1 / wh).clamp(0.0, 1.0);
        Region { x, y, w: (r.2 / ww).clamp(0.0, 1.0 - x), h: (r.3 / wh).clamp(0.0, 1.0 - y), win_w, win_h }
    }

    /// The region in points of a window `win_w` × `win_h` (scaled by its fractions).
    pub fn in_window(&self, win_w: f32, win_h: f32) -> (f32, f32, f32, f32) {
        (self.x * win_w, self.y * win_h, self.w * win_w, self.h * win_h)
    }
}

/// The folder in a project where the to-dos' captures are kept.
pub const SHOTS_DIR: &str = "todos";

/// The path of to-do `id`'s capture, in its project's folder.
pub fn shot_path(id: u64) -> String {
    format!("{SHOTS_DIR}/{id}.png")
}

/// The capture files of `before` that `after` no longer names (to be removed from disk).
pub fn shots_gone(before: &[Todo], after: &[Todo]) -> Vec<String> {
    before.iter().filter_map(|t| t.shot.clone()).filter(|s| !after.iter().any(|a| a.shot.as_deref() == Some(s.as_str()))).collect()
}

/// Whether `rel` is a capture path a to-do may name (inside the `todos` folder, no way out).
pub fn shot_path_ok(rel: &str) -> bool {
    rel.strip_prefix(SHOTS_DIR).and_then(|r| r.strip_prefix('/')).is_some_and(|f| !f.is_empty() && !f.contains(['/', '\\']) && !f.starts_with('.'))
}

/// The longest tag (characters).
pub const TAG_MAX: usize = 32;

/// A tag as kept: lowercase, trimmed, inner runs of space made one, at most [`TAG_MAX`]
/// characters; none when nothing is left.
pub fn tag(s: &str) -> Option<String> {
    let t: String = s.split_whitespace().collect::<Vec<_>>().join(" ").to_lowercase().chars().take(TAG_MAX).collect();
    (!t.is_empty()).then_some(t)
}

/// Adds tag `s` (made a tag) unless it is there; true if added.
pub fn add_tag(tags: &mut Vec<String>, s: &str) -> bool {
    match tag(s) {
        Some(t) if !tags.contains(&t) => {
            tags.push(t);
            true
        }
        _ => false,
    }
}

/// The next free to-do id.
pub fn next_id(todos: &[Todo]) -> u64 {
    todos.iter().map(|t| t.id).max().map_or(1, |m| m + 1)
}

/// Adds a to-do with `text` (trimmed; nothing when empty), open, at the end of the open ones.
/// Its id.
pub fn add_todo(todos: &mut Vec<Todo>, text: &str, now: i64) -> Option<u64> {
    let text = text.trim();
    if text.is_empty() {
        return None;
    }
    let id = next_id(todos);
    let at = todos.iter().position(|t| t.done).unwrap_or(todos.len());
    todos.insert(at, Todo { id, text: text.to_string(), done: false, created: now, region: None, shot: None, context: None, mixdown: None, at: None });
    Some(id)
}

/// Sets to-do `id`'s text; emptied, it is deleted.
pub fn edit_todo(todos: &mut Vec<Todo>, id: u64, text: &str) {
    let text = text.trim();
    if text.is_empty() {
        todos.retain(|t| t.id != id);
    } else if let Some(t) = todos.iter_mut().find(|t| t.id == id) {
        t.text = text.to_string();
    }
}

/// Marks to-do `id` done or open: a done one sinks below the open ones (to the top of the done
/// ones), one opened again rises to the end of the open ones.
pub fn set_done(todos: &mut Vec<Todo>, id: u64, done: bool) {
    let Some(i) = todos.iter().position(|t| t.id == id) else { return };
    let mut t = todos.remove(i);
    t.done = done;
    let first_done = todos.iter().position(|t| t.done).unwrap_or(todos.len());
    todos.insert(first_done, t);
}

/// The to-dos a new version takes along: the open ones.
pub fn carried(todos: &[Todo]) -> Vec<Todo> {
    todos.iter().filter(|t| !t.done).cloned().collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tags_are_lowercase_trimmed_and_once() {
        let mut t = Vec::new();
        assert!(add_tag(&mut t, "  Dub  Techno "));
        assert!(!add_tag(&mut t, "dub techno"), "once");
        assert!(!add_tag(&mut t, "   "), "nothing");
        assert_eq!(t, vec!["dub techno"]);
        assert_eq!(tag(&"x".repeat(80)).unwrap().len(), TAG_MAX);
    }

    #[test]
    fn todos_are_made_edited_done_and_deleted() {
        let mut l = Vec::new();
        let a = add_todo(&mut l, "kick too loud", 1).unwrap();
        let b = add_todo(&mut l, " bass at bar 9 ", 2).unwrap();
        assert_eq!(add_todo(&mut l, "  ", 3), None);
        assert_ne!(a, b);
        assert_eq!(l[1].text, "bass at bar 9");
        // Done: it sinks below the open ones.
        set_done(&mut l, a, true);
        assert_eq!(l.iter().map(|t| t.id).collect::<Vec<_>>(), vec![b, a]);
        assert!(l[1].done);
        // A new one goes in above the done ones.
        let c = add_todo(&mut l, "chorus", 4).unwrap();
        assert_eq!(l.iter().map(|t| t.id).collect::<Vec<_>>(), vec![b, c, a]);
        // Opened again: back to the end of the open ones.
        set_done(&mut l, a, false);
        assert_eq!(l.iter().map(|t| t.id).collect::<Vec<_>>(), vec![b, c, a]);
        assert!(!l[2].done);
        edit_todo(&mut l, c, "the chorus lifts");
        assert_eq!(l[1].text, "the chorus lifts");
        // Emptied: gone. Ids stay unique.
        edit_todo(&mut l, c, "");
        assert_eq!(l.len(), 2);
        assert!(add_todo(&mut l, "new", 5).unwrap() > a.max(b));
        set_done(&mut l, b, true);
        assert_eq!(carried(&l).iter().map(|t| t.text.as_str()).collect::<Vec<_>>(), vec!["kick too loud", "new"]);
    }

    #[test]
    fn a_todo_reads_back_with_room_for_a_capture() {
        let t = Todo { id: 3, text: "x".into(), done: true, created: 9, region: Some(Region { x: 0.1, y: 0.2, w: 0.3, h: 0.4, win_w: 960.0, win_h: 640.0 }), shot: Some(shot_path(3)), context: Some("canvas".into()), mixdown: Some("5e".into()), at: Some(83.25) };
        let back: Todo = serde_json::from_str(&serde_json::to_string(&t).unwrap()).unwrap();
        assert_eq!(back, t);
        let old: Todo = serde_json::from_str(r#"{"id":1,"text":"y"}"#).unwrap();
        assert!(!old.done && old.region.is_none() && old.shot.is_none() && old.mixdown.is_none() && old.at.is_none());
        assert!(!serde_json::to_string(&old).unwrap().contains("mixdown"), "written as before");
    }

    #[test]
    fn a_region_is_kept_as_fractions_and_scales_to_another_window() {
        let r = Region::of((96.0, 64.0, 192.0, 128.0), 960.0, 640.0);
        assert_eq!((r.x, r.y, r.w, r.h), (0.1, 0.1, 0.2, 0.2));
        assert_eq!(r.in_window(960.0, 640.0), (96.0, 64.0, 192.0, 128.0));
        assert_eq!(r.in_window(1920.0, 1280.0), (192.0, 128.0, 384.0, 256.0));
        // Past the window: clamped into it.
        let r = Region::of((900.0, -10.0, 200.0, 100.0), 960.0, 640.0);
        assert!(r.x + r.w <= 1.0 && r.y == 0.0);
    }

    #[test]
    fn capture_paths_stay_in_their_folder_and_go_with_their_todos() {
        assert_eq!(shot_path(7), "todos/7.png");
        assert!(shot_path_ok("todos/7.png"));
        for bad in ["todos/", "todos/../x.png", "../todos/1.png", "todos/a/b.png", "other/1.png", "todos/.hidden"] {
            assert!(!shot_path_ok(bad), "{bad}");
        }
        let mut l = Vec::new();
        let a = add_todo(&mut l, "a", 1).unwrap();
        let b = add_todo(&mut l, "b", 1).unwrap();
        for t in &mut l {
            t.shot = Some(shot_path(t.id));
        }
        let before = l.clone();
        l.retain(|t| t.id != a);
        assert_eq!(shots_gone(&before, &l), vec![shot_path(a)]);
        assert!(shots_gone(&before, &before).is_empty());
        let _ = b;
    }
}
