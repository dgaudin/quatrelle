// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Tests of a search by files' names over Microsoft Graph: the fake server finds what's in the
//! files too, and what it finds is listed by the names alone.

use super::*;
use crate::fakes::fake_graph::{Data, Server, TOKEN, serve};
use crate::sync::word_query;

fn mail(subject: &str, text: &str, file: Option<(&str, &str)>) -> Vec<u8> {
    let head = format!("From: Ana <ana@studio.example>\r\nTo: me@contoso.example\r\nSubject: {subject}\r\nMIME-Version: 1.0\r\n");
    match file {
        None => format!("{head}\r\n{text}\r\n").into_bytes(),
        Some((name, holds)) => format!(
            "{head}Content-Type: multipart/mixed; boundary=b\r\n\r\n--b\r\nContent-Type: text/plain\r\n\r\n{text}\r\n--b\r\n\
             Content-Type: application/pdf\r\nContent-Disposition: attachment; filename=\"{name}\"\r\n\r\n{holds}\r\n--b--\r\n"
        )
        .into_bytes(),
    }
}

/// An account whose Inbox keeps one message (`recent`), the rest only on the server.
fn connected(d: Data, name: &str) -> (Server, Client, State, Store) {
    let server = serve(d);
    let store = crate::fake::tests_store(name);
    let c = Client::connect(&server.base, TOKEN).unwrap();
    let mut st = State::on_its_own();
    list_folders(&c, &mut st, "a1", &[]).unwrap();
    sync_folder(&c, &mut st, &store, "a1", "INBOX", &SyncOptions { window: 1, prefetch: 0, ..Default::default() }).unwrap();
    (server, c, st, store)
}

/// What a search of the Inbox finds, by subject, and how many files' names were told.
fn find(c: &Client, st: &mut State, store: &Store, q: &str) -> (Vec<String>, usize) {
    let (keys, _, Checked { names, .. }) = super::super::find_on_server(c, st, store, "a1", "INBOX", &word_query(q).unwrap(), 500).unwrap();
    let list = store.load_folder("a1", "INBOX").unwrap();
    let mut found: Vec<String> = keys.iter().filter_map(|k| list.find(k.uid)).map(|m| m.subject.clone()).collect();
    found.sort();
    (found, names.len())
}

/// What the server finds by what a file holds doesn't come into the folder's list; what it finds
/// by its name does. The same where the server doesn't list files with a search.
#[test]
fn what_a_file_holds_is_not_its_name() {
    for refuses in [false, true] {
        let mut d = Data::default();
        d.no_files_with_a_search = refuses;
        let inbox = d.folder("Inbox", None, Some("inbox"));
        d.deliver(&inbox, &mail("Recent", "Hello.", None), true, "2026-10-21T09:00:00Z");
        d.deliver(&inbox, &mail("By its name", "Here.", Some(("report-2026.pdf", "figures"))), true, "2026-10-20T09:03:00Z");
        d.deliver(&inbox, &mail("Only inside", "The budget.", Some(("annex.pdf", "the report"))), true, "2026-10-20T09:02:00Z");
        d.deliver(&inbox, &mail("Budget too", "The budget.", Some(("Report.docx", "figures"))), true, "2026-10-20T09:01:00Z");
        d.deliver(&inbox, &mail("No file", "The budget report.", None), true, "2026-10-20T09:00:00Z");
        let (server, c, mut st, store) = connected(d, &format!("graph-names-{refuses}"));
        server.data.lock().unwrap().calls.clear();
        assert_eq!(find(&c, &mut st, &store, "attachment:report"), (vec!["Budget too".to_string(), "By its name".into()], 3), "refuses {refuses}");
        let listed = store.load_folder("a1", "INBOX").unwrap().messages.len();
        assert_eq!(listed, 3, "the one whose file only holds the word didn't come in");
        assert_eq!(find(&c, &mut st, &store, "attachment:report budget").0, ["Budget too"]);
        assert_eq!(find(&c, &mut st, &store, "budget -attachment:report").0, ["No file", "Only inside"]);
        assert_eq!(find(&c, &mut st, &store, "budget (attachment:nothing OR attachment:annex)").0, ["Only inside"]);
        assert_eq!(find(&c, &mut st, &store, "attachment:figures").0, [""; 0]);
        let tap = crate::fakes::logs::tap(|l| l.contains("quotedback"));
        assert_eq!(find(&c, &mut st, &store, "attachment:quotedback").0, [""; 0]);
        assert_eq!(tap.lines(), [""; 0], "what's searched isn't in the log, though a refusal quotes it");
        let calls = server.data.lock().unwrap().calls.clone();
        assert_eq!(calls.iter().any(|c| c.contains("$batch")), refuses, "asked message by message only when it has to be: {calls:?}");
        let _ = std::fs::remove_dir_all(store.root());
    }
}

/// A message whose source is here and that's in no folder's list (opened, then gone from the list)
/// is found by the names in its source, and comes into the list again; in it, it's the index's to
/// find.
#[test]
fn one_opened_and_in_no_list_is_found_again() {
    let mut d = Data::default();
    let inbox = d.folder("Inbox", None, Some("inbox"));
    d.deliver(&inbox, &mail("Recent", "Hello.", None), true, "2026-10-21T09:00:00Z");
    let raw = mail("By its name", "Here.", Some(("report-2026.pdf", "figures")));
    d.deliver(&inbox, &raw, true, "2026-10-20T09:03:00Z");
    let (_server, c, mut st, store) = connected(d, "graph-names-opened");
    assert_eq!(find(&c, &mut st, &store, "attachment:report").0, ["By its name"]);
    let mut list = store.load_folder("a1", "INBOX").unwrap();
    let key = list.messages.iter().find(|m| m.subject == "By its name").unwrap().key.clone();
    store.write_body(&key, &raw).unwrap();
    assert_eq!(find(&c, &mut st, &store, "attachment:report").0, [""; 0], "in the list, its source here");
    list.messages.retain(|m| m.key != key);
    store.save_folder("a1", "INBOX", &list).unwrap();
    assert_eq!(find(&c, &mut st, &store, "attachment:plan").0, [""; 0]);
    assert_eq!(find(&c, &mut st, &store, "attachment:report"), (vec!["By its name".to_string()], 0), "with nothing told");
    let _ = std::fs::remove_dir_all(store.root());
}

/// Pages of finds that go: the next ones are read, and a search with nothing to find ends.
#[test]
fn a_page_of_false_finds_is_not_the_end() {
    let mut d = Data::default();
    d.page_messages = Some(50);
    let inbox = d.folder("Inbox", None, Some("inbox"));
    d.deliver(&inbox, &mail("The one", "Here.", Some(("report.pdf", "x"))), true, "2020-01-01T09:00:00Z");
    for i in 0..120 {
        let at = format!("2026-10-20T{:02}:{:02}:00Z", i / 60, i % 60);
        d.deliver(&inbox, &mail("Not it", "Here.", Some(("annex.pdf", "report"))), true, &at);
    }
    let (server, c, mut st, store) = connected(d, "graph-names-pages");
    assert_eq!(find(&c, &mut st, &store, "attachment:report"), (vec!["The one".to_string()], 121));
    {
        let mut d = server.data.lock().unwrap();
        for i in 0..1_000 {
            let at = format!("2021-10-20T{:02}:{:02}:00Z", i / 60, i % 60);
            d.deliver(&inbox, &mail("Not it", "Here.", Some(("annex.pdf", "report"))), true, &at);
        }
        d.calls.clear();
    }
    // (The one is older than all of them now.)
    let q = word_query("attachment:report").unwrap();
    let (keys, _, checked) = super::super::find_on_server(&c, &mut st, &store, "a1", "INBOX", &q, 500).unwrap();
    assert!(keys.is_empty() && checked.cut, "and says it stopped before the end");
    assert!(server.data.lock().unwrap().calls.len() <= 5);
    let _ = std::fs::remove_dir_all(store.root());
}

/// A message's files as the index here would name them.
#[test]
fn a_list_of_files_is_named_as_the_index_names_them() {
    let list = json!([
        {"name": "Report 2026.pdf", "contentType": "application/pdf", "isInline": false},
        {"name": "logo.png", "contentType": "image/png", "isInline": true},
        {"name": "scan.pdf", "contentType": "application/pdf", "isInline": true},
        {"name": "smime.p7s", "contentType": "application/pkcs7-signature"},
        {"@odata.type": "#microsoft.graph.itemAttachment", "name": "Lunch"},
        {"name": 7}, null, "x",
    ]);
    assert_eq!(files_named(list.as_array().unwrap()), "Report 2026.pdf\nscan.pdf\nLunch.eml");
}
