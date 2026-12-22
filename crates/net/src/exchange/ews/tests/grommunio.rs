// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Tests of the EWS transport against the fake's grommunio variant, beside Exchange's answers:
//! where such a server answers otherwise than Exchange documents, and what Quatrelle makes of it.

use super::*;
use crate::fakes::fake_ews::{self, Data, Grommunio};

/// The fake server, as Exchange (`grommunio` false) or as grommunio, with `set` done to its data.
fn served(grommunio: bool, set: impl FnOnce(&mut Data)) -> fake_ews::Server {
    let mut d = Data::default();
    if grommunio {
        d.grommunio = Grommunio::all();
    }
    set(&mut d);
    fake_ews::serve(d)
}

fn signed_in(server: &fake_ews::Server) -> Client {
    let user = format!("{}\\{}", fake_ews::DOMAIN, fake_ews::USER);
    Client::connect(&server.url, &user, fake_ews::PASSWORD, "riley@contoso.example").unwrap()
}

/// An opaque-signed message (`application/pkcs7-mime`, signed data) that a server gives back
/// without its `smime-type` (grommunio drops it, and its name) stays a signed message: never
/// taken for an encrypted one, which would be decrypted.
#[test]
fn an_opaque_signed_message_stays_signed_when_the_server_drops_its_type() {
    let cms = [0x30, 0x80, 0x06, 0x09, 0x2A, 0x86, 0x48, 0x86, 0xF7, 0x0D, 0x01, 0x07, 0x02, 0xA0, 0x80, 0, 0, 0, 0];
    for grommunio in [false, true] {
        let raw = format!(
            "From: Ana <ana@example.org>\r\nTo: riley@contoso.example\r\nSubject: Signed\r\nMIME-Version: 1.0\r\n\
             Content-Type: application/pkcs7-mime; smime-type=signed-data; name=\"smime.p7m\"\r\nContent-Transfer-Encoding: base64\r\n\
             Content-Disposition: attachment; filename=\"smime.p7m\"\r\n\r\n{}\r\n",
            crate::imap::base64(&cms)
        );
        let server = served(grommunio, |d| {
            let inbox = d.folder("Inbox", None, Some("inbox"), "IPF.Note");
            d.deliver(&inbox, raw.as_bytes(), false, "2026-11-29T21:00:00Z");
        });
        let c = signed_in(&server);
        let mut st = State::on_its_own();
        list_folders(&c, &mut st, "a1").unwrap();
        let store = crate::fake::tests_store(&format!("ews-opaque-{grommunio}"));
        sync_folder(&c, &mut st, &store, "a1", "INBOX", &SyncOptions { prefetch: 0, ..Default::default() }).unwrap();
        let key = store.load_folder("a1", "INBOX").unwrap().messages[0].key.clone();
        let (source, _) = fetch_body(&c, &mut st, &store, &key).unwrap();
        assert_eq!(String::from_utf8_lossy(&source).contains("smime-type"), !grommunio, "the server's own source");
        assert_eq!(mime::smime::protection(&source), mime::smime::Protection::Opaque(cms.to_vec()), "grommunio {grommunio}");
        let _ = std::fs::remove_dir_all(store.root());
    }
}

/// How many times the fake was asked this operation.
fn asked(server: &fake_ews::Server, op: &str) -> usize {
    server.data.lock().unwrap().calls.iter().filter(|c| c.as_str() == op).count()
}

/// A contact group is expanded by its item id as Exchange does. A server that refuses that
/// (grommunio: "no email address in request") is asked for the group itself: its members when it
/// says them (the one-off entries Outlook keeps in it), read so from then on; when it says them
/// neither way, they aren't known — said, and said again at once, without asking the server.
#[test]
fn a_contact_groups_members_come_however_the_server_says_them() {
    let members = vec![("Ana".to_string(), "ana@studio.example".to_string()), ("Bob".to_string(), "bob@studio.example".to_string())];
    for (grommunio, props) in [(false, false), (true, true), (true, false)] {
        let server = served(grommunio, |d| {
            d.grommunio.gives_member_props = props;
            d.contact_groups.push(("Equipe".into(), "AAMkGroup=".into()));
            d.list_members.push(("AAMkGroup=".into(), members.clone()));
        });
        let c = signed_in(&server);
        let got = c.expand_list("", Some("AAMkGroup="));
        if grommunio && !props {
            let said = got.err().map(|e| e.to_string()).unwrap_or_default();
            assert!(said.contains("contact group"), "the members aren't known: {said}");
            let before = server.data.lock().unwrap().calls.len();
            assert!(c.expand_list("", Some("AAMkGroup=")).is_err());
            assert_eq!(server.data.lock().unwrap().calls.len(), before, "not asked again this session");
            continue;
        }
        let (got, more, total) = got.unwrap();
        let addresses: Vec<&str> = got.iter().map(|a| a.address.as_str()).collect();
        assert_eq!(addresses, ["ana@studio.example", "bob@studio.example"], "grommunio {grommunio}");
        assert_eq!((more, total), (false, 2));
        let expands = asked(&server, "ExpandDL");
        assert_eq!(c.expand_list("", Some("AAMkGroup=")).unwrap().0.len(), 2);
        let again = asked(&server, "ExpandDL") - expands;
        assert_eq!(again, usize::from(!grommunio), "grommunio {grommunio}: a refused expansion isn't asked again");
    }
}

/// The directory searched by the start of a name: Exchange resolves it (`ResolveNames`). A
/// server that resolves only a whole address (grommunio) is asked the other documented way
/// (`FindPeople`), what it gives checked against the query; one that doesn't offer that either
/// finds nothing — no error, and not asked it again this session.
#[test]
fn the_directory_is_searched_by_the_start_of_a_name_however_the_server_answers() {
    for (grommunio, find_people) in [(false, true), (true, true), (true, false)] {
        let server = served(grommunio, |d| {
            d.grommunio.unknown_find_people &= !find_people;
            d.people = vec![("Ana Exemple".into(), "ana@contoso.example".into()), ("Bob Martin".into(), "bob@contoso.example".into())];
        });
        let c = signed_in(&server);
        let (found, _) = c.search_directory("an").unwrap();
        let names: Vec<&str> = found.iter().map(|a| a.address.as_str()).collect();
        let want: &[&str] = if find_people { &["ana@contoso.example"] } else { &[] };
        assert_eq!(names, want, "grommunio {grommunio}, FindPeople {find_people}");
        assert_eq!(asked(&server, "FindPeople"), usize::from(grommunio), "asked only when ResolveNames found nothing");
        let (again, _) = c.search_directory("bo").unwrap();
        assert_eq!(again.len(), usize::from(find_people));
        assert_eq!(
            asked(&server, "FindPeople"),
            if grommunio { if find_people { 2 } else { 1 } } else { 0 },
            "an operation not offered isn't asked again"
        );
        // A whole address is resolved everywhere.
        assert_eq!(c.search_directory("bob@contoso.example").unwrap().0.len(), 1);
    }
}

/// A recipient's automatic reply in a MailTip: as Exchange gives it (`ReplyBody`), or as
/// grommunio does (`OofState` and `OofReply`), which is read too; one said disabled is none (as
/// grommunio says it whatever the recipient's: nothing more can be told then).
#[test]
fn an_automatic_reply_is_read_however_the_tip_says_it() {
    for (grommunio, disabled, want) in [(false, false, "Away until Monday"), (true, false, "Away until Monday"), (true, true, "")] {
        let server = served(grommunio, |d| {
            d.grommunio.oof_always_disabled = disabled;
            d.mail_tips = vec![quatrelle_model::scheduling::MailTip {
                email: "ana@contoso.example".into(),
                automatic_replies: "Away until Monday".into(),
                ..Default::default()
            }];
        });
        let c = signed_in(&server);
        let tips = crate::ews_pim::mailtips::mail_tips(&c, "riley@contoso.example", &["ana@contoso.example".to_string()]).unwrap();
        let said = tips.iter().find(|t| t.email == "ana@contoso.example").map(|t| t.automatic_replies.as_str()).unwrap_or_default();
        assert_eq!(said, want, "grommunio {grommunio}, said disabled {disabled}");
    }
}

mod autocrypt;
mod contacts;
mod refusals;
mod rules;
mod tasks;
