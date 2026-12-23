// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! UI tests: Talk's and Teams' Home tab. Never empty (off, signed out, connected with no
//! conversation open, with one open), the same entries as the conversation's menu and the same
//! pick when one is clicked, a button the service never has absent (and no "New meeting": the
//! appointment's window can't open with its meeting ticked), Teams' filter at the ribbon, and
//! "Sign in to Teams" while it is signed out.

use quatrelle_engine::model::NextcloudCaps;
use quatrelle_engine::model::pim::talk::{TalkRoom, row_id};
use quatrelle_engine::model::pim::teams::ChatKind;
use quatrelle_engine::model::{Event as MailEvent, pim::talk};
use quatrelle_engine::{ChatActionId, ChatService, Module};

use super::main_ribbon::{size, texts};
use super::*;
use crate::RibbonTab;
use crate::panes::conversations::Pick;

const SERVER: &str = "https://cloud.example";

/// The sample's account signed in to Nextcloud with every Talk capability the menu uses.
fn talk_on(a: &mut MailApp) {
    a.session.run("nextcloud.settings", &json!({"account": "sample", "server": SERVER})).unwrap();
    let server = a.session.account("sample").unwrap().config.nextcloud.clone().unwrap();
    a.session.apply(MailEvent::NextcloudSignedIn { account: "sample".into(), server, user: Some("ana".into()), error: None });
    let caps = NextcloudCaps {
        talk: true,
        chat: true,
        favorites: true,
        notification_levels: true,
        notification_calls: true,
        archived: true,
        chat_unread: true,
        room_description: true,
        clear_history: true,
        ..Default::default()
    };
    a.session.apply(MailEvent::NextcloudChecked { account: "sample".into(), caps: Some(caps), error: None, token_user: None });
}

fn rooms(a: &mut MailApp, list: Vec<TalkRoom>) {
    a.session.apply(MailEvent::Talk { event: talk::Event::Rooms { account: "sample".into(), rooms: list, invitations: vec![], full: true } });
}

fn room(token: &str, name: &str, at: i64) -> TalkRoom {
    TalkRoom {
        token: token.into(),
        name: name.into(),
        kind: ChatKind::Group,
        last_activity: at,
        can_leave: true,
        participant_type: 1,
        ..Default::default()
    }
}

/// The window on `module`'s Home tab.
fn home(name: &str, module: Module) -> (MailApp, std::path::PathBuf, egui::Context) {
    let (mut a, dir) = app(name);
    a.session.module = module;
    a.ui.tab = RibbonTab::Home;
    (a, dir, egui::Context::default())
}

fn has(drawn: &[String], text: &str) -> bool {
    drawn.iter().any(|t| t == text)
}

fn assert_has(drawn: &[String], wanted: &[&str], why: &str) {
    for w in wanted {
        assert!(has(drawn, w), "{why}: {w:?} is on the ribbon, in {drawn:?}");
    }
}

/// The ribbon has groups whatever the state of Talk.
fn grouped(a: &MailApp, module: Module) -> bool {
    crate::RibbonGroups::of(&a.ui, module, RibbonTab::Home).is_some_and(|g| !g.columns.is_empty())
}

const TALK_BUTTONS: [&str; 12] = [
    "New conversation",
    "Mark as read",
    "Add to Favorites",
    "Notifications",
    "Archive",
    "Rename…",
    "Edit the description…",
    "Clear the history…",
    "Copy the link",
    "Send the link by mail",
    "Join the call",
    "Filter",
];

#[test]
fn talk_home_is_never_empty() {
    let (mut a, dir, ctx) = home("chats-ribbon-talk", Module::Talk);
    // Off (no Nextcloud account): the places stay, greyed.
    let drawn = texts(&ctx, &mut a);
    assert!(grouped(&a, Module::Talk), "off: the Home tab has groups");
    assert_has(&drawn, &TALK_BUTTONS, "off");
    // Connected, no room open.
    talk_on(&mut a);
    rooms(&mut a, vec![room("r1", "Agenda", 300)]);
    let drawn = texts(&ctx, &mut a);
    assert_has(&drawn, &TALK_BUTTONS, "connected, none open");
    // One open.
    a.session.run("talk.open", &json!({"chat": row_id("sample", "r1")})).unwrap();
    let drawn = texts(&ctx, &mut a);
    // The room is read: the button says what it does now.
    let opened: Vec<&str> = TALK_BUTTONS.iter().map(|b| if *b == "Mark as read" { "Mark as unread" } else { b }).collect();
    assert_has(&drawn, &opened, "open");
    assert!(grouped(&a, Module::Talk));
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn teams_home_is_never_empty() {
    let (mut a, dir, ctx) = home("chats-ribbon-teams", Module::Conversations);
    let always = ["New conversation", "Copy the link", "Open in Teams", "Call", "Filter"];
    // Off and signed out: the places stay, and the way to sign in is offered.
    let drawn = texts(&ctx, &mut a);
    assert!(grouped(&a, Module::Conversations), "off: the Home tab has groups");
    assert_has(&drawn, &always, "off");
    assert_has(&drawn, &["Sign in to Teams"], "signed out");
    // Signed in, none open: no sign-in button.
    let t = &mut a.session.prefs.teams;
    (t.on, t.signed_in, t.object_id) = (true, true, "00000000-0000-0000-0000-00000000000a".into());
    let drawn = texts(&ctx, &mut a);
    assert_has(&drawn, &always, "signed in");
    assert!(!has(&drawn, "Sign in to Teams"), "signed in: nothing to sign in to");
    let _ = std::fs::remove_dir_all(dir);
}

/// What the service never has is not drawn (greyed is for what it may have).
#[test]
fn a_button_the_service_never_has_is_absent() {
    let (mut a, dir, ctx) = home("chats-ribbon-absent", Module::Talk);
    talk_on(&mut a);
    let drawn = texts(&ctx, &mut a);
    for never in ["Open in Teams", "Hide", "Show again", "Sign in to Teams", "New meeting"] {
        assert!(!has(&drawn, never), "Talk never has {never:?}");
    }
    a.session.module = Module::Conversations;
    let drawn = texts(&ctx, &mut a);
    for never in ["Edit the description…", "Clear the history…", "Send the link by mail", "Join the call", "Delete the conversation…", "New meeting"]
    {
        assert!(!has(&drawn, never), "Teams never has {never:?}");
    }
    let _ = std::fs::remove_dir_all(dir);
}

/// A click on the ribbon does what the menu's entry does: the same pick, the same effect.
#[test]
fn a_ribbon_button_picks_what_the_menu_picks() {
    let (mut a, dir, ctx) = home("chats-ribbon-picks", Module::Talk);
    talk_on(&mut a);
    rooms(&mut a, vec![room("r1", "Agenda", 300), room("r2", "Budget", 200)]);
    let (one, two) = (row_id("sample", "r1"), row_id("sample", "r2"));
    a.session.run("talk.open", &json!({"chat": one})).unwrap();
    // The ribbon's list is the menu's list (the possible entries are the same).
    let menu: Vec<_> = crate::panes::conversations::menu_entries(&a.session, ChatService::Talk, &one).into_iter().map(|e| e.id).collect();
    assert!(menu.contains(&ChatActionId::Favorite), "the menu offers it: {menu:?}");
    // The ribbon's button.
    let at = crate::tests::settled_text_at(&ctx, &mut a, "Add to Favorites", size()).expect("the button is drawn");
    crate::tests::click_at(&ctx, &mut a, at, 1, size());
    assert_eq!(a.session.talk_chats.row(&one).map(|r| r.favorite), Some(true), "the ribbon marked the open room");
    assert_eq!(a.session.talk_chats.row(&two).map(|r| r.favorite), Some(false), "and only it");
    // The menu's pick, on the other room, does the same.
    let entry = a.session.chat_actions(ChatService::Talk, Some(&two)).into_iter().find(|e| e.id == ChatActionId::Favorite).unwrap();
    a.act(crate::Action::ChatPick(Pick {
        service: ChatService::Talk,
        chat: two.clone(),
        message: None,
        place: String::new(),
        id: entry.id,
        params: entry.params,
    }));
    assert_eq!(a.session.talk_chats.row(&two).map(|r| r.favorite), Some(true), "the menu's pick marks it the same way");
    let _ = std::fs::remove_dir_all(dir);
}

/// With no room open, a button that needs one does nothing.
#[test]
fn a_greyed_button_does_nothing() {
    let (mut a, dir, ctx) = home("chats-ribbon-grey", Module::Talk);
    talk_on(&mut a);
    rooms(&mut a, vec![room("r1", "Agenda", 300)]);
    let one = row_id("sample", "r1");
    let at = crate::tests::settled_text_at(&ctx, &mut a, "Add to Favorites", size()).expect("the button is drawn");
    crate::tests::click_at(&ctx, &mut a, at, 1, size());
    assert_eq!(a.session.talk_chats.row(&one).map(|r| r.favorite), Some(false), "nothing is open: nothing changed");
    let _ = std::fs::remove_dir_all(dir);
}

/// Teams' list has no filter box: the ribbon's Filter menu offers what `teams.filter` takes.
#[test]
fn teams_filter_is_offered_at_the_ribbon() {
    let (mut a, dir, ctx) = home("chats-ribbon-filter", Module::Conversations);
    let t = &mut a.session.prefs.teams;
    (t.on, t.signed_in) = (true, true);
    let at = crate::tests::settled_text_at(&ctx, &mut a, "Filter", size()).expect("the button is drawn");
    crate::tests::click_at(&ctx, &mut a, at, 1, size());
    let drawn = texts(&ctx, &mut a);
    assert_has(&drawn, &["All", "Unread", "Hidden"], "the menu");
    assert!(!has(&drawn, "Archived") && !has(&drawn, "Favorites"), "only what the command takes: {drawn:?}");
    let at = crate::tests::settled_text_at(&ctx, &mut a, "Unread", size()).expect("the entry is drawn");
    crate::tests::click_at(&ctx, &mut a, at, 1, size());
    assert_eq!(a.session.teams.filter.code(), "unread");
    let _ = std::fs::remove_dir_all(dir);
}
