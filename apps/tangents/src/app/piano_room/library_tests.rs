//! The library's search over the room (see `library_view`): opened by ⌘U and by its button,
//! focus in its field, closed by escape, ✕ and a press beside it; words, a random selection,
//! notes; the arrows and enter; a piece opened as a dropped file is.

use super::library_view::{FIELD_ID, FindMsg, How};
use super::{RoomMsg, Tangents};
use crate::app::Message;
use crate::library::Library;
use crate::look::Look;
use iced::keyboard::{self, Key, Location, Modifiers, key::Code, key::Physical};
use std::path::Path;
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};

/// The checkout's library, its notes read (once for every test).
fn lib() -> Option<Arc<Library>> {
    static LIB: OnceLock<Option<Arc<Library>>> = OnceLock::new();
    LIB.get_or_init(|| {
        let d = Path::new(env!("CARGO_MANIFEST_DIR")).join("assets").join("library");
        let l = Arc::new(Library::load(&d).ok()?);
        l.build_melodic();
        Some(l)
    })
    .clone()
}

fn app(with: bool) -> Option<Tangents> {
    crate::piano_samples::ensure(true);
    let (studio, projects, _) = crate::app::Projects::boot(None);
    let mut a = Tangents::with(studio, projects);
    a.dialogs = false;
    let _ = a.update(Message::Room(RoomMsg::Enter));
    a.finish_slide();
    if with {
        a.room.library_override = Some(lib()?);
    }
    Some(a)
}

macro_rules! need {
    ($e:expr) => {
        match $e {
            Some(x) => x,
            None => {
                eprintln!("no library (or no graphics adapter) here: skipped");
                return;
            }
        }
    };
}

fn find(a: &mut Tangents, m: FindMsg) {
    let _ = a.update(Message::Room(RoomMsg::Find(m)));
}

fn press(k: Key, code: Code, mods: Modifiers) -> keyboard::Event {
    keyboard::Event::KeyPressed {
        key: k.clone(),
        modified_key: k,
        physical_key: Physical::Code(code),
        location: Location::Standard,
        modifiers: mods,
        text: None,
        repeat: false,
    }
}

fn cmd() -> Modifiers {
    if cfg!(target_os = "macos") { Modifiers::LOGO } else { Modifiers::CTRL }
}

#[test]
fn the_shortcut_opens_it_and_escape_the_cross_and_the_shortcut_close_it() {
    let mut a = need!(app(true));
    assert!(!a.room.find.open);
    let _ = a.update(Message::Key(press(Key::Character("u".into()), Code::KeyU, cmd())));
    assert!(a.room.find.open, "⌘u opens it");
    // Its keys: taken before the field (escape would only let the focus go).
    let keys = a.find_keys().expect("open: its keys");
    let esc = keys(&Key::Named(keyboard::key::Named::Escape), Modifiers::default());
    assert!(matches!(esc, Some(Message::Room(RoomMsg::Find(FindMsg::Close)))));
    let again = keys(&Key::Character("u".into()), cmd());
    assert!(matches!(again, Some(Message::Room(RoomMsg::Find(FindMsg::Close)))));
    // Letters are the field's (nothing taken), backspace too while there is no note.
    assert!(keys(&Key::Character("b".into()), Modifiers::default()).is_none());
    assert!(keys(&Key::Named(keyboard::key::Named::Backspace), Modifiers::default()).is_none());
    // Left and right are the field's until a tile is highlighted.
    assert!(keys(&Key::Named(keyboard::key::Named::ArrowLeft), Modifiers::default()).is_none());
    find(&mut a, FindMsg::Close);
    assert!(!a.room.find.open && a.find_keys().is_none());
    find(&mut a, FindMsg::Open);
    assert!(a.room.find.open, "the button's message opens it");
    // Leaving the room closes it.
    let _ = a.update(Message::Room(RoomMsg::Leave));
    assert!(!a.room.find.open);
}

#[test]
fn without_a_library_nothing_opens_and_the_button_is_inert() {
    let mut a = need!(app(false));
    assert!(a.library().is_none());
    let _ = a.update(Message::Key(press(Key::Character("u".into()), Code::KeyU, cmd())));
    find(&mut a, FindMsg::Open);
    assert!(!a.room.find.open, "no library: nothing opens");
}

#[test]
fn words_give_tiles_enter_opens_the_first_as_a_dropped_file_would() {
    let mut a = need!(app(true));
    find(&mut a, FindMsg::Open);
    find(&mut a, FindMsg::Query("bwv 772".into()));
    assert_eq!(a.room.find.how, How::Words);
    let l = lib().unwrap();
    let first = a.room.find.tiles[0].piece;
    assert_eq!(l.pieces[first].catalogue.as_deref(), Some("BWV 772"));
    find(&mut a, FindMsg::Submit);
    assert!(!a.room.find.open, "opening closes it");
    let path = l.path(first).unwrap();
    assert_eq!(a.room.file_path.as_deref(), Some(path.as_path()));
    assert!(a.room.file.is_some() && a.room.schedule.is_some(), "loaded and playing");
    assert_eq!(a.room.find.piece.as_deref(), Some(l.pieces[first].id.as_str()));
    let name = a.room.file_name.clone().unwrap();
    assert!(name.contains("bach") && name == name.to_lowercase(), "{name}");
    // The same as the file dropped: the same schedule.
    let dropped = super::midi_play::Schedule::read(&std::fs::read(&path).unwrap()).unwrap();
    assert_eq!(a.room.schedule.as_ref().map(|s| s.events.len()), Some(dropped.events.len()));
    // A file dropped after is no library piece.
    let dir = crate::tempdir::TempDir::new("tangents-room-library");
    let other = dir.join("tune.mid");
    std::fs::write(&other, super::midi_play::test_file()).unwrap();
    let _ = a.update(Message::Audio(crate::app::audio::AudioMsg::Dropped(other)));
    assert!(a.room.find.piece.is_none());
}

#[test]
fn enter_with_nothing_typed_picks_at_random_and_again_picks_others() {
    let mut a = need!(app(true));
    find(&mut a, FindMsg::Open);
    find(&mut a, FindMsg::Submit);
    assert_eq!(a.room.find.how, How::Random);
    let one: Vec<usize> = a.room.find.tiles.iter().map(|t| t.piece).collect();
    assert_eq!(one.len(), super::library_view::RANDOM);
    assert!(a.room.find.open, "a random selection opens nothing");
    find(&mut a, FindMsg::Submit);
    let two: Vec<usize> = a.room.find.tiles.iter().map(|t| t.piece).collect();
    assert_eq!(two.len(), super::library_view::RANDOM);
    assert_ne!(one, two);
}

#[test]
fn the_arrows_and_tab_move_the_highlight_and_enter_opens_it() {
    let mut a = need!(app(true));
    find(&mut a, FindMsg::Open);
    find(&mut a, FindMsg::Query("beethoven".into()));
    let n = a.room.find.tiles.len();
    assert!(n >= 6, "{n}");
    let cols = a.find_geo().cols;
    find(&mut a, FindMsg::Move(0, 1));
    assert_eq!(a.room.find.highlight, Some(0), "the first arrow highlights the first tile");
    find(&mut a, FindMsg::Move(0, 1));
    assert_eq!(a.room.find.highlight, Some(cols));
    find(&mut a, FindMsg::Move(1, 0));
    assert_eq!(a.room.find.highlight, Some(cols + 1));
    find(&mut a, FindMsg::Move(-1, -1));
    assert_eq!(a.room.find.highlight, Some(0));
    find(&mut a, FindMsg::Tab(true));
    assert_eq!(a.room.find.highlight, Some(n - 1), "shift-tab wraps");
    find(&mut a, FindMsg::Tab(false));
    assert_eq!(a.room.find.highlight, Some(0));
    find(&mut a, FindMsg::Move(1, 0));
    let want = a.room.find.tiles[1].piece;
    let keys = a.find_keys().unwrap();
    assert!(keys(&Key::Named(keyboard::key::Named::ArrowLeft), Modifiers::default()).is_some(), "highlighted: left and right move it");
    find(&mut a, FindMsg::Submit);
    let l = lib().unwrap();
    assert_eq!(a.room.find.piece.as_deref(), Some(l.pieces[want].id.as_str()));
}

/// Notes `from..from + n` of piece `id`'s top voice (as the matcher reads it), played into the
/// search now, `shift` semitones away.
fn play_incipit(a: &mut Tangents, id: &str, from: usize, n: usize, shift: i8) {
    let l = lib().unwrap();
    let c = l.melodic().unwrap();
    let k = l.find(id).unwrap();
    let s = (0..c.starts.len()).find(|s| c.streams[*s].work as usize == k && c.streams[*s].kind == crate::library::melody::VOICE).unwrap();
    let t0 = Instant::now();
    for j in c.starts[s] as usize + from..c.starts[s] as usize + from + n {
        let at = t0 + Duration::from_secs_f64(f64::from(c.t[j]) / crate::library::melody::TICK as f64 * 0.4);
        a.find_heard(c.p[j].saturating_add_signed(shift), at);
    }
    a.find_refresh();
}

#[test]
fn notes_find_their_piece_first_where_they_are_and_words_narrow_them() {
    let mut a = need!(app(true));
    find(&mut a, FindMsg::Open);
    let l = lib().unwrap();
    let id = l.pieces.iter().find(|p| p.source == "Mutopia" && p.catalogue.as_deref() == Some("BWV 772")).unwrap().id.clone();
    play_incipit(&mut a, &id, 0, 8, 5);
    assert_eq!(a.room.find.how, How::Notes);
    let top = &a.room.find.tiles[0];
    assert_eq!(l.pieces[top.piece].catalogue.as_deref(), Some("BWV 772"), "transposed, found");
    let (place, tick) = top.at.expect("where the notes matched");
    assert!(place < 0.02 && tick >= 0);
    // Words and notes both filter.
    let before = a.room.find.tiles.len();
    find(&mut a, FindMsg::Query("beethoven".into()));
    assert!(a.room.find.tiles.iter().all(|t| l.pieces[t.piece].composer.contains("Beethoven")));
    assert!(a.room.find.tiles.len() < before);
    find(&mut a, FindMsg::Query("bach".into()));
    assert_eq!(l.pieces[a.room.find.tiles[0].piece].catalogue.as_deref(), Some("BWV 772"));
    // Backspace in the empty field takes the last note; with fewer than three, no note search.
    find(&mut a, FindMsg::Query(String::new()));
    let keys = a.find_keys().unwrap();
    assert!(matches!(
        keys(&Key::Named(keyboard::key::Named::Backspace), Modifiers::default()),
        Some(Message::Room(RoomMsg::Find(FindMsg::RemoveNote)))
    ));
    find(&mut a, FindMsg::RemoveNote);
    assert_eq!(a.room.find.notes.len(), 7);
    find(&mut a, FindMsg::ClearNotes);
    assert!(a.room.find.notes.is_empty() && a.room.find.tiles.is_empty());
}

#[test]
fn opening_a_note_match_starts_the_piece_at_the_match() {
    let mut a = need!(app(true));
    find(&mut a, FindMsg::Open);
    // The Pathétique's slow movement, some way in.
    play_incipit(&mut a, "mutopia-295", 40, 10, 0);
    let l = lib().unwrap();
    let i = a.room.find.tiles.iter().position(|t| l.pieces[t.piece].id == "mutopia-295").expect("found");
    let (place, tick) = a.room.find.tiles[i].at.unwrap();
    assert!(place > 0.01, "some way in: {place}");
    find(&mut a, FindMsg::Pick(i));
    let f = a.room.file.as_ref().expect("playing");
    let pos = f.position();
    // The first note at or after the match, less the lead-in.
    let timed = a.room.timed.as_ref().unwrap();
    let src = timed.source.as_ref().unwrap();
    let want = timed.events.iter().zip(&src.ticks).find(|(e, t)| e.kind == 0x90 && **t >= tick).map(|(e, _)| e.at).unwrap();
    assert!((pos - (want - super::midi_play::LEAD_IN).max(0.0)).abs() < 0.3, "{pos} {want}");
}

#[test]
fn the_capture_refers_to_a_library_piece_by_its_id() {
    use super::capture::Line;
    let l = Line::File { id: 0, path: "/x/a.mid".into(), hash: "00".into(), size: 1, mtime: 2, lib: Some("mutopia-295".into()) };
    let s = serde_json::to_string(&l).unwrap();
    assert!(s.contains("\"lib\":\"mutopia-295\""), "{s}");
    let back: Line = serde_json::from_str(&s).unwrap();
    assert_eq!(back, l);
    // A file of no library: no `lib` written; older lines read.
    let plain = Line::File { id: 0, path: "/x/a.mid".into(), hash: "00".into(), size: 1, mtime: 2, lib: None };
    assert!(!serde_json::to_string(&plain).unwrap().contains("lib"));
}

/// The room drawn offscreen, at 960×640, the library given.
fn window() -> Option<Look> {
    let a = app(true)?;
    let mut look = Look::new(a).ok()?;
    look.step("scale=1").ok()?;
    look.step("size=960x640").ok()?;
    look.settle(&[]);
    Some(look)
}

fn focused(look: &mut Look) -> Option<String> {
    struct F(Option<String>);
    impl iced::advanced::widget::Operation for F {
        fn traverse(&mut self, operate: &mut dyn FnMut(&mut dyn iced::advanced::widget::Operation)) {
            operate(self);
        }
        fn focusable(
            &mut self,
            id: Option<&iced::advanced::widget::Id>,
            _bounds: iced::Rectangle,
            state: &mut dyn iced::advanced::widget::operation::Focusable,
        ) {
            if state.is_focused() {
                self.0 = Some(format!("{id:?}"));
            }
        }
    }
    let mut f = F(None);
    look.operate(&mut f);
    f.0
}

#[test]
fn in_the_window_the_field_has_the_focus_typing_searches_and_a_press_beside_it_closes_it() {
    let mut look = need!(window());
    look.step("key=cmd+u").unwrap();
    assert!(look.app.room.find.open);
    let f = focused(&mut look).expect("a field has the focus");
    assert!(f.contains(FIELD_ID), "{f}");
    // Letters go to the field (the room's keys play nothing).
    look.step("type=bwv 846").unwrap();
    assert_eq!(look.app.room.find.query, "bwv 846");
    assert!(look.app.room.typed.is_empty(), "no note typed");
    assert!(!look.app.room.find.tiles.is_empty());
    // The overlay's own area does not close it; the room's floor does.
    let g = look.app.find_geo();
    let inside = look.press_messages(iced::Point::new(g.left + g.w / 2.0, g.top + 30.0));
    assert!(!inside.iter().any(|m| matches!(m, Message::Room(RoomMsg::Find(FindMsg::Close)))));
    look.step("key=escape").unwrap();
    assert!(!look.app.room.find.open, "escape closes it, though the field had the focus");
    look.step("key=cmd+u").unwrap();
    // High on the left, over the room's back wall: nothing there.
    let beside = look.press_messages(iced::Point::new(8.0, 300.0));
    assert!(beside.iter().any(|m| matches!(m, Message::Room(RoomMsg::Find(FindMsg::Close)))), "{beside:?}");
}

#[test]
fn the_button_opens_it_and_the_cross_closes_it() {
    let mut look = need!(window());
    look.step("msg=piano-room:file").unwrap();
    // The library button's message, as the panel makes it.
    let _ = look.app.update(Message::Room(RoomMsg::Find(FindMsg::Open)));
    look.settle(&[]);
    assert!(look.app.room.find.open);
    let g = look.app.find_geo();
    // The ✕ at the field's right end.
    let at = iced::Point::new(g.left + g.w - 26.0, g.top + 30.0);
    look.step(&format!("click={},{}", at.x, at.y)).unwrap();
    assert!(!look.app.room.find.open, "the cross closes it");
}

#[test]
fn closed_it_does_nothing_and_open_and_idle_it_asks_for_no_frames() {
    let mut look = need!(window());
    let a = &look.app;
    assert!(!a.room.find.open && a.find_keys().is_none());
    look.step("key=cmd+u").unwrap();
    look.step("type=op 13").unwrap();
    look.settle(&[]);
    let now = Instant::now() + Duration::from_secs(5);
    let (want, made) = look.after_redraw(now);
    assert_ne!(want, Some(iced::window::RedrawRequest::NextFrame), "no frame after frame while idle");
    assert!(made <= 1, "{made} messages at rest");
}

#[test]
fn a_tile_says_how_long_ago_a_piece_was_composed_only_where_the_library_has_the_year() {
    use super::library_view::foot_words;
    let l = need!(lib());
    let now = chrono::DateTime::parse_from_rfc3339("2026-12-23T12:00:00Z").unwrap().timestamp();
    let k = l.find("mutopia-295").expect("the pathétique's slow movement");
    let mut p = l.pieces[k].clone();
    assert_eq!(p.composed, None);
    let (length, when) = foot_words(&p, &l.infos[k], now);
    assert!(length.contains(':'), "its length: {length}");
    assert_eq!(when, None, "no year: nothing");
    p.composed = Some(1798);
    assert_eq!(foot_words(&p, &l.infos[k], now), (length.clone(), Some("228 years ago".into())));
    p.composed = Some(2100);
    assert_eq!(foot_words(&p, &l.infos[k], now), (length, None), "a year to come: nothing");
    // The manifest without the year reads and writes as it did.
    let json = serde_json::to_string(&l.pieces[k]).unwrap();
    assert!(!json.contains("composed"));
}

#[test]
fn the_tiles_pictures_are_the_pieces_notes_read_once_and_let_go_with_the_search() {
    let mut a = need!(app(true));
    let l = lib().unwrap();
    find(&mut a, FindMsg::Open);
    let t0 = Instant::now();
    find(&mut a, FindMsg::Query("fugue".into()));
    eprintln!("24 pictures read and made in {:?}", t0.elapsed());
    let shown: Vec<usize> = a.room.find.tiles.iter().map(|t| t.piece).collect();
    assert_eq!(shown.len(), super::library_view::MAX_TILES);
    for k in &shown {
        let p = a.room.find.pictures.get(k).expect("a picture for each tile");
        let n = &p.notes[0];
        assert!(!n.notes.is_empty() && n.notes.len() <= crate::library::notes::MOST && n.pcs.len() == n.notes.len());
        assert!(n.notes.iter().all(|v| v.iter().all(|x| (0.0..=1.0).contains(x))), "inside the picture");
        let total = l.infos[*k].notes as usize;
        assert!(total > crate::library::notes::MOST || n.notes.len() == total, "all of a short piece's notes");
    }
    // The same words again: nothing is made anew (a picture kept stays as it was put).
    a.room.find.pictures.get_mut(&shown[0]).unwrap().bars = 7;
    find(&mut a, FindMsg::Query("fugue ".into()));
    assert_eq!(a.room.find.pictures[&shown[0]].bars, 7);
    find(&mut a, FindMsg::Close);
    assert!(a.room.find.pictures.is_empty());
}
