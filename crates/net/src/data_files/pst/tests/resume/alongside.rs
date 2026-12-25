// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Tests: an import into an account in use (a POP one gone on with after a stop), whose own mail comes into the
//! same folders meanwhile. All of it stays, with its source, and the file's mail comes in once.

use std::cell::RefCell;

use super::*;

fn own(n: usize) -> Vec<u8> {
    format!("From: a@x.example\r\nSubject: Own {n}\r\nMessage-ID: <own{n}@x.example>\r\n\r\nThis is {n}.\r\n").into_bytes()
}

/// The subjects of a folder, sorted. No number is given twice, and each message has a source, its own.
fn subjects(store: &Store, folder: &str) -> Vec<String> {
    let list = store.load_folder("b1", folder).unwrap().messages;
    let numbers: std::collections::HashSet<u32> = list.iter().map(|m| m.key.uid).collect();
    assert_eq!(numbers.len(), list.len(), "a number given twice in {folder}");
    let mut out: Vec<String> = list
        .into_iter()
        .map(|m| {
            let raw = store.read_body(&m.key).unwrap_or_else(|| panic!("{folder}: {} has no source", m.subject));
            assert_eq!(mime::parse(&raw).unwrap().subject, m.subject, "{folder}: another's source");
            m.subject
        })
        .collect();
    out.sort();
    out
}

fn and(mut subjects: Vec<String>, more: impl IntoIterator<Item = usize>) -> Vec<String> {
    subjects.extend(more.into_iter().map(|n| format!("Own {n}")));
    subjects.sort();
    subjects
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(16))]

    /// Stopped, then gone on with, a message filed in the Inbox by the account itself before some items of each
    /// run and between the two: in every order, with the journal as the stop left it or behind (`late`).
    #[test]
    fn the_accounts_own_mail_stays(stop_after in 0usize..34, filed in proptest::collection::btree_set(0usize..40, 0..6), late: bool) {
        let (file, whole, _) = &*WHOLE;
        let expected = {
            let store = Store::memory();
            run(file, &store, "b1", None, false).unwrap();
            ["INBOX", "INBOX/Projects", "Sent Items"].map(|f| subjects(&store, f))
        };
        let store = Store::memory();
        let own_count = Cell::new(0usize);
        let file_one = |folder: &str| {
            own_count.set(own_count.get() + 1);
            crate::pop::file_locally(&store, "b1", folder, &own(own_count.get()), Default::default(), 5).unwrap();
        };
        let go = |stop_after: usize, resume: bool| {
            let asked = Cell::new(0usize);
            let stop = || {
                if filed.contains(&asked.get()) {
                    file_one("INBOX");
                }
                asked.set(asked.get() + 1);
                asked.get() > stop_after
            };
            import_run(file, &store, "b1", Run { stop: Some(&stop), resume, allow_changed: false }, &mut |_| {}).unwrap()
        };
        go(stop_after, false);
        let early = journal(&store, "b1");
        file_one("INBOX");
        go(3, true);
        if late {
            store.save_account_doc("b1", IMPORT_DOC, &early).unwrap();
        }
        let done = go(usize::MAX, true);
        prop_assert_eq!(done.messages, whole.messages);
        let [inbox, projects, sent] = expected;
        prop_assert_eq!(subjects(&store, "INBOX"), and(inbox, 1..=own_count.get()));
        prop_assert_eq!((subjects(&store, "INBOX/Projects"), subjects(&store, "Sent Items")), (projects, sent));
        let listed = store.load_folder("b1", "INBOX").unwrap();
        let counted = done.folders.iter().find(|f| f.path == "INBOX").map(|f| (f.unread, f.total));
        prop_assert_eq!(counted, Some((listed.unread(), listed.messages.len() as u32)));
    }
}

/// In a folder kept in pages, a message filed while each page is read; one of the import's, moved out of the folder
/// meanwhile, doesn't come back in it. A folder made during the import, and those the account had, are listed.
#[test]
fn mail_filed_while_pages_come_in_stays() {
    let n = PAGE_MESSAGES + 600;
    let (dir, pst) = data_file("alongside-pages", n);
    let store = Store::memory();
    crate::pop::folders(&store, "b1").unwrap();
    let old = crate::pop::file_locally(&store, "b1", "INBOX", &own(1), Default::default(), 5).unwrap();
    let moved = RefCell::new(None);
    let asked = Cell::new(0usize);
    let stop = || {
        asked.set(asked.get() + 1);
        match asked.get() {
            10 => drop(crate::pop::file_locally(&store, "b1", "INBOX", &own(2), Default::default(), 5).unwrap()),
            at if at == PAGE_MESSAGES + 100 => {
                // The first page is out: one of its messages moves, by the account's own hand.
                let first =
                    store.load_folder("b1", "INBOX").unwrap().messages.into_iter().find(|m| m.key != old && !m.subject.starts_with("Own")).unwrap();
                let lists = quatrelle_store::lists("b1");
                let _turn = lists.hold();
                crate::pop::move_locally(&store, "b1", std::slice::from_ref(&first.key), "Deleted Items").unwrap();
                store.apply_op("b1", &quatrelle_model::Op::CreateFolder { path: "Clients".into() }).unwrap();
                *moved.borrow_mut() = Some(first.message_id);
            }
            at if at == PAGE_MESSAGES + 200 => {
                drop(crate::pop::file_locally(&store, "b1", "INBOX", &own(3), Default::default(), 5).unwrap());
            }
            _ => {}
        }
        false
    };
    let done = import_run(&pst, &store, "b1", Run { stop: Some(&stop), resume: false, allow_changed: false }, &mut |_| {}).unwrap();
    assert_eq!((done.messages, done.skipped), (n, 0));
    let inbox = subjects(&store, "INBOX");
    assert_eq!(inbox.iter().filter(|s| s.starts_with("Own")).count(), 3, "the account's own stay");
    assert_eq!(inbox.len(), n + 2, "all of the file's but the one moved");
    let moved = moved.borrow().clone().unwrap();
    assert!(!store.load_folder("b1", "INBOX").unwrap().messages.iter().any(|m| m.message_id == moved), "moved, it isn't back");
    assert_eq!(subjects(&store, "Deleted Items").len(), 1);
    let folders: Vec<String> = store.load_folders("b1").unwrap().into_iter().map(|f| f.path).collect();
    assert!(["INBOX", "Drafts", "Sent Items", "Deleted Items", "Clients"].iter().all(|p| folders.iter().any(|f| f == p)), "{folders:?}");
    assert_eq!(done.folders, store.load_folders("b1").unwrap());
    let _ = std::fs::remove_dir_all(&dir);
}

/// Folders made and renamed in the account while an import goes on: the list has them so at its end, not as the
/// import had them.
#[test]
fn folders_made_and_renamed_while_an_import_goes_on_stay_so() {
    let (file, ..) = &*WHOLE;
    let store = Store::memory();
    run(file, &store, "b1", Some(MAIL), false).unwrap();
    let paths = |store: &Store| store.load_folders("b1").unwrap().into_iter().map(|f| f.path).collect::<Vec<_>>();
    assert!(paths(&store).contains(&"INBOX/Projects".to_string()));
    let asked = Cell::new(0);
    let stop = || {
        asked.set(asked.get() + 1);
        if asked.get() == 1 {
            let lists = quatrelle_store::lists("b1");
            let _turn = lists.hold();
            store.apply_op("b1", &quatrelle_model::Op::RenameFolder { from: "INBOX/Projects".into(), to: "INBOX/Works".into() }).unwrap();
            store.apply_op("b1", &quatrelle_model::Op::CreateFolder { path: "Clients".into() }).unwrap();
        }
        false
    };
    let done = import_run(file, &store, "b1", Run { stop: Some(&stop), resume: true, allow_changed: false }, &mut |_| {}).unwrap();
    let now = paths(&store);
    assert!(["INBOX", "INBOX/Works", "Clients", "Sent Items"].iter().all(|p| now.iter().any(|f| f == p)), "{now:?}");
    assert!(!now.contains(&"INBOX/Projects".to_string()), "renamed, it isn't back empty: {now:?}");
    assert_eq!(done.folders, store.load_folders("b1").unwrap(), "as told to the window");
    assert_eq!(subjects(&store, "INBOX/Works").len(), 7);
}

/// The account's folder list is read and written at its turn: another writer under way isn't written over, nor
/// does it write over the import's.
#[test]
fn the_folder_list_is_written_at_the_accounts_turn() {
    use super::super::super::out::Out;
    let store = Store::memory();
    let account = "folders-at-their-turn";
    crate::pop::folders(&store, account).unwrap();
    let mut progress = |_| {};
    let mut out = Out::new(&store, account, &mut progress);
    let plans = out.add_folder(None, "Plans");
    out.save_folder(&plans, true);
    let (held, holding) = std::sync::mpsc::channel();
    let other = std::thread::spawn({
        let store = store.clone();
        move || {
            let lists = quatrelle_store::lists(account);
            let _turn = lists.hold();
            let mut list = store.load_folders(account).unwrap();
            held.send(()).unwrap();
            std::thread::sleep(std::time::Duration::from_millis(300));
            list.push(Folder { account: account.into(), path: "Clients".into(), selectable: true, ..Default::default() });
            store.save_folders(account, &list).unwrap();
        }
    });
    holding.recv().unwrap();
    let done = out.finish();
    other.join().unwrap();
    let paths: Vec<String> = store.load_folders(account).unwrap().into_iter().map(|f| f.path).collect();
    assert!(paths.iter().any(|p| p == "Plans") && paths.iter().any(|p| p == "Clients"), "{paths:?}");
    assert_eq!(done.folders.len(), paths.len());
}

/// Messages listed and not noted (a cut before the journal was written), then an import gone on with and stopped
/// before it came to all of them: they are known still the next time, and none comes in twice.
#[test]
fn a_stop_soon_after_a_cut_brings_nothing_in_twice() {
    let (file, whole, _) = &*WHOLE;
    for (noted, listed, then) in [(3, 3, 1), (0, 9, 4), (5, 6, 0), (13, 4, 2)] {
        let store = Store::memory();
        run(file, &store, "b1", Some(noted), false).unwrap();
        let early = journal(&store, "b1");
        run(file, &store, "b1", Some(listed), true).unwrap();
        store.save_account_doc("b1", IMPORT_DOC, &early).unwrap();
        // One of the account's own, that nothing in the file is: it doesn't hold the journal back for good.
        crate::pop::file_locally(&store, "b1", "INBOX", &own(1), Default::default(), 5).unwrap();
        run(file, &store, "b1", Some(then), true).unwrap();
        let done = run(file, &store, "b1", None, true).unwrap();
        assert_eq!((done.messages, done.skipped), (whole.messages, 0), "{noted}, {listed}, {then}");
        let count = |folder| subjects(&store, folder).len();
        assert_eq!([count("INBOX"), count("INBOX/Projects"), count("Sent Items")], [13, 7, 5], "{noted}, {listed}, {then}");
    }
}

/// Marked unread in a big folder while an import goes on there: the mark is beside the list's pages, which stay as
/// the import wrote them, and the folder's count of unread mail has it.
#[test]
fn marks_made_while_an_import_goes_on_are_counted() {
    let (dir, pst) = data_file("alongside-marks", PAGE_MESSAGES + 20);
    let store = Store::memory();
    let asked = Cell::new(0);
    let stop = || {
        asked.set(asked.get() + 1);
        if asked.get() == PAGE_MESSAGES + 10 {
            let keys = store.load_folder("b1", "INBOX").unwrap().messages.into_iter().take(3).map(|m| m.key).collect();
            let op = quatrelle_model::Op::SetFlag { keys, flag: quatrelle_model::Flag::Seen, on: false, all: false };
            store.apply_op("b1", &op).unwrap();
        }
        false
    };
    let done = import_run(&pst, &store, "b1", Run { stop: Some(&stop), resume: false, allow_changed: false }, &mut |_| {}).unwrap();
    let unread = done.folders.iter().find(|f| f.path == "INBOX").unwrap().unread;
    assert_eq!((unread, store.load_folder("b1", "INBOX").unwrap().unread()), (3, 3));
    let _ = std::fs::remove_dir_all(&dir);
}
