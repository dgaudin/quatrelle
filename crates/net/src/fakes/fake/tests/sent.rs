// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! Issue #19: sent mail gets its copy on the server, wherever that server keeps Sent Items, and
//! one is made where it has none; a draft gets Drafts made the same way.

use super::*;

/// An account on `st`, started and online, with an SMTP server that takes one message.
fn online(st: &Arc<Mutex<State>>, name: &str) -> (crate::worker::Pool, Store, std::thread::JoinHandle<String>) {
    let imap_port = serve_tcp(st);
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let smtp_port = listener.local_addr().unwrap().port();
    let (_, log) = crate::smtp::tests::serve_once_on(listener);
    let store = store(name);
    let mut pool = crate::worker::Pool::new(store.clone(), std::sync::Arc::new(crate::worker::MemoryCredentials::default()));
    let account = AccountConfig {
        id: "a1".into(),
        email: "me@studio.example".into(),
        username: "me@studio.example".into(),
        imap: ServerConfig { host: "127.0.0.1".into(), port: imap_port, security: Security::None },
        smtp: ServerConfig { host: "127.0.0.1".into(), port: smtp_port, security: Security::None },
        ..Default::default()
    };
    pool.submit(Job::Start { account, password: Some(Secret("pw".into())) });
    until(&pool, "online", |e| matches!(e, Event::Status { status: SyncStatus::Online { .. }, .. }));
    (pool, store, log)
}

/// Send one message, as the engine does when the account knows no Sent folder.
fn send(pool: &mut crate::worker::Pool) {
    pool.submit(Job::Send {
        account: "a1".into(),
        id: 1,
        raw: b"From: me@studio.example\r\nTo: zoe@studio.example\r\nSubject: Copy please\r\nMessage-ID: <c@x>\r\n\r\nhi\r\n".to_vec(),
        from: "me@studio.example".into(),
        recipients: vec!["zoe@studio.example".into()],
        sent_folder: None,
    });
    until(pool, "sent", |e| matches!(e, Event::Sent { id: 1, .. }));
}

/// The copy in `folder` on the server, marked read, waited for.
fn copy_in(st: &Arc<Mutex<State>>, folder: &str) {
    let end = Instant::now() + Duration::from_secs(10);
    loop {
        if let Some(m) = st.lock().unwrap().mailbox(folder).and_then(|b| b.msgs.first()) {
            assert!(String::from_utf8_lossy(&m.raw).contains("Subject: Copy please"));
            assert!(m.flags.iter().any(|f| f == "\\Seen"), "{:?}", m.flags);
            return;
        }
        assert!(Instant::now() < end, "no copy in {folder}: {:?}", st.lock().unwrap().boxes.iter().map(|b| b.name.clone()).collect::<Vec<_>>());
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// A server with no Sent folder (GreenMail, a new account on many hosts): one is made, the copy
/// goes in it, and the account knows it as Sent Items. It was kept nowhere, and nothing said so.
#[test]
fn a_sent_folder_is_made_where_there_is_none() {
    let st = State::new();
    st.lock().unwrap().boxes.retain(|b| b.name != "Sent");
    let (mut pool, store, log) = online(&st, "sent-made");
    send(&mut pool);
    assert!(log.join().unwrap().contains("Subject: Copy please"));
    copy_in(&st, "Sent");
    let end = Instant::now() + Duration::from_secs(10);
    while !store.load_folders("a1").unwrap_or_default().iter().any(|f| f.path == "Sent" && f.role == FolderRole::Sent) {
        assert!(Instant::now() < end, "the account never knew it as Sent Items");
        std::thread::sleep(Duration::from_millis(50));
    }
    pool.submit(Job::Remove { account: "a1".into() });
    let _ = std::fs::remove_dir_all(store.root());
}

/// A server that keeps every folder in the Inbox (cPanel, Courier) refuses `Sent`: `INBOX/Sent`
/// is made instead.
#[test]
fn a_sent_folder_is_made_in_the_inbox_where_folders_must_be() {
    let st = State::new();
    {
        let mut s = st.lock().unwrap();
        s.boxes.retain(|b| b.name == "INBOX");
        s.create_under = Some("INBOX/".into());
    }
    let (mut pool, store, _log) = online(&st, "sent-in-inbox");
    send(&mut pool);
    copy_in(&st, "INBOX/Sent");
    assert!(st.lock().unwrap().mailbox("Sent").is_none());
    pool.submit(Job::Remove { account: "a1".into() });
    let _ = std::fs::remove_dir_all(store.root());
}

/// Sent Items by another language's name, without the server saying so (`Gesendet`): that one
/// takes the copy, and no folder is made.
#[test]
fn a_sent_folder_in_another_language_takes_the_copy() {
    let st = State::new();
    {
        let mut s = st.lock().unwrap();
        if let Some(b) = s.mailbox("Sent") {
            b.name = "Gesendet".into();
            b.attr = "";
        }
    }
    let (mut pool, store, _log) = online(&st, "sent-gesendet");
    send(&mut pool);
    copy_in(&st, "Gesendet");
    assert!(st.lock().unwrap().mailbox("Sent").is_none(), "nothing made");
    assert!(!st.lock().unwrap().log.iter().any(|c| c.starts_with("CREATE")));
    pool.submit(Job::Remove { account: "a1".into() });
    let _ = std::fs::remove_dir_all(store.root());
}

/// Listed ahead of the server's flagged Sent (Dovecot lists cPanel's `INBOX.Sent` last): another
/// program's `Sent Items`, and a `Sent` of the user's own further down. The flagged one takes the
/// copy; the copies went in the first of those, where nobody looks.
#[test]
fn the_flagged_sent_folder_takes_the_copy_wherever_it_is_listed() {
    let st = State::new();
    {
        let mut s = st.lock().unwrap();
        for (at, name) in (1..).zip(["Clients", "Clients/Sent", "Sent Items"]) {
            let b = Mailbox { name: name.into(), attr: "", validity: 500 + at, uid_next: 1, msgs: Vec::new(), expunged: Vec::new() };
            s.boxes.insert(at as usize, b);
        }
    }
    let (mut pool, store, _log) = online(&st, "sent-flagged");
    let roles = store.load_folders("a1").unwrap_or_default();
    let sent: Vec<&str> = roles.iter().filter(|f| f.role == FolderRole::Sent).map(|f| f.path.as_str()).collect();
    assert_eq!(sent, ["Sent"]);
    send(&mut pool);
    copy_in(&st, "Sent");
    for other in ["Clients/Sent", "Sent Items"] {
        assert!(st.lock().unwrap().mailbox(other).is_some_and(|b| b.msgs.is_empty()), "{other} got it");
    }
    pool.submit(Job::Remove { account: "a1".into() });
    let _ = std::fs::remove_dir_all(store.root());
}

/// A server with neither Sent nor Drafts (Dovecot's new user): a message sent makes Sent on
/// the account's second connection, and a draft saved after makes Drafts on the main one.
/// That one's folders, as it listed them before Sent was made, were said with Drafts put in:
/// the account had no Sent folder until they were listed again.
#[test]
fn drafts_made_after_sent_keeps_sent() {
    let st = State::new();
    st.lock().unwrap().boxes.retain(|b| b.name != "Sent" && b.name != "Drafts");
    let (mut pool, store, _log) = online(&st, "sent-kept");
    send(&mut pool);
    copy_in(&st, "Sent");
    let has = |folders: &[quatrelle_model::Folder], path: &str, role| folders.iter().any(|f| f.path == path && f.role == role);
    eventually("the account to know Sent", || has(&store.load_folders("a1").unwrap_or_default(), "Sent", FolderRole::Sent));
    let draft = b"From: me@studio.example\r\nSubject: Plans\r\nMessage-ID: <both@studio.example>\r\n\r\nto finish\r\n".to_vec();
    pool.submit(Job::SaveDraft { account: "a1".into(), raw: draft, folder: "Drafts".into(), replaces: None });
    // The draft on the server and the account knowing Drafts, then the folder lists said since,
    // gathered through a quiet moment.
    let mut lists: Vec<Vec<quatrelle_model::Folder>> = Vec::new();
    let mut quiet_since = Instant::now();
    let end = Instant::now() + Duration::from_secs(20);
    loop {
        if let Some(e) = pool.wait(Duration::from_millis(100)) {
            quiet_since = Instant::now();
            if let Event::Folders { folders, .. } = e {
                lists.push(folders);
            }
        }
        let done = st.lock().unwrap().mailbox("Drafts").is_some_and(|m| !m.msgs.is_empty())
            && store.load_folders("a1").is_ok_and(|f| has(&f, "Drafts", FolderRole::Drafts));
        if Instant::now() >= end {
            assert!(done, "the draft never reached the server and the account never knew Drafts");
            break;
        }
        if done && quiet_since.elapsed() >= Duration::from_secs(1) {
            break;
        }
    }
    assert!(lists.iter().any(|l| has(l, "Drafts", FolderRole::Drafts)), "Drafts never said: {lists:?}");
    for l in &lists {
        assert!(has(l, "Sent", FolderRole::Sent), "a list said without Sent: {:?}", l.iter().map(|f| (&f.path, f.role)).collect::<Vec<_>>());
    }
    let kept = store.load_folders("a1").unwrap_or_default();
    assert!(has(&kept, "Sent", FolderRole::Sent) && has(&kept, "Drafts", FolderRole::Drafts), "written: {kept:?}");
    pool.submit(Job::Remove { account: "a1".into() });
}

/// A server with no Drafts folder (GreenMail) refused every draft ("this account has no Drafts
/// folder"): a message being written was lost, even as Quatrelle closed. It gets one made, as it
/// gets Sent Items, the draft goes in it, and the account knows it as Drafts.
#[test]
fn a_draft_on_a_server_without_drafts_makes_the_folder() {
    let st = State::new();
    st.lock().unwrap().boxes.retain(|b| b.name != "Drafts");
    let (mut pool, store, _log) = online(&st, "drafts-made");
    let end = Instant::now() + Duration::from_secs(20);
    while store.load_folders("a1").map_or(true, |f| f.is_empty()) {
        assert!(Instant::now() < end, "never listed its folders");
        std::thread::sleep(Duration::from_millis(50));
    }
    assert!(st.lock().unwrap().mailbox("Drafts").is_none());
    let draft = b"From: me@studio.example\r\nSubject: Plans\r\n\r\nto finish\r\n".to_vec();
    pool.submit(Job::SaveDraft { account: "a1".into(), raw: draft, folder: "Drafts".into(), replaces: None });
    let end = Instant::now() + Duration::from_secs(20);
    while st.lock().unwrap().mailbox("Drafts").is_none_or(|m| m.msgs.is_empty()) {
        assert!(Instant::now() < end, "the draft never reached the server");
        std::thread::sleep(Duration::from_millis(50));
    }
    let end = Instant::now() + Duration::from_secs(20);
    while !store.load_folders("a1").is_ok_and(|f| f.iter().any(|f| f.path == "Drafts" && f.role == FolderRole::Drafts)) {
        assert!(Instant::now() < end, "Drafts never listed as Drafts");
        std::thread::sleep(Duration::from_millis(50));
    }
    pool.submit(Job::Remove { account: "a1".into() });
    let _ = std::fs::remove_dir_all(store.root());
}

/// Without UIDPLUS, a plain `EXPUNGE` removes whatever is marked `\Deleted` in the folder — another
/// program's mail too. A save that replaces its copy only marks it, and it's expunged when what is
/// left marked there is only Quatrelle's own copies.
fn drafts_server_without_uidplus(name: &str) -> (Arc<Mutex<State>>, crate::worker::Pool, Store) {
    let st = State::new();
    {
        let mut s = st.lock().unwrap();
        s.caps = "IMAP4rev1 MOVE CONDSTORE ENABLE QUOTA";
        s.boxes.push(Mailbox { name: "Drafts".into(), attr: "\\Drafts", validity: 500, uid_next: 1, msgs: Vec::new(), expunged: Vec::new() });
        s.boxes.push(Mailbox { name: "Trash".into(), attr: "\\Trash", validity: 600, uid_next: 1, msgs: Vec::new(), expunged: Vec::new() });
    }
    let (mut pool, store, _log) = online(&st, name);
    let _ = &mut pool;
    (st, pool, store)
}

/// The drafts in `st`'s Drafts, with their flags.
fn drafts_in(st: &Arc<Mutex<State>>) -> Vec<(u32, Vec<String>, Vec<u8>)> {
    st.lock().unwrap().mailbox("Drafts").map(|b| b.msgs.iter().map(|m| (m.uid, m.flags.clone(), m.raw.clone())).collect()).unwrap_or_default()
}

/// Waits until Drafts holds `n` messages.
fn until_drafts(st: &Arc<Mutex<State>>, n: usize) {
    let end = Instant::now() + Duration::from_secs(20);
    while drafts_in(st).len() != n {
        assert!(Instant::now() < end, "Drafts never held {n}: {:?}", drafts_in(st).iter().map(|m| m.2.clone()).collect::<Vec<_>>());
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// The draft's raw, version `text`, one Message-ID throughout.
fn draft_raw(text: &str) -> Vec<u8> {
    format!("From: me@studio.example\r\nTo: zoe@studio.example\r\nSubject: Plans\r\nMessage-ID: <plans@studio.example>\r\n\r\n{text}\r\n")
        .into_bytes()
}

#[test]
fn without_uidplus_another_programs_marked_mail_is_not_expunged() {
    let (st, mut pool, _store) = drafts_server_without_uidplus("draft-no-uidplus-other");
    // Another program's message in Drafts, marked deleted, not expunged yet.
    st.lock().unwrap().add("Drafts", "old", &[r"\Deleted"]);
    pool.submit(Job::SaveDraft { account: "a1".into(), raw: draft_raw("one"), folder: "Drafts".into(), replaces: None });
    until_drafts(&st, 2);
    let uid = drafts_in(&st).iter().find(|m| String::from_utf8_lossy(&m.2).contains("plans@studio.example")).map(|m| m.0).unwrap();
    let replaces = Some(MessageKey { account: "a1".into(), folder: "Drafts".into(), validity: 500, uid });
    pool.submit(Job::SaveDraft { account: "a1".into(), raw: draft_raw("two"), folder: "Drafts".into(), replaces });
    until_drafts(&st, 3);
    // Wait for the replace to have been made (the copy marked), then look.
    eventually("the replaced copy marked", || drafts_in(&st).iter().any(|m| m.0 == uid && m.1.iter().any(|f| f == r"\Deleted")));
    std::thread::sleep(Duration::from_millis(200));
    // The replaced copy is only marked deleted; the other program's message is untouched; nothing
    // was expunged.
    let msgs = drafts_in(&st);
    let replaced = msgs.iter().find(|m| m.0 == uid).unwrap();
    assert!(replaced.1.iter().any(|f| f == r"\Deleted"), "marked: {:?}", replaced.1);
    assert!(msgs.iter().any(|m| String::from_utf8_lossy(&m.2).contains("old-")), "the other's message is still there");
    let log = st.lock().unwrap().log.clone();
    assert!(!log.iter().any(|l| l.eq_ignore_ascii_case("EXPUNGE") || l.starts_with("UID EXPUNGE")), "no expunge: {log:?}");
    // The draft deleted for good: still no plain EXPUNGE while the other's mail is marked there.
    let newest = msgs.iter().max_by_key(|m| m.0).unwrap().0;
    pool.submit(Job::Apply {
        account: "a1".into(),
        op: Op::Expunge { keys: vec![MessageKey { account: "a1".into(), folder: "Drafts".into(), validity: 500, uid: newest }], tidy: true },
    });
    // Wait until the op was applied (the newest copy marked deleted), then look at the log.
    let end = Instant::now() + Duration::from_secs(20);
    while !drafts_in(&st).iter().any(|m| m.0 == newest && m.1.iter().any(|f| f == r"\Deleted")) {
        assert!(Instant::now() < end, "the delete never reached the server: {:?}", drafts_in(&st));
        std::thread::sleep(Duration::from_millis(50));
    }
    std::thread::sleep(Duration::from_millis(200));
    let log = st.lock().unwrap().log.clone();
    assert!(!log.iter().any(|l| l.eq_ignore_ascii_case("EXPUNGE") || l.starts_with("UID EXPUNGE")), "still no expunge: {log:?}");
    assert!(drafts_in(&st).iter().any(|m| String::from_utf8_lossy(&m.2).contains("old-")), "the other's message stays");
    pool.submit(Job::Remove { account: "a1".into() });
}

#[test]
fn without_uidplus_own_copies_go_when_nothing_else_is_marked() {
    let (st, mut pool, _store) = drafts_server_without_uidplus("draft-no-uidplus-own");
    pool.submit(Job::SaveDraft { account: "a1".into(), raw: draft_raw("one"), folder: "Drafts".into(), replaces: None });
    until_drafts(&st, 1);
    let uid = drafts_in(&st)[0].0;
    let replaces = Some(MessageKey { account: "a1".into(), folder: "Drafts".into(), validity: 500, uid });
    pool.submit(Job::SaveDraft { account: "a1".into(), raw: draft_raw("two"), folder: "Drafts".into(), replaces });
    // Nothing else marked deleted: the replaced copy went at once, with a plain EXPUNGE. Wait for
    // the second save to have been processed (two APPENDs) and the copy to be gone.
    eventually("the second save and its expunge", || {
        let log = st.lock().unwrap().log.clone();
        log.iter().filter(|l| l.starts_with("APPEND")).count() >= 2
            && log.iter().any(|l| l.eq_ignore_ascii_case("EXPUNGE"))
            && drafts_in(&st).len() == 1
    });
    let log = st.lock().unwrap().log.clone();
    assert!(log.iter().any(|l| l.eq_ignore_ascii_case("EXPUNGE")), "expunged: {log:?}");
    assert!(String::from_utf8_lossy(&drafts_in(&st)[0].2).contains("two"), "the newest alone: {:?}", drafts_in(&st));
    pool.submit(Job::Remove { account: "a1".into() });
}
