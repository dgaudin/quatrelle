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
    assert_eq!(s.files_progress().0, FilesStep::Stopped);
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

/// The Inbox half read when Quatrelle was closed isn't the first to go for want of memory: it isn't
/// known as a folder with old mail, it hasn't been gone through yet.
#[test]
fn a_folder_being_read_isnt_taken_for_the_oldest() {
    let (store, mut s) = window();
    let words = |folder: &str, now: i64| {
        let mut kept = FolderIndex::new(0);
        let doc = kept.push(MessageKey { account: "a1".into(), folder: folder.into(), validity: 1, uid: 7 }, mime::FILES_RULE);
        kept.index.add(doc, "one two three");
        kept.stamp = now as u64;
        store.save_files_index("a1", folder, &kept.to_bytes()).unwrap();
        load(&store, "a1", folder).unwrap()
    };
    store.save_files_pass("a1", "Old", &quatrelle_store::FilesPass { rule: mime::FILES_RULE, newest: 1_500_000_000, ..Default::default() }).unwrap();
    let (old, inbox) = (words("Old", s.clock.now - 5), words("INBOX", s.clock.now - 5));
    assert_eq!((old.newest, inbox.newest), (1_500_000_000, s.clock.now - 5));
    s.run("search.run", &serde_json::json!({"query": "word"})).unwrap();
    let mut ix = s.index.take().unwrap();
    let k = |n: &str| ("a1".to_string(), n.to_string());
    let most = old.memory;
    ix.hold_inside(k("INBOX"), inbox, most);
    assert_eq!(ix.hold_inside(k("Old"), old, most), [k("Old")]);
}

/// An account taken off as its files are read: the words given after it went aren't held.
#[test]
fn words_given_after_the_account_went_arent_held() {
    let (_, mut s) = window();
    s.run("search.run", &serde_json::json!({"query": "word"})).unwrap();
    let give = |s: &Session| {
        let mut kept = FolderIndex::new(0);
        let doc = kept.push(MessageKey::default(), 1);
        kept.index.add(doc, "one two three");
        s.files.shared.give(("a1".into(), "INBOX".into()), Inside::new(KeptWords { index: kept, newest: 5 }), false);
    };
    give(&s);
    s.take_files_read();
    assert_eq!(s.index.as_ref().unwrap().inside.len(), 1);
    let ix = s.index.take();
    s.remove_account("a1").unwrap();
    s.index = ix;
    s.index.as_mut().unwrap().inside.clear();
    give(&s);
    s.take_files_read();
    assert!(s.index.as_ref().unwrap().inside.is_empty());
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

/// What a folder's words cost to write and to give to the search, for folders of so many messages
/// (a file of 900 words each, of 30,000 a language may have and names found nowhere else), in a
/// data file: in a release build, `-- --ignored --nocapture what_the_words_cost`.
#[test]
#[ignore]
fn what_the_words_cost() {
    let dir = std::env::temp_dir().join(format!("mc-words-{}", std::process::id()));
    let store = Store::open_packed(dir.join("root"), dir.join("files")).unwrap();
    let mut seed = 0x9E37_79B9_7F4A_7C15u64;
    let mut dice = |n: u64| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        seed % n
    };
    let letters = |mut n: u64| {
        let mut w = String::from("w");
        while n > 0 {
            w.push(char::from(b'a' + u8::try_from(n % 26).unwrap()));
            n /= 26;
        }
        w
    };
    let mut kept = FolderIndex::new(0);
    let ms = |t: std::time::Instant| t.elapsed().as_secs_f64() * 1000.0;
    for (n, uid) in (1..=100_000u32).enumerate() {
        let doc = kept.push(MessageKey { account: "a1".into(), folder: "INBOX".into(), validity: 1, uid }, mime::FILES_RULE);
        // (Some words come often: the square of a draw.)
        let text: String = (0..900).map(|_| letters(dice(30_000) * dice(30_000) / 30_000) + " ").collect();
        kept.index.add_within(doc, &(text + &letters(1_000_000 + n as u64 * 7)), 3_000, 1_000_000);
        kept.sums.push(0);
        if ![1_000, 10_000, 50_000, 100_000].contains(&uid) {
            continue;
        }
        let t = std::time::Instant::now();
        let bytes = kept.to_bytes();
        let made = ms(t);
        let t = std::time::Instant::now();
        store.save_files_index("a1", "INBOX", &bytes).unwrap();
        let wrote = ms(t);
        let t = std::time::Instant::now();
        let copy = kept.clone();
        let copied = ms(t);
        let t = std::time::Instant::now();
        let mut inside = Inside::new(KeptWords { index: copy, newest: 0 });
        let built = ms(t);
        // As the window places them: each message looked up.
        let keys = kept.keys.clone();
        let t = std::time::Instant::now();
        for (d, k) in keys.iter().enumerate() {
            if let Some(place) = inside.at.get(&(k.validity, k.uid)).and_then(|i| inside.docs.get_mut(*i)) {
                *place = Some(d as u32);
            }
        }
        let placed = ms(t);
        let memory = inside.memory >> 20;
        let t = std::time::Instant::now();
        drop(inside);
        let dropped = ms(t);
        let t = std::time::Instant::now();
        let back = FolderIndex::from_bytes("a1", "INBOX", &bytes).unwrap();
        println!(
            "{uid} messages, {} words: {:.1} MB, made in {made:.0} ms, written in {wrote:.0}; copied in {copied:.0}, numbered in {built:.0} \
             ({memory} MB); the window: placed in {placed:.1}, the last ones dropped in {dropped:.0}; read back in {:.0}",
            back.index.words(),
            bytes.len() as f64 / 1_048_576.0,
            ms(t)
        );
    }
    // What a search reads back of a reading stopped, its last messages not written.
    let folder = quatrelle_model::Folder { account: "a1".into(), path: "Stopped".into(), selectable: true, ..Default::default() };
    store.save_folders("a1", &[folder]).unwrap();
    for uid in 1..=2_000 {
        let k = MessageKey { account: "a1".into(), folder: "Stopped".into(), validity: 1, uid };
        let text: String = (0..900).map(|_| letters(dice(30_000)) + " ").collect();
        store.save_files_text(&k, &quatrelle_store::KeptFiles { rule: mime::FILES_RULE, files: vec![FileText { name: "a".into(), text }] }).unwrap();
    }
    let t = std::time::Instant::now();
    let back = work::kept_words(&store, "a1", "Stopped").unwrap().index.keys.len();
    println!("{back} messages not in the words written, from their texts: {:.0} ms", ms(t));
    drop(store);
    let _ = std::fs::remove_dir_all(dir);
}
