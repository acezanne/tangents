//! A project's own words about itself (the project panel, see `app::project_panel`): its tags,
//! its notes and a short to-do list. Kept in its tangents file, never in the session and never
//! part of the music's undo history (the history keeps them cleared, see `history`); a new
//! version takes the tags, the notes and the open to-dos along.
//!
//! A to-do has a stable id and may later carry a picture of what it is about (a region of the
//! window and an image file): the fields are here already, so that needs no change of format.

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
    /// What it points at in the window (logical points), when it was made from a capture.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub region: Option<Region>,
    /// The capture's image, a path in the project's folder.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shot: Option<String>,
}

/// A rectangle of the window, logical points.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Region {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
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
    todos.insert(at, Todo { id, text: text.to_string(), done: false, created: now, region: None, shot: None });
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
        let t = Todo { id: 3, text: "x".into(), done: true, created: 9, region: Some(Region { x: 1.0, y: 2.0, w: 3.0, h: 4.0 }), shot: Some("todo/3.png".into()) };
        let back: Todo = serde_json::from_str(&serde_json::to_string(&t).unwrap()).unwrap();
        assert_eq!(back, t);
        let old: Todo = serde_json::from_str(r#"{"id":1,"text":"y"}"#).unwrap();
        assert!(!old.done && old.region.is_none() && old.shot.is_none());
    }
}
