// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The gestures that go out (a reply, an edit, a deletion, a reaction) through the outbox, over
//! the fake server: in order, refused once and for all when the server says no, aimed at a
//! message still going out, and gone with their room.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use quatrelle_model::job::Secret;
use quatrelle_model::pim::talk::{Event, Job, Place};
use quatrelle_model::pim::teams::{ChatMessage, OutKind, OutState, Outgoing, Unsent};
use quatrelle_store::Store;

use super::super::Nextcloud;
use super::super::store::{Copy, Identity};
use super::super::worker::Connect;
use super::super::worker_tests::{ACCOUNT, Harness, Moved, harness, harness_with, ids, room, serving};
use crate::fake_nextcloud::{APP_PASSWORD, ChatRoom, LOGIN, Message};

const HEART: &str = "\u{2764}";
const THUMB: &str = "\u{1F44D}";
const PUT: &str = "PUT /ocs/v2.php/apps/spreed/api/v1/chat/abc123";
const REACTION: &str = "/ocs/v2.php/apps/spreed/api/v1/reaction/abc123";

/// Four messages of Bob's, then the fifth, the user's own.
fn mine() -> ChatRoom {
    let mut r = room("abc123", 1..=4);
    r.messages.push(Message::said(5, LOGIN, "mine"));
    r
}

fn opened(rooms: Vec<ChatRoom>) -> Harness {
    let mut h = harness(rooms);
    h.settle();
    h.open("abc123", true);
    h.settle();
    h.take();
    h
}

fn copy_of(h: &Harness) -> Vec<ChatMessage> {
    let (copy, _) = Copy::open(h.store.clone(), &Identity { base: h.server().base.clone(), user: "ana".into() }).unwrap();
    let rec = copy.room("abc123").unwrap();
    copy.before(&rec, i64::MAX, 10_000)
}

fn change(h: &mut Harness, local: &str, what: OutKind, text: &str) {
    h.job(Job::Change { account: ACCOUNT.into(), room: "abc123".into(), local: local.into(), what, text: text.into() });
}

fn edit(message: &str) -> OutKind {
    OutKind::Edit { message: message.into(), created: 0 }
}

fn delete(message: &str) -> OutKind {
    OutKind::Delete { message: message.into(), created: 0 }
}

fn react(message: &str, emoji: &str, on: bool) -> OutKind {
    OutKind::React { message: message.into(), created: 0, emoji: emoji.into(), on }
}

/// The last the worker said of its outbox.
fn outbox(events: &[Event]) -> Vec<Outgoing> {
    events.iter().rev().find_map(|e| if let Event::Outbox { outgoing, .. } = e { Some(outgoing.clone()) } else { None }).unwrap_or_default()
}

fn refused(code: &str) -> OutState {
    OutState::NotSent { reason: Unsent::Refused, code: Some(code.into()) }
}

fn set_now(h: &Harness, now: i64) {
    h.server().data.lock().unwrap().chat.now = now;
}

#[test]
fn a_reply_goes_out_with_its_reply_to() {
    let mut h = opened(vec![room("abc123", 1..=8)]);
    h.job(Job::Send { account: ACCOUNT.into(), room: "abc123".into(), local: "l-1".into(), text: "Agreed".into(), place: Place::answering(Some(7)) });
    h.settle();
    let posts: Vec<_> = h.server().calls().into_iter().filter(|c| c.method == "POST" && c.target.contains("/chat/abc123")).collect();
    assert_eq!(posts.len(), 1);
    assert!(posts[0].form.contains(&("replyTo".into(), "7".into())), "{:?}", posts[0].form);
    // The server says what it answers, and the copy has it quoted.
    h.advance(2);
    h.settle();
    let copy = copy_of(&h);
    assert_eq!(copy.last().and_then(|m| m.quoted.as_ref()).map(|q| q.id.as_str()), Some("7"), "{copy:?}");
}

/// The form of each text sent to `abc123`.
fn texts_sent(h: &Harness) -> Vec<Vec<(String, String)>> {
    h.server().calls().into_iter().filter(|c| c.method == "POST" && c.target.contains("/v1/chat/abc123?")).map(|c| c.form).collect()
}

/// A text sent without notifying anyone says so to the server, again when its answer was lost;
/// another one says nothing of it.
#[test]
fn a_silent_text_goes_out_silent_and_the_next_one_doesnt() {
    let mut h = opened(vec![room("abc123", 1..=8)]);
    let send = |local: &str, silent: bool| Job::Send {
        account: ACCOUNT.into(),
        room: "abc123".into(),
        local: local.into(),
        text: local.into(),
        place: Place { silent, ..Place::answering(Some(7)) },
    };
    h.server().data.lock().unwrap().chat.busy = 1;
    h.job(send("quiet", true));
    h.settle();
    assert_eq!(h.w.outbox.first().map(|r| r.place.silent), Some(true), "it waits, and stays silent");
    h.advance(120);
    h.job(send("loud", false));
    h.settle();
    let forms = texts_sent(&h);
    let said = |form: &[(String, String)], key: &str| form.iter().find(|(k, _)| k == key).map(|(_, v)| v.clone());
    for form in &forms {
        let silent = said(form, "message").as_deref() == Some("quiet");
        assert_eq!(said(form, "silent"), silent.then(|| "true".to_string()), "{form:?}");
        assert_eq!(said(form, "replyTo").as_deref(), Some("7"));
    }
    let data = h.server().data.lock().unwrap();
    let kept: Vec<(String, bool)> = data.chat.rooms[0].messages.iter().rev().take(2).map(|m| (m.text.clone(), m.silent)).collect();
    assert_eq!(kept, [("loud".into(), false), ("quiet".into(), true)]);
}

/// An outbox written by the version before, whose messages had their `reply_to` alone, is read as
/// it was and goes out; one with an id that can't be is left out, as it always was.
#[test]
fn an_outbox_of_the_version_before_still_goes_out() {
    let server = serving(vec![room("abc123", 1..=8)]);
    let store = Store::memory();
    let who = Identity { base: server.base.clone(), user: "ana".into() };
    let (copy, _) = Copy::open(store.clone(), &who).unwrap();
    let old = |seq: u64, reply_to: &str| {
        let r = format!(
            r#"{{"seq":{seq},"token":"abc123","local":"l-{seq}","text":"Agreed {seq}","reference":"{}","since":8,"state":{},"posted":false,"what":{}{reply_to}}}"#,
            "0f".repeat(32),
            serde_json::to_string(&OutState::Waiting).unwrap(),
            serde_json::to_string(&OutKind::Send).unwrap(),
        );
        (format!("outbox/{seq:020}.json"), r.into_bytes())
    };
    copy.write(&[old(1, r#","reply_to":7"#), old(2, r#","reply_to":null"#), old(3, ""), old(4, r#","reply_to":0"#)]).unwrap();
    let read: Vec<(u64, Place)> = copy.outbox().into_iter().map(|r| (r.seq, r.place)).collect();
    assert_eq!(read, [(1, Place::answering(Some(7))), (2, Place::default()), (3, Place::default())]);
    drop(copy);
    let connect = super::super::worker_tests::connecting(&server);
    let mut h = harness_with(store, Some(server.clone()), connect, Moved::new(), &server.base, "ana");
    h.settle();
    let answers: Vec<Option<String>> = texts_sent(&h).iter().map(|form| form.iter().find(|(k, _)| k == "replyTo").map(|(_, v)| v.clone())).collect();
    assert_eq!(answers, [Some("7".to_string()), None, None]);
    assert!(texts_sent(&h).iter().flatten().all(|(k, _)| k != "silent"), "nothing of before was silent");
}

#[test]
fn an_edit_goes_out_and_the_copy_takes_the_new_text() {
    let mut h = opened(vec![mine()]);
    change(&mut h, "g-1", edit("5"), "fixed");
    h.settle();
    let events = h.take();
    let puts = h.routes_matching(PUT);
    assert_eq!(puts, [format!("{PUT}/5")], "{puts:?}");
    let call = h.server().calls().into_iter().find(|c| c.method == "PUT" && c.target.contains("/chat/")).unwrap();
    assert!(call.form.contains(&("message".into(), "fixed".into())), "{:?}", call.form);
    assert!(outbox(&events).is_empty(), "{events:?}");
    let told: Vec<_> =
        events.iter().filter_map(|e| if let Event::Changed { messages, .. } = e { Some(messages.clone()) } else { None }).flatten().collect();
    assert!(told.iter().any(|m| m.id == "5" && m.body.plain() == "fixed"), "{events:?}");
    let copy = copy_of(&h);
    assert_eq!((ids(&copy), copy[4].body.plain().as_str()), (vec![1, 2, 3, 4, 5], "fixed"));
}

#[test]
fn a_delete_goes_out_and_the_text_leaves_the_copy() {
    let mut h = opened(vec![mine()]);
    change(&mut h, "g-1", delete("5"), "");
    h.settle();
    assert_eq!(h.routes_matching("DELETE /ocs/v2.php/apps/spreed/api/v1/chat/abc123"), ["DELETE /ocs/v2.php/apps/spreed/api/v1/chat/abc123/5"]);
    let copy = copy_of(&h);
    assert_eq!(ids(&copy), [1, 2, 3, 4, 5], "never a line less");
    assert!(copy[4].deleted.is_some() && copy[4].body.plain().is_empty(), "{:?}", copy[4]);
}

#[test]
fn a_reaction_goes_out_and_comes_back_counted() {
    let mut h = opened(vec![mine()]);
    h.server().data.lock().unwrap().chat.react_elsewhere("abc123", 3, THUMB);
    h.advance(2);
    h.settle();
    h.take();
    change(&mut h, "g-1", react("3", THUMB, true), "");
    h.settle();
    assert_eq!(h.routes_matching(REACTION), [format!("POST {REACTION}/3")]);
    let call = h.server().calls().into_iter().find(|c| c.method == "POST" && c.target.contains("/reaction/")).unwrap();
    assert!(call.form.contains(&("reaction".into(), THUMB.into())), "{:?}", call.form);
    let copy = copy_of(&h);
    let r = &copy[2].reactions;
    assert_eq!((r.len(), r[0].emoji.as_str(), r[0].count, r[0].mine), (1, THUMB, 2, true), "{r:?}");
    // Another one, then taken back: the count follows, and a chip without anyone is gone.
    change(&mut h, "g-2", react("3", HEART, true), "");
    h.settle();
    assert_eq!(copy_of(&h)[2].reactions.len(), 2);
    change(&mut h, "g-3", react("3", HEART, false), "");
    h.settle();
    assert!(h.routes_matching(REACTION).contains(&format!("DELETE {REACTION}/3")));
    let r = copy_of(&h)[2].reactions.clone();
    assert_eq!((r.len(), r[0].emoji.as_str(), r[0].count), (1, THUMB, 2), "{r:?}");
    assert!(h.w.outbox.is_empty());
}

#[test]
fn an_edit_after_a_day_is_refused_on_the_message_without_retry() {
    let mut h = opened(vec![mine()]);
    let said = 1_793_520_005;
    set_now(&h, said + 86_401);
    change(&mut h, "g-1", edit("5"), "late");
    h.settle();
    let shown = outbox(&h.take());
    assert_eq!((shown.len(), &shown[0].state, &shown[0].what), (1, &refused("HTTP 400"), &edit("5")), "{shown:?}");
    assert_eq!(h.routes_matching(PUT).len(), 1);
    h.advance(600);
    h.settle();
    assert_eq!(h.routes_matching(PUT).len(), 1, "no second request");
    // A deletion after six hours, an edit still being in its day.
    set_now(&h, said + 21_601);
    change(&mut h, "g-2", delete("5"), "");
    change(&mut h, "g-3", edit("5"), "in time");
    h.settle();
    let shown = outbox(&h.take());
    let state = |local: &str| shown.iter().find(|o| o.local == local).map(|o| o.state.clone());
    assert_eq!(state("g-2"), Some(refused("HTTP 400")), "{shown:?}");
    assert_eq!(state("g-3"), None, "sent and gone from the outbox");
    assert_eq!(copy_of(&h)[4].body.plain(), "in time");
    // Another one's message: 403 on the message, the same way.
    change(&mut h, "g-4", edit("2"), "not mine");
    h.settle();
    assert!(outbox(&h.take()).iter().any(|o| o.local == "g-4" && o.state == refused("HTTP 403")));
}

#[test]
fn gestures_wait_in_order_while_offline() {
    let server = serving(vec![mine()]);
    let online = Arc::new(AtomicBool::new(false));
    let (base, up) = (server.base.clone(), online.clone());
    let connect: Connect = Arc::new(move || {
        let at = if up.load(Ordering::SeqCst) { base.clone() } else { "http://127.0.0.1:1".to_string() };
        Some(Nextcloud::on(&at).with_app_password(LOGIN, Secret::from(APP_PASSWORD)))
    });
    let base = server.base.clone();
    let mut h = harness_with(Store::memory(), Some(server), connect, Moved::new(), &base, "ana");
    change(&mut h, "g-1", edit("5"), "first");
    change(&mut h, "g-2", react("3", THUMB, true), "");
    change(&mut h, "g-3", delete("5"), "");
    h.w.work();
    assert!(h.server().calls().iter().all(|c| !c.target.contains("/chat/abc123/") && !c.target.contains("/reaction/")), "nothing went out");
    assert_eq!(h.w.outbox.len(), 3);
    online.store(true, Ordering::SeqCst);
    h.advance(301);
    h.settle();
    let out: Vec<String> = h.server().routes().into_iter().filter(|r| r.contains("/chat/abc123/") || r.contains("/reaction/")).collect();
    let wanted = [format!("{PUT}/5"), format!("POST {REACTION}/3"), "DELETE /ocs/v2.php/apps/spreed/api/v1/chat/abc123/5".to_string()];
    assert_eq!(out, wanted);
    assert!(h.w.outbox.is_empty());
}

#[test]
fn a_gesture_leaves_with_its_room() {
    let mut h = opened(vec![mine()]);
    change(&mut h, "g-1", react("3", THUMB, true), "");
    change(&mut h, "g-2", edit("5"), "never");
    h.w.room_left("abc123");
    let shown = outbox(&h.take());
    assert_eq!(shown.len(), 2);
    assert!(shown.iter().all(|o| matches!(o.state, OutState::NotSent { reason: Unsent::Left, .. })), "{shown:?}");
    h.settle();
    assert!(h.routes_matching("/reaction/").is_empty() && h.routes_matching(PUT).is_empty(), "{:?}", h.server().routes());
    // A room the server has removed: the gestures are told not sent too, and nothing is changed.
    let mut h = opened(vec![mine()]);
    h.server().data.lock().unwrap().chat.rooms[0].gone = true;
    change(&mut h, "g-1", react("3", THUMB, true), "");
    h.advance(31);
    h.settle();
    assert!(h.w.outbox.iter().all(|r| matches!(r.state, OutState::NotSent { .. })), "{:?}", h.w.outbox);
}

#[test]
fn a_gesture_on_a_send_without_an_answer_waits_for_its_id() {
    let mut h = opened(vec![mine()]);
    h.server().data.lock().unwrap().chat.lose_next_send = true;
    h.job(Job::Send { account: ACCOUNT.into(), room: "abc123".into(), local: "l-1".into(), text: "Hello".into(), place: Place::default() });
    h.w.work();
    change(&mut h, "g-1", edit("local:l-1"), "Hello!");
    change(&mut h, "g-2", react("local:l-1", HEART, true), "");
    h.settle();
    assert!(h.routes_matching("/chat/abc123/").is_empty(), "waits for the room to say");
    h.advance(31);
    h.settle();
    let found = h.server().data.lock().unwrap().chat.rooms[0].messages.iter().find(|m| m.text.starts_with("Hello")).map(|m| m.id).unwrap();
    assert_eq!(h.routes_matching(PUT), [format!("{PUT}/{found}")]);
    assert_eq!(h.routes_matching(REACTION), [format!("POST {REACTION}/{found}")]);
    assert_eq!(h.routes_matching("POST /ocs/v2.php/apps/spreed/api/v1/chat/abc123").len(), 1, "sent once");
    assert_eq!(h.server().data.lock().unwrap().chat.rooms[0].messages.iter().find(|m| m.id == found).map(|m| m.text.clone()), Some("Hello!".into()));
    assert!(h.w.outbox.is_empty());
}

#[test]
fn a_gesture_on_a_send_that_has_no_id_is_refused_and_touches_nothing_else() {
    let mut h = opened(vec![mine()]);
    h.server().data.lock().unwrap().chat.max_length = 3;
    h.job(Job::Send { account: ACCOUNT.into(), room: "abc123".into(), local: "l-1".into(), text: "Too long".into(), place: Place::default() });
    change(&mut h, "g-1", delete("local:l-1"), "");
    change(&mut h, "g-2", edit("local:ghost"), "no one");
    h.settle();
    let shown = outbox(&h.take());
    let state = |local: &str| shown.iter().find(|o| o.local == local).map(|o| o.state.clone());
    assert!(matches!(state("l-1"), Some(OutState::NotSent { .. })), "{shown:?}");
    assert_eq!(state("g-1"), Some(OutState::NotSent { reason: Unsent::Refused, code: None }), "{shown:?}");
    assert_eq!(state("g-2"), Some(OutState::NotSent { reason: Unsent::Refused, code: None }), "{shown:?}");
    assert!(
        h.routes_matching("DELETE /ocs/v2.php/apps/spreed").is_empty() && h.routes_matching("PUT /ocs/v2.php/apps/spreed").is_empty(),
        "{:?}",
        h.server().routes()
    );
}

#[test]
fn a_send_not_yet_gone_is_revised_in_place() {
    let mut h = opened(vec![mine()]);
    h.job(Job::Send { account: ACCOUNT.into(), room: "abc123".into(), local: "l-1".into(), text: "First".into(), place: Place::default() });
    h.job(Job::Revise { account: ACCOUNT.into(), local: "l-1".into(), text: "Second".into() });
    assert_eq!(h.w.outbox.len(), 1);
    assert_eq!(h.w.outbox[0].text, "Second");
    h.settle();
    let posts = h.routes_matching("POST /ocs/v2.php/apps/spreed/api/v1/chat/abc123");
    assert_eq!(posts.len(), 1, "{posts:?}");
    let texts: Vec<String> = h.server().data.lock().unwrap().chat.rooms[0].messages.iter().map(|m| m.text.clone()).collect();
    assert!(texts.contains(&"Second".to_string()) && !texts.contains(&"First".to_string()), "{texts:?}");
    // Once gone, it is not revised.
    h.job(Job::Revise { account: ACCOUNT.into(), local: "l-1".into(), text: "Third".into() });
    assert!(h.w.outbox.is_empty());
}

#[test]
fn who_reacted_is_asked_once_and_bounded() {
    let mut h = opened(vec![mine()]);
    {
        let mut data = h.server().data.lock().unwrap();
        let m = data.chat.rooms[0].messages.iter_mut().find(|m| m.id == 3).unwrap();
        m.reactions = vec![(THUMB.to_string(), 150), (HEART.to_string(), 30)];
        m.mine = vec![THUMB.to_string()];
    }
    h.job(Job::Reactors { account: ACCOUNT.into(), room: "abc123".into(), message: 3, ask: 9 });
    h.settle();
    assert_eq!(h.routes_matching(REACTION), [format!("GET {REACTION}/3")]);
    let events = h.take();
    let Some(Event::Reactors { ask, room, message, list, .. }) = events.iter().find(|e| matches!(e, Event::Reactors { .. })) else {
        panic!("{events:?}")
    };
    assert_eq!((*ask, room.as_str(), message.as_str()), (9, "abc123", "3"));
    assert!(list.iter().map(|t| t.people.len()).sum::<usize>() <= 100, "{list:?}");
    assert!(list.iter().any(|t| t.emoji == THUMB && t.mine), "{list:?}");
    assert_eq!(events.iter().filter(|e| matches!(e, Event::Reactors { .. })).count(), 1);
}

#[test]
fn a_hostile_gesture_is_refused_at_once_and_sends_nothing() {
    let mut h = opened(vec![mine()]);
    let hostile = [
        ("a", edit("../../x"), "text"),
        ("b", delete("0"), ""),
        ("c", delete("-4"), ""),
        ("d", react("3", "like", true), ""),
        ("e", react("3", "\u{202E}\u{1F44D}", true), ""),
        ("f", edit("5"), "   "),
        ("g", edit("local:"), "text"),
        ("h", OutKind::Send, "text"),
    ];
    for (local, what, text) in hostile {
        change(&mut h, local, what, text);
    }
    let shown = outbox(&h.take());
    assert!(shown.iter().filter(|o| matches!(o.state, OutState::NotSent { .. })).count() >= 1, "{shown:?}");
    assert!(h.w.outbox.is_empty(), "{:?}", h.w.outbox);
    h.settle();
    assert!(
        h.routes_matching("PUT /ocs/v2.php/apps/spreed").is_empty()
            && h.routes_matching("DELETE /ocs/v2.php/apps/spreed").is_empty()
            && h.routes_matching("/reaction/").is_empty()
    );
}

#[test]
fn what_the_copy_keeps_of_a_gesture_is_read_as_hostile() {
    let h = opened(vec![mine()]);
    let (copy, _) = Copy::open(h.store.clone(), &Identity { base: h.server().base.clone(), user: "ana".into() }).unwrap();
    let bad = |what: OutKind| super::super::outbox::OutRecord {
        seq: 1,
        token: "abc123".into(),
        local: "g".into(),
        text: String::new(),
        reference: String::new(),
        since: 0,
        state: OutState::Waiting,
        posted: false,
        what,
        place: Place::default(),
    };
    copy.put_out(&bad(delete("../x"))).unwrap();
    assert!(copy.outbox().is_empty());
    copy.put_out(&bad(react("4", "like", true))).unwrap();
    assert!(copy.outbox().is_empty());
    copy.put_out(&bad(react("4", THUMB, true))).unwrap();
    assert_eq!(copy.outbox().len(), 1);
}

#[test]
fn a_reaction_past_the_names_cap_keeps_its_count() {
    let mut h = opened(vec![mine()]);
    h.server().data.lock().unwrap().chat.rooms[0].messages[2].reactions = vec![(THUMB.to_string(), 90), (HEART.to_string(), 90)];
    change(&mut h, "g-1", react("3", "\u{1F600}", true), "");
    h.settle();
    let r = copy_of(&h)[2].reactions.clone();
    let count = |e: &str| r.iter().find(|x| x.emoji == e).map(|x| x.count);
    assert_eq!((count(THUMB), count(HEART), count("\u{1F600}")), (Some(90), Some(90), Some(1)), "{r:?}");
}

#[test]
fn an_answer_202_is_a_gesture_done_with_nothing_rewritten() {
    let mut h = opened(vec![mine()]);
    h.server().data.lock().unwrap().chat.answer_202 = true;
    change(&mut h, "g-1", edit("5"), "later");
    h.settle();
    let events = h.take();
    assert!(outbox(&events).is_empty() && h.w.outbox.is_empty(), "{events:?}");
    assert!(!events.iter().any(|e| matches!(e, Event::Changed { .. })), "{events:?}");
    assert_eq!(copy_of(&h)[4].body.plain(), "mine", "the copy waits for the room to say");
    h.advance(600);
    h.settle();
    assert_eq!(h.routes_matching(PUT).len(), 1, "one request");
}

/// A reply to the user's own message 5 is sent, and the copy has it.
fn with_a_reply() -> Harness {
    let mut h = opened(vec![mine()]);
    h.job(Job::Send { account: ACCOUNT.into(), room: "abc123".into(), local: "l-1".into(), text: "Agreed".into(), place: Place::answering(Some(5)) });
    h.settle();
    h.advance(2);
    h.settle();
    let copy = copy_of(&h);
    assert_eq!(copy.last().and_then(|m| m.quoted.as_ref()).map(|q| (q.id.as_str(), q.line.as_str())), Some(("5", "mine")), "{copy:?}");
    h.take();
    h
}

#[test]
fn a_deleted_message_leaves_the_quotes_that_cite_it() {
    let mut h = with_a_reply();
    change(&mut h, "g-1", delete("5"), "");
    h.settle();
    let copy = copy_of(&h);
    let q = copy.last().and_then(|m| m.quoted.clone()).unwrap();
    assert_eq!((q.deleted, q.line.as_str()), (true, ""), "{copy:?}");
    assert!(!format!("{copy:?}").contains("mine"), "the text is nowhere in the copy");
}

#[test]
fn a_deletion_seen_in_the_room_leaves_the_quotes_too_and_the_window_is_told() {
    let mut h = with_a_reply();
    h.server().data.lock().unwrap().chat.delete_elsewhere("abc123", 5);
    h.advance(2);
    h.settle();
    let events = h.take();
    let told: Vec<_> =
        events.iter().filter_map(|e| if let Event::Changed { messages, .. } = e { Some(messages.clone()) } else { None }).flatten().collect();
    assert!(told.iter().any(|m| m.quoted.as_ref().is_some_and(|q| q.deleted && q.line.is_empty())), "{told:?}");
    let q = copy_of(&h).last().and_then(|m| m.quoted.clone()).unwrap();
    assert_eq!((q.deleted, q.line.as_str()), (true, ""));
}

#[test]
fn an_edited_message_changes_the_line_of_the_quotes_that_cite_it() {
    let mut h = with_a_reply();
    change(&mut h, "g-1", edit("5"), "corrected words");
    h.settle();
    let q = copy_of(&h).last().and_then(|m| m.quoted.clone()).unwrap();
    assert_eq!((q.deleted, q.line.as_str()), (false, "corrected words"));
}

#[test]
fn a_refused_send_that_is_edited_goes_out_with_the_new_text() {
    let mut h = opened(vec![mine()]);
    h.server().data.lock().unwrap().chat.max_length = 3;
    h.job(Job::Send { account: ACCOUNT.into(), room: "abc123".into(), local: "l-1".into(), text: "Too long".into(), place: Place::default() });
    h.settle();
    assert!(matches!(h.w.outbox[0].state, OutState::NotSent { .. }), "{:?}", h.w.outbox);
    h.job(Job::Revise { account: ACCOUNT.into(), local: "l-1".into(), text: "Ok".into() });
    assert_eq!(h.w.outbox[0].text, "Ok", "the text the screen shows is the one that will go");
    h.job(Job::Retry { account: ACCOUNT.into(), local: "l-1".into() });
    h.settle();
    let texts: Vec<String> = h.server().data.lock().unwrap().chat.rooms[0].messages.iter().map(|m| m.text.clone()).collect();
    assert!(texts.contains(&"Ok".to_string()) && !texts.contains(&"Too long".to_string()), "{texts:?}");
    assert!(h.w.outbox.is_empty(), "{:?}", h.w.outbox);
}

#[test]
fn a_gesture_the_server_takes_no_more_is_refused_without_a_request() {
    let mut h = opened(vec![mine()]);
    h.server().data.lock().unwrap().chat.caps = false;
    change(&mut h, "g-1", react("3", THUMB, true), "");
    change(&mut h, "g-2", edit("5"), "x");
    change(&mut h, "g-3", delete("5"), "");
    h.settle();
    let shown = outbox(&h.take());
    assert_eq!(shown.iter().filter(|o| matches!(o.state, OutState::NotSent { reason: Unsent::Refused, .. })).count(), 3, "{shown:?}");
    assert!(
        h.routes_matching("/reaction/").is_empty()
            && h.routes_matching(PUT).is_empty()
            && h.routes_matching("DELETE /ocs/v2.php/apps/spreed").is_empty()
    );
}

#[test]
fn who_reacted_is_not_asked_of_a_server_without_reactions() {
    let mut h = opened(vec![mine()]);
    h.server().data.lock().unwrap().chat.caps = false;
    h.job(Job::Reactors { account: ACCOUNT.into(), room: "abc123".into(), message: 3, ask: 4 });
    h.settle();
    assert!(h.routes_matching(REACTION).is_empty(), "{:?}", h.server().routes());
    let events = h.take();
    assert!(events.iter().any(|e| matches!(e, Event::Reactors { list, .. } if list.is_empty())), "{events:?}");
}

/// A deletion that was in flight when the worker ended: its record says it was sending.
fn replayed(h: &mut Harness, local: &str, what: OutKind, state: OutState) {
    let seq = h.w.next_seq;
    h.w.next_seq += 1;
    let r = super::super::outbox::OutRecord {
        seq,
        token: "abc123".into(),
        local: local.into(),
        text: String::new(),
        reference: String::new(),
        since: 0,
        state,
        posted: false,
        what,
        place: Place::default(),
    };
    h.w.outbox.push(r);
}

#[test]
fn a_deletion_replayed_after_a_lost_answer_that_finds_nothing_is_done() {
    let mut h = opened(vec![mine()]);
    h.server().data.lock().unwrap().chat.rooms[0].messages.retain(|m| m.id != 5);
    replayed(&mut h, "g-1", delete("5"), OutState::Sending);
    h.settle();
    assert!(h.w.outbox.is_empty(), "{:?}", h.w.outbox);
    // The same on a first try is a refusal, told on the message.
    replayed(&mut h, "g-2", delete("5"), OutState::Waiting);
    h.settle();
    assert!(matches!(&h.w.outbox[0].state, OutState::NotSent { code: Some(c), .. } if c == "HTTP 404"), "{:?}", h.w.outbox);
}

/// A deletion made by Talk whose answer was lost: sent again, Talk refuses deleting the message it
/// keeps as deleted (405, or 400 by version). Read back deleted, it's done: never told as not sent.
#[test]
fn a_deletion_whose_answer_was_lost_is_done_when_talk_refuses_it_again() {
    let mut h = opened(vec![mine()]);
    h.server().data.lock().unwrap().chat.lose_next_change = true;
    change(&mut h, "g-1", delete("5"), "");
    h.w.work();
    assert!(h.w.outbox.iter().any(|o| o.state == OutState::Sending), "{:?}", h.w.outbox);
    assert!(h.server().data.lock().unwrap().chat.rooms[0].messages.iter().any(|m| m.id == 5 && m.deleted), "made by the server");
    h.advance(301);
    h.settle();
    let deletes = h.routes_matching("DELETE /ocs/v2.php/apps/spreed/api/v1/chat/abc123/5");
    assert_eq!(deletes.len(), 2, "{:?}", h.server().routes());
    assert!(h.w.outbox.is_empty(), "{:?}", h.w.outbox);
    assert!(copy_of(&h).iter().any(|m| m.id == "5" && m.deleted.is_some()));
}
