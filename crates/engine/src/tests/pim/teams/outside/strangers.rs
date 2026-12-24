// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Engine tests: Who writes for the first time from outside the organisation: what stays off until they are accepted, and how
//! they are announced.

use quatrelle_model::lookalike::SenderWarning;
use quatrelle_model::pim::teams::{Attachment, ChatKind, ChatMessage, ChatRow, Member, News, Op};

use super::*;
use crate::{Announced, ChatActionId, ChatService, TEAMS_STRANGER};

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
            ("teams.pin", json!({"chat": chat, "message": "1", "on": true})),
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
    assert_eq!(teams_jobs(&mut s).len(), 5);
}

/// Accepted: at once and once, working offline too, the worker told; then it is a conversation as any other.
#[test]
fn a_stranger_accepted_is_one_no_more() {
    let (mut s, chat) = with_desk(true);
    s.apply(teams_event(teams::Event::Status { status: teams::Status::Offline }));
    s.run("teams.accept", &json!({"chat": chat})).unwrap();
    assert_eq!(teams_jobs(&mut s), [teams::Job::Vet { chat: chat.clone() }]);
    assert!(!s.teams.rows[0].stranger);
    assert!(s.run("teams.send", &json!({"chat": chat, "text": "Hello"})).is_ok());
    s.take_jobs();
    assert!(matches!(s.run("teams.accept", &json!({"chat": chat})), Err(CmdError::Disabled(_))));
    assert!(teams_jobs(&mut s).is_empty());
}

/// Nothing is forwarded to them: their conversation isn't among those it can be, nor opened with it.
#[test]
fn nothing_is_forwarded_to_a_stranger() {
    for stranger in [true, false] {
        let (mut s, chat) = with_desk(stranger);
        s.apply(teams_event(teams::Event::Chats { rows: vec![row(2, 20)] }));
        open(&mut s, "19:chat2@thread.v2");
        let m = ChatMessage { body: quatrelle_mime::teams_text("The dates"), chat: "19:chat2@thread.v2".into(), id: "7".into(), ..msg("", 7) };
        s.apply(teams_event(teams::Event::Messages { chat: "19:chat2@thread.v2".into(), messages: vec![m], fresh: true, older: false }));
        assert_eq!(s.teams.forward_targets().any(|r| r.id == chat), !stranger);
        assert_eq!(s.run("teams.forward", &json!({"chat": "19:chat2@thread.v2", "message": "7", "to": chat})).is_ok(), !stranger);
    }
}

/// "Ignore" hides it, as any conversation: nothing else goes.
#[test]
fn a_stranger_ignored_is_hidden() {
    let (mut s, chat) = with_desk(true);
    s.run("teams.hide", &json!({"chat": chat, "on": true})).unwrap();
    assert_eq!(teams_jobs(&mut s), [teams::Job::Setting { chat, setting: teams::ChatSetting::Hidden(true) }]);
    assert!(s.teams.rows[0].hidden && s.teams.rows[0].stranger);
}

/// The menus offer nothing that would go to them.
#[test]
fn the_menus_offer_nothing_that_goes_to_a_stranger() {
    use ChatActionId as A;
    let goes = [A::React, A::Pin, A::Edit, A::Delete, A::Call, A::Rename];
    let offered = |stranger: bool| {
        let (s, chat) = with_desk(stranger);
        let all = s.chat_actions(ChatService::Teams, Some(&chat)).into_iter().chain(s.message_actions(ChatService::Teams, &chat, "1"));
        all.filter(|a| a.possible && goes.contains(&a.id)).map(|a| a.id).collect::<Vec<_>>()
    };
    assert_eq!(offered(true), []);
    assert_eq!(offered(false), [A::React, A::Pin]);
}

fn writes(s: &mut Session, news: News) -> Vec<crate::TeamsAnnouncement> {
    s.apply(teams_event(teams::Event::News { news: vec![news] }));
    s.take_teams_announcements()
}

/// Announced by who they are, their address and not a word of theirs, once; a colleague's message in the same
/// conversation is announced as any.
#[test]
fn a_stranger_is_announced_once_without_what_they_wrote() {
    let (mut s, chat) = with_desk(true);
    s.run("teams.open", &json!({"chat": null})).unwrap();
    let from_desk = |i: i64| News {
        chat: chat.clone(),
        message: i.to_string(),
        sender: "Support informatique".into(),
        external: true,
        direct: true,
        mentions_me: true,
        text: "Your password expires".into(),
        at: i,
        stranger: true,
        address: "support@quillhelp.onmicrosoft.com".into(),
        ..News::default()
    };
    s.set_clock(1_000, 0);
    let said = writes(&mut s, from_desk(1));
    let [a] = said.as_slice() else { panic!("{said:?}") };
    assert_eq!((a.kind, a.sender.as_str(), a.text.as_str()), (Announced::Stranger, "Support informatique", "support@quillhelp.onmicrosoft.com"));
    assert!(a.external && !a.mentioned && !format!("{said:?}").contains("password"));
    for (i, at) in [(2, 1_100), (3, 1_200)] {
        s.set_clock(at, 0);
        assert_eq!(writes(&mut s, from_desk(i)), []);
    }
    let zoe = News { sender: "Zoe Exemple".into(), stranger: false, external: false, address: String::new(), ..from_desk(4) };
    assert!(matches!(writes(&mut s, zoe).as_slice(), [a] if a.kind == Announced::Message && a.text == "Your password expires"));
}

/// On screen, it is marked read as any: the worker keeps it on this computer.
#[test]
fn a_strangers_conversation_on_screen_is_marked_read() {
    let (mut s, chat) = with_desk(true);
    s.module = Module::Conversations;
    s.teams_focus(true);
    s.take_jobs();
    let news = News { chat: chat.clone(), message: "2".into(), stranger: true, at: 2, ..News::default() };
    assert_eq!(writes(&mut s, news), []);
    assert_eq!(teams_jobs(&mut s), [teams::Job::Op { op: Op::MarkRead { chat } }]);
}

/// Who they are: the address Graph gives them, never one that isn't; an organisation without a domain; a name
/// that is a colleague's, or that of someone in the contacts; a domain that imitates one.
#[test]
fn a_stranger_is_said_with_what_is_wrong_with_them() {
    let (mut s, chat) = with_desk(true);
    let colleague = ChatRow { name: "Zoe Exemple".into(), kind: ChatKind::OneOnOne, ..row(2, 5) };
    s.apply(teams_event(teams::Event::Chats { rows: vec![colleague] }));
    let mut one = |name: &str, address: &str| {
        let member = |id: &str, name: &str, address: &str| Member {
            user_id: id.into(),
            name: name.into(),
            address: address.into(),
            kind: "aadUserConversationMember".into(),
            tenant_id: Some("away".into()),
            ..Member::default()
        };
        s.apply(teams_event(teams::Event::Members { chat: chat.clone(), members: vec![member(DESK, name, address)], web_url: None, first: true }));
        s.module = Module::Conversations;
        s.teams_focus(false);
        s.teams_focus(true);
        s.teams_outsiders().pop().unwrap()
    };
    let desk = one("Support informatique", "support@quillhelp.onmicrosoft.com");
    assert!(desk.no_domain && !desk.colleagues_name && desk.address == "support@quillhelp.onmicrosoft.com", "{desk:?}");
    let zoe = one("zoe exemple", "zoe@quillworks.example");
    assert!(zoe.colleagues_name && !zoe.no_domain, "{zoe:?}");
    let bad = one("Otto\u{202E}\nQuill", "otto@quill works.example");
    assert_eq!((bad.name.as_str(), bad.address.as_str()), ("Otto Quill", ""));
    let shows = one("boss@contoso.example", "otto@quillworks.example");
    assert!(matches!(shows.warning, Some(SenderWarning::NameShowsOther { .. })), "{shows:?}");
}
