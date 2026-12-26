// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! A list row's preview over EWS, whichever way its message's source came: with the folder's
//! sync, opened, or downloaded ahead later (the window reads the preview from it): the start of
//! the text the reading pane shows, read in the charset the message names.

use super::*;
use crate::fakes::fake_ews::{self, Data};
use crate::fakes::french_mail::{self, French};

/// The fake Exchange server with `mail` in its Inbox, signed in to, its folders listed.
fn served(mail: &[French]) -> (fake_ews::Server, Client, State) {
    let mut d = Data::default();
    let inbox = d.folder("Inbox", None, Some("inbox"), "IPF.Note");
    for (n, f) in mail.iter().enumerate() {
        d.deliver(&inbox, &f.raw, false, &format!("2026-11-30T12:{:02}:00Z", n % 60));
    }
    let server = fake_ews::serve(d);
    let user = format!("{}\\{}", fake_ews::DOMAIN, fake_ews::USER);
    let c = Client::connect(&server.url, &user, fake_ews::PASSWORD, "riley@contoso.example").unwrap();
    let mut st = State::on_its_own();
    list_folders(&c, &mut st, "a1").unwrap();
    (server, c, st)
}

/// Mail from webmail set to a French charset (ISO-8859-1, ISO-8859-15, Windows-1252, 8-bit and
/// quoted-printable, text alone and with HTML), and Windows-1252 said to be UTF-8: its row's
/// preview reads as the reading pane does, downloaded with the list, opened, or downloaded ahead.
#[test]
fn ews_previews_read_mail_in_a_french_charset_as_the_reading_pane_does() {
    let mail = french_mail::all();
    // Downloaded with the folder's list (Cached Exchange Mode's newest messages).
    let (_server, c, mut st) = served(&mail);
    let store = crate::fake::tests_store("ews-french-with-the-list");
    sync_folder(&c, &mut st, &store, "a1", "INBOX", &SyncOptions { prefetch: 100, ..Default::default() }).unwrap();
    let fs = store.load_folder("a1", "INBOX").unwrap();
    for (n, f) in mail.iter().enumerate() {
        let m = french_mail::row(&fs, n);
        assert!(store.has_body(&m.key), "{}: downloaded", f.what);
        french_mail::check(f, &m.preview, "downloaded with the list");
    }
    let _ = std::fs::remove_dir_all(store.root());

    // Listed without sources, then opened: the row as the window takes it, and as kept.
    let (_server, c, mut st) = served(&mail);
    let store = crate::fake::tests_store("ews-french-opened");
    let opts = SyncOptions { prefetch: 0, ..Default::default() };
    sync_folder(&c, &mut st, &store, "a1", "INBOX", &opts).unwrap();
    let listed = store.load_folder("a1", "INBOX").unwrap();
    for (n, f) in mail.iter().enumerate() {
        let key = french_mail::row(&listed, n).key.clone();
        let (_, filled) = fetch_body(&c, &mut st, &store, &key).unwrap();
        french_mail::check(f, &filled.map(|m| m.preview).unwrap_or_default(), "opened");
        french_mail::check(f, &french_mail::row(&store.load_folder("a1", "INBOX").unwrap(), n).preview, "opened, as kept");
    }
    let _ = std::fs::remove_dir_all(store.root());

    // Listed without sources, then downloaded ahead: only the sources are written, and the
    // window reads each row's preview from its source.
    let (_server, c, mut st) = served(&mail);
    let store = crate::fake::tests_store("ews-french-ahead");
    sync_folder(&c, &mut st, &store, "a1", "INBOX", &opts).unwrap();
    let mut todo = AheadTodo::default();
    assert_eq!(download_ahead(&c, &st, &store, "a1", "INBOX", &opts, 100, &mut todo).unwrap(), 0);
    let fs = store.load_folder("a1", "INBOX").unwrap();
    for (n, f) in mail.iter().enumerate() {
        let source = store.read_body(&french_mail::row(&fs, n).key).unwrap();
        french_mail::check(f, &mime::preview_from_source(&source), "downloaded ahead");
    }
    let _ = std::fs::remove_dir_all(store.root());
}

/// A message not downloaded is listed with its first lines where the server gives them; where it
/// doesn't (Exchange 2010, a server that leaves them out or refuses them), the folder is listed
/// all the same, and one that refused isn't asked again with the next folder.
#[test]
fn a_message_not_downloaded_is_listed_with_its_first_lines() {
    use crate::fakes::fake_ews::Previews;
    let lines = "The rushes of reel 2 are in.\r\nCall me before noon.";
    let listed = |name: &str, previews: Previews, before_2013: bool| {
        let mut d = Data::default();
        d.previews = previews;
        d.reminders.before_2013 = before_2013;
        let inbox = d.folder("Inbox", None, Some("inbox"), "IPF.Note");
        let other = d.folder("Rushes", None, None, "IPF.Note");
        for (n, f) in [&inbox, &other].into_iter().enumerate() {
            let raw = format!(
                "From: Sam <sam@contoso.example>\r\nTo: riley@contoso.example\r\nSubject: Reel\r\nMessage-ID: <m{n}@contoso.example>\r\n\r\n{lines}\r\n"
            );
            d.deliver(f, raw.as_bytes(), false, "2026-11-30T12:00:00Z");
        }
        let server = fake_ews::serve(d);
        let user = format!("{}\\{}", fake_ews::DOMAIN, fake_ews::USER);
        let c = Client::connect(&server.url, &user, fake_ews::PASSWORD, "riley@contoso.example").unwrap();
        let mut st = State::on_its_own();
        list_folders(&c, &mut st, "a1").unwrap();
        let store = crate::fake::tests_store(name);
        let mut shown = Vec::new();
        for folder in ["INBOX", "Rushes"] {
            sync_folder(&c, &mut st, &store, "a1", folder, &SyncOptions { prefetch: 0, ..Default::default() }).unwrap();
            let fs = store.load_folder("a1", folder).unwrap();
            assert_eq!(fs.messages.len(), 1, "{name}: {folder} is listed");
            assert!(!store.has_body(&fs.messages[0].key), "nothing downloaded for it");
            shown.push(fs.messages[0].preview.clone());
        }
        let (more, _) = older(&c, &mut st, "a1", "INBOX", None, 0, 10).unwrap();
        shown.push(more[0].preview.clone());
        let _ = std::fs::remove_dir_all(store.root());
        let asked = server.data.lock().unwrap().item_shapes.clone();
        (shown, asked)
    };
    let given = "The rushes of reel 2 are in. Call me before noon.";
    let (shown, asked) = listed("ews-lines-given", Previews::Given, false);
    assert_eq!((shown, asked.len()), (vec![given.to_string(); 3], 2), "one request a folder: {asked:?}");
    let (shown, asked) = listed("ews-lines-2010", Previews::Given, true);
    assert_eq!((shown, asked.len()), (vec![String::new(); 3], 2), "Exchange 2010 is never asked: {asked:?}");
    let (shown, asked) = listed("ews-lines-left-out", Previews::LeftOut, false);
    assert_eq!((shown, asked.len()), (vec![String::new(); 3], 2), "{asked:?}");
    for (name, way) in [("ews-lines-refused", Previews::Refused), ("ews-lines-refused-each", Previews::RefusedEach)] {
        let (shown, asked) = listed(name, way, false);
        assert_eq!((shown, asked.len()), (vec![String::new(); 3], 3), "{name}: refused once, not asked with the next folder: {asked:?}");
    }
}

/// What a server gives as the first lines is held to a line of the list.
#[test]
fn first_lines_from_a_server_are_cut_to_the_lists_own() {
    let it = parse(&format!("<t:Message xmlns:t=\"t\"><t:Preview>{}</t:Preview></t:Message>", "word \n".repeat(50_000)));
    let s = crate::ews::summary_listed(it.child("Message").unwrap());
    assert!(!s.preview.contains('\n') && s.preview.chars().count() < 400, "{}", s.preview.len());
}
