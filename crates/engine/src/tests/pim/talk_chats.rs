// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Engine tests: Talk's conversations (the Talk module): the rooms of several accounts in one
//! list, opening, marking read, what is announced, a room gone, signing out of Nextcloud, a
//! server that can't chat, the commands that ask agents first, and junk from the worker and
//! from params.

use quatrelle_model::pim::talk::{self, TalkCreated, TalkInvitation, TalkRoom, row_id};
use quatrelle_model::pim::teams::{Block, ChatKind, ChatMessage, ChatText, Mention, MessageKind, OutState, Outgoing, Preview, Run, Sender, Status};
use quatrelle_model::{NextcloudCaps, NextcloudError, TALK_MAX_LENGTH};

use super::*;
use crate::{Module, TeamsAnnouncement};

/// What a conversation offers, the filters, favourites first, a link of a room not open.
mod actions;
/// What an AI agent's Talk commands are about, and whose account they reach.
mod agents;
/// A message whose time is past goes from the window, the list, the pinned, the quotes and the results.
mod expiring;
/// Messages the server sends later.
mod later;
/// The people of a conversation: read, added, taken out, a moderator made or unmade.
mod members;
/// What a message offers: forwarding and private replies that send nothing, pins, reminders.
mod messages;
mod own;
mod presence;
mod push;
mod quiet;
/// A message's reminder in the Reminders window: due from its notification, opened at its
/// message, dismissed here only, snoozed by the server.
mod reminders;
/// A conversation the user has no right to write in.
mod rights;
mod search;
/// A room's settings and removals, put back on a refusal; the rule of an announcement.
mod settings;
/// A conversation begun with people the directory gave.
mod starting;
/// A thread beside its conversation: a second window, and where what is written goes.
mod threads;

const SERVER: &str = "https://cloud.example.org";
const NOW: i64 = 1_763_200_000;

fn caps(chat: bool) -> NextcloudCaps {
    NextcloudCaps { talk: true, chat, max_length: TALK_MAX_LENGTH, ..Default::default() }
}

/// The account `id` signed in to its Nextcloud server as `ana`, whose Talk `chat`s or not.
pub(super) fn nextcloud(s: &mut Session, id: &str, chat: bool) {
    s.run("nextcloud.settings", &json!({"account": id, "server": SERVER})).unwrap();
    let server = s.account(id).unwrap().config.nextcloud.clone().unwrap();
    s.apply(Event::NextcloudSignedIn { account: id.into(), server, user: Some("ana".into()), error: None });
    s.apply(Event::NextcloudChecked { account: id.into(), caps: Some(caps(chat)), error: None, token_user: None });
}

pub(super) fn talk_jobs(s: &mut Session) -> Vec<talk::Job> {
    s.take_jobs()
        .into_iter()
        .filter_map(|j| match j {
            Job::Talk { job } => Some(job),
            _ => None,
        })
        .collect()
}

pub(super) fn event(e: talk::Event) -> Event {
    Event::Talk { event: e }
}

fn room(token: &str, name: &str, activity: i64) -> TalkRoom {
    TalkRoom { token: token.into(), name: name.into(), kind: ChatKind::Group, last_activity: activity, ..Default::default() }
}

fn rooms(s: &mut Session, account: &str, rooms: Vec<TalkRoom>) {
    s.apply(event(talk::Event::Rooms { account: account.into(), rooms, invitations: vec![], full: true }));
}

fn up_to_date(s: &mut Session, account: &str) {
    s.apply(event(talk::Event::Status { account: account.into(), status: Status::UpToDate }));
}

fn message(token: &str, id: i64, from: Sender) -> ChatMessage {
    ChatMessage {
        id: id.to_string(),
        chat: token.into(),
        sender: from,
        created: NOW * 1000 + id,
        modified: NOW * 1000 + id,
        body: ChatText { blocks: vec![Block { runs: vec![Run { text: "Lunch at noon?".into(), ..Run::default() }], ..Block::default() }] },
        ..Default::default()
    }
}

fn user(id: &str, name: &str) -> Sender {
    Sender::User { id: id.into(), name: name.into(), identity_type: None, tenant_id: None }
}

/// The sample signed in to Nextcloud with chat, Talk started, `r1` and `r2` listed.
pub(super) fn started(name: &str) -> Session {
    let mut s = sample_session(name);
    s.set_clock(NOW, 0);
    nextcloud(&mut s, "sample", true);
    s.take_jobs();
    rooms(&mut s, "sample", vec![room("r1", "Agenda", 100), room("r2", "Budget", 200)]);
    up_to_date(&mut s, "sample");
    s
}

fn open(s: &mut Session, token: &str) {
    s.run("talk.open", &json!({"chat": row_id("sample", token)})).unwrap();
}

#[test]
fn rooms_of_two_accounts_make_one_list_newest_first() {
    let mut s = sample_session("talk-two");
    let b = s.run("account.add", &json!({"email": "b@example.org", "local": true})).unwrap()["account"].as_str().unwrap().to_string();
    nextcloud(&mut s, "sample", true);
    nextcloud(&mut s, &b, true);
    let started: Vec<String> = talk_jobs(&mut s)
        .into_iter()
        .filter_map(|j| match j {
            talk::Job::Start { account, base, user, .. } => {
                assert_eq!((base.as_str(), user.as_str()), (SERVER, "ana"));
                Some(account)
            }
            _ => None,
        })
        .collect();
    assert_eq!(started.len(), 2, "{started:?}");
    rooms(&mut s, "sample", vec![room("r1", "Agenda", 100), room("r3", "Old", 10)]);
    rooms(&mut s, &b, vec![room("r2", "Budget", 200)]);
    let ids: Vec<&str> = s.talk_chats.rows.iter().map(|r| r.id.as_str()).collect();
    assert_eq!(ids, [row_id(&b, "r2"), row_id("sample", "r1"), row_id("sample", "r3")]);
    assert_eq!(s.talk_chats.rows[0].source.as_deref(), Some(b.as_str()));
    assert_eq!(s.talk_chats.rows[1].source.as_deref(), Some("sample"));
    // An event of an account the worker isn't run for is not obeyed.
    rooms(&mut s, "nobody", vec![room("x", "X", 999)]);
    assert_eq!(s.talk_chats.rows.len(), 3);
    done(s);
}

#[test]
fn opening_a_room_asks_the_worker() {
    let mut s = started("talk-chats-1");
    s.take_jobs();
    open(&mut s, "r2");
    assert_eq!(talk_jobs(&mut s), [talk::Job::Open { account: "sample".into(), room: Some("r2".into()), focused: true }]);
    assert_eq!(s.talk_chats.open.as_deref(), Some(row_id("sample", "r2").as_str()));
    assert!(s.run("talk.open", &json!({"chat": "nope@sample"})).is_err(), "only a listed room");
    assert_eq!(s.talk_link().as_deref(), Some("https://cloud.example.org/call/r2"));
    s.run("talk.open", &json!({"chat": null})).unwrap();
    assert_eq!(talk_jobs(&mut s), [talk::Job::Open { account: "sample".into(), room: None, focused: true }]);
    done(s);
}

#[test]
fn mark_read_sends_the_last_shown_not_the_last_known() {
    let mut s = started("talk-chats-2");
    open(&mut s, "r2");
    let all: Vec<ChatMessage> = (10..=50).map(|i| message("r2", i, user("bob", "Bob"))).collect();
    s.apply(event(talk::Event::Messages { account: "sample".into(), room: "r2".into(), messages: all, older: false, more_before: false }));
    s.take_jobs();
    s.run("talk.markRead", &json!({"last": 40})).unwrap();
    assert_eq!(talk_jobs(&mut s), [talk::Job::MarkRead { account: "sample".into(), room: "r2".into(), last: 40 }]);
    assert!(s.run("talk.markRead", &json!({"last": "x"})).is_err());
    assert!(s.run("talk.markRead", &json!({"last": -3})).is_err());
    done(s);
}

#[test]
fn the_room_on_screen_is_marked_read_up_to_its_window() {
    let mut s = started("talk-chats-3");
    s.module = Module::Talk;
    s.apply(event(talk::Event::Rooms {
        account: "sample".into(),
        rooms: vec![TalkRoom { unread: 2, last_read: 5, ..room("r2", "Budget", 200) }],
        invitations: vec![],
        full: false,
    }));
    open(&mut s, "r2");
    s.take_jobs();
    let msgs = vec![message("r2", 6, user("bob", "Bob")), message("r2", 7, user("bob", "Bob"))];
    s.apply(event(talk::Event::Messages { account: "sample".into(), room: "r2".into(), messages: msgs, older: false, more_before: true }));
    assert_eq!(talk_jobs(&mut s), [talk::Job::MarkRead { account: "sample".into(), room: "r2".into(), last: 7 }]);
    assert!(s.talk_chats.more_before);
    // In the background it isn't looked at: nothing is marked.
    s.talk_focus(false);
    s.take_jobs();
    s.apply(event(talk::Event::News { account: "sample".into(), room: "r2".into(), messages: vec![message("r2", 8, user("bob", "Bob"))] }));
    assert!(talk_jobs(&mut s).is_empty());
    done(s);
}

fn announced(s: &mut Session) -> Vec<TeamsAnnouncement> {
    s.take_talk_announcements()
}

fn news(s: &mut Session, token: &str, m: ChatMessage) {
    s.apply(event(talk::Event::News { account: "sample".into(), room: token.into(), messages: vec![m] }));
}

#[test]
fn a_guest_message_is_announced_as_a_guest() {
    let mut s = started("talk-chats-4");
    news(&mut s, "r1", message("r1", 5, Sender::Guest { id: "g".into(), name: "Visitor".into() }));
    let a = announced(&mut s);
    assert_eq!(a.len(), 1, "{a:?}");
    assert_eq!((a[0].sender.as_str(), a[0].guest, a[0].chat_name.as_deref()), ("Visitor", true, Some("Agenda")));
    assert_eq!(a[0].chat, row_id("sample", "r1"));
    news(&mut s, "r1", message("r1", 6, user("bob", "Bob")));
    s.set_clock(NOW + 10, 0);
    let a = announced(&mut s);
    assert!(a.iter().all(|a| !a.guest) && a.len() == 1, "{a:?}");
    // Each message once.
    news(&mut s, "r1", message("r1", 6, user("bob", "Bob")));
    s.set_clock(NOW + 20, 0);
    assert!(announced(&mut s).is_empty());
    done(s);
}

#[test]
fn silent_muted_and_first_listing_are_not_announced() {
    // Before the first listing is complete: nothing.
    let mut s = sample_session("talk-quiet");
    s.set_clock(NOW, 0);
    nextcloud(&mut s, "sample", true);
    rooms(&mut s, "sample", vec![room("r1", "Agenda", 100), TalkRoom { notification_level: 3, ..room("m", "Muted", 90) }]);
    news(&mut s, "r1", message("r1", 1, user("bob", "Bob")));
    assert!(announced(&mut s).is_empty(), "first listing");
    up_to_date(&mut s, "sample");
    // Muted (level 3), one's own, a system message, the notifications off, the room looked at.
    news(&mut s, "m", message("m", 2, user("bob", "Bob")));
    news(&mut s, "r1", message("r1", 3, user("ana", "Ana")));
    news(&mut s, "r1", ChatMessage { kind: MessageKind::System, ..message("r1", 4, Sender::Nobody) });
    assert!(announced(&mut s).is_empty());
    s.prefs.teams.notify = false;
    news(&mut s, "r1", message("r1", 5, user("bob", "Bob")));
    assert!(announced(&mut s).is_empty(), "notifications off");
    s.prefs.teams.notify = true;
    s.module = Module::Talk;
    open(&mut s, "r1");
    s.take_jobs();
    news(&mut s, "r1", message("r1", 6, user("bob", "Bob")));
    assert!(announced(&mut s).is_empty(), "looked at");
    assert!(talk_jobs(&mut s).iter().any(|j| matches!(j, talk::Job::MarkRead { last: 6, .. })), "marked read instead");
    // A mention in a room that only tells of mentions.
    s.module = Module::Mail;
    s.apply(event(talk::Event::Rooms {
        account: "sample".into(),
        rooms: vec![TalkRoom { notification_level: 2, ..room("r1", "Agenda", 100) }],
        invitations: vec![],
        full: false,
    }));
    news(&mut s, "r1", message("r1", 7, user("bob", "Bob")));
    assert!(announced(&mut s).is_empty(), "mentions only");
    let mention =
        ChatMessage { mentions: vec![Mention { id: 0, text: "@ana".into(), user_id: Some("ana".into()) }], ..message("r1", 8, user("bob", "Bob")) };
    news(&mut s, "r1", mention);
    let a = announced(&mut s);
    assert!(a.len() == 1 && a[0].mentioned, "{a:?}");
    done(s);
}

#[test]
fn a_silent_message_is_not_announced() {
    let mut s = started("talk-silent");
    news(&mut s, "r1", ChatMessage { silent: true, ..message("r1", 5, user("bob", "Bob")) });
    assert!(announced(&mut s).is_empty(), "silent");
    news(&mut s, "r1", message("r1", 6, user("bob", "Bob")));
    s.set_clock(NOW + 10, 0);
    assert_eq!(announced(&mut s).len(), 1, "the next one is");
    done(s);
}

#[test]
fn a_room_gone_closes_the_open_chat() {
    let mut s = started("talk-chats-5");
    open(&mut s, "r1");
    s.apply(event(talk::Event::Gone { account: "sample".into(), room: "r1".into() }));
    assert_eq!(s.talk_chats.open, None);
    assert!(s.talk_chats.row(&row_id("sample", "r1")).is_none());
    assert_eq!(s.talk_chats.rows.len(), 1);
    done(s);
}

/// A check of the server that fails for want of it (the network, a server busy or failing)
/// leaves the conversations running, the one open open: it stopped them and closed it.
#[test]
fn a_check_failed_for_want_of_the_server_leaves_the_conversations_running() {
    let mut s = started("talk-check-away");
    open(&mut s, "r1");
    s.take_jobs();
    for error in [
        NextcloudError::Network("no route to the server".into()),
        NextcloudError::Busy { retry_after: Some(30) },
        NextcloudError::Refused { status: 502, message: "Bad Gateway".into() },
    ] {
        s.apply(Event::NextcloudChecked { account: "sample".into(), caps: None, error: Some(error.clone()), token_user: None });
        assert!(talk_jobs(&mut s).is_empty(), "nothing stopped for {error:?}");
    }
    assert!(s.talk_chats.runs_for("sample"));
    assert_eq!(s.talk_chats.open.as_deref(), Some(row_id("sample", "r1").as_str()));
    // The sign-in refused still stops them (the copy kept).
    s.apply(Event::NextcloudChecked { account: "sample".into(), caps: None, error: Some(NextcloudError::SignIn), token_user: None });
    assert_eq!(talk_jobs(&mut s), [talk::Job::Stop { account: "sample".into(), forget: false }]);
    done(s);
}

/// An account removed takes its conversations with it: its worker is stopped and its copy
/// forgotten, its rows and the one open go, and nothing can be written there any more.
#[test]
fn a_removed_account_takes_its_conversations_away() {
    let mut s = sample_session("talk-removed");
    let b = s.run("account.add", &json!({"email": "b@example.org", "local": true})).unwrap()["account"].as_str().unwrap().to_string();
    nextcloud(&mut s, "sample", true);
    nextcloud(&mut s, &b, true);
    rooms(&mut s, "sample", vec![room("r1", "Agenda", 100)]);
    rooms(&mut s, &b, vec![room("r2", "Budget", 200)]);
    s.run("talk.open", &json!({"chat": row_id(&b, "r2")})).unwrap();
    s.take_jobs();
    s.run("account.remove", &json!({"account": b})).unwrap();
    assert!(talk_jobs(&mut s).contains(&talk::Job::Stop { account: b.clone(), forget: true }));
    assert!(s.talk_chats.rows.iter().all(|r| r.source.as_deref() != Some(b.as_str())), "{:?}", s.talk_chats.rows);
    assert!(s.talk_chats.open.is_none());
    assert!(s.run("talk.send", &json!({"text": "hi"})).is_err(), "nowhere to write");
    assert!(talk_jobs(&mut s).iter().all(|j| !matches!(j, talk::Job::Send { .. })));
    done(s);
}

#[test]
fn signing_out_of_nextcloud_stops_and_forgets() {
    let mut s = started("talk-chats-6");
    open(&mut s, "r1");
    s.take_jobs();
    s.apply(Event::NextcloudSignedOut { account: "sample".into(), error: None });
    assert_eq!(talk_jobs(&mut s), [talk::Job::Stop { account: "sample".into(), forget: true }]);
    assert!(s.talk_chats.rows.is_empty() && s.talk_chats.open.is_none());
    s.module = Module::Talk;
    s.talk_fallback();
    assert_eq!(s.module, Module::Mail, "no Nextcloud: no module");
    // What the stopped worker still says isn't taken.
    rooms(&mut s, "sample", vec![room("r1", "Agenda", 100)]);
    assert!(s.talk_chats.rows.is_empty());
    done(s);
}

/// The account signed in to its Nextcloud by its organization's token (no login of its own), its
/// conversations running.
fn token_started(name: &str) -> Session {
    let mut s = sample_session(name);
    s.set_clock(NOW, 0);
    s.run("nextcloud.settings", &json!({"account": "sample", "server": SERVER})).unwrap();
    s.apply(Event::NextcloudChecked { account: "sample".into(), caps: Some(caps(true)), error: None, token_user: Some("ana".into()) });
    assert!(talk_jobs(&mut s).iter().any(|j| matches!(j, talk::Job::Start { .. })), "the conversations started");
    s
}

#[test]
fn losing_the_token_keeps_the_talk_copy() {
    let mut s = token_started("talk-token-lost");
    // The token is turned down: the check no longer says who. The worker ends, its copy stays.
    s.apply(Event::NextcloudChecked { account: "sample".into(), caps: None, error: Some(NextcloudError::SignIn), token_user: None });
    assert_eq!(talk_jobs(&mut s), [talk::Job::Stop { account: "sample".into(), forget: false }]);
    // Back with the token: the conversations start again.
    s.apply(Event::NextcloudChecked { account: "sample".into(), caps: Some(caps(true)), error: None, token_user: Some("ana".into()) });
    assert!(talk_jobs(&mut s).iter().any(|j| matches!(j, talk::Job::Start { .. })));
    done(s);
}

#[test]
fn signing_out_still_forgets_the_talk_copy() {
    let mut s = token_started("talk-token-sign-out");
    s.run("nextcloud.signOut", &json!({"account": "sample"})).unwrap();
    s.apply(Event::NextcloudSignedOut { account: "sample".into(), error: None });
    assert_eq!(talk_jobs(&mut s), [talk::Job::Stop { account: "sample".into(), forget: true }]);
    done(s);
}

#[test]
fn another_server_forgets_the_talk_copy_of_the_one_before() {
    let mut s = token_started("talk-token-server");
    s.run("nextcloud.settings", &json!({"account": "sample", "server": "https://other.example.org"})).unwrap();
    s.apply(Event::NextcloudChecked { account: "sample".into(), caps: None, error: None, token_user: None });
    assert_eq!(talk_jobs(&mut s), [talk::Job::Stop { account: "sample".into(), forget: true }]);
    done(s);
}

#[test]
fn without_chat_capabilities_the_module_says_why() {
    let mut s = sample_session("talk-nochat");
    nextcloud(&mut s, "sample", false);
    assert!(talk_jobs(&mut s).is_empty(), "no worker");
    assert!(s.talk_available(), "the module is shown");
    assert_eq!(s.talk_chats.status, Status::Failed { why: crate::TALK_NO_CHAT.into() });
    s.run("view.module", &json!({"name": "talk"})).unwrap();
    assert_eq!(s.module, Module::Talk);
    assert!(s.run("talk.open", &json!({"chat": null})).is_err(), "commands say why they can't");
    done(s);
}

#[test]
fn send_create_and_accept_ask_first() {
    let s = started("talk-chats-7");
    let registry = s.registry();
    for id in ["talk.send", "talk.retry", "talk.discard", "talk.create", "talk.accept", "talk.decline", "talk.joinCall"] {
        let spec = registry.get(id).unwrap();
        assert!(spec.asks.is_some_and(|f| f(&s, &json!({}))), "{id} asks agents first");
    }
    for id in ["talk.open", "talk.older", "talk.markRead", "talk.link"] {
        assert!(registry.get(id).unwrap().asks.is_none(), "{id} runs");
    }
    done(s);
}

#[test]
fn a_text_far_over_the_limit_is_refused_whatever_the_mention_makes_of_it() {
    let mut s = started("talk-chats-8b");
    open(&mut s, "r1");
    s.take_jobs();
    let huge = "a".repeat(quatrelle_model::pim::talk::MAX_TEXT * 4);
    // One mention over all of it writes four characters, which the server would take.
    let r = s.run("talk.send", &json!({"text": huge, "mentions": [[0, huge.len(), "bob"]]}));
    assert!(r.is_err(), "refused before it is kept for show");
    assert!(talk_jobs(&mut s).is_empty());
    done(s);
}

#[test]
fn sending_creating_and_answering() {
    let mut s = started("talk-chats-8");
    assert!(s.run("talk.send", &json!({"text": "hi"})).is_err(), "no room open");
    open(&mut s, "r1");
    s.take_jobs();
    assert!(s.run("talk.send", &json!({"text": "  "})).is_err());
    // Written in another conversation than the one open now: not sent here.
    assert!(s.run("talk.send", &json!({"text": "hello", "chat": row_id("sample", "r2")})).is_err());
    assert!(talk_jobs(&mut s).is_empty());
    let sent = s.run("talk.send", &json!({"text": "hello", "chat": row_id("sample", "r1")})).unwrap();
    let local = sent["local"].as_str().unwrap().to_string();
    assert_eq!(
        talk_jobs(&mut s),
        [talk::Job::Send { account: "sample".into(), room: "r1".into(), local: local.clone(), text: "hello".into(), place: talk::Place::default() }]
    );
    // The worker's outbox, for the open room.
    let out = Outgoing {
        seq: 3,
        local: local.clone(),
        chat: row_id("sample", "r1"),
        body: ChatText::default(),
        mentions: vec![],
        what: Default::default(),
        parts: vec![],
        state: OutState::Waiting,
        thread: None,
        title: None,
        ..Default::default()
    };
    s.apply(event(talk::Event::Outbox { account: "sample".into(), outgoing: vec![out.clone()] }));
    assert_eq!(s.talk_chats.outgoing.len(), 1);
    s.run("talk.retry", &json!({"local": local})).unwrap();
    s.run("talk.discard", &json!({"local": local})).unwrap();
    assert_eq!(talk_jobs(&mut s).len(), 2);
    assert!(s.run("talk.retry", &json!({"local": "other"})).is_err());
    // A read-only room takes nothing.
    s.apply(event(talk::Event::Rooms {
        account: "sample".into(),
        rooms: vec![TalkRoom { read_only: true, ..room("r1", "Agenda", 100) }],
        invitations: vec![],
        full: false,
    }));
    assert!(s.talk_chats.read_only);
    assert!(s.run("talk.send", &json!({"text": "hello"})).is_err());
    // Creating: the answer opens the new room.
    let made = s.run("talk.create", &json!({"account": "sample", "name": "Plans"})).unwrap();
    let ask = made["ask"].as_u64().unwrap();
    assert!(s.run("talk.create", &json!({"account": "nobody", "name": "Plans"})).is_err());
    s.take_jobs();
    s.apply(event(talk::Event::Created {
        account: "sample".into(),
        ask,
        created: Ok(TalkCreated { token: "pl4ns".into(), name: "Plans".into(), link: String::new() }),
    }));
    assert_eq!(s.take_talk_created().as_deref(), Some(row_id("sample", "pl4ns").as_str()));
    assert_eq!(s.talk_chats.open.as_deref(), Some(row_id("sample", "pl4ns").as_str()));
    // An invitation: accepted once it's known.
    assert!(s.run("talk.accept", &json!({"account": "sample", "id": 9})).is_err());
    let inv =
        TalkInvitation { id: 9, server: "https://other.example".into(), room: "Guests".into(), inviter: "Eve".into(), remote_token: "abc".into() };
    s.apply(event(talk::Event::Rooms { account: "sample".into(), rooms: vec![], invitations: vec![inv], full: false }));
    assert_eq!(s.talk_chats.invitations.len(), 1);
    s.take_jobs();
    s.run("talk.accept", &json!({"account": "sample", "id": 9})).unwrap();
    assert_eq!(talk_jobs(&mut s), [talk::Job::Invitation { account: "sample".into(), id: 9, accept: true }]);
    s.apply(event(talk::Event::Answered { account: "sample".into(), id: 9, error: None }));
    assert!(s.talk_chats.invitations.is_empty());
    done(s);
}

#[test]
fn the_link_is_given_and_a_call_joined_by_the_window() {
    let mut s = started("talk-chats-9");
    assert!(s.run("talk.link", &json!({})).is_err(), "no room open");
    open(&mut s, "r2");
    assert_eq!(s.run("talk.link", &json!({})).unwrap()["link"], "https://cloud.example.org/call/r2");
    s.run("talk.joinCall", &json!({})).unwrap();
    assert_eq!(s.open_urls, ["https://cloud.example.org/call/r2"]);
    done(s);
}

#[test]
fn junk_from_the_worker_and_the_params_is_survived() {
    let mut s = started("talk-chats-10");
    open(&mut s, "r1");
    let junk = [
        json!(null),
        json!({}),
        json!({"chat": 5, "text": [], "local": {}, "last": "x", "id": "x", "account": 3, "name": 1}),
        json!({"last": 1e300, "id": -1, "account": "sample", "name": "\u{0}"}),
    ];
    for id in s.registry().all().iter().map(|c| c.id).filter(|id| id.starts_with("talk.")).collect::<Vec<_>>() {
        for p in &junk {
            let _ = s.run(id, p);
        }
    }
    let bad = ChatMessage { id: "x".repeat(10_000), chat: "r1".into(), ..Default::default() };
    s.apply(event(talk::Event::Messages {
        account: "sample".into(),
        room: "r1".into(),
        messages: vec![bad, message("elsewhere", 1, Sender::Nobody)],
        older: true,
        more_before: true,
    }));
    assert!(s.talk_chats.window.is_empty());
    let many: Vec<TalkRoom> = (0..talk::MAX_ROOMS + 50).map(|i| room(&format!("t{i}"), &"n".repeat(5_000), i as i64)).collect();
    rooms(&mut s, "sample", many);
    assert!(s.talk_chats.rows.len() <= talk::MAX_ROOMS);
    assert!(s.talk_chats.rows.iter().all(|r| r.name.chars().count() <= talk::MAX_NAME));
    let _ = Preview { sender: Sender::Nobody, text: String::new(), at: 0, expires: None, thread: false };
    done(s);
}

#[test]
fn own_messages_are_not_announced_when_the_id_is_not_the_login() {
    let mut s = started("talk-own-id");
    // Until the server says who the user is, the login stands in.
    assert_eq!(s.talk_user("sample"), Some("ana"));
    s.apply(event(talk::Event::UserId { account: "sample".into(), id: "5f3a9c".into() }));
    assert_eq!(s.talk_user("sample"), Some("5f3a9c"));
    news(&mut s, "r1", message("r1", 5, user("5f3a9c", "Ana")));
    assert!(announced(&mut s).is_empty(), "the user's own message, by their id");
    // Someone else who happens to be called as the login is somebody else.
    news(&mut s, "r1", message("r1", 6, user("ana", "Another Ana")));
    s.set_clock(NOW + 10, 0);
    assert_eq!(announced(&mut s).len(), 1);
    // Junk is not taken.
    s.apply(event(talk::Event::UserId { account: "sample".into(), id: "x\u{7}y".into() }));
    s.apply(event(talk::Event::UserId { account: "sample".into(), id: String::new() }));
    assert_eq!(s.talk_user("sample"), Some("5f3a9c"));
    done(s);
}

fn open_with(name: &str, ids: std::ops::RangeInclusive<i64>) -> Session {
    let mut s = started(name);
    open(&mut s, "r2");
    let all: Vec<ChatMessage> = ids.map(|i| message("r2", i, user("bob", "Bob"))).collect();
    s.apply(event(talk::Event::Messages { account: "sample".into(), room: "r2".into(), messages: all, older: false, more_before: false }));
    s
}

fn changed(s: &mut Session, room: &str, messages: Vec<ChatMessage>) {
    s.apply(event(talk::Event::Changed { account: "sample".into(), room: room.into(), messages }));
}

fn window_ids(s: &Session) -> Vec<String> {
    s.talk_chats.window.iter().map(|m| m.id.clone()).collect()
}

#[test]
fn a_change_never_inserts_a_message_in_the_window() {
    let mut s = open_with("talk-changed-1", 10..=12);
    let reacted = ChatMessage {
        reactions: vec![quatrelle_model::pim::teams::Reaction { emoji: "\u{1F44D}".into(), count: 1, ..Default::default() }],
        ..message("r2", 3, user("bob", "Bob"))
    };
    // A message the window doesn't have: not inserted, not even the oldest or the newest.
    changed(&mut s, "r2", vec![reacted.clone(), message("r2", 99, user("bob", "Bob"))]);
    assert_eq!(window_ids(&s), ["10", "11", "12"]);
    // Another room's, a number that is none: passed over.
    changed(&mut s, "r1", vec![message("r1", 11, user("bob", "Bob"))]);
    changed(&mut s, "r2", vec![message("r1", 11, user("bob", "Bob")), ChatMessage { id: String::new(), ..reacted }]);
    assert_eq!(window_ids(&s), ["10", "11", "12"]);
    assert!(s.talk_chats.window.iter().all(|m| m.reactions.is_empty()));
    done(s);
}

#[test]
fn an_edit_elsewhere_replaces_the_text_in_the_window() {
    let mut s = open_with("talk-changed-2", 10..=12);
    let mut edited = message("r2", 11, user("bob", "Bob"));
    edited.body = ChatText { blocks: vec![Block { runs: vec![Run { text: "Lunch at one?".into(), ..Run::default() }], ..Block::default() }] };
    edited.edited = Some(NOW * 1000 + 500);
    changed(&mut s, "r2", vec![edited]);
    assert_eq!(window_ids(&s), ["10", "11", "12"]);
    let at = |s: &Session, id: &str| s.talk_chats.window.iter().find(|m| m.id == id).map(|m| (m.body.plain(), m.edited.is_some()));
    assert_eq!(at(&s, "11"), Some(("Lunch at one?".to_string(), true)));
    assert_eq!(at(&s, "10"), Some(("Lunch at noon?".to_string(), false)));
    // A room not on screen takes nothing.
    changed(&mut s, "r1", vec![message("r1", 11, user("bob", "Bob"))]);
    assert_eq!(window_ids(&s), ["10", "11", "12"]);
    done(s);
}

fn quoting(id: i64, of: i64, line: &str) -> ChatMessage {
    let mut m = message("r2", id, user("bob", "Bob"));
    m.quoted = Some(quatrelle_model::pim::teams::Quote {
        id: of.to_string(),
        sender: user("ana", "Ana"),
        line: line.into(),
        deleted: false,
        image: None,
        expires: None,
    });
    m
}

fn quote_of_in_window(s: &Session, id: &str) -> Option<(String, bool)> {
    s.talk_chats.window.iter().find(|m| m.id == id).and_then(|m| m.quoted.as_ref()).map(|q| (q.line.clone(), q.deleted))
}

#[test]
fn a_deleted_message_leaves_the_quotes_that_cite_it_even_when_it_is_not_in_the_window() {
    let mut s = open_with("talk-changed-3", 10..=10);
    s.apply(event(talk::Event::Messages {
        account: "sample".into(),
        room: "r2".into(),
        messages: vec![quoting(11, 4, "the secret"), quoting(12, 10, "other")],
        older: false,
        more_before: false,
    }));
    let mut gone = message("r2", 4, user("ana", "Ana"));
    gone.deleted = Some(NOW * 1000);
    changed(&mut s, "r2", vec![gone]);
    assert_eq!(quote_of_in_window(&s, "11"), Some((String::new(), true)));
    assert_eq!(quote_of_in_window(&s, "12"), Some(("other".to_string(), false)), "another message's quote is left");
    assert_eq!(window_ids(&s), ["10", "11", "12"]);
    done(s);
}

#[test]
fn an_edited_message_changes_the_line_of_the_quotes_that_cite_it() {
    let mut s = open_with("talk-changed-4", 10..=10);
    s.apply(event(talk::Event::Messages {
        account: "sample".into(),
        room: "r2".into(),
        messages: vec![quoting(11, 4, "old words")],
        older: false,
        more_before: false,
    }));
    let mut edited = message("r2", 4, user("ana", "Ana"));
    edited.body = ChatText { blocks: vec![Block { runs: vec![Run { text: "new words ".repeat(40), ..Run::default() }], ..Block::default() }] };
    edited.edited = Some(NOW * 1000 + 500);
    changed(&mut s, "r2", vec![edited]);
    let (line, deleted) = quote_of_in_window(&s, "11").unwrap();
    assert!(!deleted && line.starts_with("new words new words") && line.chars().count() <= 200 && !line.contains('\n'), "{line:?}");
    done(s);
}

#[test]
fn how_far_the_others_read_only_moves_forward() {
    let mut s = started("talk-read-marks");
    let row = row_id("sample", "r1");
    assert_eq!(s.talk_chats.read_mark(&row), 0);
    let said = |at: i64| TalkRoom { last_common_read: at, ..room("r1", "Budget", 100) };
    for (told, kept) in [(5, 5), (3, 5), (-9, 5), (8, 8)] {
        s.apply(event(talk::Event::Rooms { account: "sample".into(), rooms: vec![said(told)], invitations: vec![], full: false }));
        assert_eq!(s.talk_chats.read_mark(&row), kept);
    }
    // A room that is gone leaves no mark behind.
    s.apply(event(talk::Event::Gone { account: "sample".into(), room: "r1".into() }));
    s.apply(event(talk::Event::Rooms { account: "sample".into(), rooms: vec![room("r2", "Other", 90)], invitations: vec![], full: false }));
    assert_eq!(s.talk_chats.read_mark(&row), 0);
}
