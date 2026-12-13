// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Tests of a folder of the user's files listed, of public links made, read, changed and taken
//! off, of a copy downloaded in memory and of a big file put up, over the fake server; and of the
//! listing, a share and the sharing settings read from answers a server could send.

use std::path::PathBuf;

use quatrelle_model::job::cloud::{COPY_MAX, LINK_LOOSER, LinkId, LinkPolicy, LinkRights, PasswordChange, valid_share_token};
use serde_json::json;

use super::*;
use crate::fake_nextcloud::{self, APP_PASSWORD, Data, Files, LOGIN, LinkRules, Server, Share};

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

// Public links.

/// The path of the shares on the fake.
const SHARES: &str = "/ocs/v2.php/apps/files_sharing/api/v1/shares";

/// Links allowed, with no rule.
fn open_rules() -> LinkRules {
    LinkRules { allowed: true, ..LinkRules::default() }
}

fn sharing(rules: LinkRules) -> Server {
    fake_nextcloud::serve(Data { dav: documents(), links: rules, ..Data::default() })
}

const DEVIS: &str = "/Documents/Devis 2026.pdf";

/// The form of the last request, as the fake noted it.
fn last_form(server: &Server) -> Vec<(String, String)> {
    server.calls().into_iter().last().unwrap().form
}

fn field<'a>(form: &'a [(String, String)], name: &str) -> Option<&'a str> {
    form.iter().find(|(k, _)| k == name).map(|(_, v)| v.as_str())
}

#[test]
fn the_policy_is_read_from_the_capabilities() {
    let server = sharing(LinkRules { password_enforced: true, expire_days: Some(30), expire_enforced: true, ..open_rules() });
    let links = signed_in(&server.base).capabilities().unwrap().links;
    assert_eq!(links, LinkPolicy { allowed: true, password_enforced: true, password_asked: false, expire_days: Some(30), expire_enforced: true });
    let server = sharing(LinkRules { password_asked: true, ..open_rules() });
    let links = signed_in(&server.base).capabilities().unwrap().links;
    assert_eq!(links, LinkPolicy { allowed: true, password_asked: true, ..LinkPolicy::default() });
    // Days written as a text; an end offered but not required.
    let caps = json!({"capabilities": {"files_sharing": {"api_enabled": true, "public": {"enabled": true,
        "password": {"enforced": false, "askForOptionalPassword": false},
        "expire_date": {"enabled": true, "days": "7", "enforced": false}}}}});
    assert_eq!(link_policy_of(&caps), LinkPolicy { allowed: true, expire_days: Some(7), ..LinkPolicy::default() });
    // An end that isn't on says no days; days past a hundred years are a hundred years.
    let caps = json!({"capabilities": {"files_sharing": {"public": {"enabled": true, "expire_date": {"enabled": false, "days": 3}}}}});
    assert_eq!(link_policy_of(&caps).expire_days, None);
    let caps = json!({"capabilities": {"files_sharing": {"public": {"enabled": true, "expire_date": {"enabled": true, "days": u64::MAX}}}}});
    assert_eq!(link_policy_of(&caps).expire_days, Some(36_500));
}

#[test]
fn capabilities_without_files_sharing_allow_no_link() {
    assert_eq!(link_policy_of(&json!({"capabilities": {"core": {"pollinterval": 60}}})), LinkPolicy::default());
    assert_eq!(link_policy_of(&json!("junk")), LinkPolicy::default());
    let off = json!({"capabilities": {"files_sharing": {"api_enabled": false, "public": {"enabled": true}}}});
    assert_eq!(link_policy_of(&off), LinkPolicy::default());
    let no_links = json!({"capabilities": {"files_sharing": {"api_enabled": true, "public": {"enabled": false}}}});
    assert_eq!(link_policy_of(&no_links), LinkPolicy::default());
    // The fake with links off says so too.
    let server = sharing(LinkRules::default());
    assert_eq!(signed_in(&server.base).capabilities().unwrap().links, LinkPolicy::default());
}

#[test]
fn a_link_is_made_read_only_by_default() {
    let mut files = documents();
    files.files.insert("/Documents/Été #1 + 50% & co.pdf".into(), "x".into());
    let server = fake_nextcloud::serve(Data { dav: files, links: open_rules(), ..Data::default() });
    let n = signed_in(&server.base);
    let got = n.link_create(DEVIS, "Quote 118", &LinkRights::default(), None).unwrap();
    assert_eq!(got.at.path, DEVIS);
    assert!(valid_share_token(&got.at.token), "{got:?}");
    assert_eq!(got.rights, LinkRights::default());
    assert!(!got.protected);
    let call = server.calls().into_iter().last().unwrap();
    assert_eq!(call.route(), format!("POST {SHARES}"));
    for (name, value) in [("shareType", "3"), ("permissions", "1"), ("label", "Quote 118"), ("path", DEVIS)] {
        assert_eq!(field(&call.form, name), Some(value), "{name}: {:?}", call.form);
    }
    for name in ["expireDate", "password", "attributes", "note"] {
        assert_eq!(field(&call.form, name), None, "{name}");
    }
    // A name with signs goes in the path as it is.
    let odd = n.link_create("/Documents/Été #1 + 50% & co.pdf", "x", &LinkRights::default(), None).unwrap();
    assert_eq!(odd.at.path, "/Documents/Été #1 + 50% & co.pdf");
    assert_eq!(field(&last_form(&server), "path"), Some("/Documents/Été #1 + 50% & co.pdf"));
}

#[test]
fn a_link_can_edit_forbid_download_expire_and_keep_a_note() {
    let server = sharing(open_rules());
    let n = signed_in(&server.base);
    let rights = LinkRights { edit: true, no_download: true, expires: Some("2099-01-10".into()), note: "Page 3 is new".into() };
    let got = n.link_create(DEVIS, "Quote", &rights, None).unwrap();
    assert_eq!(got.rights, rights);
    let form = last_form(&server);
    assert_eq!(field(&form, "permissions"), Some("3"));
    assert_eq!(field(&form, "expireDate"), Some("2099-01-10"));
    assert_eq!(field(&form, "note"), Some("Page 3 is new"));
    assert_eq!(field(&form, "attributes"), Some(r#"[{"scope":"permissions","key":"download","value":false}]"#));
    // Back to the defaults: everything is said, an end and a note taken away sent empty.
    server.data.lock().unwrap().calls.clear();
    let set = n.link_set(&got.at, &LinkRights::default(), &PasswordChange::Keep).unwrap();
    assert_eq!(set.rights, LinkRights::default());
    assert_eq!(set.at, got.at);
    let id = got.at.id;
    assert_eq!(server.routes(), [format!("GET {SHARES}/{id}"), format!("PUT {SHARES}/{id}")]);
    let form = last_form(&server);
    assert_eq!(field(&form, "permissions"), Some("1"));
    assert_eq!(field(&form, "expireDate"), Some(""));
    assert_eq!(field(&form, "note"), Some(""));
    assert_eq!(field(&form, "attributes"), Some(r#"[{"scope":"permissions","key":"download","value":true}]"#));
    assert_eq!(field(&form, "password"), None);
    // A note too long or a date that isn't one is refused before anything is sent.
    let calls = server.calls().len();
    let long = LinkRights { note: "x".repeat(1_001), ..LinkRights::default() };
    assert!(n.link_create(DEVIS, "Quote", &long, None).is_err());
    let bad_day = LinkRights { expires: Some("2099-02-30".into()), ..LinkRights::default() };
    assert!(n.link_create(DEVIS, "Quote", &bad_day, None).is_err());
    assert_eq!(server.calls().len(), calls);
}

#[test]
fn a_password_is_sent_and_never_logged() {
    let server = sharing(open_rules());
    let port = server.base.rsplit(':').next().unwrap().to_string();
    let tap = crate::fakes::logs::tap(move |l| l.contains(&port));
    let n = signed_in(&server.base);
    let first = "Sesame-2027-kQ";
    let got = n.link_create(DEVIS, "Quote", &LinkRights::default(), Some(&Secret(first.into()))).unwrap();
    assert!(got.protected);
    assert!(server.data.lock().unwrap().link_password_is(got.at.id, first));
    assert_eq!(field(&last_form(&server), "password"), Some("<redacted>"));
    let second = "Other-Pass-9zX";
    let set = n.link_set(&got.at, &LinkRights::default(), &PasswordChange::Set(Secret(second.into()))).unwrap();
    assert!(set.protected);
    assert!(server.data.lock().unwrap().link_password_is(got.at.id, second));
    let removed = n.link_set(&got.at, &LinkRights::default(), &PasswordChange::Remove).unwrap();
    assert!(!removed.protected);
    let lines = tap.lines();
    assert!(lines.iter().any(|l| l.contains("share link") && l.contains("200")), "{lines:?}");
    let seen = format!("{lines:?} {:?} {:?}", server.calls(), server.data.lock().unwrap().bodies);
    assert!(!seen.contains(first) && !seen.contains(second), "a password in the log");
    assert!(!lines.iter().any(|l| l.contains("Documents") || l.contains("talk chat")), "{lines:?}");
}

#[test]
fn a_server_that_ignores_a_limit_loses_the_link() {
    let server = sharing(LinkRules { ignore_attributes: true, ..open_rules() });
    let n = signed_in(&server.base);
    let rights = LinkRights { no_download: true, ..LinkRights::default() };
    let err = n.link_create(DEVIS, "Quote", &rights, None).unwrap_err();
    assert_eq!(err, NextcloudError::Failed(LINK_LOOSER.into()));
    assert_eq!(server.routes()[2..], [format!("GET {SHARES}/100"), format!("DELETE {SHARES}/100")]);
    assert!(server.data.lock().unwrap().dav.public.iter().all(|s| s.gone));
    // The same when a change isn't kept.
    let got = n.link_create(DEVIS, "Quote", &LinkRights::default(), None).unwrap();
    assert_eq!(n.link_set(&got.at, &rights, &PasswordChange::Keep).unwrap_err(), NextcloudError::Failed(LINK_LOOSER.into()));
    assert!(server.routes().ends_with(&[format!("PUT {SHARES}/101"), format!("GET {SHARES}/101"), format!("DELETE {SHARES}/101")]));
    assert!(server.data.lock().unwrap().dav.public.iter().all(|s| s.gone));
}

/// What the fake answers to the look at a file before its link is made.
fn a_file_answer() -> (u16, String) {
    (207, answer(&[("/remote.php/dav/files/ana/Documents/Devis%202026.pdf", "RGDNVW")]))
}

#[test]
fn an_answer_that_cant_be_read_loses_the_link() {
    let server = sharing(open_rules());
    let answer = json!({"ocs": {"meta": {"statuscode": 200}, "data": {"id": 100, "share_type": 3, "token": "bad token!"}}});
    server.data.lock().unwrap().next.extend([a_file_answer(), (200, answer.to_string())]);
    assert!(signed_in(&server.base).link_create(DEVIS, "Quote", &LinkRights::default(), None).is_err());
    assert_eq!(
        server.routes(),
        ["PROPFIND /remote.php/dav/files/ana/Documents/Devis%202026.pdf".to_string(), format!("POST {SHARES}"), format!("DELETE {SHARES}/100")]
    );
}

#[test]
fn a_link_made_and_unreadable_that_cant_be_taken_off_is_not_said_taken_off() {
    let server = sharing(open_rules());
    let answer = json!({"ocs": {"meta": {"statuscode": 200}, "data": {"id": 100, "share_type": 3, "token": "abc123", "path": "/other.pdf", "item_type": "file"}}});
    server.data.lock().unwrap().next.extend([a_file_answer(), (200, answer.to_string()), (502, String::new())]);
    let err = signed_in(&server.base).link_create(DEVIS, "Quote", &LinkRights::default(), None).unwrap_err();
    let NextcloudError::LinkLeftOpen { link, message } = &err else { panic!("{err:?}") };
    assert_eq!(*link, LinkId { id: 100, token: "abc123".into(), path: DEVIS.into() });
    assert!(!message.contains("it was taken off") && message.contains("remove it in Nextcloud"), "{message}");
}

#[test]
fn a_link_more_open_than_asked_that_cant_be_taken_off_is_kept_with_its_id() {
    let server = sharing(open_rules());
    let n = signed_in(&server.base);
    let link = Share::link(102, DEVIS);
    let share = |permissions: u64| {
        let data = json!({"id": 102, "share_type": 3, "token": link.token, "path": DEVIS, "item_type": "file", "permissions": permissions});
        json!({"ocs": {"meta": {"statuscode": 200}, "data": data}}).to_string()
    };
    // The check, the change that left the link open to edit, the check of the take-off, which fails.
    server.data.lock().unwrap().next.extend([(200, share(1)), (200, share(3)), (200, share(3)), (502, String::new())]);
    let at = LinkId { id: 102, token: link.token.clone(), path: DEVIS.into() };
    let err = n.link_set(&at, &LinkRights::default(), &PasswordChange::Keep).unwrap_err();
    let NextcloudError::LinkLeftOpen { link: kept, message } = &err else { panic!("{err:?}") };
    assert_eq!(*kept, at);
    assert!(message.contains("couldn't be taken off"), "{message}");
}

#[test]
fn changing_creating_or_deleting_is_more_open_than_reading_sharing_is_not() {
    let share =
        |permissions: u64| json!({"id": 5, "share_type": 3, "token": "abc", "path": "/a.pdf", "item_type": "file", "permissions": permissions});
    // A real server adds sharing (16) to a link it can read when sharing with other servers is
    // allowed: the link stays read-only.
    for read_only in [1, 17] {
        assert!(!link_of(&share(read_only)).unwrap().rights.edit, "{read_only}");
    }
    for more in [2, 3, 5, 9, 19, 31] {
        assert!(link_of(&share(more)).unwrap().rights.edit, "{more}");
    }
}

#[test]
fn a_folder_is_never_shared_not_even_for_a_moment() {
    let server = sharing(open_rules());
    let err = signed_in(&server.base).link_create("/Documents/Contrats", "Quote", &LinkRights::default(), None).unwrap_err();
    assert!(matches!(err, NextcloudError::Failed(_)), "{err:?}");
    assert!(server.routes().iter().all(|r| !r.starts_with("POST ")), "{:?}", server.routes());
    assert!(server.data.lock().unwrap().dav.public.is_empty());
}

#[test]
fn links_forbidden_or_unshareable_are_said() {
    let n_of = |server: &Server| signed_in(&server.base);
    let server = sharing(LinkRules::default());
    let err = n_of(&server).link_create(DEVIS, "Quote", &LinkRights::default(), None).unwrap_err();
    assert!(matches!(err, NextcloudError::Refused { status: 403, .. }), "{err:?}");
    let mut files = documents();
    files.perms.insert(DEVIS.into(), "G".into());
    let server = fake_nextcloud::serve(Data { dav: files, links: open_rules(), ..Data::default() });
    let err = n_of(&server).link_create(DEVIS, "Quote", &LinkRights::default(), None).unwrap_err();
    assert!(matches!(err, NextcloudError::Refused { status: 404, .. }), "{err:?}");
    let err = n_of(&server).link_create("/Documents/gone.pdf", "Quote", &LinkRights::default(), None).unwrap_err();
    assert!(matches!(err, NextcloudError::Refused { status: 404, .. }), "{err:?}");
    // A rule of the server, in its words.
    let server = sharing(LinkRules { password_enforced: true, ..open_rules() });
    let err = n_of(&server).link_create(DEVIS, "Quote", &LinkRights::default(), None).unwrap_err();
    assert_eq!(err, NextcloudError::Refused { status: 400, message: "Passwords are enforced for link and mail shares".into() });
    let err = n_of(&server).link_create(DEVIS, "Quote", &LinkRights::default(), Some(&Secret("short".into()))).unwrap_err();
    assert!(matches!(&err, NextcloudError::Refused { status: 400, message } if message.contains("8 characters")), "{err:?}");
    // An end past what the server takes.
    let server = sharing(LinkRules { expire_days: Some(30), expire_enforced: true, ..open_rules() });
    let far = LinkRights { expires: Some("2099-01-10".into()), ..LinkRights::default() };
    let err = n_of(&server).link_create(DEVIS, "Quote", &far, None).unwrap_err();
    assert!(matches!(err, NextcloudError::Refused { status: 400, .. }), "{err:?}");
    // With no end asked, the server's own is kept and said.
    let got = n_of(&server).link_create(DEVIS, "Quote", &LinkRights::default(), None).unwrap();
    assert!(got.rights.expires.is_some(), "{got:?}");
}

#[test]
fn a_change_checks_the_link_first() {
    let mut files = documents();
    let user = Share { kind: 0, ..Share::link(100, DEVIS) };
    let folder = Share { folder: true, ..Share::link(101, "/Documents") };
    let link = Share::link(102, DEVIS);
    files.public = vec![user.clone(), folder.clone(), link.clone()];
    let server = fake_nextcloud::serve(Data { dav: files, links: open_rules(), ..Data::default() });
    let n = signed_in(&server.base);
    let not_ours = NextcloudError::Failed("This isn't the link Quatrelle made".into());
    let id = |s: &Share| LinkId { id: s.id, token: s.token.clone(), path: s.path.clone() };
    let others = [
        id(&user),
        id(&folder),
        LinkId { token: "AnotherToken".into(), ..id(&link) },
        LinkId { path: "/Documents/a.txt".into(), ..id(&link) },
        LinkId { path: "/Documents/../Documents/Devis 2026.pdf".into(), ..id(&link) },
    ];
    for other in &others {
        assert_eq!(n.link_check(other).unwrap_err(), not_ours, "{other:?}");
        assert_eq!(n.link_set(other, &LinkRights::default(), &PasswordChange::Remove).unwrap_err(), not_ours, "{other:?}");
        assert_eq!(n.link_delete(other).unwrap_err(), not_ours, "{other:?}");
    }
    assert!(server.routes().iter().all(|r| r.starts_with("GET ")), "{:?}", server.routes());
    assert!(server.data.lock().unwrap().dav.public.iter().all(|s| !s.gone));
    // The link itself is read: a path written without its leading slash is the same.
    let checked = n.link_check(&LinkId { path: "Documents/Devis 2026.pdf".into(), ..id(&link) }).unwrap();
    assert_eq!(checked.at, id(&link));
}

#[test]
fn a_delete_of_a_gone_link_is_a_success() {
    let server = sharing(open_rules());
    let n = signed_in(&server.base);
    let got = n.link_create(DEVIS, "Quote", &LinkRights::default(), None).unwrap();
    n.link_delete(&got.at).unwrap();
    assert!(server.data.lock().unwrap().dav.public.iter().all(|s| s.gone));
    // Gone already: the check says 404.
    n.link_delete(&got.at).unwrap();
    // Gone between the check and the delete.
    let got = n.link_create(DEVIS, "Quote", &LinkRights::default(), None).unwrap();
    let read = json!({"ocs": {"meta": {"statuscode": 200}, "data": [{"id": got.at.id, "share_type": 3, "token": got.at.token,
        "path": DEVIS, "item_type": "file", "permissions": 1}]}});
    let gone = json!({"ocs": {"meta": {"statuscode": 404, "message": "Wrong share ID, share does not exist"}, "data": []}});
    server.data.lock().unwrap().next.extend([(200, read.to_string()), (404, gone.to_string())]);
    n.link_delete(&got.at).unwrap();
    // Another refusal is said.
    server.data.lock().unwrap().next.extend([(200, read.to_string()), (403, gone.to_string())]);
    assert!(matches!(n.link_delete(&got.at), Err(NextcloudError::Refused { status: 403, .. })));
}

#[test]
fn share_answers_of_every_shape_are_read() {
    let base = json!({"id": "42", "share_type": 3, "token": "Ab_9-z", "path": "/Documents/Devis.pdf", "item_type": "file",
        "permissions": 1, "expiration": "2027-01-10 00:00:00", "password": null, "note": "n", "label": "l"});
    let with = |changes: serde_json::Value| {
        let mut v = base.clone();
        for (k, x) in changes.as_object().unwrap() {
            v[k] = x.clone();
        }
        link_of(&v)
    };
    let got = link_of(&base).unwrap();
    assert_eq!(got.at, LinkId { id: 42, token: "Ab_9-z".into(), path: "/Documents/Devis.pdf".into() });
    assert_eq!(got.rights, LinkRights { edit: false, no_download: false, expires: Some("2027-01-10".into()), note: "n".into() });
    assert!(!got.protected);
    assert_eq!(with(json!({"id": 42})).unwrap().at.id, 42);
    assert_eq!(with(json!({"share_type": "3"})).unwrap().at.id, 42);
    // Ends.
    assert_eq!(with(json!({"expiration": "2027-01-10"})).unwrap().rights.expires.as_deref(), Some("2027-01-10"));
    assert_eq!(with(json!({"expiration": null})).unwrap().rights.expires, None);
    assert_eq!(with(json!({"expiration": "junk"})).unwrap().rights.expires, None);
    assert_eq!(with(json!({"expiration": "2027-13-10 00:00:00"})).unwrap().rights.expires, None);
    assert_eq!(with(json!({"expiration": "2027-01-1é"})).unwrap().rights.expires, None);
    // Attributes: as a text, as a list, before Nextcloud 30, absent, or allowing.
    let forbid = r#"[{"scope":"permissions","key":"download","value":false}]"#;
    assert!(with(json!({"attributes": forbid})).unwrap().rights.no_download);
    assert!(with(json!({"attributes": serde_json::from_str::<serde_json::Value>(forbid).unwrap()})).unwrap().rights.no_download);
    assert!(with(json!({"attributes": r#"[{"scope":"permissions","key":"download","enabled":false}]"#})).unwrap().rights.no_download);
    assert!(!with(json!({"attributes": null})).unwrap().rights.no_download);
    assert!(!with(json!({"attributes": "not json"})).unwrap().rights.no_download);
    assert!(!with(json!({"attributes": r#"[{"scope":"permissions","key":"download","value":"no"}]"#})).unwrap().rights.no_download);
    let both = r#"[{"scope":"permissions","key":"download","value":false},{"scope":"permissions","key":"download","value":true}]"#;
    assert!(!with(json!({"attributes": both})).unwrap().rights.no_download);
    // Permissions, password, note.
    assert!(with(json!({"permissions": 3})).unwrap().rights.edit);
    assert!(with(json!({"permissions": null})).unwrap().rights.edit, "permissions unknown: taken as more open");
    assert!(with(json!({"password": "redacted"})).unwrap().protected);
    assert!(!with(json!({"password": ""})).unwrap().protected);
    assert_eq!(with(json!({"note": "é".repeat(5_000)})).unwrap().rights.note.chars().count(), 1_000);
    // Not a link to a file, or not readable.
    for wrong in [
        json!({"share_type": 0}),
        json!({"share_type": 10}),
        json!({"item_type": "folder"}),
        json!({"id": "4x"}),
        json!({"id": -1}),
        json!({"token": "a b"}),
        json!({"token": "x".repeat(65)}),
        json!({"path": "/Documents/../../etc"}),
        json!({"path": ""}),
        json!({"path": 7}),
    ] {
        assert_eq!(with(wrong.clone()), None, "{wrong}");
    }
    assert_eq!(link_of(&json!([])), None);
    assert_eq!(link_of(&json!("junk")), None);
}

/// A folder of this test's own in the temporary folder, empty.
fn scratch(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("quatrelle-cloud-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

#[test]
fn a_copy_comes_in_memory_within_its_cap() {
    let mut files = documents();
    let big = usize::try_from(COPY_MAX).unwrap() + 1;
    files.files.insert("/Documents/big.bin".into(), "x".repeat(big));
    let server = serving(files);
    let n = signed_in(&server.base);
    assert_eq!(n.dav_get_bytes(DEVIS, COPY_MAX).unwrap(), b"the quote");
    assert_eq!(n.dav_get_bytes("/Documents/big.bin", COPY_MAX), Err(NextcloudError::TooBig));
    assert_eq!(n.dav_get_bytes(DEVIS, 8), Err(NextcloudError::TooBig));
    assert!(matches!(n.dav_get_bytes("/Documents/none.pdf", COPY_MAX), Err(NextcloudError::Refused { status: 404, .. })));
    assert!(n.dav_get_bytes("/Documents/../x", COPY_MAX).is_err());
}

#[test]
fn a_big_file_goes_up_under_a_free_name() {
    let dir = scratch("upload");
    let from = dir.join("x.bin");
    std::fs::write(&from, "big").unwrap();
    // The folder is made when it is missing.
    let server = serving(documents());
    let n = signed_in(&server.base);
    assert_eq!(n.cloud_upload(&from, "Sent attachments").unwrap(), "/Sent attachments/x.bin");
    assert!(server.routes().iter().any(|r| r == "MKCOL /remote.php/dav/files/ana/Sent%20attachments"), "{:?}", server.routes());
    // A name taken gets a number, never the file that is there.
    assert_eq!(n.cloud_upload(&from, "/Sent attachments").unwrap(), "/Sent attachments/x (2).bin");
    let data = server.data.lock().unwrap();
    assert_eq!(data.dav.files.get("/Sent attachments/x (2).bin").map(String::as_str), Some("big"));
    drop(data);
    // Past the cap, nothing is made.
    let huge = dir.join("huge.bin");
    std::fs::File::create(&huge).unwrap().set_len(MAX_UPLOAD + 1).unwrap();
    let calls = server.calls().len();
    assert_eq!(n.cloud_upload(&huge, "Elsewhere"), Err(NextcloudError::TooBig));
    assert_eq!(server.calls().len(), calls);
    assert!(n.cloud_upload(&from, "../up").is_err());
    let _ = std::fs::remove_dir_all(&dir);
}
