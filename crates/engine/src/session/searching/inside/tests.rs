// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! A reader caught where it can't be told to stop.

use std::sync::atomic::Ordering;

use super::*;

fn window() -> (Store, Session) {
    let store = Store::memory();
    store.save_accounts(&[quatrelle_model::AccountConfig { id: "a1".into(), email: "me@studio.example".into(), ..Default::default() }]).unwrap();
    store
        .save_folders("a1", &[quatrelle_model::Folder { account: "a1".into(), path: "INBOX".into(), selectable: true, ..Default::default() }])
        .unwrap();
    let mut s = Session::open(Some(store.clone()), quatrelle_model::dates::Clock::new(1_800_000_000, 0));
    s.defer_index_reading(true);
    s.prefs.search_in_files = true;
    (store, s)
}

/// The computer asleep on a message: that isn't time it took.
#[test]
fn a_sleep_isnt_time_taken() {
    let (store, mut s) = window();
    let key = MessageKey { account: "a1".into(), folder: "INBOX".into(), validity: 1, uid: 7 };
    s.files.shared.begin_with(key.clone());
    s.take_files_work(0);
    s.files.ahead = Duration::from_secs(30_000);
    s.take_files_work(0);
    assert!(s.files_being_read() && store.load_files_text(&key).is_none());
}

/// An account removed: what was read back of its files for the search goes from the memory.
#[test]
fn an_account_removed_leaves_no_text_in_memory() {
    let (store, mut s) = window();
    let key = MessageKey { account: "a1".into(), folder: "INBOX".into(), validity: 1, uid: 7 };
    let said = quatrelle_store::KeptFiles { rule: mime::FILES_RULE, files: vec![FileText { name: "a".into(), text: "words".into() }] };
    store.save_files_text(&key, &said).unwrap();
    assert!(s.files_said(&key).is_some());
    s.remove_account("a1").unwrap();
    assert!(s.files.texts.is_empty() && s.files.texts_bytes == 0);
}

/// The lane's thread is on one message for longer than it may be: the message is given up, that
/// thread left alone, and nothing more is read in this run.
#[test]
fn a_message_that_never_ends_is_given_up() {
    let (store, mut s) = window();
    let key = MessageKey { account: "a1".into(), folder: "INBOX".into(), validity: 1, uid: 7 };
    let stuck = s.files.shared.clone();
    stuck.begin_with(key.clone());
    for _ in 0..=STUCK.as_secs() / A_LOOK.as_secs() {
        assert!(s.files_being_read() && store.load_files_text(&key).is_none());
        assert!(s.take_files_work(0).is_none());
        s.files.ahead += A_LOOK;
    }
    s.take_files_work(0);
    assert!(!s.files_being_read() && stuck.stop.load(Ordering::Relaxed), "the lane is told");
    assert_eq!(store.load_files_text(&key).unwrap().files, []);
    s.clock.now += 1000;
    assert!(s.take_files_work(FILES_AFTER_IDLE).is_none(), "one thread left behind is enough");
    assert!(s.files_reading_stopped());
}

/// The thread left behind comes back: what it has to say isn't written.
#[test]
fn a_thread_left_behind_writes_nothing() {
    let (store, mut s) = window();
    let key = MessageKey { account: "a1".into(), folder: "INBOX".into(), validity: 1, uid: 7 };
    let raw = b"MIME-Version: 1.0\r\nContent-Type: text/plain\r\nContent-Disposition: attachment; filename=a.txt\r\n\r\nwords\r\n";
    store.write_body(&key, raw).unwrap();
    let m = quatrelle_model::Summary { key, has_attachments: true, ..Default::default() };
    let st = quatrelle_store::FolderState { validity: 1, messages: vec![m], ..Default::default() };
    store.save_folder("a1", "INBOX", &st).unwrap();
    let work = s.take_files_work(FILES_AFTER_IDLE).unwrap();
    s.files.shared.left.store(true, Ordering::Relaxed);
    work.run();
    assert_eq!((store.files_read("a1", "INBOX").len(), store.files_index_size("a1", "INBOX")), (0, 0));
    s.files.shared.left.store(false, Ordering::Relaxed);
    s.clock.now += 10;
    s.take_files_work(FILES_AFTER_IDLE).unwrap().run();
    assert_eq!(store.files_read("a1", "INBOX").len(), 1);
}

/// All the folders' words together take so much memory and no more: those of the oldest mail go.
#[test]
fn the_folders_with_the_oldest_mail_are_left_out() {
    let (_, mut s) = window();
    s.run("search.run", &serde_json::json!({"query": "word"})).unwrap();
    let mut ix = s.index.take().unwrap();
    let inside = |newest: i64| {
        let mut kept = FolderIndex::new(0);
        let doc = kept.push(MessageKey::default(), 1);
        kept.index.add(doc, "one two three");
        Inside::new(KeptWords { index: kept, newest })
    };
    let one = inside(0).memory;
    let k = |n: &str| ("a1".to_string(), n.to_string());
    assert!(ix.hold_inside(k("old"), inside(10), one * 2).is_empty());
    assert!(ix.hold_inside(k("new"), inside(30), one * 2).is_empty());
    assert_eq!(ix.hold_inside(k("mid"), inside(20), one * 2), [k("old")]);
    assert_eq!(ix.hold_inside(k("old"), inside(10), one * 2), [k("old")], "nor taken back");
    assert!(ix.hold_inside(k("mid"), inside(20), one * 2).is_empty(), "again: in its place");
    assert_eq!(ix.inside.len(), 2);
}

/// The search's own lane didn't look for a folder's words: they're asked of the files' lane, never
/// read on the window's thread.
#[test]
fn words_are_read_back_on_the_lane() {
    let (store, mut s) = window();
    let key = MessageKey { account: "a1".into(), folder: "INBOX".into(), validity: 1, uid: 7 };
    let said = quatrelle_store::KeptFiles { rule: mime::FILES_RULE, files: vec![FileText { name: "a".into(), text: "words".into() }] };
    store.save_files_text(&key, &said).unwrap();
    s.run("search.run", &serde_json::json!({"query": "word"})).unwrap();
    let mut ix = s.index.take().unwrap();
    ix.inside.clear();
    ix.looked_inside.clear();
    s.load_inside(&mut ix, "a1", "INBOX");
    assert!(ix.inside.is_empty());
    s.index = Some(ix);
    s.take_files_work(0).expect("someone being there or not").run();
    s.take_files_work(0);
    assert_eq!(s.index.as_ref().unwrap().inside.len(), 1);
}
