// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! A subject change refused once its copy is on the server, before the message is deleted: the
//! copy goes again, or, when it can't, the refusal says it stays, the try is kept and the next
//! finds it. Refused once the message is deleted, the change is made: the copy stands for it.

use quatrelle_jmap::subject_try;
use quatrelle_model::job::COPY_STAYS;

use super::*;

/// The copy's check refused by the server (its search by Message-ID): the copy is taken away
/// again, with UIDPLUS or without, the message as it was, the server's refusal said, the try let
/// go.
#[test]
fn a_refusal_after_the_copy_takes_it_away() {
    for caps in ["IMAP4rev1 UIDPLUS MOVE", "IMAP4rev1 MOVE"] {
        let st = server();
        st.lock().unwrap().caps = caps;
        st.lock().unwrap().refuse_command("UID SEARCH HEADER", "search busy", 1);
        let store = store("subject-after-copy-refused");
        let mut c = login(&st);
        let r = imap_set_subject(&mut c, &store, &inbox(1), "Paid", None, 0);
        assert!(matches!(&r, Err(NetError::No(m)) if m.contains("search busy")), "{caps}: {r:?}");
        assert_eq!(subjects(&st), untouched(), "{caps}: the copy taken away again");
        assert!(subject_try(&store, &inbox(1), "Paid").is_none(), "{caps}: the try let go");
    }
}

/// The copy can't be taken away again (its delete refused too): the refusal says it stays, the
/// try is kept, and asked again the copy is found, none put twice, and the message deleted.
#[test]
fn a_copy_that_cant_be_taken_away_is_said_and_found_again() {
    let st = server();
    st.lock().unwrap().refuse_command("UID SEARCH HEADER", "search busy", 1);
    st.lock().unwrap().refuse_expunge(1);
    let store = store("subject-copy-stays");
    let mut c = login(&st);
    let r = imap_set_subject(&mut c, &store, &inbox(1), "Paid", None, 0);
    assert!(matches!(&r, Err(NetError::Refused(m)) if m == COPY_STAYS), "{r:?}");
    assert_eq!(subjects(&st), [(1, "Invoice".to_string()), (2, "Other".to_string()), (3, "Paid".to_string())], "the copy stays beside it");
    assert!(subject_try(&store, &inbox(1), "Paid").is_some(), "the try kept");
    let r = imap_set_subject(&mut c, &store, &inbox(1), "Paid", None, 0).unwrap().unwrap();
    assert_eq!((r.to, r.kept), (inbox(3), None));
    assert_eq!(subjects(&st), [(2, "Other".to_string()), (3, "Paid".to_string())], "none put twice");
}

/// The message deleted after its copy was checked, and the server refusing to show whether it's
/// gone: the change is made (the copy stands for it), said kept beside it, never refused.
#[test]
fn a_message_not_seen_gone_is_kept_beside_its_copy() {
    let st = server();
    st.lock().unwrap().refuse_command("UID SEARCH UID", "search busy", 1);
    let mut c = login(&st);
    let r = imap_set_subject(&mut c, &store("subject-not-seen-gone"), &inbox(1), "Paid", None, 0).unwrap().unwrap();
    assert_eq!((r.to, r.kept.as_deref()), (inbox(3), Some("the server didn't show whether it was deleted")));
    assert_eq!(subjects(&st), [(2, "Other".to_string()), (3, "Paid".to_string())], "made on the server");
}

/// The account's thread says the copy stays as it is: the window keeps looking for it, so it
/// isn't mail arriving.
#[test]
fn the_worker_says_the_copy_stays() {
    let st = server();
    let store = store("subject-copy-stays-worker");
    let (mut pool, key) = started(&st, &store);
    st.lock().unwrap().refuse_command("UID SEARCH HEADER", "search busy", 1);
    st.lock().unwrap().refuse_expunge(1);
    pool.submit(set_subject(&key, "Paid", "Invoice"));
    let seen = until(&pool, "refused", |e| matches!(e, Event::OpFailed { op: Op::SetSubject { .. }, .. }));
    assert!(seen.iter().any(|e| matches!(e, Event::OpFailed { error, .. } if error == COPY_STAYS)), "{seen:?}");
    eventually("the subject put back here", || store.load_folder("a1", "INBOX").is_ok_and(|f| f.find(1).is_some_and(|m| m.subject == "Invoice")));
    drop(pool);
    let _ = std::fs::remove_dir_all(store.root());
}
