//! The settings panel: ⌘ , opens and closes it; every long explanation starts as its tldr; and
//! unfolds on a click; the typography starts folded; no text in it is under the floor; its rows
//! share one label column and sub-options sit one indent step in.

use super::{INDENT, SMALL};
use crate::app::look_feel::{LookMsg, SettingsTab};
use crate::app::{Message, Tangents};
use crate::look::Look;
use crate::state::Popup;
use crate::ui::theme;
use crate::ui::theme_rules::Role;
use iced::Rectangle;
use iced::keyboard::{self, Key, Location, Modifiers, key};

fn look(m: LookMsg) -> Message {
    Message::Look(m)
}

fn comma(m: Modifiers) -> Message {
    let k = Key::Character(",".into());
    Message::Key(keyboard::Event::KeyPressed {
        key: k.clone(),
        modified_key: k,
        physical_key: key::Physical::Code(key::Code::Comma),
        location: Location::Standard,
        modifiers: m,
        text: None,
        repeat: false,
    })
}

/// Every text the window shows, with its bounds, in order.
fn texts(l: &mut Look) -> Vec<(String, Rectangle)> {
    struct Texts(Vec<(String, Rectangle)>);
    impl iced::advanced::widget::Operation for Texts {
        fn traverse(&mut self, operate: &mut dyn FnMut(&mut dyn iced::advanced::widget::Operation)) {
            operate(self);
        }
        fn text(&mut self, _id: Option<&iced::advanced::widget::Id>, bounds: Rectangle, text: &str) {
            self.0.push((text.to_string(), bounds));
        }
    }
    let mut found = Texts(Vec::new());
    l.operate(&mut found);
    found.0
}

/// The panel's texts: those from its first tab's label on, inside the panel's room at the
/// main screen's right (see `settings_side`; the layers over the window come after it).
fn panel(l: &mut Look) -> Vec<(String, Rectangle)> {
    let all = texts(l);
    let at = all.iter().position(|(t, _)| *t == SettingsTab::AudioMidi.label().to_uppercase()).unwrap_or_else(|| panic!("the tabs in {all:?}"));
    let left = l.app.view.window_size().width - crate::app::settings_side::ROOM_W;
    all[at..].iter().filter(|(_, b)| b.x >= left).cloned().collect()
}

fn find(all: &[(String, Rectangle)], s: &str) -> Rectangle {
    all.iter().find(|(t, _)| t == s).map(|(_, b)| *b).unwrap_or_else(|| panic!("{s} in {:?}", all.iter().map(|t| &t.0).collect::<Vec<_>>()))
}

fn open(tab: SettingsTab) -> Option<Look> {
    open_with(tab, None)
}

/// So, on the settings a store holds.
fn open_with(tab: SettingsTab, store: Option<crate::model::project::Store>) -> Option<Look> {
    let Ok(mut l) = Look::new(Tangents::boot(store)) else {
        eprintln!("no GPU: skipped");
        return None;
    };
    let _ = l.app.update(Message::Toggle(Popup::Settings));
    let _ = l.app.update(look(LookMsg::Tab(tab)));
    l.settle(&[]);
    Some(l)
}

#[test]
fn cmd_comma_opens_the_settings_and_closes_them_again() {
    let mut a = crate::app::roll::tests_support::app();
    assert!(a.view.popup.is_none());
    let _ = a.update(comma(Modifiers::COMMAND));
    assert_eq!(a.view.popup, Some(Popup::Settings));
    let _ = a.update(comma(Modifiers::COMMAND));
    assert!(a.view.popup.is_none(), "again: closed");
    // Shift or no modifier: nothing.
    let _ = a.update(comma(Modifiers::COMMAND | Modifiers::SHIFT));
    let _ = a.update(comma(Modifiers::empty()));
    assert!(a.view.popup.is_none());
    // Escape closes it as before.
    let _ = a.update(comma(Modifiers::COMMAND));
    let _ = a.update(Message::Escape);
    assert!(a.view.popup.is_none());
}

#[test]
fn every_long_explanation_starts_as_its_tldr_and_unfolds_on_a_click() {
    let Some(mut l) = open(SettingsTab::LookFeel) else { return };
    let all = panel(&mut l);
    let labels = all.iter().filter(|(t, _)| t == "tldr;").count();
    assert_eq!(labels, l.app.tldrs().len(), "one tldr; for each long text");
    let full = "colours stay readable: the pickers only give backgrounds that keep text at 7:1 (dim 4.5:1) and accents at 3:1 on the background.";
    assert!(!all.iter().any(|(t, _)| t == full), "folded: the summary only");
    // The label sits at the left, on the summary's first row.
    let summary = "whatever you pick, text stays easy to read: colours that would not are left out.";
    let (mark, words) = (find(&all, "tldr;"), find(&all, summary));
    assert!(mark.x < words.x && (mark.y - words.y).abs() <= 2.0, "{mark:?} {words:?}");
    assert!(words.height <= 2.0 * theme::sz(super::BODY) * 1.3 + 1.0, "two rows at most: {words:?}");
    // A click on it: the full text under the summary.
    let c = words.center();
    l.step(&format!("click={},{}", c.x, c.y)).unwrap();
    assert_eq!(l.app.look.notes, vec!["colours"], "a click unfolds it");
    l.settle(&[]);
    let all = panel(&mut l);
    let below = find(&all, full);
    assert!(below.y > find(&all, summary).y && find(&all, "tldr;").y < below.y);
    // Again: folded.
    let _ = l.app.update(look(LookMsg::Note("colours")));
    l.settle(&[]);
    assert!(!panel(&mut l).iter().any(|(t, _)| t == full));
    // Every other one unfolds and folds too.
    for id in l.app.tldrs() {
        let before = panel(&mut l).len();
        let _ = l.app.update(look(LookMsg::Note(id)));
        l.settle(&[]);
        assert_eq!(panel(&mut l).len(), before + 1, "{id}: its full text");
        let _ = l.app.update(look(LookMsg::Note(id)));
    }
}

/// Auto-automate's row and its explanation: only where the app has it, and the shipped app does
/// as its switch says, whatever the prefs file asks for.
#[test]
fn auto_automates_row_is_there_only_where_the_app_has_it() {
    use crate::app::autoauto::AUTO_AUTOMATE_AVAILABLE;
    use crate::model::project::{Prefs, Store};
    let dir = crate::tempdir::TempDir::new("auto-automate-row");
    let mut text = serde_json::to_value(Prefs::default()).unwrap();
    text["theme"]["auto_automate_off"] = false.into();
    std::fs::write(dir.join("prefs.json"), text.to_string()).unwrap();
    let Some(mut l) = open_with(SettingsTab::LookFeel, Some(Store::new(dir.to_path_buf()))) else { return };
    assert_eq!(l.app.auto.available, AUTO_AUTOMATE_AVAILABLE, "as shipped");
    for there in [AUTO_AUTOMATE_AVAILABLE, false, true] {
        l.app.auto.available = there;
        l.settle(&[]);
        let all = panel(&mut l);
        assert_eq!(all.iter().any(|(t, _)| t.contains("auto-automate")), there, "its row");
        assert_eq!(all.iter().any(|(t, _)| t.contains("scope catches it")), there, "its explanation");
        assert_eq!(l.app.tldrs().contains(&"auto-automate"), there);
        // The rest of its group stays.
        assert!(all.iter().any(|(t, _)| t == "automation") && all.iter().any(|(t, _)| t == "events lane"));
    }
}

#[test]
fn the_typography_starts_folded() {
    let Some(mut l) = open(SettingsTab::LookFeel) else { return };
    let all = panel(&mut l);
    assert!(all.iter().any(|(t, _)| t == "typography"));
    assert!(!all.iter().any(|(t, _)| t == "kerning" || t == "reset typography"), "folded");
    // (A tall window: the group is the tab's last.)
    l.step("size=1440x2400").unwrap();
    let all = panel(&mut l);
    let c = find(&all, "typography").center();
    l.step(&format!("click={},{}", c.x, c.y)).unwrap();
    assert!(l.app.look.type_open, "a click unfolds it");
    l.settle(&[]);
    let all = panel(&mut l);
    assert!(all.iter().any(|(t, _)| t == "kerning") && all.iter().any(|(t, _)| t == "reset typography"), "unfolded");
}

#[test]
fn no_text_in_the_panel_is_under_the_floor() {
    let Some(mut l) = open(SettingsTab::AudioMidi) else { return };
    l.app.phone_start(std::net::IpAddr::V4(std::net::Ipv4Addr::LOCALHOST));
    let _ = l.app.update(look(LookMsg::TypeFold));
    for id in l.app.tldrs() {
        let _ = l.app.update(look(LookMsg::Note(id)));
    }
    let _ = l.app.update(look(LookMsg::Open(Role::Accent)));
    // A text's line is 1.3 of its size: under the floor's, it is smaller than the floor.
    let least = theme::sz(SMALL) * 1.3 - 0.5;
    for tab in SettingsTab::ALL {
        let _ = l.app.update(look(LookMsg::Tab(tab)));
        if tab == SettingsTab::LookFeel {
            let _ = l.app.update(look(LookMsg::Open(Role::Accent)));
        }
        l.settle(&[]);
        let all = panel(&mut l);
        assert!(all.len() > 10, "{tab:?}: {all:?}");
        let small: Vec<_> = all.iter().filter(|(_, b)| b.height < least).collect();
        assert!(small.is_empty(), "{tab:?}: under {SMALL} pt: {small:?}");
    }
}

#[test]
fn the_rows_share_one_label_column_and_sub_options_sit_one_step_in() {
    let Some(mut l) = open(SettingsTab::LookFeel) else { return };
    let _ = l.app.update(look(LookMsg::TypeFold));
    let _ = l.app.update(look(LookMsg::Open(Role::Background)));
    l.settle(&[]);
    let all = panel(&mut l);
    let labels =
        ["mode", "depth", "colour by", "autorepeat", "in piano rolls", "wrap round", "events lane", "marks", "scroll", "ripples", "sound", "font", "kerning"];
    let x = find(&all, "mode").x;
    for s in labels {
        assert!((find(&all, s).x - x).abs() < 0.5, "{s} on the label column: {} vs {x}", find(&all, s).x);
    }
    // The group headings, the notes and the tldr; labels start on the same line too.
    for s in ["theme", "note colours", "drawing", "timing", "tldr;", "canvas shapes made modulation curves are drawn dotted in it."] {
        assert!((find(&all, s).x - x).abs() < 0.5, "{s}: {} vs {x}", find(&all, s).x);
    }
    // The open picker sits one step in.
    let rule = find(&all, "hatched: text would not read on it");
    assert!((rule.x - (x + INDENT)).abs() < 0.5, "one indent: {} vs {}", rule.x, x + INDENT);
    // On the audio tab: the remote's choosers and readouts on the same column.
    let _ = l.app.update(look(LookMsg::Tab(SettingsTab::AudioMidi)));
    l.settle(&[]);
    let all = panel(&mut l);
    for s in ["output", "input", "rate", "buffer", "dead zone", "remote", "out"] {
        assert!((find(&all, s).x - x).abs() < 0.5, "{s}: {} vs {x}", find(&all, s).x);
    }
}

/// The tabs' words at both ends of the panel, inside it and apart; a press shows a tab.
#[test]
fn the_three_tabs_fit_and_choose() {
    let Some(mut l) = open(SettingsTab::AudioMidi) else { return };
    l.step("size=960x640").unwrap();
    for t in SettingsTab::ALL {
        let all = panel(&mut l);
        let at = SettingsTab::ALL.map(|t| find(&all, &t.label().to_uppercase()));
        assert!(at.windows(2).all(|w| w[0].x + w[0].width + 16.0 <= w[1].x), "{at:?}");
        assert!(at[0].x >= 960.0 - super::PANEL_W - theme::OUTER && at[2].x + at[2].width <= 960.0, "{at:?}");
        let c = find(&all, &t.label().to_uppercase()).center();
        l.step(&format!("click={},{}", c.x, c.y)).unwrap();
        assert_eq!(l.app.look.tab, t);
    }
}
