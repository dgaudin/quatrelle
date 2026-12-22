// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Tests of a search by files' names over EWS: the fake server finds what's in the files too, as
//! Exchange does, and what it finds is listed by the names alone.

use std::sync::Arc;
use std::time::{Duration, Instant};

use quatrelle_model::job::Secret;
use quatrelle_model::{AccountConfig, Event, Job};

use super::*;
use crate::ews::parse;
use crate::fakes::fake_ews::{DOMAIN, Data, Grommunio, PASSWORD, Server, USER, serve};
use crate::sync::word_query;

/// A message with a file of that name holding that text (or no file).
fn mail(subject: &str, text: &str, file: Option<(&str, &str)>) -> Vec<u8> {
    let head = format!(
        "From: Ana <ana@studio.example>\r\nTo: riley@contoso.example\r\nSubject: {subject}\r\nDate: Tue, 20 Oct 2026 09:00:00 +0000\r\nMIME-Version: 1.0\r\n"
    );
    match file {
        None => format!("{head}\r\n{text}\r\n").into_bytes(),
        Some((name, holds)) => format!(
            "{head}Content-Type: multipart/mixed; boundary=b\r\n\r\n--b\r\nContent-Type: text/plain\r\n\r\n{text}\r\n--b\r\n\
             Content-Type: application/pdf\r\nContent-Disposition: attachment; filename=\"{name}\"\r\n\r\n{holds}\r\n--b--\r\n"
        )
        .into_bytes(),
    }
}

/// Five messages in two folders, none of them here: "report" in a file's name (two), in what a
/// file holds (one), in the text alone (one), and nowhere (one).
fn mailbox(grommunio: bool) -> Server {
    let mut d = Data::default();
    if grommunio {
        d.grommunio = Grommunio::all();
    }
    let inbox = d.folder("Inbox", None, Some("inbox"), "IPF.Note");
    let archive = d.folder("Archive", None, None, "IPF.Note");
    d.deliver(&inbox, &mail("By its name", "Here it is.", Some(("report-2026.pdf", "figures"))), true, "2026-10-20T09:05:00Z");
    d.deliver(&inbox, &mail("Only inside", "The budget.", Some(("annex.pdf", "the report"))), true, "2026-10-20T09:04:00Z");
    d.deliver(&archive, &mail("Budget, by its name", "The budget.", Some(("Report.docx", "figures"))), true, "2026-10-20T09:03:00Z");
    d.deliver(&archive, &mail("No file", "The budget report.", None), true, "2026-10-20T09:02:00Z");
    d.deliver(&inbox, &mail("Budget, another file", "Nothing.", Some(("plan.pdf", "figures"))), true, "2026-10-20T09:01:00Z");
    serve(d)
}

fn signed_in(server: &Server) -> (Client, State, Vec<String>) {
    let c = Client::connect(&server.url, &format!("{DOMAIN}\\{USER}"), PASSWORD, "riley@contoso.example").unwrap();
    let mut st = State::on_its_own();
    let folders: Vec<String> = list_folders(&c, &mut st, "a1").unwrap().folders.into_iter().map(|f| f.path).collect();
    (c, st, folders)
}

fn subjects(found: &[Summary]) -> Vec<&str> {
    let mut s: Vec<&str> = found.iter().map(|m| m.subject.as_str()).collect();
    s.sort_unstable();
    s
}

/// The search box's search of every folder: what the server finds by what a file holds isn't an
/// answer; what it finds by its name is, with nothing of it here. In a list, with other words,
/// left out.
#[test]
fn what_a_file_holds_is_not_its_name() {
    let server = mailbox(false);
    let (c, mut st, folders) = signed_in(&server);
    let store = Store::memory();
    // The server's own word for it finds both.
    let raw =
        c.find(st.mailbox("INBOX").unwrap(), &WordQuery { text: "attachment:report".into(), ..Default::default() }, Page { offset: 0, size: 50 });
    assert_eq!(raw.unwrap().found.len(), 2, "the fake server looks inside the files, as Exchange does");
    let account = "names-ews-box";
    let tap = crate::fakes::logs::tap(move |l| l.starts_with(account));
    for (q, want) in [
        ("attachment:report", vec!["Budget, by its name", "By its name"]),
        ("attachment:docx", vec!["Budget, by its name"]),
        ("attachment:\"report-2026\"", vec!["By its name"]),
        ("attachment:report budget", vec!["Budget, by its name"]),
        ("budget -attachment:report", vec!["Budget, another file", "No file", "Only inside"]),
        ("budget attachment:report,plan", vec!["Budget, another file", "Budget, by its name"]),
        ("budget (attachment:nothing OR attachment:plan)", vec!["Budget, another file"]),
        ("attachment:figures", vec![]),
    ] {
        let (found, checked) = super::super::search(&c, &mut st, &store, account, &folders, q, 50).unwrap();
        assert_eq!(subjects(&found), want, "{q}");
        assert!(found.iter().all(|m| checked.names.iter().any(|(k, _)| *k == m.key)), "{q}: the names are told with them");
        assert!(!checked.cut, "{q}: all of it checked");
    }
    let (_, checked) = super::super::search(&c, &mut st, &store, account, &folders, "attachment:report", 50).unwrap();
    let mut told: Vec<&str> = checked.names.iter().map(|(_, n)| n.as_str()).collect();
    told.sort_unstable();
    assert_eq!(told, ["Report.docx", "annex.pdf", "report-2026.pdf"], "those that go too");
    // One line a search, how many and nothing else.
    let lines = tap.lines();
    assert_eq!(lines.len(), 9, "{lines:?}");
    assert!(lines[0].contains("the server found 3 in 1 page(s); 2 kept of 3 checked"), "{lines:?}");
    assert!(!lines.iter().any(|l| ["report", "annex", "budget", "plan"].iter().any(|w| l.contains(w))), "{lines:?}");
}

/// One folder searched for its list: a message found by what its file holds doesn't come into
/// it. What's here isn't asked about, nor given: the index here has its files' names.
#[test]
fn a_folder_is_not_filled_with_what_files_hold() {
    let server = mailbox(false);
    let (c, mut st, _) = signed_in(&server);
    let store = crate::fake::tests_store("ews-names-folder");
    let opts = SyncOptions { window: 0, prefetch: 0, ..Default::default() };
    sync_folder(&c, &mut st, &store, "a1", "INBOX", &opts).unwrap();
    let listed = |store: &Store| -> Vec<String> { store.load_folder("a1", "INBOX").unwrap().messages.iter().map(|m| m.subject.clone()).collect() };
    let before = listed(&store);
    let q = word_query("attachment:report").unwrap();
    let (keys, _, Checked { names, .. }) = find_on_server(&c, &mut st, &store, "a1", "INBOX", &q, 50).unwrap();
    assert_eq!((keys.len(), names.len()), (1, 2));
    let mut want = before.clone();
    want.push("By its name".into());
    want.sort();
    want.dedup();
    let mut now = listed(&store);
    now.sort();
    assert_eq!(now, want, "it alone came in");
    let q = word_query("budget -attachment:report").unwrap();
    let (keys, ..) = find_on_server(&c, &mut st, &store, "a1", "INBOX", &q, 50).unwrap();
    assert_eq!(keys.len(), 2, "the one whose file only holds the word isn't left out");
    // Its source here: the index's to find.
    let q = word_query("attachment:report").unwrap();
    let (keys, ..) = find_on_server(&c, &mut st, &store, "a1", "INBOX", &q, 50).unwrap();
    fetch_body(&c, &mut st, &store, &keys[0]).unwrap();
    server.data.lock().unwrap().files_listed.clear();
    let (keys, _, Checked { names, .. }) = find_on_server(&c, &mut st, &store, "a1", "INBOX", &q, 50).unwrap();
    assert_eq!((keys.len(), names.len()), (0, 1));
    assert_eq!(server.data.lock().unwrap().files_listed.len(), 1, "only the other one was asked about");
    let _ = std::fs::remove_dir_all(store.root());
}

/// A message opened from a search's finds, in no folder's list here: its source is, but the index
/// has nothing of it. The same search made again gives it still, by the names in its source, with
/// nothing asked of the server; left out by one, it stays out. Searched for its folder's list, it
/// comes into it.
#[test]
fn a_find_opened_is_found_again() {
    let server = mailbox(false);
    let (c, mut st, folders) = signed_in(&server);
    let store = crate::fake::tests_store("ews-names-opened");
    let mut search = |q: &str| super::super::search(&c, &mut st, &store, "a1", &folders, q, 50).unwrap().0;
    let found = search("attachment:report");
    assert_eq!(subjects(&found), ["Budget, by its name", "By its name"]);
    for m in &found {
        let raw = mail(&m.subject, "Here it is.", Some((if m.subject.starts_with("By") { "report-2026.pdf" } else { "Report.docx" }, "figures")));
        store.write_body(&m.key, &raw).unwrap();
    }
    server.data.lock().unwrap().files_listed.clear();
    for (q, want) in [
        ("attachment:report", vec!["Budget, by its name", "By its name"]),
        ("attachment:docx", vec!["Budget, by its name"]),
        ("budget attachment:plan,docx", vec!["Budget, another file", "Budget, by its name"]),
        ("budget -attachment:docx", vec!["Budget, another file", "No file", "Only inside"]),
        ("budget -attachment:plan", vec!["Budget, by its name", "No file", "Only inside"]),
    ] {
        assert_eq!(subjects(&search(q)), want, "{q}");
    }
    let here: Vec<String> = found.iter().filter_map(|m| st.id(m.key.uid)).collect();
    assert!(server.data.lock().unwrap().files_listed.iter().all(|id| !here.contains(id)), "their files aren't asked about");
    // Its folder followed since, all but that one in its list.
    sync_folder(&c, &mut st, &store, "a1", "Archive", &SyncOptions { window: 2, prefetch: 0, ..Default::default() }).unwrap();
    let mut list = store.load_folder("a1", "Archive").unwrap();
    list.messages.retain(|m| m.subject != "Budget, by its name");
    store.save_folder("a1", "Archive", &list).unwrap();
    let q = word_query("attachment:docx").unwrap();
    let (keys, ..) = find_on_server(&c, &mut st, &store, "a1", "Archive", &q, 50).unwrap();
    assert_eq!(keys.len(), 1);
    assert!(store.load_folder("a1", "Archive").unwrap().find(keys[0].uid).is_some(), "into its folder's list");
    // In the list now, its source here: the index's to find, both ways.
    assert!(find_on_server(&c, &mut st, &store, "a1", "Archive", &q, 50).unwrap().0.is_empty());
    let again = super::super::search(&c, &mut st, &store, "a1", &folders, "attachment:report", 50).unwrap().0;
    assert_eq!(subjects(&again), ["By its name"]);
    let _ = std::fs::remove_dir_all(store.root());
}

/// Pages full of finds that go: the next ones are read, until one stays or the search has asked
/// enough.
#[test]
fn a_page_of_false_finds_is_not_the_end() {
    let mut d = Data::default();
    let inbox = d.folder("Inbox", None, Some("inbox"), "IPF.Note");
    d.deliver(&inbox, &mail("The one", "Here.", Some(("report.pdf", "x"))), true, "2020-01-01T09:00:00Z");
    for i in 0..450 {
        let at = format!("2026-10-20T{:02}:{:02}:00Z", i / 60, i % 60);
        d.deliver(&inbox, &mail("Not it", "Here.", Some(("annex.pdf", "report"))), true, &at);
    }
    let server = serve(d);
    let (c, mut st, folders) = signed_in(&server);
    let store = crate::fake::tests_store("ews-names-pages");
    let (found, checked) = super::super::search(&c, &mut st, &store, "a1", &folders, "attachment:report", 200).unwrap();
    assert_eq!((subjects(&found), checked.cut), (vec!["The one"], false), "on the third page, the last");
    sync_folder(&c, &mut st, &store, "a1", "INBOX", &SyncOptions { window: 1, prefetch: 0, ..Default::default() }).unwrap();
    let q = word_query("attachment:report").unwrap();
    let (keys, _, checked) = find_on_server(&c, &mut st, &store, "a1", "INBOX", &q, 500).unwrap();
    assert_eq!((keys.len(), checked.cut), (1, false), "in one folder too");
    // Many more, and none to find: it ends.
    {
        let mut d = server.data.lock().unwrap();
        d.items.retain(|i| !String::from_utf8_lossy(&i.raw).contains("The one"));
        for i in 0..3_000 {
            let at = format!("2025-10-{:02}T{:02}:{:02}:00Z", 1 + i / 1440, i / 60 % 24, i % 60);
            d.deliver(&inbox, &mail("Not it", "Here.", Some(("annex.pdf", "report"))), true, &at);
        }
        d.calls.clear();
        d.files_listed.clear();
    }
    let (found, checked) = super::super::search(&c, &mut st, &store, "a1", &folders, "attachment:report", 200).unwrap();
    assert!(found.is_empty() && checked.cut, "and says it stopped before the end");
    {
        let d = server.data.lock().unwrap();
        assert!(d.files_listed.len() <= 1_000 && d.calls.len() <= 26, "{} asked about in {} requests", d.files_listed.len(), d.calls.len());
    }
    assert!(find_on_server(&c, &mut st, &store, "a1", "INBOX", &q, 500).unwrap().2.cut, "in one folder too");
    let _ = std::fs::remove_dir_all(store.root());
}

/// A server that ignores a search's words (grommunio) gives nothing too many: a file's name
/// alone isn't asked of it, and beside other words it's checked in what they find.
#[test]
fn a_server_that_ignores_the_words_gives_nothing_too_many() {
    let server = mailbox(true);
    let (c, mut st, folders) = signed_in(&server);
    let store = crate::fake::tests_store("ews-names-grommunio");
    sync_folder(&c, &mut st, &store, "a1", "INBOX", &SyncOptions { window: 1, prefetch: 0, ..Default::default() }).unwrap();
    for (q, want, inbox) in [
        ("attachment:report", vec![], 0),
        ("attachment:report budget", vec!["Budget, by its name"], 0),
        ("budget -attachment:report", vec!["Budget, another file"], 1),
        ("budget -attachment:plan", vec!["Budget, by its name"], 0),
    ] {
        let (found, _) = super::super::search(&c, &mut st, &store, "a1", &folders, q, 50).unwrap();
        assert_eq!(subjects(&found), want, "{q}");
        let (keys, ..) = find_on_server(&c, &mut st, &store, "a1", "INBOX", &word_query(q).unwrap(), 50).unwrap();
        assert_eq!(keys.len(), inbox, "{q}, in the Inbox");
    }
    assert_eq!(c.words_searched(), Some(false));
    let _ = std::fs::remove_dir_all(store.root());
}

/// The account's worker tells the names before what they were asked for, both ways a search is
/// asked.
#[test]
fn the_names_are_told_before_the_finds() {
    let server = mailbox(false);
    let store = crate::fake::tests_store("ews-names-worker");
    let mut pool = crate::worker::Pool::new(store.clone(), Arc::new(crate::worker::MemoryCredentials::default()));
    pool.opts = SyncOptions { window: 1, prefetch: 0, ..Default::default() };
    let account = AccountConfig {
        id: "a1".into(),
        email: "riley@contoso.example".into(),
        username: format!("{DOMAIN}\\{USER}"),
        ews: Some(server.url.clone()),
        ..Default::default()
    };
    pool.submit(Job::Start { account, password: Some(Secret::from(PASSWORD)) });
    let until = |pool: &crate::worker::Pool, last: &dyn Fn(&Event) -> bool| {
        let end = Instant::now() + Duration::from_secs(20);
        let mut seen = Vec::new();
        loop {
            assert!(Instant::now() < end, "never came: {seen:?}");
            let Some(e) = pool.wait(Duration::from_millis(100)) else { continue };
            seen.push(e);
            if seen.last().is_some_and(last) {
                return seen;
            }
        }
    };
    until(&pool, &|e| matches!(e, Event::Status { status: quatrelle_model::SyncStatus::Online { .. }, .. }));
    pool.submit(Job::Search { account: "a1".into(), query: "attachment:report".into(), folder: None });
    let seen = until(&pool, &|e| matches!(e, Event::Found { .. }));
    let told = seen.iter().filter_map(|e| if let Event::FileNames { names } = e { Some(names.len()) } else { None });
    // (The message kept here has no source here: asked about like the others.)
    assert_eq!(told.collect::<Vec<_>>(), [3], "before the answer");
    assert!(matches!(seen.last(), Some(Event::Found { items, error: None, .. }) if items.len() == 2));
    pool.submit(Job::SearchServer { account: "a1".into(), folders: vec!["Archive".into()], query: "attachment:report".into(), search: 1 });
    let seen = until(&pool, &|e| matches!(e, Event::ServerSearched { done: true, .. }));
    let at = |f: &dyn Fn(&Event) -> bool| seen.iter().position(f);
    let names = at(&|e| matches!(e, Event::FileNames { .. }));
    assert!(names.is_some() && names < at(&|e| matches!(e, Event::ServerSearched { keys, .. } if !keys.is_empty())), "{seen:?}");
    drop(pool);
    let _ = std::fs::remove_dir_all(store.root());
}

/// The first page refused is the search's refusal; a further one leaves what came before. A lost
/// connection or a refused sign-in is said either way.
#[test]
fn a_further_page_refused_leaves_what_came_before() {
    let no = || NetError::No("refused".into());
    let refused = || Ok(Answer { refused: Some(("ErrorInvalidRestriction".into(), no())), ..Answer::<u32>::nothing() });
    assert!(given::<u32>(Err(no()), 0).is_err() && given(refused(), 0).is_err());
    assert!(matches!(given::<u32>(Err(no()), PAGE), Ok(None)) && matches!(given(refused(), PAGE), Ok(None)));
    assert!(given::<u32>(Err(NetError::Closed("gone".into())), PAGE).is_err());
    assert!(given::<u32>(Err(NetError::Auth("no".into())), PAGE).is_err());
    let page = Answer { found: vec![1, 2], full: vec![0], refused: None };
    assert!(matches!(given(Ok(page), PAGE), Ok(Some((found, full))) if found == [1, 2] && full == [0]));
}

/// An item's files as the index here would name them.
#[test]
fn an_items_files_are_named_as_the_index_names_them() {
    let it = parse(
        "<t:Message><t:Attachments>\
         <t:FileAttachment><t:Name>Report 2026.pdf</t:Name><t:ContentType>application/pdf</t:ContentType></t:FileAttachment>\
         <t:FileAttachment><t:Name>logo.png</t:Name><t:ContentId>logo@x</t:ContentId><t:IsInline>true</t:IsInline></t:FileAttachment>\
         <t:FileAttachment><t:Name>scan.pdf</t:Name><t:IsInline>true</t:IsInline></t:FileAttachment>\
         <t:FileAttachment><t:Name>smime.p7s</t:Name><t:ContentType>application/pkcs7-signature</t:ContentType></t:FileAttachment>\
         <t:ItemAttachment><t:Name>Lunch</t:Name></t:ItemAttachment>\
         <t:ReferenceAttachment><t:Name>Plan.docx</t:Name></t:ReferenceAttachment>\
         <t:FileAttachment/></t:Attachments></t:Message>",
    );
    assert_eq!(files_named(&it.kids[0]), "Report 2026.pdf\nscan.pdf\nLunch.eml\nPlan.docx");
    assert_eq!(files_named(&parse("<t:Message/>")), "");
}
