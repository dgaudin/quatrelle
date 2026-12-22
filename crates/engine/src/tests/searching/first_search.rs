// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Engine tests: what the list holds from the moment a search is asked to its end, and the same
//! search made twice. Nothing in it but what answers: not the older mail read on the server for
//! the folder on view, not what an earlier search found, not what a kept index no longer says.

use quatrelle_model::{AccountConfig, Folder, FolderRole, MessageKey, Summary};

use super::*;

const Q: &str = "attachment:report";
const DAY: i64 = 86_400;

fn folder(account: &str, path: &str, role: FolderRole, total: u32) -> Folder {
    Folder { account: account.into(), path: path.into(), delimiter: Some('/'), role, selectable: true, total, ..Default::default() }
}

fn message(account: &str, folder: &str, uid: u32, subject: &str) -> Summary {
    let key = MessageKey { account: account.into(), folder: folder.into(), validity: 1, uid };
    Summary { key, subject: subject.into(), date: NOW - i64::from(uid) * DAY, received: NOW - i64::from(uid) * DAY, ..Default::default() }
}

/// A message's source, with a file of that name (or none).
fn source(subject: &str, text: &str, file: Option<&str>) -> Vec<u8> {
    let head = format!("From: Ana <ana@studio.example>\r\nTo: riley@contoso.example\r\nSubject: {subject}\r\nMIME-Version: 1.0\r\n");
    match file {
        None => format!("{head}\r\n{text}\r\n").into_bytes(),
        Some(name) => format!(
            "{head}Content-Type: multipart/mixed; boundary=b\r\n\r\n--b\r\nContent-Type: text/plain\r\n\r\n{text}\r\n--b\r\n\
             Content-Type: application/pdf\r\nContent-Disposition: attachment; filename=\"{name}\"\r\nContent-Transfer-Encoding: base64\r\n\r\nAAAA\r\n--b--\r\n"
        )
        .into_bytes(),
    }
}

/// An Exchange account whose Inbox keeps four messages: one with the file looked for, one with
/// another file and the word in its text, one that only says the word, one not downloaded.
fn exchange(name: &str) -> (Session, Store, String) {
    let store = temp(name);
    let mut s = Session::open(Some(store.clone()), quatrelle_model::dates::Clock::new(NOW, 0));
    let config = AccountConfig {
        email: "riley@contoso.example".into(),
        username: "riley".into(),
        ews: Some("https://mail.contoso.example/EWS/Exchange.asmx".into()),
        ..Default::default()
    };
    let id = s.add_account(config, Some("pw".into())).unwrap();
    let mut messages: Vec<Summary> = [(1, "Figures"), (2, "The report, at last"), (3, "Report on Monday"), (4, "Report not here")]
        .iter()
        .map(|(uid, subject)| message(&id, "INBOX", *uid, subject))
        .collect();
    for m in messages.iter_mut().take(2) {
        m.has_attachments = true;
    }
    for (m, (text, file)) in messages.iter().zip([("Here.", Some("report-2026.pdf")), ("The report.", Some("annex.pdf")), ("The report.", None)]) {
        store.write_body(&m.key, &source(&m.subject, text, file)).unwrap();
    }
    store.save_folder(&id, "INBOX", &quatrelle_store::FolderState { validity: 1, messages, ..Default::default() }).unwrap();
    let folders = vec![folder(&id, "INBOX", FolderRole::Inbox, 9), folder(&id, "Projects", FolderRole::Other, 9)];
    store.save_folders(&id, &folders).unwrap();
    s.apply(Event::Folders { account: id.clone(), folders });
    s.apply(Event::FolderChanged { account: id.clone(), folder: "INBOX".into() });
    s.run("folder.open", &json!({"account": id, "folder": "INBOX"})).unwrap();
    s.take_jobs();
    (s, store, id)
}

fn listed(s: &Session) -> Vec<String> {
    s.list.iter().map(|m| m.subject.clone()).collect()
}

/// How many times a server is asked for a search in what was queued.
fn asked(s: &mut Session) -> usize {
    s.take_jobs().iter().filter(|j| matches!(j, Job::Search { .. })).count()
}

/// Older mail read on the server for the folder on view (Show more) is the folder's, not a
/// search's: a search there lists what answers it alone, and the folder has it again after.
#[test]
fn the_older_mail_read_on_the_server_is_no_answer_to_a_search() {
    let (mut s, _store, id) = exchange("first-search-older");
    let older = vec![message(&id, "INBOX", 40, "Lunch, long ago"), message(&id, "INBOX", 41, "Holiday, long ago")];
    s.apply(Event::Older { account: id.clone(), folder: "INBOX".into(), items: older, more: true, error: None });
    assert_eq!(s.list.len(), 6, "the folder's own, then the older ones");
    for (q, want) in [(Q, vec!["Figures"]), ("holiday", vec!["Holiday, long ago"]), ("nowhere", vec![])] {
        s.run("search.run", &json!({"query": q})).unwrap();
        assert_eq!(listed(&s), want, "{q}");
    }
    s.run("search.clear", &json!({})).unwrap();
    assert_eq!(s.list.len(), 6, "the folder as it was");
    done(s);
}

/// The same search made again, its box cleared or its folder left meanwhile, gives the same
/// list: the server is asked again rather than what it found being lost.
#[test]
fn the_same_search_made_twice_lists_the_same() {
    let (mut s, _store, id) = exchange("first-search-twice");
    let q = "harbour";
    let found = |s: &mut Session| {
        let m = Summary { subject: "Harbour in 2019".into(), ..message(&id, "INBOX", 50, "") };
        s.apply(Event::Found { account: id.clone(), query: q.into(), items: vec![m], error: None });
    };
    s.run("search.run", &json!({"query": q})).unwrap();
    assert_eq!(asked(&mut s), 1);
    found(&mut s);
    assert_eq!(listed(&s), ["Harbour in 2019"]);
    s.run("search.clear", &json!({})).unwrap();
    s.run("search.run", &json!({"query": q})).unwrap();
    assert_eq!(asked(&mut s), 1, "asked again after the box was cleared");
    found(&mut s);
    assert_eq!(listed(&s), ["Harbour in 2019"]);
    s.run("folder.open", &json!({"account": id, "folder": "INBOX"})).unwrap();
    s.run("search.run", &json!({"query": q})).unwrap();
    assert_eq!(asked(&mut s), 1, "and after its folder was opened again");
    // Carried on a slice at a time, it's asked once.
    s.run("search.more", &json!({"index": 1})).unwrap();
    assert_eq!(asked(&mut s), 0);
    done(s);
}

/// What an Exchange server gives for a file's name isn't an answer by itself (its index reads
/// what's in the files too): a message with no file, found by it, is in neither of two searches.
#[test]
fn what_exchange_gives_for_a_files_name_is_checked() {
    let (mut s, _store, id) = exchange("first-search-trust");
    for time in ["first", "second"] {
        s.run("search.run", &json!({"query": Q})).unwrap();
        let bare = message(&id, "INBOX", 70, "No file at all");
        s.apply(Event::Found { account: id.clone(), query: Q.into(), items: vec![bare], error: None });
        assert_eq!(listed(&s), ["Figures"], "the {time} time");
        s.run("search.clear", &json!({})).unwrap();
    }
    done(s);
}

/// What a server found for the search before, or for the same words in more folders, isn't
/// listed for this one, whenever it comes.
#[test]
fn an_answer_to_the_search_before_is_not_this_ones() {
    let (mut s, _store, id) = exchange("first-search-late");
    let elsewhere = message(&id, "Projects", 60, "Report in a project");
    s.run("search.run", &json!({"query": "report", "scope": "mailbox"})).unwrap();
    s.run("search.run", &json!({"query": Q})).unwrap();
    s.apply(Event::Found { account: id.clone(), query: "report".into(), items: vec![elsewhere.clone()], error: None });
    assert_eq!(listed(&s), ["Figures"], "the answer to `report`, come late");
    // Nor does it take the place of what was found for this one.
    s.run("search.run", &json!({"query": "harbour", "scope": "mailbox"})).unwrap();
    let harbour = message(&id, "Projects", 61, "The harbour");
    s.apply(Event::Found { account: id.clone(), query: "harbour".into(), items: vec![harbour], error: None });
    s.apply(Event::Found { account: id.clone(), query: "report".into(), items: vec![elsewhere.clone()], error: None });
    s.refresh_list();
    assert_eq!(listed(&s), ["The harbour"], "what was found for this one stays");
    s.run("search.run", &json!({"query": "report", "scope": "current"})).unwrap();
    s.apply(Event::Found { account: id.clone(), query: "report".into(), items: vec![elsewhere.clone()], error: None });
    assert!(!listed(&s).contains(&"Report in a project".to_string()), "another folder's, the search being the Inbox's: {:?}", listed(&s));
    done(s);
}

/// From the paste to the end of the scan, a slice at a time, the list never holds a message
/// without the file looked for; nor over an index kept by an earlier version whose messages all
/// "have" the word, taken back whole, or less what went and what came since.
#[test]
fn nothing_else_is_listed_while_the_index_is_read() {
    let (mut s, store, id) = exchange("first-search-kept");
    s.run("search.run", &json!({"query": Q, "index": 1})).unwrap();
    let mut steps = 0;
    while s.search_pending {
        assert!(listed(&s).iter().all(|m| m == "Figures"), "step {steps}: {:?}", listed(&s));
        s.run("search.more", &json!({"index": 1})).unwrap();
        steps += 1;
        assert!(steps < 100, "the search ends");
    }
    assert_eq!(listed(&s), ["Figures"]);
    // The index kept of the folder, every message said to have the word.
    let bytes = store.load_search_index(&id, "INBOX").expect("kept");
    let mut kept = quatrelle_model::search::FolderIndex::from_bytes(&id, "INBOX", &bytes).expect("read back");
    let mut words = quatrelle_model::search::Index::new();
    for d in 0..4 {
        words.add(d, "report annex");
    }
    kept.index = words;
    for changed in [false, true] {
        store.save_search_index(&id, "INBOX", &kept.to_bytes()).unwrap();
        if changed {
            let mut st = store.load_folder(&id, "INBOX").unwrap();
            st.messages.retain(|m| m.key.uid != 3);
            st.messages.push(message(&id, "INBOX", 5, "Report, a new one"));
            store.write_body(&st.messages[3].key, &source("Report, a new one", "The report.", None)).unwrap();
            store.save_folder(&id, "INBOX", &st).unwrap();
        }
        let mut s = Session::open(Some(store.clone()), quatrelle_model::dates::Clock::new(NOW, 0));
        s.run("folder.open", &json!({"account": id, "folder": "INBOX"})).unwrap();
        s.run("search.run", &json!({"query": Q, "index": 1})).unwrap();
        for step in 0..100 {
            assert!(listed(&s).iter().all(|m| m == "Figures"), "changed {changed}, step {step}: {:?}", listed(&s));
            s.run("search.more", &json!({"index": 1})).unwrap();
        }
        assert!(!s.search_pending);
        assert_eq!(listed(&s), ["Figures"], "changed {changed}: each one's own files say");
    }
    done(s);
}
