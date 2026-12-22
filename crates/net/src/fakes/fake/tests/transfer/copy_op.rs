// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! `Op::Copy`: mail copied to a folder of the same account, on each transport; an answer lost on
//! the way replayed for what is missing only.

use super::*;
use quatrelle_model::job::transfer::{JMAP_ONE_PER_MESSAGE_ID, TRANSFER_UNCONFIRMED};

fn copy(pool: &mut crate::worker::Pool, keys: Vec<MessageKey>, to: &str) {
    pool.submit(Job::Apply { account: "a1".into(), op: Op::Copy { keys, to: to.into(), ahead: None } });
}

/// Three messages of the Inbox, two copied to Work: the originals stay, the copies are the same
/// messages with their marks, and the folder's list shows them.
fn copies_two_of_three(kind: Kind) {
    let store = store(&format!("copy-op-{kind:?}"));
    let p = Peer::new(kind, "a1");
    for (s, seen) in [("one", true), ("two", false), ("three", false)] {
        p.deliver(&store, "INBOX", &mail(s, s), seen);
    }
    let mut pool = online(&store, &[&p]);
    let all = keys(&store, "a1", "INBOX");
    assert_eq!(all.len(), 3, "{kind:?}");
    let two: Vec<MessageKey> =
        store.load_folder("a1", "INBOX").unwrap().messages.into_iter().filter(|m| m.subject != "three").map(|m| m.key).collect();
    copy(&mut pool, two, "Work");
    eventually(&format!("{kind:?}: the copies listed"), || store.load_folder("a1", "Work").is_ok_and(|f| f.messages.len() == 2));
    let there = p.held(&store, "Work");
    assert_eq!(subjects(&there), ["one", "two"], "{kind:?}");
    for m in &there {
        let subject = quatrelle_mime::parse(&m.raw).unwrap().subject;
        assert_eq!(m.raw, mail(&subject, &subject), "{kind:?}: the same message");
        assert_eq!((m.seen, m.flagged), (subject == "one", false), "{kind:?}: its marks");
        assert_eq!(m.received, quatrelle_jmap::utc_date(CAME).unwrap(), "{kind:?}: when it came in");
    }
    assert_eq!(p.held(&store, "INBOX").len(), 3, "{kind:?}: the originals stay");
    eventually(&format!("{kind:?}: nothing waiting"), || store.load_ops("a1").is_ok_and(|o| o.is_empty()));
    drop(pool);
    let _ = std::fs::remove_dir_all(store.root());
}

#[test]
fn copy_op_on_imap() {
    copies_two_of_three(Kind::Imap);
}

#[test]
fn copy_op_on_jmap() {
    copies_two_of_three(Kind::Jmap);
}

#[test]
fn copy_op_on_ews() {
    copies_two_of_three(Kind::Ews);
}

#[test]
fn copy_op_on_graph() {
    copies_two_of_three(Kind::Graph);
}

/// The copies made, the connection cut before the answer: replayed, each is there once (beside
/// a copy the folder had before), those not made yet are, and nothing is said refused.
#[test]
fn a_lost_copy_answer_is_replayed_for_what_is_missing_only() {
    for kind in SERVERS {
        let store = store(&format!("copy-op-lost-{kind:?}"));
        let p = Peer::new(kind, "a1");
        for s in ["one", "two", "three"] {
            p.deliver(&store, "INBOX", &mail(s, s), false);
        }
        p.deliver(&store, "Work", &mail("one", "one"), true);
        let mut pool = online(&store, &[&p]);
        let all = keys(&store, "a1", "INBOX");
        p.cut_after_filing();
        copy(&mut pool, all, "Work");
        let end = Instant::now() + Duration::from_secs(40);
        let mut seen = Vec::new();
        while p.held(&store, "Work").len() < 4 || !store.load_ops("a1").unwrap().is_empty() {
            assert!(Instant::now() < end, "{kind:?}: the copy never ended: {seen:?}");
            pool.submit(Job::SyncAll { account: "a1".into() });
            while let Some(e) = pool.wait(Duration::from_millis(200)) {
                seen.push(e);
            }
        }
        assert!(!seen.iter().any(|e| matches!(e, Event::OpFailed { .. })), "{kind:?}: {seen:?}");
        assert_eq!(subjects(&p.held(&store, "Work")), ["one", "one", "three", "two"], "{kind:?}: each copied once, beside the one there before");
        assert_eq!(p.held(&store, "INBOX").len(), 3, "{kind:?}");
        drop(pool);
        let _ = std::fs::remove_dir_all(store.root());
    }
}

/// One without a Message-ID can't be told apart once the answer is lost: it isn't copied a
/// second time, and that's said.
#[test]
fn a_lost_copy_of_a_message_without_a_message_id_is_said_not_made_twice() {
    for kind in SERVERS {
        let store = store(&format!("copy-op-bare-{kind:?}"));
        let p = Peer::new(kind, "a1");
        p.deliver(&store, "INBOX", b"From: zoe@studio.example\r\nSubject: bare\r\n\r\nNotes.\r\n", false);
        let mut pool = online(&store, &[&p]);
        let all = keys(&store, "a1", "INBOX");
        p.cut_after_filing();
        copy(&mut pool, all, "Work");
        let end = Instant::now() + Duration::from_secs(40);
        let mut said = None;
        while said.is_none() {
            assert!(Instant::now() < end, "{kind:?}: never said");
            pool.submit(Job::SyncAll { account: "a1".into() });
            while let Some(e) = pool.wait(Duration::from_millis(200)) {
                if let Event::OpFailed { error, .. } = e {
                    said = Some(error);
                }
            }
        }
        assert!(said.as_deref().is_some_and(|s| s.contains(TRANSFER_UNCONFIRMED)), "{kind:?}: {said:?}");
        assert_eq!(p.held(&store, "Work").len(), 1, "{kind:?}");
        drop(pool);
        let _ = std::fs::remove_dir_all(store.root());
    }
}

/// A JMAP server that keeps one message for each Message-ID makes no copy: said so.
#[test]
fn a_jmap_server_with_one_message_per_id_refuses_the_copy_and_says_so() {
    let store = store("copy-op-one-per-id");
    let p = Peer::new(Kind::Jmap, "a1");
    p.deliver(&store, "INBOX", &mail("one", "one"), false);
    if let Server::Jmap(s) = &p.server {
        s.data.lock().unwrap().one_per_message_id = true;
    }
    let mut pool = online(&store, &[&p]);
    copy(&mut pool, keys(&store, "a1", "INBOX"), "Work");
    let seen = until(&pool, "refused", |e| matches!(e, Event::OpFailed { .. }));
    assert!(matches!(seen.last(), Some(Event::OpFailed { error, .. }) if error.contains(JMAP_ONE_PER_MESSAGE_ID)), "{seen:?}");
    assert_eq!((p.held(&store, "INBOX").len(), p.held(&store, "Work").len()), (1, 0));
    drop(pool);
    let _ = std::fs::remove_dir_all(store.root());
}

/// Into another mailbox opened here, which grommunio never copies to itself: a checked copy, the
/// original left where it was.
#[test]
fn a_copy_between_mailboxes_the_server_refuses_is_a_checked_copy() {
    const SUPPORT: &str = "support@contoso.example";
    let mut d = fake_ews::Data::default();
    d.between.refused = true;
    let inbox = d.folder("Inbox", None, Some("inbox"), "IPF.Note");
    let shared = fake_ews::SharedBox { address: SUPPORT.into(), name: "Support".into(), automap: false, legacy: false, granted: true };
    let support = d.shared_mailbox(shared);
    d.deliver(&inbox, &mail("Contract", "c1"), false, CAME);
    let p = Peer { id: "a1".into(), kind: Kind::Ews, server: Server::Ews(fake_ews::serve(d)) };
    let store = store("copy-op-between");
    let mut pool = crate::worker::Pool::new(store.clone(), Arc::new(crate::worker::MemoryCredentials::default()));
    pool.submit(Job::Start { account: AccountConfig { shared_mailboxes: vec![SUPPORT.into()], ..p.account() }, password: p.secret() });
    until(&pool, "online", |e| matches!(e, Event::Status { status: SyncStatus::Online { .. }, .. }));
    copy(&mut pool, keys(&store, "a1", "INBOX"), "Support/Inbox");
    let Server::Ews(s) = &p.server else { return };
    eventually("the copy in Support's Inbox", || s.data.lock().unwrap().items.iter().any(|i| i.folder == support));
    eventually("the copy ended", || store.load_ops("a1").is_ok_and(|o| o.is_empty()));
    let d = s.data.lock().unwrap();
    let within = |f: &str| d.items.iter().filter(|i| i.folder == f).count();
    assert_eq!((within(&inbox), within(&support)), (1, 1), "{:?}", d.calls);
}
