// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! Tests of the EWS transport: the server searched (`QueryString`, every folder's answer).

use super::super::sync::aqs_of;
use super::*;

/// What the server finds, as the search box asks it, nothing of it here.
fn search(c: &Client, st: &mut State, account: &str, folders: &[String], query: &str, limit: usize) -> crate::Result<Vec<Summary>> {
    crate::ews::search(c, st, &Store::memory(), account, folders, query, limit).map(|(found, _)| found)
}

#[test]
fn a_query_is_put_in_the_servers_own_words() {
    // The words, and the fields Exchange knows; what only the local index can answer for is
    // left out rather than sent as nonsense.
    assert_eq!(aqs_of("deepseek"), "deepseek");
    assert_eq!(aqs_of("deepseek report"), "deepseek report");
    assert_eq!(aqs_of("from:ada subject:\"shot list\""), "from:ada subject:\"shot list\"");
    assert_eq!(aqs_of("\"shot list\""), "\"shot list\"");
    assert_eq!(aqs_of("is:unread deepseek"), "deepseek");
    assert_eq!(aqs_of("is:unread"), "");
    assert_eq!(aqs_of("-pizza lunch"), "lunch", "a negation stays with the index");
}

#[test]
fn a_search_finds_a_message_whose_text_is_only_on_the_server() {
    let mut d = crate::fakes::fake_ews::Data::default();
    d.folder("Inbox", None, Some("inbox"), "IPF.Note");
    let archive = d.folder("Archive", None, None, "IPF.Note");
    let inbox = d.by_name("Inbox").map(|f| f.id.clone()).unwrap_or_default();
    // An old one: this computer has neither its headers nor its body.
    d.deliver(
        &archive,
        b"From: Ada <ada@example.org>\r\nTo: riley@contoso.example\r\nSubject: Old notes\r\nDate: Tue, 01 Feb 2005 09:00:00 +0000\r\n\r\nwe tried deepseek in the lab\r\n",
        true,
        "2005-02-01T09:00:00Z",
    );
    d.deliver(
        &inbox,
        b"From: Bob <bob@example.org>\r\nTo: riley@contoso.example\r\nSubject: Lunch\r\nDate: Wed, 21 Oct 2026 09:00:00 +0000\r\n\r\npizza?\r\n",
        false,
        "2026-10-21T09:00:00Z",
    );
    let server = crate::fakes::fake_ews::serve(d);
    let user = format!("{}\\{}", crate::fakes::fake_ews::DOMAIN, crate::fakes::fake_ews::USER);
    let c = Client::connect(&server.url, &user, crate::fakes::fake_ews::PASSWORD, "riley@contoso.example").unwrap();
    let mut st = State::on_its_own();
    let folders: Vec<String> = list_folders(&c, &mut st, "a1").unwrap().folders.into_iter().map(|f| f.path).collect();
    assert!(folders.len() >= 2, "{folders:?}");
    // The word is in a body that was never downloaded: the server answers anyway, with the
    // headers the list shows.
    let found = search(&c, &mut st, "a1", &folders, "deepseek", 50).unwrap();
    assert_eq!(found.len(), 1, "{found:?}");
    assert_eq!(found[0].subject, "Old notes");
    assert_eq!(found[0].from.email, "ada@example.org");
    assert_eq!(found[0].key.folder, "Archive", "the folder it came from");
    assert_eq!(found[0].date, 1_107_248_400);
    assert_eq!(found[0].key.account, "a1");
    // Nothing in the inbox has the word.
    assert!(search(&c, &mut st, "a1", &folders, "pizza", 50).unwrap().iter().all(|m| m.subject != "Old notes"));
    assert_eq!(search(&c, &mut st, "a1", &folders, "lunch", 50).unwrap().len(), 1);
    // Two searches, one numbering: the same message keeps its key.
    let again = search(&c, &mut st, "a1", &folders, "deepseek", 50).unwrap();
    assert_eq!(again[0].key, found[0].key);
}

#[test]
fn a_message_the_search_found_can_be_read() {
    // Three recent ones and an old one outside the window this computer keeps: the search is
    // the only way to it, and it has to be readable from what the search answered.
    let mut d = crate::fakes::fake_ews::Data::default();
    let inbox = d.folder("Inbox", None, Some("inbox"), "IPF.Note");
    for n in 1..=3 {
        let raw = format!(
            "From: Bob <bob@example.org>\r\nTo: riley@contoso.example\r\nSubject: Note {n}\r\nDate: Tue, 20 Oct 2026 09:0{n}:00 +0000\r\n\r\nhello {n}\r\n"
        );
        d.deliver(&inbox, raw.as_bytes(), false, &format!("2026-10-20T09:0{n}:00Z"));
    }
    let old = d.deliver(
        &inbox,
        b"From: Ada <ada@example.org>\r\nTo: riley@contoso.example\r\nSubject: Old notes\r\nDate: Tue, 01 Feb 2005 09:00:00 +0000\r\n\r\nwe tried deepseek in the lab\r\n",
        true,
        "2005-02-01T09:00:00Z",
    );
    let _ = old;
    let server = crate::fakes::fake_ews::serve(d);
    let dir = std::env::temp_dir().join(format!("quatrelle-ews-search-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let store = Store::open(&dir).unwrap();
    let user = format!("{}\\{}", crate::fakes::fake_ews::DOMAIN, crate::fakes::fake_ews::USER);
    let c = Client::connect(&server.url, &user, crate::fakes::fake_ews::PASSWORD, "riley@contoso.example").unwrap();
    let mut st = State::on_its_own();
    list_folders(&c, &mut st, "a1").unwrap();
    let opts = SyncOptions { window: 3, prefetch: 0, ..Default::default() };
    sync_folder(&c, &mut st, &store, "a1", "INBOX", &opts).unwrap();
    assert_eq!(store.load_folder("a1", "INBOX").unwrap().messages.len(), 3, "the old one is out of the window");
    let hits = search(&c, &mut st, "a1", &["INBOX".to_string()], "deepseek", 50).unwrap();
    assert_eq!(hits.len(), 1);
    let (raw, _) = fetch_body(&c, &mut st, &store, &hits[0].key).unwrap();
    assert!(String::from_utf8_lossy(&raw).contains("deepseek"), "read from the id the search numbered");
    assert!(store.read_body(&hits[0].key).is_some(), "kept like any other message");
    let _ = std::fs::remove_dir_all(&dir);
}

/// Five messages in two folders: "riche" in a subject (Inbox), in a sender's name (Archive), in a
/// body only (Inbox), and nowhere (one in each).
fn two_folders(grommunio: bool) -> crate::fakes::fake_ews::Server {
    let mut d = crate::fakes::fake_ews::Data::default();
    if grommunio {
        d.grommunio = crate::fakes::fake_ews::Grommunio::all();
    }
    let inbox = d.folder("Inbox", None, Some("inbox"), "IPF.Note");
    let archive = d.folder("Archive", None, None, "IPF.Note");
    let mail = |from: &str, subject: &str, body: &str| {
        format!("From: {from}\r\nTo: Riley <riley@contoso.example>\r\nSubject: {subject}\r\nDate: Tue, 20 Oct 2026 09:00:00 +0000\r\n\r\n{body}\r\n")
            .into_bytes()
    };
    d.deliver(&inbox, &mail("Bob <bob@example.org>", "Essai riche", "bonjour"), true, "2026-10-20T09:04:00Z");
    d.deliver(&archive, &mail("Ana Riche <ana@example.org>", "Lunch", "midi"), true, "2026-10-20T09:03:00Z");
    d.deliver(&inbox, &mail("Bob <bob@example.org>", "Notes", "un texte riche"), true, "2026-10-20T09:02:00Z");
    d.deliver(&archive, &mail("Zoe <zoe@example.org>", "Other", "rien"), true, "2026-10-20T09:01:00Z");
    d.deliver(&inbox, &mail("Zoe <zoe@example.org>", "Sans rapport", "rien"), true, "2026-10-20T09:00:00Z");
    crate::fakes::fake_ews::serve(d)
}

fn signed_in(server: &crate::fakes::fake_ews::Server) -> (Client, State, Vec<String>) {
    let user = format!("{}\\{}", crate::fakes::fake_ews::DOMAIN, crate::fakes::fake_ews::USER);
    let c = Client::connect(&server.url, &user, crate::fakes::fake_ews::PASSWORD, "riley@contoso.example").unwrap();
    let mut st = State::on_its_own();
    let folders: Vec<String> = list_folders(&c, &mut st, "a1").unwrap().folders.into_iter().map(|f| f.path).collect();
    (c, st, folders)
}

fn subjects(found: &[Summary]) -> Vec<String> {
    let mut s: Vec<String> = found.iter().map(|m| m.subject.clone()).collect();
    s.sort();
    s
}

/// Exchange answers a search of several folders folder by folder: every folder's finds are
/// read, each in its own folder, the newest first.
#[test]
fn every_folders_answer_is_read() {
    let server = two_folders(false);
    let (c, mut st, folders) = signed_in(&server);
    let found = search(&c, &mut st, "a1", &folders, "riche", 50).unwrap();
    assert_eq!(subjects(&found), ["Essai riche", "Lunch", "Notes"], "the body is searched by Exchange's index");
    let lunch = found.iter().find(|m| m.subject == "Lunch").map(|m| m.key.folder.clone());
    assert_eq!(lunch.as_deref(), Some("Archive"), "the second folder's answer, in its folder");
    assert!(found.windows(2).all(|w| w[0].received >= w[1].received), "the newest first");
    assert_eq!(search(&c, &mut st, "a1", &folders, "riche", 2).unwrap().len(), 2, "the limit is the whole search's");
    assert_eq!(c.words_searched(), Some(true), "a search that found something tells the server searches by words");
}

/// A server that ignores a search's words (grommunio lists every message of the folders) never
/// makes them all come as found: it's recognized by a word no message holds, and the search is
/// asked again by the subject and the addresses, what comes back checked against the words. The
/// body isn't asked there (such a server refuses it): that's left to this computer's search.
#[test]
fn a_server_that_ignores_the_words_is_searched_by_the_fields() {
    let server = two_folders(true);
    let (c, mut st, folders) = signed_in(&server);
    let found = search(&c, &mut st, "a1", &folders, "riche", 50).unwrap();
    assert_eq!(subjects(&found), ["Essai riche", "Lunch"], "the subject and the sender, not every message");
    assert_eq!(c.words_searched(), Some(false));
    assert_eq!(subjects(&search(&c, &mut st, "a1", &folders, "subject:riche", 50).unwrap()), ["Essai riche"]);
    assert_eq!(subjects(&search(&c, &mut st, "a1", &folders, "from:ana", 50).unwrap()), ["Lunch"]);
    assert!(search(&c, &mut st, "a1", &folders, "body:riche", 50).unwrap().is_empty(), "the body isn't asked of it");
    assert!(search(&c, &mut st, "a1", &folders, "pauvre", 50).unwrap().is_empty());
    let probes = server.data.lock().unwrap().calls.iter().filter(|c| c.as_str() == "FindItem").count();
    assert!(probes <= 6, "the server was told apart once, not at each search ({probes} FindItem)");
}

/// One folder searched on the server for its list (issue #4): on a server that ignores the
/// words, only what holds them comes in, never the whole folder.
#[test]
fn a_folders_finds_on_a_server_that_ignores_the_words_are_the_words() {
    for grommunio in [false, true] {
        let server = two_folders(grommunio);
        let (c, mut st, _) = signed_in(&server);
        let store = crate::fake::tests_store(&format!("ews-find-words-{grommunio}"));
        let opts = SyncOptions { window: 1, prefetch: 0, ..Default::default() };
        sync_folder(&c, &mut st, &store, "a1", "INBOX", &opts).unwrap();
        assert_eq!(store.load_folder("a1", "INBOX").unwrap().messages.len(), 1);
        let q = crate::sync::word_query("riche").unwrap_or_default();
        let (keys, ..) = find_on_server(&c, &mut st, &store, "a1", "INBOX", &q, 50).unwrap();
        let listed: Vec<String> = store.load_folder("a1", "INBOX").unwrap().messages.iter().map(|m| m.subject.clone()).collect();
        let want = if grommunio { 1 } else { 2 };
        assert_eq!(keys.len(), want, "grommunio {grommunio}: {listed:?}");
        let _ = std::fs::remove_dir_all(store.root());
    }
}
