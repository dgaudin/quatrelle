// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Engine tests: Delete in another mailbox opened in an Exchange account. Mail goes to that
//! mailbox's own Deleted Items; in those, or in a mailbox that has none, it's deleted for good,
//! as Outlook does (the window asks first). Mail moved between that mailbox and the account's
//! isn't new mail where it arrives.

use super::*;
use quatrelle_model::{Folder, MessageKey, Op};

/// An Exchange account that opens two other mailboxes: Support, whose Inbox alone is listed (no
/// Deleted Items), and Help, with its own Deleted Items; one message in each of their folders.
fn session(name: &str) -> (Session, String) {
    let mut s = Session::open(Some(temp(name)), quatrelle_model::dates::Clock::new(NOW, 0));
    let added =
        s.run("account.add", &json!({"email": "riley@contoso.example", "password": "pw", "ews": "https://mail.contoso.example/EWS/Exchange.asmx"}));
    let id = added.unwrap()["account"].as_str().unwrap().to_string();
    for who in ["support@contoso.example", "help@contoso.example"] {
        s.run("account.openMailbox", &json!({"account": id, "email": who, "calendar": false})).unwrap();
    }
    // Exchange marks another mailbox's folders with it, and the role each has there.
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
    let (support, help) = (Some("support@contoso.example"), Some("help@contoso.example"));
    let folders = vec![
        f("INBOX", None, FolderRole::Inbox),
        f("Deleted Items", None, FolderRole::Trash),
        f("Support", support, FolderRole::Other),
        f("Support/Inbox", support, FolderRole::Inbox),
        f("Help", help, FolderRole::Other),
        f("Help/Inbox", help, FolderRole::Inbox),
        f("Help/Deleted Items", help, FolderRole::Trash),
    ];
    s.apply(Event::Folders { account: id.clone(), folders });
    for folder in ["Support/Inbox", "Help/Inbox", "Help/Deleted Items"] {
        let key = MessageKey { account: id.clone(), folder: folder.into(), validity: 9, uid: 1 };
        let messages = vec![quatrelle_model::Summary { key, subject: format!("In {folder}"), date: NOW - 60, ..Default::default() }];
        let st = quatrelle_store::FolderState { validity: 9, uid_next: 2, highest_modseq: 0, messages, window: 0 };
        s.store.as_ref().unwrap().save_folder(&id, folder, &st).unwrap();
    }
    s.take_jobs();
    (s, id)
}

/// Delete on the one message of `folder`: the changes it queued.
fn deleted(s: &mut Session, id: &str, folder: &str) -> Result<Vec<Op>, CmdError> {
    s.run("folder.open", &json!({"account": id, "folder": folder})).unwrap();
    let key = s.list.first().map(|m| m.key.to_id()).unwrap();
    s.run("list.select", &json!({"key": key})).unwrap();
    s.run("mail.delete", &json!({}))?;
    Ok(s.take_jobs()
        .into_iter()
        .filter_map(|j| match j {
            Job::Apply { op, .. } => Some(op),
            _ => None,
        })
        .collect())
}

/// Delete in a mailbox opened beside the account's own goes to that mailbox's Deleted Items; in
/// those it's for good, as in the account's own. In one whose Deleted Items isn't listed (its
/// Inbox alone shared, say), the server is asked to put the mail in that mailbox's own (gap 16:
/// Exchange and grommunio do, whatever the account's rights there): it was deleted for good, the
/// window having asked first, though the owner could have had it back from Deleted Items.
#[test]
fn delete_in_another_mailbox_goes_to_its_deleted_items_or_is_for_good() {
    let (mut s, id) = session("shared-deleting");
    let ops = deleted(&mut s, &id, "Help/Inbox").unwrap();
    assert!(matches!(ops.as_slice(), [Op::Move { to, .. }] if to == "Help/Deleted Items"), "{ops:?}");
    let ops = deleted(&mut s, &id, "Help/Deleted Items").unwrap();
    assert!(matches!(ops.as_slice(), [Op::Expunge { .. }]), "{ops:?}");
    assert!(!s.account(&id).unwrap().deletes_for_good("Support/Inbox"), "the server is asked first: nothing to ask");
    let ops = deleted(&mut s, &id, "Support/Inbox").unwrap();
    assert!(matches!(ops.as_slice(), [Op::MoveToDeletedItems { keys }] if keys.len() == 1 && keys[0].folder == "Support/Inbox"), "{ops:?}");
    assert!(s.list.is_empty());
    assert_eq!(s.take_refused_delete(), None, "nothing refused, nothing to ask");
    done(s);
}

/// Gap 16, refused: the message stays on the server and comes back here; once it's back, the
/// window is handed it (once) to ask whether to delete it for good, which `mail.deleteRefused`
/// does by its key, whatever is selected; Delete in that mailbox is for good from then on (asked first by the window).
#[test]
fn a_refusal_to_put_mail_in_deleted_items_leaves_the_question_to_the_window() {
    let (mut s, id) = session("shared-deleting-refused");
    let ops = deleted(&mut s, &id, "Support/Inbox").unwrap();
    let [Op::MoveToDeletedItems { keys }] = ops.as_slice() else { panic!("{ops:?}") };
    let keys = keys.clone();
    let error = quatrelle_model::job::TRASH_REFUSED.to_string();
    s.apply(Event::OpFailed { account: id.clone(), op: Op::MoveToDeletedItems { keys: keys.clone() }, error });
    assert!(s.account(&id).unwrap().deletes_for_good("Support/Inbox"), "for good from now on");
    assert!(!s.account(&id).unwrap().deletes_for_good("Help/Inbox"), "another mailbox isn't");
    assert_eq!(s.take_refused_delete(), None, "not before it's back");
    // The worker reads the folder again: it's back, under the same key.
    let back = vec![quatrelle_model::Summary { key: keys[0].clone(), subject: "In Support/Inbox".into(), date: NOW - 60, ..Default::default() }];
    let st = quatrelle_store::FolderState { validity: 9, uid_next: 2, highest_modseq: 0, messages: back, window: 0 };
    s.store.as_ref().unwrap().save_folder(&id, "Support/Inbox", &st).unwrap();
    s.apply(Event::FolderChanged { account: id.clone(), folder: "Support/Inbox".into() });
    assert_eq!(s.take_refused_delete(), Some(keys.clone()), "handed to the window to ask");
    assert_eq!(s.take_refused_delete(), None, "once");
    // Answered yes: deleted for good, by its key, whatever is selected.
    let ids: Vec<String> = keys.iter().map(MessageKey::to_id).collect();
    s.run("mail.deleteRefused", &json!({"keys": ids})).unwrap();
    let jobs = s.take_jobs();
    let gone = jobs.iter().any(|j| matches!(j, Job::Apply { op: Op::Expunge { keys: k, tidy: false }, .. } if *k == keys));
    assert!(gone, "{jobs:?}");
    assert!(s.run("mail.deleteRefused", &json!({"keys": ids})).is_err(), "no longer here");
    assert!(s.run("mail.deleteRefused", &json!({"keys": ["not a key"]})).is_err());
    done(s);
}

/// Found in review: mail refused that never comes back (the server took it after all, or it's
/// gone) is forgotten once its folder is read again, rather than looked for at every frame for
/// the rest of the session.
#[test]
fn a_refused_delete_that_never_comes_back_is_forgotten_once_its_folder_is_read() {
    let (mut s, id) = session("shared-deleting-never-back");
    let ops = deleted(&mut s, &id, "Support/Inbox").unwrap();
    let [Op::MoveToDeletedItems { keys }] = ops.as_slice() else { panic!("{ops:?}") };
    let keys = keys.clone();
    let error = quatrelle_model::job::TRASH_REFUSED.to_string();
    s.apply(Event::OpFailed { account: id.clone(), op: Op::MoveToDeletedItems { keys: keys.clone() }, error });
    // Another folder read: it waits for its own.
    s.apply(Event::FolderChanged { account: id.clone(), folder: "Help/Inbox".into() });
    assert_eq!(s.refused_deletes, keys, "waits for its own folder");
    // Its folder read again without it.
    let st: quatrelle_store::FolderState =
        quatrelle_store::FolderState { validity: 9, uid_next: 2, highest_modseq: 0, messages: Vec::new(), window: 0 };
    s.store.as_ref().unwrap().save_folder(&id, "Support/Inbox", &st).unwrap();
    s.apply(Event::FolderChanged { account: id.clone(), folder: "Support/Inbox".into() });
    assert_eq!(s.take_refused_delete(), None, "nothing to ask");
    assert!(s.refused_deletes.is_empty() && s.refused_back.is_empty(), "forgotten: {:?}", s.refused_deletes);
    done(s);
}

/// Found in review: only the server's refusal to put the mail in Deleted Items is taken for one.
/// Any other failure (a lost connection each time, a server in trouble) is a change not kept,
/// said as one: Delete in that mailbox isn't for good, and nothing is asked when the mail is back.
#[test]
fn another_failure_to_put_mail_in_deleted_items_isnt_a_refusal() {
    let (mut s, id) = session("shared-deleting-failed");
    let ops = deleted(&mut s, &id, "Support/Inbox").unwrap();
    let [Op::MoveToDeletedItems { keys }] = ops.as_slice() else { panic!("{ops:?}") };
    let keys = keys.clone();
    let error = "the connection was lost each time this change was sent, so it was given up (closed)".to_string();
    s.apply(Event::OpFailed { account: id.clone(), op: Op::MoveToDeletedItems { keys: keys.clone() }, error: error.clone() });
    assert!(!s.account(&id).unwrap().deletes_for_good("Support/Inbox"), "Delete there isn't for good");
    let back = vec![quatrelle_model::Summary { key: keys[0].clone(), subject: "In Support/Inbox".into(), date: NOW - 60, ..Default::default() }];
    let st = quatrelle_store::FolderState { validity: 9, uid_next: 2, highest_modseq: 0, messages: back, window: 0 };
    s.store.as_ref().unwrap().save_folder(&id, "Support/Inbox", &st).unwrap();
    s.apply(Event::FolderChanged { account: id.clone(), folder: "Support/Inbox".into() });
    assert_eq!(s.take_refused_delete(), None, "nothing asked");
    let said = format!("A change wasn't kept: {error}");
    assert!(s.notices.iter().any(|n| n.error && n.text == said), "{:?}", s.notices);
    done(s);
}

/// Gap 4: mail moved from Support's Inbox into the account's arrives there as a new message (a
/// new key, its Message-ID kept): the server filed it, or Quatrelle filed a copy and removed the
/// original. It isn't announced as new mail, whatever its date and read state; mail that really
/// arrives then still is.
#[test]
fn mail_moved_in_from_another_mailbox_isnt_announced_when_it_arrives() {
    let (mut s, id) = session("shared-moving");
    let store = s.store.clone().unwrap();
    let message = |folder: &str, uid: u32, subject: &str, mid: &str| quatrelle_model::Summary {
        key: MessageKey { account: id.clone(), folder: folder.into(), validity: 9, uid },
        subject: subject.into(),
        message_id: mid.into(),
        date: NOW - 60,
        received: NOW - 60,
        ..Default::default()
    };
    let listed = |s: &mut Session, folder: &str, messages: Vec<quatrelle_model::Summary>| {
        let uid_next = messages.iter().map(|m| m.key.uid).max().unwrap_or(0) + 1;
        store.save_folder(&id, folder, &quatrelle_store::FolderState { validity: 9, uid_next, highest_modseq: 0, messages, window: 0 }).unwrap();
        s.apply(Event::FolderChanged { account: id.clone(), folder: folder.into() });
    };
    listed(&mut s, "INBOX", vec![message("INBOX", 1, "Earlier", "earlier@x")]);
    listed(&mut s, "Support/Inbox", vec![message("Support/Inbox", 1, "Ticket 7", "ticket7@x")]);
    s.run("folder.open", &json!({"account": id, "folder": "Support/Inbox"})).unwrap();
    let key = s.list.first().map(|m| m.key.to_id()).unwrap();
    s.run("list.select", &json!({"key": key})).unwrap();
    s.run("mail.move", &json!({"folder": "INBOX"})).unwrap();
    let jobs = s.take_jobs();
    assert!(jobs.iter().any(|j| matches!(j, Job::Apply { op: Op::Move { to, .. }, .. } if to == "INBOX")), "{jobs:?}");
    // The worker reads the account's Inbox: the ticket under a new key.
    listed(&mut s, "INBOX", vec![message("INBOX", 2, "Ticket 7", "ticket7@x"), message("INBOX", 1, "Earlier", "earlier@x")]);
    assert!(s.take_new_mail().is_empty(), "moved in, not new mail");
    listed(
        &mut s,
        "INBOX",
        vec![message("INBOX", 3, "Just in", "new@x"), message("INBOX", 2, "Ticket 7", "ticket7@x"), message("INBOX", 1, "Earlier", "earlier@x")],
    );
    assert_eq!(s.take_new_mail().iter().map(|m| m.subject.as_str()).collect::<Vec<_>>(), ["Just in"]);
    done(s);
}
