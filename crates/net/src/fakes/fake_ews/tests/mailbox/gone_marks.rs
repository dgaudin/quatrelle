// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! A mark (read or unread, a flag, its follow-up, a category, replied) put on a message the
//! server no longer has counts as done, as in Outlook's Cached Exchange Mode: the server wins,
//! the message leaves the list at the next sync, and nothing is said. In a batch, the messages
//! still there keep their mark. A delete for good of a message already gone counts as done the
//! same way, the others going. A subject change is still said; a move keeps passing over a
//! message already gone, as before (`a_move_of_an_item_already_gone_moves_the_rest_quietly`).

use quatrelle_model::job::FieldChange;

use super::*;

/// A worker signed in to the fake holding `d`, its Inbox listed: (the server, the store, the
/// worker).
fn started(name: &str, d: Data) -> (super::super::super::server::Server, Store, crate::worker::Pool) {
    let server = serve(d);
    let store = crate::fake::tests_store(name);
    let mut pool = crate::worker::Pool::new(store.clone(), Arc::new(crate::worker::MemoryCredentials::default()));
    let account = AccountConfig {
        id: "a1".into(),
        email: "riley@contoso.example".into(),
        username: format!("{DOMAIN}\\{USER}"),
        ews: Some(server.url.clone()),
        ..Default::default()
    };
    pool.submit(Job::Start { account, password: Some(Secret::from(PASSWORD)) });
    until(&pool, "online", |e| matches!(e, Event::Status { status: SyncStatus::Online { .. }, .. }));
    eventually("listed", || store.load_folder("a1", "INBOX").is_ok_and(|st| !st.messages.is_empty()));
    (server, store, pool)
}

/// Every change made, sent: the worker's events until the queue is empty and the worker quiet.
/// The change reaches the journal on the pool's edit writer, which a slow disk or a loaded
/// machine can hold back: an empty queue counts only once the change was in it, or after 10 s
/// (a change sent between two looks leaves nothing to see). An event heard meanwhile proves
/// nothing: what is left of the first sync is still being told.
fn sent(pool: &crate::worker::Pool, store: &Store) -> Vec<Event> {
    let mut seen = Vec::new();
    let queued = Instant::now() + Duration::from_secs(10);
    while Instant::now() < queued && store.first_op("a1").is_ok_and(|o| o.is_none()) {
        if let Some(e) = pool.wait(Duration::from_millis(20)) {
            seen.push(e);
        }
    }
    let end = Instant::now() + Duration::from_secs(20);
    while Instant::now() < end {
        match pool.wait(Duration::from_millis(300)) {
            Some(e) => seen.push(e),
            None if store.first_op("a1").is_ok_and(|o| o.is_none()) => return seen,
            None => {}
        }
    }
    panic!("the changes weren't all sent; saw {seen:?}");
}

/// What the window would say: a change failed.
fn failed(events: &[Event]) -> Vec<&Event> {
    events.iter().filter(|e| matches!(e, Event::OpFailed { .. })).collect()
}

/// Each mark on a message deleted on the server meanwhile (the owner's journal: a read mark
/// replayed at start-up, `ErrorItemNotFound`) counts as done: none fails, and the next sync takes
/// the message off the list. On Exchange and on grommunio, which says the same code.
#[test]
fn a_mark_on_a_message_gone_from_the_server_counts_as_done() {
    for (dialect, grommunio) in [("Exchange", Grommunio::default()), ("grommunio", Grommunio::all())] {
        let mut d = Data { grommunio, ..Default::default() };
        let inbox = d.folder("Inbox", None, Some("inbox"), "IPF.Note");
        d.deliver(&inbox, &super::mail("Storyboard", "m1"), false, "2026-12-14T09:00:00Z");
        let (server, store, mut pool) = started("ews-gone-marks", d);
        let key = store.load_folder("a1", "INBOX").unwrap().messages[0].key.clone();
        server.data.lock().unwrap().items.clear();
        let keys = vec![key.clone()];
        let marks = [
            Op::SetFlag { keys: keys.clone(), flag: Flag::Seen, on: true, all: false },
            Op::SetFlag { keys: keys.clone(), flag: Flag::Flagged, on: true, all: false },
            Op::SetFollowUp {
                keys: keys.clone(),
                start: Some(FieldChange::Set(20_437 * 86_400)),
                due: Some(FieldChange::Set(20_438 * 86_400)),
                reminder: None,
                title: Some(Some("Call back".into())),
            },
            Op::SetKeyword { keys: keys.clone(), keyword: quatrelle_model::FOLLOW_UP_COMPLETE.into(), on: true, name: None },
            Op::SetKeyword { keys: keys.clone(), keyword: quatrelle_model::keyword_for("Red"), on: true, name: Some("Red".into()) },
            Op::SetFlag { keys: keys.clone(), flag: Flag::Answered, on: true, all: true },
            Op::SetFlag { keys: keys.clone(), flag: Flag::Flagged, on: false, all: false },
        ];
        for op in marks {
            pool.submit(Job::Apply { account: "a1".into(), op });
        }
        let events = sent(&pool, &store);
        assert!(failed(&events).is_empty(), "{dialect}: a mark on a message gone isn't a failure: {:?}", failed(&events));
        // The server wins: its next sync takes the message off the list.
        pool.submit(Job::SyncFolder { account: "a1".into(), folder: "INBOX".into() });
        eventually("gone from the list", || store.load_folder("a1", "INBOX").is_ok_and(|st| st.find(key.uid).is_none()));
        drop(pool);
        let _ = std::fs::remove_dir_all(store.root());
    }
}

/// Two messages marked read at once, one of them deleted on the server meanwhile: the other is
/// read on the server and here, and the change counts as done.
#[test]
fn in_a_batch_the_messages_still_there_keep_their_mark() {
    for (dialect, grommunio) in [("Exchange", Grommunio::default()), ("grommunio", Grommunio::all())] {
        let mut d = Data { grommunio, ..Default::default() };
        let inbox = d.folder("Inbox", None, Some("inbox"), "IPF.Note");
        let kept = d.deliver(&inbox, &super::mail("Storyboard", "m1"), false, "2026-12-14T09:00:00Z");
        let gone = d.deliver(&inbox, &super::mail("Sound mix", "m2"), false, "2026-12-14T10:00:00Z");
        let (server, store, mut pool) = started("ews-gone-marks-batch", d);
        eventually("both listed", || store.load_folder("a1", "INBOX").is_ok_and(|st| st.messages.len() == 2));
        let keys: Vec<_> = store.load_folder("a1", "INBOX").unwrap().messages.iter().map(|m| m.key.clone()).collect();
        let data = server.data.clone();
        data.lock().unwrap().items.retain(|i| i.id != gone);
        pool.submit(Job::Apply { account: "a1".into(), op: Op::SetFlag { keys, flag: Flag::Seen, on: true, all: false } });
        let events = sent(&pool, &store);
        assert!(failed(&events).is_empty(), "{dialect}: the batch doesn't fail: {:?}", failed(&events));
        assert!(data.lock().unwrap().items.iter().any(|i| i.id == kept && i.read), "{dialect}: read on the server");
        let here = store.load_folder("a1", "INBOX").unwrap();
        let storyboard = here.messages.iter().find(|m| m.subject == "Storyboard").map(|m| m.flags.seen);
        assert_eq!(storyboard, Some(true), "{dialect}: read here");
        drop(pool);
        let _ = std::fs::remove_dir_all(store.root());
    }
}

/// Two messages deleted for good at once (Shift+Delete), one of them deleted on the server
/// meanwhile: the other goes, the change counts as done, and neither is listed here any more.
#[test]
fn a_delete_for_good_of_a_message_gone_counts_as_done_and_the_rest_goes() {
    for (dialect, grommunio) in [("Exchange", Grommunio::default()), ("grommunio", Grommunio::all())] {
        let mut d = Data { grommunio, ..Default::default() };
        let inbox = d.folder("Inbox", None, Some("inbox"), "IPF.Note");
        let kept = d.deliver(&inbox, &super::mail("Storyboard", "m1"), false, "2026-12-14T09:00:00Z");
        let gone = d.deliver(&inbox, &super::mail("Sound mix", "m2"), false, "2026-12-14T10:00:00Z");
        let (server, store, mut pool) = started("ews-gone-expunge", d);
        eventually("both listed", || store.load_folder("a1", "INBOX").is_ok_and(|st| st.messages.len() == 2));
        let keys: Vec<_> = store.load_folder("a1", "INBOX").unwrap().messages.iter().map(|m| m.key.clone()).collect();
        let data = server.data.clone();
        data.lock().unwrap().items.retain(|i| i.id != gone);
        pool.submit(Job::Apply { account: "a1".into(), op: Op::Expunge { keys, tidy: false } });
        let events = sent(&pool, &store);
        assert!(failed(&events).is_empty(), "{dialect}: the delete doesn't fail: {:?}", failed(&events));
        assert!(!data.lock().unwrap().items.iter().any(|i| i.id == kept), "{dialect}: the other one deleted on the server");
        assert!(store.load_folder("a1", "INBOX").unwrap().messages.is_empty(), "{dialect}: neither listed here");
        drop(pool);
        let _ = std::fs::remove_dir_all(store.root());
    }
}

/// Only marks and deletes: a subject changed on a message deleted on the server meanwhile is
/// still said.
#[test]
fn a_subject_change_on_a_message_gone_is_still_said() {
    for (dialect, grommunio) in [("Exchange", Grommunio::default()), ("grommunio", Grommunio::all())] {
        let mut d = Data { grommunio, ..Default::default() };
        let inbox = d.folder("Inbox", None, Some("inbox"), "IPF.Note");
        d.deliver(&inbox, &super::mail("Storyboard", "m1"), false, "2026-12-14T09:00:00Z");
        let (server, store, mut pool) = started("ews-gone-subject", d);
        let key = store.load_folder("a1", "INBOX").unwrap().messages[0].key.clone();
        server.data.lock().unwrap().items.clear();
        let op = Op::SetSubject { key, subject: "Storyboard v2".into(), was: "Storyboard".into() };
        pool.submit(Job::Apply { account: "a1".into(), op });
        until(&pool, &format!("{dialect}: the change said"), |e| matches!(e, Event::OpFailed { op: Op::SetSubject { .. }, .. }));
        drop(pool);
        let _ = std::fs::remove_dir_all(store.root());
    }
}
