// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! A subject change that can't be made never holds up the changes after it: a message too big
//! for its copy to be read back is refused before anything is put, and one whose change cuts the
//! connection each time it's sent is given up after a few tries.

use super::*;

/// A message the server says is as big as a source Quatrelle reads at most, and whose source it
/// sends as more than that: refused before anything is put, the message as it was.
#[test]
fn a_message_too_big_to_be_read_back_is_refused_before_anything_is_put() {
    let st = server();
    st.lock().unwrap().size_said = Some(u32::try_from(crate::imap::MAX_LITERAL).unwrap());
    st.lock().unwrap().huge_on = Some("BODY.PEEK[]".into());
    let store = store("subject-too-big");
    let mut c = login(&st);
    let r = imap_set_subject(&mut c, &store, &inbox(1), "Paid", None);
    assert!(matches!(&r, Err(NetError::No(m)) if m.contains("too big")), "{r:?}");
    assert_eq!(subjects(&st), untouched());
    assert!(!st.lock().unwrap().log.iter().any(|l| l.to_ascii_uppercase().starts_with("APPEND")), "nothing put");
    let _ = std::fs::remove_dir_all(store.root());
}

/// The connection cut each time the message's source is sent (a server that breaks on it): the
/// change is given up after a few tries, said, the message as it was; the change after it goes.
#[test]
fn a_change_cutting_the_connection_each_time_doesnt_hold_up_the_next() {
    let st = server();
    let store = store("subject-cut-each-time");
    let mut pool = crate::worker::Pool::new(store.clone(), Arc::new(crate::worker::MemoryCredentials::default()));
    pool.opts.prefetch = 0;
    pool.submit(Job::Start { account: account(serve_tcp(&st)), password: Some(Secret("pw".into())) });
    until(&pool, "online", |e| matches!(e, Event::Status { status: SyncStatus::Online { .. }, .. }));
    eventually("listed", || store.load_folder("a1", "INBOX").is_ok_and(|f| f.messages.len() == 2));
    let key = store.load_folder("a1", "INBOX").unwrap().messages.iter().find(|m| m.subject == "Invoice").unwrap().key.clone();
    let other = MessageKey { uid: 2, ..key.clone() };
    st.lock().unwrap().huge_on = Some("BODY.PEEK[]".into());
    pool.submit(set_subject(&key, "Paid", "Invoice"));
    pool.submit(Job::Apply { account: "a1".into(), op: Op::SetFlag { keys: vec![other], flag: Flag::Flagged, on: true, all: false } });
    // Connected again at once each time, not after the wait that grows with each cut.
    let end = Instant::now() + Duration::from_secs(30);
    let mut seen = Vec::new();
    while !seen.iter().any(|e| matches!(e, Event::OpFailed { op: Op::SetSubject { .. }, .. })) {
        assert!(Instant::now() < end, "the change never given up: {seen:?}");
        pool.submit(Job::SyncAll { account: "a1".into() });
        while let Some(e) = pool.wait(Duration::from_millis(200)) {
            seen.push(e);
        }
    }
    let flagged = || held(&st).iter().any(|(u, _, f)| *u == 2 && f.iter().any(|f| f == "\\Flagged"));
    let end = Instant::now() + Duration::from_secs(20);
    while !flagged() {
        assert!(Instant::now() < end, "the change after it never made");
        pool.submit(Job::SyncAll { account: "a1".into() });
        while pool.wait(Duration::from_millis(200)).is_some() {}
    }
    assert!(one_at_least(&st));
    assert!(subjects(&st).iter().any(|(u, s)| *u == 1 && s == "Invoice"), "the message as it was: {:?}", subjects(&st));
    drop(pool);
    let _ = std::fs::remove_dir_all(store.root());
}
