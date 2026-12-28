// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Engine tests: what the files attached say is read while nobody is at the window, kept beside
//! the mail, and found by the search; and what's gone, protected or turned off isn't.

use quatrelle_model::{Folder, MessageKey, Summary};

use crate::FILES_AFTER_IDLE;

use super::*;

mod as_read;

/// A message with these text files.
fn mail(subject: &str, files: &[(&str, &str)]) -> String {
    let mut raw = format!(
        "From: ana@studio.example\r\nSubject: {subject}\r\nMIME-Version: 1.0\r\nContent-Type: multipart/mixed; boundary=b\r\n\r\n--b\r\nContent-Type: text/plain\r\n\r\nSee attached, {subject}\r\n"
    );
    for (name, text) in files {
        raw += &format!("--b\r\nContent-Type: text/plain; name=\"{name}\"\r\nContent-Disposition: attachment; filename=\"{name}\"\r\n\r\n{text}\r\n");
    }
    raw + "--b--\r\n"
}

fn key(uid: u32) -> MessageKey {
    MessageKey { account: "a1".into(), folder: "INBOX".into(), validity: 1, uid }
}

/// A mailbox of these messages, numbered from 1 (`None`: listed, its source not here).
fn mailbox(name: &str, sources: &[(&str, Option<String>)]) -> Store {
    let store = temp(name);
    store.save_accounts(&[quatrelle_model::AccountConfig { id: "a1".into(), email: "me@studio.example".into(), ..Default::default() }]).unwrap();
    let inbox = Folder { account: "a1".into(), path: "INBOX".into(), role: FolderRole::Inbox, selectable: true, ..Default::default() };
    store.save_folders("a1", &[inbox]).unwrap();
    list(&store, sources);
    store
}

fn list(store: &Store, sources: &[(&str, Option<String>)]) {
    let mut messages = Vec::new();
    for (uid, (subject, raw)) in (1u32..).zip(sources) {
        if let Some(raw) = raw {
            store.write_body(&key(uid), raw.as_bytes()).unwrap();
        }
        messages.push(Summary { key: key(uid), subject: (*subject).into(), date: NOW - i64::from(uid), has_attachments: true, ..Default::default() });
    }
    store.save_folder("a1", "INBOX", &quatrelle_store::FolderState { validity: 1, messages, ..Default::default() }).unwrap();
}

fn two() -> Vec<(&'static str, Option<String>)> {
    vec![
        ("Lease", Some(mail("Lease", &[("terms.txt", "The tenant pays the deposit"), ("rent.csv", "march;840")]))),
        ("Trip", Some(mail("Trip", &[("plan.txt", "A pineapple, then the ferry")]))),
        ("Later", None),
    ]
}

/// A session of the window's, its lanes played by the test.
fn window(store: &Store) -> Session {
    let mut s = Session::open(Some(store.clone()), quatrelle_model::dates::Clock::new(NOW, 0));
    s.defer_index_reading(true);
    s.prefs.search_in_files = true;
    s
}

/// The lane's turn, nobody having been at the window for a while.
fn away(s: &mut Session) -> bool {
    s.clock.now += 10;
    let work = s.take_files_work(FILES_AFTER_IDLE);
    let any = work.is_some();
    if let Some(w) = work {
        w.run();
    }
    s.take_files_work(0);
    any
}

fn settle(s: &mut Session) -> Vec<String> {
    for _ in 0..100 {
        if let Some(work) = s.take_index_work() {
            work.run();
        }
        if !s.search_pending {
            return s.list.iter().map(|m| m.subject.clone()).collect();
        }
        s.run("search.more", &json!({"index": 100})).unwrap();
    }
    panic!("the search never ends");
}

fn find(s: &mut Session, q: &str) -> Vec<String> {
    s.run("search.run", &json!({"query": q, "index": 100})).unwrap();
    settle(s)
}

/// The file and the words shown for the only message found.
fn shown(s: &mut Session) -> Option<(String, String)> {
    let list = s.list.clone();
    // Looked for on the lane, someone being there or not.
    while s.find_excerpts(&list) {
        s.take_files_work(0).expect("the lane is asked").run();
        s.take_files_work(0);
    }
    let e = s.excerpt_of(&list.first()?.key)?;
    Some((e.file.clone(), e.text.clone()))
}

const NONE: [&str; 0] = [];

#[test]
fn what_the_files_say_is_found_once_nobody_is_at_the_window() {
    let store = mailbox("inside", &two());
    let mut s = window(&store);
    // The search first: the files join the one on screen as they're read.
    assert_eq!(find(&mut s, "deposit"), NONE);
    // Someone is there: what there is to read is counted, for the search to say so.
    s.take_files_work(FILES_AFTER_IDLE - 1).unwrap().run();
    assert!(s.take_files_work(FILES_AFTER_IDLE - 1).is_none() && store.files_read("a1", "INBOX").is_empty());
    assert!(away(&mut s));
    assert!(s.search_pending);
    assert_eq!(settle(&mut s), ["Lease"]);
    assert_eq!(shown(&mut s), Some(("terms.txt".into(), "The tenant pays the deposit".into())));
    for (q, found) in [
        ("infile:pineapple", vec!["Trip"]),
        ("infile:attached", vec![]),
        ("attached", vec!["Lease", "Trip"]),
        ("attachment:deposit", vec![]),
        ("attachment:terms", vec!["Lease"]),
        ("lease deposit", vec!["Lease"]),
        ("\"pays the deposit\"", vec!["Lease"]),
        ("infile:\"deposit march\"", vec![]),
        ("attached -deposit", vec!["Trip"]),
        ("infile:pineapple OR infile:march", vec!["Lease", "Trip"]),
        ("body:deposit", vec![]),
    ] {
        assert_eq!(find(&mut s, q), found, "{q}");
    }
    find(&mut s, "lease");
    assert_eq!(shown(&mut s), None, "the message says it itself");
    find(&mut s, "attached tenant");
    let read = store.reads();
    assert_eq!(shown(&mut s).unwrap().1, "The tenant pays the deposit", "the word its text lacks");
    find(&mut s, "attached lease");
    assert_eq!(shown(&mut s), None, "in its text");
    assert_eq!(store.reads(), read, "told by the index, its source not read");
    // The message come since is read when nobody is there again, the others not twice.
    assert!(!away(&mut s), "nothing new");
    let mut more = two();
    more[2].1 = Some(mail("Later", &[("l.txt", "cinnamon")]));
    list(&store, &more);
    let read = store.reads();
    s.clock.now += 1000;
    assert!(away(&mut s));
    assert_eq!(store.reads(), read + 3, "(written again, all three)");
    assert_eq!(find(&mut s, "cinnamon"), ["Later"]);
    // The next run (once the message come since has its own words kept) finds them with no
    // message read, and no file.
    find(&mut window(&store), "later");
    let mut s = window(&store);
    let read = store.reads();
    assert_eq!(find(&mut s, "cinnamon"), ["Later"]);
    assert_eq!(store.reads(), read);
    // So does the command line, which reads no file by itself.
    let mut s = Session::open(Some(store.clone()), quatrelle_model::dates::Clock::new(NOW, 0));
    s.prefs.search_in_files = true;
    assert!(s.take_files_work(1_000).is_none());
    s.run("search.run", &json!({"query": "infile:cinnamon"})).unwrap();
    assert_eq!(s.list.len(), 1);
    // An agent doesn't: it can't open the files, nor guess what they say word by word.
    for q in ["infile:cinnamon", "cinnamon", "\"cinnamon\""] {
        let r = s.agent_read("search_mail", &json!({"query": q})).unwrap();
        assert_eq!(r["messages"].as_array().unwrap().len(), 0, "{q}");
    }
    done(s);
}

/// Someone comes back: the work ends with the step it's at, and goes on from there the next time.
#[test]
fn someone_back_stops_the_reading_and_it_goes_on_later() {
    let store = mailbox("inside-back", &two());
    let mut s = window(&store);
    s.clock.now += 10;
    let work = s.take_files_work(FILES_AFTER_IDLE).unwrap();
    assert!(s.files_being_read() && s.take_files_work(FILES_AFTER_IDLE).is_none(), "one at a time");
    assert!(s.take_files_work(0).is_none());
    assert!(work.cancelled().load(std::sync::atomic::Ordering::Relaxed));
    let read = store.reads();
    work.run();
    assert_eq!((store.reads(), store.files_read("a1", "INBOX").len()), (read, 0), "nothing was read");
    // Stopped with a text kept and its words not written: added without reading the message.
    store.save_files_text(&key(1), &quatrelle_store::KeptFiles { rule: quatrelle_mime::FILES_RULE, files: vec![] }).unwrap();
    assert!(away(&mut s));
    assert_eq!(store.reads(), read + 1, "the other one alone");
    assert_eq!(find(&mut s, "pineapple"), ["Trip"]);
    done(s);
}

/// A message deleted: what its files said goes with it, its words at the next pass, and it isn't
/// found meanwhile.
#[test]
fn what_goes_takes_its_files_words_along() {
    let store = mailbox("inside-gone", &two());
    let mut s = window(&store);
    assert!(away(&mut s));
    assert_eq!(store.files_read("a1", "INBOX").len(), 2);
    let mut left = two();
    left[0].1 = None;
    store.remove_body(&key(1));
    assert_eq!(store.files_read("a1", "INBOX"), [(1, 2)].into());
    let st = store.load_folder("a1", "INBOX").unwrap();
    let messages = st.messages.iter().filter(|m| m.key.uid != 1).cloned().collect();
    store.save_folder("a1", "INBOX", &quatrelle_store::FolderState { messages, ..st }).unwrap();
    let mut s = window(&store);
    assert_eq!(find(&mut s, "deposit"), NONE);
    s.clock.now += 3600;
    let words = |store: &Store| String::from_utf8_lossy(&store.load_files_index("a1", "INBOX").unwrap_or_default()).into_owned();
    assert!(words(&store).contains("deposit"));
    assert!(away(&mut s));
    assert!(!words(&store).contains("deposit") && words(&store).contains("pineapple"));
    done(s);
}

/// An account removed with the work on its way: nothing of it comes back.
#[test]
fn an_account_removed_as_its_files_are_read_leaves_nothing() {
    let store = mailbox("inside-removed", &two());
    let mut s = window(&store);
    s.clock.now += 10;
    let work = s.take_files_work(FILES_AFTER_IDLE).unwrap();
    let raw = store.read_body(&key(2)).unwrap();
    store.delete_account("a1").unwrap();
    // (Its source there all the same, as one read just before would be.)
    store.write_body(&key(2), &raw).unwrap();
    let st = quatrelle_store::FolderState {
        validity: 1,
        messages: vec![Summary { key: key(2), has_attachments: true, ..Default::default() }],
        ..Default::default()
    };
    store.save_folder("a1", "INBOX", &st).unwrap();
    work.run();
    assert_eq!((store.files_read("a1", "INBOX").len(), store.files_index_size("a1", "INBOX")), (0, 0));
    done(s);
}

/// Turned off: nothing is found in the files any more, what was read of them goes, and none is
/// read.
#[test]
fn turned_off_what_was_read_goes() {
    let store = mailbox("inside-off", &two());
    let mut s = window(&store);
    assert!(away(&mut s));
    assert_eq!(find(&mut s, "deposit"), ["Lease"]);
    assert!(s.files_kept_size().unwrap() > 0);
    let r = s.run("search.files", &json!({"on": false})).unwrap();
    assert_eq!(r["on"], false);
    assert_eq!(settle(&mut s), NONE, "gone from the search on screen at once");
    assert_eq!(find(&mut s, "infile:deposit"), NONE);
    s.take_files_work(0).expect("let go of with someone there too").run();
    assert_eq!((store.files_index_size("a1", "INBOX"), store.files_read("a1", "INBOX").len()), (0, 0));
    s.take_files_work(0);
    assert_eq!(s.files_kept_size(), Some(0));
    assert!(!away(&mut s), "and nothing is read");
    // Left behind by a run that closed too soon: gone at the next one.
    store.save_files_index("a1", "INBOX", b"left").unwrap();
    let mut again = window(&store);
    again.prefs = s.prefs.clone();
    assert_eq!(find(&mut again, "deposit"), NONE);
    assert!(away(&mut again));
    assert_eq!(store.files_index_size("a1", "INBOX"), 0);
    // On again: read again.
    s.run("search.files", &json!({"on": true})).unwrap();
    assert!(away(&mut s));
    assert_eq!(find(&mut s, "deposit"), ["Lease"]);
    done(s);
}

/// The app stopped with no end as it read a message: that one is read alone the next time, given
/// up if it stops it again, and the others are read.
#[test]
fn a_message_that_stops_the_app_is_given_up() {
    const NOTE: &str = "files-reading.json";
    let store = mailbox("inside-stops", &two());
    let note = |tries: u8, messages: &[(u32, u32)]| {
        store.save_account_doc("a1", NOTE, &json!({"folder": "INBOX", "messages": messages, "tries": tries})).unwrap()
    };
    let left = |store: &Store| store.load_account_doc::<serde_json::Value>("a1", NOTE).unwrap();
    // It was among many: all are read, and nothing is left to tell.
    note(0, &[(1, 1), (1, 2)]);
    assert!(away(&mut window(&store)));
    assert_eq!(store.files_read("a1", "INBOX").len(), 2);
    assert!(left(&store).is_null());
    // Alone: the second time.
    store.forget_files("a1", "INBOX").unwrap();
    note(1, &[(1, 1)]);
    let mut s = window(&store);
    assert!(away(&mut s));
    assert_eq!(store.load_files_text(&key(1)).unwrap().files, []);
    assert_eq!((find(&mut s, "deposit"), find(&mut s, "pineapple")), (vec![], vec!["Trip".to_string()]));
    done(s);
}

/// A message enciphered (S/MIME, PGP) is in the mail as it came: nothing of it is read.
#[test]
fn an_enciphered_message_isnt_read() {
    let smime = "From: ana@studio.example\r\nMIME-Version: 1.0\r\nContent-Type: application/pkcs7-mime; smime-type=enveloped-data; name=smime.p7m\r\nContent-Disposition: attachment; filename=smime.p7m\r\n\r\n{\\rtf1 hidden}\r\n";
    let pgp = "From: ana@studio.example\r\nMIME-Version: 1.0\r\nContent-Type: multipart/encrypted; protocol=\"application/pgp-encrypted\"; boundary=b\r\n\r\n--b\r\nContent-Type: application/pgp-encrypted\r\n\r\nVersion: 1\r\n\r\n--b\r\nContent-Type: application/octet-stream; name=encrypted.asc\r\n\r\n-----BEGIN PGP MESSAGE-----\r\n\r\nhidden\r\n-----END PGP MESSAGE-----\r\n--b--\r\n";
    let store = mailbox(
        "inside-secret",
        &[
            ("S", Some(smime.into())),
            ("P", Some(pgp.into())),
            ("Key", Some(mail("Key", &[("message.txt", "-----BEGIN PGP MESSAGE-----\r\n\r\nhidden")]))),
        ],
    );
    let mut s = window(&store);
    assert!(away(&mut s));
    assert_eq!(store.files_read("a1", "INBOX").len(), 3);
    for uid in 1..=3 {
        assert_eq!(store.load_files_text(&key(uid)).unwrap().files, [], "{uid}");
    }
    assert_eq!(find(&mut s, "infile:hidden"), NONE);
    done(s);
}

fn words(store: &Store, folder: &str) -> Vec<u8> {
    store.load_files_index("a1", folder).unwrap_or_default()
}

/// Off until it's turned on, and said so in the settings either way: a version that doesn't know
/// it leaves it off.
#[test]
fn it_is_off_until_turned_on() {
    let store = mailbox("inside-first", &two());
    let mut s = Session::open(Some(store.clone()), quatrelle_model::dates::Clock::new(NOW, 0));
    s.defer_index_reading(true);
    assert!(!s.prefs.search_in_files);
    away(&mut s);
    assert_eq!(store.files_read("a1", "INBOX").len(), 0);
    for on in [false, true] {
        s.prefs.search_in_files = on;
        assert_eq!(serde_json::to_value(&s.prefs).unwrap()["searchInFiles"], on);
    }
    done(s);
}

/// Junk Email is never read, nor what is inside it; what was read of a folder that became it, or
/// that the search left, goes.
#[test]
fn junk_is_never_read() {
    let store = mailbox("inside-junk", &two());
    let folder = |path: &str, role: FolderRole| Folder {
        account: "a1".into(),
        path: path.into(),
        role,
        delimiter: Some('/'),
        selectable: true,
        ..Default::default()
    };
    let mut folders = vec![
        folder("INBOX", FolderRole::Inbox),
        folder("Spam", FolderRole::Junk),
        folder("Spam/Old", FolderRole::Other),
        folder("Trips", FolderRole::Other),
    ];
    store.save_folders("a1", &folders).unwrap();
    for f in ["Spam", "Spam/Old", "Trips"] {
        let k = MessageKey { folder: f.into(), ..key(1) };
        store.write_body(&k, mail("Offer", &[("o.txt", "a prize")]).as_bytes()).unwrap();
        let m = Summary { key: k, subject: f.into(), date: NOW - 9, has_attachments: true, ..Default::default() };
        store.save_folder("a1", f, &quatrelle_store::FolderState { validity: 1, messages: vec![m], ..Default::default() }).unwrap();
    }
    let read = |f: &str| store.files_read("a1", f).len();
    let mut s = window(&store);
    away(&mut s);
    assert_eq!((read("INBOX"), read("Trips"), read("Spam"), read("Spam/Old")), (2, 1, 0, 0));
    assert_eq!(find(&mut s, "prize"), ["Trips"]);
    assert!(s.files_kept_size().is_some_and(|n| n > 0), "measured without them");
    folders[3].archive = true;
    folders[0].role = FolderRole::Junk;
    store.save_folders("a1", &folders).unwrap();
    let mut s = window(&store);
    away(&mut s);
    assert_eq!((read("INBOX"), read("Trips")), (0, 0));
    done(s);
}

/// A message come: found, and the folder's words not written again for it alone before an hour. A
/// start with nothing new reads nothing over, and still finds it.
#[test]
fn the_words_arent_written_again_for_each_message() {
    let mut mails = two();
    let store = mailbox("inside-few", &mails[..2]);
    let mut s = window(&store);
    away(&mut s);
    let first = words(&store, "INBOX");
    assert!(!first.is_empty());
    mails[2].1 = Some(mail("Later", &[("l.txt", "cinnamon")]));
    store.write_body(&key(3), mails[2].1.as_ref().unwrap().as_bytes()).unwrap();
    let mut st = store.load_folder("a1", "INBOX").unwrap();
    st.messages.push(Summary { key: key(3), subject: "Later".into(), date: NOW, has_attachments: true, ..Default::default() });
    store.save_folder("a1", "INBOX", &st).unwrap();
    s.clock.now += 700;
    away(&mut s);
    assert_eq!(store.files_read("a1", "INBOX").len(), 3);
    assert_eq!(words(&store, "INBOX"), first, "not for one message");
    let mut s = window(&store);
    assert_eq!(find(&mut s, "cinnamon"), ["Later"], "in a new run, from its own text");
    assert_eq!(find(&mut s, "deposit"), ["Lease"]);
    s.clock.now += 3700;
    away(&mut s);
    assert_ne!(words(&store, "INBOX"), first, "after an hour");
    done(s);
}

#[test]
fn a_start_reads_no_folder_over() {
    let store = mailbox("inside-start", &two()[..2]);
    away(&mut window(&store));
    // (Damaged on purpose: a pass over the folder would write it again.)
    store.save_files_index("a1", "INBOX", b"damaged").unwrap();
    let mut s = window(&store);
    away(&mut s);
    assert_eq!(words(&store, "INBOX"), b"damaged", "nothing changed: it isn't looked at");
    // A search that can't read it has it done again.
    find(&mut s, "deposit");
    let mut s = window(&store);
    away(&mut s);
    assert_eq!(find(&mut s, "deposit"), ["Lease"]);
    done(s);
}

/// No more than three thousand words of a message, and no number.
#[test]
fn so_many_words_of_a_message_are_kept() {
    let letters = |n: usize| (0..4).map(|i| char::from(b'a' + u8::try_from(n / 26usize.pow(i) % 26).unwrap())).collect::<String>();
    let long: String = (0..3500).map(|n| format!("{}\r\n", letters(n))).collect();
    let store =
        mailbox("inside-long", &[("Long", Some(mail("Long", &[("l.txt", &long)]))), ("Bill", Some(mail("Bill", &[("b.txt", "total 1240 due")])))]);
    let mut s = window(&store);
    away(&mut s);
    let ix = quatrelle_model::search::FolderIndex::from_bytes("a1", "INBOX", &words(&store, "INBOX")).unwrap().index;
    assert!((3000..3003).contains(&ix.words()), "{}", ix.words());
    assert_eq!((ix.prefix("total").len(), ix.prefix("1240").len()), (1, 0));
    assert_eq!(find(&mut s, "\"total 1240\""), ["Bill"], "a phrase is read in the file");
    done(s);
}
