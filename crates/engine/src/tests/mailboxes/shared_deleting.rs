// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Engine tests: Delete in another mailbox opened in an Exchange account. Mail goes to that
//! mailbox's own Deleted Items; in those, or in a mailbox that has none, it's deleted for good,
//! as Outlook does (the window asks first).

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
/// those it's for good, as in the account's own. In one that has none (its Inbox alone shared,
/// say) it's for good too, as Outlook does, the window having asked first: it was refused ("this
/// account has no Deleted Items folder"), and in another mailbox's Deleted Items it did nothing
/// (the message was "moved" to where it was).
#[test]
fn delete_in_another_mailbox_goes_to_its_deleted_items_or_is_for_good() {
    let (mut s, id) = session("shared-deleting");
    let ops = deleted(&mut s, &id, "Help/Inbox").unwrap();
    assert!(matches!(ops.as_slice(), [Op::Move { to, .. }] if to == "Help/Deleted Items"), "{ops:?}");
    for folder in ["Help/Deleted Items", "Support/Inbox"] {
        let ops = deleted(&mut s, &id, folder).unwrap_or_else(|e| panic!("{folder}: {e}"));
        assert!(matches!(ops.as_slice(), [Op::Expunge { .. }]), "{folder}: {ops:?}");
        assert!(s.list.is_empty(), "{folder}");
    }
    done(s);
}
