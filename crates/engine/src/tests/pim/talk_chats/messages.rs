// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Engine tests: what a Talk message offers ([`Session::message_actions`]), by the rules of the
//! bar over a message; forwarding and replying privately, which prepare a box and send nothing by
//! themselves (a conversation of two made only when the reply is sent); a message's link made of
//! a number only; unread from a message; the pinned messages and the reminders the worker says,
//! bounded, a reminder taken off only when it was set from here; every change asking an agent.

use quatrelle_model::pim::teams::{Attachment, ChatSetting, MAX_AHEAD, MAX_PINNED, MessageKind, Outcome, PinnedMessage, SetReminder};

use super::actions::{checked, full_caps};
use super::*;
use crate::{ChatAction, ChatActionId, ChatService};

use ChatActionId as A;

const ACCOUNT: &str = "sample";

fn r(token: &str) -> String {
    row_id(ACCOUNT, token)
}

/// Every capability a message's menu reads.
fn message_caps() -> NextcloudCaps {
    NextcloudCaps { reactions: true, edit_messages: true, delete_messages: true, ..full_caps() }
}

fn said(token: &str, id: i64, from: Sender, words: &str) -> ChatMessage {
    let mut m = message(token, id, from);
    m.body =
        ChatText { blocks: words.split('\n').map(|l| Block { runs: vec![Run { text: l.into(), ..Run::default() }], ..Block::default() }).collect() };
    m.replyable = true;
    m
}

/// `r1` open (a group the user moderates), `r2` a group, `d1` the conversation of two with Bob,
/// `ro` a read-only room; `r1`'s window: Bob's 10, the user's 11, a system line 12, a guest's 13,
/// a user of another server's 14, a deleted 15, Carl's file 16, Carl's 17, one unshowable 18.
fn opened(name: &str) -> Session {
    let mut s = started(name);
    checked(&mut s, message_caps());
    rooms(
        &mut s,
        ACCOUNT,
        vec![
            TalkRoom { participant_type: 1, ..room("r1", "Agenda", 100) },
            TalkRoom { participant_type: 3, ..room("r2", "Budget", 200) },
            TalkRoom { kind: ChatKind::OneOnOne, peer: Some("bob".into()), participant_type: 1, ..room("d1", "Bob Stone", 50) },
            TalkRoom { read_only: true, participant_type: 3, ..room("ro", "News", 40) },
        ],
    );
    open(&mut s, "r1");
    let mut system = said("r1", 12, Sender::Nobody, "Bob joined");
    system.kind = MessageKind::System;
    let mut deleted = said("r1", 15, user("bob", "Bob Stone"), "");
    deleted.deleted = Some(NOW * 1000);
    let mut file = said("r1", 16, user("carl", "Carl Diaz"), "");
    file.attachments = vec![Attachment::Shared {
        id: "7".into(),
        name: "plan.pdf".into(),
        path: None,
        link: None,
        size: None,
        mime: None,
        preview: None,
        audio: false,
        voice: false,
        no_save: false,
    }];
    let mut unshowable = said("r1", 18, user("carl", "Carl Diaz"), "");
    unshowable.unshowable = true;
    let messages = vec![
        said("r1", 10, user("bob", "Bob Stone"), "Lunch at noon?\nOr later"),
        said("r1", 11, user("ana", "Ana Lima"), "Yes"),
        system,
        said("r1", 13, Sender::Guest { id: "g1".into(), name: "Visitor".into() }, "Hello"),
        said("r1", 14, Sender::Federated { id: "zoe".into(), name: "Zoe".into(), server: "other.example".into() }, "Hi"),
        deleted,
        file,
        said("r1", 17, user("carl", "Carl Diaz"), "See you"),
        unshowable,
    ];
    s.apply(event(talk::Event::Messages { account: ACCOUNT.into(), room: "r1".into(), messages, older: false, more_before: false }));
    s.take_jobs();
    s
}

fn listed(actions: &[ChatAction]) -> Vec<ChatActionId> {
    actions.iter().map(|a| a.id).collect()
}

/// What the message's menu shows: the entries possible.
fn offered(s: &Session, chat: &str, message: &str) -> Vec<ChatActionId> {
    s.message_actions(ChatService::Talk, chat, message).into_iter().filter(|a| a.possible).map(|a| a.id).collect()
}

fn entry(s: &Session, chat: &str, message: &str, id: ChatActionId) -> ChatAction {
    s.message_actions(ChatService::Talk, chat, message).into_iter().find(|a| a.id == id).unwrap_or_else(|| panic!("{id:?} listed"))
}

fn setting_done(s: &mut Session, token: &str, setting: ChatSetting, outcome: Outcome) {
    s.apply(event(talk::Event::SettingDone { account: ACCOUNT.into(), room: token.into(), setting, outcome }));
}

fn reminders(s: &mut Session, set_here: Vec<SetReminder>, due: Vec<SetReminder>) {
    s.apply(event(talk::Event::Reminders { account: ACCOUNT.into(), set_here, due }));
}

fn reminder(room: &str, message: &str, at: i64) -> SetReminder {
    SetReminder { room: room.into(), message: message.into(), at }
}

/// Whether a job sends something or makes a room.
fn sends(j: &talk::Job) -> bool {
    matches!(j, talk::Job::Send { .. } | talk::Job::SendPrivately { .. } | talk::Job::Create { .. })
}

#[test]
fn message_actions_follow_the_hover_rules() {
    let mut s = opened("talk-msg-hover");
    let chat = r("r1");
    // Every entry Talk has, in the menu's order; Restore is Teams'.
    let all = [
        A::Reply,
        A::ReplyPrivately,
        A::React,
        A::CopyText,
        A::CopyMessageLink,
        A::Forward,
        A::Pin,
        A::Remind,
        A::Unremind,
        A::UnreadFrom,
        A::Edit,
        A::Delete,
    ];
    assert_eq!(listed(&s.message_actions(ChatService::Talk, &chat, "10")), all);
    // Another's message: neither edited nor deleted.
    assert_eq!(
        offered(&s, &chat, "10"),
        [A::Reply, A::ReplyPrivately, A::React, A::CopyText, A::CopyMessageLink, A::Forward, A::Pin, A::Remind, A::UnreadFrom]
    );
    // The user's own: edited and deleted, never answered privately nor unread from.
    assert_eq!(offered(&s, &chat, "11"), [A::Reply, A::React, A::CopyText, A::CopyMessageLink, A::Forward, A::Pin, A::Remind, A::Edit, A::Delete]);
    // A file: not forwarded (text only).
    assert!(!offered(&s, &chat, "16").contains(&A::Forward));
    // No menu on a system line, a deleted message, one that can't be shown, one the window
    // doesn't hold, nor on a message of a room that isn't open.
    for (m, what) in [("12", "a system line"), ("15", "a deleted message"), ("18", "an unshowable one"), ("99", "one not in the window")] {
        assert!(s.message_actions(ChatService::Talk, &chat, m).is_empty(), "{what}");
    }
    assert!(s.message_actions(ChatService::Talk, &r("r2"), "10").is_empty(), "a room not open");
    assert!(s.message_actions(ChatService::Talk, "nonsense", "10").is_empty());

    // Each entry names its command and its params; those the screen completes are said.
    let pin = entry(&s, &chat, "10", A::Pin);
    assert_eq!((pin.command, pin.params), (Some("talk.pin"), json!({"chat": chat, "message": "10", "on": true})));
    let forward = entry(&s, &chat, "10", A::Forward);
    assert_eq!((forward.command, forward.params), (Some("talk.forward"), json!({"chat": chat, "message": "10"})));
    assert_eq!(entry(&s, &chat, "10", A::ReplyPrivately).command, Some("talk.replyPrivately"));
    assert_eq!(entry(&s, &chat, "10", A::CopyMessageLink).command, Some("talk.messageLink"));
    assert_eq!(entry(&s, &chat, "10", A::UnreadFrom).command, Some("talk.unreadFrom"));
    assert_eq!(entry(&s, &chat, "10", A::Remind).command, Some("talk.remind"));
    assert_eq!(entry(&s, &chat, "10", A::CopyText).command, None, "the screen copies");
    assert_eq!(entry(&s, &chat, "10", A::Reply).command, None, "the screen quotes it in the box");
    // `talk.actions` gives the same list for a message.
    let asked = s.run("talk.actions", &json!({"chat": chat, "message": "10"})).unwrap();
    assert_eq!(asked, serde_json::to_value(s.message_actions(ChatService::Talk, &chat, "10")).unwrap());

    // A message being deleted has no menu.
    s.run("talk.delete", &json!({"chat": chat, "message": "11"})).unwrap();
    assert!(s.message_actions(ChatService::Talk, &chat, "11").is_empty(), "being deleted");

    // A member who doesn't moderate pins nothing.
    rooms(&mut s, ACCOUNT, vec![TalkRoom { participant_type: 3, ..room("r1", "Agenda", 100) }]);
    assert!(!offered(&s, &chat, "10").contains(&A::Pin));
    // A read-only room: nothing written (no reply, reaction, edit nor deletion).
    rooms(&mut s, ACCOUNT, vec![TalkRoom { participant_type: 1, read_only: true, ..room("r1", "Agenda", 100) }]);
    let read_only = offered(&s, &chat, "10");
    assert!(!read_only.contains(&A::Reply) && !read_only.contains(&A::React), "{read_only:?}");
    // A server without the capabilities: no reaction, pin, reminder nor unread from.
    rooms(&mut s, ACCOUNT, vec![TalkRoom { participant_type: 1, ..room("r1", "Agenda", 100) }]);
    checked(&mut s, caps(true));
    assert_eq!(offered(&s, &chat, "10"), [A::Reply, A::ReplyPrivately, A::CopyText, A::CopyMessageLink, A::Forward]);
    // Teams' messages are not Talk's.
    assert!(s.message_actions(ChatService::Teams, &chat, "10").is_empty());
    done(s);
}

#[test]
fn reply_privately_is_absent_for_a_guest_a_federated_user_or_oneself() {
    let mut s = opened("talk-msg-private-who");
    let chat = r("r1");
    assert!(offered(&s, &chat, "10").contains(&A::ReplyPrivately), "a user of this server");
    for (m, who) in [("11", "oneself"), ("13", "a guest"), ("14", "a user of another server")] {
        assert!(!offered(&s, &chat, m).contains(&A::ReplyPrivately), "{who}");
        assert!(s.run("talk.replyPrivately", &json!({"chat": chat, "message": m})).is_err(), "{who}: refused");
    }
    // In a conversation of two, nothing is more private.
    open(&mut s, "d1");
    s.apply(event(talk::Event::Messages {
        account: ACCOUNT.into(),
        room: "d1".into(),
        messages: vec![said("d1", 30, user("bob", "Bob Stone"), "Hi")],
        older: false,
        more_before: false,
    }));
    assert!(!offered(&s, &r("d1"), "30").contains(&A::ReplyPrivately));
    assert!(s.talk_chats.private_reply.is_none());
    assert!(talk_jobs(&mut s).iter().all(|j| !sends(j)));
    done(s);
}

#[test]
fn forwarding_sends_nothing() {
    let mut s = opened("talk-msg-forward");
    let before = s.forward_text(ChatService::Talk, &r("r1"), "10");
    let out = s.run("talk.forward", &json!({"chat": r("r1"), "message": "10", "to": r("r2")})).unwrap();
    let text = out["text"].as_str().unwrap().to_string();
    assert_eq!(out["chat"], json!(r("r2")));
    assert_eq!(text, "Bob Stone, 2025-11-15 09:46:\n> Lunch at noon?\n> Or later", "the author, the date, the quote");
    assert_eq!(before.as_deref(), Some(text.as_str()));
    assert_eq!(s.forward_text(ChatService::Talk, &r("r1"), "10"), None, "the open room's only");
    // The destination opens with the text for its box; nothing goes out.
    assert_eq!(s.talk_chats.open, Some(r("r2")));
    assert_eq!(s.take_talk_prepared(), Some((r("r2"), text)));
    assert_eq!(s.take_talk_prepared(), None, "taken once");
    let jobs = talk_jobs(&mut s);
    assert!(jobs.iter().all(|j| !sends(j)), "nothing is sent: {jobs:?}");
    assert!(jobs.iter().any(|j| matches!(j, talk::Job::Open { room: Some(t), .. } if t == "r2")), "{jobs:?}");
    assert_eq!(s.talk_chats.unsent, 0);
    assert!(s.registry().get("talk.forward").unwrap().asks.is_none(), "it sends nothing: sending asks");
    done(s);
}

#[test]
fn a_forwarded_text_is_cut_at_the_servers_limit() {
    let mut s = opened("talk-msg-forward-cut");
    s.apply(event(talk::Event::Messages {
        account: ACCOUNT.into(),
        room: "r1".into(),
        messages: vec![said("r1", 40, user("bob", "Bob\u{202E} Stone"), &format!("{}\u{7}", "a".repeat(40_000)))],
        older: false,
        more_before: false,
    }));
    let text = s.forward_text(ChatService::Talk, &r("r1"), "40").unwrap();
    assert!(text.chars().count() <= talk::MAX_TEXT.min(TALK_MAX_LENGTH as usize), "{}", text.chars().count());
    assert!(text.ends_with('…'), "said cut");
    assert!(!text.contains('\u{202E}') && !text.contains('\u{7}'), "no control nor direction mark");
    done(s);
}

#[test]
fn forwarding_refuses_another_account_or_a_read_only_room() {
    let mut s = opened("talk-msg-forward-where");
    let b = s.run("account.add", &json!({"email": "b@example.org", "local": true})).unwrap()["account"].as_str().unwrap().to_string();
    nextcloud(&mut s, &b, true);
    rooms(&mut s, &b, vec![room("x1", "Elsewhere", 10)]);
    s.take_jobs();
    for (to, message, why) in [
        (row_id(&b, "x1"), "10", "another account"),
        (r("ro"), "10", "a read-only room"),
        (r("nowhere"), "10", "a room not listed"),
        (r("r2"), "16", "a file"),
        (r("r2"), "12", "a system line"),
        (r("r2"), "99", "a message the window doesn't show"),
    ] {
        assert!(s.run("talk.forward", &json!({"chat": r("r1"), "message": message, "to": to})).is_err(), "{why}");
    }
    assert_eq!(s.talk_chats.open, Some(r("r1")), "nothing opened");
    assert!(talk_jobs(&mut s).is_empty());
    assert_eq!(s.take_talk_prepared(), None);
    done(s);
}

#[test]
fn a_private_reply_opens_the_listed_one_to_one() {
    let mut s = opened("talk-msg-private-listed");
    assert_eq!(s.talk_chats.row(&r("d1")).and_then(|w| w.person.clone()), Some("bob".into()), "a conversation of two names its other person");
    let out = s.run("talk.replyPrivately", &json!({"chat": r("r1"), "message": "10"})).unwrap();
    assert_eq!((out["chat"].clone(), out["user"].clone(), out["name"].clone()), (json!(r("d1")), json!("bob"), json!("Bob Stone")));
    assert_eq!(s.talk_chats.open, Some(r("d1")), "the conversation of two opens");
    let (chat, text) = s.take_talk_prepared().unwrap();
    assert_eq!(chat, r("d1"));
    assert!(text.starts_with("Bob Stone, 2025-11-15 09:46:\n> Lunch at noon?\n> Or later"), "{text:?}");
    assert_eq!(out["text"], json!(text));
    assert!(s.talk_chats.private_reply.is_none(), "no draft waits: the room is there");
    assert!(talk_jobs(&mut s).iter().all(|j| !sends(j)), "nothing is sent");
    done(s);
}

/// A conversation of two of another server that bears the author's id isn't theirs: the private
/// reply waits, and is never prepared there.
#[test]
fn a_private_reply_never_opens_another_servers_one_to_one() {
    let mut s = opened("talk-msg-private-elsewhere");
    let far = TalkRoom { kind: ChatKind::OneOnOne, peer: Some("carl".into()), federated: true, ..room("far", "Carl Diaz", 500) };
    s.apply(event(talk::Event::Rooms { account: ACCOUNT.into(), rooms: vec![far], invitations: vec![], full: false }));
    let out = s.run("talk.replyPrivately", &json!({"chat": r("r1"), "message": "17"})).unwrap();
    assert_eq!((out.get("chat"), s.talk_chats.open.clone()), (None, Some(r("r1"))));
    assert_eq!(s.talk_chats.private_reply.as_ref().map(|p| p.user.as_str()), Some("carl"));
    done(s);
}

#[test]
fn a_private_reply_to_someone_unlisted_is_made_only_when_sent() {
    let mut s = opened("talk-msg-private-new");
    let out = s.run("talk.replyPrivately", &json!({"chat": r("r1"), "message": "17"})).unwrap();
    assert_eq!(out.get("chat"), None, "no conversation of two yet");
    assert_eq!((out["user"].clone(), out["name"].clone()), (json!("carl"), json!("Carl Diaz")));
    assert_eq!(s.talk_chats.open, Some(r("r1")), "nothing else opens");
    let p = s.talk_chats.private_reply.clone().unwrap();
    assert_eq!(
        (p.chat.as_str(), p.message.as_str(), p.user.as_str(), p.text.as_str()),
        (r("r1").as_str(), "17", "carl", out["text"].as_str().unwrap())
    );
    assert!(talk_jobs(&mut s).is_empty(), "nothing is made nor sent before Send");

    // Sending another message's reply, or an empty one, is refused.
    assert!(s.run("talk.sendPrivately", &json!({"chat": r("r1"), "message": "10", "text": "Later?"})).is_err());
    assert!(s.run("talk.sendPrivately", &json!({"chat": r("r1"), "message": "17", "text": "  "})).is_err());
    // Offline: refused, the draft kept.
    s.apply(event(talk::Event::Status { account: ACCOUNT.into(), status: Status::Offline }));
    assert!(s.run("talk.sendPrivately", &json!({"chat": r("r1"), "message": "17", "text": "Later?"})).is_err());
    assert!(s.talk_chats.private_reply.is_some() && talk_jobs(&mut s).is_empty());
    up_to_date(&mut s, ACCOUNT);

    // Sent: one job, which makes the conversation of two then sends.
    let local =
        s.run("talk.sendPrivately", &json!({"chat": r("r1"), "message": "17", "text": "Later?"})).unwrap()["local"].as_str().unwrap().to_string();
    assert_eq!(
        talk_jobs(&mut s),
        [talk::Job::SendPrivately { account: ACCOUNT.into(), user: "carl".into(), local: local.clone(), text: "Later?".into() }]
    );
    // Refused: said, the draft kept to be sent again.
    s.apply(event(talk::Event::PrivateDone { account: ACCOUNT.into(), local: local.clone(), room: None, outcome: Outcome::Refused { code: 403 } }));
    assert!(s.notices.iter().any(|n| n.text == "The server refused the private reply: nothing was sent"));
    assert_eq!(s.talk_chats.private_reply.as_ref().and_then(|p| p.sending.clone()), None);
    let local =
        s.run("talk.sendPrivately", &json!({"chat": r("r1"), "message": "17", "text": "Later?"})).unwrap()["local"].as_str().unwrap().to_string();
    // Made and sent: it is listed and opens.
    s.apply(event(talk::Event::PrivateDone { account: ACCOUNT.into(), local, room: Some("d2".into()), outcome: Outcome::Done }));
    assert_eq!(s.talk_chats.open, Some(r("d2")));
    assert!(s.talk_chats.private_reply.is_none());
    let row = s.talk_chats.row(&r("d2")).cloned().unwrap();
    assert_eq!((row.kind, row.person.as_deref(), row.name.as_str()), (ChatKind::OneOnOne, Some("carl"), "Carl Diaz"));
    // An answer for a reply nobody sent is passed over.
    s.apply(event(talk::Event::PrivateDone { account: ACCOUNT.into(), local: "talk-x".into(), room: Some("d3".into()), outcome: Outcome::Done }));
    assert!(s.talk_chats.row(&r("d3")).is_none());
    done(s);
}

#[test]
fn unread_from_here_marks_the_message_before() {
    let mut s = opened("talk-msg-unread-from");
    s.run("talk.unreadFrom", &json!({"chat": r("r1"), "message": "13"})).unwrap();
    assert_eq!(
        talk_jobs(&mut s),
        [talk::Job::Setting {
            account: ACCOUNT.into(),
            room: "r1".into(),
            setting: ChatSetting::ReadUpTo { message: "12".into(), at: NOW * 1000 + 12 }
        }]
    );
    assert_eq!(s.talk_chats.unread_kept, Some(r("r1")), "kept unread while on screen");
    // The window's first: the number before it.
    s.run("talk.unreadFrom", &json!({"chat": r("r1"), "message": "10"})).unwrap();
    assert!(
        matches!(talk_jobs(&mut s).as_slice(), [talk::Job::Setting { setting: ChatSetting::ReadUpTo { message, .. }, .. }] if message == "9"),
        "the number before the first"
    );
    // Never from one's own message, nor one the window doesn't show, nor without the server's `chat-unread`.
    assert!(s.run("talk.unreadFrom", &json!({"chat": r("r1"), "message": "11"})).is_err());
    assert!(s.run("talk.unreadFrom", &json!({"chat": r("r1"), "message": "99"})).is_err());
    checked(&mut s, NextcloudCaps { chat_unread: false, ..message_caps() });
    assert!(s.run("talk.unreadFrom", &json!({"chat": r("r1"), "message": "13"})).is_err());
    assert!(talk_jobs(&mut s).iter().all(|j| !matches!(j, talk::Job::Setting { .. })));
    done(s);
}

#[test]
fn a_message_link_is_built_from_a_numeric_id_only() {
    let mut s = opened("talk-msg-link");
    let room_link = s.talk_link_of(&r("r1")).unwrap();
    assert_eq!(s.talk_message_link(&r("r1"), "10"), Some(format!("{room_link}#message_10")));
    for bad in ["", "0", "-3", "+10", "010", "1e3", "10#x", "../x", "10 ", " 10", "99999999999999999999", "１０"] {
        assert_eq!(s.talk_message_link(&r("r1"), bad), None, "{bad:?}");
    }
    assert_eq!(s.talk_message_link(&r("nowhere"), "10"), None, "a room not listed");
    assert_eq!(s.talk_message_link("../x@sample", "10"), None, "a token not checked");
    // A room not open has its messages' links too; nothing is opened.
    let out = s.run("talk.messageLink", &json!({"chat": r("r2"), "message": "5"})).unwrap();
    assert_eq!(out, json!({"link": format!("{}#message_5", s.talk_link_of(&r("r2")).unwrap())}));
    assert!(s.run("talk.messageLink", &json!({"chat": r("r2"), "message": "5x"})).is_err());
    assert!(s.open_urls.is_empty(), "copying a link opens nothing");
    done(s);
}

#[test]
fn unremind_is_offered_only_for_a_reminder_set_here() {
    let mut s = opened("talk-msg-unremind");
    let chat = r("r1");
    let unremind = |s: &Session, m: &str| offered(s, &chat, m).contains(&A::Unremind);
    assert!(!unremind(&s, "10"), "no reminder known");
    // Due, set elsewhere: not known as one set here.
    reminders(&mut s, vec![], vec![reminder("r1", "17", NOW - 60)]);
    assert_eq!(s.talk_chats.reminders_due, [reminder(&chat, "17", NOW - 60)], "named by the row");
    assert!(!unremind(&s, "17"));
    // Set from here, as the worker keeps them.
    reminders(&mut s, vec![reminder("r1", "10", NOW + 3_600)], vec![]);
    assert_eq!(s.talk_chats.reminders_here, [reminder(&chat, "10", NOW + 3_600)]);
    assert!(s.talk_chats.reminders_due.is_empty(), "the worker's word replaces the account's");
    assert!(unremind(&s, "10"));
    assert_eq!(entry(&s, &chat, "10", A::Unremind).params, json!({"chat": chat, "message": "10", "at": 0}));
    // Taken off: at once, one job.
    s.run("talk.remind", &json!({"chat": chat, "message": "10", "at": 0})).unwrap();
    assert!(!unremind(&s, "10") && s.talk_chats.reminders_here.is_empty());
    assert_eq!(
        talk_jobs(&mut s),
        [talk::Job::Setting { account: ACCOUNT.into(), room: "r1".into(), setting: ChatSetting::Remind { message: "10".into(), at: 0 } }]
    );
    // Refused: put back as the worker last said.
    setting_done(&mut s, "r1", ChatSetting::Remind { message: "10".into(), at: 0 }, Outcome::Refused { code: 404 });
    assert!(unremind(&s, "10"), "put back");
    // Set from the menu: offered at once; refused, it goes, and the others stay.
    s.run("talk.remind", &json!({"chat": chat, "message": "13", "at": NOW + 7_200})).unwrap();
    assert!(unremind(&s, "13"));
    setting_done(&mut s, "r1", ChatSetting::Remind { message: "13".into(), at: NOW + 7_200 }, Outcome::Refused { code: 404 });
    assert!(!unremind(&s, "13"), "the server's word");
    assert_eq!(s.talk_chats.reminders_here, [reminder(&chat, "10", NOW + 3_600)]);
    done(s);
}

#[test]
fn a_reminder_out_of_bounds_is_refused_before_any_job() {
    let mut s = opened("talk-msg-remind-bounds");
    let chat = r("r1");
    for at in [json!(NOW - 1), json!(NOW), json!(NOW + MAX_AHEAD + 1), json!(-5), json!("soon"), json!(null)] {
        assert!(s.run("talk.remind", &json!({"chat": chat, "message": "10", "at": at})).is_err(), "{at}");
    }
    assert!(s.run("talk.remind", &json!({"chat": chat, "message": "ten", "at": NOW + 60})).is_err());
    assert!(s.run("talk.remind", &json!({"chat": chat, "message": "17", "at": 0})).is_err(), "no reminder of it is known");
    assert!(talk_jobs(&mut s).is_empty());
    s.run("talk.remind", &json!({"chat": chat, "message": "10", "at": NOW + MAX_AHEAD})).unwrap();
    assert_eq!(talk_jobs(&mut s).len(), 1);
    checked(&mut s, NextcloudCaps { remind_me_later: false, ..message_caps() });
    assert!(s.run("talk.remind", &json!({"chat": chat, "message": "13", "at": NOW + 60})).is_err(), "without `remind-me-later`");
    assert!(talk_jobs(&mut s).iter().all(|j| !matches!(j, talk::Job::Setting { .. })));
    done(s);
}

#[test]
fn the_reminders_said_are_named_by_row_and_bounded() {
    let mut s = opened("talk-msg-reminders-junk");
    let b = s.run("account.add", &json!({"email": "b@example.org", "local": true})).unwrap()["account"].as_str().unwrap().to_string();
    nextcloud(&mut s, &b, true);
    s.apply(event(talk::Event::Reminders { account: b.clone(), set_here: vec![reminder("x1", "4", NOW + 60)], due: vec![] }));
    let mut many: Vec<SetReminder> = (1..=600).map(|i| reminder("r1", &i.to_string(), NOW + i)).collect();
    many.extend([
        reminder("../x", "1", NOW + 60),
        reminder("r1", "abc", NOW + 60),
        reminder("r1", "7", 0),
        reminder("r1", "8", NOW + MAX_AHEAD + 10),
    ]);
    reminders(&mut s, many, vec![reminder("r1", "-1", NOW), reminder("r2", "3", NOW - 10)]);
    let here: Vec<&SetReminder> = s.talk_chats.reminders_here.iter().filter(|x| x.room == r("r1")).collect();
    assert_eq!(here.len(), 500, "at most 500 an account");
    assert!(here.iter().all(|x| x.message.parse::<i64>().is_ok_and(|n| n > 0) && x.at > 0 && x.at <= NOW + MAX_AHEAD));
    assert!(s.talk_chats.reminders_here.contains(&reminder(&row_id(&b, "x1"), "4", NOW + 60)), "another account's are kept");
    assert_eq!(s.talk_chats.reminders_due, [reminder(&r("r2"), "3", NOW - 10)]);
    // An account no longer run takes its reminders away.
    s.run("account.remove", &json!({"account": b})).unwrap();
    assert!(s.talk_chats.reminders_here.iter().all(|x| !x.room.ends_with(&format!("@{b}"))), "{:?}", s.talk_chats.reminders_here);
    assert_eq!(s.talk_chats.reminders_here.len(), 500);
    done(s);
}

#[test]
fn the_pinned_band_is_the_open_rooms_and_bounded() {
    let mut s = opened("talk-msg-pinned");
    let pin =
        |id: i64| PinnedMessage { id: id.to_string(), author: "Bob\u{202E} Stone".into(), excerpt: "x\n".repeat(500), at: NOW * 1000, expires: None };
    assert_eq!(s.talk_chats.pinned, None, "none until the worker says");
    s.apply(event(talk::Event::Pinned { account: ACCOUNT.into(), room: "r2".into(), messages: vec![pin(1)] }));
    assert_eq!(s.talk_chats.pinned, None, "another room's are not kept");
    let mut list: Vec<PinnedMessage> = (1..=60).map(pin).collect();
    list.insert(0, PinnedMessage { id: "x".repeat(600), ..pin(1) });
    s.apply(event(talk::Event::Pinned { account: ACCOUNT.into(), room: "r1".into(), messages: list }));
    let (row, kept) = s.talk_chats.pinned.clone().unwrap();
    assert_eq!(row, r("r1"));
    assert_eq!(kept.len(), MAX_PINNED);
    assert_eq!(kept[0].id, "1", "an id that isn't a number is passed over");
    assert!(kept.iter().all(|p| p.excerpt.chars().count() <= 200 && !p.excerpt.contains('\n') && !p.author.contains('\u{202E}')));
    // A pinned message offers Unpin.
    s.apply(event(talk::Event::Pinned { account: ACCOUNT.into(), room: "r1".into(), messages: vec![pin(10)] }));
    assert!(offered(&s, &r("r1"), "10").contains(&A::Unpin) && !offered(&s, &r("r1"), "10").contains(&A::Pin));
    assert_eq!(entry(&s, &r("r1"), "10", A::Unpin).params, json!({"chat": r("r1"), "message": "10", "on": false}));
    // Another room opened: its own band, once the worker says.
    open(&mut s, "r2");
    assert_eq!(s.talk_chats.pinned, None);
    done(s);
}

#[test]
fn a_pin_shows_at_once_and_a_refusal_reads_the_list_again() {
    let mut s = opened("talk-msg-pin");
    s.apply(event(talk::Event::Pinned { account: ACCOUNT.into(), room: "r1".into(), messages: vec![] }));
    s.run("talk.pin", &json!({"chat": r("r1"), "message": "10", "on": true})).unwrap();
    let shown = s.talk_chats.pinned.clone().unwrap().1;
    assert_eq!(
        shown.iter().map(|p| (p.id.as_str(), p.author.as_str(), p.excerpt.as_str())).collect::<Vec<_>>(),
        [("10", "Bob Stone", "Lunch at noon? Or later")],
        "shown at once"
    );
    assert_eq!(
        talk_jobs(&mut s),
        [talk::Job::Setting { account: ACCOUNT.into(), room: "r1".into(), setting: ChatSetting::Pin { message: "10".into(), on: true } }]
    );
    setting_done(&mut s, "r1", ChatSetting::Pin { message: "10".into(), on: true }, Outcome::Refused { code: 403 });
    assert!(s.talk_chats.pinned.as_ref().is_some_and(|(_, l)| l.is_empty()), "put back");
    assert!(talk_jobs(&mut s).contains(&talk::Job::Pinned { account: ACCOUNT.into(), room: "r1".into() }), "the server's list read again");
    assert!(s.notices.iter().any(|n| n.text.contains("This change was refused by the server")));
    // A member who doesn't moderate: refused before any job.
    rooms(&mut s, ACCOUNT, vec![TalkRoom { participant_type: 3, ..room("r1", "Agenda", 100) }]);
    s.take_jobs();
    assert!(s.run("talk.pin", &json!({"chat": r("r1"), "message": "10", "on": true})).is_err());
    assert!(talk_jobs(&mut s).is_empty());
    done(s);
}

#[test]
fn every_change_to_a_message_asks_an_agent() {
    let s = opened("talk-msg-asks");
    let registry = s.registry();
    for id in ["talk.sendPrivately", "talk.pin", "talk.remind", "talk.unreadFrom"] {
        assert!(registry.get(id).unwrap().asks.is_some_and(|f| f(&s, &json!({}))), "{id} asks agents first");
    }
    for id in ["talk.forward", "talk.replyPrivately", "talk.messageLink", "talk.actions"] {
        assert!(registry.get(id).unwrap().asks.is_none(), "{id} prepares or reads: nothing is sent");
    }
    done(s);
}
