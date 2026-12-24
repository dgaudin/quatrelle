// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Engine tests: Who writes for the first time from outside the organisation: what stays off until they are accepted, and how
//! they are announced.

use quatrelle_model::pim::teams::{Attachment, ChatKind, ChatMessage, ChatRow};

use super::*;
use crate::TEAMS_STRANGER;

const DESK: &str = "00000000-0000-4000-8000-0000000000f4";

/// A chat of two with someone outside, open, with a message of theirs that has a file.
fn with_desk(stranger: bool) -> (Session, String) {
    let asked = ChatRow { kind: ChatKind::OneOnOne, external: true, foreign: true, stranger, person: Some(DESK.into()), members: 2, ..row(1, 10) };
    let chat = asked.id.clone();
    let mut s = signed_in(vec![asked]);
    s.run("teams.open", &json!({"chat": chat})).unwrap();
    let file = Attachment::File { id: "f1".into(), name: "a.pdf".into(), url: "https://quillhelp-my.sharepoint.com/a.pdf".into(), size: None };
    let m = ChatMessage { id: "1".into(), chat: chat.clone(), created: 1, attachments: vec![file], ..ChatMessage::default() };
    s.apply(teams_event(teams::Event::Messages { chat: chat.clone(), messages: vec![m], fresh: true, older: false }));
    s.take_jobs();
    (s, chat)
}

/// Until they are accepted, nothing goes to a stranger and nothing of theirs is opened: by command too, the
/// window isn't the only guard.
#[test]
fn nothing_goes_to_a_stranger_nor_is_opened_of_theirs() {
    let asks = |chat: &str| {
        [
            ("teams.send", json!({"chat": chat, "text": "Hello"})),
            ("teams.react", json!({"chat": chat, "message": "1", "emoji": quatrelle_model::pim::teams::QUICK_REACTIONS[0]})),
            ("teams.call", json!({})),
            ("teams.openFile", json!({"chat": chat, "message": "1", "attachment": "f1"})),
            ("teams.picture", json!({"kind": "outside", "url": "https://quillhelp.example/seen.png"})),
        ]
    };
    let (mut s, chat) = with_desk(true);
    for (id, v) in asks(&chat) {
        assert!(matches!(s.run(id, &v), Err(CmdError::Disabled(why)) if why == TEAMS_STRANGER), "{id}: {:?}", s.run(id, &v));
    }
    assert!(teams_jobs(&mut s).is_empty() && s.teams.outgoing.is_empty() && s.take_teams_page().is_none());
    // Someone outside who isn't a stranger: all of it as with anyone (a call wants their address).
    let (mut s, chat) = with_desk(false);
    for (id, v) in asks(&chat).into_iter().filter(|(id, _)| *id != "teams.call") {
        assert!(s.run(id, &v).is_ok(), "{id}: {:?}", s.run(id, &v));
    }
    assert_eq!(teams_jobs(&mut s).len(), 4);
}
