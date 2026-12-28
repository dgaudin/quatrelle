// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! The worker pool over the fake IMAP server: connections of its own, end to end over TCP, the
//! outgoing server's own password, mail kept whole; its settings and rules on ManageSieve, and
//! working offline, in the pieces under it.

use super::*;

mod offline;
#[cfg(target_os = "linux")]
mod secrets;
mod sieve;
mod subscriptions;

/// A full sync reads folders on connections of their own, the main one staying free: three
/// connections at once (the main one and two readers), and every folder read.
#[test]
fn folders_are_read_on_connections_of_their_own() {
    let st = State::new();
    {
        let mut s = st.lock().unwrap();
        for (name, subject) in [("Sent", "sent today"), ("Archive", "old"), ("Projects/Caf&AOk-", "plan")] {
            s.add(name, subject, &[]);
        }
        s.add("INBOX", "hello", &[]);
    }
    let (hold, holding) = crate::fake::Hold::on("SELECT \"Archive\"");
    st.lock().unwrap().hold_on = Some(hold);
    let imap_port = serve_tcp(&st);
    let store = store("parallel");
    let mut pool = crate::worker::Pool::new(store.clone(), std::sync::Arc::new(crate::worker::MemoryCredentials::default()));
    pool.opts.parallel = 2;
    let account = AccountConfig {
        id: "a1".into(),
        email: "me@studio.example".into(),
        username: "me@studio.example".into(),
        imap: ServerConfig { host: "127.0.0.1".into(), port: imap_port, security: Security::None },
        smtp: ServerConfig { host: "127.0.0.1".into(), port: 1, security: Security::None },
        ..Default::default()
    };
    pool.submit(Job::Start { account, password: Some(Secret::from("pw")) });
    // The readers open their own connections: the main one and two of them.
    two_readers_connect(&st, holding);
    until(&pool, "online", |e| matches!(e, Event::Status { status: SyncStatus::Online { .. }, .. }));
    for folder in ["INBOX", "Sent", "Archive", "Projects/Caf&AOk-"] {
        let f = store.load_folder("a1", folder).unwrap();
        assert_eq!(f.messages.len(), 1, "{folder} was read");
    }
    let _ = std::fs::remove_dir_all(store.root());
}

#[test]
fn worker_pool_end_to_end_over_tcp() {
    let st = State::new();
    {
        let mut s = st.lock().unwrap();
        s.add("INBOX", "hello", &[]);
        s.add("INBOX", "second", &["\\Seen"]);
    }
    let imap_port = serve_tcp(&st);
    let (smtp_port, smtp_log) = crate::smtp::tests::serve_once();
    let store = store("e2e");
    let mut pool = crate::worker::Pool::new(store.clone(), std::sync::Arc::new(crate::worker::MemoryCredentials::default()));
    let account = AccountConfig {
        id: "a1".into(),
        name: "Me".into(),
        email: "me@studio.example".into(),
        username: "me@studio.example".into(),
        imap: ServerConfig { host: "127.0.0.1".into(), port: imap_port, security: Security::None },
        smtp: ServerConfig { host: "127.0.0.1".into(), port: smtp_port, security: Security::None },
        ..Default::default()
    };

    // Wrong password first: the worker reports it and stops retrying.
    pool.submit(Job::Start { account: account.clone(), password: Some(Secret::from("nope")) });
    until(&pool, "password prompt", |e| matches!(e, Event::Status { status: SyncStatus::NeedsPassword { .. }, .. }));

    // Right password: folders, the Inbox, then online.
    pool.submit(Job::Start { account: account.clone(), password: Some(Secret::from("pw")) });
    let seen = until(&pool, "online", |e| matches!(e, Event::Status { status: SyncStatus::Online { .. }, .. }));
    assert!(seen.iter().any(|e| matches!(e, Event::Folders { folders, .. } if folders.len() == 4)));
    assert!(seen.iter().any(|e| matches!(e, Event::FolderChanged { folder, .. } | Event::FolderSynced { folder, .. } if folder == "INBOX")));
    let inbox = store.load_folder("a1", "INBOX").unwrap();
    assert_eq!(inbox.messages.len(), 2);

    // Open a message (already prefetched: answered from the cache).
    let key = MessageKey { account: "a1".into(), folder: "INBOX".into(), validity: 100, uid: 1 };
    pool.submit(Job::FetchBody { key: key.clone() });
    until(&pool, "body", |e| matches!(e, Event::Body { key: k, raw } if *k == key && raw.starts_with(b"From:")));

    // Mark read: cache at once, server right after.
    pool.submit(Job::Apply { account: "a1".into(), op: Op::SetFlag { keys: vec![key.clone()], flag: Flag::Seen, on: true, all: false } });
    until(&pool, "flag change", |e| matches!(e, Event::FolderChanged { .. } | Event::FolderSynced { .. }));
    assert!(store.load_folder("a1", "INBOX").unwrap().find(1).unwrap().flags.seen);
    let end = Instant::now() + Duration::from_secs(10);
    while !st.lock().unwrap().mailbox("INBOX").unwrap().msgs[0].flags.iter().any(|f| f == "\\Seen") {
        assert!(Instant::now() < end, "the server never got the flag");
        std::thread::sleep(Duration::from_millis(50));
    }

    // Send: SMTP submission, then a copy filed in Sent.
    let raw = b"From: me@studio.example\r\nTo: zoe@studio.example\r\nSubject: e2e\r\nMessage-ID: <e2e@x>\r\n\r\nhi\r\n".to_vec();
    pool.submit(Job::Send {
        options: Default::default(),
        account: "a1".into(),
        id: 7,
        raw,
        from: "me@studio.example".into(),
        recipients: vec!["zoe@studio.example".into()],
        sent_folder: Some("Sent".into()),
    });
    until(&pool, "sent", |e| matches!(e, Event::Sent { id: 7, .. }));
    until(&pool, "sent copy", |e| matches!(e, Event::FolderChanged { folder, .. } | Event::FolderSynced { folder, .. } if folder == "Sent"));
    assert_eq!(st.lock().unwrap().mailbox("Sent").unwrap().msgs.len(), 1);
    assert!(smtp_log.join().unwrap().contains("Subject: e2e"));
    assert_eq!(store.load_folder("a1", "Sent").unwrap().messages[0].subject, "e2e");

    pool.submit(Job::Remove { account: "a1".into() });
    let _ = std::fs::remove_dir_all(store.root());
}

/// Issue #3: an outgoing server whose user name and password aren't the incoming server's.
/// Without its password kept, sending says so (and nothing goes as the IMAP user); once kept,
/// SMTP signs in with its own user name and password while IMAP keeps its own.
#[test]
fn the_outgoing_server_signs_in_with_its_own_user_name_and_password() {
    let st = State::new();
    let imap_port = serve_tcp(&st);
    let (smtp_port, smtp_log) = crate::smtp::tests::serve_once();
    let store = store("smtp-own-sign-in");
    let mut pool = crate::worker::Pool::new(store.clone(), std::sync::Arc::new(crate::worker::MemoryCredentials::default()));
    let account = AccountConfig {
        id: "a1".into(),
        email: "me@studio.example".into(),
        username: "me@studio.example".into(),
        imap: ServerConfig { host: "127.0.0.1".into(), port: imap_port, security: Security::None },
        smtp: ServerConfig { host: "127.0.0.1".into(), port: smtp_port, security: Security::None },
        smtp_username: Some("relay-user".into()),
        ..Default::default()
    };
    pool.submit(Job::Start { account: account.clone(), password: Some(Secret::from("pw")) });
    until(&pool, "online", |e| matches!(e, Event::Status { status: SyncStatus::Online { .. }, .. }));
    let send = |id: u64| Job::Send {
        options: Default::default(),
        account: "a1".into(),
        id,
        raw: b"From: me@studio.example\r\nTo: zoe@studio.example\r\nSubject: relay\r\n\r\nhi\r\n".to_vec(),
        from: "me@studio.example".into(),
        recipients: vec!["zoe@studio.example".into()],
        sent_folder: None,
    };
    pool.submit(send(1));
    until(&pool, "no password", |e| match e {
        Event::SendFailed { id: 1, error, .. } | Event::Queued { id: 1, error, .. } => error.contains("outgoing server's password"),
        _ => false,
    });
    pool.submit(Job::SmtpPassword { account: account.clone(), password: Secret::from("smtp-secret") });
    pool.submit(send(2));
    until(&pool, "sent", |e| matches!(e, Event::Sent { id: 2, .. }));
    let log = smtp_log.join().unwrap();
    let own = crate::imap::base64(b"\0relay-user\0smtp-secret");
    assert!(log.contains(&own), "SMTP signed in as relay-user: {log}");
    assert!(!log.contains(&crate::imap::base64(b"\0me@studio.example\0pw")), "not as the IMAP user");
    pool.submit(Job::Remove { account: "a1".into() });
    let _ = std::fs::remove_dir_all(store.root());
}

/// An IMAP account keeps its mail whole, as Outlook's Cached Exchange Mode keeps it offline:
/// the newest few with the folder's list, the rest downloaded ahead through the worker while
/// nothing else is asked; and new mail still comes in meanwhile: the Inbox is looked at between
/// downloads (IDLE and polls waited until they were done).
#[test]
fn imap_mail_kept_is_downloaded_whole_through_the_worker() {
    let st = State::new();
    {
        let mut s = st.lock().unwrap();
        for n in 1..=1000 {
            s.add_raw("INBOX", format!("Subject: Message {n}\r\nMessage-ID: <w{n}@x>\r\n\r\nbody {n}\r\n").into_bytes());
        }
    }
    let port = serve_tcp(&st);
    let store = store("worker-ahead-imap");
    let mut pool = crate::worker::Pool::new(store.clone(), std::sync::Arc::new(crate::worker::MemoryCredentials::default()));
    pool.submit(Job::SetSync { days: 0, messages: 0, full: true });
    let account = AccountConfig {
        id: "a1".into(),
        email: "me@studio.example".into(),
        username: "me@studio.example".into(),
        imap: ServerConfig { host: "127.0.0.1".into(), port, security: Security::None },
        smtp: ServerConfig { host: "127.0.0.1".into(), port: 1, security: Security::None },
        ..Default::default()
    };
    pool.submit(Job::Start { account, password: Some(Secret::from("pw")) });
    until(&pool, "online", |e| matches!(e, Event::Status { status: SyncStatus::Online { .. }, .. }));
    // New mail while the rest downloads: it comes before they're all in (a look at the Inbox
    // between downloads, not the next poll two minutes on).
    st.lock().unwrap().add_raw("INBOX", b"Subject: Just now\r\nMessage-ID: <now@x>\r\n\r\nhi\r\n".to_vec());
    let missing =
        |store: &Store| store.load_folder("a1", "INBOX").map(|f| f.messages.iter().filter(|m| !store.has_body(&m.key)).count()).unwrap_or(0);
    let end = Instant::now() + Duration::from_secs(20);
    while !store.load_folder("a1", "INBOX").unwrap().messages.iter().any(|m| m.subject == "Just now") {
        assert!(Instant::now() < end, "new mail never came while downloading");
        let _ = pool.wait(Duration::from_millis(20));
    }
    // 35 s alone on Windows, past 60 s with the whole suite running beside it.
    let end = Instant::now() + Duration::from_secs(400);
    while missing(&store) > 0 {
        assert!(Instant::now() < end, "never downloaded whole: {} missing", missing(&store));
        let _ = pool.wait(Duration::from_millis(50));
    }
}
