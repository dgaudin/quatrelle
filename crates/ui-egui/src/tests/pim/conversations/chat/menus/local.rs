// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! UI tests: what Quatrelle keeps of a Teams conversation on this computer only. The menu puts
//! the favourite, the notifications, the mute and the archive under their own heading, said to
//! hold only here; no text lets anyone think Teams or its members are told; the first setting
//! made brings a note, once for good (a preference); the list's view of the archived and its star
//! say whose they are; the ribbon says the same. With `QUATRELLE_FRAME_PNG` set to a folder, the
//! section and the note are painted there, light and dark.

use quatrelle_engine::model::pim::teams::ChatFilter;

use super::super::super::super::list::follow_up::{Textures, frame_with_size};
use super::teams::teams_room;
use super::*;
use crate::panes::conversations::menus::{HEADING, HOVER, NOTE, local_texts};

const OTHER: &str = "19:other@thread.v2";

fn drawn_rect(ctx: &egui::Context, a: &mut MailApp, text: &str) -> Option<egui::Rect> {
    let drawn = super::super::settled_at(ctx, a, (SIZE.0, SIZE.1));
    super::super::off_ribbon(a, drawn).into_iter().find(|(t, _)| t == text).map(|(_, r)| r)
}

/// Under their heading, after what the service has: the heading, then the four entries.
#[test]
fn teams_local_entries_sit_under_their_heading() {
    let (mut a, dir, _, ctx) = teams_room("teams-local-heading");
    right_click(&ctx, &mut a, "Budget talk", "Hide");
    assert!(here(&ctx, &mut a, "Only in Quatrelle"), "the heading");
    let hide = drawn_rect(&ctx, &mut a, "Hide").expect("Hide").top();
    let heading = drawn_rect(&ctx, &mut a, "Only in Quatrelle").expect("heading").top();
    assert!(hide < heading, "what Teams has comes first");
    for wanted in ["Add to Favorites", "Quatrelle's notifications", "Archive"] {
        let at = drawn_rect(&ctx, &mut a, wanted).unwrap_or_else(|| panic!("{wanted:?} in the menu")).top();
        assert!(at > heading, "{wanted:?} is under the heading");
    }
    // The service's entries aren't under it, and a service's Notifications isn't offered here.
    assert!(!here(&ctx, &mut a, "Notifications"), "only Quatrelle's own");
    assert!(HOVER.contains("only holds in Quatrelle"));
    let _ = std::fs::remove_dir_all(dir);
}

/// No text of this section lets anyone think Teams, its application or the other members are told
/// of a setting made here; each says it stays in Quatrelle or on this computer.
#[test]
fn no_text_says_teams_is_told() {
    let texts = local_texts();
    assert!(texts.len() >= 8, "the texts are listed: {texts:?}");
    for t in &texts {
        let low = t.to_lowercase();
        for word in ["tell", "told", "inform", "notified", "sent to", "everyone", "other members", "alert"] {
            assert!(!low.contains(word), "{t:?} must not say {word:?}");
        }
    }
    for t in [HOVER, NOTE] {
        let low = t.to_lowercase();
        assert!(low.contains("this computer") && (low.contains("don't") || low.contains("doesn't")), "{t:?}");
    }
    assert_eq!(HEADING, "Only in Quatrelle");
    // In French too: nothing says Teams is warned.
    for t in &texts {
        let fr = crate::i18n::tr(crate::i18n::Lang::from_code("fr").expect("French"), t);
        let low = fr.to_lowercase();
        for word in ["prévien", "averti", "informé", "notifié", "tout le monde"] {
            assert!(!low.contains(word), "{fr:?} must not say {word:?}");
        }
    }
}

/// The note comes with the first setting made, says it stays here, and "Got it" ends it for good:
/// the preference is kept, and a second setting brings nothing.
#[test]
fn the_first_local_setting_shows_the_note_once() {
    let (mut a, dir, _, ctx) = teams_room("teams-local-note");
    assert!(!here(&ctx, &mut a, "Got it"), "no setting yet, no note");
    a.session.run("teams.setFavorite", &json!({"chat": OTHER, "on": true})).unwrap();
    assert!(here(&ctx, &mut a, NOTE), "the note: {NOTE}");
    assert!(here(&ctx, &mut a, "Got it"));
    let at = settled_text_at(&ctx, &mut a, "Got it", size()).expect("the button");
    click(&ctx, &mut a, at);
    assert!(a.session.prefs.teams_local_noted, "kept as a preference");
    assert!(!here(&ctx, &mut a, "Got it"), "gone");
    // It is in the saved preferences, so it stays gone after a restart.
    let saved = serde_json::to_string(&a.session.prefs).unwrap();
    let back: quatrelle_engine::Prefs = serde_json::from_str(&saved).unwrap();
    assert!(back.teams_local_noted);
    a.session.run("teams.setArchived", &json!({"chat": OTHER, "on": true})).unwrap();
    assert!(!here(&ctx, &mut a, "Got it"), "not again");
    let _ = std::fs::remove_dir_all(dir);
}

/// The archived view is named for what it is, and a favourite's row has its star.
#[test]
fn the_archived_view_and_the_star_say_quatrelle() {
    let (mut a, dir, _, ctx) = teams_room("teams-local-view");
    a.session.run("teams.setFavorite", &json!({"chat": OTHER, "on": true})).unwrap();
    a.session.run("teams.setArchived", &json!({"chat": OTHER, "on": true})).unwrap();
    a.session.run("teams.filter", &json!({"filter": ChatFilter::Archived.code()})).unwrap();
    assert!(here(&ctx, &mut a, "Archived in Quatrelle"), "the list names its view");
    assert!(here(&ctx, &mut a, "Budget talk"));
    assert!(!here(&ctx, &mut a, "Archived"), "not the service's word");
    let _ = std::fs::remove_dir_all(dir);
}

/// The ribbon says the same: Quatrelle's notifications, the archive, the favourite, and the
/// filter's views.
#[test]
fn the_ribbon_names_the_local_buttons() {
    let (mut a, dir, _, ctx) = teams_room("teams-local-ribbon");
    a.ui.tab = crate::RibbonTab::Home;
    let all = super::super::settled_at(&ctx, &mut a, (SIZE.0, SIZE.1));
    let ribbon = a.ui.ribbon_rect.unwrap_or(egui::Rect::NOTHING);
    let on: Vec<String> = all.into_iter().filter(|(_, r)| ribbon.contains_rect(*r)).map(|(t, _)| t).collect();
    for wanted in ["Quatrelle's notifications", "Archive", "Add to Favorites"] {
        assert!(on.iter().any(|t| t == wanted), "{wanted:?} on the ribbon: {on:?}");
    }
    let at = settled_text_at(&ctx, &mut a, "Filter", size()).expect("the button");
    click(&ctx, &mut a, at);
    assert!(here(&ctx, &mut a, "Archived in Quatrelle") && here(&ctx, &mut a, "Favorites in Quatrelle"), "the filter's views");
    let at = settled_text_at(&ctx, &mut a, "Archived in Quatrelle", size()).expect("the entry");
    click(&ctx, &mut a, at);
    assert_eq!(a.session.teams.filter.code(), "archived");
    let _ = std::fs::remove_dir_all(dir);
}

/// A mute picked in the menu is for a time from now, set on the chat.
#[test]
fn a_mute_from_the_menu_is_for_a_time() {
    let (mut a, dir, _, ctx) = teams_room("teams-local-mute");
    right_click(&ctx, &mut a, "Budget talk", "Hide");
    let at = settled_text_at(&ctx, &mut a, "Quatrelle's notifications", size()).expect("the entry");
    click(&ctx, &mut a, at);
    let at = settled_text_at(&ctx, &mut a, "Mute", size()).expect("Mute");
    click(&ctx, &mut a, at);
    let at = settled_text_at(&ctx, &mut a, "For 1 hour", size()).expect("an hour");
    click(&ctx, &mut a, at);
    let until = a.session.teams.local.get(OTHER).map_or(0, |c| c.muted_until);
    assert_eq!(until, a.session.clock.now + 3_600, "muted for an hour from now");
    let _ = std::fs::remove_dir_all(dir);
}

/// The section and the note, painted light and dark.
#[test]
fn the_local_section_and_the_note_render() {
    let (mut a, dir, _, ctx) = teams_room("teams-local-render");
    let mut tex = Textures::default();
    let pictures = std::env::var_os("QUATRELLE_FRAME_PNG").map(std::path::PathBuf::from);
    for (dark, theme) in [(false, "light"), (true, "dark")] {
        a.ui.dark = Some(dark);
        egui::Popup::close_all(&ctx);
        right_click(&ctx, &mut a, "Budget talk", "Hide");
        let png = pictures.as_ref().map(|d| d.join(format!("teams-local-menu-{theme}.png")));
        let (_, shapes) = frame_with_size(&ctx, &mut a, &mut tex, vec![], png, SIZE);
        let drawn = texts_of(&shapes);
        for w in ["Only in Quatrelle", "Add to Favorites", "Quatrelle's notifications", "Archive"] {
            assert!(drawn.iter().any(|(t, _)| t == w), "{w:?} in the {theme} section: {drawn:?}");
        }
        egui::Popup::close_all(&ctx);
        a.session.prefs.teams_local_noted = false;
        a.session.run("teams.setFavorite", &json!({"chat": OTHER, "on": true})).unwrap();
        for _ in 0..6 {
            frame_with_size(&ctx, &mut a, &mut tex, vec![], None, SIZE);
        }
        let png = pictures.as_ref().map(|d| d.join(format!("teams-local-note-{theme}.png")));
        let (_, shapes) = frame_with_size(&ctx, &mut a, &mut tex, vec![], png, SIZE);
        let drawn = texts_of(&shapes);
        for w in [NOTE, "Got it"] {
            assert!(drawn.iter().any(|(t, _)| t.contains(w)), "{w:?} in the {theme} note: {drawn:?}");
        }
    }
    let _ = std::fs::remove_dir_all(dir);
}

/// Found in the final review (M2): a Teams message's reminder, set here, comes due in the
/// Reminders window: Open Item goes to Conversations and to its message there, by the commands
/// Teams' list and search use (Talk's never asked); unnamed, its conversation is called Teams.
#[test]
fn a_teams_reminder_opens_its_message() {
    use quatrelle_engine::model::pim::teams::{self as model, LocalChat, SetReminder};
    let (mut a, dir, jobs, ctx) = teams_room("teams-local-reminder");
    let now = crate::Services::clock(&*a.services).0;
    let due = SetReminder { room: OTHER.into(), message: "m9".into(), at: now - 60 };
    let chats = vec![LocalChat { chat: OTHER.into(), reminders: vec![due], ..LocalChat::default() }];
    a.session.teams_apply(model::Event::LocalSettings { chats, answered: false });
    a.session.module = quatrelle_engine::Module::Mail;
    let drawn = super::super::settled_at(&ctx, &mut a, (SIZE.0, SIZE.1));
    assert!(drawn.iter().any(|(t, _)| t.starts_with("Reminder: message in Budget talk")), "its line in {drawn:?}");
    let at = settled_text_at(&ctx, &mut a, "Open Item", size()).expect("Open Item drawn");
    jobs.borrow_mut().clear();
    click(&ctx, &mut a, at);
    assert_eq!(a.session.module, quatrelle_engine::Module::Conversations);
    assert_eq!(a.session.teams.open.as_deref(), Some(OTHER));
    let found: Vec<(String, String)> = jobs
        .borrow()
        .iter()
        .filter_map(|j| match j {
            Job::Teams { job: model::Job::Find { chat, message } } => Some((chat.clone(), message.clone())),
            Job::Talk { .. } => panic!("Talk asked: {j:?}"),
            _ => None,
        })
        .collect();
    assert_eq!(found, [(OTHER.to_string(), "m9".to_string())]);
    // Unnamed: called Teams, never Talk.
    let mut r = a.session.due_reminders(now).into_iter().find(|r| r.chat.is_some()).expect("due");
    if let Some(c) = r.chat.as_mut() {
        c.conversation.clear();
    }
    assert_eq!(crate::panes::reminders::headline(&r), "Reminder: message in Teams");
    let _ = std::fs::remove_dir_all(dir);
}
