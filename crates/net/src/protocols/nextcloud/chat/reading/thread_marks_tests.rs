// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! What the messages, the notifications and the refusals say of threads, whatever is done of it; and
//! that a server which has them is, as long as they aren't kept apart, as one which hasn't: the same
//! requests, the same messages told.

use quatrelle_model::pim::talk::{Event, Job, NOT_YET, NewPoll, NoteKind, Place, THREAD_GONE};
use quatrelle_model::pim::teams::{ChatMessage, NotifyLevel, OutState, ThreadMark, Unsent};
use serde_json::{Value, json};

use super::super::messages::message_of;
use super::super::worker_tests::{ACCOUNT, Harness, harness, ids, news_in, room, serving};
use super::super::{Ask, messages_of, note_message_of, notes_of};
use crate::fake_nextcloud::{self, APP_PASSWORD, Chat, ChatRoom, Data, FakeNote, FakeThread, LOGIN, Message};
use crate::nextcloud::Nextcloud;
use quatrelle_model::NextcloudError;
use quatrelle_model::job::Secret;

fn mark_of(extra: Value) -> Option<ThreadMark> {
    let mut v = json!({"id": 9, "actorType": "users", "actorId": "bob", "message": "Here"});
    v.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
    message_of("abc123", &v).unwrap().thread
}

fn mark(root: &str, title: Option<&str>, replies: Option<u32>) -> Option<ThreadMark> {
    Some(ThreadMark { root: root.into(), title: title.map(Into::into), replies })
}

#[test]
fn a_message_says_its_thread_within_bounds() {
    let head = json!({"threadId": 9, "isThread": true, "threadTitle": "Roof", "threadReplies": 4});
    assert_eq!(mark_of(head), mark("9", Some("Roof"), Some(4)));
    assert_eq!(mark_of(json!({"threadId": 5})), mark("5", None, None), "a number alone isn't sure");
    assert!(!mark_of(json!({"threadId": 5, "isThread": false, "threadReplies": 7})).unwrap().sure());
    assert_eq!(mark_of(json!({"metaData": {"threadId": 9, "threadTitle": "Roof"}})), mark("9", Some("Roof"), None), "who begins one");
    assert_eq!(mark_of(json!({"isThread": true})), mark("9", None, Some(0)), "one without a number begins at itself");
    for none in
        [json!({}), json!({"threadId": 0}), json!({"threadId": -4}), json!({"threadId": "5"}), json!({"threadId": 1.5}), json!({"metaData": []})]
    {
        assert_eq!(mark_of(none.clone()), None, "{none}");
    }
    let odd =
        json!({"threadId": u64::MAX, "isThread": true, "threadTitle": format!("Ro\u{202E}of\n{}", "x".repeat(10_000)), "threadReplies": u64::MAX});
    let read = mark_of(odd).unwrap();
    assert_eq!((read.replies, read.root.len()), (Some(u32::MAX), 19));
    assert!(read.title.as_deref().unwrap().starts_with("Roof x") && read.title.unwrap().chars().count() == 200);
    assert_eq!(mark_of(json!({"threadId": 5, "isThread": true, "threadTitle": "\u{200B} \n", "threadReplies": -3})), mark("5", None, Some(0)));
}

/// A server with a thread: `Roof`, begun by bob with message 5, answered twice, and an answer in no
/// thread (8) that quotes message 2.
fn with_threads() -> ChatRoom {
    let mut r = room("abc123", 1..=5);
    r.messages[4].thread = 5;
    r.threads.push(FakeThread::new(5, "Roof"));
    for (id, thread) in [(6, 5), (7, 5), (8, 2)] {
        r.messages.push(Message { thread, ..Message::said(id, "chloe", "Here") });
    }
    r.messages[7].parent = json!({"id": 2, "message": "m2"});
    let mut begun = Message::said(9, "bob", "{actor} … {title}");
    begun.system = "thread_created".into();
    r.messages.push(begun);
    r
}

fn on(server: &fake_nextcloud::Server) -> Nextcloud {
    Nextcloud::on(&server.base).with_app_password(LOGIN, Secret::from(APP_PASSWORD))
}

#[test]
fn a_page_tells_apart_what_only_says_a_thread_changed() {
    let server = serving(vec![with_threads()]);
    let n = on(&server);
    let page = n.talk_messages("abc123", &Ask { limit: 100, ..Ask::default() }).unwrap();
    assert_eq!((page.threads_moved.as_slice(), page.messages.len()), ([9].as_slice(), 9), "it is a line of the page all the same");
    let alone = n.talk_messages("abc123", &Ask { limit: 100, thread: Some(5), ..Ask::default() }).unwrap();
    assert_eq!(ids(&alone.messages), [5, 6, 7]);
    assert!(alone.messages[0].begins_thread().is_some() && !alone.messages[1].thread.as_ref().unwrap().sure());
    let around = n.talk_context("abc123", 6, Some(5)).unwrap();
    assert_eq!(ids(&around.messages), [5, 6, 7]);
}

/// A thread that isn't there is that thread's trouble: read as "the room is gone", it would take the
/// room's copy away.
#[test]
fn a_404_that_names_a_thread_never_says_the_room_is_gone() {
    let server = serving(vec![room("abc123", 1..=3)]);
    let n = on(&server);
    let ask = Ask { limit: 100, thread: Some(2), ..Ask::default() };
    assert_eq!(n.talk_messages("abc123", &ask).unwrap_err(), NextcloudError::ThreadGone);
    let place = Place { thread: Some(2), ..Place::default() };
    assert_eq!(n.talk_send("abc123", "Hello", "ref", &place).unwrap_err(), NextcloudError::ThreadGone);
    assert_eq!(n.talk_send("none123", "Hello", "ref", &Place::default()).unwrap_err(), NextcloudError::Gone);
    assert_eq!(NextcloudError::ThreadGone.to_string(), THREAD_GONE);
}

fn send(h: &mut Harness, local: &str, place: Place) {
    h.job(Job::Send { account: ACCOUNT.into(), room: "abc123".into(), local: local.into(), text: "Hello".into(), place });
    h.settle();
}

/// What is written in a thread that is gone stays there, not sent: never in the room instead, and the
/// room is still there with its copy.
#[test]
fn a_message_for_a_thread_that_is_gone_waits_where_it_was_written() {
    let mut h = harness(vec![room("abc123", 1..=3)]);
    h.settle();
    h.open("abc123", true);
    h.settle();
    h.take();
    send(&mut h, "l1", Place { thread: Some(2), ..Place::default() });
    let events = h.take();
    assert!(!events.iter().any(|e| matches!(e, Event::Gone { .. })), "{events:?}");
    let last = events.iter().rev().find_map(|e| if let Event::Outbox { outgoing, .. } = e { Some(outgoing.clone()) } else { None }).unwrap();
    assert_eq!((last[0].thread.as_deref(), &last[0].state), (Some("2"), &OutState::NotSent { reason: Unsent::Refused, code: None }));
    assert_eq!(h.w.copy.room("abc123").unwrap().kept(), 3, "the copy is as it was");
    assert_eq!(h.server().data.lock().unwrap().chat.rooms[0].messages.len(), 3);
    // What begins a thread says its title while it goes.
    h.w.set_offline(true);
    send(&mut h, "l2", Place { title: Some("Roof".into()), ..Place::default() });
    let begins = h.take().into_iter().rev().find_map(|e| if let Event::Outbox { outgoing, .. } = e { outgoing.last().cloned() } else { None });
    assert_eq!(begins.map(|o| (o.title, o.thread)), Some((Some("Roof".into()), None)));
}

#[test]
fn a_poll_goes_in_its_thread_or_nowhere() {
    let mut h = harness(vec![with_threads()]);
    h.settle();
    let poll = || NewPoll { question: "When?".into(), options: vec!["Monday".into(), "Friday".into()], ..NewPoll::default() };
    let make = |h: &mut Harness, ask: u64, thread: i64| {
        let place = Place { thread: Some(thread), ..Place::default() };
        h.job(Job::MakePoll { account: ACCOUNT.into(), room: "abc123".into(), ask, poll: poll(), place });
        h.take().into_iter().find_map(|e| if let Event::PollDone { ask: a, error, .. } = e { (a == ask).then_some(error) } else { None })
    };
    assert_eq!(make(&mut h, 1, 5), Some(None));
    assert_eq!(h.server().data.lock().unwrap().chat.rooms[0].messages.last().map(|m| m.thread), Some(5));
    assert_eq!(make(&mut h, 2, 4), Some(Some(THREAD_GONE.into())), "the room is there");
    assert_eq!(h.server().data.lock().unwrap().chat.polls.all.len(), 1);
}

/// A notification names its message's thread after it: the message is read, and the thread with it; a
/// thread that can't be one is let go, not the notification.
#[test]
fn a_notification_of_a_reply_says_its_thread() {
    let h = harness(vec![with_threads()]);
    h.server().add_note(FakeNote::in_thread("abc123", 7, 5, "chloe"));
    let n = on(h.server());
    let Ok(crate::nextcloud::NotesAnswer::Listed { notes, .. }) = n.talk_notes(None) else { panic!("no list") };
    assert_eq!(notes[0].kind, NoteKind::Chat { message: 7, thread: Some(5) });
    let note = |object: &str| {
        let one = json!({"notification_id": 1, "app": "spreed", "datetime": "2026-12-14T10:00:00+00:00", "object_type": "chat", "object_id": object});
        notes_of(json!({"ocs": {"meta": {}, "data": [one]}}).to_string().as_bytes()).unwrap().first().map(|n| n.kind.clone())
    };
    for odd in ["abc123/7/", "abc123/7/0", "abc123/7/-5", "abc123/7/x", "abc123/7/99999999999999999999"] {
        assert_eq!(note(odd), Some(NoteKind::Chat { message: 7, thread: None }), "{odd}");
    }
    assert_eq!(note("abc123/7/5/more"), Some(NoteKind::Chat { message: 7, thread: Some(5) }));
    assert_eq!(note("abc123/x/5"), None);
    // The message itself says it only when it is sure.
    let of = |extra: Value| {
        let mut m = json!({"id": 7, "actorType": "users", "actorId": "bob", "message": "Here"});
        m.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
        note_message_of(json!({"ocs": {"meta": {}, "data": [m]}}).to_string().as_bytes(), "abc123", 7).unwrap().thread
    };
    assert_eq!(
        (of(json!({"threadId": 5, "isThread": true})), of(json!({"threadId": 5})), of(json!({"threadId": 7, "isThread": true}))),
        (Some(5), None, None)
    );
}

#[test]
fn the_last_line_of_a_room_says_it_answers_in_a_thread() {
    let last = |thread: i64, all_say: bool| {
        let mut r = with_threads();
        r.threads[0].all_say = all_say;
        r.messages.push(Message { thread, ..Message::said(10, "bob", "Last") });
        on(&serving(vec![r])).talk_rooms(None, false).unwrap().rooms.remove(0).preview.unwrap().thread
    };
    assert_eq!((last(5, true), last(5, false), last(2, false), last(0, false)), (true, false, false, false), "only what the server says for sure");
}

/// A change made elsewhere says the message as it is now without its thread: the copy keeps it.
#[test]
fn a_reply_edited_elsewhere_keeps_its_thread() {
    let mut h = harness(vec![with_threads()]);
    h.settle();
    h.open("abc123", true);
    h.settle();
    h.take();
    h.server().data.lock().unwrap().chat.edit_elsewhere("abc123", 6, "There");
    h.advance(2);
    h.settle();
    let changed: Vec<ChatMessage> =
        h.take().into_iter().filter_map(|e| if let Event::Changed { messages, .. } = e { Some(messages) } else { None }).flatten().collect();
    assert_eq!(changed.iter().map(|m| (m.id.as_str(), m.thread.as_ref().map(|t| t.root.as_str()))).collect::<Vec<_>>(), [("6", Some("5"))]);
}

/// What a room says and what is asked of the server, `threads` being whether it has them: everything
/// but what only its capabilities and its messages tell.
fn run(threads: bool) -> (Vec<String>, Vec<Vec<i64>>, Vec<String>) {
    let off = if threads { vec![] } else { vec!["threads"] };
    let chat = Chat { caps: true, rooms: vec![with_threads()], features_off: off, ..Chat::default() };
    let server = std::sync::Arc::new(fake_nextcloud::serve(Data { chat, ..Data::default() }));
    let (connect, base) = (super::super::worker_tests::connecting(&server), server.base.clone());
    let clock = super::super::worker_tests::Moved::new();
    let mut h = super::super::worker_tests::harness_with(quatrelle_store::Store::memory(), Some(server), connect, clock, &base, "ana");
    h.settle();
    h.open("abc123", true);
    h.settle();
    h.server().data.lock().unwrap().chat.quote_elsewhere("abc123", 6, "bob", "There");
    h.advance(31);
    h.settle();
    h.pass_time(700);
    h.settle();
    let events = h.take();
    let told = events.iter().filter_map(|e| if let Event::Messages { messages, .. } = e { Some(ids(messages)) } else { None }).collect();
    let news = news_in(&events, "abc123");
    assert!(!events.iter().any(|e| matches!(e, Event::Threads { .. } | Event::Thread { .. } | Event::Followed { .. })));
    // The waits end when they do: which requests there were, not in which order.
    let mut routes = h.server().routes();
    routes.sort();
    routes.dedup();
    (routes, told, news)
}

/// The rule that lets the threads come part by part: nothing of them is asked, hidden nor told until
/// the engine says they are kept apart, on a server that has them as on one that hasn't.
#[test]
fn a_server_with_threads_is_as_one_without_until_they_are_kept_apart() {
    let (with, without) = (run(true), run(false));
    assert_eq!(with, without);
    assert!(with.0.iter().all(|r| !r.contains("threads")), "{:?}", with.0);
    assert_eq!(with.1.last(), Some(&(1..=9).collect::<Vec<i64>>()), "the replies and the line that says one was begun are messages of the room");
}

/// Kept apart, the lines that only say a thread changed are no longer the room's; and what isn't
/// written yet says so.
#[test]
fn kept_apart_the_lines_of_threads_leave_the_room() {
    let mut h = harness(vec![with_threads()]);
    h.w.threads_apart(true);
    h.settle();
    h.open("abc123", true);
    h.settle();
    let told: Vec<Vec<i64>> =
        h.take().into_iter().filter_map(|e| if let Event::Messages { messages, .. } = e { Some(ids(&messages)) } else { None }).collect();
    assert_eq!(told, [(1..=8).collect::<Vec<i64>>()], "message 8, which quotes in no thread, is among them");
    assert_eq!(h.w.copy.room("abc123").unwrap().newest, 9, "it isn't asked for again");
    let (account, room) = (ACCOUNT.to_string(), "abc123".to_string());
    for job in [
        Job::OpenThread { account: account.clone(), room: room.clone(), thread: Some(5), at: None },
        Job::ThreadOlder { account: account.clone(), room: room.clone(), thread: 5, before: 6 },
        Job::OpenThread { account: account.clone(), room: room.clone(), thread: None, at: None },
        Job::Threads { account: account.clone(), room: room.clone() },
        Job::ThreadSeen { account: account.clone(), room: room.clone(), thread: 5, last: 7 },
        Job::Followed { account: account.clone() },
        Job::RenameThread { account: account.clone(), room: room.clone(), ask: 3, thread: 5, title: "Tiles".into() },
        Job::ThreadLevel { account: account.clone(), room: room.clone(), ask: 4, thread: 5, level: NotifyLevel::All },
    ] {
        h.job(job);
    }
    let page = || Event::Thread { account: account.clone(), room: room.clone(), thread: 5, page: Err(NOT_YET.into()) };
    let done = |ask| Event::ThreadDone { account: account.clone(), room: room.clone(), ask, error: Some(NOT_YET.into()) };
    let followed = Event::Followed { account: account.clone(), threads: vec![], more: false, error: Some(NOT_YET.into()) };
    assert_eq!(h.take(), [page(), page(), followed, done(3), done(4)]);
}

#[test]
fn an_answer_that_isnt_one_of_threads_says_so() {
    assert!(crate::nextcloud::threads_of(b"not json").is_err());
    assert!(messages_of(b"[]", "abc123").is_err());
}
