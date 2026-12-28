// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Engine tests: what the files say is found as they're read, in the middle of a folder and once
//! the reading is stopped, not at the folder's end alone; what is read first; and how far it is.

use std::time::{Duration, Instant};

use super::*;
use crate::{FilesStep, FilesUnsearched};

/// A mailbox in memory, of an empty Inbox.
fn mailbox() -> Store {
    let store = Store::memory();
    store.save_accounts(&[quatrelle_model::AccountConfig { id: "a1".into(), email: "me@studio.example".into(), ..Default::default() }]).unwrap();
    folders(&store, &[("INBOX", FolderRole::Inbox)]);
    store
}

/// A folder of so many messages, each with a file that says "alpha" and a word of its own
/// (`word`), the newest first; `newest` before now, in seconds.
fn fill(store: &Store, folder: &str, count: u32, newest: i64) {
    let messages = (1..=count)
        .map(|uid| {
            let k = MessageKey { folder: folder.into(), ..key(uid) };
            let subject = format!("{folder} {uid}");
            store.write_body(&k, mail(&subject, &[("a.txt", &format!("alpha {}", word(uid)))]).as_bytes()).unwrap();
            Summary { key: k, subject, date: NOW - newest - i64::from(count - uid), has_attachments: true, ..Default::default() }
        })
        .rev()
        .collect();
    store.save_folder("a1", folder, &quatrelle_store::FolderState { validity: 1, messages, ..Default::default() }).unwrap();
}

/// A word no other message has, with no digit (a number alone isn't kept).
fn word(uid: u32) -> String {
    format!("zeta{}", uid.to_string().bytes().map(|b| char::from(b - b'0' + b'a')).collect::<String>())
}

fn folders(store: &Store, paths: &[(&str, FolderRole)]) {
    let list: Vec<Folder> = paths
        .iter()
        .map(|(p, role)| Folder { account: "a1".into(), path: (*p).into(), role: *role, selectable: true, ..Default::default() })
        .collect();
    store.save_folders("a1", &list).unwrap();
}

/// The files read on another thread, until `enough`; nobody at the window meanwhile.
fn read_until(s: &mut Session, mut enough: impl FnMut(&mut Session) -> bool) -> std::thread::JoinHandle<()> {
    s.clock.now += 10;
    let work = s.take_files_work(FILES_AFTER_IDLE).unwrap();
    let lane = std::thread::spawn(move || work.run());
    let began = Instant::now();
    while !enough(s) {
        assert!(began.elapsed() < Duration::from_secs(60), "never");
        std::thread::sleep(Duration::from_millis(2));
    }
    lane
}

/// In the middle of a folder being read for the first time, what was read of it is found by the
/// search on screen.
#[test]
fn what_is_read_is_found_before_the_folder_is_read_whole() {
    let store = mailbox();
    fill(&store, "INBOX", 400, 0);
    let mut s = window(&store);
    assert_eq!(find(&mut s, "infile:alpha"), NONE);
    let lane = read_until(&mut s, |s| {
        s.take_files_work(FILES_AFTER_IDLE);
        s.search_pending || !s.files_being_read()
    });
    assert!(s.files_being_read(), "the folder isn't read whole yet");
    let found = settle(&mut s).len();
    assert!((50..400).contains(&found), "{found}");
    // And kept: a run that ends here without a word would have them.
    let kept = quatrelle_model::search::FolderIndex::from_bytes("a1", "INBOX", &words(&store, "INBOX")).unwrap().keys.len();
    assert!((50..400).contains(&kept), "{kept}");
    lane.join().unwrap();
    s.take_files_work(0);
    assert_eq!(settle(&mut s).len(), 400);
}

/// Someone comes back in the middle of a folder: all that was read is found, by this run and by
/// the next one, before anything more is read.
#[test]
fn what_was_read_is_found_once_someone_is_back() {
    for enough in [20, 130] {
        let store = mailbox();
        fill(&store, "INBOX", 400, 0);
        let mut s = window(&store);
        let lane = read_until(&mut s, |_| store.files_read("a1", "INBOX").len() >= enough);
        s.take_files_work(0);
        lane.join().unwrap();
        s.take_files_work(0);
        let read = store.files_read("a1", "INBOX").len();
        assert!((enough..400).contains(&read), "{read}");
        assert_eq!(find(&mut s, "infile:alpha").len(), read);
        assert_eq!(find(&mut window(&store), "infile:alpha").len(), read, "the next run");
    }
}

/// Few messages with files that say a lot, read after the words were last written: the next run
/// finds them all, though it takes back only so much text by itself.
#[test]
fn long_files_read_last_are_found_by_the_next_run() {
    const LONG: usize = 40;
    let store = mailbox();
    let small = 55;
    // (A file is read so far: three to a message, for more in all than a search takes back.)
    let text = format!("omega {}", "lorem ipsum ".repeat(390_000 / 12));
    let messages = (1..=(small + LONG) as u32)
        .map(|uid| {
            let files: &[(&str, &str)] =
                if (uid as usize) <= LONG { &[("a.txt", &text), ("b.txt", &text), ("c.txt", &text)] } else { &[("a.txt", "alpha")] };
            store.write_body(&key(uid), mail(&format!("m{uid}"), files).as_bytes()).unwrap();
            Summary { key: key(uid), subject: format!("m{uid}"), date: NOW - 1_000 + i64::from(uid), has_attachments: true, ..Default::default() }
        })
        .rev()
        .collect();
    store.save_folder("a1", "INBOX", &quatrelle_store::FolderState { validity: 1, messages, ..Default::default() }).unwrap();
    let mut s = window(&store);
    read_until(&mut s, |_| store.files_read("a1", "INBOX").len() == small + LONG).join().unwrap();
    s.take_files_work(0);
    assert_eq!(find(&mut window(&store), "infile:omega").len(), LONG);
}

/// The same, the search made before: nothing asks for the words again.
#[test]
fn a_search_on_screen_has_what_was_read_once_someone_is_back() {
    let store = mailbox();
    fill(&store, "INBOX", 400, 0);
    let mut s = window(&store);
    assert_eq!(find(&mut s, "infile:alpha"), NONE);
    let lane = read_until(&mut s, |_| store.files_read("a1", "INBOX").len() >= 20);
    s.take_files_work(0);
    lane.join().unwrap();
    s.take_files_work(0);
    assert_eq!(settle(&mut s).len(), store.files_read("a1", "INBOX").len());
}

/// The Inbox is read first, wherever it's listed, then the folders with the newest mail.
#[test]
fn the_inbox_then_the_newest_folders_are_read_first() {
    const YEAR: i64 = 365 * 86_400;
    let store = mailbox();
    folders(&store, &[("2009", FolderRole::Other), ("Archive", FolderRole::Archive), ("Clients", FolderRole::Other), ("INBOX", FolderRole::Inbox)]);
    fill(&store, "2009", 30, 17 * YEAR);
    fill(&store, "Archive", 30, 5 * YEAR);
    fill(&store, "Clients", 30, 3_600);
    // (Nothing came there for a while: first all the same.)
    fill(&store, "INBOX", 30, 86_400);
    let read = |f: &str| store.files_read("a1", f).len();
    let mut s = window(&store);
    s.clock.now += 10;
    let work = s.take_files_work(FILES_AFTER_IDLE).unwrap();
    let lane = std::thread::spawn(move || work.run());
    let mut order: Vec<&str> = Vec::new();
    let began = Instant::now();
    while order.len() < 4 && began.elapsed() < Duration::from_secs(60) {
        for f in ["2009", "Archive", "Clients", "INBOX"] {
            if read(f) > 0 && !order.contains(&f) {
                order.push(f);
            }
        }
        std::thread::sleep(Duration::from_millis(1));
    }
    lane.join().unwrap();
    assert_eq!(order, ["INBOX", "Clients", "Archive", "2009"]);
}

/// The lane's turn with someone at the window: what is measured and counted waits for nobody.
fn told(s: &mut Session) {
    s.run("search.files", &json!({})).unwrap();
    s.take_files_work(0).expect("counted").run();
    assert!(s.take_files_work(0).is_none());
}

/// How far the reading is: counted without waiting for the window to be left alone, then as it
/// goes, with the room it takes.
#[test]
fn how_far_the_reading_is_is_told() {
    let store = mailbox();
    folders(&store, &[("INBOX", FolderRole::Inbox), ("Old", FolderRole::Other)]);
    fill(&store, "INBOX", 200, 0);
    fill(&store, "Old", 10, 86_400);
    // (Listed, not on this computer: never read, so not waited for.)
    store.remove_body(&key(7));
    let mut s = window(&store);
    assert_eq!(s.files_progress(), (FilesStep::Waiting, None));
    told(&mut s);
    assert_eq!((s.files_progress(), s.files_kept_size()), ((FilesStep::Waiting, Some((0, 209))), Some(0)));
    let mut before = 0;
    let lane = read_until(&mut s, |s| {
        s.take_files_work(FILES_AFTER_IDLE);
        let (step, counted) = s.files_progress();
        let (read, of) = counted.unwrap();
        assert!(of == 209 && read >= before && (step == FilesStep::Reading || read == of), "{step:?} {read} of {of}, {before} before");
        before = read;
        read > 60
    });
    assert!(s.files_kept_size().is_some_and(|n| n > 0), "in the middle of the folder");
    lane.join().unwrap();
    s.take_files_work(0);
    assert_eq!(s.files_progress(), (FilesStep::Done, Some((209, 209))));
    let v = s.run("search.files", &json!({})).unwrap();
    assert_eq!((&v["reading"], &v["messagesRead"], &v["messages"]), (&json!("done"), &json!(209), &json!(209)));
    // The next run knows, with nothing read again.
    let mut next = window(&store);
    let reads = store.reads();
    told(&mut next);
    assert_eq!((next.files_progress(), store.reads()), ((FilesStep::Done, Some((209, 209))), reads));
    // One more comes: counted when it's asked again, a minute later at the soonest.
    fill(&store, "Old", 11, 0);
    for s in [&mut s, &mut next] {
        s.apply(quatrelle_model::Event::FolderChanged { account: "a1".into(), folder: "Old".into() });
        s.clock.now += 60;
        told(s);
        assert_eq!(s.files_progress().0, FilesStep::Waiting);
    }
}

/// A search that looks in the files says of how many messages they aren't read yet, where it
/// looks, for as long as it's so; one that asks nothing of them says nothing.
#[test]
fn a_search_says_that_some_arent_read_yet() {
    let store = mailbox();
    folders(&store, &[("INBOX", FolderRole::Inbox), ("Old", FolderRole::Other), ("Junk", FolderRole::Junk)]);
    fill(&store, "INBOX", 3, 0);
    fill(&store, "Old", 2, 86_400);
    fill(&store, "Junk", 4, 0);
    let mut s = window(&store);
    let ask = |s: &mut Session, q: &str, scope: &str| {
        s.clock.now += 1;
        s.run("search.run", &json!({"query": q, "scope": scope, "index": 100})).unwrap();
        settle(s);
        if let Some(w) = s.take_files_work(0) {
            w.run();
            s.take_files_work(0);
        }
        s.files_unsearched()
    };
    let unread = |n: usize| Some(FilesUnsearched::Unread(n));
    for (q, scope, said) in [
        ("infile:alpha", "all", unread(5)),
        ("alpha", "all", unread(5)),
        ("alpha", "current", unread(3)),
        ("from:ana OR alpha", "all", unread(5)),
        ("alpha -infile:zeta", "all", unread(5)),
        ("-infile:zeta", "all", unread(5)),
        ("from:ana", "all", None),
        ("is:unread subject:alpha", "all", None),
    ] {
        assert_eq!(ask(&mut s, q, scope), said, "{q} in {scope}");
    }
    away(&mut s);
    for q in ["infile:alpha", "alpha"] {
        assert_eq!(ask(&mut s, q, "all"), None, "{q}: all read");
    }
    s.run("search.files", &json!({"on": false})).unwrap();
    assert_eq!(ask(&mut s, "infile:alpha", "all"), Some(FilesUnsearched::Off));
    assert_eq!(ask(&mut s, "alpha", "all"), None);
}

/// Quatrelle closes as files are read: the reading stops there, and the next run finds all of it.
#[test]
fn closing_keeps_what_was_read() {
    let store = mailbox();
    fill(&store, "INBOX", 400, 0);
    let mut s = window(&store);
    assert!(!s.files_closing(), "nothing to wait for");
    let lane = read_until(&mut s, |_| store.files_read("a1", "INBOX").len() >= 70);
    let began = Instant::now();
    while s.files_closing() {
        assert!(began.elapsed() < Duration::from_secs(20));
        std::thread::sleep(Duration::from_millis(1));
    }
    let read = store.files_read("a1", "INBOX").len();
    assert_eq!(find(&mut window(&store), "infile:alpha").len(), read);
    lane.join().unwrap();
    assert!((70..400).contains(&read), "{read}");
}
