// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The threads read by the worker, once they are kept apart: told before the messages, their replies
//! out of the room's list and nowhere lost; read again no more than every three seconds; the one open,
//! shown and never kept; those followed; how far each was seen.

use std::ops::RangeInclusive;
use std::sync::Arc;

use quatrelle_model::pim::talk::{Event, Job, NoteKind, THREAD_GONE, THREAD_KEPT_ONLY, THREAD_OFFLINE, THREADS_KEPT, ThreadPage};
use quatrelle_model::pim::teams::{ChatMessage, Fresh, NotifyLevel, Removal, ThreadSummary};
use serde_json::{Value, json};

use super::super::worker::Connect;
use super::super::worker_tests::{ACCOUNT, Harness, connecting, harness, harness_with, ids, news_in, room};
use super::super::{Page, ThreadSaid, threads_of};
use crate::fake_nextcloud::{Chat, ChatRoom, FakeNote, FakeThread, LOGIN, Message};

/// What the window holds in the end.
mod window;

const RECENT: &str = "/chat/abc123/threads/recent";
const FOLLOWED: &str = "/chat/subscribed-threads";
/// The harness's clock at its start.
const NOW: i64 = 1_793_000_000;

/// Message `id` of `actor`, a second after the one before it, in `thread` (0: none).
fn said(id: i64, actor: &str, thread: i64) -> Message {
    Message { thread, timestamp: NOW - 100_000 + id, ..Message::said(id, actor, &format!("m{id}")) }
}

/// Room `abc123`: bob's messages 1 to 5, the last of which begins `Roof`; chloe's replies `replies`.
fn roof(replies: RangeInclusive<i64>) -> ChatRoom {
    let mut messages: Vec<Message> = (1..=4).map(|id| said(id, "bob", 0)).collect();
    messages.push(said(5, "bob", 5));
    messages.extend(replies.map(|id| said(id, "chloe", 5)));
    ChatRoom { messages, threads: vec![FakeThread::new(5, "Roof")], ..ChatRoom::new("abc123", "Budget", 2) }
}

/// A worker that keeps the threads apart, its rooms listed.
fn apart(rooms: Vec<ChatRoom>) -> Harness {
    let mut h = harness(rooms);
    h.w.threads_apart(true);
    h.settle();
    h
}

/// The same, `abc123` open and read.
fn opened(rooms: Vec<ChatRoom>) -> Harness {
    let mut h = apart(rooms);
    h.open("abc123", true);
    h.settle();
    h
}

/// The next worker over the same copy, `online` or not.
fn next(h: &Harness, online: bool) -> Harness {
    let base = h.server().base.clone();
    let connect: Connect = if online { connecting(h.server.as_ref().unwrap()) } else { Arc::new(|| None) };
    let mut next = harness_with(h.store.clone(), h.server.clone(), connect, h.clock.clone(), &base, "ana");
    next.w.threads_apart(true);
    next.take();
    next
}

fn with_chat<T>(h: &Harness, f: impl FnOnce(&mut Chat) -> T) -> T {
    f(&mut h.server().data.lock().unwrap().chat)
}

/// What the worker says when it is handed a job.
fn job(h: &mut Harness, make: impl FnOnce(String, String) -> Job) -> Vec<Event> {
    h.take();
    h.job(make(ACCOUNT.into(), "abc123".into()));
    h.take()
}

/// What it says once `secs` more seconds have gone by.
fn after(h: &mut Harness, secs: u64) -> Vec<Event> {
    h.advance(secs);
    h.settle();
    h.take()
}

/// The messages told in the place of those before.
fn retold(events: &[Event]) -> Vec<Vec<i64>> {
    events.iter().filter_map(|e| if let Event::Retold { messages, .. } = e { Some(ids(messages)) } else { None }).collect()
}

/// Each list of messages told of a room: which, and whether they are earlier ones.
fn told(events: &[Event]) -> Vec<(Vec<i64>, bool)> {
    events.iter().filter_map(|e| if let Event::Messages { messages, older, .. } = e { Some((ids(messages), *older)) } else { None }).collect()
}

/// The threads of room `abc123`, each time they were told.
fn threads(events: &[Event]) -> Vec<Vec<ThreadSummary>> {
    let of = |e: &Event| if let Event::Threads { room, threads, .. } = e { (room == "abc123").then(|| threads.clone()) } else { None };
    events.iter().filter_map(of).collect()
}

fn roots(events: &[Event]) -> Vec<String> {
    threads(events).pop().expect("the threads were told").into_iter().map(|t| t.root).collect()
}

/// `Roof` as it was told last.
fn roof_told(events: &[Event]) -> ThreadSummary {
    threads(events).pop().expect("the threads were told").into_iter().find(|t| t.root == "5").expect("the thread is known")
}

fn pages(events: &[Event]) -> Vec<Result<ThreadPage, String>> {
    events.iter().filter_map(|e| if let Event::Thread { page, .. } = e { Some(page.clone().map(|p| *p)) } else { None }).collect()
}

fn changed(events: &[Event]) -> Vec<ChatMessage> {
    events.iter().filter_map(|e| if let Event::Changed { messages, .. } = e { Some(messages.clone()) } else { None }).flatten().collect()
}

type Followed = (Vec<(String, ThreadSummary)>, bool, Option<String>);

fn followed(events: &[Event]) -> Vec<Followed> {
    let of = |e: &Event| {
        if let Event::Followed { threads, more, error, .. } = e { Some((threads.clone(), *more, error.clone())) } else { None }
    };
    events.iter().filter_map(of).collect()
}

fn older(h: &mut Harness, before: i64) -> Vec<Event> {
    job(h, |account, room| Job::Older { account, room, before });
    after(h, 0)
}

fn open_thread(h: &mut Harness, at: Option<i64>) -> Vec<Event> {
    job(h, |account, room| Job::OpenThread { account, room, thread: Some(5), at })
}

fn read_again(h: &mut Harness) -> Vec<Event> {
    job(h, |account, room| Job::Threads { account, room })
}

/// The messages of the copy's last page.
fn kept(h: &Harness) -> Vec<ChatMessage> {
    h.w.copy.newest_page(&h.w.copy.room("abc123").unwrap())
}

/// Those of them the room's list shows.
fn listed(h: &Harness) -> Vec<i64> {
    ids(&h.w.listed_of_room("abc123", kept(h)))
}

// ---- what a server says of them ----

fn read(threads: Value) -> Vec<ThreadSaid> {
    threads_of(json!({"ocs": {"meta": {}, "data": threads}}).to_string().as_bytes()).unwrap()
}

#[test]
fn a_hostile_list_of_threads_is_read_within_bounds() {
    let thread = |id: Value, token: &str| json!({"thread": {"id": id, "roomToken": token, "title": "Roof", "lastActivity": 9, "numReplies": 2}});
    for id in [json!(0), json!(-5), json!(9_223_372_036_854_775_808_u64), json!("7"), json!(7.5), json!(null)] {
        assert!(read(json!([thread(id.clone(), "abc123")])).is_empty(), "{id}");
    }
    for token in ["", "../x", "a/b", "abc 123"] {
        assert!(read(json!([thread(json!(7), token)])).is_empty(), "{token:?}");
    }
    assert!(read(json!([null, 3, {}, {"thread": []}])).is_empty());
    assert_eq!(read(json!([thread(json!(7), "abc123"), thread(json!(7), "abc123"), thread(json!(7), "def456")])).len(), 2, "each once");
    assert_eq!(read((1..=600).map(|n| thread(json!(n), "abc123")).collect()).len(), 100);
    // A list written as an object, and one alone.
    assert_eq!((read(json!({"3": thread(json!(7), "abc123")})).len(), read(thread(json!(7), "abc123")).len()), (1, 1));
    assert!(threads_of(b"not json").is_err() && threads_of(b"{\"ocs\": {\"data\": 3}}").is_err());
}

#[test]
fn a_threads_words_and_messages_are_its_own_within_bounds() {
    let message = |id: i64, more: Value| {
        let mut m = json!({"id": id, "actorType": "users", "actorId": "bob", "actorDisplayName": "Bob", "message": "Two\nlines", "timestamp": 40});
        m.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        m
    };
    let one = |title: &str, replies: Value, level: i64, first: Value, last: Value| {
        let thread = json!({"id": 5, "roomToken": "abc123", "title": title, "lastActivity": u64::MAX, "numReplies": replies, "lastMessageId": 9});
        read(json!([{"thread": thread, "attendee": {"notificationLevel": level}, "first": first, "last": last}])).remove(0)
    };
    let odd = format!("Ro\u{202E}of\n{}", "x".repeat(10_000));
    let t = one(&odd, json!(u64::MAX), 2, message(5, json!({})), message(9, json!({"threadId": 5})));
    assert!(t.summary.title.as_deref().is_some_and(|t| t.starts_with("Roof x") && t.chars().count() == 200));
    assert_eq!((t.summary.replies, t.summary.last_at, t.summary.level), (u32::MAX, 253_402_300_799_000, NotifyLevel::Mentions));
    assert_eq!((t.summary.last_line.as_str(), t.last_id, t.first.is_some()), ("Two lines", 9, true));
    // Messages that aren't the thread's own, or that say they are another room's.
    for (first, last) in [
        (message(6, json!({})), message(5, json!({}))),
        (message(5, json!({"token": "def456"})), message(9, json!({"token": "def456"}))),
        (json!([]), message(9, json!({"threadId": 7}))),
        (json!(null), message(9, json!({"systemMessage": "thread_renamed"}))),
    ] {
        let t = one("Roof", json!(-3), 9, first, last);
        assert!(t.first.is_none() && t.last.is_none() && t.summary.last_line.is_empty());
        assert_eq!((t.summary.replies, t.summary.level, t.last_id), (0, NotifyLevel::Default, 9));
    }
}

// ---- a room's ----

#[test]
fn the_threads_are_told_before_the_messages_and_their_replies_leave_the_list() {
    let mut r = roof(6..=7);
    r.messages.push(Message { parent: json!({"id": 2, "message": "m2"}), ..said(8, "chloe", 2) });
    let h = opened(vec![r]);
    let events = h.take();
    assert_eq!(told(&events), [(vec![1, 2, 3, 4, 5, 8], false)], "a quote's `threadId` is no thread: it stays");
    let first = |f: fn(&Event) -> bool| events.iter().position(f).unwrap();
    assert!(first(|e| matches!(e, Event::Threads { threads, .. } if !threads.is_empty())) < first(|e| matches!(e, Event::Messages { .. })));
    let t = roof_told(&events);
    assert_eq!((t.title.as_deref(), t.replies, t.last_line.as_str(), t.own), (Some("Roof"), 2, "m7", false));
    assert_eq!(kept(&h).len(), 8, "the copy has everything");
    // From the copy as well, at the next start, without a request.
    let mut h = next(&h, false);
    h.open("abc123", true);
    let events = h.take();
    assert_eq!((told(&events), roof_told(&events).replies), (vec![(vec![1, 2, 3, 4, 5, 8], false)], 2));
    assert!(matches!(events.iter().find(|e| matches!(e, Event::Threads { .. } | Event::Messages { .. })), Some(Event::Threads { up_to: 8, .. })));
}

/// A reply can come before anything says that its message begins a thread: it is a line of the room
/// until then, never a message nobody shows.
#[test]
fn a_reply_of_an_unknown_thread_is_shown_until_its_thread_is_known() {
    let mut h = opened(vec![room("abc123", 1..=3)]);
    h.take();
    with_chat(&h, |c| c.threads.in_two_steps = true);
    let first = with_chat(&h, |c| c.thread_elsewhere("abc123", "bob", "Roof", "Who comes?"));
    let reply = with_chat(&h, |c| c.quote_elsewhere("abc123", first, "chloe", "Me"));
    assert_eq!(news_in(&after(&mut h, 4), "abc123"), [first.to_string(), reply.to_string()]);
    assert_eq!(listed(&h), [1, 2, 3, first, reply]);
    // The thread is made after its message, and only a line that names nothing says so.
    with_chat(&h, |c| c.make_waiting_threads());
    let events = after(&mut h, 4);
    assert!(news_in(&events, "abc123").is_empty(), "that line isn't one: {events:?}");
    let t = threads(&events).pop().unwrap().remove(0);
    assert_eq!((t.root, t.title.as_deref(), t.replies), (first.to_string(), Some("Roof"), 1));
    let begun: Vec<ChatMessage> = changed(&events).into_iter().filter(|m| m.begins_thread().is_some()).collect();
    assert_eq!(ids(&begun), [first], "its first message now says it begins one");
    assert_eq!(listed(&h), [1, 2, 3, first]);
}

/// A message that says for sure it is of a thread nobody knew of: the thread is told first.
#[test]
fn a_new_thread_is_told_before_its_news() {
    let mut h = opened(vec![room("abc123", 1..=3)]);
    h.take();
    let first = with_chat(&h, |c| c.thread_elsewhere("abc123", "bob", "Roof", "Who comes?"));
    let events = after(&mut h, 2);
    let threads_at = events.iter().position(|e| matches!(e, Event::Threads { threads, .. } if threads.len() == 1)).unwrap();
    let news_at = events.iter().position(|e| matches!(e, Event::News { .. })).unwrap();
    assert!(threads_at < news_at, "{events:?}");
    // Each reply brings it up to date; the user's own is seen.
    let now = |h: &mut Harness| {
        let t = threads(&after(h, 2)).pop().unwrap().remove(0);
        (t.replies, t.last_line, t.fresh)
    };
    with_chat(&h, |c| c.reply_elsewhere("abc123", first, "chloe", "Me"));
    assert_eq!(now(&mut h), (1, "Me".into(), Fresh::Some));
    with_chat(&h, |c| c.reply_elsewhere("abc123", first, LOGIN, "Me too"));
    assert_eq!(now(&mut h), (2, "Me too".into(), Fresh::No));
}

#[test]
fn a_burst_of_threads_is_one_reading_every_three_seconds() {
    let mut h = opened(vec![room("abc123", 1..=3)]);
    let reads = |h: &Harness| h.routes_matching(RECENT).len();
    assert_eq!(reads(&h), 1, "as it opened");
    for n in 0..100 {
        with_chat(&h, |c| c.thread_elsewhere("abc123", "bob", &format!("Roof {n}"), "Who comes?"));
        if n % 10 == 0 {
            h.settle();
        }
    }
    h.settle();
    assert_eq!(reads(&h), 1, "not three seconds later yet");
    for _ in 0..9 {
        with_chat(&h, |c| c.thread_elsewhere("abc123", "bob", "Tiles", "Which?"));
        after(&mut h, 1);
    }
    assert_eq!(reads(&h), 4);
    // Opened again within the minute, it isn't read again; after it, it is.
    let again = |h: &mut Harness| {
        job(h, |account, _| Job::Open { account, room: None, focused: true });
        h.open("abc123", true);
        h.settle();
    };
    after(&mut h, 4);
    let before = reads(&h);
    again(&mut h);
    assert_eq!(reads(&h), before);
    h.pass_time(61);
    again(&mut h);
    assert_eq!(reads(&h), before + 1);
}

#[test]
fn a_list_that_is_refused_isnt_asked_for_again_and_says_nothing_of_the_room() {
    let mut h = apart(vec![roof(6..=7)]);
    h.take();
    with_chat(&h, |c| c.threads.refuse_next = Some((404, "thread")));
    h.open("abc123", true);
    let events = after(&mut h, 0);
    assert!(!events.iter().any(|e| matches!(e, Event::Gone { .. })), "{events:?}");
    assert_eq!(told(&events), [(vec![1, 2, 3, 4, 5], false)], "the first message says its thread by itself");
    h.settle();
    assert_eq!(h.routes_matching(RECENT).len(), 1);
}

#[test]
fn a_renamed_thread_is_read_again_and_one_that_left_the_list_is_forgotten() {
    let mut r = roof(6..=7);
    r.messages.push(said(8, "bob", 8));
    r.threads.push(FakeThread::new(8, "Tiles"));
    let mut h = opened(vec![r]);
    h.take();
    with_chat(&h, |c| c.rename_elsewhere("abc123", 5, "bob", "Roof and walls"));
    let events = after(&mut h, 4);
    assert_eq!(roof_told(&events).title.as_deref(), Some("Roof and walls"));
    assert_eq!(changed(&events).pop().and_then(|m| m.thread).and_then(|t| t.title).as_deref(), Some("Roof and walls"));
    // `Tiles` is no longer there though it was the more recent: its messages are the room's again.
    with_chat(&h, |c| c.rooms[0].threads.retain(|t| t.id == 5));
    assert_eq!(roots(&read_again(&mut h)), ["5"]);
    assert_eq!(listed(&h), [1, 2, 3, 4, 5, 8]);
    assert_eq!(h.w.copy.threads()["abc123"].len(), 1);
    // A list that has none says nothing of it.
    with_chat(&h, |c| c.rooms[0].threads.clear());
    assert_eq!(roots(&read_again(&mut h)), ["5"]);
}

/// More threads than the server lists: those past the end of the list stay.
#[test]
fn a_thread_past_the_end_of_the_list_stays_known() {
    let mut r = roof(6..=6);
    for id in 10..70 {
        r.messages.push(said(id, "bob", id));
        r.threads.push(FakeThread::new(id, "Tiles"));
    }
    let mut h = opened(vec![r]);
    let last = threads(&h.take()).pop().unwrap();
    assert_eq!(last.len(), 61, "50 by the list, the others by their first message");
    assert_eq!(threads(&read_again(&mut h)), [last]);
}

// ---- going up ----

/// 300 replies in a row: the page before the first line shown, the next and the one after hold nothing
/// to show, and the window would ask for the same one for ever.
#[test]
fn earlier_messages_reach_the_line_before_a_long_thread() {
    let mut r = roof(6..=305);
    r.messages.extend((306..=405).map(|id| said(id, "bob", 0)));
    let mut h = opened(vec![r]);
    assert_eq!(told(&h.take()), [((306..=405).collect(), false)]);
    assert_eq!(told(&older(&mut h, 306)), [(vec![1, 2, 3, 4, 5], true)], "from the server");
    assert_eq!(h.w.copy.room("abc123").unwrap().kept(), 405, "without a hole");
    let asked = h.calls();
    let events = older(&mut h, 306);
    assert_eq!(told(&events), [(vec![1, 2, 3, 4, 5], true)], "from the copy");
    assert!(events.iter().any(|e| matches!(e, Event::Messages { more_before: false, .. })));
    assert!(h.server().calls().split_off(asked).iter().all(|c| !c.target.contains("lookIntoFuture=0")));
}

#[test]
fn a_room_whose_last_page_is_a_thread_opens_on_the_line_before() {
    let h = opened(vec![roof(6..=305)]);
    assert_eq!(told(&h.take()), [(vec![], false), (vec![1, 2, 3, 4, 5], true)]);
    // And again from the copy, at once.
    let mut h = next(&h, false);
    h.open("abc123", true);
    assert_eq!(told(&h.take()), [(vec![1, 2, 3, 4, 5], false)]);
}

/// The search is cut into turns, and still ends at a line.
#[test]
fn a_thread_longer_than_a_turns_pages_is_gone_through_turn_after_turn() {
    let mut r = roof(6..=2_799);
    r.messages.push(said(2_800, "bob", 0));
    let mut h = opened(vec![r]);
    job(&mut h, |account, room| Job::Older { account, room, before: 2_800 });
    h.w.work();
    assert!(told(&h.take()).is_empty(), "not all of it at once");
    assert_eq!(told(&after(&mut h, 0)), [(vec![1, 2, 3, 4, 5], true)]);
}

/// The search ends, whatever is left: the window is answered, and may ask again.
#[test]
fn a_thread_without_an_end_is_looked_through_so_far_and_no_further() {
    let mut r = roof(6..=5_999);
    r.messages.push(said(6_000, "bob", 0));
    let mut h = opened(vec![r]);
    let asked = h.calls();
    let events = older(&mut h, 6_000);
    let events = if told(&events).is_empty() { after(&mut h, 0) } else { events };
    assert_eq!(told(&events), [(vec![], true)]);
    assert!(events.iter().any(|e| matches!(e, Event::Messages { older: true, more_before: true, .. })));
    let pages = h.server().calls().split_off(asked).iter().filter(|c| c.target.contains("lookIntoFuture=0")).count();
    assert_eq!(pages, 40);
}

// ---- the one open ----

#[test]
fn a_thread_opens_from_the_copy_then_from_the_server_and_isnt_kept() {
    let mut r = roof(6..=205);
    r.messages.extend((206..=300).map(|id| said(id, "bob", 0)));
    let mut h = opened(vec![r]);
    let shown = pages(&open_thread(&mut h, None));
    let (copy, server) = (shown[0].clone().unwrap(), shown[1].clone().unwrap());
    assert_eq!((ids(&copy.messages), copy.head, copy.more_before), ((201..=205).collect(), None, true), "what the copy has");
    assert_eq!((ids(&server.messages), server.more_before, server.newer_left), ((106..=205).collect(), true, false));
    assert_eq!((server.head.unwrap().id.as_str(), server.summary.replies), ("5", 200));
    let before = |h: &mut Harness, before| pages(&job(h, |account, room| Job::ThreadOlder { account, room, thread: 5, before })).remove(0).unwrap();
    let page = before(&mut h, 106);
    assert_eq!((ids(&page.messages), page.older, page.more_before), ((6..=105).collect(), true, true));
    let page = before(&mut h, 6);
    assert!(page.messages.is_empty() && !page.more_before);
    assert_eq!(h.w.copy.room("abc123").unwrap().kept(), 100, "shown, never kept: the copy has no hole");
    // At a message of it.
    let page = pages(&open_thread(&mut h, Some(50))).pop().unwrap().unwrap();
    assert_eq!((page.at.as_deref(), page.more_before, page.newer_left), (Some("50"), true, true));
    assert!(ids(&page.messages).contains(&50) && !ids(&page.messages).contains(&5));
    // A message that isn't one of it: its last page.
    let page = pages(&open_thread(&mut h, Some(250))).pop().unwrap().unwrap();
    assert_eq!((page.at, page.messages.last().map(|m| m.id.clone())), (None, Some("205".into())));
}

/// Read as the room's end, it would take the conversation's copy away.
#[test]
fn a_thread_that_is_gone_is_forgotten_and_its_room_stays() {
    let mut h = opened(vec![roof(6..=7)]);
    with_chat(&h, |c| c.rooms[0].threads.clear());
    let events = open_thread(&mut h, None);
    assert_eq!(pages(&events).pop(), Some(Err(THREAD_GONE.into())));
    assert_eq!(threads(&events), [vec![]]);
    assert!(!events.iter().any(|e| matches!(e, Event::Gone { .. })), "{events:?}");
    assert_eq!(kept(&h).len(), 7);
    let events = job(&mut h, |account, room| Job::ThreadOlder { account, room, thread: 5, before: 7 });
    assert_eq!(pages(&events), [Err(THREAD_GONE.into())]);
    assert_eq!(listed(&h).len(), 7, "its replies are the room's messages again");
    // A room that isn't there, and numbers that are no thread's: answered, never asked.
    let asked = h.calls();
    for (room, thread) in [("zzz999", 5), ("../x", 5), ("abc123", 0), ("abc123", -5)] {
        let events = job(&mut h, |account, _| Job::OpenThread { account, room: room.into(), thread: Some(thread), at: None });
        assert_eq!(pages(&events), [Err(THREAD_GONE.into())]);
    }
    assert_eq!(h.calls(), asked);
}

#[test]
fn offline_a_thread_shows_what_the_copy_has_and_says_so() {
    let mut h = opened(vec![roof(6..=60)]);
    h.w.set_offline(true);
    let shown = pages(&open_thread(&mut h, Some(20)));
    let page = shown[0].clone().unwrap();
    assert_eq!((page.head.map(|m| m.id), ids(&page.messages), page.at.as_deref()), (Some("5".into()), (6..=60).collect(), Some("20")));
    assert_eq!((page.more_before, page.newer_left, &shown[1]), (false, false, &Err(THREAD_KEPT_ONLY.into())));
    let shown = pages(&job(&mut h, |account, room| Job::ThreadOlder { account, room, thread: 5, before: 20 }));
    assert_eq!((ids(&shown[0].clone().unwrap().messages), &shown[1]), ((6..=19).collect(), &Err(THREAD_KEPT_ONLY.into())));
    let events = job(&mut h, |account, _| Job::Followed { account });
    assert_eq!(followed(&events), [(vec![], false, Some(THREAD_OFFLINE.into()))]);
}

/// An old reply is shown by the thread alone: the copy doesn't have it, and a reaction set on it, or
/// its text changed, would never be seen.
#[test]
fn a_change_of_a_reply_the_copy_doesnt_have_is_told_for_the_open_thread() {
    let mut r = roof(6..=7);
    r.messages.extend((8..=150).map(|id| said(id, "bob", 0)));
    let mut h = opened(vec![r]);
    open_thread(&mut h, None);
    with_chat(&h, |c| c.edit_elsewhere("abc123", 6, "There"));
    let edited = changed(&after(&mut h, 2));
    assert_eq!(edited.iter().map(|m| (m.id.as_str(), m.body.plain())).collect::<Vec<_>>(), [("6", "There".to_string())]);
    assert_eq!(edited[0].thread.as_ref().map(|t| t.root.as_str()), Some("5"), "still of its thread");
    with_chat(&h, |c| c.react_elsewhere("abc123", 6, "\u{1F44D}"));
    assert_eq!(changed(&after(&mut h, 2)).iter().map(|m| m.reactions.len()).collect::<Vec<_>>(), [1]);
    // The last reply's words are the thread's line; closed, nothing of its messages is told.
    with_chat(&h, |c| c.edit_elsewhere("abc123", 7, "Then here"));
    assert_eq!(roof_told(&after(&mut h, 2)).last_line, "Then here");
    job(&mut h, |account, room| Job::OpenThread { account, room, thread: None, at: None });
    with_chat(&h, |c| c.edit_elsewhere("abc123", 6, "Nowhere"));
    assert!(changed(&after(&mut h, 2)).is_empty());
}

#[test]
fn another_threads_messages_are_never_shown_in_one() {
    let mut r = roof(6..=7);
    r.messages.extend([said(8, "bob", 8), said(9, "bob", 0)]);
    let mut h = opened(vec![r]);
    let messages = kept(&h);
    let given = h.w.of_thread("abc123", 5, Page { given: 9, messages: messages.into_iter().skip(4).collect(), ..Page::default() });
    assert_eq!((given.head.map(|m| m.id), ids(&given.messages)), (Some("5".into()), vec![6, 7, 9]), "one that says nothing is as the call named it");
    assert!(given.messages.iter().all(|m| m.thread.as_ref().is_some_and(|t| t.root == "5")));
}

// ---- what was seen ----

#[test]
fn a_thread_is_new_until_it_is_seen_here_whatever_the_room_is_read_to() {
    let mut h = opened(vec![ChatRoom { last_read: 7, ..roof(6..=7) }]);
    assert_eq!(roof_told(&h.take()).fresh, Fresh::No, "met for the first time: seen as far as the room is read");
    let reply = with_chat(&h, |c| c.reply_elsewhere("abc123", 5, "chloe", "And now?"));
    assert_eq!(roof_told(&after(&mut h, 2)).fresh, Fresh::Some);
    job(&mut h, |account, room| Job::MarkRead { account, room, last: reply });
    h.settle();
    assert_eq!(roof_told(&read_again(&mut h)).fresh, Fresh::Some, "the room read, the thread isn't");
    let seen = |last: i64| move |account, room| Job::ThreadSeen { account, room, thread: 5, last };
    assert!(threads(&job(&mut h, seen(7))).is_empty(), "nothing changed");
    assert_eq!(roof_told(&job(&mut h, seen(i64::MAX))).fresh, Fresh::No);
    // Kept on this computer; and nothing past what there was is seen in advance.
    let mut h = next(&h, true);
    h.open("abc123", true);
    assert_eq!(roof_told(&h.take()).fresh, Fresh::No);
    with_chat(&h, |c| c.reply_elsewhere("abc123", 5, "chloe", "Well?"));
    assert_eq!(roof_told(&after(&mut h, 0)).fresh, Fresh::Some);
}

/// A server that doesn't say which the last reply is takes nothing from what is known: what is new stays
/// so, list after list, until it is seen.
#[test]
fn a_thread_whose_last_reply_isnt_said_stays_new() {
    let mut h = opened(vec![ChatRoom { last_read: 7, ..roof(6..=7) }]);
    with_chat(&h, |c| c.reply_elsewhere("abc123", 5, "chloe", "And now?"));
    assert_eq!(roof_told(&after(&mut h, 2)).fresh, Fresh::Some);
    with_chat(&h, |c| c.rooms[0].threads[0].last_unsaid = true);
    let t = roof_told(&read_again(&mut h));
    assert_eq!((t.replies, t.fresh), (3, Fresh::Some));
    let events = job(&mut h, |account, room| Job::ThreadSeen { account, room, thread: 5, last: i64::MAX });
    assert_eq!(roof_told(&events).fresh, Fresh::No);
    assert_eq!(roof_told(&read_again(&mut h)).fresh, Fresh::No);
}

#[test]
fn a_record_of_threads_is_as_hostile_as_a_server() {
    let h = opened(vec![roof(6..=7)]);
    let write = |v: Value| h.w.copy.write(&[("threads/abc123.json".into(), v.to_string().into_bytes())]).unwrap();
    let one = |root: &str| json!({"summary": {"root": root, "title": format!("Ro\u{202E}of\n{}", "x".repeat(900)), "last_at": i64::MAX}, "last": -4});
    write(json!({"token": "abc123", "threads": [one("5"), one("5"), one("-3"), one("../5"), one("007"), 7, {"summary": 3}]}));
    let read = h.w.copy.threads();
    let threads = &read["abc123"];
    assert_eq!((threads.len(), threads[0].last, threads[0].summary.last_at), (1, 0, 253_402_300_799_000));
    assert_eq!(threads[0].summary.title.as_ref().map(|t| t.chars().count()), Some(200));
    write(json!({"token": "abc123", "threads": (1..=900).map(|n| one(&n.to_string())).collect::<Vec<_>>()}));
    assert_eq!(h.w.copy.threads()["abc123"].len(), THREADS_KEPT);
    for damaged in [json!({"token": "def456", "threads": [one("5")]}), json!([]), json!("x")] {
        write(damaged);
        assert!(h.w.copy.threads().is_empty());
    }
}

// ---- those followed ----

#[test]
fn the_threads_followed_are_read_page_by_page_and_no_more_than_needed() {
    let mut r = roof(6..=6);
    for id in 10..260 {
        r.messages.push(said(id, "bob", id));
        r.threads.push(FakeThread { followed: true, level: 1, ..FakeThread::new(id, "Tiles") });
    }
    let mut h = apart(vec![r]);
    let (list, more, error) = followed(&h.take()).pop().unwrap();
    assert_eq!((list.len(), more, error), (THREADS_KEPT, false, None), "as many as are kept of a room");
    assert!(list.iter().all(|(token, t)| token == "abc123" && t.followed && t.level == NotifyLevel::All));
    let reads = |h: &Harness| h.routes_matching(FOLLOWED).len();
    assert_eq!(reads(&h), 3);
    // As often as the whole list of rooms, and told only when something changed.
    h.pass_time(240);
    assert_eq!(reads(&h), 3);
    h.pass_time(61);
    assert_eq!((reads(&h), followed(&h.take()).len()), (6, 0));
    // A server whose pages are all the first: the second has nothing new.
    with_chat(&h, |c| c.threads.stuck_pages = true);
    let events = job(&mut h, |account, _| Job::Followed { account });
    assert_eq!((reads(&h), followed(&events).len()), (8, 1));
}

#[test]
fn a_thread_no_longer_followed_stays_known_and_a_refusal_is_said() {
    let mut r = roof(6..=6);
    r.threads[0].followed = true;
    let mut h = opened(vec![r]);
    assert!(roof_told(&h.take()).followed);
    with_chat(&h, |c| c.rooms[0].threads[0].followed = false);
    let events = job(&mut h, |account, _| Job::Followed { account });
    assert_eq!((followed(&events), roof_told(&events).followed), (vec![(vec![], false, None)], false));
    with_chat(&h, |c| c.threads.refuse_next = Some((403, "permission")));
    let (list, _, error) = followed(&job(&mut h, |account, _| Job::Followed { account })).pop().unwrap();
    assert!(list.is_empty() && error.is_some());
}

// ---- what goes ----

#[test]
fn threads_go_with_their_room_and_with_its_history() {
    let two = || vec![ChatRoom { participant_type: 1, ..roof(6..=7) }, room("def456", 1..=2)];
    let mut h = opened(two());
    assert_eq!(h.w.copy.threads().len(), 1);
    let events = job(&mut h, |account, room| Job::Remove { account, room, what: Removal::ClearHistory });
    assert_eq!(threads(&events), [vec![]]);
    assert!(h.w.copy.threads().is_empty());
    let mut h = opened(two());
    with_chat(&h, |c| c.rooms[0].gone = true);
    h.pass_time(301);
    h.settle();
    assert!(h.w.copy.threads().is_empty() && h.w.threads.rooms.is_empty() && h.w.threads.due.is_empty());
}

#[test]
fn an_expired_reply_leaves_no_line_and_an_expired_first_message_leaves_its_thread() {
    let mut r = roof(6..=7);
    r.messages[6].expires = NOW + 60;
    let mut h = opened(vec![r]);
    assert_eq!(roof_told(&h.take()).last_line, "m7");
    h.w.set_offline(true);
    h.advance(61);
    h.w.work();
    assert_eq!(roof_told(&h.take()).last_line, "");
    h.w.set_offline(false);
    with_chat(&h, |c| c.rooms[0].messages.retain(|m| m.id == 6));
    let page = pages(&open_thread(&mut h, None)).pop().unwrap().unwrap();
    assert_eq!((page.head, ids(&page.messages), page.summary.title.as_deref()), (None, vec![6], Some("Roof")));
}

// ---- a copy of before ----

/// Written before the messages said their threads: its room is read again, once, and nothing in it is
/// news for that.
#[test]
fn a_copy_of_before_the_threads_is_read_again_once() {
    let h = opened(vec![roof(6..=7)]);
    let mut rec = h.w.copy.room("abc123").unwrap();
    let plain = kept(&h).into_iter().map(|m| ChatMessage { thread: None, ..m }).collect();
    h.w.copy.restart(&mut rec).unwrap();
    h.w.copy.append(&mut rec, plain).unwrap();
    rec.threaded = false;
    h.w.copy.put_rooms(&[rec]).unwrap();
    h.w.copy.put_threads("abc123", &[]).unwrap();
    let whole = |h: &Harness| h.server().calls().iter().filter(|c| c.target.contains("lookIntoFuture=0") && !c.target.contains("lastKnown")).count();
    let mut h = next(&h, true);
    with_chat(&h, |c| c.rooms[0].messages.push(said(8, "bob", 0)));
    h.open("abc123", true);
    assert_eq!(told(&h.take()).pop(), Some(((1..=7).collect(), false)), "flat, as it was");
    let events = after(&mut h, 0);
    assert_eq!(news_in(&events, "abc123"), ["8"], "{events:?}");
    assert_eq!((told(&events), retold(&events)), (vec![], vec![vec![1, 2, 3, 4, 5, 8]]), "in the place of what was shown");
    let rec = h.w.copy.room("abc123").unwrap();
    assert!(rec.threaded && rec.kept() == 8);
    let asked = whole(&h);
    let mut h = next(&h, true);
    h.open("abc123", true);
    assert!(news_in(&after(&mut h, 0), "abc123").is_empty());
    assert_eq!(whole(&h), asked + 1, "its last page is looked at as any room's that opens, and no more");
}

/// A worker starts before its server said it has threads: what came until then finds its place.
#[test]
fn what_came_before_they_were_kept_apart_finds_its_place() {
    let mut h = harness(vec![room("abc123", 1..=3)]);
    h.settle();
    h.open("abc123", true);
    h.settle();
    h.take();
    let first = with_chat(&h, |c| c.thread_elsewhere("abc123", "bob", "Roof", "Who comes?"));
    let reply = with_chat(&h, |c| c.reply_elsewhere("abc123", first, "chloe", "Me"));
    assert_eq!(news_in(&after(&mut h, 2), "abc123").len(), 3, "the line that says it was begun as well");
    h.w.threads_apart(true);
    assert_eq!(threads(&after(&mut h, 0)).pop().unwrap()[0].replies, 1);
    assert!(ids(&kept(&h)).contains(&reply));
    assert_eq!(listed(&h), [1, 2, 3, first]);
    // No longer: what is known stays on the disk.
    h.w.threads_apart(false);
    assert!(h.w.threads.rooms.is_empty() && h.w.copy.threads().len() == 1);
}

// ---- the notifications ----

#[test]
fn a_notification_learns_its_thread_from_its_message() {
    let mut r = roof(6..=7);
    r.threads[0].all_say = true;
    let mut h = apart(vec![r]);
    h.take();
    h.server().add_note(FakeNote::chat("abc123", 7, "chloe"));
    h.server().add_note(FakeNote::in_thread("abc123", 6, 5, "chloe"));
    let events = after(&mut h, 11);
    let notices = events.iter().rev().find_map(|e| if let Event::Notices { notices, .. } = e { Some(notices.clone()) } else { None }).unwrap();
    let kinds: Vec<NoteKind> = notices.into_iter().map(|n| n.note.kind).collect();
    for message in [6, 7] {
        assert!(kinds.contains(&NoteKind::Chat { message, thread: Some(5) }), "{kinds:?}");
    }
    assert_eq!(h.routes_matching(RECENT).len(), 1, "a thread nobody knew of is asked for");
    assert!(h.w.knows_thread("abc123", 5));
}
