// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Engine tests: mail isn't moved between two mailboxes of a Microsoft 365 account (its own
//! and a shared one): no copy Graph files in the other mailbox is the message, so the move is
//! refused before anything changes, said in Quatrelle's words, and the mail stays where it was.
//! Within one mailbox it moves as ever.

use super::*;
use quatrelle_model::job::GRAPH_MOVE_BETWEEN_REFUSED;
use quatrelle_model::{Folder, MessageKey, Op};

const SUPPORT: &str = "support@contoso.example";
const THEIR_INBOX: &str = "support@contoso.example/Inbox";

/// A Microsoft 365 account that opens a shared mailbox (its folders named after its address,
/// as Graph lists them), one message in its own Projects and one in the shared Inbox.
fn session(name: &str) -> (Session, String) {
    let mut s = Session::open(Some(temp(name)), quatrelle_model::dates::Clock::new(NOW, 0));
    let added = s.run("account.add", &json!({"email": "riley@contoso.example", "password": "pw"}));
    let id = added.unwrap()["account"].as_str().unwrap().to_string();
    if let Some(a) = s.accounts.iter_mut().find(|a| a.config.id == id) {
        a.config.graph = Some(quatrelle_model::GRAPH_URL.into());
        a.config.shared_mailboxes = vec![SUPPORT.into()];
    }
    let f = |path: &str, role: FolderRole| Folder {
        account: id.clone(),
        path: path.into(),
        delimiter: Some('/'),
        selectable: true,
        role,
        ..Default::default()
    };
    let folders = vec![
        f("INBOX", FolderRole::Inbox),
        f("Projects", FolderRole::Other),
        f("Clients", FolderRole::Other),
        f("Deleted Items", FolderRole::Trash),
        f(SUPPORT, FolderRole::Other),
        f(THEIR_INBOX, FolderRole::Other),
        f("support@contoso.example/Deleted Items", FolderRole::Other),
    ];
    s.apply(Event::Folders { account: id.clone(), folders });
    for folder in ["Projects", THEIR_INBOX] {
        let key = MessageKey { account: id.clone(), folder: folder.into(), validity: 9, uid: 1 };
        let messages = vec![quatrelle_model::Summary {
            key,
            subject: format!("In {folder}"),
            message_id: format!("{}@x", folder.len()),
            date: NOW - 60,
            ..Default::default()
        }];
        let st = quatrelle_store::FolderState { validity: 9, uid_next: 2, highest_modseq: 0, messages, window: 0 };
        s.store.as_ref().unwrap().save_folder(&id, folder, &st).unwrap();
    }
    s.take_jobs();
    (s, id)
}

/// The moves queued.
fn moves(s: &mut Session) -> Vec<Op> {
    s.take_jobs()
        .into_iter()
        .filter_map(|j| match j {
            Job::Apply { op: op @ Op::Move { .. }, .. } => Some(op),
            _ => None,
        })
        .collect()
}

/// The one message of `folder` selected, in that folder open.
fn select_in(s: &mut Session, id: &str, folder: &str) {
    s.run("folder.open", &json!({"account": id, "folder": folder})).unwrap();
    let key = s.list.first().map(|m| m.key.to_id()).unwrap();
    s.run("list.select", &json!({"key": key})).unwrap();
}

/// Move to a folder of the shared mailbox, either way, is refused in Quatrelle's words: nothing
/// queued, the mail still in the list where it was, nothing to undo. Within the account's own
/// mailbox it moves.
#[test]
fn a_move_between_mailboxes_on_microsoft_365_is_refused_before_anything_changes() {
    let (mut s, id) = session("graph-between");
    for (from, to) in [("Projects", THEIR_INBOX), (THEIR_INBOX, "Clients")] {
        select_in(&mut s, &id, from);
        let refused = s.run("mail.move", &json!({"folder": to}));
        assert!(matches!(&refused, Err(CmdError::Failed(m)) if m == GRAPH_MOVE_BETWEEN_REFUSED), "{from} → {to}: {refused:?}");
        assert_eq!(moves(&mut s), [], "{from} → {to}: nothing queued");
        assert_eq!(s.list.len(), 1, "{from} → {to}: still in the list");
    }
    select_in(&mut s, &id, "Projects");
    s.run("mail.move", &json!({"folder": "Clients"})).unwrap();
    assert!(matches!(moves(&mut s).as_slice(), [Op::Move { to, .. }] if to == "Clients"), "within its mailbox it moves");
}

/// A move between the mailboxes that comes another way than a command (a snooze, a blocked
/// sender's mail sent to the account's own Junk, an undo) leaves out what would cross, and says
/// why once.
#[test]
fn a_move_between_mailboxes_from_elsewhere_leaves_out_what_would_cross() {
    let (mut s, id) = session("graph-between-elsewhere");
    let theirs = MessageKey { account: id.clone(), folder: THEIR_INBOX.into(), validity: 9, uid: 1 };
    let mine = MessageKey { account: id.clone(), folder: "Projects".into(), validity: 9, uid: 1 };
    s.apply_op(&id, Op::Move { keys: vec![theirs.clone(), mine.clone()], to: "Clients".into() });
    assert!(matches!(moves(&mut s).as_slice(), [Op::Move { keys, .. }] if *keys == [mine]), "only the account's own moved");
    s.apply_op(&id, Op::Move { keys: vec![theirs], to: "Deleted Items".into() });
    assert_eq!(moves(&mut s), [], "nothing left to move");
    let said: Vec<&str> = s.notices.iter().map(|n| n.text.as_str()).filter(|t| *t == GRAPH_MOVE_BETWEEN_REFUSED).collect();
    assert_eq!(said.len(), 1, "said once: {:?}", s.notices);
    assert_eq!(s.folder_state(&id, THEIR_INBOX).messages.len(), 1, "still where it was");
}

/// Snoozing the shared mailbox's mail would move it into the account's own Snoozed folder:
/// refused, nothing remembered.
#[test]
fn snoozing_another_mailboxs_mail_on_microsoft_365_is_refused() {
    let (mut s, id) = session("graph-between-snooze");
    select_in(&mut s, &id, THEIR_INBOX);
    let refused = s.run("mail.snooze", &json!({"until": NOW + 3600}));
    assert!(matches!(&refused, Err(CmdError::Failed(m)) if m == GRAPH_MOVE_BETWEEN_REFUSED), "{refused:?}");
    assert!(s.snoozes.is_empty(), "nothing remembered");
    assert_eq!(moves(&mut s), []);
}
