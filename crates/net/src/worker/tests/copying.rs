// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! A folder copied a step at a time on the fake servers: IMAP folder by folder and a batch at a
//! time (`UID COPY`), a step tried again counting what landed rather than copying it twice, and
//! stopping the copy when what landed can't be told (never a message taken for copied that
//! isn't), a folder of that name already there refused, a folder numbered anew stopping the copy;
//! Exchange all at once (`CopyFolder`), tried again without copying twice; the pool answering
//! for an account not connected. Nothing ever leaves the folder copied.

use std::sync::Mutex;

use quatrelle_model::job::CopyMark;
use quatrelle_model::{Security, ServerConfig};

use super::*;
use crate::fakes::fake_ews::{self, DOMAIN, Data, PASSWORD, USER};

/// A server with Plans (`plans` messages) holding 2026 (`sub`), and Clients, empty.
fn imap_server(plans: u32, sub: u32) -> (Arc<Mutex<crate::fake::State>>, u16) {
    let st = crate::fake::State::new();
    {
        let mut s = st.lock().unwrap();
        for (name, n) in [("Plans", plans), ("Plans/2026", sub), ("Clients", 0)] {
            let msgs = (1..=n)
                .map(|uid| crate::fake::Msg {
                    uid,
                    flags: vec!["\\Seen".into()],
                    raw: format!("Subject: Plan {uid}\r\nMessage-ID: <plan-{uid}@studio.example>\r\n\r\nAbout plan {uid}.\r\n").into_bytes(),
                    modseq: 1,
                    received: crate::fake::RECEIVED,
                })
                .collect();
            s.boxes.push(crate::fake::Mailbox { name: name.into(), attr: "", validity: 700, uid_next: n + 1, msgs, expunged: Vec::new() });
        }
    }
    let port = crate::fake::serve_tcp(&st);
    (st, port)
}

fn imap_worker(port: u16, store: &Store, pool: &Pool) -> Worker {
    let acc = AccountConfig {
        id: "a1".into(),
        email: "me@studio.example".into(),
        username: "me@studio.example".into(),
        imap: ServerConfig { host: "127.0.0.1".into(), port, security: Security::None },
        ..Default::default()
    };
    Worker::new(acc, Auth::held("pw", None), store.clone(), pool.sink.clone(), SyncOptions::default())
}

/// What a step answered.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Answer {
    copied: u32,
    last: u32,
    validity: u32,
    made: bool,
    more: bool,
    error: Option<String>,
    lost: bool,
    mark: CopyMark,
}

/// Where a copy is, as the engine keeps it between two steps.
#[derive(Clone, Copy, Debug, Default)]
struct At {
    after: u32,
    validity: u32,
    mark: CopyMark,
    made: bool,
}

/// Where the copy is after `a`, as the engine takes it.
fn after(a: &Answer) -> At {
    At { after: a.last, validity: a.validity, mark: a.mark, made: a.made }
}

/// One step handed to the worker, and its answer.
fn step(w: &mut Worker, pool: &Pool, from: &str, to: &str, at: At, retry: bool, whole: bool) -> Answer {
    let account = w.acc.id.clone();
    let At { after, validity, mark, made } = at;
    w.handle(Job::CopyFolder { account, ask: 9, from: from.into(), to: to.into(), after, validity, mark, made, retry, whole, messages: true });
    pool.poll()
        .into_iter()
        .find_map(|e| match e {
            Event::FolderCopied { ask: 9, copied, last, validity, made, more, error, lost, mark, .. } => {
                Some(Answer { copied, last, validity, made, more, error, lost, mark })
            }
            _ => None,
        })
        .expect("every step is answered")
}

fn count(st: &Arc<Mutex<crate::fake::State>>, name: &str) -> Option<usize> {
    st.lock().unwrap().mailbox(name).map(|b| b.msgs.len())
}

/// Nothing changed in the folder copied: its messages, and no command that changes one.
fn untouched(st: &Arc<Mutex<crate::fake::State>>, name: &str, n: usize) {
    let mut s = st.lock().unwrap();
    let b = s.mailbox(name).unwrap();
    assert_eq!(b.msgs.len(), n, "{name} keeps every message");
    assert!(b.msgs.iter().all(|m| m.flags == ["\\Seen"]), "{name}: no flag set on any");
    for verb in ["STORE", "EXPUNGE", "MOVE", "DELETE", "RENAME"] {
        assert!(!s.log.iter().any(|c| c.split_whitespace().any(|w| w.eq_ignore_ascii_case(verb))), "{verb} sent: {:?}", s.log);
    }
}

/// Every message of `from` up to UID `last` is in `to` (by its source): what a copy took as
/// copied is there.
fn all_there(st: &Arc<Mutex<crate::fake::State>>, from: &str, to: &str, last: u32) -> Vec<u32> {
    let mut s = st.lock().unwrap();
    let copy: Vec<Vec<u8>> = s.mailbox(to).map(|b| b.msgs.iter().map(|m| m.raw.clone()).collect()).unwrap_or_default();
    s.mailbox(from).unwrap().msgs.iter().filter(|m| m.uid <= last && !copy.contains(&m.raw)).map(|m| m.uid).collect()
}

#[test]
fn a_folder_is_copied_a_batch_at_a_time_and_nothing_leaves_it() {
    let (st, port) = imap_server(1200, 3);
    let store = crate::fake::store("copy-imap-batches");
    let pool = Pool::new(store.clone(), Arc::new(MemoryCredentials::default()));
    let mut w = imap_worker(port, &store, &pool);
    // Its first step makes the copy's folder, and nothing else; the folders are listed again,
    // and the server's word on both folders is given back.
    let a = step(&mut w, &pool, "Plans", "Clients/Plans", At::default(), false, false);
    assert_eq!((a.copied, a.validity, a.made, a.more, a.error.as_deref(), a.lost), (0, 700, true, true, None, false));
    assert_eq!(a.mark, CopyMark { held: 0, next: 1, source: 1200, source_next: 1201 });
    assert!(w.folders.iter().any(|f| f.path == "Clients/Plans"), "listed again once made");
    let a = step(&mut w, &pool, "Plans", "Clients/Plans", after(&a), false, false);
    assert_eq!((a.copied, a.last, a.more), (500, 500, true));
    assert_eq!(a.mark, CopyMark { held: 500, next: 501, source: 1200, source_next: 1201 }, "the copy as the server counts it");
    let a = step(&mut w, &pool, "Plans", "Clients/Plans", after(&a), false, false);
    assert_eq!((a.copied, a.last, a.more), (500, 1000, true));
    let a = step(&mut w, &pool, "Plans", "Clients/Plans", after(&a), false, false);
    assert_eq!((a.copied, a.last, a.more, a.error), (200, 1200, false, None));
    assert_eq!(count(&st, "Clients/Plans"), Some(1200));
    // The folder in it next, its copy made inside the first one's.
    let a = step(&mut w, &pool, "Plans/2026", "Clients/Plans/2026", At::default(), false, false);
    assert!(a.made && a.more && a.copied == 0, "{a:?}");
    let a = step(&mut w, &pool, "Plans/2026", "Clients/Plans/2026", after(&a), false, false);
    assert_eq!((a.copied, a.last, a.more), (3, 3, false));
    assert_eq!(count(&st, "Clients/Plans/2026"), Some(3));
    untouched(&st, "Plans", 1200);
    untouched(&st, "Plans/2026", 3);
    let _ = std::fs::remove_dir_all(store.root());
}

/// A step's answer lost with the connection: tried again, the batch that landed is counted and
/// not copied twice; one that didn't land is copied then. A first step tried again finds its
/// folder made, empty, and goes on.
#[test]
fn a_step_tried_again_counts_the_batch_that_landed_once() {
    let (st, port) = imap_server(700, 0);
    let store = crate::fake::store("copy-imap-retry");
    let pool = Pool::new(store.clone(), Arc::new(MemoryCredentials::default()));
    let mut w = imap_worker(port, &store, &pool);
    let made = step(&mut w, &pool, "Plans", "Clients/Plans", At::default(), false, false);
    let again = step(&mut w, &pool, "Plans", "Clients/Plans", At::default(), true, false);
    assert!(again.made && again.error.is_none(), "{again:?}");
    let a = step(&mut w, &pool, "Plans", "Clients/Plans", after(&made), false, false);
    assert_eq!(a.copied, 500);
    // The same step again, its batch there already: counted, nothing copied.
    let b = step(&mut w, &pool, "Plans", "Clients/Plans", after(&made), true, false);
    assert_eq!((b.copied, b.last, b.more, b.error.as_deref()), (500, 500, true, None));
    assert_eq!(b.mark, a.mark);
    assert_eq!(count(&st, "Clients/Plans"), Some(500), "not copied twice");
    // The next step lost before it landed: tried again, it's copied, once.
    let c = step(&mut w, &pool, "Plans", "Clients/Plans", after(&b), true, false);
    assert_eq!((c.copied, c.last, c.more, c.error), (200, 700, false, None));
    assert_eq!(count(&st, "Clients/Plans"), Some(700));
    assert!(all_there(&st, "Plans", "Clients/Plans", 700).is_empty());
    untouched(&st, "Plans", 700);
    let _ = std::fs::remove_dir_all(store.root());
}

/// The answer to a step that copied 500 messages is lost; meanwhile 3 of that batch are deleted
/// from the folder copied: tried again, the step can't tell what it copied, and stops the copy
/// saying so (it took the next 3 messages, never copied, for copied). The same when a message is
/// put in the copy meanwhile; a message taken out of the copy while nothing arrived doesn't stop
/// it. And a first step lost before it reached the server, a folder of that name holding mail
/// made since by someone else: not taken for the copy.
#[test]
fn a_step_tried_again_never_takes_a_message_for_copied_that_isnt() {
    let (st, port) = imap_server(1200, 0);
    let store = crate::fake::store("copy-imap-unsure");
    let pool = Pool::new(store.clone(), Arc::new(MemoryCredentials::default()));
    let mut w = imap_worker(port, &store, &pool);
    let made = step(&mut w, &pool, "Plans", "Clients/Plans", At::default(), false, false);
    let first = step(&mut w, &pool, "Plans", "Clients/Plans", after(&made), false, false);
    // The second batch lands; its answer is lost.
    let _ = step(&mut w, &pool, "Plans", "Clients/Plans", after(&first), false, false);
    assert_eq!(count(&st, "Clients/Plans"), Some(1000));
    st.lock().unwrap().mailbox("Plans").unwrap().msgs.retain(|m| ![600, 601, 602].contains(&m.uid));
    let a = step(&mut w, &pool, "Plans", "Clients/Plans", after(&first), true, false);
    assert!(a.error.as_deref().is_some_and(|e| e.contains("can't be told")) && !a.lost && a.copied == 0, "{a:?}");
    assert_eq!(count(&st, "Clients/Plans"), Some(1000), "nothing copied");
    assert!(all_there(&st, "Plans", "Clients/Plans", 1000).is_empty());

    // A message put in the copy after the batch landed: what came isn't the batch alone.
    let (st, port) = imap_server(1200, 0);
    let mut w = imap_worker(port, &store, &pool);
    let made = step(&mut w, &pool, "Plans", "Clients/Plans", At::default(), false, false);
    let first = step(&mut w, &pool, "Plans", "Clients/Plans", after(&made), false, false);
    let _ = step(&mut w, &pool, "Plans", "Clients/Plans", after(&first), false, false);
    {
        let mut s = st.lock().unwrap();
        let b = s.mailbox("Clients/Plans").unwrap();
        let uid = b.uid_next;
        b.uid_next += 1;
        b.msgs.push(crate::fake::Msg {
            uid,
            flags: Vec::new(),
            raw: b"Subject: Dropped in\r\n\r\nHi.\r\n".to_vec(),
            modseq: 1,
            received: crate::fake::RECEIVED,
        });
    }
    let a = step(&mut w, &pool, "Plans", "Clients/Plans", after(&first), true, false);
    assert!(a.error.as_deref().is_some_and(|e| e.contains("can't be told")), "{a:?}");

    // A message taken out of the copy, the next batch never sent: nothing arrived, it's copied.
    let (st, port) = imap_server(700, 0);
    let mut w = imap_worker(port, &store, &pool);
    let made = step(&mut w, &pool, "Plans", "Clients/Plans", At::default(), false, false);
    let first = step(&mut w, &pool, "Plans", "Clients/Plans", after(&made), false, false);
    st.lock().unwrap().mailbox("Clients/Plans").unwrap().msgs.retain(|m| m.uid != 1);
    let a = step(&mut w, &pool, "Plans", "Clients/Plans", after(&first), true, false);
    assert_eq!((a.copied, a.last, a.error), (200, 700, None));
    assert_eq!(count(&st, "Clients/Plans"), Some(699));

    // Someone else's folder of the copy's name, with mail: a first step tried again refuses it.
    let (st, port) = imap_server(5, 0);
    {
        let mut s = st.lock().unwrap();
        let msgs = s
            .mailbox("Plans")
            .unwrap()
            .msgs
            .iter()
            .map(|m| crate::fake::Msg { uid: m.uid, flags: Vec::new(), raw: m.raw.clone(), modseq: 1, received: m.received })
            .collect();
        s.boxes.push(crate::fake::Mailbox { name: "Clients/Plans".into(), attr: "", validity: 9, uid_next: 6, msgs, expunged: Vec::new() });
    }
    let mut w = imap_worker(port, &store, &pool);
    let a = step(&mut w, &pool, "Plans", "Clients/Plans", At::default(), true, false);
    assert!(a.error.as_deref().is_some_and(|e| e.contains("already a folder")) && !a.lost, "{a:?}");
    let _ = std::fs::remove_dir_all(store.root());
}

/// A folder of that name there already (not this copy's), a folder numbered anew, a copy's
/// folder gone: refused, not taken for a lost connection, nothing copied. A folder holding more
/// than one copy takes is refused before its copy is made.
#[test]
fn a_step_is_refused_where_the_copy_cant_go_on() {
    let (st, port) = imap_server(5, 0);
    let store = crate::fake::store("copy-imap-refused");
    let pool = Pool::new(store.clone(), Arc::new(MemoryCredentials::default()));
    let mut w = imap_worker(port, &store, &pool);
    let a = step(&mut w, &pool, "Plans", "Clients", At::default(), false, false);
    assert!(a.copied == 0 && !a.lost && a.error.as_deref().is_some_and(|e| e.contains("already a folder")), "{a:?}");
    assert_eq!(count(&st, "Clients"), Some(0));
    let made = step(&mut w, &pool, "Plans", "Clients/Plans", At::default(), false, false);
    assert!(made.error.is_none() && !made.lost);
    let a = step(&mut w, &pool, "Plans", "Clients/Plans", At { validity: 999, ..after(&made) }, false, false);
    assert!(a.copied == 0 && !a.lost && a.error.as_deref().is_some_and(|e| e.contains("numbered anew")), "{a:?}");
    let a = step(&mut w, &pool, "Plans", "Clients/Gone", after(&made), false, false);
    assert!(a.copied == 0 && a.error.as_deref().is_some_and(|e| e.contains("gone")), "{a:?}");
    // A folder that only holds folders: its copy made, nothing copied.
    w.handle(Job::CopyFolder {
        account: "a1".into(),
        ask: 4,
        from: "Plans".into(),
        to: "Clients/Empty".into(),
        after: 0,
        validity: 0,
        mark: CopyMark::default(),
        made: false,
        retry: false,
        whole: false,
        messages: false,
    });
    assert!(pool.poll().iter().any(|e| matches!(e, Event::FolderCopied { ask: 4, copied: 0, made: true, more: false, error: None, .. })));
    assert_eq!(count(&st, "Clients/Empty"), Some(0));
    untouched(&st, "Plans", 5);
    // Past what one copy takes: refused at the first step, no folder made.
    let (st, port) = imap_server(5, 0);
    st.lock().unwrap().mailbox("Plans").unwrap().msgs.extend((6..=50_001).map(|uid| crate::fake::Msg {
        uid,
        flags: vec!["\\Seen".into()],
        raw: Vec::new(),
        modseq: 1,
        received: crate::fake::RECEIVED,
    }));
    let mut w = imap_worker(port, &store, &pool);
    let a = step(&mut w, &pool, "Plans", "Clients/Plans", At::default(), false, false);
    let max = format!("({})", quatrelle_model::job::COPY_MAX_MESSAGES);
    assert!(a.error.as_deref().is_some_and(|e| e.contains("more messages than one copy takes") && e.contains(&max)), "{a:?}");
    assert_eq!(count(&st, "Clients/Plans"), None, "nothing made");
    let _ = std::fs::remove_dir_all(store.root());
}

/// Exchange copies the folder and every folder in it at once; tried again after a lost answer,
/// the folders listed say it was made, and it isn't copied twice.
#[test]
fn exchange_copies_a_folder_and_its_folders_at_once() {
    let mut d = Data::default();
    let inbox = d.folder("Inbox", None, Some("inbox"), "IPF.Note");
    d.deliver(&inbox, b"Subject: Hello\r\n\r\nHi.\r\n", false, "2026-10-19T08:00:00Z");
    let plans = d.folder("Plans", None, None, "IPF.Note");
    d.deliver(&plans, b"Subject: Plan 1\r\n\r\nOne.\r\n", false, "2026-10-19T08:10:00Z");
    d.deliver(&plans, b"Subject: Plan 2\r\n\r\nTwo.\r\n", true, "2026-10-19T08:20:00Z");
    let year = d.folder("2026", Some(&plans), None, "IPF.Note");
    d.deliver(&year, b"Subject: Plan 3\r\n\r\nThree.\r\n", false, "2026-10-19T08:30:00Z");
    d.folder("Clients", None, None, "IPF.Note");
    let server = fake_ews::serve(d);
    let store = crate::fake::store("copy-ews");
    let pool = Pool::new(store.clone(), Arc::new(MemoryCredentials::default()));
    let acc = AccountConfig {
        id: "a1".into(),
        email: "riley@contoso.example".into(),
        username: format!("{DOMAIN}\\{USER}"),
        ews: Some(server.url.clone()),
        ..Default::default()
    };
    let mut w = Worker::new(acc, Auth::held(PASSWORD, None), store.clone(), pool.sink.clone(), SyncOptions::default());
    w.connect().unwrap();
    assert!(w.relist());
    let a = step(&mut w, &pool, "Plans", "Clients/Plans", At::default(), false, true);
    assert_eq!((a.made, a.error.as_deref(), a.lost), (true, None, false), "{a:?}");
    assert!(w.folders.iter().any(|f| f.path == "Clients/Plans") && w.folders.iter().any(|f| f.path == "Clients/Plans/2026"), "listed again");
    let items_in = |name: &str, parent: Option<&str>| {
        let d = server.data.lock().unwrap();
        let ids: Vec<String> = d
            .folders
            .iter()
            .filter(|f| f.name == name && parent.is_none_or(|p| d.folders.iter().any(|x| x.id == f.parent && x.name == p)))
            .map(|f| f.id.clone())
            .collect();
        ids.iter().map(|id| d.items.iter().filter(|i| i.folder == *id).count()).collect::<Vec<_>>()
    };
    assert_eq!(items_in("Plans", None), [2, 2], "the folder and its copy, each with its two messages");
    assert_eq!(items_in("2026", Some("Plans")), [1, 1]);
    // Tried again: made already, not copied again.
    let a = step(&mut w, &pool, "Plans", "Clients/Plans", At::default(), true, true);
    assert_eq!((a.made, a.error.as_deref()), (true, None));
    assert_eq!(items_in("Plans", None).len(), 2, "one copy only");
    let _ = std::fs::remove_dir_all(store.root());
}

/// The pool answers a step for an account not connected: the copy waits for it.
#[test]
fn the_pool_answers_a_step_for_an_account_not_connected() {
    let store = crate::fake::store("copy-offline");
    let mut pool = Pool::new(store.clone(), Arc::new(MemoryCredentials::default()));
    pool.submit(Job::CopyFolder {
        account: "a1".into(),
        ask: 3,
        from: "Plans".into(),
        to: "Clients/Plans".into(),
        after: 40,
        validity: 7,
        mark: CopyMark { held: 40, next: 41, source: 90, source_next: 91 },
        made: true,
        retry: false,
        whole: false,
        messages: true,
    });
    let e = pool.wait(std::time::Duration::from_secs(5));
    assert!(matches!(e, Some(Event::FolderCopied { ask: 3, last: 40, lost: true, error: Some(_), mark: CopyMark { held: 40, .. }, .. })), "{e:?}");
    let _ = std::fs::remove_dir_all(store.root());
}
