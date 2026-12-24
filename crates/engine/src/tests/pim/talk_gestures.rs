// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Engine tests: the gestures on a Talk message (a reply, a reaction, an edit, a deletion): drawn
//! at once over the message, sent in order, offered only where the server can and the time allows,
//! and refused when their params are junk.

use quatrelle_model::pim::talk::{self, TalkReactors, TalkRoom, row_id};
use quatrelle_model::pim::teams::{ChatMessage, OutKind, OutState, Outgoing, Reaction, Sender};
use quatrelle_model::{NextcloudCaps, TALK_MAX_LENGTH};

use super::talk_chats::{event, started, talk_jobs};
use super::*;
use crate::ChatService;

/// A poll read, made, voted in and ended.
mod polls;

const NOW: i64 = 1_763_200_000;
const THUMB: &str = "\u{1F44D}";
const HOUR: i64 = 3_600;

fn caps(reactions: bool, edit: bool, delete: bool) -> NextcloudCaps {
    NextcloudCaps {
        talk: true,
        chat: true,
        reactions,
        edit_messages: edit,
        delete_messages: delete,
        chat_context: true,
        max_length: TALK_MAX_LENGTH,
        ..Default::default()
    }
}

fn can(s: &mut Session, reactions: bool, edit: bool, delete: bool) {
    let c = caps(reactions, edit, delete);
    s.apply(Event::NextcloudChecked { account: "sample".into(), caps: Some(c), error: None, token_user: None });
    s.take_jobs();
}

fn from(id: &str) -> Sender {
    Sender::User { id: id.into(), name: id.into(), identity_type: None, tenant_id: None }
}

/// A message of `by`, written `hours_ago` hours before now.
fn said(id: i64, by: &str, hours_ago: i64) -> ChatMessage {
    let at = (NOW - hours_ago * HOUR) * 1000;
    ChatMessage { id: id.to_string(), chat: "r1".into(), sender: from(by), created: at, modified: at, replyable: true, ..Default::default() }
}

fn show(s: &mut Session, messages: Vec<ChatMessage>) {
    s.run("talk.open", &json!({"chat": row_id("sample", "r1")})).unwrap();
    s.apply(event(talk::Event::Messages { account: "sample".into(), room: "r1".into(), messages, older: false, more_before: false }));
    s.take_jobs();
}

fn chat() -> String {
    row_id("sample", "r1")
}

fn chip(s: &Session, id: &str) -> Vec<(String, usize, bool)> {
    let m = s.talk_chats.window.iter().find(|m| m.id == id).unwrap();
    s.talk_chats.shown_reactions(m).into_iter().map(|r| (r.emoji.to_string(), r.count, r.mine)).collect()
}

fn thumbs(count: u32, mine: bool) -> ChatMessage {
    let mut m = said(3, "bob", 1);
    m.reactions = vec![Reaction { emoji: THUMB.into(), users: vec![], count, mine }];
    m
}

fn outbox(s: &mut Session, items: Vec<Outgoing>) {
    s.apply(event(talk::Event::Outbox { account: "sample".into(), outgoing: items }));
}

#[test]
fn a_reaction_is_shown_at_once_then_as_talk_has_it() {
    let mut s = started("talk-gestures-1");
    can(&mut s, true, true, true);
    show(&mut s, vec![thumbs(2, false)]);
    assert_eq!(chip(&s, "3"), [(THUMB.to_string(), 2, false)]);
    let r = s.run("talk.react", &json!({"chat": chat(), "message": "3", "emoji": THUMB})).unwrap();
    assert_eq!(r["on"], true);
    let local = r["local"].as_str().unwrap().to_string();
    let jobs = talk_jobs(&mut s);
    let [talk::Job::Change { what: OutKind::React { message, emoji, on, .. }, local: l, room, .. }] = jobs.as_slice() else { panic!("{jobs:?}") };
    assert_eq!((message.as_str(), emoji.as_str(), *on, l.as_str(), room.as_str()), ("3", THUMB, true, local.as_str(), "r1"));
    assert_eq!(chip(&s, "3"), [(THUMB.to_string(), 3, true)], "drawn at once");
    // The worker says it is on its way: drawn once, not twice.
    let going = Outgoing {
        seq: 1,
        local: local.clone(),
        chat: chat(),
        body: Default::default(),
        mentions: vec![],
        what: OutKind::React { message: "3".into(), created: 0, emoji: THUMB.into(), on: true },
        parts: vec![],
        state: OutState::Sending,
        thread: None,
        title: None,
        ..Default::default()
    };
    outbox(&mut s, vec![going]);
    assert_eq!(chip(&s, "3"), [(THUMB.to_string(), 3, true)]);
    assert_eq!(s.talk_chats.outgoing.len(), 1);
    // Done: the server's own count takes over.
    outbox(&mut s, vec![]);
    s.apply(event(talk::Event::Changed { account: "sample".into(), room: "r1".into(), messages: vec![thumbs(3, true)] }));
    assert_eq!(chip(&s, "3"), [(THUMB.to_string(), 3, true)]);
    assert!(s.talk_chats.outgoing.is_empty());
    done(s);
}

#[test]
fn a_chip_clicked_twice_shows_the_last_wish_and_sends_both() {
    let mut s = started("talk-gestures-2");
    can(&mut s, true, true, true);
    show(&mut s, vec![thumbs(2, false)]);
    let first = s.run("talk.react", &json!({"chat": chat(), "message": "3", "emoji": THUMB})).unwrap();
    let second = s.run("talk.react", &json!({"chat": chat(), "message": "3", "emoji": THUMB})).unwrap();
    assert_eq!((first["on"].as_bool(), second["on"].as_bool()), (Some(true), Some(false)));
    let ons: Vec<bool> = talk_jobs(&mut s)
        .into_iter()
        .map(|j| match j {
            talk::Job::Change { what: OutKind::React { on, .. }, .. } => on,
            other => panic!("{other:?}"),
        })
        .collect();
    assert_eq!(ons, [true, false], "both go, in order");
    assert_eq!(chip(&s, "3"), [(THUMB.to_string(), 2, false)], "the last wish wins on screen");
    done(s);
}

#[test]
fn only_ones_own_recent_message_can_be_edited_or_deleted() {
    let mut s = started("talk-gestures-3");
    can(&mut s, true, true, true);
    show(&mut s, vec![said(1, "ana", 25), said(2, "ana", 7), said(3, "ana", 1), said(4, "bob", 1)]);
    let t = &s.talk_chats;
    let by_id = |id: &str| t.window.iter().find(|m| m.id == id).unwrap();
    let verdicts: Vec<(bool, bool)> =
        ["1", "2", "3", "4"].iter().map(|id| (t.editable(by_id(id), "ana", NOW), t.deletable(by_id(id), "ana", NOW))).collect();
    assert_eq!(verdicts, [(false, false), (true, false), (true, true), (false, false)]);
    let mut deleted = said(5, "ana", 1);
    deleted.deleted = Some(NOW * 1000);
    assert!(!t.editable(&deleted, "ana", NOW) && !t.deletable(&deleted, "ana", NOW));
    // The commands say the same.
    let edit = |s: &mut Session, id: &str| s.run("talk.edit", &json!({"chat": chat(), "message": id, "text": "better"}));
    let delete = |s: &mut Session, id: &str| s.run("talk.delete", &json!({"chat": chat(), "message": id}));
    assert!(edit(&mut s, "1").is_err() && edit(&mut s, "4").is_err());
    assert!(delete(&mut s, "2").is_err() && delete(&mut s, "4").is_err());
    assert!(talk_jobs(&mut s).is_empty(), "nothing went");
    edit(&mut s, "2").unwrap();
    delete(&mut s, "3").unwrap();
    let jobs = talk_jobs(&mut s);
    let [talk::Job::Change { what: OutKind::Edit { message: a, .. }, text, .. }, talk::Job::Change { what: OutKind::Delete { message: b, .. }, .. }] =
        jobs.as_slice()
    else {
        panic!("{jobs:?}")
    };
    assert_eq!((a.as_str(), text.as_str(), b.as_str()), ("2", "better", "3"));
    // Deleted once only.
    assert!(delete(&mut s, "3").is_err());
    done(s);
}

/// Asked of any service, the same answers: whose messages they are, and what the server lets be done,
/// are the open room's account's.
#[test]
fn what_can_be_done_is_said_alike_of_every_service() {
    let mut s = started("talk-gestures-common");
    can(&mut s, true, true, true);
    show(&mut s, vec![said(1, "ana", 25), said(2, "ana", 7), said(3, "ana", 1), said(4, "bob", 1)]);
    let of = ChatService::Talk;
    let verdicts = |s: &Session| -> Vec<(bool, bool, bool)> {
        s.talk_chats.window.iter().map(|m| (s.chat_editable(of, m), s.chat_deletable(of, m), s.chat_typed(of, &m.id).is_some())).collect()
    };
    assert_eq!(verdicts(&s), [(false, false, false), (true, false, true), (true, true, true), (false, false, false)]);
    assert_eq!((s.chat_open(of), s.chat_row(of, &chat()).map(|r| r.id.clone())), (Some(chat().as_str()), Some(chat())));
    assert_eq!((s.chat_open(ChatService::Teams), s.chat_row(ChatService::Teams, &chat())), (None, None), "Teams has none of it");
    s.run("talk.delete", &json!({"chat": chat(), "message": "3"})).unwrap();
    assert!(matches!(s.chat_change_of(of, "3").map(|o| &o.what), Some(OutKind::Delete { .. })) && s.chat_change_of(of, "2").is_none());
    assert_eq!(verdicts(&s).get(2), Some(&(false, false, false)), "it is being deleted");
    s.talk_chats.open = None;
    assert!(verdicts(&s).iter().all(|v| *v == (false, false, false)), "nothing without an open room");
    done(s);
}

/// `delete-messages-unlimited`: the age of a message no longer counts for its deletion, and only
/// for that; without `delete-messages` nothing is deleted.
#[test]
fn a_server_without_a_time_limit_deletes_an_old_message() {
    let mut s = started("talk-gestures-unlimited");
    let unlimited = |s: &mut Session, delete: bool| {
        let c = NextcloudCaps { delete_messages_unlimited: true, ..caps(true, true, delete) };
        s.apply(Event::NextcloudChecked { account: "sample".into(), caps: Some(c), error: None, token_user: None });
        s.take_jobs();
    };
    unlimited(&mut s, true);
    let mut gone = said(3, "ana", 400 * 24);
    gone.deleted = Some(NOW * 1000);
    show(&mut s, vec![said(1, "ana", 400 * 24), said(2, "bob", 1), gone]);
    let verdicts = |s: &Session| -> Vec<(bool, bool)> {
        s.talk_chats.window.iter().map(|m| (s.talk_chats.editable(m, "ana", NOW), s.talk_chats.deletable(m, "ana", NOW))).collect()
    };
    // In creation order: the two old ones, then bob's.
    assert_eq!(verdicts(&s), [(false, true), (false, false), (false, false)]);
    unlimited(&mut s, false);
    assert!(verdicts(&s).iter().all(|(_, delete)| !delete), "a server that doesn't delete");
    unlimited(&mut s, true);
    s.run("talk.delete", &json!({"chat": chat(), "message": "1"})).unwrap();
    let jobs = talk_jobs(&mut s);
    assert!(matches!(jobs.as_slice(), [talk::Job::Change { what: OutKind::Delete { message, .. }, .. }] if message == "1"), "{jobs:?}");
    done(s);
}

#[test]
fn no_gesture_without_its_capability() {
    let mut s = started("talk-gestures-4");
    show(&mut s, vec![said(2, "ana", 1), said(3, "bob", 1)]);
    let all = |s: &mut Session| {
        [
            s.run("talk.react", &json!({"chat": chat(), "message": "3", "emoji": THUMB})).is_ok(),
            s.run("talk.edit", &json!({"chat": chat(), "message": "2", "text": "x"})).is_ok(),
            s.run("talk.delete", &json!({"chat": chat(), "message": "2"})).is_ok(),
        ]
    };
    assert_eq!(all(&mut s), [false, false, false]);
    can(&mut s, true, false, false);
    assert_eq!(all(&mut s), [true, false, false]);
    can(&mut s, false, true, false);
    assert_eq!(all(&mut s), [false, true, false]);
    let m = s.talk_chats.window.iter().find(|m| m.id == "2").unwrap();
    assert!(s.talk_chats.editable(m, "ana", NOW) && !s.talk_chats.deletable(m, "ana", NOW));
    can(&mut s, false, false, true);
    assert_eq!(all(&mut s), [false, false, true]);
    done(s);
}

#[test]
fn a_reply_names_a_replyable_message_of_the_open_room() {
    let mut s = started("talk-gestures-5");
    let mut closed = said(4, "bob", 1);
    closed.replyable = false;
    show(&mut s, vec![said(3, "bob", 1), closed]);
    s.run("talk.send", &json!({"text": "Agreed", "replyTo": "3"})).unwrap();
    s.run("talk.send", &json!({"text": "Plain"})).unwrap();
    s.run("talk.send", &json!({"text": "Plain", "replyTo": null})).unwrap();
    let replies: Vec<Option<i64>> = talk_jobs(&mut s)
        .into_iter()
        .map(|j| match j {
            talk::Job::Send { place, .. } => place.reply_to,
            other => panic!("{other:?}"),
        })
        .collect();
    assert_eq!(replies, [Some(3), None, None]);
    for bad in [json!("4"), json!("99"), json!("x"), json!(""), json!("-3"), json!("0"), json!(3), json!(["3"]), json!("3 ")] {
        assert!(s.run("talk.send", &json!({"text": "No", "replyTo": bad})).is_err(), "{bad}");
    }
    assert!(talk_jobs(&mut s).is_empty());
    done(s);
}

#[test]
fn talk_gestures_refuse_junk_params() {
    let mut s = started("talk-gestures-6");
    can(&mut s, true, true, true);
    show(&mut s, vec![said(2, "ana", 1), said(3, "bob", 1)]);
    let huge = "9".repeat(10_000);
    let react = [
        json!({}),
        json!({"chat": chat(), "message": "3"}),
        json!({"chat": chat(), "message": "3", "emoji": ""}),
        json!({"chat": chat(), "message": "3", "emoji": "like"}),
        json!({"chat": chat(), "message": "3", "emoji": "\u{1F600}".repeat(33)}),
        json!({"chat": chat(), "message": "3", "emoji": "\u{202E}\u{1F600}"}),
        json!({"chat": chat(), "message": "3", "emoji": "\u{1F600}\n"}),
        json!({"chat": chat(), "message": "3", "emoji": 5}),
        json!({"chat": chat(), "message": "99", "emoji": THUMB}),
        json!({"chat": chat(), "message": huge, "emoji": THUMB}),
        json!({"chat": row_id("sample", "r2"), "message": "3", "emoji": THUMB}),
        json!({"chat": 5, "message": 3, "emoji": THUMB}),
        json!(null),
    ];
    for p in &react {
        assert!(s.run("talk.react", p).is_err(), "{p}");
    }
    let edit = [
        json!({}),
        json!({"chat": chat(), "message": "2"}),
        json!({"chat": chat(), "message": "2", "text": "  "}),
        json!({"chat": chat(), "message": "2", "text": 4}),
        json!({"chat": chat(), "message": "2", "text": "x".repeat(40_000)}),
        json!({"chat": chat(), "message": "2", "local": "talk-1", "text": "x"}),
        json!({"chat": chat(), "local": "nope", "text": "x"}),
        json!({"chat": chat(), "message": "99", "text": "x"}),
        json!({"chat": chat(), "message": "2", "text": "x", "mentions": [[0, 9, "a"]]}),
        json!({"chat": "elsewhere", "message": "2", "text": "x"}),
    ];
    for p in &edit {
        assert!(s.run("talk.edit", p).is_err(), "{p}");
    }
    let delete = [
        json!({}),
        json!({"chat": chat()}),
        json!({"chat": chat(), "message": ""}),
        json!({"chat": chat(), "message": "99"}),
        json!({"chat": "x", "message": "2"}),
    ];
    for p in &delete {
        assert!(s.run("talk.delete", p).is_err(), "{p}");
    }
    for p in [
        json!({}),
        json!({"chat": chat()}),
        json!({"chat": chat(), "message": "99"}),
        json!({"chat": "x", "message": "3"}),
        json!({"chat": chat(), "message": 3}),
    ] {
        assert!(s.run("talk.reactors", &p).is_err(), "{p}");
    }
    assert!(talk_jobs(&mut s).is_empty(), "nothing of it went");
    assert!(s.talk_chats.outgoing.is_empty());
    done(s);
}

#[test]
fn an_edit_of_a_send_not_gone_revises_it_and_one_gone_waits_for_its_id() {
    let mut s = started("talk-gestures-7");
    can(&mut s, true, true, true);
    show(&mut s, vec![said(3, "bob", 1)]);
    let local = s.run("talk.send", &json!({"text": "First"})).unwrap()["local"].as_str().unwrap().to_string();
    talk_jobs(&mut s);
    let item = |state| Outgoing {
        seq: 1,
        local: local.clone(),
        chat: chat(),
        body: Default::default(),
        mentions: vec![],
        what: OutKind::Send,
        parts: vec![],
        state,
        thread: None,
        title: None,
        ..Default::default()
    };
    outbox(&mut s, vec![item(OutState::Waiting)]);
    s.run("talk.edit", &json!({"chat": chat(), "local": local, "text": "Second"})).unwrap();
    assert_eq!(talk_jobs(&mut s), [talk::Job::Revise { account: "sample".into(), local: local.clone(), text: "Second".into() }]);
    assert_eq!(s.talk_chats.outgoing[0].body.plain(), "Second", "shown as revised");
    outbox(&mut s, vec![item(OutState::Sending)]);
    s.run("talk.edit", &json!({"chat": chat(), "local": local, "text": "Third"})).unwrap();
    let jobs = talk_jobs(&mut s);
    let [talk::Job::Change { what: OutKind::Edit { message, .. }, text, .. }] = jobs.as_slice() else { panic!("{jobs:?}") };
    assert_eq!((message.clone(), text.as_str()), (format!("local:{local}"), "Third"));
    done(s);
}

#[test]
fn who_reacted_is_asked_and_only_the_answer_asked_for_is_kept() {
    let mut s = started("talk-gestures-8");
    can(&mut s, true, true, true);
    show(&mut s, vec![thumbs(2, false)]);
    let ask = s.run("talk.reactors", &json!({"chat": chat(), "message": "3"})).unwrap()["ask"].as_u64().unwrap();
    assert_eq!(talk_jobs(&mut s), [talk::Job::Reactors { account: "sample".into(), room: "r1".into(), message: 3, ask }]);
    let list =
        |n: usize| vec![TalkReactors { emoji: THUMB.into(), people: (0..n).map(|i| from(&format!("u{i}"))).collect(), count: 500, mine: false }];
    let answer = |s: &mut Session, ask: u64, n: usize| {
        s.apply(event(talk::Event::Reactors { account: "sample".into(), ask, room: "r1".into(), message: "3".into(), list: list(n) }));
    };
    answer(&mut s, ask + 1, 2);
    assert!(s.talk_chats.reactors.is_none(), "another ask's answer is dropped");
    answer(&mut s, ask, 400);
    let (row, message, kept) = s.talk_chats.reactors.clone().unwrap();
    assert_eq!((row, message.as_str()), (chat(), "3"));
    assert!(kept.iter().map(|k| k.people.len()).sum::<usize>() <= 100);
    // Another room opened: forgotten.
    s.run("talk.open", &json!({"chat": row_id("sample", "r2")})).unwrap();
    assert!(s.talk_chats.reactors.is_none());
    done(s);
}

fn around(s: &mut Session, ids: std::ops::RangeInclusive<i64>, at: i64, found: bool) {
    let messages = if found { ids.map(|i| said(i, "bob", 1)).collect() } else { Vec::new() };
    s.apply(event(talk::Event::Around { account: "sample".into(), room: "r1".into(), messages, at: at.to_string(), found }));
}

fn window(s: &Session) -> Vec<i64> {
    s.talk_chats.window.iter().map(|m| m.id.parse().unwrap()).collect()
}

#[test]
fn a_quote_opens_the_conversation_at_the_message_it_quotes() {
    let mut s = started("talk-gestures-11");
    can(&mut s, true, true, true);
    show(&mut s, vec![said(100, "ana", 1), said(101, "bob", 1)]);
    let r = s.run("talk.openAt", &json!({"chat": chat(), "message": "40"})).unwrap();
    assert_eq!(r["asked"], true);
    let jobs = talk_jobs(&mut s);
    assert!(matches!(&jobs[..], [talk::Job::OpenAt { room, message: 40, .. }] if room == "r1"), "{jobs:?}");
    // Another message's answer, or one nobody asked for, is not obeyed.
    around(&mut s, 30..=50, 41, true);
    around(&mut s, 30..=50, 40, true);
    assert_eq!(window(&s), (30..=50).collect::<Vec<_>>());
    assert!(s.talk_chats.newer_left_out && s.talk_chats.more_before);
    assert_eq!(s.talk_chats.focus.as_deref(), Some("40"));
    assert!(s.talk_chats.note.is_none());
    // Asked once: a second answer is dropped.
    around(&mut s, 60..=70, 40, true);
    assert_eq!(window(&s), (30..=50).collect::<Vec<_>>());
    // News of the room don't come in under it.
    s.apply(event(talk::Event::News { account: "sample".into(), room: "r1".into(), messages: vec![said(200, "bob", 0)] }));
    assert_eq!(window(&s).last(), Some(&50));
    done(s);
}

/// A conversation read up to its newest, then opened at an old message (a quote, a search's
/// result): a message said meanwhile, which the window leaves out, never makes the read mark go
/// back to the end of that window on the server.
#[test]
fn a_jump_to_an_old_message_never_moves_the_read_mark_back() {
    let mut s = started("talk-gestures-mark-back");
    can(&mut s, true, true, true);
    s.module = crate::Module::Talk;
    let listed = |unread: u32| {
        let r1 = TalkRoom { token: "r1".into(), name: "Agenda".into(), last_activity: 100, unread, last_read: 250, ..Default::default() };
        event(talk::Event::Rooms { account: "sample".into(), rooms: vec![r1], invitations: vec![], full: false })
    };
    s.apply(listed(0));
    show(&mut s, (200..=250).map(|i| said(i, "bob", 1)).collect());
    s.run("talk.openAt", &json!({"chat": chat(), "message": "40"})).unwrap();
    talk_jobs(&mut s);
    around(&mut s, 30..=50, 40, true);
    s.apply(event(talk::Event::News { account: "sample".into(), room: "r1".into(), messages: vec![said(251, "bob", 0)] }));
    s.apply(listed(1));
    let back: Vec<talk::Job> = talk_jobs(&mut s).into_iter().filter(|j| matches!(j, talk::Job::MarkRead { last, .. } if *last < 250)).collect();
    assert!(back.is_empty(), "the read mark sent back: {back:?}");
    done(s);
}

#[test]
fn a_quote_older_than_what_the_server_gives_leaves_the_conversation_as_it_is() {
    let mut s = started("talk-gestures-12");
    can(&mut s, true, true, true);
    show(&mut s, vec![said(100, "ana", 1), said(101, "bob", 1)]);
    s.run("talk.openAt", &json!({"chat": chat(), "message": "40"})).unwrap();
    talk_jobs(&mut s);
    around(&mut s, 0..=0, 40, false);
    assert_eq!(window(&s), [100, 101]);
    assert_eq!(s.talk_chats.open.as_deref(), Some(chat().as_str()));
    assert!(!s.talk_chats.newer_left_out && s.talk_chats.focus.is_none());
    assert_eq!(s.talk_chats.note.as_deref(), Some("This message is older than the page loaded"));
    // Another room opened: the note goes with the room.
    s.run("talk.open", &json!({"chat": row_id("sample", "r2")})).unwrap();
    assert!(s.talk_chats.note.is_none());
    done(s);
}

#[test]
fn talk_open_at_refuses_junk_params() {
    let mut s = started("talk-gestures-9");
    can(&mut s, true, true, true);
    show(&mut s, vec![said(100, "ana", 1)]);
    let huge = "9".repeat(10_000);
    for p in [
        json!({}),
        json!({"chat": chat()}),
        json!({"message": "40"}),
        json!({"chat": "x", "message": "40"}),
        json!({"chat": chat(), "message": 40}),
        json!({"chat": chat(), "message": "0"}),
        json!({"chat": chat(), "message": "-4"}),
        json!({"chat": chat(), "message": "x"}),
        json!({"chat": chat(), "message": "040"}),
        json!({"chat": chat(), "message": huge}),
        json!({"chat": chat(), "message": "99999999999999999999"}),
    ] {
        assert!(s.run("talk.openAt", &p).is_err(), "{p}");
    }
    assert!(talk_jobs(&mut s).is_empty(), "nothing of it went");
    done(s);
}

#[test]
fn an_answer_for_a_room_no_longer_open_is_dropped() {
    let mut s = started("talk-gestures-10");
    can(&mut s, true, true, true);
    show(&mut s, vec![said(100, "ana", 1)]);
    s.run("talk.openAt", &json!({"chat": chat(), "message": "40"})).unwrap();
    talk_jobs(&mut s);
    s.run("talk.open", &json!({"chat": row_id("sample", "r2")})).unwrap();
    around(&mut s, 30..=50, 40, true);
    assert!(s.talk_chats.window.is_empty() && s.talk_chats.focus.is_none());
    done(s);
}

#[test]
fn who_reacted_is_not_asked_where_the_server_takes_no_reaction() {
    let mut s = started("talk-gestures-reactors-caps");
    can(&mut s, false, true, true);
    show(&mut s, vec![thumbs(2, false)]);
    assert!(s.run("talk.reactors", &json!({"chat": chat(), "message": "3"})).is_err());
    assert!(talk_jobs(&mut s).is_empty());
    done(s);
}
