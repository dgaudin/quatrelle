// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! A subject change taken up again after a stop part-way (issue #392): what a try before left
//! on the server is never taken for a safe copy unless it is one, its marks too.

use super::*;

/// Message `uid` of the Inbox marked deleted, as another program marks it (without expunging).
fn marked_deleted(st: &Arc<Mutex<State>>, uid: u32) {
    let mut s = st.lock().unwrap();
    s.modseq += 1;
    let ms = s.modseq;
    if let Some(m) = s.mailbox("INBOX").and_then(|b| b.msgs.iter_mut().find(|m| m.uid == uid)) {
        m.flags.push("\\Deleted".into());
        m.modseq = ms;
    }
}

/// Another program's EXPUNGE: every message of the Inbox marked deleted goes.
fn others_expunge(st: &Arc<Mutex<State>>) {
    let mut s = st.lock().unwrap();
    let gone: Vec<u32> = s.mailbox("INBOX").unwrap().msgs.iter().filter(|m| m.flags.iter().any(|f| f == "\\Deleted")).map(|m| m.uid).collect();
    for uid in gone {
        s.expunge("INBOX", uid);
    }
}

/// Whether message `uid` of the Inbox is marked deleted.
fn is_marked(st: &Arc<Mutex<State>>, uid: u32) -> bool {
    held(st).iter().any(|(u, _, f)| *u == uid && f.iter().any(|f| f == "\\Deleted"))
}

/// A change cut before the message's delete, on a server with `caps`: both on the server (the
/// copy is 3), the change still queued, the account's worker stopped. Its key.
fn cut_before_the_delete(st: &Arc<Mutex<State>>, store: &Store, caps: &'static str) -> MessageKey {
    st.lock().unwrap().caps = caps;
    let (mut pool, key) = started(st, store);
    st.lock().unwrap().hang_up_on = Some("STORE 1 +FLAGS".into());
    pool.submit(set_subject(&key, "Paid", "Invoice"));
    eventually("cut before the delete", || st.lock().unwrap().hang_up_on.is_none());
    drop(pool);
    assert_eq!(subjects(st), [(1, "Invoice".to_string()), (2, "Other".to_string()), (3, "Paid".to_string())], "{caps}: both on the server");
    key
}

/// The account's worker started again on `st`.
fn restarted(st: &Arc<Mutex<State>>, store: &Store) -> crate::worker::Pool {
    let mut pool = crate::worker::Pool::new(store.clone(), Arc::new(crate::worker::MemoryCredentials::default()));
    pool.submit(Job::Start { account: account(serve_tcp(st)), password: Some(Secret("pw".into())) });
    pool
}

/// The copy put by a try cut before the delete is marked deleted meanwhile (another program, or
/// a try cut while taking a copy away): found again, it's no safe copy until its mark is off.
/// The mark is taken off before the message goes, with UIDPLUS or without (where an EXPUNGE
/// takes every message marked): another program's expunge after leaves the copy.
#[test]
fn a_copy_found_marked_deleted_is_unmarked_before_the_message_goes() {
    for caps in ["IMAP4rev1 UIDPLUS MOVE", "IMAP4rev1 MOVE"] {
        let st = server();
        let store = store(&format!("subject-copy-marked-{}", caps.len()));
        let key = cut_before_the_delete(&st, &store, caps);
        marked_deleted(&st, 3);
        let pool = restarted(&st, &store);
        until(&pool, "replaced", |e| matches!(e, Event::Replaced { from, .. } if *from == key));
        eventually("the change done", || store.first_op("a1").is_ok_and(|o| o.is_none()));
        drop(pool);
        assert!(one_at_least(&st), "{caps}: {:?}", held(&st));
        assert!(!is_marked(&st, 3), "{caps}: the copy unmarked: {:?}", held(&st));
        others_expunge(&st);
        assert!(one_at_least(&st), "{caps}: another program's expunge leaves the copy: {:?}", held(&st));
        assert_eq!(subjects(&st), [(2, "Other".to_string()), (3, "Paid".to_string())], "{caps}");
        let _ = std::fs::remove_dir_all(store.root());
    }
}

/// The copy found marked deleted, and the server won't take the mark off: the message stays,
/// unmarked, the change is refused.
#[test]
fn a_copy_that_stays_marked_deleted_keeps_the_message() {
    let st = server();
    let store = store("subject-copy-stays-marked");
    let key = cut_before_the_delete(&st, &store, "IMAP4rev1 UIDPLUS MOVE");
    marked_deleted(&st, 3);
    st.lock().unwrap().ignore_command("UID STORE 3 -FLAGS", 9);
    let pool = restarted(&st, &store);
    let seen = until(&pool, "refused", |e| matches!(e, Event::OpFailed { op: Op::SetSubject { key: k, .. }, .. } if *k == key));
    assert!(seen.iter().any(|e| matches!(e, Event::OpFailed { error, .. } if error.contains("marked deleted"))), "{seen:?}");
    drop(pool);
    assert!(held(&st).iter().any(|(u, s, f)| *u == 1 && s == "Invoice" && !f.iter().any(|f| f == "\\Deleted")), "the message kept: {:?}", held(&st));
    let _ = std::fs::remove_dir_all(store.root());
}

/// Without UIDPLUS an EXPUNGE takes every message marked deleted in the folder: with another one
/// marked (by another program), the message isn't deleted after its copy; both stay, said, and
/// the other one is left as it was, marked and there.
#[test]
fn without_uidplus_another_message_marked_deleted_is_never_expunged() {
    let st = server();
    st.lock().unwrap().caps = "IMAP4rev1 MOVE";
    marked_deleted(&st, 2);
    let mut c = login(&st);
    let r = imap_set_subject(&mut c, &store("subject-other-marked"), &inbox(1), "Paid", None).unwrap().unwrap();
    assert_eq!(r.to, inbox(3));
    assert!(r.kept.is_some(), "said");
    assert_eq!(subjects(&st), [(1, "Invoice".to_string()), (2, "Other".to_string()), (3, "Paid".to_string())]);
    assert!(!is_marked(&st, 1) && is_marked(&st, 2) && !is_marked(&st, 3), "{:?}", held(&st));
    assert!(!st.lock().unwrap().log.iter().any(|l| l == "EXPUNGE"), "no EXPUNGE sent");
}
