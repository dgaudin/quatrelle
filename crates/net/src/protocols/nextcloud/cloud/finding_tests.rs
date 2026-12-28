// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Tests of the files found across all the user's folders (by their name, the last changed, the
//! ones with a star) over the fake server, and of such an answer read when it is hostile.

use quatrelle_model::job::cloud::{FOUND_MAX, NO_FAVORITES, NO_SEARCH, Place, RECENT_MAX};

use super::*;
use crate::fake_nextcloud::{self, APP_PASSWORD, Data, Files, LOGIN, Server};

fn signed_in(base: &str) -> Nextcloud {
    Nextcloud::on(base).with_app_password(LOGIN, Secret::from(APP_PASSWORD))
}

/// Files in folders down to three deep, changed one day after the other in the order given.
fn files(paths: &[&str]) -> Files {
    let mut files = Files::default();
    for (path, at) in paths.iter().zip(0i64..) {
        let mut folder = *path;
        while let Some((parent, _)) = folder.rsplit_once('/').filter(|(p, _)| !p.is_empty()) {
            files.folders.insert(parent.into());
            folder = parent;
        }
        files.files.insert((*path).into(), "x".into());
        files.changed.insert((*path).into(), 1_796_000_000 + at * 86_400);
    }
    files
}

fn serving(files: Files) -> Server {
    fake_nextcloud::serve(Data { dav: files, ..Data::default() })
}

fn named(server: &Server, term: &str) -> Result<Listing, NextcloudError> {
    signed_in(&server.base).dav_find(&Place::Named(term.into()))
}

fn paths(listing: &Listing) -> Vec<&str> {
    listing.entries.iter().map(|e| e.path.as_str()).collect()
}

/// The queries the server was sent, their XML as it came.
fn queries(server: &Server) -> Vec<String> {
    server.data.lock().unwrap().dav.queries.clone()
}

#[test]
fn a_file_three_folders_down_is_found_by_a_piece_of_its_name() {
    let server = serving(files(&["/Clients/Studio/2026/Contrat de location.pdf", "/Clients/notes.txt", "/budget.ods"]));
    let found = named(&server, "locat").unwrap();
    assert_eq!(paths(&found), ["/Clients/Studio/2026/Contrat de location.pdf"]);
    let entry = &found.entries[0];
    assert_eq!((entry.name.as_str(), entry.folder, entry.size), ("Contrat de location.pdf", false, Some(1)));
    assert!(entry.shareable && entry.writable && !entry.favorite && !found.more);
    let call = server.calls().into_iter().last().unwrap();
    assert_eq!(call.route(), "SEARCH /remote.php/dav/");
    assert!(call.header("Content-Type").is_some_and(|t| t.starts_with("text/xml")));
    // A folder is found too, and a piece in capitals is the same piece.
    assert_eq!(paths(&named(&server, "STUDIO").unwrap()), ["/Clients/Studio"]);
    assert!(paths(&named(&server, "nothing of the kind").unwrap()).is_empty());
}

#[test]
fn every_word_typed_is_in_the_name_in_any_order() {
    let server = serving(files(&["/2026-Devis toiture.pdf", "/Devis 2025.pdf", "/2026.ods"]));
    assert_eq!(paths(&named(&server, "devis 2026").unwrap()), ["/2026-Devis toiture.pdf"]);
}

#[test]
fn the_signs_typed_are_looked_for_as_they_are() {
    let server = serving(files(&["/a/50%_net.ods", "/a/50 net.ods", "/a/50X_net.ods", "/a/50%-net.ods", "/a/<x>&.txt", "/a/x.txt", "/a/c\"d'.txt"]));
    assert_eq!(paths(&named(&server, "50%_net").unwrap()), ["/a/50%_net.ods"]);
    let query = queries(&server).pop().unwrap();
    assert!(query.contains(r"<d:literal>%50\%\_net%</d:literal>"), "{query}");
    assert_eq!(paths(&named(&server, "<x>&").unwrap()), ["/a/<x>&.txt"]);
    let query = queries(&server).pop().unwrap();
    assert!(query.contains("<d:literal>%&lt;x&gt;&amp;%</d:literal>"), "{query}");
    assert_eq!(paths(&named(&server, "c\"d'").unwrap()), ["/a/c\"d'.txt"]);
    // What closes the query's own marks is only text.
    assert!(paths(&named(&server, "</d:literal></d:like>").unwrap()).is_empty());
    assert_eq!(queries(&server).len(), 4, "one query each: nothing was looked for twice");
}

/// A server that takes `\` for a letter like any other finds nothing with it: asked again with a
/// sign that stands for any letter, and only the names that hold what was typed are kept.
#[test]
fn a_server_without_the_escape_still_finds_the_signs() {
    let mut dav = files(&["/a/50%_net.ods", "/a/50 -net.ods", "/plan_2026.pdf", "/plan-2026.pdf"]);
    dav.no_escape = true;
    let server = serving(dav);
    assert_eq!(paths(&named(&server, "50%_net").unwrap()), ["/a/50%_net.ods"]);
    assert_eq!(queries(&server).len(), 2);
    assert_eq!(paths(&named(&server, "plan_2026").unwrap()), ["/plan_2026.pdf"]);
    // Without such a sign nothing is asked twice.
    let before = queries(&server).len();
    assert!(paths(&named(&server, "nothing").unwrap()).is_empty());
    assert_eq!(queries(&server).len(), before + 1);
}

#[test]
fn a_name_too_short_or_too_long_is_never_looked_for() {
    let server = serving(files(&["/a.txt"]));
    for term in ["", " ", "a", "\u{0}\n", &"x".repeat(101)] {
        assert!(named(&server, term).is_err(), "{term:?}");
    }
    assert!(server.calls().is_empty(), "nothing sent");
}

/// An answer that names what isn't the user's, or climbs out of their files, is left out.
#[test]
fn what_is_found_outside_the_users_files_is_left_out() {
    let mut xml = String::from(r#"<?xml version="1.0"?><d:multistatus xmlns:d="DAV:">"#);
    for href in [
        "/remote.php/dav/files/ana/",
        "/remote.php/dav/files/bob/contrat.pdf",
        "/remote.php/dav/files/anabel/contrat.pdf",
        "/remote.php/dav/files/ana/../bob/contrat.pdf",
        "/remote.php/dav/files/ana/%2e%2e/contrat.pdf",
        "/remote.php/dav/files/ana/a/%2e%2e%2fcontrat.pdf",
        "/remote.php/dav/files/ana/a%5Ccontrat.pdf",
        "https://elsewhere.example/remote.php/dav/files/bob/contrat.pdf",
        "/remote.php/dav/files/ana/ok/contrat.pdf",
        "/remote.php/dav/files/ana/ok/contrat.pdf",
    ] {
        xml.push_str(&format!(
            "<d:response><d:href>{href}</d:href><d:propstat><d:prop><d:resourcetype/></d:prop><d:status>HTTP/1.1 200 OK</d:status></d:propstat></d:response>"
        ));
    }
    xml.push_str("</d:multistatus>");
    assert_eq!(paths(&files_found_of(&xml, "/remote.php/dav/files/ana", FOUND_MAX)), ["/ok/contrat.pdf"], "once");
    let server = serving(files(&["/a.txt"]));
    for of in [Place::Named("contrat".into()), Place::Recent, Place::Favorites] {
        server.data.lock().unwrap().next.push_back((207, xml.clone()));
        assert_eq!(paths(&signed_in(&server.base).dav_find(&of).unwrap()), ["/ok/contrat.pdf"], "{of:?}");
    }
    assert!(files_found_of("<x", "/r", FOUND_MAX).entries.is_empty());
}

/// A server without the search (405, 501) is told from one that failed; its favorites the same.
#[test]
fn a_server_without_a_search_is_told() {
    let server = serving(files(&["/a.txt"]));
    for status in [405, 501] {
        server.data.lock().unwrap().dav.refuse_queries = Some(status);
        assert_eq!(named(&server, "contrat"), Err(NextcloudError::Failed(NO_SEARCH.into())), "{status}");
        assert_eq!(signed_in(&server.base).dav_find(&Place::Recent), Err(NextcloudError::Failed(NO_SEARCH.into())), "{status}");
        assert_eq!(signed_in(&server.base).dav_find(&Place::Favorites), Err(NextcloudError::Failed(NO_FAVORITES.into())), "{status}");
    }
    server.data.lock().unwrap().dav.refuse_queries = Some(500);
    assert!(matches!(named(&server, "contrat"), Err(NextcloudError::Refused { status: 500, .. })));
    server.data.lock().unwrap().dav.refuse_queries = Some(503);
    assert!(matches!(named(&server, "contrat"), Err(NextcloudError::Busy { .. })));
    // A folder is still listed.
    assert_eq!(paths(&signed_in(&server.base).dav_list("/").unwrap()), ["/a.txt"]);
}

#[test]
fn the_recent_files_come_newest_first_without_folders() {
    let many: Vec<String> = (0..RECENT_MAX + 10).map(|i| format!("/Notes/{i:03}.txt")).collect();
    let server = serving(files(&many.iter().map(String::as_str).collect::<Vec<_>>()));
    let recent = signed_in(&server.base).dav_find(&Place::Recent).unwrap();
    assert_eq!(recent.entries.len(), RECENT_MAX);
    assert_eq!(paths(&recent).first(), many.last().map(String::as_str).as_ref());
    assert!(recent.entries.windows(2).all(|w| w[0].modified > w[1].modified), "newest first");
    assert!(recent.entries.iter().all(|e| !e.folder) && !recent.more, "the last ones are all that's asked");
    // A server that answers out of order, or with folders, is put right.
    let answer = |path: &str, day: u32, kind: &str| {
        format!(
            "<d:response><d:href>/remote.php/dav/files/ana{path}</d:href><d:propstat><d:prop><d:resourcetype>{kind}</d:resourcetype>\
             <d:getlastmodified>{} Dec 2026 09:30:00 GMT</d:getlastmodified></d:prop><d:status>HTTP/1.1 200 OK</d:status></d:propstat></d:response>",
            ["Mon, 07", "Tue, 08", "Wed, 09"][day as usize]
        )
    };
    let xml = format!(
        r#"<d:multistatus xmlns:d="DAV:">{}{}{}</d:multistatus>"#,
        answer("/old.txt", 0, ""),
        answer("/new.txt", 2, ""),
        answer("/Folder", 1, "<d:collection/>")
    );
    server.data.lock().unwrap().next.push_back((207, xml));
    assert_eq!(paths(&signed_in(&server.base).dav_find(&Place::Recent).unwrap()), ["/new.txt", "/old.txt"]);
}

#[test]
fn the_favorites_are_files_and_folders_wherever_they_are() {
    let mut dav = files(&["/Clients/Studio/plan.pdf", "/Clients/notes.txt", "/budget.ods"]);
    dav.starred.insert("/Clients/Studio".into());
    dav.starred.insert("/budget.ods".into());
    let server = serving(dav);
    let starred = signed_in(&server.base).dav_find(&Place::Favorites).unwrap();
    assert_eq!(paths(&starred), ["/Clients/Studio", "/budget.ods"], "folders first");
    assert!(starred.entries[0].folder && starred.entries.iter().all(|e| e.favorite));
    assert_eq!(server.calls().last().unwrap().route(), "REPORT /remote.php/dav/files/ana");
    // The star shows in the folder's own list too.
    let root = signed_in(&server.base).dav_list("/").unwrap();
    assert_eq!(root.entries.iter().map(|e| (e.name.as_str(), e.favorite)).collect::<Vec<_>>(), [("Clients", false), ("budget.ods", true)]);
}

#[test]
fn past_two_hundred_found_there_are_more() {
    let many: Vec<String> = (0..=FOUND_MAX).map(|i| format!("/f{i:03}.txt")).collect();
    let server = serving(files(&many.iter().map(String::as_str).collect::<Vec<_>>()));
    let found = named(&server, ".txt").unwrap();
    assert_eq!(found.entries.len(), FOUND_MAX);
    assert!(found.more);
    assert!(!paths(&found).contains(&"/f000.txt"), "the oldest is the one left out");
    let exact = named(&server, "f1").unwrap();
    assert!(exact.entries.len() == 100 && !exact.more);
    // A server that answers past what was asked is cut as well.
    let mut xml = String::from(r#"<d:multistatus xmlns:d="DAV:">"#);
    for i in 0..1_000 {
        xml.push_str(&format!("<d:response><d:href>/r/{i}</d:href></d:response>"));
    }
    xml.push_str("</d:multistatus>");
    let cut = files_found_of(&xml, "/r", FOUND_MAX);
    assert!(cut.entries.len() == FOUND_MAX && cut.more);
}

/// The user's files are named by their id, under the path the server is installed at.
#[test]
fn a_search_keeps_to_the_users_own_files() {
    let data = Data { dav: files(&["/plan.pdf"]), under: "/nextcloud".into(), user_id: Some("ana lima@studio.example".into()), ..Data::default() };
    let server = fake_nextcloud::serve(data);
    let n = signed_in(&format!("{}/nextcloud", server.base)).with_user_id("ana lima@studio.example");
    for of in [Place::Named("plan".into()), Place::Recent] {
        assert_eq!(paths(&n.dav_find(&of).unwrap()), ["/plan.pdf"], "{of:?}");
        let query = queries(&server).pop().unwrap();
        assert!(query.contains("<d:href>/files/ana%20lima@studio.example</d:href>") && query.contains("<d:depth>infinity</d:depth>"), "{query}");
    }
    assert!(server.calls().iter().all(|c| c.target == "/nextcloud/remote.php/dav/"));
}

#[test]
fn what_is_looked_for_is_never_logged() {
    let server = serving(files(&["/Salaires/bulletin.pdf"]));
    let port = server.base.rsplit(':').next().unwrap().to_string();
    let tap = crate::fakes::logs::tap(move |l| l.contains(&port));
    assert_eq!(named(&server, "bulletin").unwrap().entries.len(), 1);
    signed_in(&server.base).dav_find(&Place::Favorites).unwrap();
    server.data.lock().unwrap().dav.refuse_queries = Some(500);
    assert!(named(&server, "bulletin").is_err());
    let lines = tap.lines();
    assert!(lines.iter().any(|l| l.contains("webdav search") && l.contains("207")), "{lines:?}");
    assert!(!lines.iter().any(|l| l.contains("bulletin") || l.contains("Salaires")), "{lines:?}");
}
