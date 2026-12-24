// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! The edit writer's thread (`pool::edit_writer`): a change to mail made in the cache whatever
//! holds it up a while.

use super::*;

/// A mark made while `hold` keeps its folder's list open for two seconds: once the pool is
/// closed (closing waits for every change handed over), the mark is in the cache and no failure
/// was said.
fn a_mark_made_while_its_list_is_held(name: &str, hold: impl FnOnce(&std::path::Path) -> std::fs::File) {
    let store = crate::fake::store(name);
    let account = name;
    let key = |uid| MessageKey { account: account.into(), folder: "INBOX".into(), validity: 3, uid };
    let messages = (1..=3).map(|uid| quatrelle_model::Summary { key: key(uid), subject: format!("m{uid}"), ..Default::default() }).collect();
    store.save_folder(account, "INBOX", &quatrelle_store::FolderState { validity: 3, uid_next: 4, messages, ..Default::default() }).unwrap();
    // The folder's list: a small one is in its head alone, written again with each mark.
    let list = store.body_path(&key(2)).parent().and_then(|p| p.parent()).unwrap().join("state.json");
    assert!(list.exists(), "{}", list.display());
    let held = hold(&list);
    let letting_go = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_secs(2));
        drop(held);
    });
    let mut pool = Pool::new(store.clone(), Arc::new(MemoryCredentials::default()));
    pool.submit(Job::Apply { account: account.into(), op: Op::SetFlag { keys: vec![key(2)], flag: Flag::Seen, on: true, all: false } });
    pool.shutdown();
    letting_go.join().unwrap();
    let failed: Vec<Event> = pool.poll().into_iter().filter(|e| matches!(e, Event::Notice { .. })).collect();
    assert!(failed.is_empty(), "the mark failed: {failed:?}");
    let marked = store.load_folder(account, "INBOX").unwrap().find(2).is_some_and(|m| m.flags.seen);
    let _ = std::fs::remove_dir_all(store.root());
    assert!(marked, "the mark is in the cache");
}

/// On Windows: another program holds the folder's list for longer than a rename's own retries
/// (an antivirus scanning the list just written, on a busy computer; no delete sharing, as it
/// holds one) while a message is marked read. The edit writer's thread waits it out and the
/// mark is in the cache (the origin's e6329421: it wasn't, and the message showed unread again).
#[cfg(windows)]
#[test]
fn a_mark_outlasts_a_list_held_for_seconds() {
    use std::os::windows::fs::OpenOptionsExt;
    const SHARE_READ: u32 = 1;
    a_mark_made_while_its_list_is_held("held-marks", |list| std::fs::OpenOptions::new().read(true).share_mode(SHARE_READ).open(list).unwrap());
}

/// Elsewhere a file open in another program never holds up a rename: the same mark, its list
/// open meanwhile, is made at once (and the Windows test's steps are built and run here).
#[cfg(not(windows))]
#[test]
fn a_mark_made_while_its_list_is_open_elsewhere_is_kept() {
    a_mark_made_while_its_list_is_held("open-marks", |list| std::fs::File::open(list).unwrap());
}

/// Waits for an event `f` picks, twenty seconds at most: what came until then.
fn until(pool: &Pool, what: &str, mut f: impl FnMut(&Event) -> bool) -> Vec<Event> {
    let end = Instant::now() + Duration::from_secs(20);
    let mut seen = Vec::new();
    while Instant::now() < end {
        if let Some(e) = pool.wait(Duration::from_millis(100)) {
            let hit = f(&e);
            seen.push(e);
            if hit {
                return seen;
            }
        }
    }
    panic!("timed out waiting for {what}; saw {seen:?}");
}

/// A mark made as a sync of its folder goes stays in the cache. The sync reads the folder's list
/// before the mark and writes it back after, with the server's flags and the changes queued by
/// then: one made in the cache first and queued second could come between the two, and the
/// message showed unread again until the next sync (the origin's e18a86eb, found under load).
/// A change is queued first here, then made in the cache. The test holds the sync at its
/// SELECT, the list read by then and mail arriving meanwhile so it's written back, and the mark
/// between its two writes until the sync is done.
#[test]
fn a_mark_made_as_its_folder_syncs_is_kept() {
    let st = crate::fake::State::new();
    st.lock().unwrap().add("INBOX", "hello", &[]);
    let id = "marked-mid-sync";
    let store = crate::fake::store(id);
    let mut pool = Pool::new(store.clone(), Arc::new(MemoryCredentials::default()));
    let server = |port| quatrelle_model::ServerConfig { host: "127.0.0.1".into(), port, security: quatrelle_model::Security::None };
    let account = AccountConfig {
        id: id.into(),
        email: "me@studio.example".into(),
        username: "me@studio.example".into(),
        imap: server(crate::fake::serve_tcp(&st)),
        smtp: server(1),
        ..Default::default()
    };
    pool.submit(Job::Start { account, password: Some(Secret::from("pw")) });
    until(&pool, "online", |e| matches!(e, Event::Status { status: SyncStatus::Online { .. }, .. }));
    let key = store.load_folder(id, "INBOX").unwrap().messages[0].key.clone();
    let (hold, holding) = crate::fake::Hold::on("SELECT \"INBOX\"");
    st.lock().unwrap().hold_on = Some(hold);
    pool.submit(Job::SyncFolder { account: id.into(), folder: "INBOX".into() });
    holding.came();
    st.lock().unwrap().add("INBOX", "meanwhile", &[]);
    let (came, at_mark) = mpsc::channel();
    let (go, let_go) = mpsc::channel::<()>();
    let hold_mark = move || {
        let _ = came.send(());
        let _ = let_go.recv_timeout(Duration::from_secs(30));
    };
    pool::BETWEEN_WRITES.lock().unwrap().push((id.into(), Box::new(hold_mark)));
    pool.submit(Job::Apply { account: id.into(), op: Op::SetFlag { keys: vec![key.clone()], flag: Flag::Seen, on: true, all: false } });
    assert!(at_mark.recv_timeout(Duration::from_secs(30)).is_ok(), "the mark never came between its writes");
    // What was said before the sync goes on isn't its end.
    drop(pool.poll());
    holding.go();
    until(&pool, "the Inbox synced", |e| matches!(e, Event::FolderSynced { folder, .. } | Event::FolderChanged { folder, .. } if folder == "INBOX"));
    let read = || store.load_folder(id, "INBOX").unwrap().find(key.uid).is_some_and(|m| m.flags.seen);
    // The sync written, the mark not made in the cache yet: the sync made it again from the queue.
    assert!(read(), "the mark lost by the sync");
    go.send(()).unwrap();
    let end = Instant::now() + Duration::from_secs(20);
    let on_server = || st.lock().unwrap().mailbox("INBOX").unwrap().msgs.iter().any(|m| m.uid == key.uid && m.flags.iter().any(|f| f == "\\Seen"));
    while !on_server() {
        assert!(Instant::now() < end, "the mark never reached the server");
        std::thread::sleep(Duration::from_millis(50));
    }
    assert!(read(), "the mark kept in the cache");
    pool.submit(Job::Remove { account: id.into() });
    pool.shutdown();
    let _ = std::fs::remove_dir_all(store.root());
}

/// A POP account's mail in the cache: an Inbox of two, Deleted Items of one; the account, its server
/// taking connections and saying nothing.
fn pop_account(id: &str) -> (Store, std::path::PathBuf, AccountConfig, std::net::TcpListener) {
    let dir = std::env::temp_dir().join(format!("quatrelle-{id}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let store = Store::open(&dir).unwrap();
    crate::pop::folders(&store, id).unwrap();
    for (folder, subject) in [("INBOX", "One"), ("INBOX", "Two"), ("Deleted Items", "Old")] {
        let raw = format!("From: a@x.example\r\nSubject: {subject}\r\nMessage-ID: <{subject}@x>\r\n\r\nx\r\n");
        crate::pop::file_locally(&store, id, folder, raw.as_bytes(), Default::default(), 1).unwrap();
    }
    let silent = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let port = silent.local_addr().unwrap().port();
    let pop = quatrelle_model::ServerConfig { host: "127.0.0.1".into(), port, security: quatrelle_model::Security::None };
    let acc =
        AccountConfig { id: id.into(), email: "me@pop.example".into(), username: "me@pop.example".into(), pop: Some(pop), ..Default::default() };
    (store, dir, acc, silent)
}

fn subjects(store: &Store, account: &str, folder: &str) -> Vec<String> {
    store.load_folder(account, folder).unwrap().messages.iter().map(|m| m.subject.clone()).collect()
}

fn key_of(store: &Store, account: &str, folder: &str, subject: &str) -> MessageKey {
    store.load_folder(account, folder).unwrap().messages.iter().find(|m| m.subject == subject).unwrap().key.clone()
}

/// What's deleted for good as Quatrelle quits (Deleted Items emptied) is written before it goes, on a
/// POP account too, whose own thread makes its changes: here it waits on a server that says
/// nothing, and the program ends without waiting for it.
#[test]
fn a_pop_accounts_changes_are_written_before_the_pool_closes() {
    let (store, dir, acc, silent) = pop_account("pop-quits");
    let mut pool = Pool::new(store.clone(), Arc::new(MemoryCredentials::default()));
    pool.submit(Job::Start { account: acc, password: Some(Secret::from("pw")) });
    let (held, _) = silent.accept().unwrap();
    let (one, old) = (key_of(&store, "pop-quits", "INBOX", "One"), key_of(&store, "pop-quits", "Deleted Items", "Old"));
    for op in [Op::Move { keys: vec![one], to: "Deleted Items".into() }, Op::Expunge { keys: vec![old], tidy: false }] {
        pool.submit(Job::Apply { account: "pop-quits".into(), op });
    }
    pool.shutdown();
    assert_eq!(subjects(&store, "pop-quits", "INBOX"), ["Two"]);
    assert_eq!(subjects(&store, "pop-quits", "Deleted Items"), ["One"], "the one moved, not the one deleted");
    // Its own thread, let go, doesn't make them again.
    drop((held, silent));
    pool.shutdown_and_wait();
    assert_eq!(subjects(&store, "pop-quits", "Deleted Items"), ["One"]);
    let _ = std::fs::remove_dir_all(dir);
}

/// Working offline, a POP account's message moved is in the folder it went to: no server has a copy
/// to bring back.
#[test]
fn a_pop_message_moved_offline_is_kept() {
    let (store, dir, acc, _silent) = pop_account("pop-offline");
    let mut pool = Pool::new(store.clone(), Arc::new(MemoryCredentials::default()));
    pool.submit(Job::WorkOffline { on: true });
    pool.submit(Job::Start { account: acc, password: Some(Secret::from("pw")) });
    let one = key_of(&store, "pop-offline", "INBOX", "One");
    pool.submit(Job::Apply { account: "pop-offline".into(), op: Op::Move { keys: vec![one], to: "Deleted Items".into() } });
    pool.shutdown();
    assert_eq!((subjects(&store, "pop-offline", "INBOX"), subjects(&store, "pop-offline", "Deleted Items").len()), (vec!["Two".to_string()], 2));
    let _ = std::fs::remove_dir_all(dir);
}

/// Changes made offline to a POP account's message, still with the edit writer as the account connects again,
/// are made before those made since: marked, then moved, the message was moved first, and the mark found it no
/// more where it was.
#[test]
fn a_pop_accounts_thread_starts_after_the_changes_already_handed_over() {
    let id = pool::HELD_ACCOUNT;
    let (store, dir, acc, silent) = pop_account(id);
    // Refused at once: the thread is free for what it's asked.
    drop(silent);
    let mut pool = Pool::new(store.clone(), Arc::new(MemoryCredentials::default()));
    pool.submit(Job::WorkOffline { on: true });
    pool.submit(Job::Start { account: acc, password: Some(Secret::from("pw")) });
    let one = key_of(&store, id, "INBOX", "One");
    let held = pool::HOLD_EDITS.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    pool.submit(Job::Apply { account: id.into(), op: Op::SetFlag { keys: vec![one.clone()], flag: Flag::Flagged, on: true, all: false } });
    pool.submit(Job::WorkOffline { on: false });
    pool.submit(Job::Apply { account: id.into(), op: Op::Move { keys: vec![one], to: "Deleted Items".into() } });
    std::thread::sleep(Duration::from_millis(500));
    assert!(subjects(&store, id, "INBOX").contains(&"One".to_string()), "not before the mark");
    drop(held);
    pool.shutdown_and_wait();
    let moved = store.load_folder(id, "Deleted Items").unwrap().messages.into_iter().find(|m| m.subject == "One").expect("moved");
    assert!(moved.flags.flagged, "and marked");
    let _ = std::fs::remove_dir_all(dir);
}

/// A POP account with no password here (the keychain locked) has no thread: a message moved is filed all the
/// same. It left its folder, and was in none.
#[test]
fn a_pop_message_moved_while_the_password_is_awaited_is_kept() {
    let (store, dir, acc, _silent) = pop_account("pop-no-password");
    let mut pool = Pool::new(store.clone(), Arc::new(MemoryCredentials::default()));
    pool.submit(Job::Start { account: acc, password: None });
    until(&pool, "the password asked", |e| matches!(e, Event::Status { status: SyncStatus::NeedsPassword { .. }, .. }));
    let one = key_of(&store, "pop-no-password", "INBOX", "One");
    pool.submit(Job::Apply { account: "pop-no-password".into(), op: Op::Move { keys: vec![one], to: "Deleted Items".into() } });
    pool.shutdown_and_wait();
    assert_eq!(subjects(&store, "pop-no-password", "INBOX"), ["Two"]);
    assert_eq!(subjects(&store, "pop-no-password", "Deleted Items").len(), 2);
    let _ = std::fs::remove_dir_all(dir);
}

/// A POP account the pool wasn't started with (another one is synced from the command line, a rule or a
/// reminder moves mail of this one): known by the accounts kept, its message moved is filed too.
#[test]
fn a_message_of_a_pop_account_never_started_is_kept_as_it_moves() {
    let (store, dir, acc, _silent) = pop_account("pop-not-started");
    store.save_accounts(&[acc]).unwrap();
    let mut pool = Pool::new(store.clone(), Arc::new(MemoryCredentials::default()));
    let one = key_of(&store, "pop-not-started", "INBOX", "One");
    pool.submit(Job::Apply { account: "pop-not-started".into(), op: Op::Move { keys: vec![one], to: "Deleted Items".into() } });
    pool.shutdown_and_wait();
    assert_eq!(subjects(&store, "pop-not-started", "INBOX"), ["Two"]);
    assert_eq!(subjects(&store, "pop-not-started", "Deleted Items").len(), 2);
    let _ = std::fs::remove_dir_all(dir);
}

/// A mailbox only read (a shared one) refuses a message's categories: those kept here before, sent
/// along with the next change, are still on the message once its folder is read again, and so is the
/// one just put on; none is said to be the mailbox's. One the mailbox has goes when it's taken off
/// there.
#[test]
fn categories_a_mailbox_refuses_stay_here() {
    use crate::fakes::fake_graph::{Data, TOKEN, serve};
    let mut d = Data::default();
    let inbox = d.folder("Inbox", None, Some("inbox"));
    d.deliver(&inbox, b"From: a@x.example\r\nSubject: one\r\nMessage-ID: <one@x>\r\n\r\nx\r\n", false, "2024-05-01T09:00:00Z");
    d.messages[0].categories = vec!["Theirs".into()];
    d.sorting.read_only = true;
    let server = serve(d);
    let acc = AccountConfig { id: "a1".into(), email: "me@contoso.example".into(), graph: Some(server.base.clone()), ..Default::default() };
    let store = Store::memory();
    let pool = Pool::new(store.clone(), Arc::new(MemoryCredentials::default()));
    let mut w = super::read_errors::worker(acc, TOKEN, &store, &pool);
    w.connect().unwrap();
    assert!(w.relist());
    w.sync_one("INBOX");
    let mut st = store.load_folder("a1", "INBOX").unwrap();
    st.messages[0].flags.set_keyword("$label2", true);
    let key = st.messages[0].key.clone();
    store.save_folder("a1", "INBOX", &st).unwrap();
    // As the window sends them: Work, kept here under its own keyword, along with Later.
    let set = |keyword: &str, on: bool, name: Option<&str>| Op::SetKeyword {
        keys: vec![key.clone()],
        keyword: keyword.into(),
        on,
        name: name.map(Into::into),
    };
    for op in [set("work", true, Some("Work")), set("$label2", false, None), set("later", true, Some("Later"))] {
        store.add_op("a1", op.clone()).unwrap();
        store.apply_op("a1", &op).unwrap();
    }
    w.replay();
    assert!(store.load_ops("a1").unwrap().is_empty(), "refused, not tried for ever");
    let kept = || store.load_folder("a1", "INBOX").unwrap().messages[0].flags.clone();
    for _ in 0..2 {
        w.sync_one("INBOX");
        let f = kept();
        assert!(f.has("work") && f.has("later") && f.has("theirs"), "{f:?}");
        assert!(!f.server_says("Work") && !f.server_says("Later") && f.server_says("Theirs"), "{f:?}");
    }
    server.data.lock().unwrap().messages[0].categories.clear();
    w.sync_one("INBOX");
    assert!(!kept().has("theirs") && kept().has("work"), "{:?}", kept());
}

/// The program ends once the pool is gone, whoever's threads are still writing: given a moment, they end, and
/// the numbers of the messages just listed are kept with the list. One held by its server isn't waited for past it.
#[test]
fn the_end_of_the_accounts_threads_can_be_waited_for() {
    let (store, dir, acc, silent) = pop_account("ending-waits");
    let mut pool = Pool::new(store, Arc::new(MemoryCredentials::default()));
    let ending = pool.ending();
    assert!(ending.wait(Duration::ZERO), "nothing to wait for yet");
    pool.submit(Job::Start { account: acc, password: Some(Secret::from("pw")) });
    let (held, _) = silent.accept().unwrap();
    let began = Instant::now();
    drop(pool);
    assert!(began.elapsed() < Duration::from_secs(1), "the window never waits for a server");
    assert!(!ending.wait(Duration::from_millis(200)), "held by its server");
    assert!(began.elapsed() < Duration::from_secs(5), "no longer than asked");
    drop((held, silent));
    assert!(ending.wait(Duration::from_secs(20)), "let go, it ends");
    let _ = std::fs::remove_dir_all(dir);
}
