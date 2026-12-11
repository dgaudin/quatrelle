// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Tests of a folder of the user's files listed, over the fake server, and of the listing read
//! from answers a server could send.

use super::*;
use crate::fake_nextcloud::{self, APP_PASSWORD, Data, Files, LOGIN, Server};

fn signed_in(base: &str) -> Nextcloud {
    Nextcloud::on(base).with_app_password(LOGIN, Secret(APP_PASSWORD.into()))
}

/// The user's files: `/Documents` with a folder and two files, and a file at the root.
fn documents() -> Files {
    let mut files = Files::default();
    files.folders.insert("/Documents".into());
    files.folders.insert("/Documents/Contrats".into());
    files.files.insert("/Documents/Devis 2026.pdf".into(), "the quote".into());
    files.files.insert("/Documents/a.txt".into(), "a".into());
    files.files.insert("/notes.txt".into(), "notes".into());
    files
}

fn serving(files: Files) -> Server {
    fake_nextcloud::serve(Data { dav: files, ..Data::default() })
}

fn names(listing: &Listing) -> Vec<&str> {
    listing.entries.iter().map(|e| e.name.as_str()).collect()
}

/// A `PROPFIND` answer with these hrefs, each a file of three bytes with these permissions.
fn answer(hrefs: &[(&str, &str)]) -> String {
    let mut xml = String::from(r#"<?xml version="1.0"?><d:multistatus xmlns:d="DAV:" xmlns:oc="http://owncloud.org/ns">"#);
    for (href, perms) in hrefs {
        xml.push_str(&format!(
            "<d:response><d:href>{href}</d:href><d:propstat><d:prop><d:resourcetype/><d:getcontentlength>3</d:getcontentlength>\
             <oc:permissions>{perms}</oc:permissions></d:prop><d:status>HTTP/1.1 200 OK</d:status></d:propstat></d:response>"
        ));
    }
    xml.push_str("</d:multistatus>");
    xml
}

#[test]
fn a_folder_lists_folders_first_then_files() {
    let server = serving(documents());
    let n = signed_in(&server.base);
    let listing = n.dav_list("/Documents").unwrap();
    assert_eq!(listing.path, "/Documents");
    assert_eq!(names(&listing), ["Contrats", "a.txt", "Devis 2026.pdf"]);
    assert!(!listing.more);
    let [contrats, a, devis] = &listing.entries[..] else { panic!("{listing:?}") };
    assert!(contrats.folder && !a.folder && !devis.folder);
    assert_eq!(contrats.path, "/Documents/Contrats");
    assert_eq!(devis.path, "/Documents/Devis 2026.pdf");
    assert_eq!(devis.size, Some(9));
    assert_eq!(devis.mime.as_deref(), Some("application/pdf"));
    // Fri, 11 Dec 2026 09:30:00 GMT.
    assert_eq!(devis.modified, Some(1_796_981_400));
    assert!(devis.file_id.is_some() && contrats.size == Some(0) && contrats.mime.is_none());
    let call = server.calls().into_iter().last().unwrap();
    assert_eq!(call.method, "PROPFIND");
    assert_eq!(call.header("Depth"), Some("1"));
    // The root lists too.
    let root = n.dav_list("/").unwrap();
    assert_eq!(root.path, "/");
    assert_eq!(names(&root), ["Documents", "notes.txt"]);
}

#[test]
fn names_with_spaces_accents_and_signs_come_back_decoded() {
    let mut files = documents();
    files.files.insert("/Documents/Été #1 + 50%.pdf".into(), "x".into());
    let server = serving(files);
    let listing = signed_in(&server.base).dav_list("/Documents").unwrap();
    let entry = listing.entries.iter().find(|e| e.name.starts_with("Été")).unwrap();
    assert_eq!(entry.name, "Été #1 + 50%.pdf");
    assert_eq!(entry.path, "/Documents/Été #1 + 50%.pdf");
}

#[test]
fn a_server_under_a_path_lists_too() {
    let server = fake_nextcloud::serve(Data { dav: documents(), under: "/nextcloud".into(), ..Data::default() });
    let listing = signed_in(&format!("{}/nextcloud", server.base)).dav_list("/Documents").unwrap();
    assert_eq!(names(&listing), ["Contrats", "a.txt", "Devis 2026.pdf"]);
    assert!(server.calls().iter().all(|c| c.target.starts_with("/nextcloud/remote.php/dav/files/ana/")));
}

#[test]
fn an_entry_outside_the_root_is_left_out() {
    let xml = answer(&[
        ("/remote.php/dav/files/ana/Documents/", "RGDNVW"),
        ("/remote.php/dav/files/bob/x", "RGDNVW"),
        ("/remote.php/dav/files/anabel/Documents/y", "RGDNVW"),
        ("/remote.php/dav/files/ana/Documents/../../bob/z", "RGDNVW"),
        ("/remote.php/dav/files/ana/Documents/%2e%2e/w", "RGDNVW"),
        ("/remote.php/dav/files/ana/Other/v", "RGDNVW"),
        ("/remote.php/dav/files/ana/Documents/ok.txt", "RGDNVW"),
    ]);
    let listing = listing_of(&xml, "/remote.php/dav/files/ana", "/Documents");
    assert_eq!(names(&listing), ["ok.txt"]);
    // Over the network as well.
    let server = serving(documents());
    server.data.lock().unwrap().next.push_back((207, xml));
    assert_eq!(names(&signed_in(&server.base).dav_list("/Documents").unwrap()), ["ok.txt"]);
}

#[test]
fn permissions_say_shareable_and_writable() {
    let mut files = documents();
    files.perms.insert("/Documents/a.txt".into(), "G".into());
    let server = serving(files);
    let listing = signed_in(&server.base).dav_list("/Documents").unwrap();
    let flags: Vec<(bool, bool)> = listing.entries.iter().map(|e| (e.shareable, e.writable)).collect();
    assert_eq!(flags, [(true, true), (false, false), (true, true)]);
}

#[test]
fn a_folder_past_the_cap_says_more() {
    let mut files = Files::default();
    files.folders.insert("/Big".into());
    for i in 0..=MAX_ENTRIES {
        files.files.insert(format!("/Big/f{i:05}.txt"), String::new());
    }
    let server = serving(files);
    let listing = signed_in(&server.base).dav_list("/Big").unwrap();
    assert_eq!(listing.entries.len(), MAX_ENTRIES);
    assert!(listing.more);
    assert_eq!(listing.entries.first().map(|e| e.name.as_str()), Some("f00000.txt"));
}

#[test]
fn the_list_logs_no_path_or_name() {
    let server = serving(documents());
    let port = server.base.rsplit(':').next().unwrap().to_string();
    let tap = crate::fakes::logs::tap(move |l| l.contains(&port));
    signed_in(&server.base).dav_list("/Documents").unwrap();
    let lines = tap.lines();
    assert!(lines.iter().any(|l| l.contains("webdav list") && l.contains("207")), "{lines:?}");
    assert!(!lines.iter().any(|l| l.contains("Documents") || l.contains("Devis")), "{lines:?}");
}

#[test]
fn listing_of_junk_is_empty() {
    assert!(listing_of("<x", "/r", "/").entries.is_empty());
}

#[test]
fn a_name_loses_its_direction_marks_and_an_unreadable_date_is_none() {
    let xml = r#"<d:multistatus xmlns:d="DAV:"><d:response><d:href>/r/%E2%80%AEfdp.exe</d:href><d:propstat><d:prop>
        <d:getlastmodified>not a date</d:getlastmodified></d:prop><d:status>HTTP/1.1 200 OK</d:status></d:propstat></d:response>
        <d:response><d:href>/r/%FF</d:href></d:response></d:multistatus>"#;
    let listing = listing_of(xml, "/r", "/");
    let [entry] = &listing.entries[..] else { panic!("{listing:?}") };
    assert_eq!(entry.name, "fdp.exe");
    assert_eq!(entry.path, "/\u{202e}fdp.exe");
    assert_eq!(entry.modified, None);
    assert!(!entry.shareable && !entry.writable);
}
