// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Engine tests: the conversations a server opens (`talk.openRooms`), one joined
//! (`talk.joinRoom`), the note to oneself (`talk.note`): what the commands take, whose note it is,
//! what is asked of the server and how often, and what an answer that isn't the one waited for
//! never does.

use quatrelle_model::pim::talk::{LISTED_MAX, ListedRoom, NotEntered, TALK_AWAY};

use super::*;
use crate::{CmdError, TalkEntering, TalkListed};

const PASSWORD: &str = "s3same!";

fn opened() -> NextcloudCaps {
    NextcloudCaps { open_rooms: true, note: true, ..caps(true) }
}

/// On a server that opens conversations and has the note, `r1` listed.
fn ready(name: &str) -> Session {
    let mut s = started(name);
    checked(&mut s, opened());
    rooms(&mut s, ACCOUNT, vec![room("r1", "Agenda", 100)]);
    s.take_jobs();
    s
}

fn lunch() -> ListedRoom {
    ListedRoom { token: "lunch".into(), name: "Office life".into(), ..Default::default() }
}

fn look(s: &mut Session, query: &str) -> u64 {
    s.run("talk.openRooms", &json!({"account": ACCOUNT, "query": query})).unwrap()["ask"].as_u64().unwrap()
}

fn found(s: &mut Session, ask: u64, result: Result<Vec<ListedRoom>, String>) {
    s.apply(event(talk::Event::ListedFound { account: ACCOUNT.into(), ask, result }));
}

fn join(s: &mut Session, params: serde_json::Value) -> u64 {
    s.run("talk.joinRoom", &params).unwrap()["ask"].as_u64().unwrap()
}

fn entered(s: &mut Session, ask: u64, result: Result<TalkRoom, NotEntered>) {
    s.apply(event(talk::Event::Entered { account: ACCOUNT.into(), ask, result: result.map(Box::new) }));
}

/// The open conversation of [`lunch`] found and asked for: the ask.
fn joining(s: &mut Session) -> u64 {
    let ask = look(s, "");
    found(s, ask, Ok(vec![lunch()]));
    s.take_jobs();
    join(s, json!({"account": ACCOUNT, "token": "lunch"}))
}

#[test]
fn a_search_is_short_and_a_conversation_joined_one_that_was_found() {
    let mut s = ready("talk-enter-params");
    for bad in
        [json!({}), json!({"account": "nobody"}), json!({"account": ACCOUNT, "query": "a".repeat(65)}), json!({"account": ACCOUNT, "query": "a\nb"})]
    {
        assert!(matches!(s.run("talk.openRooms", &bad), Err(CmdError::Params(_))), "{bad}");
    }
    let params = json!({"account": ACCOUNT, "token": "lunch"});
    assert!(matches!(s.run("talk.joinRoom", &params), Err(CmdError::Params(_))), "no list has it");
    s.talk_chats.entering.agents = Some(TalkListed { account: ACCOUNT.into(), rooms: vec![lunch()], ..Default::default() });
    for bad in [json!({"account": ACCOUNT, "token": "../x"}), json!({"account": ACCOUNT, "token": "lunch", "password": ""})] {
        assert!(matches!(s.run("talk.joinRoom", &bad), Err(CmdError::Params(_))), "{bad}");
    }
    assert!(talk_jobs(&mut s).is_empty());
    assert_eq!((s.talk_open_rooms_on(), s.talk_can_note()), (vec![ACCOUNT], true));
    // A server that lacks them.
    checked(&mut s, caps(true));
    assert!(s.talk_open_rooms_on().is_empty() && !s.talk_can_note());
    for (id, params) in [("talk.openRooms", json!({"account": ACCOUNT})), ("talk.joinRoom", params), ("talk.note", json!({"account": ACCOUNT}))] {
        assert!(matches!(s.run(id, &params), Err(CmdError::Disabled(_))), "{id}");
    }
    assert!(talk_jobs(&mut s).is_empty());
    done(s);
}

#[test]
fn what_is_looked_for_is_asked_once_and_only_its_own_answer_shown() {
    let mut s = ready("talk-enter-look");
    let first = look(&mut s, " off ");
    assert_eq!(look(&mut s, "off"), first, "the same while it waits");
    assert_eq!(talk_jobs(&mut s), [talk::Job::Listed { account: ACCOUNT.into(), ask: first, term: "off".into() }]);
    let second = look(&mut s, "offi");
    found(&mut s, first, Ok(vec![ListedRoom { token: "old".into(), name: "Old".into(), ..Default::default() }]));
    let list = |s: &Session| s.talk_chats.entering.listed.clone().unwrap();
    assert_eq!((list(&s).rooms.len(), list(&s).waiting), (0, Some(second)), "an earlier search says nothing");
    let odd = ListedRoom { token: "../x".into(), name: "x".into(), ..Default::default() };
    found(&mut s, second, Ok(vec![lunch(), odd, lunch()]));
    assert_eq!((list(&s).rooms, list(&s).waiting), (vec![lunch()], None));
    let many = |i: usize| ListedRoom { token: format!("open{i}"), name: format!("Open {i}"), ..Default::default() };
    let third = look(&mut s, "");
    assert_eq!(list(&s).rooms, [lunch()], "what was found stays until the answer");
    found(&mut s, third, Ok((0..LISTED_MAX + 9).map(many).collect()));
    assert_eq!(list(&s).rooms.len(), LISTED_MAX);
    let fourth = look(&mut s, "x");
    found(&mut s, fourth, Err(TALK_AWAY.into()));
    assert_eq!((list(&s).error.as_deref(), list(&s).waiting), (Some(TALK_AWAY), None));
    // An agent's search leaves the window's as it is.
    let shown = list(&s);
    let ask = s.run_for_agent("talk.openRooms", &json!({"account": ACCOUNT})).unwrap()["ask"].as_u64().unwrap();
    found(&mut s, ask, Ok(vec![lunch()]));
    assert_eq!(list(&s), shown);
    assert!(s.talk_chats.entering.listed_room(ACCOUNT, "lunch").is_some());
    done(s);
}

#[test]
fn a_conversation_joined_is_listed_and_open() {
    let mut s = ready("talk-enter-join");
    let ask = look(&mut s, "");
    found(&mut s, ask, Ok(vec![lunch(), ListedRoom { token: "r1".into(), name: "Agenda".into(), ..Default::default() }]));
    assert!(!talk_jobs(&mut s).iter().any(|j| matches!(j, talk::Job::Enter { .. })), "nothing is joined by looking");
    let ask = join(&mut s, json!({"account": ACCOUNT, "token": "lunch", "password": PASSWORD}));
    let jobs = talk_jobs(&mut s);
    assert_eq!(jobs, [talk::Job::Enter { account: ACCOUNT.into(), ask, token: "lunch".into(), password: Some(PASSWORD.into()) }]);
    assert!(!format!("{jobs:?} {:?}", s.talk_chats.entering).contains(PASSWORD));
    // One at a time.
    assert!(matches!(s.run("talk.joinRoom", &json!({"account": ACCOUNT, "token": "lunch"})), Err(CmdError::Disabled(_))));
    assert!(matches!(s.run("talk.note", &json!({})), Err(CmdError::Disabled(_))));
    entered(&mut s, ask + 1000, Ok(room("lunch", "Office life", 90)));
    assert!(s.talk_chats.row(&r("lunch")).is_none(), "another ask's answer");
    entered(&mut s, ask, Ok(room("lunch", "Office\u{202E} life", 90)));
    assert_eq!((s.talk_chats.open.clone(), s.talk_chats.entering.going.clone()), (Some(r("lunch")), None));
    assert_eq!(s.take_talk_started().map(|b| (b.chat, b.sent)), Some((r("lunch"), true)));
    assert!(!row(&s, "lunch").name.contains('\u{202E}'));
    assert!(talk_jobs(&mut s).iter().any(|j| matches!(j, talk::Job::Open { room: Some(t), .. } if t == "lunch")));
    // One the user is in already opens, with nothing asked of the server.
    join(&mut s, json!({"account": ACCOUNT, "token": "r1"}));
    assert_eq!(s.talk_chats.open, Some(r("r1")));
    assert!(!talk_jobs(&mut s).iter().any(|j| matches!(j, talk::Job::Enter { .. })));
    done(s);
}

/// Why it wasn't joined is given once, with what it is about.
#[test]
fn a_refusal_opens_nothing_and_is_said_once() {
    let mut s = ready("talk-enter-refused");
    let ask = joining(&mut s);
    entered(&mut s, ask, Err(NotEntered::Password));
    let failed = Some(TalkEntering::Failed { token: Some("lunch".into()), why: NotEntered::Password });
    assert_eq!((s.talk_chats.entering.going.clone(), s.talk_chats.open.clone()), (failed, None));
    assert_eq!(s.take_talk_not_entered(), Some((Some("lunch".into()), NotEntered::Password)));
    assert_eq!(s.take_talk_not_entered(), None);
    // Another conversation than the one asked for, or one of two: never opened.
    for odd in [room("other", "Other", 90), TalkRoom { kind: ChatKind::OneOnOne, ..room("lunch", "Bruno", 90) }] {
        let ask = joining(&mut s);
        entered(&mut s, ask, Ok(odd));
        assert_eq!(s.take_talk_not_entered(), Some((Some("lunch".into()), NotEntered::Refused { status: 0 })));
        assert!(s.talk_chats.open.is_none() && s.talk_chats.rows.len() == 1);
    }
    // While it waits, nothing is said.
    joining(&mut s);
    assert_eq!(s.take_talk_not_entered(), None);
    done(s);
}

#[test]
fn nothing_is_asked_offline() {
    let mut s = ready("talk-enter-offline");
    let ask = look(&mut s, "");
    found(&mut s, ask, Ok(vec![lunch()]));
    s.take_jobs();
    s.apply(event(talk::Event::Status { account: ACCOUNT.into(), status: Status::Offline }));
    s.take_jobs();
    for (id, params) in
        [("talk.openRooms", json!({"account": ACCOUNT})), ("talk.joinRoom", json!({"account": ACCOUNT, "token": "lunch"})), ("talk.note", json!({}))]
    {
        assert_eq!(s.run(id, &params), Err(CmdError::Disabled(TALK_AWAY.into())), "{id}");
    }
    assert!(talk_jobs(&mut s).is_empty() && s.talk_chats.entering.going.is_none());
    done(s);
}

#[test]
fn the_note_is_asked_for_once_then_opened() {
    let mut s = ready("talk-note-open");
    let ask = s.run("talk.note", &json!({})).unwrap()["ask"].as_u64().unwrap();
    assert_eq!(s.run("talk.note", &json!({})).unwrap()["ask"], ask);
    assert_eq!(talk_jobs(&mut s), [talk::Job::Note { account: ACCOUNT.into(), ask }]);
    entered(&mut s, ask, Ok(room("other", "A group", 90)));
    assert_eq!(s.take_talk_not_entered(), Some((None, NotEntered::Refused { status: 0 })), "not a note");
    let ask = s.run("talk.note", &json!({})).unwrap()["ask"].as_u64().unwrap();
    entered(&mut s, ask, Ok(TalkRoom { kind: ChatKind::NoteToSelf, ..room("note1", "Note to self", 0) }));
    assert_eq!(s.talk_chats.open, Some(r("note1")));
    s.run("talk.open", &json!({"chat": r("r1")})).unwrap();
    s.take_jobs();
    assert_eq!(s.run("talk.note", &json!({})).unwrap(), json!({"chat": r("note1")}));
    assert!(s.talk_chats.open == Some(r("note1")) && !talk_jobs(&mut s).iter().any(|j| matches!(j, talk::Job::Note { .. })));
    done(s);
}

/// Without an account, the note is the current one's, else of the first whose server has it.
#[test]
fn the_note_is_of_a_server_that_has_it() {
    let mut s = started("talk-note-whose");
    assert!(matches!(s.run("talk.note", &json!({})), Err(CmdError::Disabled(_))), "no server has it");
    let other = s.run("account.add", &json!({"email": "b@example.org", "local": true})).unwrap()["account"].as_str().unwrap().to_string();
    nextcloud(&mut s, &other, true);
    s.apply(Event::NextcloudChecked { account: other.clone(), caps: Some(opened()), error: None, token_user: None });
    let whose = |s: &Session| s.agent_talk("talk.note", &json!({})).unwrap().accounts;
    assert_eq!(whose(&s), [other.as_str()]);
    checked(&mut s, opened());
    let current = s.current_account().unwrap().config.id.clone();
    assert_eq!(whose(&s), [current.as_str()]);
    s.take_jobs();
    s.run("talk.note", &json!({"account": other})).unwrap();
    assert!(matches!(talk_jobs(&mut s).as_slice(), [talk::Job::Note { account, .. }] if *account == other));
    assert!(matches!(s.run("talk.note", &json!({"account": "nobody"})), Err(CmdError::Params(_))));
    done(s);
}
