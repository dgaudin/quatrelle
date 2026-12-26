// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! A reader caught where it can't be told to stop.

use std::sync::atomic::Ordering;

use super::*;

/// The lane's thread is on one message for longer than it may be: the message is given up, that
/// thread left alone, and another reads the rest.
#[test]
fn a_message_that_never_ends_is_given_up() {
    let store = Store::memory();
    store.save_accounts(&[quatrelle_model::AccountConfig { id: "a1".into(), email: "me@studio.example".into(), ..Default::default() }]).unwrap();
    store
        .save_folders("a1", &[quatrelle_model::Folder { account: "a1".into(), path: "INBOX".into(), selectable: true, ..Default::default() }])
        .unwrap();
    let mut s = Session::open(Some(store.clone()), quatrelle_model::dates::Clock::new(1_800_000_000, 0));
    s.defer_index_reading(true);
    let key = MessageKey { account: "a1".into(), folder: "INBOX".into(), validity: 1, uid: 7 };
    let stuck = s.files.shared.clone();
    stuck.begin_with(key.clone());
    assert!(s.take_files_work(0).is_none(), "seen");
    s.clock.now += STUCK - 1;
    assert!(s.take_files_work(0).is_none());
    assert!(s.files_being_read() && store.load_files_text(&key).is_none());
    s.clock.now += 1;
    assert!(s.take_files_work(0).is_none());
    assert!(!s.files_being_read() && stuck.stop.load(Ordering::Relaxed), "the lane is told, and has another thread");
    assert_eq!(store.load_files_text(&key).unwrap().files, []);
    s.clock.now += 10;
    s.take_files_work(FILES_AFTER_IDLE).expect("the rest is read").run();
}
