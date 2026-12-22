// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! Engine tests: the buttons a message in the list shows, as chosen (issue #274), and Snooze to a
//! time of the user's own.

use super::*;

/// Issue #274: Archive and Pin are a row's buttons too, acting on that message alone (what's
/// selected and open stays); the choice is kept, each once, as many as a row holds.
#[test]
fn a_row_archives_and_pins_its_message_alone() {
    let mut s = sample_session("row-archive");
    s.run("list.select", &key_of(&s, "Character turnarounds")).unwrap();
    let (selected, open) = (s.selection.clone(), s.reading.as_ref().map(|r| r.key.clone()));
    let target = key_of(&s, "Open call: winter group show");
    let id = target["key"].as_str().unwrap().to_string();
    s.run("list.rowAction", &json!({"key": id, "action": "pin"})).unwrap();
    assert!(s.list.iter().any(|m| m.subject == "Open call: winter group show" && m.flags.pinned()), "pinned");
    assert_eq!(s.selection, selected, "the selection stays");
    s.run("list.rowAction", &json!({"key": id, "action": "pin"})).unwrap();
    assert!(s.list.iter().any(|m| m.subject == "Open call: winter group show" && !m.flags.pinned()), "and unpinned");
    s.run("list.rowAction", &json!({"key": id, "action": "archive"})).unwrap();
    assert!(!s.list.iter().any(|m| m.subject == "Open call: winter group show"), "archived out of the Inbox");
    let archive = s.account("sample").unwrap().folder(FolderRole::Archive).map(|f| f.path.clone()).expect("an Archive folder");
    assert!(s.folder_state("sample", &archive).messages.iter().any(|m| m.subject == "Open call: winter group show"));
    assert_eq!(s.selection, selected, "the selection stays");
    assert_eq!(s.reading.as_ref().map(|r| r.key.clone()), open, "so does the message open");
    assert!(s.run("list.rowAction", &json!({"key": id, "action": "snooze"})).is_err());

    assert_eq!(s.prefs.row_actions, crate::RowAction::DEFAULT, "Delete, Flag and Read until chosen");
    let r = s.run("options.rowActions", &json!({"actions": ["pin", "archive", "delete", "archive"]})).unwrap();
    assert_eq!(r["actions"], json!(["delete", "archive", "pin"]), "each once, in a row's order");
    assert!(s.run("options.rowActions", &json!({"actions": ["delete", "archive", "flag", "read", "pin"]})).is_err(), "no room for five");
    assert!(s.run("options.rowActions", &json!({"actions": ["move"]})).is_err());
    assert!(s.run("options.rowActions", &json!({"actions": "archive"})).is_err());
    assert_eq!(s.run("options.rowActions", &json!({})).unwrap()["actions"], json!(["delete", "archive", "pin"]), "kept as it was");
    s.run("options.rowActions", &json!({"actions": []})).unwrap();
    assert!(s.prefs.row_actions.is_empty(), "none at all is a choice");
    // A settings file edited by hand: each once, no more than a row holds.
    let saved = json!({"rowActions": ["pin", "pin", "read", "flag", "archive", "delete"]});
    let (p, unread) = crate::Prefs::from_saved(&saved).unwrap();
    assert!(unread.is_empty());
    assert_eq!(p.row_actions.len(), crate::ROW_ACTIONS_MAX);
    done(s);
}

/// A row's button acts with nothing selected; on a message a search found in a folder whose list
/// isn't in memory; and leaves a reply being written in the reading pane where it is.
#[test]
fn a_rows_button_needs_nothing_but_its_row() {
    let mut s = sample_session("row-alone");
    s.run("list.selectNone", &json!({})).unwrap();
    let target = key_of(&s, "Open call: winter group show");
    s.run("list.rowAction", &json!({"key": target["key"], "action": "flag"})).unwrap();
    let flagged = |s: &Session| s.list.iter().any(|m| m.subject == "Open call: winter group show" && m.flags.flagged);
    assert!(flagged(&s) && s.selection.is_empty(), "with nothing selected");

    s.run("list.open", &key_of(&s, "Character turnarounds")).unwrap();
    s.run("mail.reply", &json!({})).unwrap();
    let writing = s.compose.as_ref().map(|c| c.id).expect("a reply in the reading pane");
    s.run("list.rowAction", &json!({"key": target["key"], "action": "archive"})).unwrap();
    assert_eq!(s.compose.as_ref().map(|c| c.id), Some(writing), "the reply is still being written");
    s.run("compose.discard", &json!({})).unwrap();

    s.run_search("subject:turnarounds", SearchScope::All);
    let found = key_of(&s, "Character turnarounds");
    s.cache.clear();
    s.run("list.rowAction", &json!({"key": found["key"], "action": "pin"})).unwrap();
    done(s);
}

/// Delete on another row of the Outbox, whose rows are numbered again once one goes: the message
/// open and selected stays the same message, and Delete then takes that one, no other.
#[test]
fn a_row_deleted_from_the_outbox_leaves_the_message_open() {
    let mut s = sample_session("row-outbox");
    let store = s.store.clone().unwrap();
    for (id, name) in [(41u64, "One"), (42, "Two"), (43, "Three"), (44, "Four")] {
        let raw = format!("From: riley@studio.example\r\nTo: ann@example.org\r\nSubject: {name}\r\n\r\nSee you\r\n").into_bytes();
        let item = quatrelle_store::OutboxItem { id, from: "riley@studio.example".into(), queued: NOW + id as i64, ..Default::default() };
        store.outbox_add("sample", &item, &raw).unwrap();
        s.apply(Event::Queued { account: "sample".into(), id, error: "offline".into() });
    }
    s.run("folder.outbox", &json!({})).unwrap();
    let left = |s: &Session| s.outbox.iter().map(|(_, i)| i.id).collect::<Vec<_>>();
    s.run("list.open", &key_of(&s, "Three")).unwrap();
    s.run("list.rowAction", &json!({"key": key_of(&s, "One")["key"], "action": "delete"})).unwrap();
    assert_eq!(left(&s), [42, 43, 44]);
    assert_eq!(s.selected().iter().map(|m| m.subject.clone()).collect::<Vec<_>>(), ["Three"], "still the one selected");
    let open = s.reading.as_ref().map(|r| r.key.clone()).expect("still open");
    assert_eq!(s.summary(&open).map(|m| m.subject.as_str()), Some("Three"));
    s.run("mail.delete", &json!({})).unwrap();
    assert_eq!(left(&s), [42, 44], "Delete takes that one");
    done(s);
}

/// Issue #274: Snooze to a time of the user's own, as typed (local), a day alone at eight in its
/// morning as the presets; one past, or not a time, isn't taken.
#[test]
fn mail_is_snoozed_to_a_time_chosen() {
    let mut s = sample_session("snooze-at");
    // Two hours ahead of UTC: the time typed is the user's own.
    s.set_clock(NOW, 2 * 3600);
    s.run("list.select", &key_of(&s, "Character turnarounds")).unwrap();
    // NOW is 2026-10-14 12:00 UTC, 14:00 here.
    assert!(s.run("mail.snooze", &json!({"at": "2026-10-14T13:30"})).is_err(), "past");
    assert!(s.run("mail.snooze", &json!({"at": "next tuesday"})).is_err());
    assert!(s.run("mail.snooze", &json!({"at": "2026-10-14T25:00"})).is_err());
    s.run("mail.snooze", &json!({"at": "2026-10-20T17:45"})).unwrap();
    assert_eq!(s.snoozes.iter().map(|z| z.until).collect::<Vec<_>>(), [NOW + 6 * 86_400 + 3 * 3600 + 45 * 60]);
    s.run("list.select", &key_of(&s, "Open call: winter group show")).unwrap();
    s.run("mail.snooze", &json!({"at": "2026-10-16"})).unwrap();
    assert!(s.snoozes.iter().any(|z| z.until == NOW + 2 * 86_400 - 6 * 3600), "eight in the morning there");
    done(s);
}
