// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Engine tests: what a Teams chat and a message offer ([`Session::chat_actions`],
//! [`Session::message_actions`]) by the chat's kind and state, and their commands: a setting shown
//! at once and put back when Teams refuses it; leaving, now or never, the chat left listed
//! read-only, and its permission missing; hiding (the Hidden view); the pins asked when a chat
//! opens; one's own deleted message restored; links only Teams' own; forwarding and replying
//! privately, which prepare a box and send nothing; every change asking an agent.

use quatrelle_model::pim::teams::{
    ChatSetting, ChatText, MAX_PINNED, MessageKind, Op, OutKind, OutState, Outcome, Outgoing, PinnedMessage, Removal, Sender, TEAMS_LEAVE_SCOPE,
    Unsent,
};

use super::*;
use crate::mime::teams_compose;
use crate::{ActionGroup, ChatAction, ChatActionId, ChatService, TeamsPage};

use ChatActionId as A;

const ME: &str = "00000000-0000-0000-0000-0000000000a1";
const BOB: &str = "00000000-0000-0000-0000-0000000000b0";
const ANA: &str = "00000000-0000-0000-0000-0000000000a2";
const TENANT_ID: &str = "00000000-0000-0000-0000-00000000c0de";
const GROUP: &str = "19:chat1@thread.v2";
const ONE: &str = "19:one@unq.gbl.spaces";
const MEETING: &str = "19:meeting_abc@thread.v2";
const LEFT: &str = "19:chat4@thread.v2";
const UNREADABLE: &str = "19:chat5@thread.v2";
const LINK: &str = "https://teams.microsoft.com/l/chat/19:chat1@thread.v2/0?tenantId=00000000-0000-0000-0000-00000000c0de";
const MESSAGE_LINK: &str = "https://teams.microsoft.com/l/message/19:chat1@thread.v2/1000001?context=%7B%22contextType%22%3A%22chat%22%7D";
const REFUSED: &str = "This change was refused by the server: {name}";
const LEAVE_NEEDS: &str = "Leaving a conversation needs a permission Teams hasn't given: see File › Options › Teams";

/// A group with its link, a conversation of two with Bob, a meeting's chat, a group left and one
/// Teams doesn't let be read.
fn rows() -> Vec<ChatRow> {
    vec![
        ChatRow { link: Some(LINK.into()), ..row(1, 50) },
        ChatRow { id: ONE.into(), name: "Bob Stone".into(), kind: ChatKind::OneOnOne, members: 2, person: Some(BOB.into()), ..row(2, 40) },
        ChatRow { id: MEETING.into(), name: "Weekly".into(), kind: ChatKind::Meeting, ..row(3, 30) },
        ChatRow { left: true, ..row(4, 20) },
        ChatRow { unreadable: true, ..row(5, 10) },
    ]
}

/// Signed in as the user `ME` of `TENANT_ID`, Conversations shown.
fn menus() -> Session {
    let mut s = signed_in(rows());
    s.prefs.teams.object_id = ME.into();
    s.prefs.teams.tenant_id = TENANT_ID.into();
    s.module = Module::Conversations;
    s
}

fn from(id: &str, name: &str) -> Sender {
    Sender::User { id: id.into(), name: name.into(), identity_type: Some("aadUser".into()), tenant_id: Some(TENANT_ID.into()) }
}

fn said(chat: &str, i: i64, sender: Sender, words: &str) -> ChatMessage {
    ChatMessage { sender, body: teams_compose(words, &[], &[]), ..msg(chat, i) }
}

fn window(s: &mut Session, chat: &str, messages: Vec<ChatMessage>) {
    s.apply(teams_event(teams::Event::Messages { chat: chat.into(), messages, fresh: false, older: false }));
}

/// [`menus`], `chat` open, its window: Bob's `m1`, the user's `m2`, a system line `m3`, Bob's
/// deleted `m4`, the user's deleted `m5`; its jobs taken.
fn opened(chat: &str) -> Session {
    let mut s = menus();
    open(&mut s, chat);
    let mut system = said(chat, 3, Sender::Nobody, "Bob joined");
    system.kind = MessageKind::System;
    let gone = |i: i64, who: Sender| ChatMessage { deleted: Some(2_000_000), ..said(chat, i, who, "") };
    let messages = vec![
        said(chat, 1, from(BOB, "Bob Stone"), "Lunch?"),
        said(chat, 2, from(ME, "Riley"), "Yes"),
        system,
        gone(4, from(BOB, "Bob")),
        gone(5, from(ME, "Riley")),
    ];
    window(&mut s, chat, messages);
    s.take_jobs();
    s
}

/// Teams' own entries (those kept on this computer only are `local.rs`'s).
fn ids(actions: &[ChatAction]) -> Vec<ChatActionId> {
    actions.iter().filter(|a| !a.local).map(|a| a.id).collect()
}

fn possible(actions: &[ChatAction]) -> Vec<ChatActionId> {
    actions.iter().filter(|a| a.possible && !a.local).map(|a| a.id).collect()
}

fn of_chat(s: &Session, chat: &str) -> Vec<ChatAction> {
    s.chat_actions(ChatService::Teams, Some(chat))
}

fn of_message(s: &Session, chat: &str, message: &str) -> Vec<ChatAction> {
    s.message_actions(ChatService::Teams, chat, message)
}

fn entry(actions: &[ChatAction], id: ChatActionId) -> ChatAction {
    actions.iter().find(|a| a.id == id).cloned().unwrap_or_else(|| panic!("no {id:?} in {actions:?}"))
}

/// The notices said from `template`, or with that very text when it has no value.
fn notices(s: &Session, template: &str) -> Vec<String> {
    s.notices.iter().filter(|n| n.template == template || (n.template.is_empty() && n.text == template)).map(|n| n.text.clone()).collect()
}

fn done(chat: &str, setting: ChatSetting, outcome: Outcome) -> Event {
    teams_event(teams::Event::SettingDone { chat: chat.into(), setting, outcome })
}

#[test]
fn teams_actions_by_kind() {
    let mut s = menus();
    let group = of_chat(&s, GROUP);
    assert_eq!(ids(&group), [A::NewChat, A::MarkUnread, A::Rename, A::CopyLink, A::Call, A::OpenInTeams, A::Hide, A::Leave, A::Filter]);
    assert_eq!(
        possible(&group),
        [A::NewChat, A::MarkUnread, A::Rename, A::CopyLink, A::OpenInTeams, A::Hide, A::Leave, A::Filter],
        "a call: the open chat's"
    );
    // Each names the chat, with what the window needs to ask.
    let rename = entry(&group, A::Rename);
    assert_eq!((rename.command, rename.params, rename.group), (Some("teams.rename"), json!({"chat": GROUP, "name": "Chat 1"}), ActionGroup::Manage));
    let copy = entry(&group, A::CopyLink);
    assert_eq!((copy.command, copy.params), (Some("teams.link"), json!({"chat": GROUP, "link": LINK})));
    assert_eq!(entry(&group, A::OpenInTeams).params, json!({"chat": GROUP}));
    assert_eq!(entry(&group, A::MarkUnread).params, json!({"chat": GROUP, "read": false}));
    assert_eq!(entry(&group, A::Hide).params, json!({"chat": GROUP, "on": true}));
    let leave = entry(&group, A::Leave);
    assert_eq!((leave.command, leave.group), (Some("teams.leave"), ActionGroup::Remove));
    // A conversation of two and a meeting's chat are neither renamed nor left here; no link known,
    // none copied nor opened.
    assert_eq!(possible(&of_chat(&s, ONE)), [A::NewChat, A::MarkUnread, A::Hide, A::Filter]);
    assert_eq!(possible(&of_chat(&s, MEETING)), [A::NewChat, A::MarkUnread, A::Hide, A::Filter]);
    // Left, or one Teams doesn't let be read: only hidden.
    assert_eq!(possible(&of_chat(&s, LEFT)), [A::NewChat, A::Hide, A::Filter]);
    assert_eq!(possible(&of_chat(&s, UNREADABLE)), [A::NewChat, A::Hide, A::Filter]);
    // Nothing aimed at: a new conversation and the filter.
    assert_eq!(possible(&s.chat_actions(ChatService::Teams, None)), [A::NewChat, A::Filter]);
    // Unread: marked read; hidden: shown again.
    s.apply(teams_event(teams::Event::Chats { rows: vec![ChatRow { unread: 2, hidden: true, ..rows().remove(0) }] }));
    let group = of_chat(&s, GROUP);
    assert_eq!(entry(&group, A::MarkRead).params, json!({"chat": GROUP, "read": true}));
    assert_eq!(entry(&group, A::Unhide).params, json!({"chat": GROUP, "on": false}));

    // A message's, in the open group: Bob's is answered privately, pinned, unread from; the user's
    // own edited and deleted; a system line and another's deleted message offer nothing.
    let s = opened(GROUP);
    let bobs = of_message(&s, GROUP, "m1");
    let all = [A::ReplyPrivately, A::React, A::CopyText, A::CopyMessageLink, A::Forward, A::Pin, A::UnreadFrom, A::Edit, A::Delete];
    assert_eq!(ids(&bobs), all);
    assert_eq!(possible(&bobs), [A::ReplyPrivately, A::React, A::CopyText, A::Forward, A::Pin, A::UnreadFrom], "no link given");
    assert!(bobs.iter().all(|a| a.group == ActionGroup::Message && a.params["chat"] == GROUP && a.params["message"] == "m1"));
    assert_eq!(entry(&bobs, A::Pin).params, json!({"chat": GROUP, "message": "m1", "on": true}));
    assert_eq!(possible(&of_message(&s, GROUP, "m2")), [A::React, A::CopyText, A::Forward, A::Pin, A::Edit, A::Delete]);
    assert!(of_message(&s, GROUP, "m3").is_empty(), "a system line");
    assert!(of_message(&s, GROUP, "m4").is_empty(), "another's deleted message");
    assert!(of_message(&s, GROUP, "nowhere").is_empty());
    assert!(of_message(&s, ONE, "m1").is_empty(), "a chat not open");
    // In a conversation of two, nobody to answer privately apart.
    let s = opened(ONE);
    assert!(!possible(&of_message(&s, ONE, "m1")).contains(&A::ReplyPrivately));
}

/// Probe: a link Teams' own hosts don't serve (another host, a lookalike, a port, `http`, past
/// 2,048 bytes) is neither copied nor opened, the chat's nor a message's.
#[test]
fn a_web_url_of_another_host_is_not_offered() {
    let long = format!("{MESSAGE_LINK}&x={}", "a".repeat(2_100));
    let bad = [
        "https://teams.evil.example/l/chat/19:chat1@thread.v2/0",
        "https://teams.microsoft.com.evil.example/l/chat/19:chat1@thread.v2/0",
        "https://teams.microsoft.com:8443/l/chat/19:chat1@thread.v2/0",
        "http://teams.microsoft.com/l/chat/19:chat1@thread.v2/0",
        "https://evil.example/l/message/19:chat1@thread.v2/1",
        "javascript:alert(1)",
        long.as_str(),
    ];
    for url in bad {
        let mut s = menus();
        s.apply(teams_event(teams::Event::Chats { rows: vec![ChatRow { link: Some(url.into()), ..row(1, 50) }] }));
        open(&mut s, GROUP);
        s.apply(teams_event(teams::Event::Members { chat: GROUP.into(), members: Vec::new(), web_url: Some(url.into()), first: true }));
        window(&mut s, GROUP, vec![ChatMessage { web_url: Some(url.into()), ..said(GROUP, 1, from(BOB, "Bob Stone"), "Lunch?") }]);
        let chat = of_chat(&s, GROUP);
        assert!(!entry(&chat, A::CopyLink).possible && !entry(&chat, A::OpenInTeams).possible, "{url}");
        assert!(entry(&chat, A::CopyLink).params.get("link").is_none(), "{url}");
        assert!(s.run("teams.link", &json!({"chat": GROUP})).is_err(), "{url}");
        assert!(s.run("teams.openInTeams", &json!({"chat": GROUP})).is_err(), "{url}");
        assert!(s.run("teams.openInTeams", &json!({})).is_err(), "{url}");
        assert_eq!(s.take_teams_page(), None, "{url}");
        assert!(!entry(&of_message(&s, GROUP, "m1"), A::CopyMessageLink).possible, "{url}");
        assert!(s.run("teams.messageLink", &json!({"chat": GROUP, "message": "m1"})).is_err(), "{url}");
    }
    // Teams' own: copied and opened, the chat not even open.
    let mut s = menus();
    assert_eq!(s.run("teams.link", &json!({"chat": GROUP})).unwrap(), json!({"link": LINK}));
    s.run("teams.openInTeams", &json!({"chat": GROUP})).unwrap();
    assert_eq!(s.take_teams_page(), Some(TeamsPage::Chat(LINK.into())));
    assert!(s.run("teams.link", &json!({"chat": ONE})).is_err(), "no link known");
    open(&mut s, GROUP);
    window(&mut s, GROUP, vec![ChatMessage { web_url: Some(MESSAGE_LINK.into()), ..said(GROUP, 1, from(BOB, "Bob Stone"), "Lunch?") }]);
    assert!(entry(&of_message(&s, GROUP, "m1"), A::CopyMessageLink).possible);
    assert_eq!(s.run("teams.messageLink", &json!({"chat": GROUP, "message": "m1"})).unwrap(), json!({"link": MESSAGE_LINK}));
}

#[test]
fn a_left_chat_stays_listed_read_only_and_hide_takes_it_out() {
    let mut s = opened(GROUP);
    s.run("teams.leave", &json!({"chat": GROUP})).unwrap();
    assert_eq!(teams_jobs(&mut s), [teams::Job::Remove { chat: GROUP.into(), what: Removal::Leave }]);
    assert!(!s.teams.row(GROUP).unwrap().left, "nothing said done before Teams answers");
    s.apply(teams_event(teams::Event::RemovalDone { chat: GROUP.into(), what: Removal::Leave, outcome: Outcome::Done }));
    s.apply(teams_event(teams::Event::Removed { chat: GROUP.into() }));
    assert!(s.teams.row(GROUP).unwrap().left);
    assert!(s.teams_listed(false).iter().any(|r| r.id == GROUP), "still listed");
    assert_eq!(s.teams.open.as_deref(), Some(GROUP), "still open, to read");
    // Read-only: its messages are copied, forwarded, answered privately; nothing else.
    assert_eq!(possible(&of_message(&s, GROUP, "m1")), [A::ReplyPrivately, A::CopyText, A::Forward]);
    assert!(matches!(s.run("teams.pin", &json!({"chat": GROUP, "message": "m1", "on": true})), Err(CmdError::Disabled(_))));
    assert!(matches!(s.run("teams.setRead", &json!({"chat": GROUP, "read": false})), Err(CmdError::Disabled(_))));
    assert!(matches!(s.run("teams.leave", &json!({"chat": GROUP})), Err(CmdError::Disabled(_))), "left already");
    assert!(teams_jobs(&mut s).is_empty());
    // Hidden: out of the list at once, under Hidden alone; Teams told.
    s.run("teams.hide", &json!({"chat": GROUP, "on": true})).unwrap();
    assert_eq!(teams_jobs(&mut s), [teams::Job::Setting { chat: GROUP.into(), setting: ChatSetting::Hidden(true) }]);
    assert!(!s.teams_listed(false).iter().any(|r| r.id == GROUP));
    assert_eq!(s.teams.settling.get(GROUP).map(|w| w.waiting), Some(1));
    s.apply(done(GROUP, ChatSetting::Hidden(true), Outcome::Done));
    assert!(s.teams.settling.is_empty());
    assert!(s.teams.row(GROUP).unwrap().hidden);

    // Offline, leaving is refused at once and nothing moves; the worker's "offline" said once.
    let mut s = opened(GROUP);
    s.apply(teams_event(teams::Event::Status { status: Status::Offline }));
    assert!(matches!(s.run("teams.leave", &json!({"chat": GROUP})), Err(CmdError::Failed(why)) if why == "Offline: nothing was done"));
    assert!(teams_jobs(&mut s).is_empty());
    s.apply(teams_event(teams::Event::RemovalDone { chat: GROUP.into(), what: Removal::Leave, outcome: Outcome::Offline }));
    assert_eq!(notices(&s, "Offline: nothing was done").len(), 1);
    assert!(!s.teams.row(GROUP).unwrap().left);
    // Teams leaves only a group.
    s.apply(teams_event(teams::Event::Status { status: Status::UpToDate }));
    for chat in [ONE, MEETING, UNREADABLE, "19:nowhere@thread.v2"] {
        assert!(s.run("teams.leave", &json!({"chat": chat})).is_err(), "{chat}");
    }
    assert!(teams_jobs(&mut s).is_empty());
}

#[test]
fn undelete_only_for_ones_own_deleted_message() {
    let mut s = opened(GROUP);
    let mine = of_message(&s, GROUP, "m5");
    assert_eq!(ids(&mine), [A::Undelete]);
    assert_eq!((mine[0].command, mine[0].possible), (Some("teams.undelete"), true));
    assert!(of_message(&s, GROUP, "m4").is_empty(), "another's deleted message: nothing");
    assert!(!ids(&of_message(&s, GROUP, "m2")).contains(&A::Undelete), "not deleted");
    for m in ["m4", "m2", "m3", "m1", "nowhere"] {
        assert!(s.run("teams.undelete", &json!({"chat": GROUP, "message": m})).is_err(), "{m}");
    }
    assert!(teams_jobs(&mut s).is_empty());
    s.run("teams.undelete", &json!({"chat": GROUP, "message": "m5"})).unwrap();
    let jobs = teams_jobs(&mut s);
    assert!(
        matches!(&jobs[..], [teams::Job::Op { op: Op::Undelete { chat, message, created, .. } }] if chat == GROUP && message == "m5" && *created == 1_000_005),
        "{jobs:?}"
    );
    assert!(possible(&of_message(&s, GROUP, "m5")).is_empty(), "restored once");
    assert!(matches!(s.run("teams.undelete", &json!({"chat": GROUP, "message": "m5"})), Err(CmdError::Disabled(_))));
    // Not made in a chat not on screen: said as a restore, not as a deletion.
    let not_made = Outgoing {
        seq: 3,
        local: "100-1".into(),
        chat: ONE.into(),
        body: ChatText::default(),
        mentions: Vec::new(),
        what: OutKind::Undelete { message: "m9".into(), created: 9 },
        state: OutState::NotSent { reason: Unsent::Refused, code: None },
        parts: Vec::new(),
        thread: None,
        title: None,
        ..Default::default()
    };
    s.apply(teams_event(teams::Event::Outbox { chat: ONE.into(), items: vec![not_made], took: None }));
    assert_eq!(notices(&s, "Your restore in {chat} wasn't made"), ["Your restore in Bob Stone wasn't made"]);
    assert!(notices(&s, "Your deletion in {chat} wasn't made").is_empty());
}

#[test]
fn the_hidden_view_lists_hidden_chats() {
    let mut s = menus();
    s.apply(teams_event(teams::Event::Chats { rows: vec![ChatRow { hidden: true, ..rows().remove(2) }] }));
    let listed = |s: &Session| s.teams_listed(false).iter().map(|r| r.id.clone()).collect::<Vec<_>>();
    assert!(!listed(&s).iter().any(|c| c == MEETING));
    s.run("teams.filter", &json!({"filter": "hidden"})).unwrap();
    assert_eq!(listed(&s), [MEETING]);
    assert_eq!(entry(&of_chat(&s, MEETING), A::Filter).params, json!({"filter": "hidden"}));
    // Shown again from there: out of the Hidden view at once, back in the list.
    let unhide = entry(&of_chat(&s, MEETING), A::Unhide);
    assert!(unhide.possible);
    s.run(unhide.command.unwrap(), &unhide.params).unwrap();
    assert_eq!(teams_jobs(&mut s), [teams::Job::Setting { chat: MEETING.into(), setting: ChatSetting::Hidden(false) }]);
    assert!(listed(&s).is_empty());
    s.run("teams.filter", &json!({"filter": "all"})).unwrap();
    assert!(listed(&s).iter().any(|c| c == MEETING));
    // No other view.
    for f in ["", "HIDDEN", "Archived", "starred"] {
        assert!(matches!(s.run("teams.filter", &json!({"filter": f})), Err(CmdError::Params(_))), "{f}");
    }
}

#[test]
fn pinned_are_asked_when_a_chat_opens() {
    let mut s = menus();
    open(&mut s, GROUP);
    assert_eq!(teams_jobs(&mut s), [teams::Job::Open { chat: Some(GROUP.into()) }, teams::Job::Pinned { chat: GROUP.into() }]);
    // Left: nothing asked of Teams for it.
    open(&mut s, LEFT);
    assert_eq!(teams_jobs(&mut s), [teams::Job::Open { chat: Some(LEFT.into()) }]);
    open(&mut s, GROUP);
    s.take_jobs();
    // The open chat's alone, bounded: an id that can't be one passed over, names and excerpts on
    // one line and cut.
    let pin = |id: &str| PinnedMessage { id: id.into(), author: "Bob\nStone".into(), excerpt: "x".repeat(500), at: 5, expires: None };
    let mut many: Vec<PinnedMessage> = (0..60).map(|i| pin(&format!("p{i}"))).collect();
    many.insert(0, pin(""));
    many.insert(1, pin(&"x".repeat(600)));
    s.apply(teams_event(teams::Event::Pinned { chat: ONE.into(), messages: vec![pin("p0")] }));
    assert_eq!(s.teams.pinned, None, "another chat's");
    s.apply(teams_event(teams::Event::Pinned { chat: GROUP.into(), messages: many }));
    let (chat, list) = s.teams.pinned.clone().unwrap();
    assert_eq!((chat.as_str(), list.len()), (GROUP, MAX_PINNED));
    assert_eq!((list[0].id.as_str(), list[0].author.as_str()), ("p0", "Bob Stone"));
    assert!(list.iter().all(|p| p.excerpt.chars().count() <= 200));
    // Another chat opened: its band isn't this one's.
    open(&mut s, ONE);
    assert_eq!(s.teams.pinned, None);

    // Pinned from the menu: in the band at once, then unpinned from there.
    let mut s = opened(GROUP);
    s.apply(teams_event(teams::Event::Pinned { chat: GROUP.into(), messages: Vec::new() }));
    s.run("teams.pin", &json!({"chat": GROUP, "message": "m1", "on": true})).unwrap();
    assert_eq!(teams_jobs(&mut s), [teams::Job::Setting { chat: GROUP.into(), setting: ChatSetting::Pin { message: "m1".into(), on: true } }]);
    assert_eq!(s.teams.pinned.as_ref().map(|(_, l)| l.iter().map(|p| p.id.clone()).collect::<Vec<_>>()), Some(vec!["m1".to_string()]));
    let unpin = entry(&of_message(&s, GROUP, "m1"), A::Unpin);
    assert_eq!((unpin.command, unpin.params, unpin.possible), (Some("teams.pin"), json!({"chat": GROUP, "message": "m1", "on": false}), true));
    // Refused: out of the band, the pins read again, said once.
    s.apply(done(GROUP, ChatSetting::Pin { message: "m1".into(), on: true }, Outcome::Refused { code: 403 }));
    assert_eq!(s.teams.pinned.as_ref().map(|(_, l)| l.len()), Some(0));
    assert_eq!(teams_jobs(&mut s), [teams::Job::Pinned { chat: GROUP.into() }]);
    assert_eq!(notices(&s, REFUSED), ["This change was refused by the server: Chat 1"]);
    // Only a message of the open chat's window, and not a system line nor one deleted.
    for m in ["m3", "m4", "nowhere"] {
        assert!(s.run("teams.pin", &json!({"chat": GROUP, "message": m, "on": true})).is_err(), "{m}");
    }
}

#[test]
fn a_setting_shows_at_once_and_a_refusal_puts_it_back() {
    let mut s = opened(GROUP);
    s.run("teams.setRead", &json!({"chat": GROUP, "read": false})).unwrap();
    assert_eq!(teams_jobs(&mut s), [teams::Job::Setting { chat: GROUP.into(), setting: ChatSetting::Unread }]);
    assert_eq!(s.teams.row(GROUP).map(|r| r.unread), Some(1), "shown at once");
    assert_eq!(s.teams.unread_kept.as_deref(), Some(GROUP));
    // On screen, it isn't marked read again by being looked at, until it is opened again.
    s.teams_focus(false);
    s.teams_focus(true);
    assert!(teams_jobs(&mut s).is_empty(), "kept unread");
    // Renamed: shown at once. A name Teams won't take (a colon, past 250 characters) is refused
    // before anything.
    for bad in ["a:b".to_string(), "x".repeat(251), String::new(), "two\nlines".into()] {
        assert!(matches!(s.run("teams.rename", &json!({"chat": GROUP, "name": bad})), Err(CmdError::Params(_))), "{bad:?}");
    }
    assert!(matches!(s.run("teams.rename", &json!({"chat": ONE, "name": "Plans"})), Err(CmdError::Disabled(_))), "a group's only");
    assert!(teams_jobs(&mut s).is_empty());
    s.run("teams.rename", &json!({"chat": GROUP, "name": " Plans "})).unwrap();
    assert_eq!(teams_jobs(&mut s), [teams::Job::Setting { chat: GROUP.into(), setting: ChatSetting::Name("Plans".into()) }]);
    assert_eq!(s.teams.row(GROUP).map(|r| r.name.as_str()), Some("Plans"));
    let w = s.teams.settling.get(GROUP).cloned().unwrap();
    assert_eq!((w.waiting, w.before.name.as_str(), w.before.unread), (2, "Chat 1", 0));
    // Refused: back as it was, said once with the name it has again.
    s.apply(done(GROUP, ChatSetting::Name("Plans".into()), Outcome::Refused { code: 403 }));
    assert_eq!(s.teams.row(GROUP).map(|r| r.name.as_str()), Some("Chat 1"));
    assert_eq!(notices(&s, REFUSED), ["This change was refused by the server: Chat 1"]);
    // The read state too: marked read again once on screen.
    s.apply(done(GROUP, ChatSetting::Unread, Outcome::Refused { code: 400 }));
    assert_eq!((s.teams.row(GROUP).map(|r| r.unread), s.teams.unread_kept.clone()), (Some(0), None));
    assert!(s.teams.settling.is_empty());
    // Unread from Bob's message: read up to the time before it.
    s.run("teams.unreadFrom", &json!({"chat": GROUP, "message": "m1"})).unwrap();
    let up_to = ChatSetting::ReadUpTo { message: "m1".into(), at: 1_000_000 };
    assert_eq!(teams_jobs(&mut s), [teams::Job::Setting { chat: GROUP.into(), setting: up_to.clone() }]);
    assert!(matches!(s.run("teams.unreadFrom", &json!({"chat": GROUP, "message": "m2"})), Err(CmdError::Disabled(_))), "one's own");
    // Opened again: marked read, from there on as usual.
    open(&mut s, GROUP);
    assert!(s.teams.unread_kept.is_none());
    s.apply(done(GROUP, up_to, Outcome::Done));
    // Gone: put back and said so; offline, it still waits.
    s.take_jobs();
    s.run("teams.hide", &json!({"chat": GROUP, "on": true})).unwrap();
    s.apply(done(GROUP, ChatSetting::Hidden(true), Outcome::Gone));
    assert_eq!(s.teams.row(GROUP).map(|r| r.hidden), Some(false));
    assert_eq!(notices(&s, "This conversation is gone").len(), 1);
    s.run("teams.hide", &json!({"chat": GROUP, "on": true})).unwrap();
    s.apply(done(GROUP, ChatSetting::Hidden(true), Outcome::Offline));
    assert_eq!(s.teams.settling.get(GROUP).map(|w| w.waiting), Some(1));
    assert_eq!(s.teams.row(GROUP).map(|r| r.hidden), Some(true));
}

#[test]
fn leaving_without_its_permission_is_offered_again_once_given() {
    let mut s = opened(GROUP);
    s.apply(teams_event(teams::Event::Status { status: Status::UpToDate }));
    s.run("teams.leave", &json!({"chat": GROUP})).unwrap();
    s.take_jobs();
    // The worker finds the permission missing: the status says it, then the leave is refused.
    s.apply(teams_event(teams::Event::Status { status: Status::PermissionMissing { scope: TEAMS_LEAVE_SCOPE.into() } }));
    s.apply(teams_event(teams::Event::RemovalDone { chat: GROUP.into(), what: Removal::Leave, outcome: Outcome::Refused { code: 403 } }));
    assert!(s.teams.leave_missing);
    assert_eq!(s.teams.status, Status::UpToDate, "never a sign-in to make again");
    assert_eq!(notices(&s, LEAVE_NEEDS).len(), 1);
    assert!(notices(&s, REFUSED).is_empty());
    assert!(!ids(&of_chat(&s, GROUP)).contains(&A::Leave), "absent while it's missing");
    assert!(matches!(s.run("teams.leave", &json!({"chat": GROUP})), Err(CmdError::Disabled(_))));
    // The next status of the copy doesn't bring it back.
    s.apply(teams_event(teams::Event::Status { status: Status::UpToDate }));
    assert!(s.teams.leave_missing);
    // Asked for at a sign-in (File › Options › Teams) and given: offered again, and asked for at
    // the next sign-ins.
    s.run("teams.signIn", &json!({"leave": true})).unwrap();
    assert!(matches!(&teams_jobs(&mut s)[..], [teams::Job::SignIn { leave: true, meetings: false, .. }]));
    s.apply(teams_event(teams::Event::Leaving { allowed: true }));
    assert!(!s.teams.leave_missing && s.prefs.teams.leave);
    assert!(possible(&of_chat(&s, GROUP)).contains(&A::Leave));
    s.teams.status = Status::UpToDate;
    s.run("teams.signIn", &json!({})).unwrap();
    assert!(matches!(&teams_jobs(&mut s)[..], [teams::Job::SignIn { leave: true, .. }]));
    // Not given: the window says why, and the chats go on.
    s.apply(teams_event(teams::Event::Leaving { allowed: false }));
    assert!(!s.prefs.teams.leave);
    // A permission the chats themselves need, missing, is still the status's.
    s.apply(teams_event(teams::Event::Status { status: Status::PermissionMissing { scope: "https://graph.microsoft.com/Chat.ReadWrite".into() } }));
    assert!(matches!(s.teams.status, Status::PermissionMissing { .. }));
}

#[test]
fn forwarding_and_replying_privately_prepare_a_box() {
    let mut s = opened(GROUP);
    // Forwarded to a chat that can be written in: it opens with the quote; nothing is sent.
    for to in [LEFT, UNREADABLE, "19:nowhere@thread.v2"] {
        assert!(s.run("teams.forward", &json!({"chat": GROUP, "message": "m1", "to": to})).is_err(), "{to}");
    }
    assert!(s.run("teams.forward", &json!({"chat": GROUP, "message": "m4", "to": MEETING})).is_err(), "deleted");
    let v = s.run("teams.forward", &json!({"chat": GROUP, "message": "m1", "to": MEETING})).unwrap();
    assert_eq!(s.teams.open.as_deref(), Some(MEETING));
    let (to, text) = s.take_teams_prepared().unwrap();
    assert_eq!(to, MEETING);
    assert!(text.starts_with("Bob Stone, ") && text.ends_with("> Lunch?"), "{text}");
    assert_eq!(v["text"], json!(text));
    assert!(!teams_jobs(&mut s).iter().any(|j| matches!(j, teams::Job::Op { .. })), "nothing sent");
    assert_eq!(s.take_teams_prepared(), None, "taken once");
    // Privately to Bob: the conversation of two with him opens with the quote.
    let mut s = opened(GROUP);
    let v = s.run("teams.replyPrivately", &json!({"chat": GROUP, "message": "m1"})).unwrap();
    assert_eq!(v["chat"], json!(ONE));
    assert_eq!(s.teams.open.as_deref(), Some(ONE));
    let (to, text) = s.take_teams_prepared().unwrap();
    assert!(to == ONE && text.contains("> Lunch?"), "{text}");
    // To someone no conversation of two is listed with: the new conversation with them, made
    // only when the message is sent.
    let mut s = opened(GROUP);
    window(&mut s, GROUP, vec![said(GROUP, 6, from(ANA, "Ana\u{202E} Lima"), "Hello")]);
    let v = s.run("teams.replyPrivately", &json!({"chat": GROUP, "message": "m6"})).unwrap();
    assert_eq!(v["newChat"], json!({"person": ANA, "name": "Ana Lima", "address": "", "guest": false, "tenant": null}));
    assert!(v["text"].as_str().is_some_and(|t| t.contains("> Hello")));
    assert!(teams_jobs(&mut s).is_empty(), "nothing made");
    s.run("teams.create", &json!({"people": [ANA], "text": "hi"})).unwrap();
    assert!(matches!(&teams_jobs(&mut s)[..], [teams::Job::Create { people, .. }] if people.len() == 1 && people[0].id == ANA));
    // Not one's own, a system line, a deleted message, someone who isn't a member and is of another
    // organisation, or of none said.
    let mut s = opened(GROUP);
    let of = |tenant: Option<&str>| Sender::User {
        id: BOB.into(),
        name: "Zoe".into(),
        identity_type: Some("aadUser".into()),
        tenant_id: tenant.map(Into::into),
    };
    window(&mut s, GROUP, vec![said(GROUP, 7, of(Some("other")), "Hi"), said(GROUP, 8, of(None), "Hi")]);
    for m in ["m2", "m3", "m4", "m7", "m8"] {
        assert!(matches!(s.run("teams.replyPrivately", &json!({"chat": GROUP, "message": m})), Err(CmdError::Disabled(_))), "{m}");
    }
}

/// An agent never changes or leaves a Teams chat, nor changes a message, without the window
/// asking; reading the menus, filtering, copying a link, forwarding and replying privately (a box
/// prepared, nothing sent) run.
#[test]
fn every_change_to_a_conversation_asks_an_agent() {
    let s = opened(GROUP);
    let registry = s.registry();
    let changes = [
        ("teams.setRead", json!({"read": true})),
        ("teams.hide", json!({"on": true})),
        ("teams.rename", json!({"name": "Plans"})),
        ("teams.leave", json!({})),
        ("teams.pin", json!({"message": "m1", "on": true})),
        ("teams.undelete", json!({"message": "m5"})),
        ("teams.unreadFrom", json!({"message": "m1"})),
    ];
    for (id, params) in changes {
        let mut params = params;
        params["chat"] = json!(GROUP);
        let spec = registry.get(id).unwrap_or_else(|| panic!("no such command: {id}"));
        assert!(spec.asks.is_some_and(|f| f(&s, &params)), "{id} asks agents first");
    }
    let unasked = ["teams.actions", "teams.filter", "teams.link", "teams.messageLink", "teams.forward", "teams.replyPrivately"];
    for id in unasked {
        assert!(registry.get(id).unwrap_or_else(|| panic!("no such command: {id}")).asks.is_none(), "{id} runs");
    }
    // Every entry of the menus that changes a chat or a message is one of those.
    let mut entries = s.chat_actions(ChatService::Teams, Some(GROUP));
    for m in ["m1", "m2", "m5"] {
        entries.extend(s.message_actions(ChatService::Teams, GROUP, m));
    }
    for e in entries.iter().filter(|e| e.group != ActionGroup::View && e.group != ActionGroup::Share) {
        let Some(id) = e.command.filter(|id| !unasked.contains(id)) else { continue };
        assert!(registry.get(id).and_then(|c| c.asks).is_some_and(|f| f(&s, &e.params)), "{id} asks agents first");
    }
}
