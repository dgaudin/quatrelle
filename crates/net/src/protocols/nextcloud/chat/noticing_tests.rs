// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Tests of the worker's reading of the notifications over the fake server, driven as the worker's
//! own tests are: its clock a number the test moves, nothing sleeps.

use quatrelle_model::dates::civil_from_days;
use quatrelle_model::pim::talk::{Event, Noticed, TalkNotice};
use serde_json::json;

use super::worker::Clock;
use super::worker_tests::{Harness, connecting, harness, harness_with};
use crate::fake_nextcloud::{ChatRoom, FakeNote, LOGIN, Message};

/// A date as the server writes it.
fn iso(t: i64) -> String {
    let (y, m, d) = civil_from_days(t.div_euclid(86_400));
    let s = t.rem_euclid(86_400);
    format!("{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}Z", s / 3_600, s % 3_600 / 60, s % 60)
}

/// `note` made at `at`.
fn at(mut note: FakeNote, at: i64) -> FakeNote {
    note.datetime = iso(at);
    note
}

fn now(h: &Harness) -> i64 {
    h.clock.unix()
}

fn room(token: &str) -> ChatRoom {
    ChatRoom::new(token, "Budget", 2)
}

/// Every `Notices` event of the events, with its `first`.
fn told(events: &[Event]) -> Vec<(Vec<TalkNotice>, bool)> {
    events
        .iter()
        .filter_map(|e| match e {
            Event::Notices { notices, first, .. } => Some((notices.clone(), *first)),
            _ => None,
        })
        .collect()
}

fn whats(notices: &[TalkNotice]) -> Vec<Noticed> {
    notices.iter().map(|n| n.what.clone()).collect()
}

#[test]
fn a_call_while_the_room_has_one_rings() {
    let mut h = harness(vec![room("abc123")]);
    let t = now(&h);
    h.server().set_call("abc123", t - 3);
    h.server().add_note(at(FakeNote::call("abc123", "bob"), t - 2));
    h.settle();
    let all = told(&h.take());
    assert_eq!(all.len(), 1, "{all:?}");
    let (notices, first) = &all[0];
    assert!(*first);
    assert_eq!(whats(notices), [Noticed::Ringing]);
    assert!(notices[0].fresh);
    assert_eq!(notices[0].note.token, "abc123");
    assert_eq!(h.server().notes_deleted(), 0);
}

#[test]
fn a_call_note_from_an_earlier_call_is_missed() {
    let mut h = harness(vec![room("abc123")]);
    let t = now(&h);
    h.server().set_call("abc123", t - 35_700);
    h.server().add_note(at(FakeNote::call("abc123", "bob"), t - 36_000));
    h.settle();
    let all = told(&h.take());
    assert_eq!(whats(&all[0].0), [Noticed::MissedCall], "{all:?}");
    // A call that is over is missed too.
    h.server().set_call("abc123", 0);
    h.server().add_note(at(FakeNote::call("abc123", "bob"), t - 1));
    h.advance(11);
    h.settle();
    let all = told(&h.take());
    assert_eq!(all.len(), 1);
    assert!(whats(&all[0].0).iter().all(|w| *w == Noticed::MissedCall), "{all:?}");
}

#[test]
fn a_notification_from_the_future_is_taken_as_now() {
    let mut h = harness(vec![room("abc123")]);
    let t = now(&h);
    h.server().set_call("abc123", t - 1);
    h.server().add_note(at(FakeNote::call("abc123", "bob"), t + 3_600));
    h.settle();
    let all = told(&h.take());
    assert_eq!(whats(&all[0].0), [Noticed::Ringing]);
    assert_eq!(all[0].0[0].note.at, t, "the date is the moment it was first seen");
    // The list has not changed, and the ring ends all the same.
    h.pass_time(80);
    h.settle();
    let all = told(&h.take());
    let last = all.last().expect("the end of the ring is told");
    assert_eq!(whats(&last.0), [Noticed::MissedCall], "{all:?}");
    assert!(!last.1 && !last.0[0].fresh);
}

#[test]
fn chat_notes_say_mention_reply_or_plain() {
    let mut mention = Message::said(7, "bob", &format!("Hi {{mention-user1}} {}", "long ".repeat(2_000)));
    mention.parameters = json!({"mention-user1": {"type": "user", "id": LOGIN, "name": "Me"}});
    let mut reply = Message::said(8, "bob", "I agree");
    reply.parent = json!({"id": 5, "actorType": "users", "actorId": LOGIN, "message": "my question"});
    let plain = Message::said(9, "bob", "a reaction");
    let mut h = harness(vec![ChatRoom { messages: vec![mention, reply, plain], ..room("abc123") }]);
    let t = now(&h);
    for id in [7, 8, 9] {
        h.server().add_note(at(FakeNote::chat("abc123", id, "bob"), t - 5));
    }
    h.settle();
    let all = told(&h.take());
    let kinds = whats(&all[0].0);
    assert!(matches!(&kinds[0], Noticed::Mention { text } if text.starts_with("Hi @Me") && text.chars().count() <= 200), "{kinds:?}");
    assert!(matches!(&kinds[1], Noticed::Reply { text } if text == "I agree"), "{kinds:?}");
    assert_eq!(kinds[2], Noticed::Plain);
}

#[test]
fn at_most_twenty_messages_are_read_a_turn() {
    let messages = (1..=25).map(|i| Message::said(i, "bob", "hello")).collect();
    let mut h = harness(vec![ChatRoom { messages, ..room("abc123") }]);
    let t = now(&h);
    for id in 1..=25 {
        h.server().add_note(at(FakeNote::chat("abc123", id, "bob"), t - 5));
    }
    h.settle();
    let all = told(&h.take());
    assert_eq!(h.routes_matching("/chat/").len(), 20, "{:?}", h.server().routes());
    let kinds = whats(&all[0].0);
    assert_eq!(kinds.iter().filter(|k| **k == Noticed::Unreadable).count(), 5);
    assert_eq!(kinds.iter().filter(|k| **k == Noticed::Plain).count(), 20);
}

#[test]
fn the_list_is_read_with_an_etag_and_sent_only_when_changed() {
    let mut h = harness(vec![room("abc123")]);
    let t = now(&h);
    h.server().add_note(at(FakeNote::room("abc123", "bob"), t - 5));
    h.settle();
    h.advance(11);
    h.settle();
    h.advance(11);
    h.settle();
    let all = told(&h.take());
    assert_eq!(all.len(), 1, "{all:?}");
    assert_eq!(whats(&all[0].0), [Noticed::Invitation]);
    assert!(h.routes_matching("notifications").len() >= 3, "{:?}", h.server().routes());
    // A change is told.
    h.server().add_note(at(FakeNote::room("abc123", "dora"), t - 4));
    h.advance(11);
    h.settle();
    let all = told(&h.take());
    assert_eq!((all.len(), all[0].0.len(), all[0].1), (1, 2, false), "{all:?}");
}

#[test]
fn announced_ids_survive_a_restart() {
    let mut h = harness(vec![room("abc123")]);
    let t = now(&h);
    h.server().add_note(at(FakeNote::room("abc123", "bob"), t - 5));
    h.settle();
    let all = told(&h.take());
    assert!(all[0].0[0].fresh && all[0].1);
    let (store, server, clock) = (h.store.clone(), h.server.clone().unwrap(), h.clock.clone());
    let (connect, base) = (connecting(&server), server.base.clone());
    drop(h);
    let mut h = harness_with(store, Some(server), connect, clock, &base, "ana");
    h.settle();
    let all = told(&h.take());
    assert_eq!(all.len(), 1, "{all:?}");
    assert!(all[0].1, "the first reading of this worker");
    assert!(!all[0].0[0].fresh, "told before");
}

#[test]
fn announced_ids_unreadable_are_set_aside() {
    let h = harness(vec![room("abc123")]);
    let who = super::store::Identity { base: h.server().base.clone(), user: "ana".into() };
    let (copy, _) = super::store::Copy::open(h.store.clone(), &who).unwrap();
    assert!(copy.announced().is_empty());
    copy.set_announced(&[3, 4]).unwrap();
    assert_eq!(copy.announced(), [3, 4]);
    copy.write(&[("notified.json".to_string(), b"{not json".to_vec())]).unwrap();
    assert!(copy.announced().is_empty());
    assert_eq!(copy.read("notified.damaged.json").as_deref(), Some(&b"{not json"[..]), "kept aside, unread");
    assert!(copy.read("notified.json").is_none(), "and no longer where it was read");
    copy.set_announced(&[5]).unwrap();
    assert_eq!(copy.announced(), [5]);
    assert!(copy.read("notified.damaged.json").is_some(), "what was set aside stays");
}

#[test]
fn an_old_note_is_not_fresh() {
    let mut h = harness(vec![room("abc123")]);
    let t = now(&h);
    h.server().add_note(at(FakeNote::room("abc123", "bob"), t - 25 * 3_600));
    h.settle();
    let all = told(&h.take());
    assert_eq!(all[0].0.len(), 1);
    assert!(!all[0].0[0].fresh);
}

#[test]
fn without_the_notifications_app_chat_goes_on() {
    let mut h = harness(vec![ChatRoom { messages: vec![Message::said(1, "bob", "a")], ..room("abc123") }, room("def456")]);
    h.server().set_notifications_app(false);
    h.settle();
    h.take();
    assert_eq!(h.routes_matching("notifications").len(), 1);
    h.server().data.lock().unwrap().chat.rooms.iter_mut().find(|r| r.token == "def456").unwrap().messages.push(Message::said(50, "bob", "Hi"));
    h.advance(31);
    h.settle();
    let events = h.take();
    assert!(events.iter().any(|e| matches!(e, Event::News { room, .. } if room == "def456")), "{events:?}");
    assert!(told(&events).is_empty());
    assert_eq!(h.routes_matching("notifications").len(), 1, "nothing asked again within the hour");
    h.pass_time(3_600);
    h.settle();
    assert_eq!(h.routes_matching("notifications").len(), 2);
    assert!(told(&h.take()).is_empty());
}

#[test]
fn notifications_are_never_deleted() {
    let mut h = harness(vec![room("abc123")]);
    let t = now(&h);
    h.server().set_call("abc123", t - 1);
    let id = h.server().add_note(at(FakeNote::call("abc123", "bob"), t));
    h.settle();
    assert_eq!(whats(&told(&h.take())[0].0), [Noticed::Ringing]);
    // The call is taken elsewhere: the notification goes, the list is told empty so that the ring stops.
    h.server().remove_note(id);
    h.advance(11);
    h.settle();
    let all = told(&h.take());
    assert_eq!((all.len(), all[0].0.len()), (1, 0), "{all:?}");
    assert_eq!(h.server().notes_deleted(), 0);
}

#[test]
fn notifications_back_off_alone_when_busy() {
    let mut h = harness(vec![ChatRoom { messages: vec![Message::said(1, "bob", "a")], ..room("abc123") }]);
    h.server().set_notes_busy(Some(100));
    h.settle();
    h.take();
    let asked = |h: &Harness| h.routes_matching("notifications").len();
    assert_eq!(asked(&h), 1);
    // The conversations go on while the notifications wait.
    h.server().data.lock().unwrap().chat.rooms.iter_mut().find(|r| r.token == "abc123").unwrap().messages.push(Message::said(50, "bob", "Hi"));
    h.advance(31);
    h.settle();
    let events = h.take();
    assert!(events.iter().any(|e| matches!(e, Event::News { room, .. } if room == "abc123")), "{events:?}");
    assert_eq!(asked(&h), 1, "the server's 100 s are waited, not 30");
    // Still busy at 100 s: twice the wait, 200 s.
    h.pass_time(68);
    assert_eq!(asked(&h), 1);
    h.pass_time(1);
    assert_eq!(asked(&h), 2);
    h.pass_time(199);
    assert_eq!(asked(&h), 2);
    h.pass_time(1);
    assert_eq!(asked(&h), 3);
    // A hostile Retry-After is believed up to an hour, no more.
    h.server().set_notes_busy(Some(1_000_000));
    h.pass_time(300);
    assert_eq!(asked(&h), 4);
    h.pass_time(3_599);
    assert_eq!(asked(&h), 4);
    h.pass_time(1);
    assert_eq!(asked(&h), 5);
    // Not busy: read again, and told.
    h.server().set_notes_busy(None);
    h.pass_time(3_600);
    h.settle();
    assert_eq!(told(&h.take()).len(), 1);
}
