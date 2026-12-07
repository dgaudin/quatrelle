// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! A message filed in a folder over the fake Graph server arrives as mail received and read, at
//! its own date, not as a draft; mail moved into another mailbox is filed there the same way,
//! checked, and only then removed where it was.

use super::*;

#[test]
fn a_filed_message_is_received_and_read_not_a_draft() {
    let mut d = Data::default();
    let inbox = d.folder("Inbox", None, Some("inbox"));
    d.folder("Drafts", None, Some("drafts"));
    let server = serve(d);
    let c = crate::graph::Client::connect(&server.base, TOKEN).unwrap();
    let mut st = crate::jmap::State::default();
    crate::graph::list_folders(&c, &mut st, "a1", &[]).unwrap();
    let raw = b"From: Zoe <zoe@x.example>\r\nTo: me@x.example\r\nSubject: Filed\r\nDate: Wed, 17 Jul 1996 02:44:25 -0700\r\nMessage-ID: <f@x>\r\n\r\nHello.\r\n";
    let id = crate::graph::append_received(&c, &st, "INBOX", raw).unwrap();
    let data = server.data.lock().unwrap();
    let m = data.messages.iter().find(|m| m.id == id).unwrap();
    assert!(m.folder == inbox && m.read && !m.draft, "in the folder, read, not a draft");
    assert!(m.received.starts_with("1996-07-17T09:44:25"), "at its own date: {}", m.received);
}

/// The Inbox of a shared mailbox, beside the account's own, each with one message: the account's
/// unread, the shared one's read. The client, the folders listed and the mail numbered here.
fn two_mailboxes(name: &str) -> (Server, crate::graph::Client, crate::jmap::State, Store) {
    let mut d = Data::default();
    let inbox = d.folder("Inbox", None, Some("inbox"));
    d.folder("Deleted Items", None, Some("deleteditems"));
    d.shared = vec![SUPPORT.into()];
    let theirs = d.shared_folder(SUPPORT, "Inbox", None, Some("inbox"));
    d.deliver(&inbox, &mail("Mine", "o1"), false, "2024-05-06T09:00:00Z");
    d.deliver(&theirs, &mail("Ticket", "s1"), true, "2024-05-06T10:00:00Z");
    let server = serve(d);
    let c = crate::graph::Client::connect(&server.base, TOKEN).unwrap();
    let mut st = crate::jmap::State::default();
    crate::graph::list_folders(&c, &mut st, "a1", &[SUPPORT.to_string()]).unwrap();
    let store = crate::fake::tests_store(name);
    let opts = crate::sync::SyncOptions { prefetch: 0, ..Default::default() };
    for folder in ["INBOX", THEIR_INBOX] {
        crate::graph::sync_folder(&c, &mut st, &store, "a1", folder, &opts).unwrap();
    }
    (server, c, st, store)
}

const SUPPORT: &str = "support@contoso.example";
const THEIR_INBOX: &str = "support@contoso.example/Inbox";

/// Where the server has a message by its subject: (in the account's mailbox, in the shared one),
/// with its read state there; the ones deleted (recoverable) aren't counted.
fn copies(server: &Server, subject: &str) -> (Vec<bool>, Vec<bool>) {
    let d = server.data.lock().unwrap();
    let top = format!("root-{SUPPORT}");
    let theirs = d.folders.iter().find(|f| f.name == "Inbox" && f.parent == top).map(|f| f.id.clone()).unwrap_or_default();
    let read_in = |shared: bool| -> Vec<bool> {
        d.messages
            .iter()
            .filter(|m| quatrelle_mime::parse(&m.raw).is_some_and(|p| p.subject == subject))
            .filter(|m| (m.folder == theirs) == shared)
            .map(|m| m.read)
            .collect()
    };
    (read_in(false), read_in(true))
}

/// Mail moved between the account's own mailbox and a shared one, either way: Graph moves within
/// one mailbox only, so each is filed there as mail received, with its read state, and then
/// removed where it was. Asked for as a move, the server found no such folder in the message's
/// mailbox, and that answer was taken for the message already gone: the change was done here
/// only, and the mail came back where it was at the next sync.
#[test]
fn mail_moved_between_mailboxes_is_filed_there_and_then_removed() {
    let (server, c, st, store) = two_mailboxes("graph-move-between");
    let key = |folder: &str| store.load_folder("a1", folder).unwrap().messages[0].key.clone();
    let (mine, ticket) = (key("INBOX"), key(THEIR_INBOX));
    crate::graph::apply_remote(&c, &st, &Op::Move { keys: vec![mine], to: THEIR_INBOX.into() }).unwrap();
    assert_eq!(copies(&server, "Mine"), (vec![], vec![false]), "in the shared mailbox only, unread as it was");
    crate::graph::apply_remote(&c, &st, &Op::Move { keys: vec![ticket], to: "INBOX".into() }).unwrap();
    assert_eq!(copies(&server, "Ticket"), (vec![true], vec![]), "in the account's own only, read as it was");
    let d = server.data.lock().unwrap();
    assert!(d.messages.iter().all(|m| !m.draft), "filed as mail received, not as drafts");
}

/// A move between mailboxes whose copy can't be checked there leaves the mail where it was, and
/// only there: the copy filed is taken away again, and the change fails (it is said, and the
/// folders read again). Never lost; at worst, when the original can't be removed, one copy too many.
#[test]
fn a_move_between_mailboxes_that_fails_leaves_the_mail_where_it_was() {
    let (server, c, st, store) = two_mailboxes("graph-move-between-fails");
    let mine = store.load_folder("a1", "INBOX").unwrap().messages[0].key.clone();
    let to_theirs = Op::Move { keys: vec![mine], to: THEIR_INBOX.into() };
    server.data.lock().unwrap().forbid = vec!["GET /users/".into()];
    assert!(crate::graph::apply_remote(&c, &st, &to_theirs).is_err(), "the move failed");
    assert_eq!(copies(&server, "Mine"), (vec![false], vec![]), "where it was, and only there");
    // Its removal refused: the copy stays (one too many, never none).
    server.data.lock().unwrap().forbid = vec!["DELETE /me/".into()];
    assert!(crate::graph::apply_remote(&c, &st, &to_theirs).is_err(), "the original couldn't be removed");
    assert_eq!(copies(&server, "Mine"), (vec![false], vec![false]), "a copy too many, nothing lost");
}
