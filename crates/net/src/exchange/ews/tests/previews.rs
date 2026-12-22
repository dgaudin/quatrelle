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
