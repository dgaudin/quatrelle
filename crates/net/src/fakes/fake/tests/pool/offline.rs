// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! The worker pool over the fake IMAP server, away from it: working offline, an account kept
//! online only, the Outbox while SMTP is down.

use super::*;

/// Send / Receive › Work Offline: connections close; changes, sent mail and drafts wait on
/// this computer; turned off, the account connects and the draft reaches the server.
#[test]
fn working_offline_keeps_drafts_and_mail_until_back() {
    let st = State::new();
    let imap_port = serve_tcp(&st);
    let store = store("offline");
    let mut pool = crate::worker::Pool::new(store.clone(), std::sync::Arc::new(crate::worker::MemoryCredentials::default()));
    let account = AccountConfig {
        id: "a1".into(),
        email: "me@studio.example".into(),
        username: "me@studio.example".into(),
        imap: ServerConfig { host: "127.0.0.1".into(), port: imap_port, security: Security::None },
        smtp: ServerConfig { host: "127.0.0.1".into(), port: 1, security: Security::None },
        ..Default::default()
    };
    // Working offline before it starts: it never connects.
    pool.submit(Job::WorkOffline { on: true });
    pool.submit(Job::Start { account, password: Some(Secret::from("pw")) });
    until(&pool, "offline", |e| matches!(e, Event::Status { status: SyncStatus::Offline, .. }));
    let draft = b"From: me@studio.example
Subject: Kept

written offline
"
    .to_vec();
    pool.submit(Job::SaveDraft { account: "a1".into(), raw: draft, folder: "INBOX".into(), replaces: None });
    until(&pool, "draft kept", |e| matches!(e, Event::DraftNotice { message, .. } if message.contains("kept on this computer")));
    pool.submit(Job::Send {
        options: Default::default(),
        account: "a1".into(),
        id: 7,
        raw: b"Subject: x

y"
        .to_vec(),
        from: "me@studio.example".into(),
        recipients: vec!["a@b.example".into()],
        sent_folder: None,
    });
    until(&pool, "queued", |e| matches!(e, Event::Queued { id: 7, .. }));
    pool.submit(Job::SyncAll { account: "a1".into() });
    assert!(st.lock().unwrap().mailbox("INBOX").unwrap().msgs.is_empty(), "nothing reached the server");
    // Back online: the kept draft goes up first.
    pool.submit(Job::WorkOffline { on: false });
    let end = Instant::now() + Duration::from_secs(20);
    while st.lock().unwrap().mailbox("INBOX").unwrap().msgs.is_empty() {
        assert!(Instant::now() < end, "the draft never reached the server");
        std::thread::sleep(Duration::from_millis(50));
    }
    let saved = st.lock().unwrap().mailbox("INBOX").unwrap().msgs[0].raw.clone();
    assert!(String::from_utf8_lossy(&saved).contains("written offline"));
    assert!(store.outbox("a1").iter().any(|i| i.id == 7), "sent mail waits in the Outbox");
    pool.submit(Job::Remove { account: "a1".into() });
    let _ = std::fs::remove_dir_all(store.root());
}

/// Issue #4: an account kept online only syncs its folders and opens its mail as any other,
/// but none of it reaches the disk: no data file, nothing downloaded ahead of reading, and
/// once Quatrelle closes, nothing of its mail is anywhere under the data folders. The other
/// account beside it keeps its mail as before (and shows the search finds what's kept).
#[test]
fn an_online_only_account_syncs_and_reads_with_nothing_on_disk() {
    fn on_disk(dir: &std::path::Path, needle: &[u8]) -> bool {
        // As it is, or as the store keeps a small file (fixed deflate codes, at any bit).
        let bits = |bytes: &[u8]| bytes.iter().flat_map(|b| (0..8).map(move |i| b >> i & 1 == 1)).collect::<Vec<_>>();
        let coded: Vec<bool> = needle
            .iter()
            .flat_map(|&b| {
                let (code, len) = if b < 144 { (0x30 + u32::from(b), 8) } else { (0x190 + u32::from(b) - 144, 9) };
                (0..len).rev().map(move |i| code >> i & 1 == 1)
            })
            .collect();
        let Ok(rd) = std::fs::read_dir(dir) else { return false };
        rd.flatten().any(|e| {
            let p = e.path();
            if p.is_dir() {
                return on_disk(&p, needle);
            }
            std::fs::read(&p).is_ok_and(|b| b.windows(needle.len()).any(|w| w == needle) || bits(&b).windows(coded.len()).any(|w| w == coded))
        })
    }
    let mail = |subject: &str, body: &str| {
        format!("From: Ana <ana@studio.example>\r\nTo: me@studio.example\r\nSubject: {subject}\r\nMessage-ID: <{subject}@studio.example>\r\n\r\n{body}\r\n").into_bytes()
    };
    let (online, kept) = (State::new(), State::new());
    for i in 1..=3 {
        online.lock().unwrap().add_raw("INBOX", mail(&format!("ONLINE-SUBJECT-{i}"), &format!("ONLINE-BODY-{i}")));
        kept.lock().unwrap().add_raw("INBOX", mail(&format!("KEPT-SUBJECT-{i}"), &format!("KEPT-BODY-{i}")));
    }
    let t = std::env::temp_dir().join(format!("quatrelle-fake-online-only-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&t);
    let store = Store::open_packed(t.join("app"), t.join("Quatrelle Files")).unwrap();
    let account = |id: &str, port: u16, online_only: bool| AccountConfig {
        id: id.into(),
        email: format!("{id}@studio.example"),
        username: "me@studio.example".into(),
        imap: ServerConfig { host: "127.0.0.1".into(), port, security: Security::None },
        smtp: ServerConfig { host: "127.0.0.1".into(), port: 1, security: Security::None },
        online_only,
        ..Default::default()
    };
    let (a1, a2) = (account("a1", serve_tcp(&online), true), account("a2", serve_tcp(&kept), false));
    store.save_accounts(&[a1.clone(), a2.clone()]).unwrap();
    // As the engine does when it opens.
    store.set_online_only("a1", true).unwrap();
    let mut pool = crate::worker::Pool::new(store.clone(), std::sync::Arc::new(crate::worker::MemoryCredentials::default()));
    pool.submit(Job::Start { account: a1, password: Some(Secret::from("pw")) });
    pool.submit(Job::Start { account: a2, password: Some(Secret::from("pw")) });
    let end = Instant::now() + Duration::from_secs(60);
    let synced = |a: &str| store.load_folder(a, "INBOX").is_ok_and(|f| f.messages.len() == 3);
    while !(synced("a1") && synced("a2") && store.load_folder("a2", "INBOX").unwrap().messages.iter().all(|m| store.has_body(&m.key))) {
        assert!(Instant::now() < end, "never synced");
        let _ = pool.wait(Duration::from_millis(100));
    }
    let inbox = store.load_folder("a1", "INBOX").unwrap();
    assert!(inbox.messages.iter().any(|m| m.subject == "ONLINE-SUBJECT-2"));
    assert!(inbox.messages.iter().all(|m| !store.has_body(&m.key)), "nothing downloaded ahead of reading");
    // Opening one downloads it, into memory.
    let key = inbox.messages[0].key.clone();
    pool.submit(Job::FetchBody { key: key.clone() });
    let seen = until(&pool, "the opened message", |e| matches!(e, Event::Body { key: k, .. } if *k == key));
    assert!(seen.iter().any(|e| matches!(e, Event::Body { raw, .. } if String::from_utf8_lossy(raw).contains("ONLINE-BODY"))));
    // Its summary filled from it is said as it is, not the folder as changed (read again whole).
    let seen = until(&pool, "its summary filled", |e| matches!(e, Event::Filled { summary } if summary.key == key));
    assert!(!seen.iter().any(|e| matches!(e, Event::FolderChanged { account, .. } if account == "a1")), "{seen:?}");
    assert!(store.has_body(&key));
    assert_eq!(store.data_file("a1"), None, "no data file");

    // Quatrelle closes (its threads let the data files go).
    let kept_file = store.data_file("a2").unwrap();
    drop(pool);
    drop(store);
    let end = Instant::now() + Duration::from_secs(20);
    while std::fs::read(&kept_file).is_err() {
        assert!(Instant::now() < end, "the data file stayed open");
        std::thread::sleep(Duration::from_millis(50));
    }
    for i in 1..=3 {
        assert!(!on_disk(&t, format!("ONLINE-SUBJECT-{i}").as_bytes()) && !on_disk(&t, format!("ONLINE-BODY-{i}").as_bytes()), "{i}");
        assert!(on_disk(&t, format!("KEPT-SUBJECT-{i}").as_bytes()) && on_disk(&t, format!("KEPT-BODY-{i}").as_bytes()), "{i}");
    }
    let files: Vec<String> =
        std::fs::read_dir(t.join("Quatrelle Files")).unwrap().flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect();
    assert_eq!(files, ["a2@studio.example.quatrelle"], "only the other account has a data file");
    let _ = std::fs::remove_dir_all(&t);
}

#[test]
fn outbox_holds_mail_until_smtp_is_back() {
    let st = State::new();
    let imap_port = serve_tcp(&st);
    // An SMTP port with nothing listening yet: sending fails at once (connection refused).
    let smtp_port = {
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        l.local_addr().unwrap().port()
    };
    let store = store("outbox");
    let mut pool = crate::worker::Pool::new(store.clone(), std::sync::Arc::new(crate::worker::MemoryCredentials::default()));
    let account = AccountConfig {
        id: "a1".into(),
        email: "me@studio.example".into(),
        username: "me@studio.example".into(),
        imap: ServerConfig { host: "127.0.0.1".into(), port: imap_port, security: Security::None },
        smtp: ServerConfig { host: "127.0.0.1".into(), port: smtp_port, security: Security::None },
        ..Default::default()
    };
    // Not started yet: a send goes straight to the Outbox.
    let raw = b"From: me@studio.example\r\nTo: zoe@studio.example\r\nSubject: queued\r\nMessage-ID: <q@x>\r\n\r\nhi\r\n".to_vec();
    let send = |id: u64| Job::Send {
        options: Default::default(),
        account: "a1".into(),
        id,
        raw: raw.clone(),
        from: "me@studio.example".into(),
        recipients: vec!["zoe@studio.example".into()],
        sent_folder: Some("Sent".into()),
    };
    pool.submit(send(1));
    until(&pool, "queued offline", |e| matches!(e, Event::Queued { id: 1, .. }));
    assert_eq!(store.outbox("a1").len(), 1);

    // Online, but the SMTP server is down: the next message joins the queue.
    pool.submit(Job::Start { account, password: Some(Secret::from("pw")) });
    until(&pool, "online", |e| matches!(e, Event::Status { status: SyncStatus::Online { .. }, .. }));
    pool.submit(send(2));
    until(&pool, "queued on failure", |e| matches!(e, Event::Queued { id: 2, .. }));
    assert_eq!(store.outbox("a1").len(), 2);
    assert!(store.outbox("a1")[1].error.as_deref().is_some_and(|e| e.contains("network")), "{:?}", store.outbox("a1"));

    // A message held back for tomorrow (Delay Delivery) isn't sent with them.
    let later = quatrelle_store::OutboxItem {
        id: 3,
        from: "me@studio.example".into(),
        recipients: vec!["zoe@studio.example".into()],
        not_before: crate::worker::now() + 86_400,
        ..Default::default()
    };
    store.outbox_add("a1", &later, &raw).unwrap();

    // The server comes back: Send now delivers both, oldest first, and files copies.
    let (_, log1) = crate::smtp::tests::serve_once_on(std::net::TcpListener::bind(("127.0.0.1", smtp_port)).unwrap());
    pool.submit(Job::FlushOutbox { account: "a1".into() });
    until(&pool, "first sent", |e| matches!(e, Event::Sent { id: 1, .. }));
    assert!(log1.join().unwrap().contains("Subject: queued"));
    // serve_once takes one message; the second waits for the next server.
    let (_, log2) = crate::smtp::tests::serve_once_on(std::net::TcpListener::bind(("127.0.0.1", smtp_port)).unwrap());
    pool.submit(Job::FlushOutbox { account: "a1".into() });
    until(&pool, "second sent", |e| matches!(e, Event::Sent { id: 2, .. }));
    assert!(log2.join().unwrap().contains("RCPT TO:<zoe@studio.example>"));
    assert_eq!(store.outbox("a1").iter().map(|i| i.id).collect::<Vec<_>>(), vec![3], "the held-back one waits");
    let end = Instant::now() + Duration::from_secs(10);
    while st.lock().unwrap().mailbox("Sent").unwrap().msgs.len() < 2 {
        assert!(Instant::now() < end, "copies never reached Sent");
        std::thread::sleep(Duration::from_millis(50));
    }
    pool.submit(Job::Remove { account: "a1".into() });
    let _ = std::fs::remove_dir_all(store.root());
}
