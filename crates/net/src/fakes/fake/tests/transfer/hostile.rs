// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Transfers of a stranger's mail: what the log says of it, what a message made to be costly
//! does, and what the target's server learns of the source's.

use super::*;

/// What a message says, wherever it's read: its subject, its sender, its Message-ID, its text.
const TOLD: [&str; 4] = ["Zebrafish", "zq7sender", "zq7ident", "zq7words"];

fn telling(n: usize) -> Vec<u8> {
    format!(
        "From: Zoe <zq7sender{n}@studio.example>\r\nTo: me@studio.example\r\nSubject: Zebrafish {n}\r\nMessage-ID: <zq7ident{n}@studio.example>\r\n\
         Date: Wed, 14 Oct 2026 09:30:00 +0000\r\n\r\nzq7words.\r\n"
    )
    .into_bytes()
}

/// A transfer that is cut, then ends for want of room: the log has the lot and numbers, nothing
/// of the messages.
#[test]
fn the_log_says_nothing_of_the_messages() {
    let tap = crate::fakes::logs::tap(|l| TOLD.iter().any(|t| l.contains(t)) || l.contains("transfer 1"));
    for kind in ALL {
        let store = store(&format!("transfer-log-{kind:?}"));
        let (from, to) = (Peer::new(Kind::Imap, "a1"), Peer::new(kind, "a2"));
        (0..4).for_each(|n| from.deliver(&store, "INBOX", &telling(n), false));
        let mut pool = online(&store, &[&from, &to]);
        lot_of(&store, "a1", &keys(&store, "a1", "INBOX"), &to.account(), "Work", false);
        to.cut_after_skipping(1);
        to.full_after(3);
        let done = drive(&mut pool, &store, &to, false);
        assert_eq!(done.filed + done.kept.len(), 4, "{kind:?}: {done:?}");
        drop(pool);
        let _ = std::fs::remove_dir_all(store.root());
    }
    let lines = tap.lines();
    assert!(lines.iter().any(|l| l.contains("transfer 1")), "the log is heard");
    let told: Vec<&String> = lines.iter().filter(|l| TOLD.iter().any(|t| l.contains(t))).collect();
    assert!(told.is_empty(), "{told:?}");
}

/// Ten thousand parts, and a header field of a megabyte, to Microsoft 365, where a message is
/// taken apart: each is filed or stays, and the one after them goes.
#[test]
fn a_message_made_to_be_costly_stops_nothing() {
    let parts = "--b\r\nContent-Type: text/plain\r\nContent-Disposition: attachment; filename=\"a.txt\"\r\n\r\nx\r\n".repeat(10_000);
    let many = format!(
        "From: zoe@studio.example\r\nSubject: many\r\nMessage-ID: <many@studio.example>\r\nMIME-Version: 1.0\r\nContent-Type: multipart/mixed; boundary=b\r\n\r\n{parts}--b--\r\n"
    );
    let long = format!(
        "From: zoe@studio.example\r\nSubject: long\r\nX-Long: {}\r\nMessage-ID: <long@studio.example>\r\n\r\nHello.\r\n",
        "a ".repeat(500_000)
    );
    let store = store("transfer-costly");
    let (from, to) = (Peer::new(Kind::Local, "a1"), Peer::new(Kind::Graph, "a2"));
    for raw in [many.as_bytes(), long.as_bytes(), &mail("one", "one")] {
        from.deliver(&store, "INBOX", raw, false);
    }
    let mut pool = online(&store, &[&from, &to]);
    lot_of(&store, "a1", &keys(&store, "a1", "INBOX"), &to.account(), "Work", false);
    let started = std::time::Instant::now();
    let done = drive(&mut pool, &store, &to, false);
    assert!(started.elapsed() < std::time::Duration::from_secs(60), "{:?}", started.elapsed());
    let there = subjects(&to.held(&store, "Work"));
    assert!(there.contains(&"one".to_string()), "{there:?}");
    assert_eq!((there.len(), there.len() + done.kept.len()), (done.filed, 3), "{done:?}");
    assert_eq!(from.held(&store, "INBOX").len(), done.kept.len(), "what stays is where it was");
    drop(pool);
    let _ = std::fs::remove_dir_all(store.root());
}

/// The target's server is never told who the user is on the source's.
#[test]
fn the_target_never_sees_the_sources_sign_in() {
    let store = store("transfer-sign-in");
    let (from, to) = (Peer::new(Kind::Imap, "a1"), Peer::new(Kind::Imap, "a2"));
    from.deliver(&store, "INBOX", &mail("one", "one"), false);
    let mut pool = crate::worker::Pool::new(store.clone(), Arc::new(crate::worker::MemoryCredentials::default()));
    pool.opts.prefetch = 0;
    let source = AccountConfig { username: "zq7source".into(), ..from.account() };
    store.save_accounts(&[source.clone(), to.account()]).unwrap();
    for account in [source, to.account()] {
        let id = account.id.clone();
        pool.submit(Job::Start { account, password: Some(Secret::from("pw")) });
        until(&pool, "online", |e| matches!(e, Event::Status { account, status: SyncStatus::Online { .. } } if *account == id));
    }
    lot_of(&store, "a1", &keys(&store, "a1", "INBOX"), &to.account(), "Work", false);
    assert_eq!(drive(&mut pool, &store, &to, false).filed, 1);
    let told = |p: &Peer| {
        let Server::Imap(st, _) = &p.server else { panic!("IMAP") };
        st.lock().unwrap().log.iter().any(|l| l.contains("zq7source"))
    };
    assert_eq!((told(&from), told(&to)), (true, false));
    drop(pool);
    let _ = std::fs::remove_dir_all(store.root());
}
