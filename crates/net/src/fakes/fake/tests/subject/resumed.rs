// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! A subject change taken up again after a stop part-way (issue #392): what a try before left
//! on the server is never taken for a safe copy unless it is one, its marks too.

use super::*;

/// Another program's EXPUNGE: every message of the Inbox marked deleted goes.
fn others_expunge(st: &Arc<Mutex<State>>) {
    let mut s = st.lock().unwrap();
    let gone: Vec<u32> = s.mailbox("INBOX").unwrap().msgs.iter().filter(|m| m.flags.iter().any(|f| f == "\\Deleted")).map(|m| m.uid).collect();
    for uid in gone {
        s.expunge("INBOX", uid);
    }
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
/// unmarked, the change is refused, saying the copy (put by the try before) may stay.
#[test]
fn a_copy_that_stays_marked_deleted_keeps_the_message() {
    let st = server();
    let store = store("subject-copy-stays-marked");
    let key = cut_before_the_delete(&st, &store, "IMAP4rev1 UIDPLUS MOVE");
    marked_deleted(&st, 3);
    st.lock().unwrap().ignore_command("UID STORE 3 -FLAGS", 9);
    let pool = restarted(&st, &store);
    let seen = until(&pool, "refused", |e| matches!(e, Event::OpFailed { op: Op::SetSubject { key: k, .. }, .. } if *k == key));
    assert!(seen.iter().any(|e| matches!(e, Event::OpFailed { error, .. } if error == quatrelle_model::job::COPY_STAYS)), "{seen:?}");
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
    let r = imap_set_subject(&mut c, &store("subject-other-marked"), &inbox(1), "Paid", None, 0).unwrap().unwrap();
    assert_eq!(r.to, inbox(3));
    assert!(r.kept.is_some(), "said");
    assert_eq!(subjects(&st), [(1, "Invoice".to_string()), (2, "Other".to_string()), (3, "Paid".to_string())]);
    assert!(!is_marked(&st, 1) && is_marked(&st, 2) && !is_marked(&st, 3), "{:?}", held(&st));
    assert!(!st.lock().unwrap().log.iter().any(|l| l == "EXPUNGE"), "no EXPUNGE sent");
}

/// Two copies of one message, byte for byte (imported twice), each given the same subject, one
/// after the other: the first one's copy isn't taken for the second's, so two stay, each with
/// its own marks.
#[test]
fn two_copies_of_a_message_each_get_their_own_copy() {
    let st = State::new();
    let raw = b"From: Zoe <zoe@studio.example>\r\nSubject: Invoice\r\nMessage-ID: <twice@studio.example>\r\n\r\nBody.\r\n".to_vec();
    {
        let mut s = st.lock().unwrap();
        let a = s.add_raw("INBOX", raw.clone());
        s.set_flags("INBOX", a, &["\\Seen"]);
        let b = s.add_raw("INBOX", raw);
        s.set_flags("INBOX", b, &["\\Flagged"]);
    }
    let store = store("subject-twins");
    let mut c = login(&st);
    assert_eq!(imap_set_subject(&mut c, &store, &inbox(1), "Paid", None, 0).unwrap().map(|r| r.to), Some(inbox(3)));
    assert_eq!(imap_set_subject(&mut c, &store, &inbox(2), "Paid", None, 0).unwrap().map(|r| r.to), Some(inbox(4)), "a copy of its own");
    let held = held(&st);
    assert_eq!(held.iter().map(|(u, s, _)| (*u, s.as_str())).collect::<Vec<_>>(), [(3, "Paid"), (4, "Paid")]);
    assert_eq!(held.iter().map(|(_, _, f)| f.clone()).collect::<Vec<_>>(), [vec!["\\Seen".to_string()], vec!["\\Flagged".to_string()]]);
}

/// A change cut once the message was deleted, before its answer; a sync after takes the message's
/// source away from here with it. Taken up again, its copy is found by what the try noted, and a
/// change queued after it naming the message is made on the copy.
#[test]
fn a_change_cut_after_the_delete_finds_its_copy_without_the_source() {
    let st = server();
    let store = store("subject-cut-after-delete");
    let (mut pool, key) = started(&st, &store);
    st.lock().unwrap().hang_up_on = Some("SEARCH UID 1".into());
    pool.submit(set_subject(&key, "Paid", "Invoice"));
    eventually("cut after the delete", || st.lock().unwrap().hang_up_on.is_none());
    drop(pool);
    assert_eq!(subjects(&st), [(2, "Other".to_string()), (3, "Paid".to_string())], "the message deleted");
    store.remove_body(&key);
    store.add_op("a1", Op::SetFlag { keys: vec![key.clone()], flag: Flag::Flagged, on: false, all: false }).unwrap();
    let pool = restarted(&st, &store);
    let seen = until(&pool, "replaced", |e| matches!(e, Event::Replaced { from, .. } if *from == key));
    assert!(seen.iter().any(|e| matches!(e, Event::Replaced { to, .. } if *to == inbox(3))), "the copy followed: {seen:?}");
    eventually("the flag cleared on the copy", || held(&st).iter().any(|(u, _, f)| *u == 3 && !f.iter().any(|f| f == "\\Flagged")));
    drop(pool);
    let _ = std::fs::remove_dir_all(store.root());
}
