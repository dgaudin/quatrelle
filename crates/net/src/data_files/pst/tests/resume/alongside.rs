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
