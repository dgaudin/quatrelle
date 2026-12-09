// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Engine tests: the commands whose asking depends on things as they are (`asks_when`), asking
//! wherever they delete for good, lose what's being written, or take mail off its server.

use quatrelle_model::{AccountConfig, Folder, Security, ServerConfig};

use super::*;

/// Whether agents are asked before `id` runs with `v`, as things are.
fn asks(s: &Session, id: &str, v: &Value) -> bool {
    let registry = s.registry();
    let spec = registry.get(id).unwrap_or_else(|| panic!("no such command: {id}"));
    spec.asks.is_some_and(|f| f(s, v))
}

/// Delete in the Outbox takes its mail out never sent: asked, whether the message is named or
/// selected, and from its row's button.
#[test]
fn delete_in_the_outbox_asks() {
    let mut s = sample_session("asks-outbox");
    let item = quatrelle_store::OutboxItem {
        id: 71,
        from: "riley@example.org".into(),
        recipients: vec!["ana@example.com".into()],
        queued: NOW,
        ..Default::default()
    };
    let raw = b"From: riley@example.org\r\nTo: ana@example.com\r\nSubject: Waiting\r\n\r\nhi\r\n";
    s.store.as_ref().unwrap().outbox_add(sample::SAMPLE_ACCOUNT, &item, raw).unwrap();
    s.run("folder.outbox", &json!({})).unwrap();
    let key = s.list.first().map(|m| m.key.to_id()).expect("the message waits in the Outbox");
    assert!(asks(&s, "mail.delete", &json!({"keys": [key]})), "named");
    assert!(asks(&s, "list.rowAction", &json!({"key": key, "action": "delete"})), "its row's button");
    s.run("list.select", &json!({"key": key})).unwrap();
    assert!(asks(&s, "mail.delete", &json!({})), "selected");
    // As Delete does: gone, never sent.
    s.run("mail.delete", &json!({})).unwrap();
    assert!(s.outbox.is_empty());
    done(s);
}

/// An Exchange account with Help's mailbox opened beside its own, Help's Deleted Items listed;
/// a message in Help's Inbox and one in its Deleted Items.
fn other_mailbox(name: &str) -> (Session, String) {
    let mut s = Session::open(Some(temp(name)), quatrelle_model::dates::Clock::new(NOW, 0));
    let added = s.run("account.add", &json!({"email": "riley@example.org", "password": "pw", "ews": "https://mail.example.org/EWS/Exchange.asmx"}));
    let id = added.unwrap()["account"].as_str().unwrap().to_string();
    s.run("account.openMailbox", &json!({"account": id, "email": "help@example.org", "calendar": false})).unwrap();
    let f = |path: &str, mailbox: Option<&str>, role: FolderRole| Folder {
        account: id.clone(),
        path: path.into(),
        delimiter: Some('/'),
        selectable: true,
        role: if mailbox.is_none() { role } else { FolderRole::Other },
        mailbox: mailbox.map(str::to_string),
        mailbox_role: if mailbox.is_some() { role } else { FolderRole::Other },
        ..Default::default()
    };
    let help = Some("help@example.org");
    let folders = vec![
        f("INBOX", None, FolderRole::Inbox),
        f("Deleted Items", None, FolderRole::Trash),
        f("Help", help, FolderRole::Other),
        f("Help/Inbox", help, FolderRole::Inbox),
        f("Help/Deleted Items", help, FolderRole::Trash),
    ];
    s.apply(Event::Folders { account: id.clone(), folders });
    for folder in ["Help/Inbox", "Help/Deleted Items"] {
        let key = MessageKey { account: id.clone(), folder: folder.into(), validity: 9, uid: 1 };
        let messages = vec![Summary { key, subject: format!("Plans in {folder}"), date: NOW - 60, ..Default::default() }];
        let st = quatrelle_store::FolderState { validity: 9, uid_next: 2, highest_modseq: 0, messages, window: 0 };
        s.store.as_ref().unwrap().save_folder(&id, folder, &st).unwrap();
    }
    s.take_jobs();
    (s, id)
}

/// Delete in another mailbox's own Deleted Items is for good, as in the account's own: asked,
/// with a search on in it too. Delete in its Inbox goes to its Deleted Items: not asked.
#[test]
fn delete_in_another_mailboxs_deleted_items_asks_with_a_search_on() {
    let (mut s, id) = other_mailbox("asks-other-mailbox");
    s.run("folder.open", &json!({"account": id, "folder": "Help/Deleted Items"})).unwrap();
    let key = s.list.first().map(|m| m.key.to_id()).expect("a message in Help's Deleted Items");
    assert!(asks(&s, "mail.delete", &json!({"keys": [key]})), "in that mailbox's own Deleted Items");
    s.run("list.select", &json!({"key": key})).unwrap();
    assert!(asks(&s, "mail.delete", &json!({})), "selected there");
    s.run("search.run", &json!({"query": "Plans", "scope": "current"})).unwrap();
    assert!(s.search.is_some(), "a search on");
    assert!(asks(&s, "mail.delete", &json!({"keys": [key]})), "found by a search in it");
    s.run("search.clear", &json!({})).unwrap();
    s.run("folder.open", &json!({"account": id, "folder": "Help/Inbox"})).unwrap();
    let inbox = s.list.first().map(|m| m.key.to_id()).expect("a message in Help's Inbox");
    assert!(!asks(&s, "mail.delete", &json!({"keys": [inbox]})), "to Help's Deleted Items: nothing to ask");
    done(s);
}

/// Discarding the message being written loses it, and its copies in Drafts with it: asked once
/// anything was written or kept; closing it unsaved loses what was written.
#[test]
fn discarding_what_was_written_asks() {
    let mut s = sample_session("asks-discard");
    s.run("mail.new", &json!({})).unwrap();
    assert!(!asks(&s, "compose.discard", &json!({})), "nothing written: nothing lost");
    assert!(!asks(&s, "compose.close", &json!({"save": false})), "nothing written: nothing lost");
    s.run("compose.update", &json!({"to": "ana@example.com", "body": "The plans for Thursday"})).unwrap();
    assert!(asks(&s, "compose.discard", &json!({})), "written");
    assert!(asks(&s, "compose.close", &json!({"save": false})), "closed unsaved");
    assert!(!asks(&s, "compose.close", &json!({})), "kept in Drafts");
    s.run("compose.saveDraft", &json!({})).unwrap();
    assert!(asks(&s, "compose.discard", &json!({})), "its copy in Drafts goes too");
    done(s);
}

fn imap(id: &str, email: &str, archive_local: bool) -> AccountConfig {
    let server = ServerConfig { host: "imap.example.org".into(), port: 993, security: Security::Tls };
    AccountConfig { id: id.into(), name: id.into(), email: email.into(), imap: server.clone(), smtp: server, archive_local, ..Default::default() }
}

/// An IMAP account set to archive on this computer takes the mail off its server once copied
/// here: asked, as `mail.move` into Archives is. One that archives on its server isn't; by age,
/// mail always goes to this computer.
#[test]
fn archiving_on_this_computer_asks() {
    let store = temp("asks-archive-here");
    store.save_accounts(&[imap("a1", "me@example.org", true), imap("a2", "me@example.com", false)]).unwrap();
    for account in ["a1", "a2"] {
        let mut folders = store.load_folders(account).unwrap();
        for (path, role) in [("INBOX", FolderRole::Inbox), ("Archive", FolderRole::Archive)] {
            folders.push(Folder { account: account.into(), path: path.into(), delimiter: Some('/'), selectable: true, role, ..Default::default() });
        }
        store.save_folders(account, &folders).unwrap();
        let key = MessageKey { account: account.into(), folder: "INBOX".into(), validity: 1, uid: 1 };
        let messages = vec![Summary { key, subject: "Plans".into(), message_id: format!("plans@{account}.example.org"), ..Default::default() }];
        store.save_folder(account, "INBOX", &quatrelle_store::FolderState { validity: 1, messages, ..Default::default() }).unwrap();
    }
    let mut s = Session::open(Some(store), quatrelle_model::dates::Clock::new(NOW, 0));
    s.take_jobs();
    s.run("folder.open", &json!({"account": "a1", "folder": "INBOX"})).unwrap();
    let key = s.list.first().map(|m| m.key.to_id()).expect("a1's message");
    assert!(asks(&s, "mail.archive", &json!({"keys": [key]})), "named");
    assert!(asks(&s, "list.rowAction", &json!({"key": key, "action": "archive"})), "its row's button");
    s.run("list.select", &json!({"key": key})).unwrap();
    assert!(asks(&s, "mail.archive", &json!({})), "selected");
    s.run("folder.open", &json!({"account": "a2", "folder": "INBOX"})).unwrap();
    let theirs = s.list.first().map(|m| m.key.to_id()).expect("a2's message");
    assert!(!asks(&s, "mail.archive", &json!({"keys": [theirs]})), "to its server's Archive folder");
    done(s);
}

/// Fewer sender addresses shown than now is asked (a stranger's hides better behind a familiar
/// name); as many or more isn't.
#[test]
fn showing_fewer_sender_addresses_asks() {
    let mut s = sample_session("asks-sender-addresses");
    assert!(!asks(&s, "view.senderAddresses", &json!({"show": "never"})), "as it is");
    assert!(!asks(&s, "view.senderAddresses", &json!({"show": "always"})), "more shown");
    s.run("view.senderAddresses", &json!({"show": "always"})).unwrap();
    assert!(asks(&s, "view.senderAddresses", &json!({"show": "strangers"})), "fewer shown");
    assert!(asks(&s, "view.senderAddresses", &json!({"show": "never"})), "none shown");
    assert!(!asks(&s, "view.senderAddresses", &json!({"show": "always"})), "as it is");
    done(s);
}
