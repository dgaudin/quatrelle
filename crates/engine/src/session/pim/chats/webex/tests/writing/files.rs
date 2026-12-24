// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Tests: the files shared, opened or saved, and the links for the Webex application.

use quatrelle_model::pim::teams::{FileOutcome, FileWhy};

use super::*;
use crate::{TalkSaved, TalkSavedHow, TeamsFileState, TeamsOpen};

fn get(s: &mut Session, more: Value) -> Result<Value, CmdError> {
    let mut params = json!({"message": SHARED, "attachment": FILE});
    params.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
    run(s, "webex.download", params)
}

fn ended(s: &mut Session, outcome: FileOutcome) {
    says(s, Said::File { chat: ROOF.into(), message: SHARED.into(), attachment: FILE.into(), outcome });
}

fn saved(path: &str) -> FileOutcome {
    FileOutcome::Saved { path: path.into() }
}

fn state(s: &Session) -> Option<TeamsFileState> {
    s.webex_file_state(SHARED, FILE)
}

fn open_folder(name: &str) -> String {
    crate::store::scratch_dir("open").unwrap().join(name).into_os_string().into_string().unwrap()
}

/// Asked once while it comes, then handed to the window once: opened, or shown in its folder when it
/// could run code, by the name it has on the disk.
#[test]
fn a_file_is_opened_when_it_can_be() {
    let mut s = writing("webex-write-file-open");
    assert_eq!(state(&s), None);
    let ways = [
        ("plan.pdf", TalkSavedHow::Open),
        ("plan.pdf.desktop", TalkSavedHow::Folder(TeamsOpen::CouldRun)),
        ("page.html", TalkSavedHow::Folder(TeamsOpen::CouldRun)),
        ("plan", TalkSavedHow::Folder(TeamsOpen::Unknown)),
    ];
    for (name, how) in ways {
        assert_eq!(get(&mut s, json!({})).unwrap(), json!({"asked": true}), "asked for each time");
        assert_eq!(get(&mut s, json!({})).unwrap(), json!({"asked": false}));
        let file = Asked::File { chat: ROOF.into(), message: SHARED.into(), attachment: FILE.into(), to: None, unscanned: false };
        assert_eq!((asked(&mut s), state(&s)), (vec![file], Some(TeamsFileState::Asked)));
        let path = open_folder(name);
        ended(&mut s, saved(&path));
        // Said twice, it is taken once.
        ended(&mut s, saved(&path));
        assert_eq!(state(&s), Some(TeamsFileState::Saved { path: path.clone() }));
        assert_eq!((s.take_webex_saved(), s.take_webex_saved()), (Some(TalkSaved { path, name: name.into(), how }), None));
    }
    done(s);
}

/// Saved only where it was asked to be: anywhere else, nothing is handed to the window.
#[test]
fn a_file_said_elsewhere_isnt_taken() {
    let mut s = writing("webex-write-file-elsewhere");
    ended(&mut s, saved(&open_folder("plan.pdf")));
    assert_eq!((state(&s), s.take_webex_saved()), (None, None), "not asked for");
    let deeper = open_folder("a/plan.pdf");
    let up = open_folder("../plan.pdf");
    let (wanted, other) = (at("plan.pdf"), at("other.pdf"));
    for (to, path) in [(None, "/etc/passwd"), (None, deeper.as_str()), (None, up.as_str()), (Some(&wanted), other.as_str())] {
        get(&mut s, to.map_or(json!({}), |to| json!({"to": to}))).unwrap();
        ended(&mut s, saved(path));
        assert_eq!(state(&s), Some(TeamsFileState::Failed { why: FileWhy::Refused, code: None }), "{path}");
        assert_eq!(s.take_webex_saved(), None);
    }
    get(&mut s, json!({"to": at("plan.pdf")})).unwrap();
    ended(&mut s, saved(&at("plan.pdf")));
    assert_eq!(s.take_webex_saved().map(|f| f.how), Some(TalkSavedHow::SavedAs));
    done(s);
}

/// What couldn't be checked is fetched only once that was said; Webex's code is kept in its shape only.
#[test]
fn an_unchecked_file_isnt_fetched_by_itself() {
    let mut s = writing("webex-write-file-unchecked");
    assert!(matches!(get(&mut s, json!({"unscanned": true})), Err(CmdError::Disabled(_))));
    get(&mut s, json!({})).unwrap();
    ended(&mut s, FileOutcome::Failed { why: FileWhy::Infected, code: Some("HTTP 410 <b>".into()) });
    assert_eq!(state(&s), Some(TeamsFileState::Failed { why: FileWhy::Infected, code: None }));
    assert!(get(&mut s, json!({"unscanned": true})).is_err(), "refused by the antivirus, it isn't fetched");
    get(&mut s, json!({})).unwrap();
    ended(&mut s, FileOutcome::Failed { why: FileWhy::Unscanned, code: Some("HTTP 428".into()) });
    assert_eq!(state(&s), Some(TeamsFileState::Failed { why: FileWhy::Unscanned, code: Some("HTTP 428".into()) }));
    assert!(asked(&mut s).iter().all(|j| matches!(j, Asked::File { unscanned: false, .. })));
    get(&mut s, json!({"unscanned": true})).unwrap();
    assert!(matches!(&asked(&mut s)[..], [Asked::File { unscanned: true, .. }]));
    done(s);
}

/// Only a file of a message of the open space, a few at a time.
#[test]
fn only_a_file_shown_is_fetched() {
    let mut s = writing("webex-write-file-shown");
    for (message, attachment) in [(MINE, FILE), (SHARED, "T3RoZXI"), ("TTk", FILE)] {
        assert!(run(&mut s, "webex.download", json!({"message": message, "attachment": attachment})).is_err(), "{message} {attachment}");
    }
    assert!(get(&mut s, json!({"to": at("a\nb")})).is_err());
    let file = |n: usize| ChatMessage { id: format!("Rk{n}"), ..s.webex_chats.message(SHARED).unwrap().clone() };
    let more: Vec<ChatMessage> = (0..9).map(file).collect();
    s.webex_chats.window.extend(more);
    for n in 0..8 {
        run(&mut s, "webex.download", json!({"message": format!("Rk{n}"), "attachment": FILE})).unwrap();
    }
    assert!(matches!(run(&mut s, "webex.download", json!({"message": "Rk8", "attachment": FILE})), Err(CmdError::Disabled(_))));
    assert_eq!(asked(&mut s).len(), 8);
    // A message deleted since shares nothing.
    s.webex_chats.window.iter_mut().for_each(|m| m.deleted = Some(9));
    assert!(get(&mut s, json!({})).is_err());
    done(s);
}

/// The application is given a link made of the other person's address alone, once; an address that says
/// more makes none.
#[test]
fn a_link_is_made_of_an_address_alone() {
    let mut s = writing("webex-write-link");
    let url = run(&mut s, "webex.openInWebex", json!({"chat": DIRECT})).unwrap();
    assert_eq!(url, json!({"url": "webexteams://im?email=karim@fabrikam.example"}));
    assert_eq!((s.take_webex_app_link().as_deref(), s.take_webex_app_link()), (url["url"].as_str(), None));
    run(&mut s, "webex.call", json!({"chat": DIRECT})).unwrap();
    assert_eq!(s.take_webex_app_link().as_deref(), Some("webexteams://meet?sip=karim@fabrikam.example"));
    assert!(run(&mut s, "webex.call", json!({"chat": ROOF})).is_err(), "a group");
    // The row's address unknown, the member's is a stranger's word.
    s.webex_chats.rows.iter_mut().for_each(|r| r.link = None);
    s.webex_show(Some(DIRECT.into()));
    for address in ["karim@fabrikam.example&sip=x@evil.example", "karim @fabrikam.example", "karim@fabrikam.example\r\nx", ""] {
        s.webex_chats.members = [Member { user_id: karim().id, address: address.into(), ..Member::default() }].into_iter().collect();
        assert!(matches!(run(&mut s, "webex.openInWebex", json!({"chat": DIRECT})), Err(CmdError::Disabled(_))), "{address:?}");
        assert_eq!(s.take_webex_app_link(), None);
    }
    assert_eq!(asked(&mut s).len(), 1, "the space opened, nothing else");
    done(s);
}
