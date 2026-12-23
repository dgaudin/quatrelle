// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Engine tests: messages the server sends later (`talk.schedule` and the three beside it): what the
//! commands take and hand the worker, what comes back of one that wasn't made, and when a list is
//! asked for again.

use quatrelle_model::pim::talk::{LATER_MAYBE, LaterError, NewLater, Place, TALK_AWAY, TalkLater};

use super::*;
use crate::CmdError;

/// The worker read the list of `token` by itself.
pub(super) fn read(s: &mut Session, token: &str, result: Result<Vec<TalkLater>, LaterError>) {
    s.apply(event(talk::Event::LatersRead { account: "sample".into(), room: token.into(), ask: 0, result }));
}

const ACCOUNT: &str = "sample";

fn one(id: &str) -> TalkLater {
    TalkLater { id: id.into(), text: "Hello".into(), at: NOW + 60, ..Default::default() }
}

/// A session whose server sends later, the list of `r1` read: one message, `12`.
fn sending(name: &str) -> (Session, String) {
    let mut s = started(name);
    let caps = NextcloudCaps { later: true, silent: true, ..caps(true) };
    s.apply(Event::NextcloudChecked { account: ACCOUNT.into(), caps: Some(caps), error: None, token_user: None });
    read(&mut s, "r1", Ok(vec![one("12")]));
    s.take_jobs();
    (s, row_id(ACCOUNT, "r1"))
}

/// The ask a command answers with.
fn ask(s: &mut Session, id: &str, v: &serde_json::Value) -> u64 {
    s.run(id, v).unwrap()["ask"].as_u64().unwrap()
}

/// The server's answer to a write, and the list that follows it when `list` gives one.
fn answered(s: &mut Session, ask: u64, error: Option<LaterError>, list: Option<Vec<TalkLater>>) {
    s.apply(event(talk::Event::LaterDone { account: ACCOUNT.into(), room: "r1".into(), ask, error }));
    if let Some(list) = list {
        s.apply(event(talk::Event::LatersRead { account: ACCOUNT.into(), room: "r1".into(), ask, result: Ok(list) }));
    }
}

fn refused(s: &mut Session, id: &str, v: serde_json::Value) -> CmdError {
    s.run(id, &v).unwrap_err()
}

#[test]
fn a_text_and_a_time_ahead_are_wanted_and_one_of_the_list_is_named_by_its_number() {
    let mut s = started("talk-later-params");
    let chat = row_id("sample", "r1");
    let good = json!({"chat": chat, "text": "Hello", "at": NOW + 3_600});
    let with = |k: &str, v: serde_json::Value| {
        let mut p = good.clone();
        p[k] = v;
        p
    };
    for (what, bad) in [
        ("no text", with("text", json!(" \n"))),
        ("a time past", with("at", json!(NOW))),
        ("a time in two years", with("at", json!(NOW + 730 * 86_400))),
        ("no time", with("at", json!(null))),
        ("too long", with("text", json!("a".repeat(40_000)))),
    ] {
        assert!(matches!(refused(&mut s, "talk.schedule", bad), CmdError::Params(_)), "{what}");
    }
    assert!(matches!(refused(&mut s, "talk.schedule", with("replyTo", json!("1"))), CmdError::Disabled(_)), "an answer is of the open conversation");
    let without = refused(&mut s, "talk.schedule", good.clone());
    assert!(matches!(&without, CmdError::Disabled(_)), "this server doesn't send later: {without}");
    assert!(!s.talk_can_schedule(&chat) && !s.talk_can_scheduled(&chat));
    done(s);
    let (mut s, chat) = sending("talk-later-params-can");
    assert!(s.talk_can_schedule(&chat) && s.talk_can_scheduled(&chat));
    for id in ["talk.reschedule", "talk.unschedule"] {
        for number in ["13", "../12", ""] {
            let stray = json!({"chat": chat, "scheduled": number, "text": "Hello again", "at": NOW + 60});
            assert!(matches!(refused(&mut s, id, stray), CmdError::Params(_)), "{id}: {number:?} isn't of the list that was read");
        }
    }
    let past = json!({"chat": chat, "scheduled": "12", "text": "Hello again", "at": NOW});
    assert!(matches!(refused(&mut s, "talk.reschedule", past), CmdError::Params(_)));
    assert!(talk_jobs(&mut s).is_empty(), "nothing was asked of the server");
    // They go with the conversation.
    s.apply(event(talk::Event::Gone { account: "sample".into(), room: "r1".into() }));
    assert!(s.talk_chats.laters(&chat).is_none());
    done(s);
}

/// A list is taken for what was asked, bounded; one that couldn't be read leaves the one there was,
/// and nothing is kept of a conversation that isn't listed.
#[test]
fn a_list_is_taken_for_what_was_asked() {
    let mut s = started("talk-later-list");
    let chat = row_id("sample", "r1");
    let one = |n: usize| TalkLater { id: n.to_string(), text: "Hello".into(), at: NOW + 60, ..Default::default() };
    read(&mut s, "r1", Ok((1..=300).map(one).collect()));
    assert_eq!(s.talk_chats.laters(&chat).unwrap().list.as_ref().map(Vec::len), Some(100));
    read(&mut s, "r1", Err(LaterError::Offline));
    let l = s.talk_chats.laters(&chat).unwrap();
    assert_eq!((l.list.as_ref().map(Vec::len), l.error), (Some(100), Some(LaterError::Offline)));
    let stray = talk::Event::LatersRead { account: "sample".into(), room: "r1".into(), ask: 77, result: Ok(vec![]) };
    s.apply(event(stray));
    read(&mut s, "gone", Ok(vec![one(1)]));
    assert_eq!(s.talk_chats.laters(&chat).unwrap().list.as_ref().map(Vec::len), Some(100), "an answer to nothing asked");
    assert!(s.talk_chats.laters(&row_id("sample", "gone")).is_none());
    done(s);
}

/// What the worker is asked: the message as Talk writes it, how it goes, and, for one of the list,
/// its number; silent stays as it is unless said.
#[test]
fn a_message_is_scheduled_changed_and_deleted_by_its_server() {
    let (mut s, chat) = sending("talk-later-asked");
    let (account, room) = (ACCOUNT.to_string(), "r1".to_string());
    let made = ask(&mut s, "talk.schedule", &json!({"chat": chat, "text": "See you", "at": NOW + 3_600, "silent": true}));
    let later = NewLater { text: "See you".into(), at: NOW + 3_600, place: Place { silent: true, ..Place::default() } };
    assert_eq!(talk_jobs(&mut s), [talk::Job::MakeLater { account: account.clone(), room: room.clone(), ask: made, later }]);
    answered(&mut s, made, None, Some(vec![one("12"), TalkLater { silent: true, ..one("13") }]));
    assert_eq!(s.talk_chats.laters(&chat).unwrap().list.as_ref().map(Vec::len), Some(2));
    assert_eq!(s.take_talk_later_left(), None);

    let changed = ask(&mut s, "talk.reschedule", &json!({"chat": chat, "scheduled": "13", "text": "Later", "at": NOW + 90}));
    let later = NewLater { text: "Later".into(), at: NOW + 90, place: Place { silent: true, ..Place::default() } };
    let job = talk::Job::ChangeLater { account: account.clone(), room: room.clone(), ask: changed, id: "13".into(), later };
    assert_eq!(talk_jobs(&mut s), [job]);
    // One thing at a time of a message; another can be deleted meanwhile.
    assert!(s.talk_chats.later_going(&chat, "13") && !s.talk_chats.later_going(&chat, "12"));
    assert!(matches!(refused(&mut s, "talk.unschedule", json!({"chat": chat, "scheduled": "13"})), CmdError::Disabled(_)));
    let dropped = ask(&mut s, "talk.unschedule", &json!({"chat": chat, "scheduled": "12"}));
    assert_eq!(talk_jobs(&mut s), [talk::Job::DropLater { account, room, ask: dropped, id: "12".into() }]);
    // Made, it is still on its way until the list says how it is now, a later ask or not.
    answered(&mut s, changed, None, None);
    assert!(s.talk_chats.later_going(&chat, "13"));
    answered(&mut s, changed, None, Some(vec![one("12")]));
    assert!(!s.talk_chats.later_going(&chat, "13"));
    assert!(s.talk_chats.later(&chat, "13").is_some(), "the list waited for is the one asked for last");
    answered(&mut s, dropped, None, Some(vec![]));
    assert_eq!(s.talk_chats.laters(&chat).unwrap().list, Some(vec![]));
    done(s);
}

/// A message that wasn't scheduled comes back whole, once, with why: an answer that was lost isn't
/// a refusal, and nothing is asked again on its own. So does what was on its way when the
/// conversation, or the account, went.
#[test]
fn a_message_that_wasnt_scheduled_comes_back_and_is_never_asked_again() {
    let (mut s, chat) = sending("talk-later-left");
    let given = json!({"chat": chat, "text": "See you", "at": NOW + 3_600});
    let first = ask(&mut s, "talk.schedule", &given);
    s.take_jobs();
    answered(&mut s, first + 1000, Some(LaterError::MaybeMade), None);
    assert_eq!(s.take_talk_later_left(), None, "an answer to nothing asked");
    // The list that follows doesn't wipe out why.
    answered(&mut s, first, Some(LaterError::MaybeMade), Some(vec![one("12")]));
    let left = s.take_talk_later_left().unwrap();
    assert_eq!((left.chat.as_str(), left.id, left.params, left.why.said()), (chat.as_str(), None, given.clone(), LATER_MAYBE));
    answered(&mut s, first, Some(LaterError::MaybeMade), None);
    assert_eq!(s.take_talk_later_left(), None, "said once");

    let gone = ask(&mut s, "talk.schedule", &given);
    s.apply(event(talk::Event::Gone { account: ACCOUNT.into(), room: "r1".into() }));
    answered(&mut s, gone, Some(LaterError::Gone), None);
    assert_eq!(s.take_talk_later_left().map(|l| (l.params, l.why)), Some((given, LaterError::Gone)));
    assert!(s.talk_chats.laters(&chat).is_none());

    let other = json!({"chat": row_id(ACCOUNT, "r2"), "text": "Bye", "at": NOW + 3_600});
    ask(&mut s, "talk.schedule", &other);
    s.take_jobs();
    s.run("nextcloud.signOut", &json!({"account": ACCOUNT})).unwrap();
    s.apply(Event::NextcloudSignedOut { account: ACCOUNT.into(), error: None });
    assert_eq!(s.take_talk_later_left().map(|l| (l.params, l.why)), Some((other, LaterError::MaybeMade)), "nobody will answer");
    assert!(!talk_jobs(&mut s).iter().any(|j| matches!(j, talk::Job::MakeLater { .. })), "never twice on its own");
    done(s);
}

/// A change refused says so of its message, which stays as the server has it.
#[test]
fn a_change_refused_leaves_the_message_as_it_was() {
    let (mut s, chat) = sending("talk-later-change-refused");
    let changed = ask(&mut s, "talk.reschedule", &json!({"chat": chat, "scheduled": "12", "text": "Later", "at": NOW + 90}));
    answered(&mut s, changed, Some(LaterError::Gone), Some(vec![]));
    assert!(s.talk_chats.later_going(&chat, "12"), "until the window has why");
    let left = s.take_talk_later_left().unwrap();
    assert_eq!((left.id.as_deref(), left.why), (Some("12"), LaterError::Gone));
    assert!(!s.talk_chats.later_going(&chat, "12"));
    // The account signed out meanwhile: it isn't said that the message may have been scheduled.
    read(&mut s, "r1", Ok(vec![one("12")]));
    ask(&mut s, "talk.unschedule", &json!({"chat": chat, "scheduled": "12"}));
    s.run("nextcloud.signOut", &json!({"account": ACCOUNT})).unwrap();
    s.apply(Event::NextcloudSignedOut { account: ACCOUNT.into(), error: None });
    assert_eq!(s.take_talk_later_left().map(|l| (l.id, l.why)), Some((Some("12".into()), LaterError::Offline)));
    done(s);
}

/// What an agent asked for and wasn't made is a notice: the user's box isn't written in by it.
#[test]
fn an_agents_message_never_comes_back_in_the_users_box() {
    let (mut s, chat) = sending("talk-later-agent");
    let made = s.run_for_agent("talk.schedule", &json!({"chat": chat, "text": "See you", "at": NOW + 60})).unwrap()["ask"].as_u64().unwrap();
    answered(&mut s, made, Some(LaterError::MaybeMade), None);
    assert_eq!((s.take_talk_later_left(), s.take_talk_error().as_deref()), (None, Some(LATER_MAYBE)));
    done(s);
}

/// The user's new messages the server hasn't answered are counted, for the window to say so as it
/// closes: neither an agent's, nor a change of one that is there already.
#[test]
fn the_users_messages_being_scheduled_are_counted() {
    let (mut s, chat) = sending("talk-later-writing");
    let v = json!({"chat": chat, "text": "See you", "at": NOW + 60});
    s.run_for_agent("talk.schedule", &v).unwrap();
    ask(&mut s, "talk.unschedule", &json!({"chat": chat, "scheduled": "12"}));
    assert_eq!(s.talk_laters_writing(), 0);
    let (made, refused) = (ask(&mut s, "talk.schedule", &v), ask(&mut s, "talk.schedule", &v));
    assert_eq!(s.talk_laters_writing(), 2);
    answered(&mut s, refused, Some(LaterError::Gone), None);
    assert_eq!(s.talk_laters_writing(), 1);
    answered(&mut s, made, None, Some(vec![]));
    assert_eq!(s.talk_laters_writing(), 0);
    done(s);
}

/// Offline, everything is refused at once and nothing is kept to be asked later.
#[test]
fn nothing_is_scheduled_offline() {
    let (mut s, chat) = sending("talk-later-offline");
    s.apply(event(talk::Event::Status { account: ACCOUNT.into(), status: Status::Offline }));
    s.take_jobs();
    let v = json!({"chat": chat, "scheduled": "12", "text": "See you", "at": NOW + 60});
    for id in ["talk.scheduled", "talk.schedule", "talk.reschedule", "talk.unschedule"] {
        assert_eq!(refused(&mut s, id, v.clone()), CmdError::Failed(TALK_AWAY.into()), "{id}");
    }
    up_to_date(&mut s, ACCOUNT);
    assert!(!talk_jobs(&mut s).iter().any(|j| matches!(j, talk::Job::MakeLater { .. } | talk::Job::Laters { .. })));
    assert_eq!(s.take_talk_later_left(), None);
    done(s);
}

/// A server that never answers holds so many writes, no more.
#[test]
fn the_writes_waiting_are_bounded() {
    let (mut s, chat) = sending("talk-later-many");
    let v = json!({"chat": chat, "text": "See you", "at": NOW + 60});
    let taken = (0..40).filter(|_| s.run("talk.schedule", &v).is_ok()).count();
    assert_eq!(taken, 16);
    done(s);
}

/// The list is asked for by itself when the room says more wait than it has, but not at every
/// frame: a server that says some and lists none is asked once a minute.
#[test]
fn a_list_is_wanted_once_in_a_while() {
    let (mut s, chat) = sending("talk-later-wanted");
    let says = |s: &mut Session, scheduled| rooms(s, ACCOUNT, vec![TalkRoom { scheduled, ..room("r1", "Agenda", 100) }, room("r2", "Budget", 200)]);
    says(&mut s, 1);
    assert!(!s.talk_wants_laters(&chat), "it has them");
    says(&mut s, 2);
    assert!(s.talk_wants_laters(&chat));
    let first = ask(&mut s, "talk.scheduled", &json!({"chat": chat}));
    assert!(!s.talk_wants_laters(&chat), "asked");
    answered(&mut s, first, None, Some(vec![]));
    assert!(!s.talk_wants_laters(&chat), "just asked");
    s.set_clock(NOW + 60, 0);
    assert!(s.talk_wants_laters(&chat));
    s.apply(event(talk::Event::Status { account: ACCOUNT.into(), status: Status::Offline }));
    assert!(!s.talk_wants_laters(&chat), "not offline");
    up_to_date(&mut s, ACCOUNT);
    says(&mut s, 0);
    assert!(!s.talk_wants_laters(&chat) && !s.talk_wants_laters("nope"));
    done(s);
}
