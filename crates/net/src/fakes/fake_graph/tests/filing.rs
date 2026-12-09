// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! A message filed in a folder over the fake Graph server arrives as mail received and read, at
//! its own date, not as a draft; mail moved into another mailbox is refused and stays where it
//! was, untouched (no copy Graph files there is the message).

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
    two_mailboxes_with(name, &mail("Mine", "o1"))
}

/// [`two_mailboxes`], the account's own message being `mine`.
fn two_mailboxes_with(name: &str, mine: &[u8]) -> (Server, crate::graph::Client, crate::jmap::State, Store) {
    let mut d = Data::default();
    let inbox = d.folder("Inbox", None, Some("inbox"));
    d.folder("Deleted Items", None, Some("deleteditems"));
    d.shared = vec![SUPPORT.into()];
    let theirs = d.shared_folder(SUPPORT, "Inbox", None, Some("inbox"));
    d.deliver(&inbox, mine, false, "2024-05-06T09:00:00Z");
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

/// A move whose messages are partly within one mailbox and partly bound for another moves none
/// of them: refused before anything is asked of the server, so it is never half done.
#[test]
fn a_move_partly_between_mailboxes_moves_nothing() {
    let (server, c, st, store) = two_mailboxes("graph-move-partly-between");
    let mine = store.load_folder("a1", "INBOX").unwrap().messages[0].key.clone();
    let theirs = store.load_folder("a1", THEIR_INBOX).unwrap().messages[0].key.clone();
    let calls = server.data.lock().unwrap().calls.len();
    // Into the account's own Deleted Items: its own message within its mailbox, the shared one's not.
    let refused = crate::graph::apply_remote(&c, &st, &Op::Move { keys: vec![mine, theirs], to: "Deleted Items".into() });
    assert!(matches!(refused, Err(crate::NetError::Refused(_))), "{refused:?}");
    assert_eq!(copies(&server, "Mine"), (vec![false], vec![]));
    assert_eq!(copies(&server, "Ticket"), (vec![], vec![true]));
    assert_eq!(server.data.lock().unwrap().calls.len(), calls, "nothing asked of the server");
}

/// A message whose fields alone don't make it: a Bcc, a Reply-To, its place in a thread, an
/// invitation.
const INVITATION: &[u8] = b"From: Zoe Park <zoe@contoso.example>\r\nTo: support@contoso.example\r\nBcc: me@contoso.example\r\n\
Reply-To: desk@contoso.example\r\nSubject: Mine\r\nDate: Mon, 6 May 2024 09:00:00 +0000\r\nMessage-ID: <invite@x>\r\n\
In-Reply-To: <plan@x>\r\nReferences: <plan@x>\r\nMIME-Version: 1.0\r\nContent-Type: multipart/alternative; boundary=\"b\"\r\n\r\n\
--b\r\nContent-Type: text/plain; charset=utf-8\r\n\r\nCome to the review.\r\n\
--b\r\nContent-Type: text/calendar; method=REQUEST; charset=utf-8\r\n\r\nBEGIN:VCALENDAR\r\nMETHOD:REQUEST\r\nBEGIN:VEVENT\r\n\
UID:review@x\r\nDTSTART:20240510T090000Z\r\nDTEND:20240510T100000Z\r\nSUMMARY:Review\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n--b--\r\n";

/// Mail moved between two mailboxes of a Microsoft 365 account is refused and stays where it
/// was, untouched: Graph moves within one mailbox only, and a message it is given whole (its
/// MIME source) it makes a draft, at the time it's made. The copy filed in 1.9 was rebuilt from
/// a few fields (no Bcc, Reply-To, thread or invitation, received at its sending time), and the
/// original deleted: the message was lost as it came.
#[test]
fn mail_is_never_moved_between_mailboxes_by_a_rebuilt_copy() {
    let (server, c, st, store) = two_mailboxes_with("graph-move-between-rebuilt", INVITATION);
    let held = |server: &Server| -> Vec<(String, String, Vec<u8>, bool)> {
        let d = server.data.lock().unwrap();
        d.messages.iter().map(|m| (m.id.clone(), m.folder.clone(), m.raw.clone(), m.read)).collect()
    };
    let before = held(&server);
    let key = |folder: &str| store.load_folder("a1", folder).unwrap().messages[0].key.clone();
    let (mine, ticket) = (key("INBOX"), key(THEIR_INBOX));
    let into_theirs = crate::graph::apply_remote(&c, &st, &Op::Move { keys: vec![mine], to: THEIR_INBOX.into() });
    assert_eq!(copies(&server, "Mine"), (vec![false], vec![]), "where it was, and only there");
    let into_mine = crate::graph::apply_remote(&c, &st, &Op::Move { keys: vec![ticket], to: "INBOX".into() });
    assert_eq!(copies(&server, "Ticket"), (vec![], vec![true]), "where it was, and only there");
    assert_eq!(held(&server), before, "nothing filed, nothing removed");
    for refused in [into_theirs, into_mine] {
        assert!(
            matches!(&refused, Err(crate::NetError::Refused(m)) if m == quatrelle_model::job::GRAPH_MOVE_BETWEEN_REFUSED),
            "refused for good, in Quatrelle's words: {refused:?}"
        );
    }
}
